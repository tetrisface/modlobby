use std::collections::{BTreeMap, BTreeSet, HashMap};

use spring_protocol::{BattleOpened, BattleStatus, TeamLayout, UserStatus};

use crate::party::Parties;
use crate::spads::VoteState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
	Connecting,
	AwaitingLogin,
	/// `ACCEPTED` received; the login flood is streaming in.
	Loading,
	/// `LOGININFOEND` received; state is complete and live.
	Ready,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
	pub name: String,
	pub country: String,
	pub user_id: Option<u64>,
	pub lobby_client: String,
	pub status: UserStatus,
	/// `CLIENTBATTLESTATUS`; the server only sends it for members of our own room.
	pub battle_status: Option<BattleStatus>,
}

/// The prefix `SETSCRIPTTAGS` puts on modoptions.
const MODOPTION: &str = "game/modoptions/";

/// The tags a mutator host names the room's mutators by: `game/mutator0`
/// onwards, each with `game/mutator{i}checksum` or, for one built from a
/// commit, `game/mutator{i}source` and `game/mutator{i}date` beside it.
const MUTATOR: &str = "game/mutator";

/// The tag a mutator host says it runs mutators by, with its version, whether
/// or not any are loaded or offered yet.
const MUTATOR_HOST: &str = "game/mutatorhost";

/// The tag a mutator host offers the first of the mutators it played
/// recently under.
const MUTATOR_OFFER: &str = "game/mutatoroffer0";

/// What a lobby that loads a room's mutators tells the host, in a private
/// message, once it sees the room's tags. The host tells everyone else what
/// the room loads, and holds the start while such a player is seated.
/// Worded for a person all the same: a lobby that shows its own private
/// messages, and the host's log, put it in front of one.
pub const MUTATORS_SUPPORTED: &str = "I support mutators [automatic]";

/// What a lobby says once its player has allowed the room's mutators: the
/// consenting build's line, which a host may come to require.
pub const MUTATORS_SUPPORTED_V2: &str = "I support mutators [automatic] 2";

/// A mutator the room loads on top of its game, as its host announces it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mutator {
	/// The archive's name, as the engine finds it.
	pub name: String,
	/// The archive's own checksum as 128 lowercase hex digits; `None` when
	/// the host announced none, or something that is not one.
	pub checksum: Option<String>,
	/// The commit it is built from, where the host pinned one.
	pub source: Option<GitPin>,
	/// When that commit was made, as the host read it from the forge; shown,
	/// never trusted.
	pub date: Option<String>,
	/// The branch the host says it follows (`game/mutator{i}track`), when
	/// that is a plain branch name; the commit is checked against it rather
	/// than the default branch.
	pub track: Option<String>,
}

/// A GitHub commit a mutator is built from, as its host pins it:
/// `github:owner/repo@<whole commit hash>`. The scheme leaves room for other
/// places a mutator may come from; one this does not know is no pin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitPin {
	pub repo: String,
	pub commit: String,
}

impl GitPin {
	/// `github:owner/repo@<40 lowercase hex digits>`; `None` for anything
	/// else, so a host cannot steer a fetch with a branch that moves or a
	/// path that climbs.
	pub fn parse(text: &str) -> Option<Self> {
		let (repo, commit) = text.strip_prefix("github:")?.split_once('@')?;
		let (owner, name) = repo.split_once('/')?;
		let plain = |part: &str| {
			!part.is_empty()
				&& part.chars().any(|c| c != '.')
				&& part
					.bytes()
					.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
		};
		let whole = commit.len() == 40 && is_hex(commit);
		(plain(owner) && plain(name) && whole).then(|| Self {
			repo: repo.to_owned(),
			commit: commit.to_owned(),
		})
	}
}

/// Whether `hex` has the shape of an announced checksum: 128 lowercase hex
/// digits, a SHA-512.
fn is_checksum(hex: &str) -> bool {
	hex.len() == 128 && is_hex(hex)
}

fn is_hex(text: &str) -> bool {
	text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A modoption changing while we watched — the raw material for a diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionChange {
	pub seq: u64,
	/// Without the `game/modoptions/` prefix, e.g. `tweakdefs1`.
	pub key: String,
	pub from: String,
	pub to: String,
	/// Who did it, once the host announces it.
	pub by: Option<String>,
	/// When we saw it, in Unix seconds by our clock: the protocol carries no
	/// time of its own.
	pub at: u64,
}

/// An AI's whole option set as we gave it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Told {
	pub options: BTreeMap<String, String>,
	/// Off while the AI is still to appear: a host takes the command only for
	/// one it has, and `ADDBOT` may take longer to get there than chat does.
	pub sent: bool,
}

/// The room we are in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MyBattle {
	/// Who SPADS says is bossing this room, when it has said.
	pub boss: Option<String>,
	/// How the room balances itself, when it has said: `off`, `on`,
	/// `advanced`. While it is anything but `off`, SPADS declines to move
	/// anybody by hand.
	pub auto_balance: Option<String>,
	/// The SPADS preset the room runs under, when it has said: `team`,
	/// `ffa`, `coop`… A preset rewrites the settings under it, so it is the
	/// first thing a boss picks.
	pub preset: Option<String>,
	pub id: u32,
	/// From the `JOINBATTLE` reply; identifies the game archive.
	pub game_hash: String,
	/// Secret the engine presents to the host when connecting.
	pub script_password: String,
	/// The room's script tags from `SETSCRIPTTAGS`, lowercase keys (`game/modoptions/tweakdefs`, `game/hosttype`, …).
	pub script_tags: BTreeMap<String, String>,
	/// The vote the host is running, if any.
	pub vote: Option<VoteState>,
	/// Modoption changes since the join replay settled, oldest first. The
	/// room as we found it is not a change; what moved while we sat here is.
	pub history: Vec<OptionChange>,
	/// Whether the join replay has ended. teiserver answers `JOINBATTLE` with
	/// the room's whole modoption map as `SETSCRIPTTAGS`, then the members,
	/// bots and start rects, and closes with `REQUESTBATTLESTATUS`
	/// (`spring_out.ex` `do_join_battle`). Until then a tag arriving is the
	/// room describing itself, not somebody changing it.
	pub settled: bool,
	/// What we told each AI of ours about itself (`!aiProfile`), until the
	/// host has said the same back or refused it.
	pub told: BTreeMap<String, Told>,
	/// What the player has asked for here. Never remembered past this room.
	pub intent: Intent,
	/// The ready our newest request asks for, while the server still shows
	/// otherwise: on its way, and drawn as such.
	pub ready_on_its_way: Option<bool>,
	/// The seat our newest request asks for, likewise.
	pub seat_on_its_way: Option<SeatOnItsWay>,
	/// When the status we last asked for leaves, in Unix milliseconds by our
	/// clock, while the flood window holds it. The runtime, which runs the
	/// window, sets and clears it.
	pub held_until_ms: Option<u64>,
	/// The in-game ID SPADS put us on in the running game (`!joinas`), until
	/// the next game starts.
	pub joined_id: Option<u32>,
	/// Who the game running in this room started with, for as long as it runs.
	pub game_roster: Option<GameRoster>,
	/// Whether we told this room's host that we load its mutators. Kept here so
	/// it lasts as long as this join: a host may forget a player who leaves.
	pub greeted_host: bool,
	/// What the room says to whoever joins it, a line per paragraph: its
	/// welcome message, from teiserver's Coordinator. Empty when it has none.
	pub welcome: Vec<String>,
	/// That welcome while it arrives, a private message at a time.
	pub welcome_reader: crate::welcome::Reader,
	next_seq: u64,
}

/// What the player has asked for in the room.
///
/// The server's word decides what is true: our seat, the queue, the game.
/// This is what we keep asking for until it agrees, and what its own changes
/// are measured against. Readying is a way of playing, so the two ready
/// intents are seats too.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Intent {
	#[default]
	Spectate,
	/// A seat: held, queued for, or on its way.
	Play,
	/// A seat, and ready on it. The server's own unready is taken, and leaves
	/// `Play`.
	Ready,
	/// A seat, and ready for the next game: kept through the server's own
	/// unreadies -- the reset at a game's end, the unready that comes with a
	/// seat from the queue -- until the next game starts, when it is `Ready`.
	ReadyNext {
		/// The one ready sent in answer to a ready of ours refused has gone.
		/// Given back when a ready of ours lands or a game ends, so a server
		/// that refuses ready is argued with once each time, never in a loop.
		retried: bool,
	},
}

impl Intent {
	pub fn plays(self) -> bool {
		self != Self::Spectate
	}

	pub fn readies(self) -> bool {
		matches!(self, Self::Ready | Self::ReadyNext { .. })
	}
}

/// The posture a request of ours asks for: a seat on an ally team, or none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeatOnItsWay {
	pub player: bool,
	/// Meaningful for a player; zero for a spectator.
	pub ally_team: u8,
}

/// A branch name as GitHub takes it in a compare: nothing empty, nothing
/// that climbs, only letters, digits, `-`, `_`, `.` and `/`.
fn is_branch_name(text: &str) -> bool {
	let hash = text.len() >= 7 && text.bytes().all(|b| b.is_ascii_hexdigit());
	!text.is_empty()
		&& !hash
		&& !text.contains("..")
		&& text
			.bytes()
			.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/'))
}

impl MyBattle {
	pub fn new(id: u32, game_hash: String, script_password: String) -> Self {
		Self {
			boss: None,
			auto_balance: None,
			preset: None,
			id,
			game_hash,
			script_password,
			script_tags: BTreeMap::new(),
			vote: None,
			history: Vec::new(),
			settled: false,
			told: BTreeMap::new(),
			intent: Intent::Spectate,
			ready_on_its_way: None,
			seat_on_its_way: None,
			held_until_ms: None,
			joined_id: None,
			game_roster: None,
			greeted_host: false,
			welcome: Vec::new(),
			welcome_reader: crate::welcome::Reader::default(),
			next_seq: 0,
		}
	}

	/// `game/modoptions/<key>` values, keyed without the prefix.
	pub fn modoptions(&self) -> impl Iterator<Item = (&str, &str)> {
		self.script_tags
			.iter()
			.filter_map(|(key, value)| Some((key.strip_prefix(MODOPTION)?, value.as_str())))
	}

	pub fn modoption(&self, key: &str) -> &str {
		self.script_tags
			.get(&format!("{MODOPTION}{key}"))
			.map_or("", String::as_str)
	}

	/// Takes the host's word for the AIs the running game started with
	/// (`status game`), where nothing better was seen: a guess off the title,
	/// or no AI at all because its owner left before we arrived. An AI seen
	/// in the room was seen whole, seat and bonus included, which the host's
	/// word has not got, so it stands. Whether the roster changed.
	pub fn learn_game_bots(&mut self, bots: Vec<Bot>) -> bool {
		let Some(roster) = self.game_roster.as_mut() else {
			return false;
		};
		if !roster.guessed && !roster.bots.is_empty() {
			return false;
		}
		let heard = GameRoster {
			bots,
			guessed: false,
			..roster.clone()
		};
		if *roster == heard {
			return false;
		}
		*roster = heard;
		true
	}

	/// Takes the host's word for the people the running game started with,
	/// where we did not see it start. Whether the roster changed.
	pub fn learn_game_seats(&mut self, seats: Vec<GameSeat>) -> bool {
		match self.game_roster.as_mut() {
			Some(roster) if roster.seats.is_none() => {
				roster.seats = Some(seats);
				true
			}
			_ => false,
		}
	}

	/// The mutators the room loads, in load order: `game/mutator0` onwards to
	/// the first gap or empty name, which is where the engine stops reading
	/// `MUTATOR0` onwards too (`GameSetup.cpp:303-313`).
	pub fn mutators(&self) -> Vec<Mutator> {
		(0..)
			.map_while(|index| {
				let name = self
					.script_tags
					.get(&format!("{MUTATOR}{index}"))
					.filter(|name| !name.is_empty())?;
				let checksum = self
					.script_tags
					.get(&format!("{MUTATOR}{index}checksum"))
					.filter(|hex| is_checksum(hex))
					.cloned();
				let source = self
					.script_tags
					.get(&format!("{MUTATOR}{index}source"))
					.and_then(|pin| GitPin::parse(pin));
				let date = self
					.script_tags
					.get(&format!("{MUTATOR}{index}date"))
					.filter(|date| date.len() <= 40 && date.chars().all(|c| c.is_ascii_graphic()))
					.cloned();
				let track = self
					.script_tags
					.get(&format!("{MUTATOR}{index}track"))
					.filter(|track| is_branch_name(track))
					.cloned();
				Some(Mutator {
					name: name.clone(),
					checksum,
					source,
					date,
					track,
				})
			})
			.collect()
	}

	/// Whether the room's host runs mutators: it says so, or offers or loads
	/// some.
	pub fn hosts_mutators(&self) -> bool {
		[MUTATOR_HOST, MUTATOR_OFFER].iter().any(|key| {
			self.script_tags
				.get(*key)
				.is_some_and(|value| !value.is_empty())
		}) || !self.mutators().is_empty()
	}

	/// Applies `SETSCRIPTTAGS`. Returns the modoptions that really changed,
	/// without the prefix; those are also recorded in the history once the
	/// join replay has settled.
	pub fn set_script_tags(&mut self, tags: Vec<(String, String)>) -> Vec<String> {
		let mut changed = Vec::new();
		for (key, value) in tags {
			let previous = self.script_tags.insert(key.clone(), value.clone());
			let Some(option) = key.strip_prefix(MODOPTION) else {
				continue;
			};
			let from = previous.unwrap_or_default();
			if from == value {
				continue;
			}
			if self.settled {
				self.record(option.to_owned(), from, value, None);
			}
			changed.push(option.to_owned());
		}
		changed
	}

	/// The host's `Battle setting changed by …`. It arrives for clears too,
	/// where SPADS sends no `SETSCRIPTTAGS` at all (`spads.pl:2625-2628`), and
	/// it is the only place the author's name appears.
	pub fn setting_changed(&mut self, key: String, value: String, by: String) -> bool {
		let from = self.modoption(&key).to_owned();
		if let Some(last) = self.history.last_mut()
			&& last.key == key
			&& last.to == value
		{
			last.by = Some(by);
			return false;
		}
		self.script_tags
			.insert(format!("{MODOPTION}{key}"), value.clone());
		let changed = from != value;
		if changed {
			self.record(key, from, value, Some(by));
		}
		changed
	}

	fn record(&mut self, key: String, from: String, to: String, by: Option<String>) {
		self.next_seq += 1;
		self.history.push(OptionChange {
			seq: self.next_seq,
			key,
			from,
			to,
			by,
			// ponytail: the core reads the clock itself; pass `now` through
			// `Session::handle` once a test needs to pin it.
			at: std::time::SystemTime::now()
				.duration_since(std::time::UNIX_EPOCH)
				.map(|since| since.as_secs())
				.unwrap_or_default(),
		});
	}
}

/// An AI in the room (`ADDBOT`): owned by a member, plays on a team.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bot {
	pub name: String,
	pub owner: String,
	pub status: BattleStatus,
	pub team_colour: u32,
	pub ai: String,
	/// What the host said it was told (`!aiProfile`), its difficulty above
	/// all. `None` until the host says: `ADDBOT` carries none of it, and who
	/// joins later is not told.
	pub options: Option<BTreeMap<String, String>>,
}

impl Bot {
	/// An AI known by name alone, with nothing of its seat or bonus: what a
	/// title or a host's word gives.
	pub fn named(name: &str, owner: &str, ai: &str) -> Self {
		Self {
			name: name.to_owned(),
			owner: owner.to_owned(),
			status: BattleStatus::default(),
			team_colour: 0,
			ai: ai.to_owned(),
			options: None,
		}
	}
}

/// Who a running game started with, as far as we saw.
///
/// The room stops being able to say: teiserver takes a leaver's AIs off the
/// lobby while they play on (`lobby.ex` `do_remove_user_from_lobby`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameRoster {
	pub bots: Vec<Bot>,
	/// [`Battle::player_count`] at the time.
	pub player_count: u32,
	/// One per seated member.
	pub seat_handicaps: Vec<u8>,
	/// The AI in `bots` is read off the room's title: nobody saw it.
	pub guessed: bool,
	/// The people it started with. `None` in a game found under way until the
	/// host has named them: whoever is seated by then need not have started it.
	pub seats: Option<Vec<GameSeat>>,
}

/// Someone a running game started with, as they were at its start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameSeat {
	pub name: String,
	/// The room's ally team, not the host's own number for it.
	pub ally_team: u32,
	/// Their account, which outlives them logging out.
	pub user_id: Option<u64>,
	/// The host's skill tag for them, as sent (`[14.61]`).
	pub skill: Option<String>,
}

/// The AI a room's title says it plays: `Coop vs Raptors | 4v4`.
///
/// Raptors and scavengers only. A Barbarian setup is decided by how many there
/// are and their handicaps, which no title says. Naming both is not a setup at
/// all, however `vs` falls between them.
fn titled_opponent(title: &str) -> Option<&'static str> {
	let title = title.to_ascii_lowercase();
	let words: Vec<&str> = title
		.split(|c: char| !c.is_alphanumeric())
		.filter(|word| !word.is_empty())
		.collect();
	let named = |stem: &str| words.iter().any(|word| word.starts_with(stem));
	if named("raptor") && named("scav") {
		return None;
	}
	// Named as the engine names the controller, which is what a bot's AI field
	// holds when someone did see it: a guess is a guess about the same thing.
	words.windows(2).find_map(|pair| match pair {
		["vs", "raptor" | "raptors"] => Some("RaptorsAI"),
		["vs", "scavenger" | "scavengers"] => Some("ScavengersAI"),
		_ => None,
	})
}

/// An ally team's start box (`ADDSTARTRECT`), in map fractions out of 200.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartRect {
	pub left: u16,
	pub top: u16,
	pub right: u16,
	pub bottom: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Battle {
	pub id: u32,
	pub founder: String,
	pub ip: String,
	pub port: u16,
	pub max_players: u32,
	pub passworded: bool,
	pub locked: bool,
	pub map_hash: String,
	pub map_name: String,
	pub engine_name: String,
	pub engine_version: String,
	pub title: String,
	pub game_name: String,
	/// Everyone in the room, host bot and spectators included. The founder is
	/// never announced with `JOINEDBATTLE`; `BATTLEOPENED` implies it.
	pub members: BTreeSet<String>,
	pub spectator_count: u32,
	/// From `s.battle.teams`; absent until the server sends it.
	pub layout: Option<TeamLayout>,
	/// Only known for our own room; cleared when we leave it.
	pub bots: BTreeMap<String, Bot>,
	/// Keyed by ally team; only known for our own room.
	pub start_rects: BTreeMap<u8, StartRect>,
	/// Spectators waiting for a seat, first in line first; only known for
	/// our own room (`s.battle.queue_status`).
	pub queue: Vec<String>,
}

impl Battle {
	fn from_opened(b: BattleOpened) -> Self {
		Self {
			id: b.id,
			members: BTreeSet::from([b.founder.clone()]),
			bots: BTreeMap::new(),
			start_rects: BTreeMap::new(),
			queue: Vec::new(),
			founder: b.founder,
			ip: b.ip,
			port: b.port,
			max_players: b.max_players,
			passworded: b.passworded,
			locked: false,
			map_hash: b.map_hash,
			map_name: b.map_name,
			engine_name: b.engine_name,
			engine_version: b.engine_version,
			title: b.title,
			game_name: b.game_name,
			// The founder spectates its own room until UPDATEBATTLEINFO says otherwise.
			spectator_count: 1,
			layout: None,
		}
	}

	/// Members minus spectators; the host bot counts itself as a spectator.
	pub fn player_count(&self) -> usize {
		self.members
			.len()
			.saturating_sub(self.spectator_count as usize)
	}
}

#[derive(Debug, Default)]
pub struct LobbyState {
	pub phase: Option<Phase>,
	pub me: Option<String>,
	pub users: HashMap<String, User>,
	pub battles: HashMap<u32, Battle>,
	/// Which battle each user is in, for O(1) leave/cleanup.
	pub user_battle: HashMap<String, u32>,
	pub my_battle: Option<MyBattle>,
	pub motd: Vec<String>,
	pub comp_flags: Vec<String>,
	/// Channels we are in, by name.
	pub channels: BTreeMap<String, Channel>,
	/// The server's channel directory, from the last `CHANNELS` request.
	pub directory: Vec<ChannelSummary>,
	/// Who we are friends with.
	pub friends: BTreeSet<String>,
	/// Who has asked to be, and is waiting on an answer.
	pub friend_requests: BTreeSet<String>,
	/// Who we asked this session, while no answer has come. The server lists
	/// none of these over this protocol, so only our own asks are known.
	pub friend_requests_sent: BTreeSet<String>,
	/// Who the server no longer relays anything from.
	pub ignored: BTreeSet<String>,
	/// Our party and the ones asking us in. `None` on a server that has no
	/// parties: they are teiserver's.
	pub parties: Option<Parties>,
}

/// A channel we have joined.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Channel {
	pub name: String,
	/// Sorted, so the roster does not reshuffle between `CLIENTS` batches.
	pub members: BTreeSet<String>,
	/// Who last set the topic. teiserver sends no topic text with it
	/// (`spring_out.ex:438`), so there is nothing else to keep.
	pub topic_author: Option<String>,
}

/// One line of the server's channel directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelSummary {
	pub name: String,
	pub members: u32,
}

impl LobbyState {
	/// Whether the room we are in can tell an AI its options. An autohost
	/// takes the command for it; a person hosting, as on a LAN, does not.
	pub fn tells_ais(&self) -> bool {
		let Some(my) = self.my_battle.as_ref() else {
			return false;
		};
		self.battles
			.get(&my.id)
			.and_then(|battle| self.users.get(&battle.founder))
			.is_some_and(|host| host.status.bot)
	}

	/// Who our room has on its seats and AIs right now.
	pub fn my_roster(&self) -> Option<GameRoster> {
		let my = self.my_battle.as_ref()?;
		let battle = self.battles.get(&my.id)?;
		Some(GameRoster {
			bots: battle.bots.values().cloned().collect(),
			player_count: battle.player_count() as u32,
			seat_handicaps: self.seated(battle).map(|status| status.handicap).collect(),
			guessed: false,
			seats: Some(self.seats(battle)),
		})
	}

	/// [`Self::my_roster`] for a game already under way when we arrived.
	///
	/// With no AI left to see, the room's title can stand in for one. A title
	/// outlives what it described, so it is believed only where nothing
	/// contradicts it: no other AI in the room, and the people seated on one
	/// side, as they are against AI. Its AI is a stand-in with nothing known
	/// about it, which raptors and scavengers need nothing more than. The
	/// host's own list of what the game started with replaces the guess when
	/// it answers `status game` ([`MyBattle::learn_game_bots`]).
	///
	/// Who is seated by then is not who it started with, so the seats wait for
	/// the host's word too ([`MyBattle::learn_game_seats`]).
	pub fn my_roster_as_found(&self) -> Option<GameRoster> {
		let roster = GameRoster {
			seats: None,
			..self.my_roster()?
		};
		let battle = self.battles.get(&self.my_battle.as_ref()?.id)?;
		let mut sides = self.seated(battle).map(|status| status.ally_team);
		let one_side = sides
			.next()
			.is_some_and(|first| sides.all(|side| side == first));
		if !roster.bots.is_empty() || !one_side {
			return Some(roster);
		}
		let Some(ai) = titled_opponent(&battle.title) else {
			return Some(roster);
		};
		Some(GameRoster {
			bots: vec![Bot::named(ai, "", ai)],
			guessed: true,
			..roster
		})
	}

	/// Everyone in `battle` with a seat, our own room's skill tags beside them.
	fn seats(&self, battle: &Battle) -> Vec<GameSeat> {
		let skill = |name: &str| {
			let tag = format!("game/players/{}/skill", name.to_lowercase());
			self.my_battle.as_ref()?.script_tags.get(&tag).cloned()
		};
		battle
			.members
			.iter()
			.filter_map(|name| {
				let user = self.users.get(name)?;
				let status = user.battle_status.filter(|status| status.player)?;
				Some(GameSeat {
					name: name.clone(),
					ally_team: status.ally_team.into(),
					user_id: user.user_id,
					skill: skill(name),
				})
			})
			.collect()
	}

	/// The statuses of those in `battle` with a seat.
	fn seated<'a>(&'a self, battle: &'a Battle) -> impl Iterator<Item = &'a BattleStatus> {
		battle
			.members
			.iter()
			.filter_map(|name| self.users.get(name)?.battle_status.as_ref())
			.filter(|status| status.player)
	}

	pub fn add_user(
		&mut self,
		name: String,
		country: String,
		user_id: Option<u64>,
		lobby_client: String,
	) {
		let user = User {
			name: name.clone(),
			country,
			user_id,
			lobby_client,
			status: UserStatus::default(),
			battle_status: None,
		};
		self.users.insert(name, user);
	}

	pub fn remove_user(&mut self, name: &str) {
		self.users.remove(name);
		if let Some(id) = self.user_battle.remove(name)
			&& let Some(battle) = self.battles.get_mut(&id)
		{
			battle.members.remove(name);
		}
	}

	pub fn set_status(&mut self, name: &str, status: UserStatus) {
		match self.users.get_mut(name) {
			Some(user) => user.status = status,
			None => tracing::debug!(name, "CLIENTSTATUS for unknown user"),
		}
	}

	pub fn open_battle(&mut self, opened: BattleOpened) {
		self.user_battle.insert(opened.founder.clone(), opened.id);
		self.battles.insert(opened.id, Battle::from_opened(opened));
	}

	pub fn close_battle(&mut self, id: u32) {
		if let Some(battle) = self.battles.remove(&id) {
			for member in battle.members {
				self.user_battle.remove(&member);
			}
		}
	}

	pub fn join_battle(&mut self, id: u32, name: String) {
		if let Some(battle) = self.battles.get_mut(&id) {
			battle.members.insert(name.clone());
			self.user_battle.insert(name, id);
		} else {
			tracing::debug!(id, name, "JOINEDBATTLE for unknown battle");
		}
	}

	pub fn leave_battle(&mut self, id: u32, name: &str) {
		if let Some(battle) = self.battles.get_mut(&id) {
			battle.members.remove(name);
		}
		self.user_battle.remove(name);
	}

	/// What entering a room makes true before the server has said so.
	///
	/// A status is only ever told of the room it was sent in, and nothing says
	/// when it stops being true, so what anyone was told to be doing is the last
	/// room's. And we are here, watching: the server's own count of us follows
	/// its own tick, and until then the room reads one player too many.
	pub fn arrive(&mut self, id: u32) {
		for user in self.users.values_mut() {
			user.battle_status = None;
		}
		let Some(me) = self.me.clone() else {
			return;
		};
		let Some(battle) = self.battles.get_mut(&id) else {
			return;
		};
		if battle.members.insert(me.clone()) {
			battle.spectator_count += 1;
		}
		self.user_battle.insert(me, id);
	}

	/// The battle we are in, if it is still on the list.
	pub fn my_room_mut(&mut self) -> Option<&mut Battle> {
		let id = self.my_battle.as_ref()?.id;
		self.battles.get_mut(&id)
	}

	/// Drops the room-only details (bots, start boxes, join queue) the server stops updating once we leave.
	pub fn forget_room_details(&mut self, id: u32) {
		if let Some(battle) = self.battles.get_mut(&id) {
			battle.bots.clear();
			battle.start_rects.clear();
			battle.queue.clear();
		}
	}

	/// Battles ordered by player count, most populated first.
	pub fn battles_by_players(&self) -> Vec<&Battle> {
		let mut battles: Vec<&Battle> = self.battles.values().collect();
		battles.sort_by(|a, b| {
			b.player_count()
				.cmp(&a.player_count())
				.then_with(|| a.id.cmp(&b.id))
		});
		battles
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn with_tags(tags: &[(&str, &str)]) -> MyBattle {
		let mut room = MyBattle::new(1, "0".into(), "pw".into());
		room.set_script_tags(
			tags.iter()
				.map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
				.collect(),
		);
		room
	}

	#[test]
	fn mutators_are_read_in_load_order_up_to_the_first_gap() {
		let sum = "ab".repeat(64);
		let room = with_tags(&[
			("game/mutator1", "Second v1"),
			("game/mutator0", "First v1"),
			("game/mutator0checksum", &sum),
			("game/mutator3", "After a gap v1"),
			("game/modoptions/startmetal", "1000"),
		]);
		assert_eq!(
			room.mutators(),
			[
				Mutator {
					name: "First v1".into(),
					checksum: Some(sum),
					source: None,
					date: None,
					track: None,
				},
				Mutator {
					name: "Second v1".into(),
					checksum: None,
					source: None,
					date: None,
					track: None,
				},
			]
		);
	}

	#[test]
	fn an_empty_name_ends_the_list_and_a_malformed_checksum_is_none() {
		let room = with_tags(&[
			("game/mutator0", "Only v1"),
			("game/mutator0checksum", &"AB".repeat(64)),
			("game/mutator1", ""),
			("game/mutator2", "Unread v1"),
		]);
		assert_eq!(
			room.mutators(),
			[Mutator {
				name: "Only v1".into(),
				checksum: None,
				source: None,
				date: None,
				track: None,
			}]
		);
		assert!(with_tags(&[]).mutators().is_empty());
	}

	#[test]
	fn a_host_that_offers_or_loads_mutators_speaks_the_protocol() {
		assert!(with_tags(&[("game/mutatorhost", "0.4.0")]).hosts_mutators());
		assert!(with_tags(&[("game/mutatoroffer0", "sphere-spawner")]).hosts_mutators());
		assert!(with_tags(&[("game/mutator0", "tiny maps v1")]).hosts_mutators());
		assert!(
			!with_tags(&[("game/mutatoroffer0", ""), ("game/modoptions/x", "1")]).hosts_mutators()
		);
	}

	#[test]
	fn a_pin_is_a_repository_and_a_whole_commit_and_nothing_else() {
		let sha = "9108a17078f79d09925edc305ec83bc06c3a7cb3";
		let room = with_tags(&[
			("game/mutator0", "dev-sphere-spawner-9108a17078f7.sdd"),
			(
				"game/mutator0source",
				&format!("github:dev/sphere-spawner@{sha}"),
			),
			("game/mutator0date", "2025-10-05T13:32:09Z"),
		]);
		let mutator = &room.mutators()[0];
		assert_eq!(
			mutator.source,
			Some(GitPin {
				repo: "dev/sphere-spawner".into(),
				commit: sha.into(),
			})
		);
		assert_eq!(mutator.date.as_deref(), Some("2025-10-05T13:32:09Z"));
		for not_one in [
			format!("dev/sphere-spawner@{sha}"),
			format!("gitlab:dev/sphere-spawner@{sha}"),
			"github:dev/sphere-spawner@main".to_owned(),
			"github:dev/sphere-spawner@9108a17".to_owned(),
			format!("github:dev/sphere-spawner@{}", sha.to_uppercase()),
			format!("github:dev/../x@{sha}"),
			format!("github:../x@{sha}"),
			format!("github:dev/x/y@{sha}"),
			format!("github:https://github.com/dev/x@{sha}"),
		] {
			assert_eq!(GitPin::parse(&not_one), None, "{not_one}");
		}
	}

	/// The branch a host says a mutator follows, read only when it is a
	/// plain branch name: a host cannot steer a check with a path.
	#[test]
	fn a_mutators_track_is_read_when_plain() {
		let track = |value: &str| {
			with_tags(&[("game/mutator0", "Mod v1"), ("game/mutator0track", value)])
				.mutators()
				.remove(0)
				.track
		};
		assert_eq!(track("release"), Some("release".into()));
		assert_eq!(track("feature/x-1.2"), Some("feature/x-1.2".into()));
		assert_eq!(track("a b"), None);
		assert_eq!(track("../x"), None);
		assert_eq!(track(""), None);
		// A commit hash is not a branch: GitHub would compare it with itself.
		assert_eq!(track("9108a17078f79d09925edc305ec83bc06c3a7cb3"), None);
		assert_eq!(track("9108a17"), None);
		assert_eq!(track("9108a17x"), Some("9108a17x".into()), "not all hex");
	}
}
