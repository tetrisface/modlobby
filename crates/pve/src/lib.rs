//! What a PvE lobby setup scores, before anyone plays it.
//!
//! The pve.bar stats service already answers this for a game in progress — the
//! in-game widget at `Widgets/widgets-extra/gui_pve_stats` posts the map, the
//! modoptions and the encounter to it and shows a challenge score, a win
//! chance and where the setup sits among games people have actually played.
//!
//! A lobby knows all of that before the game starts, which is when it is
//! useful: this is the number that answers "is this room going to be a
//! massacre" while there is still time to change it.
//!
//! The room's player names go along, as the widget sends them, so the service
//! can answer with each person's own PvE record; the estimate itself is for a
//! generic team and does not use who is present. Nothing at all is sent for a
//! room that is not PvE.
//!
//! The widget reaches the service over plain HTTP because the engine's Lua has
//! no TLS. The same CloudFront distribution answers over TLS, and this is Rust
//! with rustls in the room, so this asks over `https://` -- the settings of a
//! room are nobody's secret, but there is no reason to send them in the clear.
//!
//! The HTTP client is handed in, not built here: modlobby has one client for
//! everything it asks BAR, so that every request carries the same name and
//! shares one connection pool.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ts_rs::TS;

mod hardest;
mod listing;

pub use hardest::{
	BestClear, ClearList, ClearSetup, FamilyClears, FamilyProgress, HARDEST_CLEARS_ENDPOINT,
	Hardest, HardestClears, ListedClear, SetupSetting, SetupTweak, is_family_name, is_replay_id,
};
pub use listing::{HOLD_FOR, LIVE_GAMES_ENDPOINT, Listed, ListedScore, Listings, Room};

/// The service the in-game widget talks to (`include/remote.lua:16-18`),
/// over TLS rather than the widget's plain HTTP.
pub const ENDPOINT: &str = "https://d29i3oohxql6zz.cloudfront.net/api/v1/stats";

/// The request body limit the widget documents for this service.
///
/// Worth knowing because a heavily modded room gets close to it: the biggest
/// room in a real presets file on this machine serialises to 237 KiB, of which
/// 233 KiB is base64 tweak Lua. The settings are what the service matches on,
/// so they cannot simply be dropped — but a room that would not fit is worth
/// saying so about rather than sending and reading back a bare 413.
pub const BODY_LIMIT: usize = 256 * 1024;

/// Which PvE opponent a room is set up against.
///
/// The widget reads this from the LuaAI on each team; a lobby reads it from
/// the AI names in the room, which is the same string before the game starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum AiType {
	Raptors,
	Scavengers,
	Barbarian,
}

impl AiType {
	/// What the service calls it.
	pub fn as_str(self) -> &'static str {
		match self {
			AiType::Raptors => "Raptors",
			AiType::Scavengers => "Scavengers",
			AiType::Barbarian => "Barbarian",
		}
	}
}

/// The AI families the service names, by the exact engine `shortName` a bot
/// carries (`ADDBOT`'s AI field, which the start script passes on as the AI's
/// short name). This is the service's own table, `rust-api/src/data/opponent.rs`,
/// and a test there reads this file to keep the two in step: edit both.
///
/// The two scenario controllers, each a mode of its own:
const SCENARIO_FAMILIES: &[(&str, AiType)] = &[
	("RaptorsAI", AiType::Raptors),
	("ScavengersAI", AiType::Scavengers),
];

/// Every family the service named when this build was cut: BARbarians,
/// host-built builds of them, and BAR's own Lua practice bots. Used only to
/// label the panel; what a room *is* comes from the service, which names new
/// families from its replays (its AI family registry) without a lobby release.
const SKIRMISH_FAMILIES: &[&str] = &[
	"BARb",
	"SMRTBARb",
	"Barb3",
	"Barb4",
	"RR03Barb4",
	"TwTBarb3",
	"BARb3",
	"BARbAggressor",
	"SimpleAI",
	"SimpleDefenderAI",
	"SimpleConstructorAI",
	"ReaperAI",
	"FelAI",
	"Nightmare",
	"STAI",
	"KAJxAI",
	"DevilBot",
	"BattleBlitzAI2",
	"Apex",
];

/// Slots that are not opponents, mirroring the service's registry: `NullAI` is
/// an idle slot. A room whose only AIs are these is not a PvE room.
const NOT_OPPONENTS: &[&str] = &["NullAI"];

/// What a room is set up against, read from the exact AI names in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opponent {
	/// The mode the service wants on the wire.
	pub kind: AiType,
	/// The one family every opponent slot shares, when the slots agree and
	/// the service names it; `None` for a mixture or a stranger. The panel
	/// header shows it, so a room of `SMRTBARb` is never labelled BARb.
	pub family: Option<String>,
	/// Every slot as reported, in room order. These go along so the service
	/// decides what the room is: a lobby reports, it does not guess.
	pub names: Vec<String>,
}

/// The opponent a room's AI names describe, if there is one to ask about.
///
/// A scenario controller names its mode; two of them name none, because the
/// service declines mixed scenarios and there is no one mode to ask under.
/// Any other room with an opponent AI in it is a skirmish and is asked about
/// as `Barbarian`, strangers included: the service admits new families as
/// their games accumulate, so a lobby that only asked about names it already
/// knew would need a release for every new AI. Until the service knows one,
/// it answers with the stranger's name instead of a number.
pub fn opponent(ai_names: &[String]) -> Option<Opponent> {
	let names: Vec<String> = ai_names
		.iter()
		.map(|name| name.trim().to_owned())
		.filter(|name| !name.is_empty())
		.collect();
	let scenario = |family: &str| names.iter().any(|name| name == family);
	let raptors = scenario("RaptorsAI");
	let scavengers = scenario("ScavengersAI");
	let skirmish = names
		.iter()
		.any(|name| !NOT_OPPONENTS.contains(&name.as_str()));
	let kind = match (raptors, scavengers) {
		(true, false) => AiType::Raptors,
		(false, true) => AiType::Scavengers,
		(true, true) => return None,
		(false, false) if skirmish => AiType::Barbarian,
		(false, false) => return None,
	};
	let known = |name: &str| {
		SKIRMISH_FAMILIES.contains(&name)
			|| SCENARIO_FAMILIES.iter().any(|(family, _)| *family == name)
	};
	let mut distinct: Vec<&str> = names.iter().map(String::as_str).collect();
	distinct.sort_unstable();
	distinct.dedup();
	let family = match distinct.as_slice() {
		[only] if known(only) => Some((*only).to_owned()),
		_ => None,
	};
	Some(Opponent {
		kind,
		family,
		names,
	})
}

/// The scenario a room's title names, as [`opponent`] reads its controller:
/// `NuttyB CE Raptors | Coop` is `RaptorsAI`. For a room shaped for one team
/// against AI with none in it yet, where the title is all there is to go on.
/// Naming both names neither, as two controllers do.
pub fn titled(title: &str) -> Option<Opponent> {
	let title = title.to_lowercase();
	let named = |stem: &str| {
		title
			.split(|c: char| !c.is_alphanumeric())
			.any(|word| word.starts_with(stem))
	};
	let controller = match (named("raptor"), named("scav")) {
		(true, false) => "RaptorsAI",
		(false, true) => "ScavengersAI",
		_ => return None,
	};
	opponent(&[controller.to_owned()])
}

/// What the room is, as the service wants to hear it.
#[derive(Debug, Clone, Serialize)]
pub struct Ask {
	/// Which game this is, so the service can list it as one being played.
	///
	/// The service records a live game only when a stats request names one
	/// (`handlers/stats.rs`, `get_stats_observed`): 32 hex characters, or the
	/// request is scored and nothing more. The in-game widget sends the
	/// engine's `GameID`; a lobby has none before launch, so it sends
	/// [`lobby_game_id`] instead.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub game_id: Option<String>,
	pub ai_type: &'static str,
	pub map: String,
	pub game_settings: BTreeMap<String, String>,
	pub encounter_context: Encounter,
	/// Everyone in the room, players and watchers alike, so each gets their
	/// own row; the service answers only for names it knows.
	pub player_names: Vec<String>,
	/// Always `true` from a lobby. The service's own words: "Lobby clients set
	/// this so transient empty player lists do not expand to every historical
	/// player for the setting." Without it, every ask has the service compute
	/// player stats for everyone who ever played the setup.
	pub player_filter_requested: bool,
}

/// A game id for a room that has not started: stable for the room's life, so
/// every ask from every client in it lands on the same live row.
///
/// Derived, not random, from what identifies the room on its server: host,
/// battle id and founder. The same shape the service accepts for the engine's
/// own id (32 lowercase hex), and different from it, so the widget's row for
/// the game that follows is a second row and this one ages out on its own.
pub fn lobby_game_id(host: &str, battle_id: u32, founder: &str) -> String {
	let digest = Sha256::digest(format!("modlobby:{host}:{battle_id}:{founder}").as_bytes());
	// 16 bytes as 32 hex digits; sha2 gives the bytes and no hex formatter.
	digest
		.iter()
		.take(16)
		.map(|byte| format!("{byte:02x}"))
		.collect()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct Encounter {
	pub human_team_size: u32,
	/// Seats on the human side, filled or not: [`human_team_capacity`]. The
	/// service scores the room a second time as if every one were taken and
	/// lists both, so the battle list can say what a filling lobby is heading
	/// for. `None` for a game in progress, which takes no one new.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub human_team_capacity: Option<u32>,
	/// Only meaningful for BARbarians: repeated raptor or scavenger slots are
	/// one controller and do not make the game harder, which the widget notes
	/// in as many words.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub enemy_ai_count: Option<u32>,
	/// The exact engine name of every opponent slot, one entry each, the same
	/// slots `enemy_ai_count` counts. The service classifies the opponent from
	/// these; without them it assumes the mode's usual family and says so.
	#[serde(skip_serializing_if = "Vec::is_empty")]
	pub enemy_ai_names: Vec<String>,
	/// Each of those slots' BARb profile (`easy`, `medium`, `hard`,
	/// `hard_aggressive`), same order, `null` where the host has not said one:
	/// [`enemy_ai_profiles`]. A room of easy bots is another opponent, and
	/// without these the service scores it as `hard`.
	#[serde(skip_serializing_if = "Vec::is_empty")]
	pub enemy_ai_profiles: Vec<Option<String>>,
	/// One income multiplier per seated human, `1.0` being no handicap.
	///
	/// Not optional in practice. The service derives its `Player Handicap`
	/// column from the average of these, and a governed column it cannot
	/// derive is a *missing* column rather than a defaulted one — which
	/// suppresses the difficulty estimate entirely. Sending an empty list is
	/// how a request comes back with a histogram, a closest match, and no
	/// score at all.
	#[serde(skip_serializing_if = "Vec::is_empty")]
	pub human_player_income_multipliers: Vec<f64>,
	/// One income multiplier per BARbarian, `1.0` being no handicap.
	///
	/// The Barbarian counterpart of the list above, and just as necessary:
	/// the service derives its `Barbarian Handicap` column from these, and
	/// without them every BARbarian room comes back unplaced — a histogram,
	/// a closest match, and no score. Meaningless for raptors and scavengers,
	/// which have no per-slot handicap, so it stays empty for them.
	#[serde(skip_serializing_if = "Vec::is_empty")]
	pub enemy_ai_income_multipliers: Vec<f64>,
	/// The room's ally teams as its start script will number them
	/// ([`ally_teams`]). The service resolves each one's start box from these
	/// and the room's `mapmetadata_*` modoptions, the way the game enforces
	/// it, and scores how the boxes sit. Empty when the room's seating is not
	/// known (a game in progress keeps only a head count), which leaves the
	/// boxes out of the score rather than guessing them.
	#[serde(skip_serializing_if = "Vec::is_empty")]
	pub ally_teams: Vec<AllyTeam>,
}

/// One ally team of a room, numbered as its start script numbers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct AllyTeam {
	/// Seated humans on this ally team. Spectators sit on none.
	pub human_players: u32,
	/// AI slots on this ally team: the opponent on an ally team without
	/// humans, allies beside them.
	pub ais: u32,
	/// The room's start rectangle for this ally team, if it has one.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub start_rect: Option<StartRect>,
}

/// A start rectangle in the lobby's 0-200 coordinates (`ADDSTARTRECT`), z down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct StartRect {
	pub left: u16,
	pub top: u16,
	pub right: u16,
	pub bottom: u16,
}

/// A room's ally teams as its start script will number them.
///
/// The ally team numbers the room's humans and AIs sit on, sorted and
/// renumbered without gaps -- what this lobby's own start scripts do
/// (`lan::Room::host_script`) and what the replays the service learned from
/// carry -- each with the rectangle the room gives that ally team's lobby
/// number. A rectangle on an ally team nobody sits on is not part of the game.
pub fn ally_teams(
	human_ally_teams: impl IntoIterator<Item = u8>,
	ai_ally_teams: impl IntoIterator<Item = u8>,
	start_rect: impl Fn(u8) -> Option<StartRect>,
) -> Vec<AllyTeam> {
	let humans: Vec<u8> = human_ally_teams.into_iter().collect();
	let ais: Vec<u8> = ai_ally_teams.into_iter().collect();
	let mut sides: Vec<u8> = humans.iter().chain(&ais).copied().collect();
	sides.sort_unstable();
	sides.dedup();
	let count = |slots: &[u8], side: u8| slots.iter().filter(|ally| **ally == side).count() as u32;
	sides
		.into_iter()
		.map(|side| AllyTeam {
			human_players: count(&humans, side),
			ais: count(&ais, side),
			start_rect: start_rect(side),
		})
		.collect()
}

/// How many humans a room seats once it is full.
///
/// PvE puts every human on one ally team, so a full team is the room's team
/// size (SPADS' `teamSize`, from `s.battle.teams`), not teams times team size:
/// the other team is the AI's. Capped by the room's player limit, and taken
/// from that alone when SPADS has not said its shape. Never fewer than the
/// players already seated -- a room over its own size is full as it is -- and
/// a limit of 0, which a LAN room may announce, means just that.
pub fn human_team_capacity(team_size: Option<u32>, max_players: u32, seated: u32) -> u32 {
	let limit = match team_size {
		Some(size) if size > 0 => size.min(max_players),
		_ => max_players,
	};
	limit.max(seated)
}

/// The income multiplier a seated player's handicap amounts to.
///
/// `MYBATTLESTATUS` carries handicap as a percentage in bits 11-17; the
/// service works in multipliers, and derives the column as the average of
/// `(multiplier - 1) * 100` — so a room where nobody is handicapped is a list
/// of `1.0`, which is not the same thing as no list at all.
pub fn income_multiplier(handicap_percent: u8) -> f64 {
	1.0 + f64::from(handicap_percent) / 100.0
}

/// What a room's opponents were told to play, from each one's options: nothing
/// at all when no profile is known, which is every room without a BARb in it.
pub fn enemy_ai_profiles<'a>(
	options: impl IntoIterator<Item = &'a BTreeMap<String, String>>,
) -> Vec<Option<String>> {
	let profiles: Vec<Option<String>> = options
		.into_iter()
		.map(|options| {
			options
				.get("profile")
				.filter(|said| !said.is_empty())
				.cloned()
		})
		.collect();
	if profiles.iter().all(Option::is_none) {
		return Vec::new();
	}
	profiles
}

/// How far the win chance can be trusted, as the service measured it on its
/// own newest games: a level, roughly how many points the chance is good to,
/// and what makes the evidence thin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Confidence {
	/// `high`, `medium` or `low`.
	pub level: String,
	pub plus_minus_points: f64,
	pub reasons: Vec<ConfidenceReason>,
}

/// One thing that makes the evidence thin, in lobby terms.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ConfidenceReason {
	/// `rare_option`, `rare_option_value`, `rare_map`, `rare_map_at_team_size`,
	/// `rare_tweaks`, `rare_team_size`, `thin_evidence` or `borrowed_estimate`.
	pub kind: String,
	/// The option (`key=value`), map or AI it is about, when there is one to name.
	pub detail: Option<String>,
	/// Games the service learned that part from.
	pub games: Option<u32>,
}

/// The service's confidence, read field by field: its keys are snake_case and a
/// missing or malformed one leaves the panel without a label, never an error.
fn confidence(held: Option<&serde_json::Value>) -> Option<Confidence> {
	let held = held?;
	Some(Confidence {
		level: held.get("level")?.as_str()?.to_owned(),
		plus_minus_points: held.get("plus_minus_points")?.as_f64()?,
		reasons: held
			.get("reasons")
			.and_then(serde_json::Value::as_array)
			.map(|reasons| {
				reasons
					.iter()
					.filter_map(|reason| {
						Some(ConfidenceReason {
							kind: reason.get("kind")?.as_str()?.to_owned(),
							detail: reason
								.get("detail")
								.and_then(serde_json::Value::as_str)
								.map(str::to_owned),
							games: reason
								.get("games")
								.and_then(serde_json::Value::as_u64)
								.and_then(|games| u32::try_from(games).ok()),
						})
					})
					.collect()
			})
			.unwrap_or_default(),
	})
}

/// What the room scores.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Score {
	/// 0-34, rated for a room of regular players, so it does not depend on who usually plays the setup; higher is harder. Rated apart from the win chance, so not `34 * (1 - win chance)`.
	/// `None` when the service could not place this setup.
	pub challenge: Option<f64>,
	/// The same setup with every human seat taken
	/// ([`Encounter::human_team_capacity`]); the seated figures again for a
	/// full room. `None` for a game in progress, a seat count the service could
	/// not score, and a service that predates it.
	pub full: Option<SizeScore>,
	/// The setup at every team size from one player to the seat count, so a
	/// join or a leave can be shown before the room is asked about again.
	/// Empty whenever `full` is `None`, and from a service that predates it.
	pub sizes: Vec<SizeScore>,
	/// How many players were seated when this was asked: which entry of
	/// `sizes` the figures above restate. Filled in by [`Service`].
	pub seated: Option<u32>,
	/// The Player Handicap the service derived for this ask
	/// ([`player_handicap`]): every entry of `sizes` assumes it, so a room
	/// whose seated players average to another one needs asking again.
	pub handicap: Option<f64>,
	/// Where that sits among games actually played, 0-100.
	pub percentile: Option<f64>,
	/// Estimated chance the average room that plays this setup wins, 0-1.
	pub win_chance: Option<f64>,
	/// Eligible games behind the model. Not a confidence score, and the widget
	/// is at pains to say so.
	pub evidence_games: Option<f64>,
	/// How far `win_chance` can be trusted; `None` from a service that does
	/// not measure it yet.
	pub confidence: Option<Confidence>,
	/// Set when the room uses settings the service has not catalogued, so the
	/// numbers are best-effort rather than an exact match.
	pub best_effort: bool,
	/// The service had not read the room's tweak files when it answered, so
	/// every figure leaves them out. Asked again some seconds later, it answers
	/// with figures that count them. `false` from a service that predates it.
	pub tweaks_pending: bool,
	/// When the newest game behind these numbers was played, as the service's
	/// ISO timestamp: how fresh its data is, which the widget shows as "Data".
	pub data_until: Option<String>,
	/// When the oldest game behind these numbers was played.
	pub data_since: Option<String>,
	/// The opponent the room was scored against, as the service names it.
	pub ai_type: String,
	/// The one AI family the room's slots share, as the service classified
	/// it: `BARb`, `SMRTBARb`, `RaptorsAI`. `None` when the service could not
	/// settle on one, which `degradation` then explains, or from a service
	/// that predates the field.
	pub ai_family: Option<String>,
	/// Eligible played games by challenge score, lowest bar first.
	pub histogram: Vec<Bin>,
	pub total_games: u32,
	pub matched: Matched,
	pub degradation: Option<Degradation>,
	pub completeness: Option<Completeness>,
	/// One per name the service knows, in the service's order.
	pub players: Vec<Player>,
	/// Names the service has never seen play.
	pub unresolved_players: Vec<String>,
	pub setup: Option<SetupContext>,
	pub setting_hash: Option<String>,
	/// Which model release produced the numbers.
	pub contract_hash: Option<String>,
}

/// The room's figures at one human team size.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SizeScore {
	/// Human players this entry is scored with.
	pub players: u32,
	/// 0-34, as [`Score::challenge`].
	pub challenge: f64,
	/// As [`Score::win_chance`].
	pub win_chance: f64,
	/// As [`Score::percentile`]: "Harder than".
	pub percentile: Option<f64>,
	/// The model saw almost no games with this many players, so the figure
	/// extrapolates past its data: an uncertain projection.
	pub uncertain: bool,
}

/// The service's Player Handicap for these multipliers: the average of
/// `(multiplier - 1) * 100`, to one decimal, exactly as it derives the column.
/// `None` for no seated players or a multiplier it would refuse.
pub fn player_handicap(multipliers: &[f64]) -> Option<f64> {
	if multipliers.is_empty()
		|| multipliers
			.iter()
			.any(|value| !value.is_finite() || *value < 0.0)
	{
		return None;
	}
	let average = multipliers
		.iter()
		.map(|value| (value - 1.0) * 100.0)
		.sum::<f64>()
		/ multipliers.len() as f64;
	Some((average * 10.0).round() / 10.0)
}

/// One bar of the service's difficulty histogram.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(
	default,
	rename_all(serialize = "camelCase", deserialize = "snake_case")
)]
#[ts(export, rename_all = "camelCase")]
pub struct Bin {
	pub lower_bound: f64,
	pub upper_bound: f64,
	pub games: u32,
	pub wins: u32,
}

/// Which recorded setting the setting-specific figures describe.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Matched {
	/// `exact`, `closest` or `not_found`; empty when the service did not say.
	pub status: String,
	/// `similar` or `raw_fallback` for a closest match; empty otherwise.
	pub method: String,
	pub similarity: Option<f64>,
	pub difference_count: u32,
	/// Differences the service keeps out of `diffs`: tweak payloads and such.
	pub hidden_differences: u32,
	pub diffs: Vec<Diff>,
}

/// One lobby field where the room and the matched setting disagree.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Diff {
	pub column: String,
	pub current: String,
	pub closest: String,
}

/// Why the answer is weaker than a fully governed one.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(
	default,
	rename_all(serialize = "camelCase", deserialize = "snake_case")
)]
#[ts(export, rename_all = "camelCase")]
pub struct Degradation {
	/// `unknown_modoptions`, `unsupported_modoptions`, or one of the four
	/// that mean the room was not scored at all: `unsupported_ai_family`,
	/// `mixed_ai_families`, `unknown_ai_family`, and `endless_mode` (a
	/// Raptors or Scavengers room with endless on has no win condition).
	pub reason: String,
	pub unknown_setting_count: u32,
	pub unknown_setting_names: Vec<String>,
	pub unsupported_setting_names: Vec<String>,
	/// The AI names the service could not place, when the reason is
	/// `unknown_ai_family`.
	pub unknown_ai_names: Vec<String>,
	/// How far the room's AI is from a win chance of its own, when the reason
	/// is `unsupported_ai_family` and the service counts it.
	pub ai_family_progress: Option<FamilyProgress>,
}

/// How much of the service's setting catalogue the request covered.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(
	default,
	rename_all(serialize = "camelCase", deserialize = "snake_case")
)]
#[ts(export, rename_all = "camelCase")]
pub struct Completeness {
	pub provided_hash_columns: u32,
	pub defaulted_hash_columns: u32,
	pub missing_hash_columns: u32,
	pub total_hash_columns: u32,
	pub unknown_setting_count: u32,
	pub derived_hash_column_names: Vec<String>,
	/// The BARb difficulty assumed for the bots nobody said one of: they were
	/// set up before we joined, or never told and play the engine's own.
	pub assumed_ai_profile: Option<String>,
}

/// One person's PvE record, as the service keeps it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(
	default,
	rename_all(serialize = "camelCase", deserialize = "snake_case")
)]
#[ts(export, rename_all = "camelCase")]
pub struct Player {
	pub player_id: u32,
	pub player_name: String,
	pub setup_experience: SetupExperience,
	pub accomplishments: Accomplishments,
	pub awards: Awards,
}

/// A player's record on the setting the service actually served.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(
	default,
	rename_all(serialize = "camelCase", deserialize = "snake_case")
)]
#[ts(export, rename_all = "camelCase")]
pub struct SetupExperience {
	pub clears: u32,
	/// The highest per-game enemy count cleared among the setting's variants;
	/// absent when none, which must not read as zero.
	pub max_defeated: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(
	default,
	rename_all(serialize = "camelCase", deserialize = "snake_case")
)]
#[ts(export, rename_all = "camelCase")]
pub struct Accomplishments {
	pub participation: Participation,
	pub encounters: Encounters,
	pub personal_bests: PersonalBests,
	pub challenges: Challenges,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(
	default,
	rename_all(serialize = "camelCase", deserialize = "snake_case")
)]
#[ts(export, rename_all = "camelCase")]
pub struct Participation {
	pub games_played: u32,
	pub victories: u32,
	pub distinct_maps_played: u32,
}

/// Enemies credited on wins: the lobby's configured count, not kills.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(
	default,
	rename_all(serialize = "camelCase", deserialize = "snake_case")
)]
#[ts(export, rename_all = "camelCase")]
pub struct Encounters {
	// The service counts in u64; as a TS number, which is what the figure is.
	#[ts(type = "number")]
	pub raptor_queens_defeated: u64,
	#[ts(type = "number")]
	pub scavenger_bosses_defeated: u64,
	#[ts(type = "number")]
	pub barbarian_ais_defeated: u64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(
	default,
	rename_all(serialize = "camelCase", deserialize = "snake_case")
)]
#[ts(export, rename_all = "camelCase")]
pub struct PersonalBests {
	pub max_queens_one_victory: u32,
	pub max_bosses_one_victory: u32,
	pub max_barbarian_ais_one_victory: u32,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(
	default,
	rename_all(serialize = "camelCase", deserialize = "snake_case")
)]
#[ts(export, rename_all = "camelCase")]
pub struct Challenges {
	pub challenge_20_clears: u32,
	pub challenge_25_clears: u32,
	pub challenge_30_clears: u32,
	pub highest_challenge_cleared: Option<f64>,
	/// The player's clears per histogram bar, aligned with [`Score::histogram`].
	pub clear_histogram: Vec<u32>,
	/// The player's eligible games per histogram bar, aligned the same way, so
	/// a bar can show how often they won there. Empty from a service that
	/// predates it: the bars then fall back to clears alone.
	pub play_histogram: Vec<u32>,
	/// The player's hardest clears in this mode, hardest first, each with its
	/// replay; the first is the game behind `highest_challenge_cleared`. Empty
	/// from a service that predates them.
	pub best_clears: Vec<BestClear>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(
	default,
	rename_all(serialize = "camelCase", deserialize = "snake_case")
)]
#[ts(export, rename_all = "camelCase")]
pub struct Awards {
	pub most_killed: MostKilled,
}

/// Times the player ranked first in fighting-unit value destroyed.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct MostKilled {
	pub raptors: u32,
	pub scavengers: u32,
	pub barbarians: u32,
}

/// Which setting every player's `setup_experience` describes.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(
	default,
	rename_all(serialize = "camelCase", deserialize = "snake_case")
)]
#[ts(export, rename_all = "camelCase")]
pub struct SetupContext {
	/// `exact`, `similar` or `raw_fallback`.
	pub source: String,
	/// The served setting's own per-game enemy count.
	pub encounter_count: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
	#[error("this room is not a PvE setup")]
	NotPve,
	#[error("this room's settings are {size} KiB, past the {limit} KiB the service takes")]
	TooBig { size: usize, limit: usize },
	#[error("pve stats did not answer within {0:?}")]
	Timeout(Duration),
	#[error("pve stats: {0}")]
	Request(String),
	#[error("pve stats answered {0}")]
	Status(u16),
	/// Someone else is being answered. A Lambda at its concurrency limit says
	/// 429, and a room full of clients asking at once is exactly how it gets
	/// there; when the service names a wait, that wait is kept.
	#[error("pve stats is busy")]
	Throttled { retry_after: Option<Duration> },
	#[error("pve stats answered with something unexpected: {0}")]
	Answer(String),
}

impl Error {
	/// Whether asking again could reasonably go differently.
	///
	/// The service is a Lambda behind CloudFront, and a Lambda nobody has
	/// asked for a while takes some twenty seconds to wake up. The first
	/// question of the evening can therefore run out the clock — CloudFront's
	/// as well as ours — while the answer is being prepared, and by the time
	/// that failure comes back the function is warm and the same question
	/// takes half a second. Timeouts, dropped connections, gateway errors and
	/// a busy signal are all that story. A rejected request or an unreadable
	/// answer is not: asking the same thing again would get the same thing.
	pub fn retryable(&self) -> bool {
		match self {
			Error::Timeout(_) | Error::Request(_) | Error::Throttled { .. } => true,
			Error::Status(code) => (500..600).contains(code),
			Error::NotPve | Error::TooBig { .. } | Error::Answer(_) => false,
		}
	}
}

/// How long to keep asking a service that may still be waking up.
///
/// The in-game widget's own policy is a 30-second deadline per attempt and a
/// doubling pause between attempts starting at two seconds; this is that with
/// fewer attempts, because a lobby panel showing dots for a minute and a half
/// has stopped being useful.
#[derive(Debug, Clone, Copy)]
pub struct Patience {
	/// The deadline for one attempt, connection and answer included.
	pub attempt: Duration,
	/// How many attempts at most; only retryable failures use the extra ones.
	pub attempts: u32,
	/// The pause before the second attempt; each later one waits twice as long.
	pub first_pause: Duration,
	/// Spreads a pause so a room's clients do not retry in lockstep.
	pub jitter: fn(Duration) -> Duration,
}

impl Patience {
	/// Widget parity on the deadline, three attempts: a cold start that
	/// outruns the first attempt is warm by the second.
	pub const DEFAULT: Self = Self {
		attempt: Duration::from_secs(30),
		attempts: 3,
		first_pause: Duration::from_secs(2),
		jitter: jittered,
	};

	/// The scheduled pause before the given attempt, `None` once there are
	/// no more.
	pub fn pause_before(self, attempt: u32) -> Option<Duration> {
		if attempt < 2 || attempt > self.attempts {
			return None;
		}
		Some(self.first_pause * 2u32.pow(attempt - 2))
	}

	/// How long to wait before the given attempt after the given failure,
	/// `None` when there is no point or no attempt left.
	///
	/// A wait the service named is kept as it is; a pause of our own is
	/// jittered.
	pub fn pause_after(self, failed: &Error, attempt: u32) -> Option<Duration> {
		let scheduled = self.pause_before(attempt).filter(|_| failed.retryable())?;
		Some(match failed {
			Error::Throttled {
				retry_after: Some(said),
			} => *said,
			_ => (self.jitter)(scheduled),
		})
	}
}

/// The longest wait a `Retry-After` is taken at its word for.
pub const RETRY_AFTER_CAP: Duration = Duration::from_secs(30);

/// A pause somewhere between three quarters and five quarters of itself.
///
/// Enough to keep a room's clients from retrying in lockstep, sourced from
/// the clock's nanoseconds because that is all the randomness this needs.
pub fn jittered(pause: Duration) -> Duration {
	let nanos = std::time::SystemTime::now()
		.duration_since(std::time::UNIX_EPOCH)
		.map(|since| since.subsec_nanos())
		.unwrap_or(0);
	let spread = f64::from(nanos % 1000) / 1000.0;
	pause.mul_f64(0.75 + spread * 0.5)
}

/// No jitter: a pause as scheduled, for tests that want to know.
pub fn exact(pause: Duration) -> Duration {
	pause
}

/// The wait a `Retry-After` header names, in the seconds form only, capped.
pub fn retry_after(value: Option<&str>) -> Option<Duration> {
	let seconds: u64 = value?.trim().parse().ok()?;
	Some(Duration::from_secs(seconds).min(RETRY_AFTER_CAP))
}

/// Reads the numbers out of whatever the service replied.
///
/// Every field is optional on purpose. The service is a moving target, older
/// deployments omit things, and a missing number should leave a blank in the
/// panel rather than turn the whole answer into an error.
pub fn read(body: &serde_json::Value) -> Score {
	let number = |parent: &str, key: &str| -> Option<f64> { body.get(parent)?.get(key)?.as_f64() };
	let text = |parent: &str, key: &str| -> Option<String> {
		Some(body.get(parent)?.get(key)?.as_str()?.to_owned())
	};
	let closest = body
		.get("closest_matches")
		.and_then(|held| held.get(0))
		.cloned()
		.unwrap_or_default();
	let degradation: Option<Degradation> = typed(body.get("degradation"));
	Score {
		challenge: number("difficulty_histogram", "current_difficulty"),
		full: body.get("full_team").and_then(size_score),
		sizes: body
			.get("team_sizes")
			.and_then(serde_json::Value::as_array)
			.map(|entries| entries.iter().filter_map(size_score).collect())
			.unwrap_or_default(),
		// Known to whoever asked, not to the answer: `Service` fills them in.
		seated: None,
		handicap: None,
		percentile: number("difficulty_histogram", "current_percentile"),
		win_chance: number("difficulty_estimate", "player_win_probability"),
		evidence_games: number("difficulty_estimate", "evidence_games"),
		confidence: confidence(
			body.get("difficulty_estimate")
				.and_then(|held| held.get("confidence")),
		),
		best_effort: degradation
			.as_ref()
			.is_some_and(|held| held.reason == "unknown_modoptions"),
		tweaks_pending: body
			.get("tweak_content_pending")
			.and_then(serde_json::Value::as_bool)
			.unwrap_or(false),
		data_until: text("source_window", "latest_replay_time"),
		data_since: text("source_window", "earliest_replay_time"),
		// Known to whoever asked, not to the answer: `Service` fills it in.
		ai_type: String::new(),
		ai_family: body
			.get("ai_family")
			.and_then(serde_json::Value::as_str)
			.map(str::to_owned),
		histogram: typed(
			body.get("difficulty_histogram")
				.and_then(|held| held.get("bins")),
		)
		.unwrap_or_default(),
		total_games: number("difficulty_histogram", "total_games").unwrap_or(0.0) as u32,
		matched: Matched {
			status: body
				.get("match_status")
				.and_then(serde_json::Value::as_str)
				.unwrap_or_default()
				.to_owned(),
			method: closest
				.get("match_method")
				.and_then(serde_json::Value::as_str)
				.unwrap_or_default()
				.to_owned(),
			similarity: closest
				.get("similarity")
				.and_then(serde_json::Value::as_f64),
			difference_count: closest
				.get("difference_count")
				.and_then(serde_json::Value::as_u64)
				.unwrap_or(0) as u32,
			hidden_differences: closest
				.get("hidden_diff_summary")
				.and_then(|held| held.get("total"))
				.and_then(serde_json::Value::as_u64)
				.unwrap_or(0) as u32,
			diffs: closest
				.get("display_diffs")
				.and_then(serde_json::Value::as_array)
				.map(|diffs| diffs.iter().filter_map(diff).collect())
				.unwrap_or_default(),
		},
		degradation,
		completeness: typed(body.get("request_completeness")),
		players: typed::<Vec<Player>>(body.get("players"))
			.unwrap_or_default()
			.into_iter()
			.map(with_checked_clears)
			.collect(),
		unresolved_players: typed(body.get("unresolved_player_names")).unwrap_or_default(),
		setup: typed(body.get("setup_experience_context")),
		setting_hash: body
			.get("setting_hash")
			.and_then(serde_json::Value::as_str)
			.map(str::to_owned),
		contract_hash: text("difficulty_estimate", "difficulty_target_sha256"),
	}
}

/// A player whose best clears all carry a replay id; any other is dropped.
fn with_checked_clears(mut player: Player) -> Player {
	player
		.accomplishments
		.challenges
		.best_clears
		.retain(|clear| is_replay_id(&clear.game_id));
	player
}

/// One of the service's per-size figures (`full_team`, `team_sizes`), or
/// nothing when it lacks a size, a finite challenge or a finite win chance.
/// The challenge is rated apart from the win chance, so neither stands in for
/// the other.
fn size_score(held: &serde_json::Value) -> Option<SizeScore> {
	let finite = |key: &str| held.get(key)?.as_f64().filter(|value| value.is_finite());
	Some(SizeScore {
		players: u32::try_from(held.get("human_team_size")?.as_u64()?).ok()?,
		challenge: finite("challenge")?,
		win_chance: finite("player_win_probability")?,
		percentile: finite("percentile"),
		uncertain: held
			.get("uncertain")
			.and_then(serde_json::Value::as_bool)
			.unwrap_or(false),
	})
}

/// A piece of the answer as a type, or nothing when it is absent or not the
/// shape expected -- a blank in the panel, never an error.
fn typed<T: serde::de::DeserializeOwned>(value: Option<&serde_json::Value>) -> Option<T> {
	serde_json::from_value(value?.clone()).ok()
}

/// One of the service's `display_diffs`, its two values as the widget shows
/// them: a missing value is a dash, a nested one is not spelled out.
fn diff(held: &serde_json::Value) -> Option<Diff> {
	fn shown(value: Option<&serde_json::Value>) -> String {
		match value {
			None | Some(serde_json::Value::Null) => "-".to_owned(),
			Some(serde_json::Value::String(text)) if text.is_empty() => "-".to_owned(),
			Some(serde_json::Value::String(text)) => text.clone(),
			Some(serde_json::Value::Bool(flag)) => flag.to_string(),
			Some(serde_json::Value::Number(number)) => number.to_string(),
			Some(_) => "<complex>".to_owned(),
		}
	}
	let column = held.get("column")?.as_str()?;
	// Tweak payloads and the AI type are differences in name only; the widget
	// keeps them out of the table too.
	let folded = column.to_ascii_lowercase();
	if folded == "ai_type" || folded.starts_with("tweakdefs") || folded.starts_with("tweakunits") {
		return None;
	}
	let current = shown(held.get("incoming"));
	let closest = shown(held.get("expected"));
	if current == closest {
		return None;
	}
	Some(Diff {
		column: column.to_owned(),
		current,
		closest,
	})
}

/// The service as one client sees it: the transport it was handed, where the
/// service lives, and what it has already answered.
///
/// The client is injected rather than built here so the process has one
/// connection pool and one `User-Agent` for everything it asks BAR; the
/// endpoint is a parameter so a test can stand up a server of its own.
pub struct Service {
	client: reqwest::Client,
	endpoint: String,
	memo: Mutex<Memo>,
	told: Mutex<Told>,
}

impl Service {
	pub fn new(client: reqwest::Client, endpoint: impl Into<String>) -> Self {
		Self {
			client,
			endpoint: endpoint.into(),
			memo: Mutex::new(Memo::default()),
			told: Mutex::new(Told::default()),
		}
	}

	/// What a setup scores, with [`Patience::DEFAULT`].
	pub async fn score(&self, ask: &Ask) -> Result<Score, Error> {
		self.score_with(ask, Patience::DEFAULT).await
	}

	/// What a setup scores, trying again as the patience allows.
	///
	/// A setup this process has already been answered about is answered from
	/// memory: the service scores a setup, not a moment, so the same question
	/// gets the same number, and the panel re-mounting is not worth a Lambda's
	/// cold start.
	///
	/// Except where the ask names a game. Then it is also an announcement --
	/// the service keeps the room's live row on whatever it was last told, and
	/// every other client's battle list reads that row -- so memory may only
	/// answer the setup the room last told it about. A setting toggled and
	/// toggled back is asked again: answering it from memory would leave the
	/// row showing the toggle.
	///
	/// And an answer that leaves the room's tweaks out is never remembered: it
	/// is the one the service improves on, so the question has to reach it again.
	pub async fn score_with(&self, ask: &Ask, patience: Patience) -> Result<Score, Error> {
		let body = serde_json::to_vec(ask).map_err(|err| Error::Request(err.to_string()))?;
		if body.len() > BODY_LIMIT {
			return Err(Error::TooBig {
				size: body.len() / 1024,
				limit: BODY_LIMIT / 1024,
			});
		}
		let key = Memo::key(&body);
		let announced = match ask.game_id.as_deref() {
			Some(game) => self.told.lock().expect("pve told").is(game, &key),
			None => true,
		};
		let held = announced
			.then(|| self.memo.lock().expect("pve memo").get(&key))
			.flatten();
		if let Some(held) = held {
			tracing::debug!("pve stats: answered from memory");
			return Ok(held);
		}

		let mut score = patiently("score", patience, || {
			ask_once(&self.client, &self.endpoint, body.clone(), patience.attempt)
		})
		.await?;
		score.ai_type = ask.ai_type.to_owned();
		score.seated = Some(ask.encounter_context.human_team_size);
		score.handicap = player_handicap(&ask.encounter_context.human_player_income_multipliers);
		if !score.tweaks_pending {
			self.memo.lock().expect("pve memo").put(key, score.clone());
		}
		if let Some(game) = &ask.game_id {
			self.told.lock().expect("pve told").note(game, key);
		}
		Ok(score)
	}
}

/// Asks until there is an answer, as the patience allows: a failure that could
/// go differently is asked again after its pause, and any other is final.
pub(crate) async fn patiently<T, F: Future<Output = Result<T, Error>>>(
	asking: &'static str,
	patience: Patience,
	mut ask: impl FnMut() -> F,
) -> Result<T, Error> {
	// How long an answer takes, retries and their pauses included, is what
	// the front end's pacing (`asking.ts`, `stagger.ts`) is tuned against.
	let started = Instant::now();
	let mut attempt = 1;
	loop {
		let failed = match ask().await {
			Ok(answer) => {
				tracing::info!(
					asking,
					ms = started.elapsed().as_millis() as u64,
					attempts = attempt,
					"pve stats: answered"
				);
				return Ok(answer);
			}
			Err(err) => err,
		};
		let Some(pause) = patience.pause_after(&failed, attempt + 1) else {
			// The caller logs why.
			tracing::info!(
				asking,
				ms = started.elapsed().as_millis() as u64,
				attempts = attempt,
				"pve stats: gave up"
			);
			return Err(failed);
		};
		tracing::info!(asking, error = %failed, attempt, ?pause, "pve stats: asking again after a pause");
		tokio::time::sleep(pause).await;
		attempt += 1;
	}
}

/// How many distinct setups are remembered before the oldest is forgotten.
///
/// A room's evening is a handful of setups revisited; the number is small
/// because an entry can carry a few hundred kilobytes of tweak Lua.
pub const MEMO_CAP: usize = 32;

/// Answers already received, keyed by the exact request body.
#[derive(Debug, Default)]
pub struct Memo {
	held: VecDeque<([u8; 32], Score)>,
}

impl Memo {
	/// The body's hash: the service scores the body and nothing else, so two
	/// equal bodies are one question.
	pub fn key(body: &[u8]) -> [u8; 32] {
		Sha256::digest(body).into()
	}

	pub fn get(&self, key: &[u8; 32]) -> Option<Score> {
		self.held
			.iter()
			.find(|(held, _)| held == key)
			.map(|(_, score)| score.clone())
	}

	/// Remembers an answer; the oldest goes once the cap is reached.
	pub fn put(&mut self, key: [u8; 32], score: Score) {
		if self.get(&key).is_some() {
			return;
		}
		self.held.push_back((key, score));
		while self.held.len() > MEMO_CAP {
			self.held.pop_front();
		}
	}

	pub fn len(&self) -> usize {
		self.held.len()
	}

	pub fn is_empty(&self) -> bool {
		self.held.is_empty()
	}
}

/// The setup each listed game last told the service about, by game id.
///
/// The service's row for a game holds what it was last told, so this is what
/// that row says now, as far as this process knows. As many games as the
/// memo holds setups: a client is in one room at a time, and rooms past
/// that have long since changed hands.
#[derive(Debug, Default)]
struct Told {
	held: VecDeque<(String, [u8; 32])>,
}

impl Told {
	/// Whether this game's row is on this setup already.
	fn is(&self, game: &str, key: &[u8; 32]) -> bool {
		self.held
			.iter()
			.any(|(held, told)| held == game && told == key)
	}

	/// The game told the service about this setup, so its row is on it now.
	fn note(&mut self, game: &str, key: [u8; 32]) {
		self.held.retain(|(held, _)| held != game);
		self.held.push_back((game.to_owned(), key));
		while self.held.len() > MEMO_CAP {
			self.held.pop_front();
		}
	}
}

/// One attempt at a score.
async fn ask_once(
	client: &reqwest::Client,
	endpoint: &str,
	body: Vec<u8>,
	deadline: Duration,
) -> Result<Score, Error> {
	let request = client
		.post(endpoint)
		.header(reqwest::header::CONTENT_TYPE, "application/json")
		.body(body);
	let body: serde_json::Value = answer_of(request, deadline).await?;
	Ok(read(&body))
}

/// One attempt at a question, classified so the caller can tell a cold or busy
/// service from a refusal. The deadline covers the connection and the whole
/// answer.
pub(crate) async fn answer_of<T: serde::de::DeserializeOwned>(
	request: reqwest::RequestBuilder,
	deadline: Duration,
) -> Result<T, Error> {
	let response = request.timeout(deadline).send().await.map_err(|err| {
		if err.is_timeout() {
			Error::Timeout(deadline)
		} else {
			Error::Request(err.to_string())
		}
	})?;
	let status = response.status();
	let busy = status == reqwest::StatusCode::TOO_MANY_REQUESTS
		|| status == reqwest::StatusCode::SERVICE_UNAVAILABLE;
	if busy {
		let said = response
			.headers()
			.get(reqwest::header::RETRY_AFTER)
			.and_then(|value| value.to_str().ok());
		return Err(Error::Throttled {
			retry_after: retry_after(said),
		});
	}
	if !status.is_success() {
		return Err(Error::Status(status.as_u16()));
	}
	response.json().await.map_err(|err| {
		if err.is_timeout() {
			Error::Timeout(deadline)
		} else {
			Error::Answer(err.to_string())
		}
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_players_best_clears_arrive_with_their_replays_and_nothing_else() {
		let clear = |game_id: &str| {
			serde_json::json!({"game_id": game_id, "challenge": 32.74, "played_at": "2024-10-05T00:58:55Z",
				"team_size": 4, "map": "To Kill The Middle"})
		};
		let score = read(&serde_json::json!({"players": [{
			"player_id": 7,
			"player_name": "tetrisface",
			"accomplishments": {"challenges": {"highest_challenge_cleared": 32.74, "best_clears": [
				clear("4f8f00670a39515470bad6acb1cda4fa"),
				clear("not a replay"),
			]}}
		}]}));

		let clears = &score.players[0].accomplishments.challenges.best_clears;
		assert_eq!(clears.len(), 1);
		assert_eq!(clears[0].game_id, "4f8f00670a39515470bad6acb1cda4fa");
		assert_eq!(clears[0].map.as_deref(), Some("To Kill The Middle"));
		assert_eq!(clears[0].team_size, 4);

		// A service from before them: no clears, and the rest of the record stands.
		let older = read(
			&serde_json::json!({"players": [{"player_id": 7, "player_name": "a",
			"accomplishments": {"challenges": {"highest_challenge_cleared": 30.0}}}]}),
		);
		let challenges = &older.players[0].accomplishments.challenges;
		assert!(challenges.best_clears.is_empty());
		assert_eq!(challenges.highest_challenge_cleared, Some(30.0));
	}

	fn names(list: &[&str]) -> Vec<String> {
		list.iter().map(|name| (*name).to_owned()).collect()
	}

	fn kind(list: &[&str]) -> Option<AiType> {
		opponent(&names(list)).map(|found| found.kind)
	}

	#[test]
	fn the_opponent_is_read_from_the_exact_ai_names_in_the_room() {
		assert_eq!(kind(&["RaptorsAI"]), Some(AiType::Raptors));
		assert_eq!(
			kind(&["ScavengersAI", "ScavengersAI"]),
			Some(AiType::Scavengers)
		);
		let barbs = opponent(&names(&["BARb", " BARb "])).unwrap();
		assert_eq!(barbs.kind, AiType::Barbarian);
		assert_eq!(barbs.family.as_deref(), Some("BARb"));
		assert_eq!(barbs.names, ["BARb", "BARb"]);
		// A host-built Barbarian is asked about as one, under its own name.
		let smrt = opponent(&names(&["SMRTBARb"])).unwrap();
		assert_eq!(smrt.kind, AiType::Barbarian);
		assert_eq!(smrt.family.as_deref(), Some("SMRTBARb"));
	}

	#[test]
	fn a_spelling_is_not_a_family() {
		// The old substring rule took anything mentioning raptors for the
		// raptor controller; a name the engine never uses names no family. It is
		// still an opponent, so the service is asked and names the stranger.
		for spelling in ["raptor", "BARbarianAI"] {
			let found = opponent(&names(&[spelling])).unwrap();
			assert_eq!(found.kind, AiType::Barbarian, "{spelling}");
			assert_eq!(found.family, None, "{spelling}");
		}
	}

	#[test]
	fn a_family_this_build_never_heard_of_is_asked_about_all_the_same() {
		// Seen first in 2026-11, after this table was cut.
		let newcomer = opponent(&names(&["TwTAi", "TwTAi"])).unwrap();
		assert_eq!(newcomer.kind, AiType::Barbarian);
		assert_eq!(newcomer.names, ["TwTAi", "TwTAi"]);
		assert_eq!(newcomer.family, None);
	}

	#[test]
	fn a_room_with_both_scenario_controllers_is_not_asked_about() {
		// The service declines these, and there is no one mode to ask under.
		assert_eq!(kind(&["RaptorsAI", "ScavengersAI"]), None);
	}

	#[test]
	fn a_mixed_or_strange_room_is_sent_as_it_is_for_the_service_to_judge() {
		let mixed = opponent(&names(&["RaptorsAI", "SimpleAI"])).unwrap();
		assert_eq!(mixed.kind, AiType::Raptors);
		assert_eq!(mixed.family, None);
		assert_eq!(mixed.names, ["RaptorsAI", "SimpleAI"]);
		let stranger = opponent(&names(&["BARb", "Circuit"])).unwrap();
		assert_eq!(stranger.kind, AiType::Barbarian);
		assert_eq!(stranger.family, None);
		assert_eq!(stranger.names, ["BARb", "Circuit"]);
	}

	#[test]
	fn a_room_with_no_pve_opponent_scores_nothing() {
		assert_eq!(kind(&[]), None);
		assert_eq!(kind(&["NullAI", "NullAI"]), None);
		// An idle slot beside a real opponent leaves the opponent to judge.
		assert_eq!(kind(&["NullAI", "Circuit"]), Some(AiType::Barbarian));
	}

	#[test]
	fn a_title_names_one_scenario_by_a_word_of_its_own() {
		let kind = |title| titled(title).map(|found| found.kind);
		assert_eq!(
			kind("[Mod] NuttyB CE Raptors [Normal] [No Mex] | Coop"),
			Some(AiType::Raptors)
		);
		assert_eq!(kind("Scavs | Coop"), Some(AiType::Scavengers));
		assert_eq!(kind("Raptors then Scavengers"), None);
		assert_eq!(kind("Velociraptor 8v8"), None);
	}

	#[test]
	fn the_confidence_is_read_when_the_service_measures_it() {
		let body = serde_json::json!({
			"difficulty_estimate": {
				"player_win_probability": 0.31,
				"confidence": {
					"level": "low",
					"plus_minus_points": 14.4,
					"reasons": [
						{"kind": "rare_option", "detail": "critters=2.00", "games": 36},
						{"kind": "borrowed_estimate", "detail": "SMRTBARb"}
					]
				}
			}
		});
		let held = read(&body).confidence.unwrap();
		assert_eq!((held.level.as_str(), held.plus_minus_points), ("low", 14.4));
		assert_eq!(held.reasons[0].games, Some(36));
		assert_eq!(held.reasons[1].detail.as_deref(), Some("SMRTBARb"));
		assert_eq!(held.reasons[1].games, None);
		// An older service, or a malformed answer, leaves no label rather than an error.
		assert_eq!(
			read(&serde_json::json!({"difficulty_estimate": {}})).confidence,
			None
		);
		let malformed = serde_json::json!({"difficulty_estimate": {"confidence": {"level": 3}}});
		assert_eq!(read(&malformed).confidence, None);
	}

	#[test]
	fn the_numbers_are_read_from_where_the_widget_reads_them() {
		let body = serde_json::json!({
			"setting_hash": "abc123",
			"match_status": "closest",
			"difficulty_histogram": {
				"current_difficulty": 21.5, "current_percentile": 88, "total_games": 300,
				"bins": [
					{"lower_bound": 0, "upper_bound": 17, "games": 100, "wins": 90},
					{"lower_bound": 17, "upper_bound": 34, "games": 200, "wins": 20}
				]
			},
			"ai_family": "SMRTBARb",
			"full_team": {"human_team_size": 8, "challenge": 15.25, "player_win_probability": 0.55, "percentile": 61.5},
			"team_sizes": [
				{"human_team_size": 1, "challenge": 30.5, "player_win_probability": 0.1, "percentile": 99},
				{"human_team_size": 6, "challenge": 18},
				{"human_team_size": 7, "challenge": 16, "player_win_probability": 0.42, "uncertain": true},
				{"human_team_size": 8, "challenge": 15.25, "player_win_probability": 0.55, "percentile": 61.5},
				{"challenge": 3},
				{"human_team_size": 9, "challenge": null}
			],
			"degradation": {"reason": "unknown_ai_family", "unknown_ai_names": ["Circuit"]},
			"difficulty_estimate": {
				"player_win_probability": 0.31, "evidence_games": 4200,
				"difficulty_target_sha256": "feedface"
			},
			"source_window": {"earliest_replay_time": "2025-01-02T03:04:05Z", "latest_replay_time": "2026-06-20T22:46:17Z"},
			"closest_matches": [{
				"match_method": "raw_fallback", "difference_count": 3, "similarity": 0.9,
				"hidden_diff_summary": {"total": 1},
				"display_diffs": [
					{"column": "raptor_queentimemult", "incoming": "1", "expected": "0"},
					{"column": "tweakdefs1", "incoming": "x", "expected": "y"},
					{"column": "same", "incoming": 5, "expected": 5},
					{"column": "gone", "incoming": null, "expected": true}
				]
			}],
			"request_completeness": {"provided_hash_columns": 7, "total_hash_columns": 9, "derived_hash_column_names": ["a"], "assumed_ai_profile": "hard"},
			"setup_experience_context": {"source": "raw_fallback", "setting_hash": "def", "encounter_count": 20},
			"players": [{
				"player_id": 1, "player_name": "me",
				"setup_experience": {"clears": 2, "defeated": 40, "max_defeated": 50},
				"accomplishments": {
					"participation": {"games_played": 10, "victories": 4, "distinct_maps_played": 3},
					"encounters": {"raptor_queens_defeated": 8},
					"personal_bests": {"max_queens_one_victory": 5},
					"challenges": {"challenge_20_clears": 1, "highest_challenge_cleared": 24.8, "clear_histogram": [1, 1], "play_histogram": [2, 3]}
				},
				"awards": {"most_killed": {"raptors": 2}}
			}],
			"unresolved_player_names": ["nobody"],
		});
		let score = read(&body);
		assert_eq!(score.challenge, Some(21.5));
		let full = SizeScore {
			players: 8,
			challenge: 15.25,
			win_chance: 0.55,
			percentile: Some(61.5),
			uncertain: false,
		};
		assert_eq!(score.full, Some(full.clone()));
		// Entries without a size, a challenge or a win chance are dropped: the
		// challenge is rated apart from the win chance, so neither stands in for
		// the other. Only a true uncertainty is one.
		assert_eq!(
			score.sizes,
			vec![
				SizeScore {
					players: 1,
					challenge: 30.5,
					win_chance: 0.1,
					percentile: Some(99.0),
					uncertain: false,
				},
				SizeScore {
					players: 7,
					challenge: 16.0,
					win_chance: 0.42,
					percentile: None,
					uncertain: true,
				},
				full,
			]
		);
		assert_eq!((score.seated, score.handicap), (None, None));
		assert_eq!(score.percentile, Some(88.0));
		assert_eq!(score.win_chance, Some(0.31));
		assert_eq!(score.evidence_games, Some(4200.0));
		assert!(!score.best_effort);
		assert_eq!(score.ai_family.as_deref(), Some("SMRTBARb"));
		let held = score.degradation.as_ref().expect("the refusal is read");
		assert_eq!(held.reason, "unknown_ai_family");
		assert_eq!(held.unknown_ai_names, ["Circuit"]);
		assert_eq!(score.data_until.as_deref(), Some("2026-06-20T22:46:17Z"));
		assert_eq!(score.data_since.as_deref(), Some("2025-01-02T03:04:05Z"));
		assert_eq!(score.histogram.len(), 2);
		assert_eq!(score.histogram[1].games, 200);
		assert_eq!(score.total_games, 300);
		assert_eq!(score.matched.status, "closest");
		assert_eq!(score.matched.method, "raw_fallback");
		assert_eq!(score.matched.hidden_differences, 1);
		// Tweaks are hidden, equal values are not differences, nulls are dashes.
		assert_eq!(
			score.matched.diffs,
			vec![
				Diff {
					column: "raptor_queentimemult".into(),
					current: "1".into(),
					closest: "0".into()
				},
				Diff {
					column: "gone".into(),
					current: "-".into(),
					closest: "true".into()
				},
			]
		);
		assert_eq!(
			score.completeness.as_ref().unwrap().provided_hash_columns,
			7
		);
		assert_eq!(
			score
				.completeness
				.as_ref()
				.unwrap()
				.assumed_ai_profile
				.as_deref(),
			Some("hard")
		);
		assert_eq!(score.setup.as_ref().unwrap().encounter_count, 20);
		let me = &score.players[0];
		assert_eq!(me.player_name, "me");
		assert_eq!(me.setup_experience.max_defeated, Some(50));
		assert_eq!(
			me.accomplishments.challenges.highest_challenge_cleared,
			Some(24.8)
		);
		assert_eq!(me.accomplishments.challenges.clear_histogram, vec![1, 1]);
		assert_eq!(me.accomplishments.challenges.play_histogram, vec![2, 3]);
		assert_eq!(me.accomplishments.encounters.scavenger_bosses_defeated, 0);
		assert_eq!(me.awards.most_killed.raptors, 2);
		assert_eq!(score.unresolved_players, vec!["nobody".to_owned()]);
		assert_eq!(score.setting_hash.as_deref(), Some("abc123"));
		assert_eq!(score.contract_hash.as_deref(), Some("feedface"));
	}

	#[test]
	fn an_answer_missing_pieces_leaves_blanks_rather_than_failing() {
		let score = read(&serde_json::json!({"difficulty_estimate": {}}));
		assert_eq!(score.challenge, None);
		assert_eq!(score.full, None);
		assert!(score.sizes.is_empty());
		assert_eq!(score.win_chance, None);
		assert_eq!(score.data_until, None);
		assert!(score.histogram.is_empty());
		assert!(score.players.is_empty());
		assert_eq!(score.matched, Matched::default());
		assert_eq!(score.degradation, None);
	}

	#[test]
	fn an_endless_room_is_read_as_declined_with_its_field_and_records() {
		// Endless mode has no win condition: the service sends no estimate and
		// no match, but keeps the unplaced histogram and each player's record.
		let score = read(&serde_json::json!({
			"degradation": {
				"reason": "endless_mode",
				"effects": ["difficulty_estimate_suppressed", "exact_match_suppressed", "closest_match_suppressed"]
			},
			"difficulty_histogram": {
				"current_status": "unplaced", "total_games": 300,
				"bins": [{"lower_bound": 0, "upper_bound": 34, "games": 300, "wins": 110}]
			},
			"players": [{"player_id": 1, "player_name": "me",
				"accomplishments": {"participation": {"games_played": 10, "victories": 4}}}]
		}));
		assert_eq!(score.challenge, None);
		assert_eq!(score.win_chance, None);
		assert_eq!(score.percentile, None);
		assert!(!score.best_effort);
		assert_eq!(
			score.degradation.map(|held| held.reason).as_deref(),
			Some("endless_mode")
		);
		assert_eq!(score.total_games, 300);
		assert_eq!(score.players[0].accomplishments.participation.victories, 4);
	}

	#[test]
	fn a_service_without_plays_leaves_the_play_histogram_empty() {
		let score = read(&serde_json::json!({
			"players": [{
				"player_id": 1, "player_name": "me",
				"accomplishments": {"challenges": {"clear_histogram": [1]}}
			}]
		}));
		let me = &score.players[0];
		assert_eq!(me.accomplishments.challenges.clear_histogram, vec![1]);
		assert!(me.accomplishments.challenges.play_histogram.is_empty());
	}

	#[test]
	fn a_setup_the_service_does_not_recognise_is_marked_best_effort() {
		let body = serde_json::json!({
			"degradation": {"reason": "unknown_modoptions", "unknown_setting_count": 3}
		});
		assert!(read(&body).best_effort);
		// Anything else it might say is not that.
		let other = serde_json::json!({"degradation": {"reason": "something else"}});
		assert!(!read(&other).best_effort);
	}

	#[test]
	fn a_room_too_big_for_the_service_is_named_as_such() {
		// Twenty filled tweak slots is what gets a room near the limit, and
		// 233 KiB of the 237 in the largest real one is exactly that.
		let mut settings = BTreeMap::new();
		for slot in 0..20 {
			settings.insert(format!("tweakdefs{slot}"), "A".repeat(16_000));
		}
		let ask = Ask {
			game_id: None,
			player_names: vec![],
			player_filter_requested: true,
			ai_type: AiType::Raptors.as_str(),
			map: "Full Metal Plate 1.7".into(),
			game_settings: settings,
			encounter_context: Encounter {
				human_team_size: 8,
				human_team_capacity: None,
				enemy_ai_count: None,
				enemy_ai_names: Vec::new(),
				enemy_ai_profiles: Vec::new(),
				human_player_income_multipliers: vec![1.0; 8],
				enemy_ai_income_multipliers: vec![],
				ally_teams: Vec::new(),
			},
		};
		assert!(serde_json::to_vec(&ask).unwrap().len() > BODY_LIMIT);
	}

	#[test]
	fn profiles_are_sent_slot_by_slot_or_not_at_all() {
		let told = |profile: &str| BTreeMap::from([("profile".to_owned(), profile.to_owned())]);
		let silent = BTreeMap::new();
		assert_eq!(
			enemy_ai_profiles([&told("easy"), &silent, &told("")]),
			[Some("easy".to_owned()), None, None]
		);
		assert!(enemy_ai_profiles([&silent, &silent]).is_empty());
	}

	#[test]
	fn a_handicap_becomes_the_multiplier_the_service_averages() {
		assert_eq!(income_multiplier(0), 1.0);
		assert_eq!(income_multiplier(50), 1.5);
		assert_eq!(income_multiplier(100), 2.0);
	}

	#[test]
	fn an_unhandicapped_room_still_sends_a_multiplier_for_every_seat() {
		// The distinction that decides whether a score comes back at all: a
		// room where nobody is handicapped is a list of 1.0, not an empty list.
		let ask = Ask {
			game_id: None,
			player_names: vec![],
			player_filter_requested: true,
			ai_type: AiType::Raptors.as_str(),
			map: "Comet Catcher Remake 1.8".into(),
			game_settings: BTreeMap::new(),
			encounter_context: Encounter {
				human_team_size: 3,
				human_team_capacity: None,
				enemy_ai_count: None,
				enemy_ai_names: Vec::new(),
				enemy_ai_profiles: Vec::new(),
				human_player_income_multipliers: vec![1.0, 1.0, 1.0],
				enemy_ai_income_multipliers: vec![],
				ally_teams: Vec::new(),
			},
		};
		let json = serde_json::to_string(&ask).unwrap();
		assert!(json.contains("human_player_income_multipliers"));
		assert!(json.contains("[1.0,1.0,1.0]"));
	}

	#[test]
	fn names_go_and_nothing_else_about_a_person_does() {
		let ask = Ask {
			game_id: None,
			player_names: vec!["me".to_owned()],
			player_filter_requested: true,
			ai_type: AiType::Raptors.as_str(),
			map: "Comet Catcher Remake 1.8".into(),
			game_settings: BTreeMap::from([("raptor_endless".to_owned(), "1".to_owned())]),
			encounter_context: Encounter {
				human_team_size: 8,
				human_team_capacity: None,
				enemy_ai_count: None,
				enemy_ai_names: Vec::new(),
				enemy_ai_profiles: Vec::new(),
				human_player_income_multipliers: vec![1.0],
				enemy_ai_income_multipliers: vec![],
				ally_teams: Vec::new(),
			},
		};
		let json = serde_json::to_string(&ask).unwrap();
		// The lobby name is what the service keys a person's record on, and
		// the one thing about them that goes; account ids never do.
		assert!(json.contains(r#""player_names":["me"]"#));
		assert!(!json.contains("player_ids"));
		assert!(!json.contains("account"));
		assert!(!json.contains("game_id"));
		assert!(json.contains("human_team_size"));
		assert!(
			!json.contains("human_team_capacity"),
			"no seat count, no field: an older service hears what it always did"
		);
	}

	#[test]
	fn a_lobby_says_how_many_seats_it_has() {
		let ask = Ask {
			game_id: None,
			player_names: Vec::new(),
			player_filter_requested: true,
			ai_type: AiType::Raptors.as_str(),
			map: "Comet Catcher Remake 1.8".into(),
			game_settings: BTreeMap::new(),
			encounter_context: Encounter {
				human_team_size: 3,
				human_team_capacity: Some(8),
				enemy_ai_count: None,
				enemy_ai_names: Vec::new(),
				enemy_ai_profiles: Vec::new(),
				human_player_income_multipliers: vec![1.0, 1.0, 1.0],
				enemy_ai_income_multipliers: vec![],
				ally_teams: Vec::new(),
			},
		};
		let json = serde_json::to_value(&ask).unwrap();
		assert_eq!(json["encounter_context"]["human_team_size"], 3);
		assert_eq!(json["encounter_context"]["human_team_capacity"], 8);
	}

	#[test]
	fn a_full_team_is_the_human_side_of_the_room() {
		// A co-op room of one team of 16, capped by the room's own limit.
		assert_eq!(human_team_capacity(Some(16), 16, 3), 16);
		assert_eq!(human_team_capacity(Some(16), 8, 3), 8);
		// 8v8 against the AI: the AI's team is not seats for people.
		assert_eq!(human_team_capacity(Some(8), 16, 2), 8);
		// No shape from SPADS: the room's limit is all there is.
		assert_eq!(human_team_capacity(None, 12, 4), 12);
		assert_eq!(human_team_capacity(Some(0), 12, 4), 12);
		// Over its own size, or a LAN room that names no limit: full as it is.
		assert_eq!(human_team_capacity(Some(4), 16, 6), 6);
		assert_eq!(human_team_capacity(None, 0, 2), 2);
		assert_eq!(human_team_capacity(Some(8), 0, 2), 2);
	}

	#[test]
	fn a_barbarian_room_sends_a_multiplier_for_every_barbarian() {
		// The Barbarian counterpart of the seat multipliers, and the difference
		// between a score and "unplaced": the service derives its `Barbarian
		// Handicap` column from these and declines to place a room without it.
		let ask = Ask {
			game_id: None,
			player_names: vec![],
			player_filter_requested: true,
			ai_type: AiType::Barbarian.as_str(),
			map: "Comet Catcher Remake 1.8".into(),
			game_settings: BTreeMap::new(),
			encounter_context: Encounter {
				human_team_size: 2,
				human_team_capacity: None,
				enemy_ai_count: Some(2),
				enemy_ai_names: Vec::new(),
				enemy_ai_profiles: Vec::new(),
				human_player_income_multipliers: vec![1.0, 1.0],
				enemy_ai_income_multipliers: vec![income_multiplier(0), income_multiplier(50)],
				ally_teams: Vec::new(),
			},
		};
		let json = serde_json::to_string(&ask).unwrap();
		assert!(json.contains("\"enemy_ai_count\":2"));
		assert!(json.contains("\"enemy_ai_income_multipliers\":[1.0,1.5]"));
	}

	#[test]
	fn ally_teams_are_renumbered_without_gaps_and_keep_their_lobby_rectangles() {
		let rect = |left| StartRect {
			left,
			top: 0,
			right: left + 20,
			bottom: 200,
		};
		// Humans on lobby ally 2, two AIs on 5, an ally AI beside the humans,
		// and a rectangle on ally 0 where nobody sits.
		let teams = ally_teams([2, 2, 2], [5, 5, 2], |ally| match ally {
			0 => Some(rect(0)),
			2 => Some(rect(40)),
			_ => None,
		});
		assert_eq!(
			teams,
			vec![
				AllyTeam {
					human_players: 3,
					ais: 1,
					start_rect: Some(rect(40))
				},
				AllyTeam {
					human_players: 0,
					ais: 2,
					start_rect: None
				},
			]
		);
		assert!(ally_teams([], [], |_| None).is_empty());
	}

	#[test]
	fn ally_teams_go_out_in_the_shape_the_service_reads_and_only_when_known() {
		let encounter = |ally_teams| Encounter {
			human_team_size: 1,
			human_team_capacity: None,
			enemy_ai_count: None,
			enemy_ai_names: Vec::new(),
			enemy_ai_profiles: Vec::new(),
			human_player_income_multipliers: vec![1.0],
			enemy_ai_income_multipliers: Vec::new(),
			ally_teams,
		};
		let teams = ally_teams([0], [1], |ally| {
			(ally == 0).then_some(StartRect {
				left: 0,
				top: 0,
				right: 60,
				bottom: 200,
			})
		});
		let json = serde_json::to_value(encounter(teams)).unwrap();
		assert_eq!(
			json["ally_teams"],
			serde_json::json!([
				{"human_players": 1, "ais": 0, "start_rect": {"left": 0, "top": 0, "right": 60, "bottom": 200}},
				{"human_players": 0, "ais": 1}
			])
		);
		// An unknown seating sends nothing, so older answers keep their memo.
		assert!(
			serde_json::to_value(encounter(Vec::new()))
				.unwrap()
				.get("ally_teams")
				.is_none()
		);
	}

	#[test]
	fn waking_the_service_is_worth_another_try_but_a_refusal_is_not() {
		assert!(Error::Timeout(Duration::from_secs(30)).retryable());
		assert!(Error::Request("connection reset".into()).retryable());
		assert!(Error::Status(502).retryable());
		assert!(Error::Status(504).retryable());
		assert!(!Error::Status(400).retryable());
		assert!(!Error::Status(413).retryable());
		assert!(!Error::Answer("not json".into()).retryable());
		assert!(
			!Error::TooBig {
				size: 300,
				limit: 256
			}
			.retryable()
		);
	}

	#[test]
	fn the_pauses_double_and_then_stop() {
		let patience = Patience::DEFAULT;
		assert_eq!(patience.pause_before(1), None, "nothing before the first");
		assert_eq!(patience.pause_before(2), Some(Duration::from_secs(2)));
		assert_eq!(patience.pause_before(3), Some(Duration::from_secs(4)));
		assert_eq!(patience.pause_before(4), None, "three attempts is the lot");
	}

	#[test]
	fn a_busy_service_is_asked_again_after_the_wait_it_named() {
		let exactly = Patience {
			jitter: exact,
			..Patience::DEFAULT
		};
		let busy = Error::Throttled {
			retry_after: Some(Duration::from_secs(1)),
		};
		assert!(busy.retryable());
		assert_eq!(
			exactly.pause_after(&busy, 2),
			Some(Duration::from_secs(1)),
			"the service's word beats the schedule"
		);
		let unsaid = Error::Throttled { retry_after: None };
		assert_eq!(
			exactly.pause_after(&unsaid, 2),
			Some(Duration::from_secs(2)),
			"no word, so the schedule"
		);
		assert_eq!(exactly.pause_after(&busy, 4), None, "no attempts left");
		assert_eq!(exactly.pause_after(&Error::Status(400), 2), None);
	}

	#[test]
	fn retry_after_is_read_in_seconds_and_capped() {
		assert_eq!(retry_after(Some("1")), Some(Duration::from_secs(1)));
		assert_eq!(retry_after(Some(" 5 ")), Some(Duration::from_secs(5)));
		assert_eq!(retry_after(Some("900")), Some(RETRY_AFTER_CAP));
		// The HTTP-date form is not worth parsing for a pause of seconds.
		assert_eq!(retry_after(Some("Wed, 21 Oct 2015 07:28:00 GMT")), None);
		assert_eq!(retry_after(None), None);
	}

	#[test]
	fn jitter_stays_within_a_quarter_either_way() {
		let base = Duration::from_secs(4);
		for _ in 0..200 {
			let held = jittered(base);
			assert!(held >= Duration::from_secs(3), "{held:?}");
			assert!(held <= Duration::from_secs(5), "{held:?}");
		}
	}

	fn ask() -> Ask {
		Ask {
			game_id: Some(lobby_game_id("server4.beyondallreason.info", 7, "host")),
			player_names: vec!["host".to_owned(), "me".to_owned()],
			player_filter_requested: true,
			ai_type: AiType::Raptors.as_str(),
			map: "Comet Catcher Remake 1.8".into(),
			game_settings: BTreeMap::from([("raptor_endless".to_owned(), "1".to_owned())]),
			encounter_context: Encounter {
				human_team_size: 2,
				human_team_capacity: None,
				enemy_ai_count: None,
				enemy_ai_names: Vec::new(),
				enemy_ai_profiles: Vec::new(),
				human_player_income_multipliers: vec![1.0, 1.0],
				enemy_ai_income_multipliers: vec![],
				ally_teams: Vec::new(),
			},
		}
	}

	#[test]
	fn the_memo_answers_the_same_body_and_forgets_the_oldest() {
		let mut memo = Memo::default();
		let score = read(&serde_json::json!({"difficulty_histogram": {"current_difficulty": 1.0}}));
		let key = Memo::key(b"a");
		assert_eq!(memo.get(&key), None);
		memo.put(key, score.clone());
		memo.put(key, score.clone());
		assert_eq!(memo.len(), 1, "the same key is one entry");
		assert_eq!(memo.get(&key), Some(score.clone()));

		for n in 0..MEMO_CAP {
			memo.put(Memo::key(&n.to_le_bytes()), score.clone());
		}
		assert_eq!(memo.len(), MEMO_CAP);
		assert_eq!(
			memo.get(&key),
			None,
			"the first one in is the first one out"
		);
	}

	#[test]
	fn a_lobby_game_id_is_what_the_service_takes_for_one_and_stable() {
		let id = lobby_game_id("server4.beyondallreason.info", 7, "host");
		assert_eq!(id.len(), 32);
		assert!(
			id.bytes()
				.all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
		);
		assert_eq!(id, lobby_game_id("server4.beyondallreason.info", 7, "host"));
		assert_ne!(id, lobby_game_id("server4.beyondallreason.info", 8, "host"));
	}

	#[test]
	fn the_body_names_the_game_and_asks_for_no_player_expansion() {
		let body = serde_json::to_value(ask()).unwrap();
		assert_eq!(body["game_id"], ask().game_id.unwrap());
		assert_eq!(body["player_filter_requested"], true);
		let mut without = ask();
		without.game_id = None;
		assert!(
			serde_json::to_value(without)
				.unwrap()
				.get("game_id")
				.is_none()
		);
	}

	#[tokio::test]
	async fn the_same_setup_is_asked_about_once() {
		use wiremock::matchers::{body_partial_json, method, path};
		use wiremock::{Mock, MockServer, ResponseTemplate};

		let server = MockServer::start().await;
		Mock::given(method("POST"))
			.and(path("/api/v1/stats"))
			.and(body_partial_json(serde_json::json!({
				"game_id": ask().game_id,
				"player_filter_requested": true,
			})))
			.respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
				"difficulty_histogram": {"current_difficulty": 21.5, "current_percentile": 88},
				"difficulty_estimate": {"player_win_probability": 0.31, "evidence_games": 4200}
			})))
			.expect(2)
			.mount(&server)
			.await;
		let service = Service::new(
			content::http::client("test"),
			format!("{}/api/v1/stats", server.uri()),
		);

		let first = service.score(&ask()).await.unwrap();
		let again = service.score(&ask()).await.unwrap();
		assert_eq!(first, again);
		assert_eq!(first.challenge, Some(21.5));

		// A different setup is a different question.
		let mut other = ask();
		other.encounter_context.human_team_size = 3;
		service.score(&other).await.unwrap();
	}

	#[tokio::test]
	async fn an_answer_without_the_rooms_tweaks_is_asked_for_again() {
		use wiremock::matchers::method;
		use wiremock::{Mock, MockServer, ResponseTemplate};

		let server = MockServer::start().await;
		let answers = |win: f64, pending: Option<bool>| {
			let mut body =
				serde_json::json!({"difficulty_estimate": {"player_win_probability": win}});
			if let Some(pending) = pending {
				body["tweak_content_pending"] = pending.into();
			}
			ResponseTemplate::new(200).set_body_json(body)
		};
		Mock::given(method("POST"))
			.respond_with(answers(0.22, Some(true)))
			.up_to_n_times(1)
			.expect(1)
			.mount(&server)
			.await;
		Mock::given(method("POST"))
			.respond_with(answers(0.28, None))
			.expect(1)
			.mount(&server)
			.await;
		let service = Service::new(content::http::client("test"), server.uri());

		let first = service.score(&ask()).await.unwrap();
		assert!(first.tweaks_pending);
		let second = service.score(&ask()).await.unwrap();
		assert!(!second.tweaks_pending);
		assert_eq!(second.win_chance, Some(0.28));
		// The whole answer is worth remembering, so a third ask stays here.
		assert_eq!(service.score(&ask()).await.unwrap(), second);
	}

	/// A service whose every answer is the same score, counting what it hears.
	async fn answering(expected: u64) -> (wiremock::MockServer, Service) {
		use wiremock::matchers::method;
		use wiremock::{Mock, MockServer, ResponseTemplate};

		let server = MockServer::start().await;
		Mock::given(method("POST"))
			.respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
				"difficulty_histogram": {"current_difficulty": 21.5}
			})))
			.expect(expected)
			.mount(&server)
			.await;
		let service = Service::new(content::http::client("test"), server.uri());
		(server, service)
	}

	#[tokio::test]
	async fn a_listed_room_back_on_an_earlier_setup_says_so_again() {
		// The room's live row is what everyone else's battle list reads, so a
		// room that went A, B and back to A has to tell the service it is on A
		// again; the memo answering that third ask would leave the row on B.
		// Asking A twice running is still one question.
		let (_server, service) = answering(3).await;
		let a = ask();
		let mut b = ask();
		b.map = "Supreme Isthmus 1.2".into();

		service.score(&a).await.unwrap();
		service.score(&b).await.unwrap();
		service.score(&a).await.unwrap();
		service.score(&a).await.unwrap();
	}

	#[tokio::test]
	async fn an_unlisted_room_back_on_an_earlier_setup_is_answered_from_memory() {
		// A skirmish names no game, so there is no row to keep right.
		let (_server, service) = answering(2).await;
		let mut a = ask();
		a.game_id = None;
		let mut b = a.clone();
		b.map = "Supreme Isthmus 1.2".into();

		service.score(&a).await.unwrap();
		service.score(&b).await.unwrap();
		service.score(&a).await.unwrap();
	}

	#[tokio::test]
	async fn an_answer_remembers_the_seats_and_handicap_it_was_asked_for() {
		// The panel shows another size from the table only while the room
		// averages to the same handicap: the answer has to carry what it
		// assumed, from memory as much as from the network.
		let (_server, service) = answering(1).await;
		let mut asked = ask();
		asked.game_id = None;
		asked.encounter_context.human_team_size = 3;
		asked.encounter_context.human_player_income_multipliers = vec![1.0, 1.1, 1.0];
		for _ in 0..2 {
			let score = service.score(&asked).await.unwrap();
			assert_eq!(score.seated, Some(3));
			assert_eq!(score.handicap, Some(3.3));
		}
	}

	#[test]
	fn the_handicap_is_averaged_and_rounded_as_the_service_derives_it() {
		assert_eq!(player_handicap(&[]), None);
		assert_eq!(player_handicap(&[1.0, 1.0]), Some(0.0));
		assert_eq!(player_handicap(&[1.0, 1.1, 1.0]), Some(3.3));
		assert_eq!(player_handicap(&[1.05, 1.0]), Some(2.5));
		assert_eq!(
			player_handicap(&[income_multiplier(100), income_multiplier(0)]),
			Some(50.0)
		);
		assert_eq!(player_handicap(&[1.0, -0.5]), None);
		assert_eq!(player_handicap(&[f64::NAN]), None);
	}

	#[tokio::test]
	async fn a_refusal_is_not_remembered() {
		use wiremock::matchers::method;
		use wiremock::{Mock, MockServer, ResponseTemplate};

		let server = MockServer::start().await;
		Mock::given(method("POST"))
			.respond_with(ResponseTemplate::new(400))
			.expect(2)
			.mount(&server)
			.await;
		let service = Service::new(content::http::client("test"), server.uri());
		assert!(matches!(
			service.score(&ask()).await,
			Err(Error::Status(400))
		));
		assert!(matches!(
			service.score(&ask()).await,
			Err(Error::Status(400))
		));
		assert!(service.memo.lock().unwrap().is_empty());
	}
}
