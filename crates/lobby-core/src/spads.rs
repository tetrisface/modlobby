//! What the host bot says. SPADS has no structured protocol for votes or
//! setting changes — it announces them as `SAIDBATTLEEX` text, and every
//! client parses the strings (Chobby does it at
//! `gui_battle_room_window.lua:4720-4802`). The formats below are the literal
//! ones from `SPADS/src/spads.pl`, so a change there is a change here.
//!
//! Only the room's founder is trusted to make these announcements.

use std::collections::{BTreeMap, BTreeSet};

use crate::state::GameSeat;

/// One thing the host told the room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Announcement {
	/// `* <user> called a vote for command "<cmd>" [!vote y, !vote n, !vote b]` (`spads.pl:8419`).
	VoteCalled { by: String, command: String },
	/// `* Vote in progress: "<cmd>" [y:1/2, n:0/1(2)] (25s remaining)` (`spads.pl:4015`).
	VoteProgress {
		command: String,
		yes: u32,
		yes_needed: u32,
		no: u32,
		no_needed: u32,
		remaining_secs: u32,
	},
	/// `* Vote for command "<cmd>" passed.|failed.` (`spads.pl:3603-3653`).
	VoteEnded { command: String, passed: bool },
	/// `* Vote cancelled by <user>` (`:8934`), or the vote's command being run
	/// directly (`:3273`), or the game starting (`Vote cancelled, launching
	/// game...`, `:5874`).
	VoteCancelled,
	/// `* Battle setting changed by <user> (<key>=<value>)` (`spads.pl:8236`).
	/// The only signal when a slot is cleared: SPADS suppresses the
	/// `SETSCRIPTTAGS` for an empty value (`spads.pl:2625-2628`).
	SettingChanged {
		by: String,
		key: String,
		value: String,
	},
	/// `* AI <bot> options are set to {'profile': 'easy'}`: the host's plugin
	/// answering `!aiProfile`, be it BAR's (`barmanager.py` `hAiProfile`) or
	/// SPADS's own, which says `profile: "easy"` (`BarChobby.pm`
	/// `hSpadsAiProfile`). Said once, when it happens: who joins later is
	/// never told.
	AiOptions {
		bot: String,
		options: BTreeMap<String, String>,
	},
	/// `* Failed to configure AI bot "<bot>": invalid JSON data`
	/// (`BarChobby.pm`), or `* "<option>" is not an option an AI can be given
	/// here.`: the host took none of what `!aiProfile` told an AI, which keeps
	/// what it had.
	AiOptionsRefused,
	/// `* BarManager|{…}`: the structured side-channel the BAR plugin adds.
	BarManager { json: String },
	/// `* A game is in progress since 28 minutes and 4 seconds.`
	///
	/// Part of SPADS's welcome message, sent to you alone as you walk into a
	/// room whose game is already going (`welcomeMsg`, whose default is
	/// `Hi %u (%d), welcome to %n …|!A game is in progress since %t.|!…`).
	/// One of the two places a game's age can be had. The other is asking the
	/// host outright — see [`GAME_STATUS_REQUEST`] — which works for a room
	/// you have not joined. What does *not* carry it is the battle list:
	/// `BATTLEOPENED` has no such field, and Chobby's `runningSince` is dead
	/// code here, commented out in liblobby (`lobby.lua:1208,1383`) as a
	/// Zero-K leftover.
	GameInProgress { elapsed_secs: u64 },
	/// `* Adding player <name> in ID <id>[ (by <user>)]` (`hJoinAs`): SPADS
	/// putting somebody in the running game on a player's in-game ID. It names
	/// the ID and not whose it is; [`players_on`] answers that.
	PlayerAdded { name: String, id: u32 },
}

/// Seconds from the way SPADS writes a duration out in words.
///
/// Written leniently on purpose. The exact phrasing is assembled by SPADS from
/// however many units are non-zero — "45 seconds", "28 minutes and 4 seconds",
/// "1 hour, 5 minutes and 3 seconds" — so rather than trying to match the
/// shape, this picks out every `<number> <unit>` pair and adds them up. An
/// unknown unit contributes nothing instead of poisoning the whole line.
fn spoken_duration(text: &str) -> Option<u64> {
	let words: Vec<&str> = text.split_whitespace().collect();
	let mut total = 0_u64;
	let mut found = false;

	for pair in words.windows(2) {
		let Ok(count) = pair[0].parse::<u64>() else {
			continue;
		};
		let unit = pair[1].trim_end_matches([',', '.']);
		let seconds = match unit.trim_end_matches('s') {
			"second" => 1,
			"minute" => 60,
			"hour" => 3_600,
			"day" => 86_400,
			_ => continue,
		};
		total += count * seconds;
		found = true;
	}

	found.then_some(total)
}

/// Who SPADS says is bossing the room, from a `BattleStateChanged` payload.
///
/// The BAR plugin reports the room's state as JSON, and `boss` is the one
/// field that says whose room it is: an empty autohost makes the first person
/// to speak up its boss, and a boss may change every setting in it. An empty
/// string means nobody.
pub fn boss(json: &str) -> Option<String> {
	state_field(json, "boss")
}

/// Whether a BarManager payload is the room's state at all. The plugin sends
/// its votes down the same channel (`onVoteStart`, `onVoteStop`,
/// `currentVote`), and those say nothing about who bosses the room or what
/// preset it runs: read as state they would unboss it until the next real
/// state line, which is what a vote mid-game used to do.
pub fn is_battle_state(json: &str) -> bool {
	serde_json::from_str::<serde_json::Value>(json)
		.ok()
		.is_some_and(|value| value.get("BattleStateChanged").is_some())
}

/// One string out of a `BattleStateChanged` payload, trimmed. `None` where
/// the payload is not one, lacks the key, or has it empty.
fn state_field(json: &str, key: &str) -> Option<String> {
	let value: serde_json::Value = serde_json::from_str(json).ok()?;
	let text = value.get("BattleStateChanged")?.get(key)?.as_str()?.trim();
	(!text.is_empty()).then(|| text.to_owned())
}

/// What the room says about balancing itself, from the same payload.
///
/// SPADS refuses `!force <name> team <n>` outright while this is anything but
/// `off` (`spads.pl:8886`), and BAR's default team preset ships it as
/// `advanced` -- so a room that offers to move people without reading this is
/// offering something that will usually be declined in chat.
///
/// The payload is broadcast to the whole room, on every change and again
/// whenever anybody joins (`spads_config_bar/var/plugins/barmanager.py`
/// `SendChobbyState` via `hJOINEDBATTLE`), so a BAR host tells us this without
/// being asked. `None` means a host that does not run that plugin at all, and
/// is "not said" rather than "off".
pub fn auto_balance(json: &str) -> Option<String> {
	state_field(json, "autoBalance").map(|mode| mode.to_ascii_lowercase())
}

/// The SPADS preset the room runs under, from the same payload: `team`,
/// `ffa`, `coop`, `duel`, `tourney` or `custom` in BAR's configuration, which
/// is the list Chobby offers (`gui_battle_room_window.lua:3490`). Changed
/// with `!preset <name>`.
pub fn preset(json: &str) -> Option<String> {
	state_field(json, "preset").map(|name| name.to_ascii_lowercase())
}

/// Whether an announcement names `who` as the one who acted. SPADS writes
/// "… by <name>" for a setting, preset or map change and "<name> called a
/// vote" for a vote (`spads.pl`, `broadcastMsg` callers). Word-bounded, so
/// `Sky` is not `Skywalker`; case-insensitive, as names are typed.
pub fn acted_by(text: &str, who: &str) -> bool {
	if who.is_empty() {
		return false;
	}
	let body = text.strip_prefix("* ").unwrap_or(text).to_lowercase();
	let name = who.to_lowercase();
	let ends_name = |rest: &str| {
		rest.starts_with(&name)
			&& !rest[name.len()..]
				.chars()
				.next()
				.is_some_and(|c| c.is_alphanumeric() || c == '_')
	};
	body.match_indices("by ")
		.any(|(at, hit)| ends_name(&body[at + hit.len()..]))
		|| (ends_name(&body) && body[name.len()..].starts_with(" called a vote"))
}

/// The player and their words in a line the host relays from its running
/// game: public in-game chat comes back to the room as `<name> text`
/// (`cbAhPlayerChat`, `spads.pl:14980`).
pub fn relayed(text: &str) -> Option<(&str, &str)> {
	let (name, said) = text.strip_prefix('<')?.split_once("> ")?;
	(!name.is_empty() && !name.contains(char::is_whitespace)).then_some((name, said))
}

/// Whether an announcement is the host answering a command, as opposed to
/// chatter of its own: a setting, preset or map outcome, an invalid command,
/// a refusal, or SPADS addressing `me` by name ("<me>, you must …"). Votes,
/// game and machine lines are not answers. A heuristic, used only to count a
/// paste's commands as the host gets through them; the count is capped by
/// the caller, so an extra match costs nothing worse than a bar a step ahead.
pub fn answers_command(text: &str, me: &str) -> bool {
	let Some(body) = text.strip_prefix("* ") else {
		return false;
	};
	if is_machine(text)
		|| matches!(
			parse(text),
			Some(
				Announcement::VoteProgress { .. }
					| Announcement::VoteEnded { .. }
					| Announcement::VoteCancelled
					| Announcement::GameInProgress { .. }
			)
		) {
		return false;
	}
	const OUTCOMES: [&str; 8] = [
		"Battle setting",
		"Global setting",
		"Hosting setting",
		"Invalid command",
		"Map is already",
		"Map changed",
		"Preset ",
		"Unable to",
	];
	let addressed = !me.is_empty()
		&& body
			.to_lowercase()
			.starts_with(&format!("{}, ", me.to_lowercase()));
	acted_by(text, me) || addressed || OUTCOMES.iter().any(|prefix| body.starts_with(prefix))
}

/// Parses one `SAIDBATTLEEX` line from the founder. Everything SPADS says is
/// prefixed `* ` (`spads.pl:2932`); anything unrecognised stays chat.
/// Whether a line is machine-readable rather than something a person is meant
/// to read. Cheap enough to ask on every line.
pub fn is_machine(text: &str) -> bool {
	text.starts_with("!#JSONRPC")
		|| text == crate::MUTATORS_SUPPORTED
		|| text
			.strip_prefix("* ")
			.is_some_and(|body| body.starts_with("BarManager|"))
}

/// Whether a line is the host greeting somebody who joined. BAR's hosts say
/// `Hi <name>! Current battle type is <preset>.` to the whole room on every
/// join (`spads_cluster.conf` `welcomeMsg`), which names nothing the room
/// does not already show.
pub fn is_greeting(text: &str) -> bool {
	text.strip_prefix("* Hi ")
		.and_then(|rest| rest.split_once("! Current battle type is "))
		.is_some_and(|(name, preset)| !name.contains(' ') && preset.ends_with('.'))
}

/// How SPADS marks a JSON-RPC request or answer on a private message. An
/// answer too long for one message comes as `!#JSONRPC(n/m) ` pieces instead
/// (`spads.pl:3462`); [`RpcChunks`] puts those back together.
pub const RPC_PREFIX: &str = "!#JSONRPC ";

/// Reassembles an answer SPADS split over several messages: `!#JSONRPC(1/2)
/// …` then `!#JSONRPC(2/2) …`, which a `status game` for a room of six or so
/// already needs. One buffer per host, since two hosts' answers may
/// interleave; one host's pieces arrive in order, on the one connection.
#[derive(Debug, Default)]
pub struct RpcChunks(std::collections::HashMap<String, String>);

impl RpcChunks {
	/// The whole answer once `text` completes one, or `text` itself when it
	/// was never split. `None` while more is to come, and for anything else.
	pub fn push(&mut self, from: &str, text: &str) -> Option<String> {
		if text.starts_with(RPC_PREFIX) {
			return Some(text.to_owned());
		}
		let (counts, part) = text.strip_prefix("!#JSONRPC(")?.split_once(") ")?;
		let (n, of) = counts.split_once('/')?;
		let (n, of): (u32, u32) = (n.parse().ok()?, of.parse().ok()?);
		let buffer = self.0.entry(from.to_owned()).or_default();
		if n == 1 {
			buffer.clear();
		}
		buffer.push_str(part);
		if n < of {
			return None;
		}
		Some(format!("{RPC_PREFIX}{}", self.0.remove(from)?))
	}
}

/// Asks a host how long its game has been going.
///
/// SPADS answers `status` over a JSON-RPC side-channel carried on ordinary
/// private messages, and this is the one request that states a running game's
/// age. It is what Chobby's battle tooltip sends, byte for byte
/// (`liblobby/lobby/lobby.lua:1399`), which is how a tooltip can say "running
/// for 23m 52s" about a room nobody has joined.
pub const GAME_STATUS_REQUEST: &str =
	r#"!#JSONRPC {"jsonrpc": "2.0", "method": "status", "params": ["game"], "id": 1}"#;

/// What a host answered about itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RpcStatus {
	/// A game is up. `waiting` is SPADS choosing start positions rather than
	/// playing yet, which it still counts as time on the clock.
	Game { seconds: u64, waiting: bool },
	/// No game running, and how long since the last one ended when it says.
	Lobby { since_last_game: Option<u64> },
}

/// Reads one `!#JSONRPC` answer.
///
/// Both shapes come back on the same channel and are told apart by which keys
/// are present, exactly as Chobby tells them apart (`lobby.lua:1758-1797`):
/// `result.game.status` carries `gameTime`, `result.battleLobby.status`
/// carries `delaySinceLastGame`.
pub fn parse_rpc(text: &str) -> Option<RpcStatus> {
	let json = text.strip_prefix(RPC_PREFIX)?;
	let rpc: serde_json::Value = serde_json::from_str(json).ok()?;
	let result = rpc.get("result")?;

	if let Some(status) = result.get("game").and_then(|game| game.get("status"))
		&& let Some(seconds) = status.get("gameTime").and_then(serde_json::Value::as_u64)
	{
		return Some(RpcStatus::Game {
			seconds,
			waiting: status.get("gameStatus").and_then(serde_json::Value::as_str)
				== Some("waiting"),
		});
	}

	let status = result
		.get("battleLobby")
		.and_then(|lobby| lobby.get("status"))?;
	status.get("battleStatus")?;
	Some(RpcStatus::Lobby {
		since_last_game: status
			.get("delaySinceLastGame")
			.and_then(serde_json::Value::as_u64),
	})
}

pub fn parse(text: &str) -> Option<Announcement> {
	let body = text.strip_prefix("* ")?;

	if let Some(json) = body.strip_prefix("BarManager|") {
		return Some(Announcement::BarManager { json: json.into() });
	}
	if let Some(since) = body.strip_prefix("A game is in progress since ")
		&& let Some(elapsed_secs) = spoken_duration(since)
	{
		return Some(Announcement::GameInProgress { elapsed_secs });
	}
	if let Some(rest) = body.strip_prefix("Vote in progress: ") {
		return parse_progress(rest);
	}
	if let Some(rest) = body.strip_prefix("AI ")
		&& let Some((bot, options)) = rest.split_once(" options are set to ")
	{
		return Some(Announcement::AiOptions {
			bot: bot.into(),
			options: python_dict(options).or_else(|| perl_pairs(options))?,
		});
	}
	if body.starts_with("Failed to configure AI bot ")
		|| body.ends_with(" is not an option an AI can be given here.")
	{
		return Some(Announcement::AiOptionsRefused);
	}
	if let Some(rest) = body.strip_prefix("Adding player ")
		&& let Some((name, rest)) = rest.split_once(" in ID ")
		&& let Some(id) = rest.split(' ').next().and_then(|id| id.parse().ok())
	{
		return Some(Announcement::PlayerAdded {
			name: name.into(),
			id,
		});
	}
	if let Some(rest) = body.strip_prefix("Vote for command ") {
		let (command, rest) = quoted(rest)?;
		let passed = rest.trim_start().starts_with("passed");
		let failed = rest.trim_start().starts_with("failed");
		return (passed || failed).then_some(Announcement::VoteEnded { command, passed });
	}
	if let Some(rest) = body.strip_prefix("Battle setting changed by ") {
		let (by, rest) = rest.split_once(" (")?;
		let (key, value) = rest.strip_suffix(')')?.split_once('=')?;
		return Some(Announcement::SettingChanged {
			by: by.into(),
			key: key.to_ascii_lowercase(),
			value: value.into(),
		});
	}
	if body.starts_with("Vote cancelled")
		|| body.starts_with("Cancelling ")
		|| body.starts_with("Game starting, cancelling")
	{
		return Some(Announcement::VoteCancelled);
	}
	if let Some((by, rest)) = body.split_once(" called a vote for command ") {
		let (command, _) = quoted(rest)?;
		return Some(Announcement::VoteCalled {
			by: by.into(),
			command,
		});
	}
	None
}

/// Tells the host's BAR plugin an AI's options, its difficulty above all. It
/// takes the whole set and keeps nothing of the one before, only from whoever
/// added the AI, and says back what it kept ([`Announcement::AiOptions`]).
pub fn ai_options_request(bot: &str, options: &BTreeMap<String, String>) -> String {
	format!("!aiProfile {bot} {}", serde_json::json!(options))
}

/// A flat Python dict as `str()` writes one: `{'profile': 'easy', 'cheating':
/// True}`. JSON reads the same. Values come back as the start script spells
/// them, so `True` is `true`. `None` for anything nested or cut short: half an
/// answer about an AI is not one.
fn python_dict(text: &str) -> Option<BTreeMap<String, String>> {
	let mut rest = text.trim().strip_prefix('{')?.trim_start();
	let mut dict = BTreeMap::new();
	while !rest.starts_with('}') {
		let (key, after) = python_string(rest)?;
		let after = after.trim_start().strip_prefix(':')?.trim_start();
		let (value, after) = python_string(after).or_else(|| {
			let end = after.find([',', '}'])?;
			let bare = after[..end].trim();
			let plain = !bare.is_empty()
				&& bare
					.chars()
					.all(|c| c.is_ascii_alphanumeric() || "+-._".contains(c));
			let value = match bare {
				"True" => "true".to_owned(),
				"False" => "false".to_owned(),
				other => other.to_owned(),
			};
			plain.then_some((value, &after[end..]))
		})?;
		dict.insert(key, value);
		rest = after.trim_start();
		rest = match rest.strip_prefix(',') {
			Some(more) => more.trim_start(),
			None if rest.starts_with('}') => rest,
			None => return None,
		};
	}
	(rest == "}").then_some(dict)
}

/// The same as `BarChobby.pm` joins it: `cheating: "1", profile: "easy"`. No
/// value holds a quote, so nothing in one is escaped.
fn perl_pairs(text: &str) -> Option<BTreeMap<String, String>> {
	let mut pairs = BTreeMap::new();
	let mut rest = text;
	loop {
		let (key, after) = rest.split_once(": \"")?;
		let (value, after) = after.split_once('"')?;
		if !key.chars().all(|c| c.is_alphanumeric() || c == '_') {
			return None;
		}
		pairs.insert(key.to_owned(), value.to_owned());
		if after.is_empty() {
			return Some(pairs);
		}
		rest = after.strip_prefix(", ")?;
	}
}

/// The quoted string `text` begins with, and whatever follows it. Python picks
/// double quotes when the string holds a single one.
fn python_string(text: &str) -> Option<(String, &str)> {
	let quote = text.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
	let mut value = String::new();
	let mut chars = text.char_indices().skip(1);
	while let Some((at, c)) = chars.next() {
		match c {
			'\\' => match chars.next()?.1 {
				escaped @ ('\\' | '\'' | '"') => value.push(escaped),
				_ => return None,
			},
			c if c == quote => return Some((value, &text[at + c.len_utf8()..])),
			c => value.push(c),
		}
	}
	None
}

/// `"<cmd>" [y:1/2, n:0/1(2)] (25s remaining)`, where the `(max)` after a
/// required count only appears while it can still fall.
fn parse_progress(rest: &str) -> Option<Announcement> {
	let (command, rest) = quoted(rest)?;
	let counts = between(rest, '[', ']')?;
	let (yes_part, no_part) = counts.split_once(", n:")?;
	let (yes, yes_needed) = fraction(yes_part.trim().strip_prefix("y:")?)?;
	let (no, no_needed) = fraction(no_part)?;
	let remaining_secs = rest
		.rsplit_once('(')
		.and_then(|(_, tail)| tail.split('s').next()?.trim().parse().ok())
		.unwrap_or(0);
	Some(Announcement::VoteProgress {
		command,
		yes,
		yes_needed,
		no,
		no_needed,
		remaining_secs,
	})
}

/// `1/2` or `0/1(2)` — the parenthesised ceiling is not what we count against.
fn fraction(text: &str) -> Option<(u32, u32)> {
	let (have, needed) = text.trim().split_once('/')?;
	let needed = needed.split('(').next()?;
	Some((have.trim().parse().ok()?, needed.trim().parse().ok()?))
}

/// The first `"…"` and whatever follows it.
fn quoted(text: &str) -> Option<(String, &str)> {
	let start = text.find('"')? + 1;
	let end = start + text[start..].find('"')?;
	Some((text[start..end].to_owned(), &text[end + 1..]))
}

fn between(text: &str, open: char, close: char) -> Option<&str> {
	let start = text.find(open)? + open.len_utf8();
	let end = start + text[start..].find(close)?;
	Some(&text[start..end])
}

/// What a vote would do if it passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Proposal {
	/// `bSet <key> <value>`: the modoption a vote wants to change.
	SetOption { key: String, value: String },
	/// Anything else — a map change, `forcestart`, and so on.
	Other,
}

impl Proposal {
	/// SPADS echoes the command with the caller's own casing (`spads.pl:3026`).
	pub fn parse(command: &str) -> Proposal {
		let mut parts = command.split_whitespace();
		let is_bset = parts.next().is_some_and(|w| w.eq_ignore_ascii_case("bset"));
		let (Some(key), true) = (parts.next(), is_bset) else {
			return Proposal::Other;
		};
		Proposal::SetOption {
			key: key.to_ascii_lowercase(),
			value: parts.next().unwrap_or_default().to_owned(),
		}
	}
}

/// Who plays on in-game ID `id`, out of a `status game` answer: SPADS lists
/// every player under their ID (`getGameStatus`), marking those it added
/// mid-game with `+ `. `None` where the text is not such an answer.
///
/// `Id` is the in-game ID; `ID` in the same row is the account's.
pub fn players_on(text: &str, id: u32) -> Option<Vec<String>> {
	Some(
		game_clients(text)?
			.iter()
			.filter(|client| number(client, "Id") == Some(u64::from(id)))
			.filter_map(player_name)
			.collect(),
	)
}

/// A seat left in a running game: who left it, and the room's ally team it
/// belongs to, where anyone from that team still sits in the room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vacancy {
	pub name: String,
	pub ally_team: Option<u32>,
}

/// Who left the running game with nobody playing on their in-game ID since,
/// out of a `status game` answer: the names `!joinas` can still stand in for.
///
/// SPADS lists everyone the game started with, in the room or not, and
/// everyone it added since (`getGameStatus`), and `hJoinAs` looks the name up
/// in that same list -- so this is the one place a player who also left the
/// room can still be found. An ID is vacated when every row on it has gone.
/// `Spectating` is a player whose team lost, which is no seat to take; an
/// AI's row has no status and so never goes. `None` where the text is not
/// such an answer.
///
/// The answer's `Team` is SPADS's own number, handed out in the order it met
/// each team at the start -- players by ID, then AIs (`generateStartData`) --
/// so it is not the room's. `seated` says which room team a name sits on
/// now, player or AI, and a leaver goes on whichever one a teammate from the
/// game is found on.
pub fn vacated(text: &str, seated: impl Fn(&str) -> Option<u32>) -> Option<Vec<Vacancy>> {
	const GONE: [&str; 4] = ["Disconnected", "Timeouted", "Kicked", "Not connected"];
	struct Row {
		name: String,
		id: u64,
		team: Option<u64>,
		gone: bool,
	}
	let rows: Vec<Row> = game_clients(text)?
		.iter()
		.filter_map(|client| {
			let status = client.get("Status").and_then(serde_json::Value::as_str);
			Some(Row {
				name: player_name(client)?,
				id: number(client, "Id")?,
				team: number(client, "Team"),
				gone: status.is_some_and(|s| GONE.contains(&s)),
			})
		})
		.collect();
	let empty = |id: u64| rows.iter().all(|row| row.id != id || row.gone);
	let room_team = |team: Option<u64>| {
		rows.iter()
			.filter(|row| team.is_some() && row.team == team)
			.find_map(|row| seated(&row.name))
	};
	Some(
		rows.iter()
			.filter(|row| empty(row.id))
			.map(|row| Vacancy {
				name: row.name.clone(),
				ally_team: room_team(row.team),
			})
			.collect(),
	)
}

/// The people the running game started with, out of a `status game` answer.
///
/// SPADS lists them from its own copy of the start roster, those who have left
/// included, with the account and the skill tag each had then (`hApiStatus`).
/// Those it added since are marked `+ ` and left out.
///
/// The room's team for each is where that team's people and AIs sit now, as in
/// [`vacated`]. `None` where that leaves a team unplaced, one team in two
/// places or two in one: somebody has moved, and which side was which would be
/// a guess. `None` too where the text is not such an answer.
pub fn game_seats(text: &str, seated: impl Fn(&str) -> Option<u32>) -> Option<Vec<GameSeat>> {
	let clients = game_clients(text)?;
	let text_of = |client: &serde_json::Value, key: &str| {
		client.get(key).and_then(|v| v.as_str()).map(str::to_owned)
	};
	let started: Vec<_> = clients
		.iter()
		.filter_map(|client| Some((client, text_of(client, "Name")?, number(client, "Team")?)))
		.filter(|(_, name, _)| !name.starts_with("+ "))
		.collect();
	let mut room_teams: BTreeMap<u64, u32> = BTreeMap::new();
	for (client, _, team) in &started {
		if let Some(here) = player_name(client).and_then(|name| seated(&name))
			&& *room_teams.entry(*team).or_insert(here) != here
		{
			return None;
		}
	}
	if room_teams.values().collect::<BTreeSet<_>>().len() != room_teams.len() {
		return None;
	}
	started
		.into_iter()
		.filter(|(_, name, _)| !name.ends_with(" (bot)"))
		.map(|(client, name, team)| {
			Some(GameSeat {
				name,
				ally_team: *room_teams.get(&team)?,
				user_id: number(client, "ID"),
				skill: text_of(client, "Skill"),
			})
		})
		.collect()
}

/// An AI the running game started with, as the host lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameBot {
	/// Its name in the room (`ScavengersDefenseAI(1)`).
	pub name: String,
	/// The AI the engine runs for it (`ScavengersAI`, `BARb`…).
	pub ai: String,
	pub owner: String,
}

/// The AIs the running game started with, out of a `status game` answer.
///
/// SPADS lists them from its own copy of the start roster
/// (`getGameStatus`, `$p_runningBattle->{bots}`), so they are there whether
/// or not their owners stayed: teiserver takes a leaver's AIs off the lobby,
/// and a room joined after that shows none. A bot's row has no `Status`;
/// its `Version` is `<ai> (<owner>)` (`spads.pl:12429`). `None` where the
/// text is not such an answer; an answer naming no AI is an empty list.
pub fn game_bots(text: &str) -> Option<Vec<GameBot>> {
	Some(
		game_clients(text)?
			.iter()
			.filter_map(|client| {
				let name = client.get("Name")?.as_str()?.strip_suffix(" (bot)")?;
				let version = client
					.get("Version")
					.and_then(serde_json::Value::as_str)
					.unwrap_or_default();
				let (ai, owner) = version
					.strip_suffix(')')
					.and_then(|version| version.rsplit_once(" ("))
					.unwrap_or((version, ""));
				Some(GameBot {
					name: name.to_owned(),
					ai: ai.to_owned(),
					owner: owner.to_owned(),
				})
			})
			.collect(),
	)
}

/// The `result.game.clients` rows of a `status game` answer.
fn game_clients(text: &str) -> Option<Vec<serde_json::Value>> {
	let mut rpc: serde_json::Value = serde_json::from_str(text.strip_prefix(RPC_PREFIX)?).ok()?;
	match rpc.pointer_mut("/result/game/clients")?.take() {
		serde_json::Value::Array(rows) => Some(rows),
		_ => None,
	}
}

/// A row's number under `key`, which comes as a number or a numeric string.
fn number(client: &serde_json::Value, key: &str) -> Option<u64> {
	match client.get(key)? {
		serde_json::Value::Number(n) => n.as_u64(),
		serde_json::Value::String(s) => s.parse().ok(),
		_ => None,
	}
}

/// A row's name as the room has it: without the `+ ` SPADS marks a mid-game
/// addition with, or the ` (bot)` it puts after an AI's.
fn player_name(client: &serde_json::Value) -> Option<String> {
	let name = client.get("Name")?.as_str()?;
	let name = name.trim_start_matches("+ ");
	Some(name.strip_suffix(" (bot)").unwrap_or(name).to_owned())
}

/// A vote the room is holding right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoteState {
	pub command: String,
	pub by: Option<String>,
	pub proposal: Proposal,
	pub yes: u32,
	pub yes_needed: u32,
	pub no: u32,
	pub no_needed: u32,
	pub remaining_secs: u32,
}

impl VoteState {
	pub fn called(by: String, command: String) -> Self {
		Self {
			proposal: Proposal::parse(&command),
			command,
			by: Some(by),
			yes: 1,
			yes_needed: 0,
			no: 0,
			no_needed: 0,
			remaining_secs: 0,
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_actor_of_an_announcement_is_read_off_by_or_called() {
		assert!(acted_by(
			"* Battle setting changed by Sky (startmetal=1000)",
			"Sky"
		));
		assert!(acted_by(
			"* Preset \"custom\" (Custom Battle) applied by sky",
			"Sky"
		));
		assert!(acted_by(
			"* Sky called a vote for command \"bSet a 1\"",
			"Sky"
		));
		assert!(!acted_by(
			"* Battle setting changed by Skywalker (a=1)",
			"Sky"
		));
		assert!(!acted_by("* Sky, you are not allowed to do that", "Sky"));
		assert!(!acted_by("* Battle setting changed by Sky (a=1)", ""));
	}

	#[test]
	fn what_an_ai_was_told_is_read_off_the_hosts_line() {
		let told = |options: &str| match parse(&format!(
			"* AI BARbarianAI(1) options are set to {options}"
		)) {
			Some(Announcement::AiOptions { bot, options }) => {
				assert_eq!(bot, "BARbarianAI(1)");
				Some(options.into_iter().collect::<Vec<_>>())
			}
			_ => None,
		};
		let pairs = |pairs: &[(&str, &str)]| {
			Some(
				pairs
					.iter()
					.map(|(key, value)| (key.to_string(), value.to_string()))
					.collect::<Vec<_>>(),
			)
		};
		assert_eq!(told("{'profile': 'easy'}"), pairs(&[("profile", "easy")]));
		assert_eq!(
			told(r#"{'profile': "it's, {mine}", 'cheating': True, 'n': -1.5}"#),
			pairs(&[
				("cheating", "true"),
				("n", "-1.5"),
				("profile", "it's, {mine}")
			])
		);
		assert_eq!(told("{}"), pairs(&[]));
		assert_eq!(
			told(r#"{"profile": "easy"}"#),
			pairs(&[("profile", "easy")])
		);
		assert_eq!(
			told(r#"cheating: "1", profile: "a, b: {c}\""#),
			pairs(&[("cheating", "1"), ("profile", r"a, b: {c}\")])
		);
		for broken in [
			"{'profile': {'a': 1}}",
			"{'profile': 'ea",
			"{'profile' 'easy'}",
			"{'profile': 'easy'} and more",
			"{'profile': }",
			"easy",
			r#"cheating: "1", profile: "ea"#,
			r#"cheating: "1","#,
			r#"profile: {a: "1""#,
			r#"profile: "easy" and more"#,
		] {
			assert_eq!(told(broken), None, "{broken}");
		}
	}

	#[test]
	fn a_hosts_answer_to_a_command_is_told_from_its_chatter() {
		for answer in [
			"* Battle setting changed by Sky (startmetal=1000)",
			"* Battle setting \"debugcommands\" is already set to value \"\"",
			"* Global setting changed by Sky (nbTeams=1)",
			"* Invalid command \"pip\"",
			"* Map is already set to \"Full Metal Plate 1.7\"",
			"* Preset \"custom\" (Custom Battle) applied by Sky",
			"* Sky, you must specify a user to boss.",
		] {
			assert!(answers_command(answer, "Sky"), "{answer}");
		}
		for chatter in [
			"* Vote in progress: \"bSet a 1\" [y:1/2, n:0/1(2)] (25s remaining)",
			"* A game is in progress since 5 min.",
			r#"* BarManager|{"BattleStateChanged": {"boss": "Sky"}}"#,
			"Sky: hello",
			"* Boss mode enabled for Sky",
		] {
			assert!(!answers_command(chatter, "Sky"), "{chatter}");
		}
	}

	#[test]
	fn a_host_answers_how_long_its_game_has_been_going() {
		let answer = r#"!#JSONRPC {"jsonrpc":"2.0","result":{"game":{"status":{"gameTime":1432,"gameStatus":"running"}}},"id":1}"#;
		assert_eq!(
			parse_rpc(answer),
			Some(RpcStatus::Game {
				seconds: 1432,
				waiting: false
			})
		);
	}

	#[test]
	fn choosing_start_positions_is_still_time_on_the_clock() {
		let answer = r#"!#JSONRPC {"jsonrpc":"2.0","result":{"game":{"status":{"gameTime":12,"gameStatus":"waiting"}}},"id":1}"#;
		assert_eq!(
			parse_rpc(answer),
			Some(RpcStatus::Game {
				seconds: 12,
				waiting: true
			})
		);
	}

	#[test]
	fn a_room_with_no_game_says_how_long_since_the_last_one() {
		let answer = r#"!#JSONRPC {"jsonrpc":"2.0","result":{"battleLobby":{"status":{"battleStatus":"waiting","delaySinceLastGame":300}}},"id":1}"#;
		assert_eq!(
			parse_rpc(answer),
			Some(RpcStatus::Lobby {
				since_last_game: Some(300)
			})
		);
		// A host that has never run one answers null, which is not a failure.
		let fresh = r#"!#JSONRPC {"jsonrpc":"2.0","result":{"battleLobby":{"status":{"battleStatus":"waiting","delaySinceLastGame":null}}},"id":1}"#;
		assert_eq!(
			parse_rpc(fresh),
			Some(RpcStatus::Lobby {
				since_last_game: None
			})
		);
	}

	#[test]
	fn anything_else_on_that_channel_is_not_an_answer() {
		assert_eq!(parse_rpc("hello"), None);
		assert_eq!(parse_rpc("!#JSONRPC not json"), None);
		// The request we sent, echoed back to us.
		assert_eq!(parse_rpc(GAME_STATUS_REQUEST), None);
		// Machine either way, so neither belongs in the chat log.
		assert!(is_machine(GAME_STATUS_REQUEST));
	}

	#[test]
	fn an_answer_too_long_for_one_message_is_put_back_together() {
		let mut chunks = RpcChunks::default();
		// Whole in one message: passed straight through.
		assert_eq!(
			chunks.push("host", GAME_STATUS_REQUEST).as_deref(),
			Some(GAME_STATUS_REQUEST)
		);
		// Split (`spads.pl:3462`): nothing until the last piece.
		let first = r#"!#JSONRPC(1/2) {"result":{"game":{"status":{"gameTime":803,"#;
		assert_eq!(chunks.push("host", first), None);
		// Another host's answer in between is kept apart.
		assert_eq!(chunks.push("other", r#"!#JSONRPC(1/2) {"result":"#), None);
		let last = r#"!#JSONRPC(2/2) "gameStatus":"running"}}},"id":1}"#;
		let whole = chunks.push("host", last).unwrap();
		assert_eq!(
			parse_rpc(&whole),
			Some(RpcStatus::Game {
				seconds: 803,
				waiting: false
			})
		);
		// A piece is as unreadable as the whole, so it stays out of the chat.
		assert!(is_machine(first));
		assert_eq!(chunks.push("host", "hello"), None);
	}

	#[test]
	fn a_game_in_progress_is_read_out_of_the_welcome() {
		// The line as it arrives, from SPADS's `welcomeMsg` default.
		assert_eq!(
			parse("* A game is in progress since 28 minutes and 4 seconds."),
			Some(Announcement::GameInProgress {
				elapsed_secs: 28 * 60 + 4
			})
		);
	}

	#[test]
	fn however_many_units_it_happens_to_use() {
		// SPADS assembles the phrase from whichever units are non-zero, so the
		// shape is not fixed and the parse does not depend on it.
		assert_eq!(spoken_duration("45 seconds"), Some(45));
		assert_eq!(spoken_duration("1 minute and 1 second"), Some(61));
		assert_eq!(
			spoken_duration("1 hour, 5 minutes and 3 seconds"),
			Some(3_600 + 300 + 3)
		);
		assert_eq!(
			spoken_duration("2 days and 1 hour"),
			Some(2 * 86_400 + 3_600)
		);
	}

	#[test]
	fn a_line_with_no_duration_in_it_is_not_one() {
		assert_eq!(spoken_duration("ages"), None);
		assert_eq!(spoken_duration("7 parsecs"), None);
		// A sentence that merely resembles it stays chat.
		assert_eq!(parse("* A game is in progress since ages ago."), None);
	}

	#[test]
	fn the_boss_is_read_off_the_state_payload() {
		use super::boss;
		// What a live room actually sends.
		let json = r#"{"BattleStateChanged": {"locked": "unlocked", "teamSize": "4", "boss": "idifixnl"}}"#;
		assert_eq!(boss(json), Some("idifixnl".into()));

		// A room with nobody in charge says so with an empty string.
		assert_eq!(boss(r#"{"BattleStateChanged": {"boss": ""}}"#), None);

		// Anything else is not a claim about who is in charge.
		assert_eq!(boss(r#"{"onVoteStart": {}}"#), None);
		assert_eq!(boss("not json"), None);
	}

	#[test]
	fn only_a_state_payload_is_the_rooms_state() {
		use super::is_battle_state;
		assert!(is_battle_state(r#"{"BattleStateChanged": {"boss": ""}}"#));
		// A vote on the same channel is not; nor is a line that is not JSON.
		assert!(!is_battle_state(
			r#"{"onVoteStart": {"command": "forceStart"}}"#
		));
		assert!(!is_battle_state(r#"{"onVoteStop": {}}"#));
		assert!(!is_battle_state("not json"));
	}

	#[test]
	fn the_preset_is_read_off_the_state_payload_the_same_way() {
		use super::{auto_balance, preset};
		let json =
			r#"{"BattleStateChanged": {"preset": "Coop", "autoBalance": "Advanced", "boss": ""}}"#;
		assert_eq!(preset(json), Some("coop".into()));
		assert_eq!(auto_balance(json), Some("advanced".into()));
		// A host that does not say has not said; that is not `custom`.
		assert_eq!(preset(r#"{"BattleStateChanged": {"boss": "me"}}"#), None);
	}

	#[test]
	fn the_vote_lifecycle_spads_actually_prints() {
		let blob = "bG9jYWwgZm9v";
		assert_eq!(
			parse(&format!(
				"* Bob called a vote for command \"bSet tweakdefs1 {blob}\" [!vote y, !vote n, !vote b]"
			)),
			Some(Announcement::VoteCalled {
				by: "Bob".into(),
				command: format!("bSet tweakdefs1 {blob}")
			})
		);
		assert_eq!(
			parse("* Vote in progress: \"set map DSDR 4.0\" [y:1/2, n:0/1(2)] (25s remaining)"),
			Some(Announcement::VoteProgress {
				command: "set map DSDR 4.0".into(),
				yes: 1,
				yes_needed: 2,
				no: 0,
				no_needed: 1,
				remaining_secs: 25
			})
		);
		assert_eq!(
			parse("* Vote for command \"forcestart\" passed."),
			Some(Announcement::VoteEnded {
				command: "forcestart".into(),
				passed: true
			})
		);
		assert_eq!(
			parse("* Vote for command \"forcestart\" failed (delay expired)."),
			Some(Announcement::VoteEnded {
				command: "forcestart".into(),
				passed: false
			})
		);
		for cancelled in [
			"* Vote cancelled by Bob",
			"* Cancelling \"set map x\" vote (command executed directly by Bob)",
			"* Game starting, cancelling \"set map x\" vote",
			"* Vote cancelled, launching game...",
			"* Vote cancelled, preparing to launch game... (waiting for exclusive access to archives cache)",
		] {
			assert_eq!(
				parse(cancelled),
				Some(Announcement::VoteCancelled),
				"{cancelled}"
			);
		}
	}

	#[test]
	fn setting_changes_and_the_bar_side_channel() {
		assert_eq!(
			parse("* Battle setting changed by Bob (TweakDefs1=QUJD)"),
			Some(Announcement::SettingChanged {
				by: "Bob".into(),
				key: "tweakdefs1".into(),
				value: "QUJD".into()
			})
		);
		// Clearing a slot: the only place this shows up.
		assert!(matches!(
			parse("* Battle setting changed by Bob (tweakdefs1=)"),
			Some(Announcement::SettingChanged { value, .. }) if value.is_empty()
		));
		assert_eq!(
			parse("* BarManager|{\"onVoteStart\": {}}"),
			Some(Announcement::BarManager {
				json: "{\"onVoteStart\": {}}".into()
			})
		);
	}

	#[test]
	fn a_joinas_names_the_id_it_put_somebody_on() {
		for line in [
			"* Adding player me in ID 3",
			"* Adding player me in ID 3 (by bob)",
		] {
			assert_eq!(
				parse(line),
				Some(Announcement::PlayerAdded {
					name: "me".into(),
					id: 3
				}),
				"{line}"
			);
		}
		// Spectators get no ID.
		assert_eq!(parse("* Adding user me as spectator"), None);
	}

	#[test]
	fn who_plays_on_an_id_is_read_out_of_the_game_status() {
		let answer = r#"!#JSONRPC {"jsonrpc":"2.0","result":{"game":{"clients":[
			{"Name":"alice","Team":1,"Id":3,"ID":101},
			{"Name":"bob","Team":1,"Id":"3","ID":102},
			{"Name":"+ me","Team":1,"Id":3},
			{"Name":"eve","Team":0,"Id":0,"ID":103},
			{"Name":"watcher","Status":"Spectating"}
		],"status":{"gameTime":60}}},"id":1}"#;
		assert_eq!(
			players_on(answer, 3),
			Some(vec!["alice".into(), "bob".into(), "me".into()])
		);
		assert_eq!(players_on(answer, 7), Some(vec![]));
		assert_eq!(players_on(GAME_STATUS_REQUEST, 3), None);
	}

	#[test]
	fn a_seat_is_vacated_once_everyone_on_its_id_has_gone() {
		let answer = r#"!#JSONRPC {"jsonrpc":"2.0","result":{"game":{"clients":[
			{"Name":"quit","Team":0,"Id":1,"Status":"Disconnected"},
			{"Name":"dropped","Team":"1","Id":"2","Status":"Timeouted"},
			{"Name":"+ late","Team":1,"Id":2,"Status":"Kicked"},
			{"Name":"crashed","Team":0,"Id":3,"Status":"Not connected"},
			{"Name":"left","Team":1,"Id":4,"Status":"Disconnected"},
			{"Name":"+ stood-in","Team":1,"Id":4,"Status":"Playing"},
			{"Name":"beaten","Team":0,"Id":5,"Status":"Spectating"},
			{"Name":"BARb (bot)","Team":1,"Id":6,"Version":"BARb (host)"},
			{"Name":"solo","Team":2,"Id":7,"Status":"Disconnected"},
			{"Name":"watcher","Status":"Disconnected"}
		]}},"id":1}"#;
		// SPADS numbered its teams its own way; the room has them as 3 and 7.
		let room = |name: &str| match name {
			"stood-in" | "BARb" => Some(7),
			"beaten" => Some(3),
			_ => None,
		};
		let seat = |name: &str, ally_team| Vacancy {
			name: name.into(),
			ally_team,
		};
		assert_eq!(
			vacated(answer, room),
			Some(vec![
				seat("quit", Some(3)),
				seat("dropped", Some(7)),
				seat("late", Some(7)),
				seat("crashed", Some(3)),
				// Nobody from solo's team is left to say where it sat.
				seat("solo", None),
			])
		);
		assert_eq!(vacated(GAME_STATUS_REQUEST, room), None);
	}

	/// alice, bob and an AI against carol and dave; SPADS numbers the teams 0
	/// and 1. bob has gone, erin plays on his ID, and frank only watches.
	const TWO_TEAMS: &str = r#"!#JSONRPC {"jsonrpc":"2.0","result":{"game":{"clients":[
		{"Name":"alice","Team":0,"Id":0,"ID":101,"Skill":"[14.61]","Status":"Playing"},
		{"Name":"bob","Team":0,"Id":1,"ID":102,"Skill":"[31.2]","Status":"Disconnected"},
		{"Name":"+ erin","Team":0,"Id":1,"Status":"Playing"},
		{"Name":"BARb (bot)","Team":0,"Id":2,"Version":"BARb (alice)"},
		{"Name":"carol","Team":"1","Id":3,"ID":"103","Status":"Playing"},
		{"Name":"dave","Team":"1","Id":4,"ID":104,"Skill":"(20)","Status":"Playing"},
		{"Name":"frank","ID":105,"Skill":"[9]","Status":"Spectating"}
	]}},"id":1}"#;

	#[test]
	fn who_a_game_started_with_is_read_out_of_the_game_status() {
		let seat = |name: &str, ally_team, id, skill: Option<&str>| GameSeat {
			name: name.into(),
			ally_team,
			user_id: Some(id),
			skill: skill.map(Into::into),
		};
		// The room has SPADS's team 0 as its own 1, and the other way round.
		// erin came later, so where she sits says nothing.
		let room = |name: &str| match name {
			"alice" | "BARb" => Some(1),
			"dave" | "erin" => Some(0),
			_ => None,
		};
		assert_eq!(
			game_seats(TWO_TEAMS, room),
			Some(vec![
				seat("alice", 1, 101, Some("[14.61]")),
				seat("bob", 1, 102, Some("[31.2]")),
				seat("carol", 0, 103, None),
				seat("dave", 0, 104, Some("(20)")),
			])
		);
		assert_eq!(game_seats(GAME_STATUS_REQUEST, room), None);
	}

	#[test]
	fn a_game_whose_teams_the_room_cannot_place_names_nobody() {
		let nobody_left = |name: &str| (name == "alice").then_some(0);
		assert_eq!(game_seats(TWO_TEAMS, nobody_left), None);
		let sitting_apart = |name: &str| match name {
			"alice" => Some(0),
			"BARb" | "carol" | "dave" => Some(1),
			_ => None,
		};
		assert_eq!(game_seats(TWO_TEAMS, sitting_apart), None);
		let both_on_one = |name: &str| matches!(name, "alice" | "carol").then_some(0);
		assert_eq!(game_seats(TWO_TEAMS, both_on_one), None);
	}

	#[test]
	fn the_ais_a_game_started_with_are_read_out_of_the_game_status() {
		let answer = r#"!#JSONRPC {"jsonrpc":"2.0","result":{"game":{"clients":[
			{"Name":"alice","Team":0,"Id":0,"Status":"Playing"},
			{"Name":"ScavengersDefenseAI(1) (bot)","Team":1,"Id":1,"Version":"ScavengersAI (SimpleIdeas)"},
			{"Name":"BARb (bot)","Team":1,"Id":2,"Version":"BARb (host)"},
			{"Name":"Odd (bot)","Team":1,"Id":3,"Version":"OddAI"},
			{"Name":"watcher","Status":"Spectating"}
		]}},"id":1}"#;
		let bot = |name: &str, ai: &str, owner: &str| GameBot {
			name: name.into(),
			ai: ai.into(),
			owner: owner.into(),
		};
		assert_eq!(
			game_bots(answer),
			Some(vec![
				bot("ScavengersDefenseAI(1)", "ScavengersAI", "SimpleIdeas"),
				bot("BARb", "BARb", "host"),
				bot("Odd", "OddAI", ""),
			])
		);
		assert_eq!(game_bots(GAME_STATUS_REQUEST), None);
	}

	#[test]
	fn a_game_status_naming_no_ai_is_an_answer_too() {
		let answer = r#"!#JSONRPC {"jsonrpc":"2.0","result":{"game":{"clients":[
			{"Name":"alice","Team":0,"Id":0,"Status":"Playing"},
			{"Name":"bob","Team":1,"Id":1,"Status":"Playing"}
		]}},"id":1}"#;
		assert_eq!(game_bots(answer), Some(vec![]));
	}

	#[test]
	fn a_joiner_greeted_is_a_greeting_whoever_it_is() {
		assert!(is_greeting("* Hi tetrisface! Current battle type is coop."));
		assert!(is_greeting(
			"* Hi [AB]alice_2! Current battle type is team."
		));
		assert!(!is_greeting("Hi alice! Current battle type is coop."));
		assert!(!is_greeting(
			"* Hi there, alice! Current battle type is coop."
		));
		assert!(!is_greeting("* Hi alice! Welcome."));
	}

	#[test]
	fn ordinary_chat_is_not_an_announcement() {
		assert_eq!(parse("* Hi tetrisface! Current battle type is coop."), None);
		assert_eq!(parse("hello"), None);
		assert_eq!(parse("* Vote in progress: nonsense"), None);
	}

	#[test]
	fn a_tweak_vote_is_recognised_whatever_the_caller_typed() {
		assert_eq!(
			Proposal::parse("bSet TweakDefs1 QUJD"),
			Proposal::SetOption {
				key: "tweakdefs1".into(),
				value: "QUJD".into()
			}
		);
		assert_eq!(Proposal::parse("set map DSDR"), Proposal::Other);
		assert_eq!(
			Proposal::parse("bset tweakdefs1"),
			Proposal::SetOption {
				key: "tweakdefs1".into(),
				value: String::new()
			},
			"clearing a slot"
		);
	}
}
