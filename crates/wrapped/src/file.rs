//! Reading one account's part of the published file.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read};

use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::{Answer, Awards, Comparison, Error, FORMAT, Pick, PlayedMap, Season, Setback, Streak};

/// The most the file may unpack to. It is about 40 MB.
const UNPACKED_LIMIT: u64 = 512 << 20;

#[derive(Deserialize)]
struct Format {
	format: u32,
}

#[derive(Deserialize)]
struct Header {
	year: u32,
	through: String,
	/// Names, which players and battles refer to by position.
	maps: Vec<String>,
	players: usize,
	battles: usize,
}

impl Header {
	/// The game's name of a map can have `_` for a space.
	fn map(&self, at: usize) -> Result<String, Error> {
		self.maps
			.get(at)
			.map(|name| name.replace('_', " "))
			.ok_or_else(|| Error::Damaged(format!("no map {at}")))
	}
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlayerLine {
	wins: u32,
	months: [u32; 12],
	maps: Vec<(usize, u32)>,
	home_wins: u32,
	mode_wins: u32,
	map_wins: u32,
	streak: Option<Streak>,
	#[serde(default)]
	setbacks: Vec<Setback>,
	awards: Option<Awards>,
	picks: Vec<PickLine>,
}

#[derive(Deserialize)]
struct PickLine {
	/// Its place among the battle lines.
	battle: usize,
	seat: Option<u32>,
	#[serde(default)]
	awards: Vec<String>,
}

#[derive(Deserialize)]
struct BattleLine {
	id: String,
	won: bool,
	map: usize,
	day: String,
	mode: String,
	opponent: String,
	seconds: u32,
	size: u32,
	#[serde(default)]
	players: Vec<String>,
	#[serde(default)]
	settings: Vec<String>,
	comparison: Option<Comparison>,
	recording: Option<String>,
}

/// What the gzipped `file` holds for `account`.
///
/// Every line is read, also those after the last one needed: gzip's checksum
/// is at the end, and it is what says the file is whole.
pub(crate) fn answer(file: &[u8], account: u32) -> Result<Answer, Error> {
	let unpacked = flate2::read::GzDecoder::new(file).take(UNPACKED_LIMIT);
	let mut lines = Lines {
		from: BufReader::new(unpacked),
		line: Vec::new(),
	};

	let first = lines.next()?;
	// Alone first: what else another format's header holds is not known.
	if parse::<Format>(first)?.format != FORMAT {
		return Ok(Answer::NeedsUpdate);
	}
	let header: Header = parse(first)?;

	let mut player: Option<PlayerLine> = None;
	for _ in 0..header.players {
		let line = lines.counted()?;
		if account_of(line) == Some(account) {
			player = Some(parse(line)?);
		}
	}
	let mut battles: BTreeMap<usize, BattleLine> = BTreeMap::new();
	for at in 0..header.battles {
		let line = lines.counted()?;
		let picked = player
			.as_ref()
			.is_some_and(|player| player.picks.iter().any(|pick| pick.battle == at));
		if picked {
			battles.insert(at, parse(line)?);
		}
	}
	if !lines.next()?.is_empty() {
		return Err(Error::Damaged("more lines than its header says".to_owned()));
	}

	let Some(player) = player else {
		return Ok(Answer::NoBattles {
			year: header.year,
			through: header.through,
		});
	};
	let season = Box::new(season(header, player, battles)?);
	Ok(Answer::Season { season })
}

fn season(
	header: Header,
	player: PlayerLine,
	mut battles: BTreeMap<usize, BattleLine>,
) -> Result<Season, Error> {
	if player.maps.is_empty() || player.picks.is_empty() {
		return Err(Error::Damaged("a player without a battle".to_owned()));
	}
	let maps = player
		.maps
		.into_iter()
		.map(|(map, battles)| {
			Ok(PlayedMap {
				name: header.map(map)?,
				battles,
			})
		})
		.collect::<Result<_, Error>>()?;
	let picks = player
		.picks
		.into_iter()
		.map(|pick| {
			let battle = battles
				.remove(&pick.battle)
				.ok_or_else(|| Error::Damaged(format!("no battle {}", pick.battle)))?;
			Ok(Pick {
				game_id: battle.id,
				won: battle.won,
				map: header.map(battle.map)?,
				day: battle.day,
				mode: battle.mode,
				opponent: battle.opponent,
				seconds: battle.seconds,
				size: battle.size,
				seat: pick
					.seat
					.filter(|seat| (*seat as usize) < battle.players.len()),
				players: battle.players,
				awards: pick.awards,
				settings: battle.settings,
				comparison: battle.comparison,
				recording: battle.recording,
			})
		})
		.collect::<Result<_, Error>>()?;
	Ok(Season {
		year: header.year,
		through: header.through,
		battles: player.months.iter().sum(),
		wins: player.wins,
		months: player.months,
		maps,
		home_wins: player.home_wins,
		mode_wins: player.mode_wins,
		map_wins: player.map_wins,
		streak: player.streak,
		setbacks: player.setbacks,
		awards: player.awards,
		picks,
	})
}

/// Whose line this is, from its first field: tens of thousands go by, and one
/// is worth parsing.
fn account_of(line: &[u8]) -> Option<u32> {
	let rest = line.strip_prefix(b"{\"id\":")?.trim_ascii_start();
	let end = rest.iter().position(|byte| !byte.is_ascii_digit())?;
	std::str::from_utf8(&rest[..end]).ok()?.parse().ok()
}

fn parse<T: DeserializeOwned>(line: &[u8]) -> Result<T, Error> {
	serde_json::from_slice(line).map_err(|err| Error::Damaged(err.to_string()))
}

struct Lines<R> {
	from: R,
	line: Vec<u8>,
}

impl<R: BufRead> Lines<R> {
	/// The next line, empty at the end of the file.
	fn next(&mut self) -> Result<&[u8], Error> {
		self.line.clear();
		self.from
			.read_until(b'\n', &mut self.line)
			.map_err(|err| Error::Damaged(err.to_string()))?;
		Ok(&self.line)
	}

	/// A line the header counted, so it has to be there.
	fn counted(&mut self) -> Result<&[u8], Error> {
		if self.next()?.is_empty() {
			return Err(Error::Damaged(
				"fewer lines than its header says".to_owned(),
			));
		}
		Ok(&self.line)
	}
}
