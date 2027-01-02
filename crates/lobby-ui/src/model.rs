//! Serialisable views of the core state. Field names are camelCase on the wire;
//! integers that JSON carries as numbers are typed `number` for TypeScript.
//!
//! # Why this is still JSON
//!
//! Measured on a full server, 2026-08-30: a login snapshot of 1750 users and
//! 280 battles is 547 KiB and encodes in about 3 ms release; a steady-state
//! delta is 131 bytes, batched at 50 ms. The snapshot is paid once per login or
//! webview reload, and nothing else here is hot.
//!
//! A binary format would not obviously help, and could hurt. The front end
//! keeps its state in Solid stores, which take plain objects and `reconcile`
//! them; FlatBuffers hands out accessors over a buffer, so those objects would
//! have to be built in hand-written JavaScript instead of by `JSON.parse`,
//! which is native. Zero copy only pays if the components read the accessors
//! directly, which is a different front end from this one.
//!
//! Tauri can carry bytes (`InvokeResponseBody::Raw`) whenever that changes.
//! Take a profile first.

use std::collections::BTreeMap;

use lobby_core::{
	Battle, Bot, GameRoster, GameSeat, Intent, LobbyState, MyBattle, OptionChange, Parties,
	Proposal, StartRect, User, VoteState,
};
use serde::{Deserialize, Serialize};
use spring_protocol::{BattleStatus, Sync, UserStatus};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Phase {
	Connecting,
	AwaitingLogin,
	Loading,
	Ready,
}

impl From<lobby_core::Phase> for Phase {
	fn from(phase: lobby_core::Phase) -> Self {
		match phase {
			lobby_core::Phase::Connecting => Self::Connecting,
			lobby_core::Phase::AwaitingLogin => Self::AwaitingLogin,
			lobby_core::Phase::Loading => Self::Loading,
			lobby_core::Phase::Ready => Self::Ready,
		}
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SyncView {
	Bot,
	Synced,
	Unsynced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BattleStatusView {
	pub ready: bool,
	pub team: u8,
	pub ally_team: u8,
	pub player: bool,
	pub handicap: u8,
	pub sync: SyncView,
	pub side: u8,
}

impl From<BattleStatus> for BattleStatusView {
	fn from(s: BattleStatus) -> Self {
		Self {
			ready: s.ready,
			team: s.team,
			ally_team: s.ally_team,
			player: s.player,
			handicap: s.handicap,
			sync: match s.sync {
				Sync::Bot => SyncView::Bot,
				Sync::Synced => SyncView::Synced,
				Sync::Unsynced => SyncView::Unsynced,
			},
			side: s.side,
		}
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UserStatusView {
	pub in_game: bool,
	pub away: bool,
	pub rank: u8,
	pub moderator: bool,
	pub bot: bool,
}

impl From<UserStatus> for UserStatusView {
	fn from(s: UserStatus) -> Self {
		Self {
			in_game: s.in_game,
			away: s.away,
			rank: s.rank,
			moderator: s.moderator,
			bot: s.bot,
		}
	}
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UserView {
	pub name: String,
	pub country: String,
	#[ts(type = "number | null")]
	pub user_id: Option<u64>,
	pub lobby_client: String,
	pub status: UserStatusView,
	pub battle_status: Option<BattleStatusView>,
	/// The room the user is in.
	pub battle_id: Option<u32>,
}

impl UserView {
	pub fn new(user: &User, battle_id: Option<u32>) -> Self {
		Self {
			name: user.name.clone(),
			country: user.country.clone(),
			user_id: user.user_id,
			lobby_client: user.lobby_client.clone(),
			status: user.status.into(),
			battle_status: user.battle_status.map(Into::into),
			battle_id,
		}
	}
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BotView {
	pub name: String,
	pub owner: String,
	pub status: BattleStatusView,
	pub team_colour: u32,
	pub ai: String,
	/// What the AI has been told about itself. Empty when nobody has said: a
	/// room on the server hears it from the host as it happens, and never what
	/// was said before it was joined.
	pub options: BTreeMap<String, String>,
}

impl From<&Bot> for BotView {
	fn from(bot: &Bot) -> Self {
		Self {
			name: bot.name.clone(),
			owner: bot.owner.clone(),
			status: bot.status.into(),
			team_colour: bot.team_colour,
			ai: bot.ai.clone(),
			options: bot.options.clone().unwrap_or_default(),
		}
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StartRectView {
	pub ally_team: u8,
	pub left: u16,
	pub top: u16,
	pub right: u16,
	pub bottom: u16,
}

impl StartRectView {
	pub fn new(ally_team: u8, rect: StartRect) -> Self {
		Self {
			ally_team,
			left: rect.left,
			top: rect.top,
			right: rect.right,
			bottom: rect.bottom,
		}
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LayoutView {
	pub teams: u32,
	pub team_size: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BattleView {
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
	/// Sorted; includes the host bot and spectators.
	pub members: Vec<String>,
	pub spectator_count: u32,
	pub player_count: u32,
	pub layout: Option<LayoutView>,
	pub bots: Vec<BotView>,
	pub start_rects: Vec<StartRectView>,
	/// Spectators waiting for a seat, first in line first. Only our own
	/// room's is known; every other room's is empty.
	pub queue: Vec<String>,
}

impl From<&Battle> for BattleView {
	fn from(b: &Battle) -> Self {
		Self {
			id: b.id,
			founder: b.founder.clone(),
			ip: b.ip.clone(),
			port: b.port,
			max_players: b.max_players,
			passworded: b.passworded,
			locked: b.locked,
			map_hash: b.map_hash.clone(),
			map_name: b.map_name.clone(),
			engine_name: b.engine_name.clone(),
			engine_version: b.engine_version.clone(),
			title: b.title.clone(),
			game_name: b.game_name.clone(),
			members: b.members.iter().cloned().collect(),
			spectator_count: b.spectator_count,
			player_count: b.player_count() as u32,
			layout: b.layout.map(|l| LayoutView {
				teams: l.teams,
				team_size: l.team_size,
			}),
			bots: b.bots.values().map(BotView::from).collect(),
			start_rects: b
				.start_rects
				.iter()
				.map(|(ally, rect)| StartRectView::new(*ally, *rect))
				.collect(),
			queue: b.queue.clone(),
		}
	}
}

impl From<&LobbyState> for FriendsView {
	fn from(state: &LobbyState) -> Self {
		Self {
			friends: state.friends.iter().cloned().collect(),
			requests: state.friend_requests.iter().cloned().collect(),
			sent: state.friend_requests_sent.iter().cloned().collect(),
			ignored: state.ignored.iter().cloned().collect(),
		}
	}
}

impl From<&Parties> for PartiesView {
	fn from(parties: &Parties) -> Self {
		let view = |(id, party): (&String, &lobby_core::Party)| PartyView {
			id: id.clone(),
			members: party.members.clone(),
			invited: party.invited.clone(),
		};
		let ours = |id: &String| parties.mine.as_ref() == Some(id);
		Self {
			mine: parties.known.iter().find(|(id, _)| ours(id)).map(view),
			invites: parties
				.known
				.iter()
				.filter(|(id, party)| !ours(id) && !party.members.is_empty())
				.map(view)
				.collect(),
		}
	}
}

/// What a vote would do, when the room can tell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum ProposalView {
	/// A modoption change — this is what the tweak diff hangs off.
	SetOption {
		key: String,
		value: String,
	},
	Other,
}

impl From<&Proposal> for ProposalView {
	fn from(proposal: &Proposal) -> Self {
		match proposal {
			Proposal::SetOption { key, value } => ProposalView::SetOption {
				key: key.clone(),
				value: value.clone(),
			},
			Proposal::Other => ProposalView::Other,
		}
	}
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct VoteView {
	pub command: String,
	pub by: Option<String>,
	pub proposal: ProposalView,
	pub yes: u32,
	pub yes_needed: u32,
	pub no: u32,
	pub no_needed: u32,
	pub remaining_secs: u32,
}

impl From<&VoteState> for VoteView {
	fn from(vote: &VoteState) -> Self {
		Self {
			command: vote.command.clone(),
			by: vote.by.clone(),
			proposal: (&vote.proposal).into(),
			yes: vote.yes,
			yes_needed: vote.yes_needed,
			no: vote.no,
			no_needed: vote.no_needed,
			remaining_secs: vote.remaining_secs,
		}
	}
}

/// A modoption that changed while we watched — one side of a diff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OptionChangeView {
	#[ts(type = "number")]
	pub seq: u64,
	pub key: String,
	pub from: String,
	pub to: String,
	pub by: Option<String>,
	/// When we saw it, in Unix seconds by our clock.
	#[ts(type = "number")]
	pub at: u64,
}

impl From<&OptionChange> for OptionChangeView {
	fn from(change: &OptionChange) -> Self {
		Self {
			seq: change.seq,
			key: change.key.clone(),
			from: change.from.clone(),
			to: change.to.clone(),
			by: change.by.clone(),
			at: change.at,
		}
	}
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MyBattleView {
	/// Who SPADS says is bossing the room, when it has said.
	pub boss: Option<String>,
	/// How the room balances itself: `off`, `on`, `advanced`. `null` where the
	/// room has not said, which is not the same as `off`: a host without BAR's
	/// BarManager plugin never reports it.
	pub auto_balance: Option<String>,
	/// The SPADS preset the room runs under (`team`, `ffa`, `coop`, `duel`,
	/// `tourney`, `custom`), `null` where the room has not said.
	pub preset: Option<String>,
	pub id: u32,
	pub game_hash: String,
	/// Lowercase script-tag keys (`game/modoptions/tweakdefs`, `game/hosttype`, …).
	pub script_tags: BTreeMap<String, String>,
	pub vote: Option<VoteView>,
	/// Modoption changes seen this session, oldest first.
	pub history: Vec<OptionChangeView>,
	/// What the player has asked for here; the seat bar draws it against the
	/// server's word. Never remembered past this room.
	pub intent: IntentView,
	/// The ready our newest request asks for, while the server still shows
	/// otherwise. Drawn at once as on its way; the server's word is still
	/// what is true.
	pub ready_on_its_way: Option<bool>,
	/// The seat our newest request asks for, likewise.
	pub seat_on_its_way: Option<SeatOnItsWayView>,
	/// When the status we last asked for leaves, in Unix milliseconds, while
	/// the flood window holds it: the room takes five changes in eight
	/// seconds. Drawn as a hairline draining along the pending segment.
	#[ts(type = "number | null")]
	pub held_until_ms: Option<u64>,
	/// Whether the server has finished telling us the room as found. Until it
	/// has, the room's AIs and seats may simply not have arrived yet.
	pub settled: bool,
	/// Who the game running in this room started with; `null` with no game.
	pub game_roster: Option<GameRosterView>,
	/// What the room says to whoever joins it, a line per paragraph. Empty
	/// when it has nothing to say.
	pub welcome: Vec<String>,
}

/// Who a running game started with, as far as we saw. The room's own AIs and
/// seats say who is there now, and teiserver takes a leaver's AIs off the lobby
/// while they play on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GameRosterView {
	pub bots: Vec<BotView>,
	pub player_count: u32,
	/// One per seated member.
	pub seat_handicaps: Vec<u8>,
	/// The AI in `bots` is read off the room's title: nobody saw it.
	pub guessed: bool,
	/// The people it started with; `null` until that is known, which in a game
	/// found under way is when the host has named them.
	pub seats: Option<Vec<GameSeatView>>,
}

/// Someone a running game started with, as they were at its start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GameSeatView {
	pub name: String,
	/// The room's ally team.
	pub ally_team: u32,
	#[ts(type = "number | null")]
	pub user_id: Option<u64>,
	/// The host's skill tag for them, as sent (`[14.61]`).
	pub skill: Option<String>,
}

impl From<&GameSeat> for GameSeatView {
	fn from(seat: &GameSeat) -> Self {
		Self {
			name: seat.name.clone(),
			ally_team: seat.ally_team,
			user_id: seat.user_id,
			skill: seat.skill.clone(),
		}
	}
}

impl From<&GameRoster> for GameRosterView {
	fn from(roster: &GameRoster) -> Self {
		Self {
			bots: roster.bots.iter().map(BotView::from).collect(),
			player_count: roster.player_count,
			seat_handicaps: roster.seat_handicaps.clone(),
			guessed: roster.guessed,
			seats: roster
				.seats
				.as_ref()
				.map(|seats| seats.iter().map(GameSeatView::from).collect()),
		}
	}
}

/// A cluster of autohosts with a room free to take: somewhere to host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HostChoice {
	/// The manager that runs it, `Host[EU6]`; a bot hosting on its own under
	/// its own name.
	pub cluster: String,
	/// Round trip to its nearest machine; `null` where none answered yet.
	pub rtt_ms: Option<u32>,
}

/// The posture a request of ours asks for: a seat on an ally team, or none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SeatOnItsWayView {
	pub player: bool,
	/// Meaningful for a player; zero for a spectator.
	pub ally_team: u8,
}

impl From<lobby_core::SeatOnItsWay> for SeatOnItsWayView {
	fn from(seat: lobby_core::SeatOnItsWay) -> Self {
		Self {
			player: seat.player,
			ally_team: seat.ally_team,
		}
	}
}

/// What the player has asked for in a room (`lobby_core::Intent`). Readying
/// is a way of playing: both ready intents are seats too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum IntentView {
	Spectate,
	Play,
	/// Ready on a seat; the server's own unready ends it as `Play`.
	Ready,
	/// Ready for the next game, kept through the server's own unreadies
	/// until it starts.
	ReadyNext,
}

impl From<Intent> for IntentView {
	fn from(intent: Intent) -> Self {
		match intent {
			Intent::Spectate => Self::Spectate,
			Intent::Play => Self::Play,
			Intent::Ready => Self::Ready,
			Intent::ReadyNext { .. } => Self::ReadyNext,
		}
	}
}

impl From<&MyBattle> for MyBattleView {
	fn from(my: &MyBattle) -> Self {
		Self {
			boss: my.boss.clone(),
			auto_balance: my.auto_balance.clone(),
			preset: my.preset.clone(),
			id: my.id,
			game_hash: my.game_hash.clone(),
			script_tags: my.script_tags.clone(),
			vote: my.vote.as_ref().map(VoteView::from),
			history: my.history.iter().map(OptionChangeView::from).collect(),
			intent: my.intent.into(),
			ready_on_its_way: my.ready_on_its_way,
			seat_on_its_way: my.seat_on_its_way.map(Into::into),
			held_until_ms: my.held_until_ms,
			settled: my.settled,
			game_roster: my.game_roster.as_ref().map(GameRosterView::from),
			welcome: my.welcome.clone(),
		}
	}
}

/// What of a room's engine, game and map this machine already has.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ContentView {
	pub engine: bool,
	pub game: bool,
	pub map: bool,
	/// The app rejoined this room by itself, and fetches nothing for it
	/// before the player does something in it.
	pub held: bool,
}

/// A room with nobody else in it.
///
/// The same shapes the online room draws, so the front end cannot tell them
/// apart -- and a field added to `BattleView` for one has to be answered for
/// the other before this compiles, which is what keeps the two from drifting.
///
/// It is carried whole rather than as a stream of small changes. The room is
/// one person, a handful of AIs and a map of settings; replacing it outright
/// costs little and removes every question about what a partial update means.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SkirmishView {
	pub battle: BattleView,
	pub my: MyBattleView,
	/// The local player. The AIs are `battle.bots`, as they are online.
	pub users: Vec<UserView>,
	pub me: String,
	pub content: ContentView,
}

/// The room's game is running; the script password stays in the runtime.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GameRunningView {
	pub id: u32,
	pub ip: String,
	pub port: u16,
	/// Whether SPADS already has us in this game: we were in the room when it
	/// started, or have connected to it since (`midGameSpecLevel` adds anyone
	/// who does as a spectator). Until then `!joinas` can still put us in on
	/// someone's ID; after, SPADS refuses it as `already been added`.
	pub added: bool,
	/// Whom we play alongside once `!joinas` has put us in on their ID: empty
	/// until the host has said who is on it, `None` while we only watch.
	pub playing_with: Option<Vec<String>>,
	/// Who left the game with nobody on their ID since, as the host said when
	/// we walked in: whom `!joinas` can still stand in for.
	pub vacated: Vec<VacancyView>,
}

/// A seat somebody left in the running game, drawn as their ghost.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct VacancyView {
	pub name: String,
	/// The room's team a teammate from the game sits on; `None` where the
	/// whole team has gone.
	pub ally_team: Option<u32>,
}

impl From<lobby_core::spads::Vacancy> for VacancyView {
	fn from(seat: lobby_core::spads::Vacancy) -> Self {
		Self {
			name: seat.name,
			ally_team: seat.ally_team,
		}
	}
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "camelCase")]
#[ts(export)]
pub enum EngineStatus {
	#[default]
	Idle,
	Running {
		/// The engine's process id, when it still has one.
		///
		/// `Option` because a reaped child has none, and because it is only
		/// ever a hint: what it is for is finding the game's window, which may
		/// not exist yet while the engine is loading.
		#[ts(type = "number | null")]
		pid: Option<u32>,
		/// Whether it plays a replay rather than a game, which leaves the
		/// room's own game free to start.
		replay: bool,
	},
	Exited {
		code: Option<i32>,
	},
}

/// Why an alert was raised, so the front end can honour the setting for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum AlertKind {
	PrivateMessage,
	Mention,
	FriendOnline,
	GameEnded,
	Vote,
	GameStarting,
	Ring,
	/// Raised by the front end, which holds the button that answers it.
	FriendRequest,
	/// An invitation into a party, somebody joining ours, and where ours
	/// went. Raised by the front end, which holds the buttons.
	Party,
}

/// A pr-downloader run, and how far along it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "camelCase")]
#[ts(export)]
pub enum DownloadStatus {
	#[default]
	Idle,
	Running {
		/// What was asked for, for the label.
		what: String,
		#[ts(type = "number")]
		current: u64,
		#[ts(type = "number")]
		total: u64,
	},
	Failed {
		what: String,
		reason: String,
	},
	Done {
		what: String,
	},
}

/// A multi-line battle-room paste, and how far it has got. Worth a banner
/// rather than a toast: paced under SPADS's counters a paste can take a
/// minute, and a pane that sits still for a minute reads as nothing
/// happening.
///
/// Progress is what the host has answered, not what left the socket: as boss
/// the whole paste is gone in seconds while SPADS is still chewing through
/// the tweak blobs. It is measured in bytes rather than lines, since a
/// 16 KB tweak costs the host far more than a `!bSet a 1`, and a bar that
/// stepped the same for both stalled on the blobs. No time estimate: the
/// host's pace is not ours to know, and a wrong number is worse than none.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "camelCase")]
#[ts(export)]
pub enum PasteStatus {
	#[default]
	Idle,
	Running {
		/// Lines handed to the scheduler, after skipping.
		total: u32,
		/// Lines that have left the socket.
		sent: u32,
		/// Lines the host will answer: the `!` and `$` commands among `total`.
		commands: u32,
		/// Commands the host has answered so far.
		applied: u32,
		/// Settings dropped because the room already had them.
		skipped: u32,
		/// Bytes across all the commands.
		work: u32,
		/// Bytes across the commands answered so far.
		done: u32,
	},
	Done {
		total: u32,
		commands: u32,
		applied: u32,
		skipped: u32,
		/// Stopped by the reader; what had not left was dropped.
		cancelled: bool,
	},
}

/// Everything the front end mirrors, whole: each server's session, and what
/// belongs to this machine rather than to any of them.
///
/// `Default` is "nothing has happened yet", which is what a test that cares
/// about one field wants and what a fresh start is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Snapshot {
	/// One per server there is a session with, or a retry pending for.
	pub servers: Vec<ServerSnapshot>,
	pub engine: EngineStatus,
	pub download: DownloadStatus,
	pub paste: PasteStatus,
	/// The skirmish room, which outlives a session rather than belonging to
	/// one: it is still there after a logout, a dropped connection or a
	/// reloaded window.
	pub skirmish: Option<Box<SkirmishView>>,
	/// The way into each server that worked last, by lowercased host. The
	/// machine's memory rather than a session's, so it is here logged out too.
	pub ways: BTreeMap<String, String>,
	/// The room's content as last told (`Delta::Content`), and what it was
	/// held to (`Delta::ContentCheck`), so a reloaded window keeps them.
	pub content: Option<ContentView>,
	pub content_check: ContentCheckView,
}

/// One server's session.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ServerSnapshot {
	/// Which server: its host, lowercased.
	pub server: String,
	pub phase: Option<Phase>,
	/// Seconds until the runtime tries the last credentials again on its
	/// own, while it means to; `None` when it does not — connected, logged
	/// out, or never logged in. A count, not a moment: the runtime's clock
	/// is not the window's.
	#[ts(type = "number | null")]
	pub retry_in: Option<u64>,
	pub me: Option<String>,
	pub users: Vec<UserView>,
	pub battles: Vec<BattleView>,
	pub my_battle: Option<MyBattleView>,
	pub game_running: Option<GameRunningView>,
	/// Channels we are in. Chat lines are not replayed — a reload keeps
	/// whichever backlog the front end still holds — but membership is, so the
	/// channel list is right the moment the window comes back.
	pub channels: Vec<ChannelView>,
	pub friends: FriendsView,
	/// `None` on a server that has no parties, which is how the window
	/// knows to offer none there.
	pub parties: Option<PartiesView>,
	/// [`LobbyState::tells_ais`], for whoever plans a load into our room.
	#[serde(skip)]
	#[ts(skip)]
	pub tells_ais: bool,
}

/// One party: ours, or one that asked us in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PartyView {
	/// The server's name for it, which answering an invitation takes.
	pub id: String,
	/// In the order the server named them.
	pub members: Vec<String>,
	/// Asked in, and yet to answer.
	pub invited: Vec<String>,
}

/// The party we are in and the ones asking us in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PartiesView {
	pub mine: Option<PartyView>,
	/// Oldest first. An invitation is listed once somebody in its party is
	/// named: the lines that say who asked come after the invitation itself.
	pub invites: Vec<PartyView>,
}

/// Who we are friends with, and who is waiting on an answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FriendsView {
	pub friends: Vec<String>,
	pub requests: Vec<String>,
	/// Who we asked this session, while no answer has come.
	pub sent: Vec<String>,
	/// Who the server no longer relays anything from.
	pub ignored: Vec<String>,
}

impl Snapshot {
	/// The room we are in, with the session it is on. There is one at most,
	/// across every server.
	pub fn room(&self) -> Option<(&ServerSnapshot, &MyBattleView)> {
		self.servers
			.iter()
			.find_map(|server| Some((server, server.my_battle.as_ref()?)))
	}

	/// The session a caller from before there were several servers means by
	/// "the" session: the one whose room we are in, else the first.
	pub fn session(&self) -> Option<&ServerSnapshot> {
		self.room()
			.map(|(server, _)| server)
			.or_else(|| self.servers.first())
	}
}

impl ServerSnapshot {
	/// A server there is no session with (yet), under its id.
	pub fn disconnected(server: impl Into<String>) -> Self {
		Self {
			server: server.into(),
			..Self::default()
		}
	}

	/// Users sorted by name and battles by id, so two snapshots of one state are equal.
	pub fn from_state(
		server: impl Into<String>,
		state: &LobbyState,
		game_running: Option<GameRunningView>,
	) -> Self {
		let mut users: Vec<UserView> = state
			.users
			.values()
			.map(|u| UserView::new(u, state.user_battle.get(&u.name).copied()))
			.collect();
		users.sort_by(|a, b| a.name.cmp(&b.name));
		let mut battles: Vec<BattleView> = state.battles.values().map(BattleView::from).collect();
		battles.sort_by_key(|b| b.id);
		Self {
			server: server.into(),
			phase: state.phase.map(Into::into),
			// Only the runtime knows; it fills this in.
			retry_in: None,
			me: state.me.clone(),
			users,
			battles,
			my_battle: state.my_battle.as_ref().map(MyBattleView::from),
			game_running,
			channels: state
				.channels
				.values()
				.map(|channel| ChannelView {
					name: channel.name.clone(),
					members: channel.members.iter().cloned().collect(),
					topic_author: channel.topic_author.clone(),
				})
				.collect(),
			friends: FriendsView::from(state),
			parties: state.parties.as_ref().map(PartiesView::from),
			tells_ais: state.tells_ais(),
		}
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ChatKind {
	Chat,
	/// `SAIDBATTLEEX`: host announcements and `/me` lines.
	Announcement,
	Private,
	/// `SAIDEX`: an emote, written as an action rather than speech.
	Emote,
	/// Said by the app rather than by anyone on the server.
	System,
	/// A greeting: the server's message of the day on every connect, or a
	/// room's welcome on every join. There to scroll back to, but it never
	/// counts as unread.
	Motd,
	/// Host chatter the room already shows in its own form: the
	/// `BarManager|{…}` side-channel, parsed into room state by the time it
	/// gets here, and the host's greeting on every join, which names only the
	/// preset. Showing either is a debugging choice.
	Machine,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ChatLine {
	#[ts(type = "number")]
	pub seq: u64,
	/// Where this was said. `#battle` is the room we are in, `@name` is a
	/// private conversation, and anything else is a channel — which cannot
	/// collide, because teiserver only accepts `\w+` as a channel name.
	pub room: String,
	pub from: String,
	pub text: String,
	pub kind: ChatKind,
	/// Whether this line names us. Decided here rather than in the front end
	/// because this is where we know who we are, and because a name match is
	/// the kind of thing that deserves a test.
	pub mention: bool,
	/// Unix seconds when this reached us. The protocol carries no time of its
	/// own, so it is stamped on arrival — near enough for reading a backlog,
	/// and honest about being our clock rather than the sender's.
	#[ts(type = "number")]
	pub at: u64,
}

/// The room key for the battle we are in.
pub const BATTLE_ROOM: &str = "#battle";

/// Where the server's own words go: the message of the day, and anything it
/// broadcasts. They belong in a room you can scroll back through rather than
/// in a toast that disappears.
pub const SERVER_ROOM: &str = "#server";

/// Where a skirmish room's own lines go: what the console answered, and what
/// changing a setting did. Cannot collide with a channel, which teiserver only
/// lets be `\w+`.
pub const SKIRMISH_ROOM: &str = "#skirmish";

/// The room key for a private conversation with someone.
pub fn private_room(user: &str) -> String {
	format!("@{user}")
}

/// A channel we are in, as the front end needs it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ChannelView {
	pub name: String,
	pub members: Vec<String>,
	pub topic_author: Option<String>,
}

/// One line of the server's channel directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ChannelSummaryView {
	pub name: String,
	pub members: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum NoticeLevel {
	Info,
	Warning,
	Error,
}

/// One part of the room's content here held to the hash the room announced
/// for it: the engine's checksum of the archive and what it uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "verdict", rename_all = "camelCase")]
#[ts(export)]
pub enum CheckView {
	/// Being read; a large game takes seconds.
	Checking,
	/// The same files the room plays, by the hash both sides announce.
	Same { hash: u32 },
	/// Ours and the room's, as the room writes them.
	Differs { ours: u32, room: u32 },
	/// Could not be told, and why.
	Unchecked { why: String },
}

/// The room's game and map here held to its hashes. `None` for a part that
/// is not here, or that the room announced no hash for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ContentCheckView {
	pub game: Option<CheckView>,
	pub map: Option<CheckView>,
	/// What the room loads on top of its game, in load order; empty for a
	/// room that loads nothing.
	pub mutators: Vec<MutatorView>,
}

/// A mutator the room loads: whether it is here, and, where its host
/// announced a checksum, this copy held to it. The engine checks a mutator
/// against nothing, so this is the only thing that does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MutatorView {
	/// What the room loads it by: the name inside it, or for one built from
	/// a commit, the build's file name.
	pub name: String,
	/// What to call it: the name inside it where this copy is here to read.
	pub title: String,
	/// What it says it does, from its `modinfo.lua`, where this copy is here
	/// to read and says anything.
	pub description: Option<String>,
	pub here: bool,
	pub check: Option<CheckView>,
	/// `github:owner/repo@<commit>` for one built from a commit.
	pub source: Option<String>,
	/// When that commit was made, as the host announced it.
	pub date: Option<String>,
	/// What it is remembered by for one lobby: its commit pin, or its name.
	pub key: String,
	/// Where it stands with the player.
	pub standing: StandingView,
	/// The programs and archives its build left out, as its tree names
	/// them; the engine would never have loaded them.
	pub left_out: Vec<String>,
}

/// Where a mutator stands with the player: it runs, inside the sandbox or
/// not; it asks, and why; or GitHub is being asked about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export)]
pub enum StandingView {
	Trusted { sandboxed: bool },
	Asks { why: WhyView, text: String },
	Checking,
}

/// Why a mutator asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum WhyView {
	/// Its repository is not allowed.
	Repo,
	/// Its repository is, one commit at a time, and this commit is new.
	Commit,
	/// Loaded by name, from no repository.
	Unpinned,
	/// Not on its branch, or GitHub could not be asked.
	Branch,
}

/// What a modded game of one set of mods left changed of the player's
/// settings, against what its launch gave it: one entry of Settings >
/// Modded games.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ModSetView {
	/// The set's directory name: what a fold-in or a discard names.
	pub id: String,
	/// The game it ran on, by name, when that is not BAR.
	pub game: Option<String>,
	/// The repositories, sorted; a mod with none as `name:<name>`.
	pub repos: Vec<String>,
	/// The mods as the host loaded them last time, in its order.
	pub order: Vec<String>,
	/// When the game these changes are from ended, RFC 3339.
	pub at: String,
	pub engine: Vec<KeyChange>,
	pub widgets: Vec<WidgetChange>,
	/// The widgets' settings that differ, as many as are shown.
	pub settings: Vec<SettingChange>,
	/// How many more settings differ than are shown.
	pub settings_more: u32,
	/// The keybind profiles' lines that differ.
	pub keybinds: Option<TextChange>,
	/// The hotkeys' (`uikeys.txt`) lines that differ.
	pub hotkeys: Option<TextChange>,
	/// The blueprints' lines that differ.
	pub blueprints: Option<TextChange>,
}

/// Which of a modded game's changes to fold into the player's own settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FoldKinds {
	pub engine: bool,
	/// Widgets turned on or off.
	pub widgets: bool,
	/// Widgets' settings.
	pub settings: bool,
	pub keybinds: bool,
	pub hotkeys: bool,
	pub blueprints: bool,
}

/// One key's value after a modded game against before it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct KeyChange {
	pub key: String,
	/// `None` for a key the game added.
	pub before: Option<String>,
	pub after: String,
	/// A number or a boolean, which may fold into the open settings. A
	/// string could be a path or an address: shown, never folded.
	pub plain: bool,
}

/// A widget a modded game turned on or off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WidgetChange {
	pub widget: String,
	/// What the game turned it to.
	pub on: bool,
}

/// One of a widget's settings a modded game set to something its launch
/// did not: a number, a switch or a single word, at its place in the
/// widget's data. Settings that are text -- chat history, players' names --
/// never cross either way and stay with the set of mods.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SettingChange {
	pub widget: String,
	/// The setting's place in the widget's data, its keys joined by `.`.
	pub key: String,
	/// `None` for a setting the game added.
	pub before: Option<String>,
	pub after: String,
}

/// A file's lines a modded game added and removed, whatever their order,
/// as many of each as are shown, and how many more there are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TextChange {
	pub added: Vec<String>,
	pub removed: Vec<String>,
	pub more: u32,
}

/// One change to apply to the mirrored state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
	tag = "type",
	content = "data",
	rename_all = "camelCase",
	rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum Delta {
	Phase(Option<Phase>),
	/// The runtime's next attempt at the last credentials moved: armed after
	/// a drop or a refusal, or called off. See `Snapshot::retry_in`.
	RetryIn(#[ts(type = "number | null")] Option<u64>),
	UserAdded(UserView),
	UserRemoved {
		name: String,
	},
	UserStatus {
		name: String,
		status: UserStatusView,
	},
	BattleOpened(BattleView),
	BattleClosed {
		id: u32,
	},
	BattleInfo {
		id: u32,
		spectator_count: u32,
		locked: bool,
		map_hash: String,
		map_name: String,
	},
	BattleTitle {
		id: u32,
		title: String,
	},
	BattleLayout {
		id: u32,
		layout: LayoutView,
	},
	/// The room's join queue, whole, first in line first.
	BattleQueue {
		id: u32,
		names: Vec<String>,
	},
	Member {
		id: u32,
		name: String,
		joined: bool,
	},
	/// Nobody's status holds any more: they were told of the last room.
	StatusesForgotten,
	MemberStatus {
		name: String,
		status: BattleStatusView,
		team_colour: u32,
	},
	/// `bot == None` removes it.
	Bot {
		id: u32,
		name: String,
		bot: Option<BotView>,
	},
	/// `rect == None` removes it.
	StartRect {
		ally_team: u8,
		rect: Option<StartRectView>,
	},
	ScriptTags {
		set: Vec<(String, String)>,
		removed: Vec<String>,
	},
	/// One modoption's current value, plus the change that produced it.
	ModOption {
		key: String,
		value: String,
		change: Option<OptionChangeView>,
	},
	Vote(Option<VoteView>),
	/// Whether the room's engine, game and map are installed here.
	Content(ContentView),
	/// Whether the room's game and map here are the ones it plays.
	ContentCheck(ContentCheckView),
	MyBattle(Option<MyBattleView>),
	/// The room with no server behind it, whole. `None` when there is none.
	Skirmish(Option<Box<SkirmishView>>),
	GameRunning(Option<GameRunningView>),
	/// How long a room's game had already been going when we walked into it.
	/// The only statement of a game's age this protocol carries.
	GameStartedAgo {
		id: u32,
		#[ts(type = "number")]
		seconds: u64,
	},
	Engine(EngineStatus),
	Chat(ChatLine),
	/// A channel we are in was added, changed, or removed (`None`).
	Channel {
		name: String,
		channel: Option<ChannelView>,
	},
	/// The server's channel directory, replaced whole.
	Directory(Vec<ChannelSummaryView>),
	/// The friend list and pending requests, replaced whole.
	Friends(FriendsView),
	/// Our party and the invitations into others, replaced whole.
	Parties(PartiesView),
	/// How a content download is going.
	Download(DownloadStatus),
	/// How a multi-line paste is going.
	Paste(PasteStatus),
	/// Every remembered way into a server, replaced whole. See `Snapshot::ways`.
	Ways(BTreeMap<String, String>),
	/// Something worth interrupting the reader for. The front end decides
	/// whether to raise it, since only it knows whether anyone is looking.
	Alert {
		kind: AlertKind,
		text: String,
	},
	Notice {
		level: NoticeLevel,
		text: String,
	},
	/// The sandbox refused another game than BAR: said with the way on,
	/// running that game outside the sandbox.
	SandboxRefused {
		label: String,
		text: String,
	},
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", content = "data", rename_all = "camelCase")]
#[ts(export)]
pub enum UiMessage {
	/// Boxed: a snapshot dwarfs a delta batch, and this enum is moved per message.
	Snapshot(Box<Snapshot>),
	/// One server's session over again, in place of whatever was held of it:
	/// what a login ends in. Every other server's is left as it was, so one
	/// server coming back does not send a second one's two thousand users.
	Session(Box<ServerSnapshot>),
	/// A run of changes from one source: `server`'s session, or with `None`
	/// this machine's own — the engine, a download, a skirmish.
	Deltas {
		server: Option<String>,
		deltas: Vec<Delta>,
	},
}
