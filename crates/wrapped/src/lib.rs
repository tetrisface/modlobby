//! One player's PvE year, for the Wrapped tab.
//!
//! pve.bar publishes one file with every player's season, so that no client
//! has to ask about single battles. This crate downloads it once, keeps the
//! signed-in player's part and drops the rest.
//!
//! The file is gzip around one JSON object per line: a header, the players by
//! account ID, then the battles their films show. A field that is missing
//! means there is nothing to show, never zero.
//!
//! The address, the folder and the time are handed in, so a test can point
//! this at a server of its own.

mod file;

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use reqwest::header::{ETAG, IF_NONE_MATCH};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Where pve.bar publishes the file. It answers 404 until the year is counted.
pub const ENDPOINT: &str = "https://pve.bar/wrapped/2026.jsonl.gz";

/// The format this reads. The header names the file's own.
pub const FORMAT: u32 = 1;

/// How long an answer stands before the server is asked again.
pub const FRESH_FOR: Duration = Duration::from_secs(24 * 60 * 60);

/// The most the download may be. The file is about 8 MB.
const DOWNLOAD_LIMIT: usize = 64 << 20;

/// What a player's Wrapped is made of: the dashboard, the card and the film.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "WrappedSeason.ts", rename = "WrappedSeason")]
pub struct Season {
	pub year: u32,
	/// The last day counted, `YYYY-MM-DD`, as are all days here.
	pub through: String,
	pub battles: u32,
	pub wins: u32,
	/// Battles in each month.
	pub months: [u32; 12],
	/// Every map played, the most played first.
	pub maps: Vec<PlayedMap>,
	/// Wins on the most played map.
	pub home_wins: u32,
	/// Wins against the first pick's kind of opponent.
	pub mode_wins: u32,
	/// Wins on the first pick's map.
	pub map_wins: u32,
	pub streak: Option<Streak>,
	/// Defeats before the first pick: same map, opponent and difficulty.
	pub setbacks: Vec<Setback>,
	pub awards: Option<Awards>,
	/// One to three battles in the film's order: wins, or for a player without
	/// any, one defeat.
	pub picks: Vec<Pick>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "WrappedPlayedMap.ts", rename = "WrappedPlayedMap")]
pub struct PlayedMap {
	pub name: String,
	pub battles: u32,
}

/// The longest run of wins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "WrappedStreak.ts", rename = "WrappedStreak")]
pub struct Streak {
	pub wins: u32,
	pub first: String,
	pub last: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "WrappedSetback.ts", rename = "WrappedSetback")]
pub struct Setback {
	pub day: String,
	pub seconds: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "WrappedAwards.ts", rename = "WrappedAwards")]
pub struct Awards {
	pub count: u32,
	/// Whether every battle's awards are known.
	pub complete: bool,
}

/// A battle the film shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "WrappedPick.ts", rename = "WrappedPick")]
pub struct Pick {
	/// BAR's replay id.
	pub game_id: String,
	pub won: bool,
	pub map: String,
	pub day: String,
	pub mode: String,
	pub opponent: String,
	pub seconds: u32,
	/// Players on the team.
	pub size: u32,
	/// The team's names; empty when the roster is not known.
	pub players: Vec<String>,
	/// The player's own place among them.
	pub seat: Option<u32>,
	pub awards: Vec<String>,
	/// The lobby's settings worth a line, at most four.
	pub settings: Vec<String>,
	pub comparison: Option<Comparison>,
	/// The recording's file name in BAR's archive, where pve.bar knows it.
	pub recording: Option<String>,
}

/// "Harder than `percent`% of `peers` other wins".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
	export,
	export_to = "WrappedComparison.ts",
	rename = "WrappedComparison"
)]
pub struct Comparison {
	pub percent: f64,
	pub peers: u32,
	/// Others who had lost here without a win.
	pub prior_players: Option<u32>,
	/// Defeats of other teams here.
	pub prior_defeats: Option<u32>,
}

/// What there is to show an account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "camelCase")]
#[ts(export, export_to = "WrappedAnswer.ts", rename = "WrappedAnswer")]
pub enum Answer {
	/// pve.bar has not published the year yet.
	NotReady,
	/// The file is in a format a later modlobby reads.
	NeedsUpdate,
	/// The account finished no battle.
	NoBattles {
		year: u32,
		through: String,
	},
	Season {
		season: Box<Season>,
	},
}

impl Answer {
	/// Whether the year is counted to its end, so nothing can change it.
	fn is_final(&self) -> bool {
		let (year, through) = match self {
			Answer::NotReady | Answer::NeedsUpdate => return false,
			Answer::NoBattles { year, through } => (*year, through),
			Answer::Season { season } => (season.year, &season.through),
		};
		*through == format!("{year}-12-31")
	}
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
	#[error("could not download the season: {0}")]
	Transport(#[from] reqwest::Error),
	#[error("pve.bar answered {0}")]
	Status(u16),
	#[error("the season file is larger than expected")]
	TooLarge,
	#[error("the season file is damaged: {0}")]
	Damaged(String),
}

/// An account's part of the file, as kept on disk.
#[derive(Debug, Serialize, Deserialize)]
struct Kept {
	/// The [`FORMAT`] of the modlobby that kept it. Another one reads the file
	/// for itself.
	format: u32,
	etag: Option<String>,
	/// When the server was last asked, in seconds since the epoch.
	asked_at: u64,
	answer: Answer,
}

impl Kept {
	fn stands(&self, now: SystemTime) -> bool {
		// Either way round: a clock that was ahead is put right some day.
		self.answer.is_final() || seconds(now).abs_diff(self.asked_at) < FRESH_FOR.as_secs()
	}
}

enum Fetched {
	NotReady,
	Unchanged,
	New { etag: Option<String>, file: Vec<u8> },
}

/// The published file, asked for at most once a day and only when somebody
/// looks.
pub struct Service {
	http: reqwest::Client,
	url: String,
	dir: PathBuf,
	/// Held across a download, so a tab opened twice asks once.
	asking: tokio::sync::Mutex<()>,
}

impl Service {
	pub fn new(http: reqwest::Client, url: impl Into<String>, dir: PathBuf) -> Self {
		Self {
			http,
			url: url.into(),
			dir,
			asking: tokio::sync::Mutex::new(()),
		}
	}

	/// The year of `account`, its ID on BAR's server. `progress` hears the
	/// bytes that have arrived, and how many there are when the server says.
	///
	/// A failure is an error only when no year is kept: last week's beats none.
	///
	/// Footage takes an hour to make. Where `filmed` says there is some of a
	/// battle, the film stays with the battles it was made of, whichever a newer
	/// file picks, and says of them what that file does.
	pub async fn season(
		&self,
		account: u32,
		now: SystemTime,
		filmed: impl Fn(&str) -> bool,
		progress: impl FnMut(u64, Option<u64>),
	) -> Result<Answer, Error> {
		let _asking = self.asking.lock().await;
		let path = self.dir.join(format!("{account}.json"));
		let kept = read(&path);
		if let Some(kept) = &kept
			&& kept.stands(now)
		{
			return Ok(kept.answer.clone());
		}

		let etag = kept.as_ref().and_then(|kept| kept.etag.clone());
		let asked = async {
			match self.fetch(etag.as_deref(), progress).await? {
				Fetched::NotReady => Ok(None),
				Fetched::Unchanged => Ok(None),
				Fetched::New { etag, file } => {
					let answer = tokio::task::spawn_blocking(move || file::answer(&file, account))
						.await
						.map_err(|err| Error::Damaged(err.to_string()))??;
					Ok(Some((etag, answer)))
				}
			}
		}
		.await;

		let (etag, answer) = match (asked, kept) {
			(Ok(Some((etag, mut answer))), kept) => {
				if let (Answer::Season { season }, Some(Answer::Season { season: before })) =
					(&mut answer, kept.map(|kept| kept.answer))
					&& before.picks.iter().any(|pick| filmed(&pick.game_id))
				{
					let newer = std::mem::take(&mut season.picks);
					let told = |pick: Pick| {
						let same = newer.iter().find(|new| new.game_id == pick.game_id);
						same.cloned().unwrap_or(pick)
					};
					season.picks = before.picks.into_iter().map(told).collect();
				}
				(etag, answer)
			}
			(Ok(None), Some(kept)) => (kept.etag, kept.answer),
			(Ok(None), None) => (None, Answer::NotReady),
			(Err(error), Some(kept)) if kept.answer != Answer::NotReady => {
				tracing::warn!(%error, "wrapped: not refreshed");
				(kept.etag, kept.answer)
			}
			(Err(error), _) => return Err(error),
		};
		write(
			&path,
			&Kept {
				format: FORMAT,
				etag,
				asked_at: seconds(now),
				answer: answer.clone(),
			},
		);
		Ok(answer)
	}

	async fn fetch(
		&self,
		etag: Option<&str>,
		mut progress: impl FnMut(u64, Option<u64>),
	) -> Result<Fetched, Error> {
		let mut request = self.http.get(&self.url);
		if let Some(etag) = etag {
			request = request.header(IF_NONE_MATCH, etag);
		}
		let mut response = request.send().await?;
		match response.status() {
			StatusCode::NOT_FOUND => return Ok(Fetched::NotReady),
			StatusCode::NOT_MODIFIED if etag.is_some() => return Ok(Fetched::Unchanged),
			status if !status.is_success() => return Err(Error::Status(status.as_u16())),
			_ => {}
		}
		let etag = response
			.headers()
			.get(ETAG)
			.and_then(|value| value.to_str().ok())
			.map(str::to_owned);
		let total = response.content_length();
		let mut file = Vec::new();
		while let Some(chunk) = response.chunk().await? {
			if file.len() + chunk.len() > DOWNLOAD_LIMIT {
				return Err(Error::TooLarge);
			}
			file.extend_from_slice(&chunk);
			progress(file.len() as u64, total);
		}
		Ok(Fetched::New { etag, file })
	}
}

/// What is kept for an account, unless another format's modlobby kept it.
fn read(path: &Path) -> Option<Kept> {
	let kept: Kept = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
	(kept.format == FORMAT).then_some(kept)
}

/// Temp file and rename, so a crash never leaves half an answer. Failing to
/// write costs one more download, not the tab.
fn write(path: &Path, kept: &Kept) {
	let written = (|| {
		if let Some(dir) = path.parent() {
			std::fs::create_dir_all(dir)?;
		}
		let part = path.with_extension("part");
		std::fs::write(&part, serde_json::to_vec(kept)?)?;
		std::fs::rename(&part, path)
	})();
	if let Err(error) = written {
		tracing::warn!(%error, path = %path.display(), "wrapped: not kept");
	}
}

fn seconds(time: SystemTime) -> u64 {
	time.duration_since(UNIX_EPOCH)
		.map(|since| since.as_secs())
		.unwrap_or(0)
}
