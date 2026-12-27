//! The settings shape. Every field has a default so a partial file is valid;
//! unknown keys are kept on disk and ignored here, and a value a newer build
//! wrote that this one has no name for reads as the default (`lenient`).

use std::collections::BTreeMap;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub const SCHEMA_FILE: &str = "settings.schema.json";

/// Reads a value this build has no name for as the field's default, so a file
/// a newer build wrote still opens here: a variant added later is no reason
/// to refuse the whole file. The file keeps what it said, since a write only
/// touches what changed.
fn lenient<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
	D: serde::Deserializer<'de>,
	T: serde::de::DeserializeOwned + Default,
{
	let value = serde_json::Value::deserialize(deserializer)?;
	Ok(T::deserialize(&value).unwrap_or_else(|err| {
		tracing::warn!(%value, %err, "settings: unknown value read as the default");
		T::default()
	}))
}

/// Reads a list keeping the entries this build can read, so one entry of a
/// kind added later does not take the whole file with it. An entry left out
/// is not in what this build writes back, should it write the list.
fn lenient_list<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
	D: serde::Deserializer<'de>,
	T: serde::de::DeserializeOwned,
{
	let items = Vec::<serde_json::Value>::deserialize(deserializer)?;
	Ok(items
		.iter()
		.filter_map(|item| match T::deserialize(item) {
			Ok(read) => Some(read),
			Err(err) => {
				tracing::warn!(%item, %err, "settings: unreadable entry left out");
				None
			}
		})
		.collect())
}

/// BAR's lobby server: the one every install starts with, until BAR's
/// launcher config names another.
pub const DEFAULT_HOST: &str = "server4.beyondallreason.info";

/// Recoil's own lobby server, the engine's: uberserver, behind a certificate
/// it made itself, so trusted on first use.
pub const RECOIL_HOST: &str = "lobby.recoilengine.org";

/// Where Recoil's games are: springrts' rapid, which Recoil's lobby keeps
/// none of its own beside.
pub const SPRINGRTS_RAPID: &str = "https://repos.springrts.com/repos.gz";

/// The mods server: modlobby's own lobby, whose autohosts enable mods on top
/// of games. Its games come through BAR's rapid, so it names none of its own.
pub const MODS_HOST: &str = "server.pve.bar";

/// The host of the servers entry that is not a server: whoever on the local
/// network is hosting a room. Nothing resolves it; the app points it at an
/// address when a room is hosted or joined. The same string as `lan::LAN_ID`.
pub const LAN_HOST: &str = "lan";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS, Default)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct Settings {
	/// Points editors at the schema next to the file.
	#[serde(rename = "$schema", skip_serializing_if = "Option::is_none")]
	pub schema: Option<String>,
	/// The lobby servers, in the order the app lists them. A fresh install
	/// has BAR's.
	pub servers: Vec<ServerEntry>,
	/// The one server a file from before `servers` named; read to build that
	/// list, never written.
	#[serde(skip_serializing)]
	#[schemars(skip)]
	#[ts(skip)]
	pub server: Server,
	pub account: Account,
	pub connection: Connection,
	pub paths: Paths,
	pub battle_list: BattleList,
	pub chat: Chat,
	pub notifications: Notifications,
	pub overlay: Overlay,
	pub play: Play,
	pub tweaks: Tweaks,
	pub logging: Logging,
	pub updates: Updates,
	pub ui: Ui,
	pub lan: Lan,
	pub games: Games,
	pub mods: Mods,
}

/// Games from anywhere but the rooms' own rapid servers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct Games {
	/// Where exactly one game is to be had, above every list and above the
	/// room's own rapid: a room naming `name` gets it from `source` and from
	/// nowhere else.
	#[serde(deserialize_with = "lenient_list")]
	pub overrides: Vec<GameOverride>,
}

/// Mods: whose code you have agreed to run. A lobby's mods are fetched,
/// built and run only once their repositories are listed here; the Mods tab
/// asks for the rest.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct Mods {
	/// Repositories, or single commits of them, whose mods may run.
	#[serde(deserialize_with = "lenient_list")]
	pub trusted: Vec<Trusted>,
	/// Whether a repository allowed from now on asks again at each new
	/// commit. The repositories already listed keep their own choice.
	pub new_per_commit: bool,
	/// Whether BAR runs in the sandbox too. It keeps its settings, replays
	/// and widgets where they are either way.
	pub sandbox_bar: bool,
	/// Games other than BAR that run outside the sandbox, with your own
	/// rights: for a game the sandbox refuses or breaks.
	#[serde(deserialize_with = "lenient_list")]
	pub open_games: Vec<OpenGame>,
}

/// One game other than BAR that runs outside the sandbox. Every field is
/// required: an entry missing one is dropped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OpenGame {
	/// The game's name without its version, lower-cased: what its settings
	/// are kept under.
	pub game: String,
	/// The game's name as shown.
	pub label: String,
	/// When this was given, RFC 3339.
	pub since: String,
}

/// One repository you allow, or one commit of it. Every field is required:
/// an entry that does not say whether it is sandboxed is dropped, never
/// read as off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Trusted {
	/// `owner/repo` on GitHub.
	pub repo: String,
	/// A whole commit hash: this commit and no other. `None`: the
	/// repository, any commit on its default branch or on the branch a
	/// lobby's host names. The file writes a repository that asks at each
	/// commit as `"none"`, which a build from before reads as a commit no
	/// lobby pins, not as every commit.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub commit: Option<String>,
	/// For the repository: whether it asks again at each new commit, which
	/// leaves this entry trusting no commit on its own. The commits allowed
	/// one at a time are entries of their own. Always written, so a file
	/// from before is told apart by its absence.
	#[serde(default)]
	pub per_commit: bool,
	/// For the repository: the commit its lobby ran when it was allowed
	/// there. Shown, never trusted.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub allowed_at: Option<String>,
	/// Whether its games run inside the sandbox. Off runs mod code with
	/// your own rights: only for mods you have read.
	pub sandboxed: bool,
	/// When this was given, RFC 3339.
	pub since: String,
}

/// One game, by its exact name, and where it comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GameOverride {
	/// The game's name exactly as rooms report it, e.g.
	/// `SplinterFaction 0.1.86`. Nothing else matches: not the next version,
	/// not a different case.
	pub name: String,
	pub source: GameSource,
}

/// One way to fetch a game, in coilbox's hub format
/// (`{kind, value, asset?, filename?}`), so a list, the hub and an override
/// all say it the same way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "kind", rename_all = "lowercase")]
#[ts(export)]
pub enum GameSource {
	/// A rapid tag, e.g. `evo:stable`: the game is on the community's rapid
	/// master ([`SPRINGRTS_RAPID`]), and the room's version is fetched from
	/// there by its name.
	Rapid { value: String },
	/// A file at an https address; `filename` is what to save it as.
	Url {
		value: String,
		#[serde(default, skip_serializing_if = "Option::is_none")]
		filename: Option<String>,
	},
	/// A GitHub repository's releases, `owner/repo`; `asset` is a fragment of
	/// the file name that picks among a release's files.
	Github {
		value: String,
		#[serde(default, skip_serializing_if = "Option::is_none")]
		asset: Option<String>,
	},
	/// A GitLab project's releases: `group/project` on gitlab.com, or
	/// `https://<host>/<group>/<project>` on another; `asset` as for GitHub.
	Gitlab {
		value: String,
		#[serde(default, skip_serializing_if = "Option::is_none")]
		asset: Option<String>,
	},
	/// A Forgejo or Gitea repository's releases: `owner/repo` on Codeberg, or
	/// `https://<host>/<owner>/<repo>` on another; `asset` as for GitHub.
	Forgejo {
		value: String,
		#[serde(default, skip_serializing_if = "Option::is_none")]
		asset: Option<String>,
	},
	/// A GitHub repository's commit, built: the one the room's version names
	/// by its last part (`test-31368-8379d65`), with that version written
	/// over `placeholder` (`$VERSION` unless said) in its `modinfo.lua`. Kept
	/// only when it is the room's copy.
	Git {
		value: String,
		#[serde(default, skip_serializing_if = "Option::is_none")]
		placeholder: Option<String>,
	},
}

/// Games with people on the local network, with no server between you.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct Lan {
	/// Whether the lobby listens for rooms on the network, and offers to
	/// announce one of yours.
	///
	/// Off. Everything else the lobby does it does to a server you chose;
	/// this listens on a multicast group and a broadcast address, and hosting
	/// tells the whole network your name and what you are playing. That is
	/// worth asking for rather than assuming, on a laptop that may be on a
	/// network you do not own. Nothing about it starts until this is on.
	pub enabled: bool,
}

impl Settings {
	/// What a fresh install gets: the defaults, BAR's server, and the schema pointer.
	pub fn initial() -> Self {
		Self {
			schema: Some(format!("./{SCHEMA_FILE}")),
			// No LAN row: `lan.enabled` is off, and `ensure_lan` adds one the
			// moment it is turned on.
			servers: vec![
				ServerEntry::bar(),
				ServerEntry::mods(),
				ServerEntry::recoil(),
			],
			..Self::default()
		}
	}

	/// Keeps the servers every install has on the list, whatever the file
	/// says: BAR's first, where it always was, the mods server second, and
	/// Recoil's after them. An entry from before there were such servers is
	/// taken for its own by its host -- and BAR's, which raced 8201 as well
	/// as 8200 only because every server did, gets the one port BAR's
	/// launcher config names. The mods server's card sheds 8200 the same
	/// way: it raced both ports for a day.
	pub(crate) fn ensure_builtins(&mut self) {
		for entry in &mut self.servers {
			if entry.builtin == Some(Builtin::Mods) {
				// What it had for a day; a name or ports of the user's own stay.
				if entry.name == "pve.bar" {
					entry.name = ServerEntry::mods().name;
				}
				if entry.ports == [8200, 8201] {
					entry.ports = ServerEntry::mods().ports;
				}
			}
			if entry.builtin.is_some() {
				continue;
			}
			let host = entry.host.trim().to_ascii_lowercase();
			if host == DEFAULT_HOST {
				entry.builtin = Some(Builtin::Bar);
				if entry.ports == [8200, 8201] {
					entry.ports = vec![8200];
				}
			} else if host == MODS_HOST {
				entry.builtin = Some(Builtin::Mods);
			} else if host == RECOIL_HOST {
				entry.builtin = Some(Builtin::Recoil);
			}
		}
		if !self.has_builtin(Builtin::Bar) {
			self.servers.insert(0, ServerEntry::bar());
		}
		// Second whatever the file says: the list has no way to reorder, so
		// this is the one place the order is decided.
		let mods = self
			.servers
			.iter()
			.position(|entry| entry.builtin == Some(Builtin::Mods))
			.map_or_else(ServerEntry::mods, |at| self.servers.remove(at));
		let after_bar = self.after_builtin(Builtin::Bar);
		self.servers.insert(after_bar, mods);
		if !self.has_builtin(Builtin::Recoil) {
			let after_mods = self.after_builtin(Builtin::Mods);
			self.servers.insert(after_mods, ServerEntry::recoil());
		}
	}

	fn has_builtin(&self, which: Builtin) -> bool {
		self.servers
			.iter()
			.any(|entry| entry.builtin == Some(which))
	}

	/// The place right after `which`'s entry; the front when it has none.
	fn after_builtin(&self, which: Builtin) -> usize {
		self.servers
			.iter()
			.position(|entry| entry.builtin == Some(which))
			.map_or(0, |at| at + 1)
	}

	/// Keeps the server list's LAN row in step with `lan.enabled`: a row
	/// while it is on, none while it is off. A list emptied on purpose stays
	/// empty.
	///
	/// The row is rebuilt rather than remembered, so the name you appear as
	/// on the network is the one thing a switch off and on again forgets.
	///
	/// It names no map search: a room on the LAN plays what nobody publishes,
	/// and the runtime falls back to springfiles for any map it cannot place
	/// (`lobby_runtime`'s `map_searches_for`), so a default here would be the
	/// same answer written twice.
	pub(crate) fn ensure_lan(&mut self) {
		if self.servers.is_empty() {
			return;
		}
		match self.lan.enabled {
			true if !self.servers.iter().any(ServerEntry::is_lan) => {
				self.servers.push(ServerEntry::lan());
			}
			false => self.servers.retain(|entry| !entry.is_lan()),
			true => {}
		}
	}

	/// Lets a server's own startup login follow the account's again once the
	/// account's changes, where the two agreed until then (see
	/// `ServerEntry::auto_login`). `before` is the settings as they were.
	pub(crate) fn follow_auto_login(&mut self, before: &Settings) {
		let was = before.account.auto_login;
		if self.account.auto_login == was {
			return;
		}
		for entry in &mut self.servers {
			if entry.auto_login == Some(was) {
				entry.auto_login = None;
			}
		}
	}

	/// The server list a file from before there was one meant: its one
	/// server, with the account and the channels that went with it.
	pub(crate) fn migrate(&mut self) {
		let server = &self.server;
		self.servers = vec![ServerEntry {
			builtin: None,
			host: server.host.clone(),
			name: if server.host == DEFAULT_HOST {
				"BAR".into()
			} else {
				String::new()
			},
			ports: vec![server.plain_port, server.tls_port],
			allow_unencrypted: server.encryption == Encryption::None,
			website: None,
			rapid: None,
			maps: None,
			username: self.account.username.clone(),
			channels: self.chat.channels.clone(),
			auto_login: None,
		}];
	}
}

/// A server every install has: its card stays on the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum Builtin {
	/// BAR's own. Where it is follows BAR's launcher config: a host, port
	/// or name that still says what the config said is moved with it.
	Bar,
	/// Recoil's, the engine's own lobby.
	Recoil,
	/// The mods server, modlobby's own: where its autohosts enable mods on
	/// top of games, and where the Mods pane registers you.
	Mods,
}

/// A lobby server, and the account on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct ServerEntry {
	/// Which of the servers every install has this is, if it is one.
	#[serde(deserialize_with = "lenient")]
	pub builtin: Option<Builtin>,
	/// Where it is. The server is known by this, trimmed and lowercased, so
	/// changing it makes a different server: a new account, a new password.
	pub host: String,
	/// What the app calls it; the host when empty.
	pub name: String,
	/// Ports to try, each both encrypted ways (`STLS` and TLS) at once; the
	/// way that answers first is remembered and tried first next time.
	pub ports: Vec<u16>,
	/// Whether an unencrypted connection will do once every encrypted way has
	/// failed. Off unless the server has nothing else: the password and every
	/// message would cross the network readable.
	pub allow_unencrypted: bool,
	/// Where the server's web pages are — a forgotten password is reset
	/// there — when that is not `https://<host>`.
	pub website: Option<String>,
	/// The server's own rapid master index (`https://…/repos.gz`), where the
	/// games its rooms run are published. Without one its games are looked
	/// for in BAR's, which is right for a server running stock BAR. A game is
	/// only ever looked for in its own server's index: a mod's name is never
	/// sent to BAR's servers, nor to any other server's.
	pub rapid: Option<String>,
	/// The server's own map search (`https://…/find`, the springfiles API
	/// pr-downloader speaks), for maps of its own. Asked only for a map that
	/// is not one of BAR's; BAR's search is asked only for those that are.
	pub maps: Option<String>,
	/// The account on this server.
	pub username: String,
	/// Channels to rejoin at login. The server forgets you were in them the
	/// moment you disconnect, so remembering is the client's job — and keeping
	/// it here means you can also just write one in.
	pub channels: Vec<String>,
	/// Whether this server is logged in to at startup; `null` follows
	/// `account.autoLogin`. A value that matches that one follows it again
	/// the next time it changes: until then it was agreeing, not overriding.
	pub auto_login: Option<bool>,
}

impl ServerEntry {
	/// Whether this server is logged in to at startup: its own answer, else
	/// the account's -- and never without a remembered password to do it with.
	pub fn logs_in_at_start(&self, account: &Account) -> bool {
		account.remember_password && self.auto_login.unwrap_or(account.auto_login)
	}

	/// BAR's own, as modlobby was built knowing it: 8200, the one port BAR's
	/// launcher config names, unencrypted. Since 2026-10-17 its teiserver
	/// answers `STLS` by hanging up and listens on no TLS port, as Chobby
	/// never asked for either; Tachyon is where BAR's encryption is. A file
	/// from before keeps the `false` it says, and the login form asks.
	pub fn bar() -> Self {
		Self {
			builtin: Some(Builtin::Bar),
			host: DEFAULT_HOST.into(),
			name: "BAR".into(),
			ports: vec![8200],
			allow_unencrypted: true,
			..Self::default()
		}
	}

	/// The mods server, a teiserver of our own: TLS on 8201, which greets
	/// sooner than `STLS` on 8200 does and needs no fallback. Its website is
	/// where the registration picture and a forgotten password are, and its
	/// games come through BAR's rapid, so it names none of its own.
	pub fn mods() -> Self {
		Self {
			builtin: Some(Builtin::Mods),
			host: MODS_HOST.into(),
			name: "modserver".into(),
			ports: vec![8201],
			website: Some(format!("https://{MODS_HOST}")),
			..Self::default()
		}
	}

	/// Recoil's own. uberserver: STLS on 8200, and 8201 is its UDP port,
	/// where a TCP connection only waits out its timeout.
	pub fn recoil() -> Self {
		Self {
			builtin: Some(Builtin::Recoil),
			host: RECOIL_HOST.into(),
			name: "Recoil Official".into(),
			ports: vec![8200],
			rapid: Some(SPRINGRTS_RAPID.into()),
			..Self::default()
		}
	}

	/// The local network. Unencrypted on purpose: the host is in the same
	/// room, and there is no certificate anyone could check. `username` is
	/// the name to appear as; no channels, since there is no server to have
	/// them.
	pub fn lan() -> Self {
		Self {
			host: LAN_HOST.into(),
			name: "LAN".into(),
			ports: vec![8200],
			allow_unencrypted: true,
			channels: Vec::new(),
			..Self::default()
		}
	}

	pub fn is_lan(&self) -> bool {
		self.host.trim().eq_ignore_ascii_case(LAN_HOST)
	}
}

impl Default for ServerEntry {
	fn default() -> Self {
		Self {
			builtin: None,
			host: String::new(),
			name: String::new(),
			// teiserver's own: plain (and `STLS`) on 8200, TLS on 8201.
			ports: vec![8200, 8201],
			allow_unencrypted: false,
			website: None,
			rapid: None,
			maps: None,
			username: String::new(),
			// Where the server puts everyone, and where the announcements are.
			channels: vec!["main".into()],
			auto_login: None,
		}
	}
}

/// Which teiserver to talk to, as files from before `servers` said it.
///
/// These keys replaced `port` and `tls`, so a file that still carries those
/// is read as the defaults below.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Server {
	pub host: String,
	/// How the connection is encrypted, and what it falls back to.
	pub encryption: Encryption,
	/// Where `STLS` upgrades to TLS, and where `none` stays unencrypted.
	pub plain_port: u16,
	/// Where TLS starts from the first byte.
	pub tls_port: u16,
}

impl Default for Server {
	fn default() -> Self {
		Self {
			host: DEFAULT_HOST.into(),
			encryption: Encryption::Stls,
			plain_port: 8200,
			tls_port: 8201,
		}
	}
}

/// Both encrypted ways fall back to the other when the server does not greet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Encryption {
	/// The plain port, upgraded with `STLS`; falls back to the TLS port.
	Stls,
	/// The TLS port; falls back to `STLS` on the plain port.
	Tls,
	/// Unencrypted on the plain port, e.g. a local server without certificates.
	None,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS, Default)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct Account {
	/// The one account a file from before `servers` named; read to build that
	/// list, never written. Each server keeps its own now.
	#[serde(skip_serializing)]
	#[schemars(skip)]
	#[ts(skip)]
	pub username: String,
	/// Keep passwords in the OS keyring between runs, for every server; they
	/// are never written here.
	pub remember_password: bool,
	/// Log in on startup, to every server with a remembered password. Without
	/// one there is nothing to log in with, so this does nothing on its own.
	pub auto_login: bool,
}

/// Holding on to the server, and letting it go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct Connection {
	/// Minutes without a key pressed or a click in the window before the
	/// connection is dropped and not retried; `0` keeps it however long.
	///
	/// A dropped connection otherwise comes back on its own, which is right
	/// for a window in use and wrong for one that was forgotten: it holds a
	/// seat in a room for nobody, and keeps the account logged in from a
	/// machine its owner may have left. A running game never counts as idle,
	/// whatever the lobby window sees. The window stays open, one click from
	/// logging in again.
	pub idle_disconnect_minutes: u32,
}

impl Default for Connection {
	fn default() -> Self {
		Self {
			// Long enough to read a thread of chat without touching anything;
			// short enough that a lobby left overnight is gone by morning.
			idle_disconnect_minutes: 60,
		}
	}
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS, Default)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct Paths {
	/// The BAR data directory modlobby writes (`engine/`, `games/`, `maps/`);
	/// its own when unset. The launcher's and bar-lobby's installs are read
	/// either way, so their content is never fetched twice.
	pub data_dir: Option<PathBuf>,
}

/// Which rooms the list shows. Chobby words these the other way round, as
/// "Filter out:" checkboxes, where ticking one means seeing less; stated
/// positively, a toggle that is on means that kind of room is in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct BattleList {
	pub show_passworded: bool,
	pub show_locked: bool,
	/// Rooms nobody has joined yet.
	pub show_empty: bool,
	/// Rooms whose game has already started.
	pub show_running: bool,
	/// Narrow the list to rooms with a friend in them. Off by default: it
	/// empties the list for anyone who has not added anybody.
	pub friends_only: bool,
	#[serde(deserialize_with = "lenient")]
	pub mode: ModeFilter,
	#[serde(deserialize_with = "lenient")]
	pub sort: BattleSort,
	/// Largest or latest first. Ignored by `Relevance` and `Modded`, which
	/// each have a fixed order of their own.
	pub sort_descending: bool,
}

impl Default for BattleList {
	/// Everything, in Chobby's order. Narrowing the list is a choice someone
	/// makes, never the state they are dropped into.
	fn default() -> Self {
		Self {
			show_passworded: true,
			show_locked: true,
			show_empty: true,
			show_running: true,
			friends_only: false,
			mode: ModeFilter::default(),
			sort: BattleSort::default(),
			sort_descending: false,
		}
	}
}

/// What a room can be ordered by: two orders made of several things, and
/// the columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum BattleSort {
	/// Chobby's own order: joinable first, then busy, then locked, then
	/// passworded, with player count deciding inside each band.
	#[default]
	Relevance,
	/// Chobby's order with the modded rooms -- on the mods server, running a
	/// game that is not BAR, or saying so in their title -- ahead of the rest.
	Modded,
	Players,
	Title,
	Map,
	/// The room's median rank; rooms with nobody known sort below rank 1.
	Rank,
}

/// Player-versus-what. Read off the room title, which is all the list has:
/// the server only sends a room's AI once you are in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ModeFilter {
	#[default]
	All,
	/// Only rooms that look like they are against AI.
	Pve,
	/// Only rooms that do not.
	Pvp,
}

/// What sitting down in a room you just joined should mean.
///
/// Chobby's three, under the same names it gives them
/// (`gui_settings_window.lua:906`): remember what you did last time, or always
/// one or the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum JoinAs {
	#[default]
	Remember,
	Spectator,
	Player,
}

/// Playing rather than watching.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct Play {
	/// Whether joining a room seats you.
	#[serde(deserialize_with = "lenient")]
	pub join_as: JoinAs,
	/// Whether the engine starts on its own when your room's game does.
	///
	/// On, as it is in Chobby (`gui_settings_window.lua:888`), because a game
	/// you are in starting is the moment you want to be in it — spectating
	/// included, which is the case that otherwise means watching the room and
	/// pressing a button. Only ever fires when the content is already on disk.
	pub auto_launch: bool,
	/// Whether joining a room fetches what it needs: engine, game and map.
	///
	/// On, as bar-lobby and the launcher do it: a room you cannot play is
	/// nothing until its content is here. Off leaves a button in the room for
	/// each fetch, for a metered connection or a disk being kept small.
	pub auto_download: bool,
	/// Whether to ask the pve.bar stats service what a PvE room scores.
	///
	/// On, because the number is the point of looking at a PvE room before
	/// joining it. It sends the map, the settings and the team size to a
	/// third-party service — never a name or an account — so it stays
	/// something that can be turned off.
	pub pve_stats: bool,
	/// Whether a PvE room draws the players who left its running game, as
	/// ghosts with `!joinas` on their menu.
	///
	/// On, because a room with AIs is the one place joinas works: teiserver
	/// turns it into `joinas spec` anywhere else (`chat_lib.ex`).
	pub show_leavers_pve: bool,
	/// The same in every other room, undecided ones included. Off: there the
	/// seat cannot be taken, and a ghost is only news of who quit.
	pub show_leavers_pvp: bool,
	/// What [`JoinAs::Remember`] remembers: whether you played last time.
	/// Written when you take or leave a seat, never chosen directly.
	pub last_was_player: bool,
	/// The faction you last picked: 0 Armada, 1 Cortex, 2 Random, 3 Legion.
	/// Every seat starts on it. Written when you pick one, never chosen here.
	pub last_side: u8,
}

impl Default for Play {
	fn default() -> Self {
		Self {
			join_as: JoinAs::Remember,
			auto_launch: true,
			auto_download: true,
			pve_stats: true,
			show_leavers_pve: true,
			show_leavers_pvp: false,
			// Nothing remembered yet, and this is a lobby.
			last_was_player: true,
			last_side: 0,
		}
	}
}

/// The lobby raised over a running game by a hotkey.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct Overlay {
	pub enabled: bool,
	/// A Tauri accelerator, e.g. `Alt+Shift+L`.
	///
	/// A global hotkey beats the focused window, so a collision does not
	/// merely conflict — it silently eats a game action for as long as a game
	/// is running. The default was checked against BAR's shipped binds: `sc_l`
	/// is taken plain and with Shift (cycling fire state), and the whole game
	/// binds only two Alt+Shift combinations, neither of them this one.
	pub hotkey: String,
	/// Whether hiding the overlay should put the game back in front.
	pub return_focus_to_game: bool,
	/// Whether Escape inside a game should raise the lobby.
	///
	/// The engine gives an outside program no way to see Escape, so this is
	/// the one feature that puts a file of ours in the BAR data directory: a
	/// small widget in `LuaUI/Widgets/`. It draws nothing, it is removed when
	/// modlobby exits, and it leaves the key alone unless modlobby answers —
	/// so a game launched from Chobby behaves exactly as it always did. It is
	/// still someone else's directory, which is why it is a setting.
	pub in_game_escape: bool,
	/// Whether a game that would cover its display is drawn one pixel column
	/// short of it, under a window stretched over the whole display with a
	/// black 1 px edge on the right. Windows only.
	///
	/// On some displays every switch away from a game whose picture covers
	/// the display exactly goes black for a second or more; the taskbar only
	/// hides behind a window that covers it. Off by default: most displays
	/// switch cleanly, and the edge is a visible line.
	pub edge_line: bool,
	/// How much of the game shows on either side of the lobby, in pixels,
	/// where its edges have not been dragged by hand.
	pub padding_x: u32,
	/// The same, above and below it.
	pub padding_y: u32,
}

/// The padding on every side as it ships. The page has the same number, as
/// `PADDING` in `card.ts`, whose test holds it to this one.
const PADDING: u32 = 80;

impl Default for Overlay {
	fn default() -> Self {
		Self {
			enabled: true,
			hotkey: "Alt+Shift+L".into(),
			return_focus_to_game: true,
			in_game_escape: true,
			edge_line: false,
			padding_x: PADDING,
			padding_y: PADDING,
		}
	}
}

/// How loudly to say that something happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum Alert {
	/// Say nothing.
	Off,
	/// A message in the lobby's own corner, which you see when you look.
	Lobby,
	/// A desktop notification and a flashing taskbar entry, and only while
	/// the window is in the background: a toast for something already on
	/// screen is noise, which is the line Chobby draws too. Never the
	/// lobby's corner — that is what `Lobby` is for.
	Desktop,
	/// `Lobby` while the window is looked at, `Desktop` while it is not. The
	/// two never both happen for one event.
	///
	/// A build before this one reads it as `Desktop`.
	Both,
}

/// Accepts the `true`/`false` this used to be.
///
/// Every setting under `notifications` was a boolean before there was anywhere
/// but the desktop to put one. A file written then must keep working: an
/// unreadable value here is not a field that falls back to its default, it is
/// a settings file that will not parse at all.
impl<'de> Deserialize<'de> for Alert {
	fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
		#[derive(Deserialize)]
		#[serde(untagged)]
		enum Written {
			Named(String),
			Legacy(bool),
		}

		Ok(match Written::deserialize(deserializer)? {
			Written::Legacy(true) => Alert::Desktop,
			Written::Legacy(false) => Alert::Off,
			Written::Named(name) => match name.to_ascii_lowercase().as_str() {
				"off" | "none" | "false" => Alert::Off,
				"lobby" => Alert::Lobby,
				"both" => Alert::Both,
				_ => Alert::Desktop,
			},
		})
	}
}

/// What is worth saying something about, and where.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct Notifications {
	/// Someone messaged you directly.
	pub private_message: Alert,
	/// Someone said your name in a channel or in your room.
	pub mention: Alert,
	/// Someone rang you.
	pub ring: Alert,
	/// A friend logged in.
	pub friend_online: Alert,
	/// Someone asked to be your friend.
	pub friend_request: Alert,
	/// Your party: someone asked you into one, someone joined yours, or
	/// yours went to a lobby you are not in.
	pub party: Alert,
	/// A vote opened in your room.
	pub vote: Alert,
	/// Your room's game started.
	pub game_starting: Alert,
	/// Your room's game finished.
	pub game_ended: Alert,
	/// Silences every kind above, without forgetting how each was set.
	///
	/// Chobby has the same switch (`doNotDisturb`), and it is the one people
	/// reach for: turning every row off to get an hour's quiet, and then
	/// remembering how each of them stood, is not a thing anyone does.
	pub do_not_disturb: bool,
	/// Count updates to installed widgets on the Widgets tab. Off, the lobby
	/// does not look for them either; the page still marks them when opened.
	pub widget_updates: bool,
}

impl Default for Notifications {
	fn default() -> Self {
		Self {
			// Addressed to you by name, or your game starting or ending
			// around you: worth pulling you back for.
			private_message: Alert::Desktop,
			mention: Alert::Desktop,
			ring: Alert::Desktop,
			game_starting: Alert::Desktop,
			game_ended: Alert::Desktop,
			// True, but not worth taking over the screen for.
			vote: Alert::Lobby,
			// A friend's comings and goings are on the friends list already.
			friend_online: Alert::Off,
			// Waits on an answer from you, and the corner holds the button for it.
			friend_request: Alert::Both,
			// As a friend request: it waits on you, and the corner holds the
			// button that answers it.
			party: Alert::Both,
			// Off: a lobby that says nothing until it is configured is a
			// lobby that looks broken.
			do_not_disturb: false,
			// A count on a tab, which interrupts nothing.
			widget_updates: true,
		}
	}
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct Chat {
	/// Whether to drop the host's chatter rather than show it: lines the room
	/// already shows in its own form.
	///
	/// SPADS rides structured state on battle chat as `BarManager|{…}`, which
	/// this already parses into the room, and greets everyone who joins with
	/// the preset the room shows too. Chobby hides the same lines behind the
	/// same default, calling it "filter bot chatter"
	/// (`gui_settings_window.lua:1146`).
	pub filter_host_chatter: bool,
	/// Lines kept per room before the oldest are dropped.
	pub max_lines: u32,
	/// The channels a file from before `servers` rejoined; read to build that
	/// list, never written. Each server keeps its own now.
	#[serde(skip_serializing)]
	#[schemars(skip)]
	#[ts(skip)]
	pub channels: Vec<String>,
	/// Rooms left out of the unread count on the Chat tab, by name: a
	/// channel's name, or `@name` for a person — on every server that has
	/// one. A line that names you still counts.
	pub muted: Vec<String>,
	/// Whether chat is translated at all. Off, no line is read for its
	/// language and nothing is fetched.
	pub translate: bool,
	/// The language chat is translated into, by the model registry's code
	/// (`en`, `sv`). A line in a language with no model straight into it goes
	/// through English, as Firefox does.
	pub translate_into: String,
	/// The only languages offered a translation, by the model registry's code
	/// (`zh-Hans`). Empty, every language is.
	pub translate_from: Vec<String>,
	/// Languages whose lines arrive translated, by the model registry's code
	/// (`de`, `zh-Hans`).
	pub always_translate: Vec<String>,
	/// Languages the reader reads, whose lines offer no translation.
	pub never_translate: Vec<String>,
}

impl Default for Chat {
	fn default() -> Self {
		Self {
			filter_host_chatter: true,
			max_lines: 3000,
			// Where the server puts everyone, and where the announcements are.
			channels: vec!["main".into()],
			// Everyone is in it, so a count that includes it is never zero.
			muted: vec!["main".into()],
			translate: true,
			translate_into: "en".into(),
			translate_from: Vec::new(),
			always_translate: Vec::new(),
			never_translate: Vec::new(),
		}
	}
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct Tweaks {
	/// A `stylua.toml` to format tweak Lua with; StyLua's defaults when unset.
	pub stylua_config: Option<PathBuf>,
	/// Slot offered when exporting a tweak, e.g. `tweakdefs1`.
	pub default_slot: String,
}

impl Default for Tweaks {
	fn default() -> Self {
		Self {
			stylua_config: None,
			default_slot: "tweakdefs1".into(),
		}
	}
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct Logging {
	/// A `tracing` filter, e.g. `info,spring::rx=trace`.
	pub filter: String,
}

impl Default for Logging {
	fn default() -> Self {
		Self {
			filter: "info".into(),
		}
	}
}

/// Keeping the app current.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct Updates {
	/// Whether to look for a newer release once a day, when the app opens.
	///
	/// On, because an out-of-date lobby is one that quietly talks to a server
	/// that has moved on. Looking is one small request for the release
	/// manifest, and installs nothing: a newer version puts a button in the
	/// nav, and a click on it restarts into that version. Off, the nav still
	/// looks when the version is clicked.
	///
	/// After a session that ended badly the look comes round more often for a
	/// while -- hourly at first, easing back to daily -- so a fix reaches a
	/// broken client sooner. Nothing about the failure is sent anywhere.
	pub automatic: bool,
	/// Whether to fetch a newer release as soon as a look finds one.
	///
	/// On. The download is kept beside the settings and the app goes on
	/// running the version it started with, so the offer in the nav is one
	/// restart rather than a restart and a wait on a link that may be slow.
	/// Left unclicked, it is installed by the next start, before anything is
	/// drawn. Off, nothing is fetched until the button is clicked, and that
	/// click fetches before it restarts.
	pub download: bool,
}

impl Default for Updates {
	fn default() -> Self {
		Self {
			automatic: true,
			download: true,
		}
	}
}

/// How large the interface is drawn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS, Default)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct Ui {
	/// Interface scale as a percentage, per screen size.
	///
	/// Keyed by a coarse bucket of the display's pixel size, so a laptop and
	/// the monitor it is plugged into each keep their own answer instead of
	/// the last one used winning — Chobby remembers it the same way
	/// (`chobby/components/configuration.lua:593`). A screen with no entry is
	/// drawn at a size derived from it, which is what makes a large display
	/// legible without anyone opening this file.
	pub scale: BTreeMap<String, u16>,
}

/// The JSON Schema editors use for completion, pretty-printed.
pub fn schema_json() -> String {
	let schema = schemars::schema_for!(Settings);
	serde_json::to_string_pretty(&schema).expect("schema serialises")
}

#[cfg(test)]
mod tests {
	use super::*;

	/// The network row follows the switch, so the card is never offered for
	/// something that is off -- and turning it off takes the row away again.
	#[test]
	fn the_lan_row_comes_and_goes_with_the_setting() {
		let mut settings = Settings::initial();
		assert!(!settings.lan.enabled, "off until it is asked for");
		assert!(!settings.servers.iter().any(ServerEntry::is_lan));

		settings.lan.enabled = true;
		settings.ensure_lan();
		settings.lan.enabled = false;
		settings.ensure_lan();
		assert!(!settings.servers.iter().any(ServerEntry::is_lan));
		assert!(!settings.servers.is_empty(), "the real servers stay");

		// A list emptied on purpose is left alone either way.
		let mut bare = Settings {
			servers: Vec::new(),
			lan: Lan { enabled: true },
			..Settings::default()
		};
		bare.ensure_lan();
		assert!(bare.servers.is_empty());
	}

	/// A server set the same as the account follows the account's next
	/// change; one set otherwise keeps its own answer.
	#[test]
	fn a_server_that_agreed_with_the_account_follows_its_change() {
		let mut before = Settings::initial();
		before.account.auto_login = true;
		before.servers = vec![
			ServerEntry {
				host: "same".into(),
				auto_login: Some(true),
				..ServerEntry::default()
			},
			ServerEntry {
				host: "own".into(),
				auto_login: Some(false),
				..ServerEntry::default()
			},
			ServerEntry {
				host: "follows".into(),
				..ServerEntry::default()
			},
		];
		let mut after = before.clone();
		after.account.auto_login = false;
		after.follow_auto_login(&before);
		let own: Vec<_> = after.servers.iter().map(|entry| entry.auto_login).collect();
		assert_eq!(own, vec![None, Some(false), None]);

		// Unchanged, nothing is touched.
		let mut again = before.clone();
		again.follow_auto_login(&before);
		assert_eq!(again, before);
	}

	#[test]
	fn partial_file_fills_in_defaults() {
		let s: Settings = serde_json::from_str(r#"{"chat":{"maxLines":7}}"#).unwrap();
		assert_eq!(s.chat.max_lines, 7);
		assert_eq!(s.server, Server::default());
		assert_eq!(s.tweaks.default_slot, "tweakdefs1");
		assert_eq!(s.connection.idle_disconnect_minutes, 60);
	}

	#[test]
	fn a_file_written_before_alerts_had_places_still_parses() {
		// What every one of these was until there was somewhere other than the
		// desktop to put a notification. A file like this must not be the
		// reason the app refuses to start.
		let s: Settings = serde_json::from_str(
			r#"{"notifications":{"enabled":true,"privateMessage":true,"vote":false}}"#,
		)
		.unwrap();
		assert_eq!(s.notifications.private_message, Alert::Desktop);
		assert_eq!(s.notifications.vote, Alert::Off);
		// A field that was never written keeps its default rather than the
		// reading of whatever the file happened to say about its neighbours.
		assert_eq!(s.notifications.game_ended, Alert::Desktop);
	}

	#[test]
	fn a_place_is_read_by_name_however_it_is_written() {
		let s: Settings = serde_json::from_str(
			r#"{"notifications":{"mention":"lobby","ring":"OFF","vote":"desktop","gameEnded":"Both"}}"#,
		)
		.unwrap();
		assert_eq!(s.notifications.mention, Alert::Lobby);
		assert_eq!(s.notifications.ring, Alert::Off);
		assert_eq!(s.notifications.vote, Alert::Desktop);
		assert_eq!(s.notifications.game_ended, Alert::Both);
	}

	/// A newer build writes values this one has no name for. Each reads as
	/// its default -- a server it does not know as one of the user's own, an
	/// override it cannot fetch as none -- and the file opens.
	#[test]
	fn values_from_a_newer_build_read_as_defaults() {
		let s: Settings = serde_json::from_str(
			r#"{
				"servers": [{"builtin": "later", "host": "later.example"}],
				"battleList": {"mode": "later", "sort": "later"},
				"play": {"joinAs": "later"},
				"games": {"overrides": [
					{"name": "Kept 1", "source": {"kind": "rapid", "value": "kept:stable"}},
					{"name": "Later 1", "source": {"kind": "later", "value": "x"}}
				]}
			}"#,
		)
		.unwrap();
		assert_eq!(s.servers[0].builtin, None);
		assert_eq!(s.servers[0].host, "later.example");
		assert_eq!(s.battle_list.mode, ModeFilter::All);
		assert_eq!(s.battle_list.sort, BattleSort::Relevance);
		assert_eq!(s.play.join_as, JoinAs::Remember);
		let kept: Vec<_> = s.games.overrides.iter().map(|o| o.name.as_str()).collect();
		assert_eq!(kept, ["Kept 1"]);
	}

	#[test]
	fn a_sort_that_was_withdrawn_reads_as_the_default() {
		let s: Settings =
			serde_json::from_str(r#"{"battleList":{"sort":"host","sortDescending":true}}"#)
				.unwrap();
		assert_eq!(s.battle_list.sort, BattleSort::Relevance);
		assert!(s.battle_list.sort_descending);
		let s: Settings = serde_json::from_str(r#"{"battleList":{"sort":"map"}}"#).unwrap();
		assert_eq!(s.battle_list.sort, BattleSort::Map);
		// A list of steps, as the file held for a few days, is not fatal either.
		let s: Settings =
			serde_json::from_str(r#"{"battleList":{"sort":[{"by":"modded","on":true}]}}"#).unwrap();
		assert_eq!(s.battle_list.sort, BattleSort::Relevance);
	}

	/// `schema/settings.schema.json` is what editors read; keep it in sync.
	/// Regenerate with `SETTINGS_WRITE_SCHEMA=1 cargo test -p settings`.
	#[test]
	fn committed_schema_is_current() {
		let path = concat!(
			env!("CARGO_MANIFEST_DIR"),
			"/schema/",
			"settings.schema.json"
		);
		let current = schema_json();
		if std::env::var_os("SETTINGS_WRITE_SCHEMA").is_some() {
			std::fs::write(path, &current).unwrap();
			return;
		}
		let committed = std::fs::read_to_string(path).unwrap_or_default();
		assert_eq!(
			committed.trim(),
			current.trim(),
			"schema drifted; regenerate"
		);
	}

	/// A file from before mods were a setting: nothing trusted, trust asked
	/// per repository.
	#[test]
	fn a_file_from_before_mods_has_no_trust_and_asks_per_repository() {
		let settings: Settings = serde_json::from_str("{}").unwrap();
		assert_eq!(settings.mods, Mods::default());
		assert!(!settings.mods.new_per_commit);
		assert!(settings.mods.trusted.is_empty());
	}

	/// One entry edited into nonsense by hand costs that entry, not the list.
	#[test]
	fn a_malformed_trust_entry_is_dropped_and_the_rest_kept() {
		let text = r#"{"mods":{"trusted":[{"repo":"dev/sphere","sandboxed":true,"since":"2026-10-22T10:00:00Z"},{"repo":42},{"repo":"dev/tiny","commit":"9108a17078f79d09925edc305ec83bc06c3a7cb3","sandboxed":false,"since":"2026-10-22T10:00:00Z"}]}}"#;
		let settings: Settings = serde_json::from_str(text).unwrap();
		let repos: Vec<&str> = settings
			.mods
			.trusted
			.iter()
			.map(|t| t.repo.as_str())
			.collect();
		assert_eq!(repos, ["dev/sphere", "dev/tiny"]);
		assert_eq!(settings.mods.trusted[0].commit, None);
		assert!(!settings.mods.trusted[1].sandboxed);
	}

	#[test]
	fn a_game_run_outside_the_sandbox_is_kept_and_a_malformed_one_dropped() {
		let text = r#"{"mods":{"openGames":[{"game":"mechcommander: legacy","label":"MechCommander: Legacy","since":"2026-12-05T10:00:00Z"},{"game":7}]}}"#;
		let settings: Settings = serde_json::from_str(text).unwrap();
		assert_eq!(
			settings.mods.open_games,
			[OpenGame {
				game: "mechcommander: legacy".into(),
				label: "MechCommander: Legacy".into(),
				since: "2026-12-05T10:00:00Z".into(),
			}]
		);
		let again: Settings =
			serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
		assert_eq!(again.mods.open_games, settings.mods.open_games);
		let empty: Settings = serde_json::from_str("{}").unwrap();
		assert!(empty.mods.open_games.is_empty());
	}

	#[test]
	fn a_trust_entry_round_trips_without_a_commit_key_when_it_has_none() {
		let entry = Trusted {
			repo: "dev/sphere".into(),
			commit: None,
			per_commit: false,
			allowed_at: None,
			sandboxed: true,
			since: "2026-10-22T10:00:00Z".into(),
		};
		let text = serde_json::to_string(&entry).unwrap();
		assert!(!text.contains("\"commit\""), "{text}");
		assert!(!text.contains("allowedAt"), "{text}");
		assert_eq!(serde_json::from_str::<Trusted>(&text).unwrap(), entry);
	}
}
