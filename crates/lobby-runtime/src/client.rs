//! One actor owns the connection, the reducer, the engine child and the UI
//! transport; front ends send [`Command`]s through a [`Client`] handle. Every
//! inbound line is reduced, projected into deltas and batched: a burst that is
//! already queued becomes one `Deltas` message.

use std::collections::VecDeque;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::Future;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use content::DataDirs;
use content::git::Reach;
use lobby_core::{Effect, Session, hosting};
use lobby_ui::{
	Batcher, ContentView, Delta, DownloadStatus, EngineStatus, GameRunningView, HostChoice,
	PasteStatus, Phase, Projector, SKIRMISH_ROOM, ServerSnapshot, Snapshot, UiMessage, UiTransport,
};
use spring_protocol::battle::TooLong;
use spring_protocol::policy::PolicyEvent;
use spring_protocol::{
	Area, Endpoint, Envelope, Inbound, LoginRequest, ThrottlePolicy, Transport, TransportError,
	Way, server_id,
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::Child;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::games::{Addr, GameIs};
use crate::idle;
use crate::latency::{self, Latency};
use crate::launch;
use crate::misses::{self, Misses};
use crate::orphan;
use crate::platform::Hardware;
use crate::player_files;
use crate::reconnect;
use crate::trust::{self, Standing, Trust};
use crate::ways::{self, Ways};

mod links;

use links::{Opened, Purpose, Server, recv_any};

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
	#[error("not connected")]
	NotConnected,
	#[error("already connected")]
	AlreadyConnected,
	#[error(transparent)]
	Transport(#[from] TransportError),
	/// The server or host said no: join refused, disconnected, a login
	/// refused for flooding (the retry's wait answers that one).
	#[error("{0}")]
	Refused(String),
	#[error("a download is already running")]
	Downloading,
	/// The server refused the account that logged in: a wrong password, an
	/// unknown name, a ban. Trying the same again cannot help; a person can.
	#[error("{0}")]
	LoginDenied(String),
	#[error(transparent)]
	TooLong(#[from] TooLong),
	#[error("engine: {0}")]
	Engine(String),
	/// A confined launch of another game than BAR failed: the player may
	/// run that game outside the sandbox instead.
	#[error("{reason}")]
	SandboxRefused {
		game: String,
		label: String,
		reason: String,
	},
	#[error("client stopped")]
	Stopped,
	/// A reconnect was asked for before any login this run, or after a logout.
	#[error("nothing to reconnect with; log in first")]
	NoCredentials,
	/// The account has not confirmed the code emailed to it, so the server
	/// answered the login with its agreement: the server's own words, which
	/// say where the code went and what entering it agrees to. The connection
	/// stays up for the code.
	#[error("{}", unverified(.0))]
	Unverified(Vec<String>),
	/// A registration refused because the name is an account already, which
	/// may be the person's own: made earlier, and never confirmed.
	#[error("{0}")]
	NameTaken(String),
}

fn unverified(agreement: &[String]) -> String {
	let said: Vec<&str> = agreement
		.iter()
		.map(|line| line.trim())
		.filter(|line| !line.is_empty())
		.collect();
	if said.is_empty() {
		return "this account must confirm the code emailed to it".into();
	}
	said.join("\n")
}

type Reply<T> = oneshot::Sender<Result<T, ClientError>>;
type Connected = (Transport, mpsc::Receiver<Inbound>, Way);
type ConnectFuture = Pin<Box<dyn Future<Output = Result<Connected, TransportError>> + Send>>;

/// How the runtime reaches a server; tests hand it an in-memory stream.
pub type Connector = Arc<dyn Fn(Endpoint, ThrottlePolicy) -> ConnectFuture + Send + Sync>;

/// Games from a rapid server that is not BAR's: its indexes read once,
/// vetted, and fetched from that one reading (`content::rapid::Vetter::fetch`)
/// -- never by pr-downloader, which downloads an index again for itself and
/// makes paths of what it says. Handed in, so the runtime needs no HTTP
/// client and a test needs no network. What their repos do not publish comes
/// back by name, for BAR's rapid; a refusal is for a person to read.
pub type TheirRapid = Arc<
	dyn Fn(
			TheirAsk,
			mpsc::Sender<recoil::Progress>,
		) -> Pin<Box<dyn Future<Output = Result<Vec<String>, String>> + Send>>
		+ Send
		+ Sync,
>;

/// What [`TheirRapid`] is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TheirAsk {
	/// Their master index.
	pub master: String,
	/// Games and mutators, by name or tag.
	pub wants: Vec<String>,
	/// The data directory they go to.
	pub write: PathBuf,
}

/// The last resort for a map: the room's own host, which is playing it and
/// so has the file. Handed in for the same reason [`TheirRapid`] is -- the runtime
/// has no business knowing what a LAN room is -- and `None` from a room that
/// has no such host, which is every room on a server.
///
/// Takes the map's name only to say what it is fetching; who is asked, and
/// what is proved to them, is the business of whatever answers this.
pub type FromHost = Arc<
	dyn Fn(
			Ask,
			mpsc::Sender<recoil::Progress>,
		) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send>>
		+ Send
		+ Sync,
>;

/// Who to tell, by process id, that a game running now was taken over rather
/// than launched, which nothing else in the stream of engine news says.
pub type OnAdopt = Arc<dyn Fn(u32) + Send + Sync>;

/// Asks a game, by process id, to end by itself. Whether it could be asked.
pub type AskToEnd = Arc<dyn Fn(u32) -> bool + Send + Sync>;

/// Whether an engine started now would end something the player is having
/// made. Asked before a launch nobody clicked for, never before one they did,
/// and when a skirmish opens, which seats the player otherwise.
pub type LaunchHold = Arc<dyn Fn() -> bool + Send + Sync>;

/// What the room's host is asked for, and what proves the asking.
///
/// The credentials come from here rather than being looked up by whoever
/// answers: the script password is the runtime's to keep -- it never reaches
/// the front end or a view -- and this hands it to one caller for one fetch.
#[derive(Debug, Clone)]
pub struct Ask {
	/// The room's server, so an answerer can tell the one room it serves
	/// from every other.
	pub server: Option<String>,
	/// The map, as the room names it.
	pub map: String,
	/// Us, in that room.
	pub me: String,
	/// What we gave at `JOINBATTLE`; the host knows it and nobody else does.
	pub script_password: String,
}

/// No host to ask, which is every room but one on the local network.
fn no_host() -> FromHost {
	Arc::new(|_, _| Box::pin(async { Err("this room has no host to ask".to_owned()) }))
}

/// One map search asked for one map, and the file it names installed
/// (`content::map_search`). Handed in for the same reason [`TheirRapid`] is. Never
/// pr-downloader's to do: it takes a search's answer's word for where files go.
pub type MapSearch = Arc<
	dyn Fn(
			MapAsk,
			mpsc::Sender<recoil::Progress>,
		) -> Pin<Box<dyn Future<Output = Result<(), content::map_search::Error>> + Send>>
		+ Send
		+ Sync,
>;

/// What [`MapSearch`] is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapAsk {
	pub search: String,
	/// The map, as the room names it.
	pub map: String,
	/// Where it goes: the write directory's `maps/`.
	pub maps: PathBuf,
}

/// Nobody to ask, until a search is handed in.
fn no_map_search() -> MapSearch {
	Arc::new(|_, _| {
		Box::pin(async {
			Err(content::map_search::Error::Failed(
				"nothing here can ask a map search".into(),
			))
		})
	})
}

/// A game from somewhere other than the room's server's rapid: the player's
/// override, modlobby's list, coilbox's hub (`content::sources`). Handed in
/// for the same reason [`TheirRapid`] is. `None` is nothing to try; `Some(Ok(from))`
/// says where the game came from, for a person to read.
pub type GameSources = Arc<
	dyn Fn(
			GameAsk,
			mpsc::Sender<recoil::Progress>,
			RapidRun,
		) -> Pin<Box<dyn Future<Output = Option<Result<String, String>>> + Send>>
		+ Send
		+ Sync,
>;

/// pr-downloader run for the asked game against another rapid master, vetted
/// as the room's is and filling the same bar: what a list's rapid entry is
/// fetched by, handed to [`GameSources`] since only the runtime runs it.
pub type RapidRun =
	Arc<dyn Fn(String) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send>> + Send + Sync>;

/// What [`GameSources`] is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameAsk {
	/// The game, as the room names it.
	pub name: String,
	/// Where downloads go (a game under the write directory's `games/`),
	/// and every directory a dependency may already be in.
	pub dirs: DataDirs,
	/// Before the room's rapid is tried only the player's override answers,
	/// which is their word and replaces rapid; after, the lists.
	pub after_rapid: bool,
	/// The engine the room plays on, whose base content the game's checksum
	/// takes in.
	pub engine: String,
	/// What the room announced for its game (`JOINBATTLE`), which a copy
	/// from outside rapid is held to; `None` with no room to ask.
	pub room_hash: Option<u32>,
	/// For a mutator, the checksum its host announced for it, which a copy
	/// from anywhere is held to in place of `room_hash`.
	pub checksum: Option<String>,
	/// For a mutator, the commit its host pinned it to: built from GitHub as
	/// it stands there, before anything else is asked.
	pub pin: Option<lobby_core::GitPin>,
	/// Whether this is one of the room's mutators rather than its game: a
	/// mutator is fetched into the builds root, which only a confined launch
	/// reads.
	pub mutator: bool,
}

/// Who asks GitHub whether a mod's commit is on its branch -- the branch the
/// host names, or the repository's default one -- and what it said.
pub type TrackCheck = Arc<
	dyn Fn(lobby_core::GitPin, Option<String>) -> Pin<Box<dyn Future<Output = Reach> + Send>>
		+ Send
		+ Sync,
>;

/// Nowhere but rapid, until something better is handed in.
fn rapid_only() -> GameSources {
	Arc::new(|_, _, _| Box::pin(async { None }))
}

/// Runs `fetch` with its progress going where pr-downloader's goes, so a
/// handover fills the same bar rather than leaving it stopped.
async fn pumped<T>(
	progress: &mpsc::Sender<DownloadEvent>,
	fetch: impl FnOnce(mpsc::Sender<recoil::Progress>) -> Pin<Box<dyn Future<Output = T> + Send>>,
) -> T {
	let (tx, mut rx) = mpsc::channel::<recoil::Progress>(8);
	let pump = tokio::spawn({
		let progress = progress.clone();
		async move {
			while let Some(step) = rx.recv().await {
				let _ = progress.send(DownloadEvent::Progress(step)).await;
			}
		}
	});
	let outcome = fetch(tx).await;
	pump.abort();
	outcome
}

/// The game a run wants, and why it did not come, if it did not: the
/// player's override instead of rapid; else the room's rapid, read first if
/// it is not BAR's; and after rapid fails for any reason, the lists.
async fn fetch_game(
	run: &recoil::Download,
	room: &Room,
	theirs: &TheirRapid,
	sources: &GameSources,
	progress: &mpsc::Sender<DownloadEvent>,
) -> Option<String> {
	let (want, name) = run
		.wants
		.iter()
		.find(|(want, _)| *want != recoil::Want::Map)
		.cloned()?;
	// Only the room's game has the room's hash; a mutator has the checksum
	// and the commit its host announced for it.
	let room_hash = room.hash.filter(|_| want == recoil::Want::Game);
	let mutator = room
		.mutators
		.iter()
		.find(|mutator| want == recoil::Want::Mutator && mutator.name == name);
	let ask = |after_rapid| GameAsk {
		name: name.clone(),
		dirs: room.dirs.clone(),
		after_rapid,
		engine: room.engine.clone(),
		room_hash,
		checksum: mutator.and_then(|mutator| mutator.checksum.clone()),
		pin: mutator.and_then(|mutator| mutator.source.clone()),
		mutator: want == recoil::Want::Mutator,
	};
	let elsewhere = rapid_elsewhere(run, room, theirs, progress);
	if let Some(got) = ask_sources(sources, ask(false), progress, elsewhere.clone()).await {
		return got.err();
	}
	let reason = from_rapid(run, &room.bars_master, theirs, progress)
		.await
		.err()?;
	match ask_sources(sources, ask(true), progress, elsewhere).await {
		None => Some(reason),
		Some(Ok(_)) => None,
		Some(Err(more)) => Some(format!("{reason}; {more}")),
	}
}

/// Everything a game run wants, one name at a time -- the room's game, then
/// the mutators it loads -- each the way [`fetch_game`] fetches, so one that
/// cannot be had does not cost the others. Why any did not come, if one did
/// not.
async fn fetch_games(
	run: &recoil::Download,
	room: &Room,
	theirs: &TheirRapid,
	sources: &GameSources,
	progress: &mpsc::Sender<DownloadEvent>,
) -> Option<String> {
	let mut failures = Vec::new();
	for wanted in run
		.wants
		.iter()
		.filter(|(want, _)| *want != recoil::Want::Map)
	{
		let one = recoil::Download {
			wants: vec![wanted.clone()],
			..run.clone()
		};
		failures.extend(fetch_game(&one, room, theirs, sources, progress).await);
	}
	(!failures.is_empty()).then(|| failures.join("; "))
}

/// Who fetches what a download wants, as the app installed them.
struct Fetchers {
	their_rapid: TheirRapid,
	sources: GameSources,
	map_search: MapSearch,
	from_host: FromHost,
}

/// A download's runs, one after the other.
///
/// The map's runs are the same map from each search in turn: alternatives,
/// not more work, so the first that answers ends it and only every one of
/// them failing is a failure. A game has one source and must work -- but a
/// game that cannot be had does not cost the map, which comes from elsewhere.
async fn fetch_runs(
	runs: Vec<recoil::Download>,
	room: Room,
	fetchers: Fetchers,
	ask: Option<Ask>,
	progress: mpsc::Sender<DownloadEvent>,
) -> Result<(), String> {
	let mut found_map = false;
	let mut no_map = None;
	// Games and mutators come as separate runs, and each must work.
	let mut no_game = Vec::new();
	for run in runs {
		if run.has_games() {
			no_game.extend(
				fetch_games(
					&run,
					&room,
					&fetchers.their_rapid,
					&fetchers.sources,
					&progress,
				)
				.await,
			);
			continue;
		}
		if found_map {
			continue;
		}
		match fetch_map(&run, &fetchers.map_search, &progress).await {
			Ok(()) => found_map = true,
			Err(reason) => no_map = Some(reason),
		}
	}
	let map = match no_map {
		// Every search said no. The room's own host is playing the map, so it
		// has the file even where nobody else publishes it -- which is every
		// custom map on a LAN.
		Some(reason) if !found_map => match ask {
			Some(ask) => pumped(&progress, |tx| (fetchers.from_host)(ask, tx))
				.await
				.map_err(|from| format!("{reason}; and {from}")),
			None => Err(reason),
		},
		_ => Ok(()),
	};
	fetched((!no_game.is_empty()).then(|| no_game.join("; ")), map)
}

/// What a download is for, beyond what it wants: the room's engine and the
/// hash it announced, and where content lives.
#[derive(Debug, Clone)]
struct Room {
	dirs: DataDirs,
	engine: String,
	hash: Option<u32>,
	/// What the room announced for each mutator it loads.
	mutators: Vec<lobby_core::Mutator>,
	/// BAR's rapid master: the one pr-downloader is run against.
	bars_master: String,
}

/// `run`'s games by rapid. BAR's by pr-downloader; anyone else's by
/// [`TheirRapid`], and what that hands back -- what their master lists only
/// from BAR's own repos -- by pr-downloader against BAR's.
async fn from_rapid(
	run: &recoil::Download,
	bars_master: &str,
	theirs: &TheirRapid,
	progress: &mpsc::Sender<DownloadEvent>,
) -> Result<(), String> {
	if run.rapid_master == bars_master {
		return run_download(run, progress).await;
	}
	let ask = TheirAsk {
		master: run.rapid_master.clone(),
		wants: run
			.wants
			.iter()
			.filter(|(want, _)| *want != recoil::Want::Map)
			.map(|(_, name)| name.clone())
			.collect(),
		write: run.data_dir.clone(),
	};
	let left = pumped(progress, |tx| theirs(ask, tx)).await?;
	if left.is_empty() {
		return Ok(());
	}
	let bars = recoil::Download {
		wants: left
			.into_iter()
			.map(|name| (recoil::Want::Game, name))
			.collect(),
		rapid_master: bars_master.to_owned(),
		..run.clone()
	};
	run_download(&bars, progress).await
}

/// `run`'s game from another rapid master, and nothing else of the run's
/// fetched with it.
fn rapid_elsewhere(
	run: &recoil::Download,
	room: &Room,
	theirs: &TheirRapid,
	progress: &mpsc::Sender<DownloadEvent>,
) -> RapidRun {
	let (run, bars, theirs, progress) = (
		run.clone(),
		room.bars_master.clone(),
		theirs.clone(),
		progress.clone(),
	);
	Arc::new(move |master: String| {
		let (mut run, bars, theirs, progress) =
			(run.clone(), bars.clone(), theirs.clone(), progress.clone());
		Box::pin(async move {
			run.rapid_master = master;
			run.wants.retain(|(want, _)| *want != recoil::Want::Map);
			from_rapid(&run, &bars, &theirs, &progress).await
		})
	})
}

/// Asks `sources`, and says where the game came from when it came.
async fn ask_sources(
	sources: &GameSources,
	ask: GameAsk,
	progress: &mpsc::Sender<DownloadEvent>,
	rapid: RapidRun,
) -> Option<Result<String, String>> {
	let game = ask.name.clone();
	let got = pumped(progress, |tx| sources(ask, tx, rapid)).await?;
	if let Ok(from) = &got {
		let from = from.clone();
		let _ = progress.send(DownloadEvent::Sourced { game, from }).await;
	}
	Some(got)
}

/// Where BAR publishes its games and maps: its rapid master index and its
/// search, as its launcher config names them. Until told, the addresses
/// modlobby was built with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarContent {
	pub rapid_master: String,
	pub search: String,
}

impl Default for BarContent {
	fn default() -> Self {
		Self {
			rapid_master: recoil::RAPID_REPO_MASTER.to_owned(),
			search: recoil::HTTP_SEARCH_URL.to_owned(),
		}
	}
}

/// With nobody to read another rapid server, only BAR's is fetched from.
fn bars_rapid_only() -> TheirRapid {
	Arc::new(|ask, _| {
		Box::pin(async move {
			Err(format!(
				"nothing here can check the rapid server at {}",
				ask.master
			))
		})
	})
}

enum Command {
	Subscribe(Box<dyn UiTransport>),
	Login {
		endpoint: Endpoint,
		request: LoginRequest,
		reply: Reply<()>,
	},
	/// `None` logs out of every server.
	Logout {
		server: Option<String>,
	},
	/// Drops the remembered way into `host`, so the next connect races every way again.
	ForgetWay {
		host: String,
	},
	/// Tries the server's last login again now, ahead of the retry timer —
	/// over `endpoint` when one is given, which is how a change to the
	/// server's ports or to what it may be reached by takes hold.
	Reconnect {
		server: String,
		endpoint: Option<Endpoint>,
		reply: Reply<()>,
	},
	/// Creates an account and logs in on it, answering with the agreement the
	/// server replies to that login with.
	Register {
		endpoint: Endpoint,
		request: LoginRequest,
		email: String,
		password: String,
		reply: Reply<Vec<String>>,
	},
	/// Confirms the emailed code for an account that has just been created.
	ConfirmAgreement {
		server: String,
		code: String,
		reply: Reply<()>,
	},
	Snapshot(oneshot::Sender<Snapshot>),
	/// Answered once there is a session on `server`; see [`Client::logged_in`].
	LoggedIn {
		server: String,
		reply: oneshot::Sender<()>,
	},
	/// Opens the room with no server behind it, or replaces the one there.
	OpenSkirmish {
		room: Box<skirmish::Room>,
		reply: Reply<()>,
	},
	CloseSkirmish {
		reply: Reply<()>,
	},
	/// One change to that room. `Say` carries the console, which is the only
	/// one of them that can ask for a launch.
	Skirmish {
		act: Box<skirmish::Act>,
		reply: Reply<()>,
	},
	LaunchSkirmish {
		reply: Reply<()>,
	},
	/// Starts the engine as the game server of the room we are in, on a
	/// script somebody else wrote from that room, and tells the room so.
	LaunchHosted {
		dirs: DataDirs,
		engine_version: String,
		script: String,
		reply: Reply<()>,
	},
	/// Whether idling is to be left alone: a hosted room is not idleness
	/// even while its host waits for people to arrive.
	KeepAwake(bool),
	SkirmishDownload {
		reply: Reply<()>,
	},
	/// The room itself, for whoever wants to write it down.
	SkirmishRoom(oneshot::Sender<Option<Box<skirmish::Room>>>),
	/// Puts a preset back into it.
	SkirmishPreset {
		preset: Box<presets::Preset>,
		sections: presets::Sections,
		reply: Reply<skirmish::preset::Applied>,
	},
	JoinBattle {
		server: String,
		id: u32,
		password: Option<String>,
		reply: Reply<()>,
	},
	LeaveBattle,
	Launch {
		dirs: DataDirs,
		reply: Reply<()>,
	},
	Say {
		text: String,
		reply: Reply<()>,
	},
	SetOption {
		key: String,
		value: String,
		reply: Reply<()>,
	},
	JoinChannel {
		server: String,
		room: String,
		key: Option<String>,
		reply: Reply<()>,
	},
	LeaveChannel {
		server: String,
		room: String,
		reply: Reply<()>,
	},
	SayChannel {
		server: String,
		room: String,
		text: String,
		reply: Reply<()>,
	},
	SayPrivate {
		server: String,
		user: String,
		text: String,
		reply: Reply<()>,
	},
	ListChannels {
		server: String,
		reply: Reply<()>,
	},
	/// Fetches whatever the current room is missing.
	DownloadMissing {
		reply: Reply<()>,
	},
	StopDownload {
		reply: Reply<()>,
	},
	/// Drops what is left of a paste in the queue.
	CancelPaste {
		reply: Reply<()>,
	},
	Ring {
		user: String,
		reply: Reply<()>,
	},
	AddBot {
		name: String,
		ai: String,
		team: u8,
		ally_team: u8,
		colour: u32,
		options: BTreeMap<String, String>,
		reply: Reply<()>,
	},
	SetBotOption {
		name: String,
		key: String,
		value: String,
		reply: Reply<()>,
	},
	UpdateBot {
		name: String,
		team: u8,
		ally_team: u8,
		handicap: u8,
		colour: u32,
		reply: Reply<()>,
	},
	RemoveBot {
		name: String,
		reply: Reply<()>,
	},
	SetAway {
		away: bool,
		reply: Reply<()>,
	},
	SetAutoLaunch {
		always: bool,
		reply: Reply<()>,
	},
	SetAutoDownload {
		on: bool,
		reply: Reply<()>,
	},
	SetModTrust {
		trust: Trust,
		reply: Reply<()>,
	},
	AllowModsOnce {
		room: u32,
		keys: Vec<String>,
		sandboxed: bool,
		reply: Reply<()>,
	},
	SetTrackCheck(TrackCheck),
	ModSettings {
		reply: Reply<Vec<lobby_ui::ModSetView>>,
	},
	FoldInModSettings {
		id: String,
		kinds: lobby_ui::FoldKinds,
		reply: Reply<Vec<lobby_ui::ModSetView>>,
	},
	DiscardModSettings {
		id: String,
		reply: Reply<Vec<lobby_ui::ModSetView>>,
	},
	SetIdleTimeout {
		timeout: Option<Duration>,
		reply: Reply<()>,
	},
	/// Someone touched the window.
	Activity,
	EnginePid {
		reply: Reply<Option<u32>>,
	},
	StopEngine {
		reply: Reply<bool>,
	},
	RequestGameStatus {
		server: String,
		founder: String,
		reply: Reply<()>,
	},
	PlayReplay {
		dirs: DataDirs,
		path: String,
		reply: Reply<()>,
	},
	FetchForReplay {
		dirs: DataDirs,
		path: String,
		reply: Reply<()>,
	},
	FriendAction {
		server: String,
		action: lobby_core::FriendAction,
		user: String,
		reply: Reply<()>,
	},
	PartyAction {
		server: String,
		action: lobby_core::PartyAction,
		target: String,
		reply: Reply<()>,
	},
	TakeSeat {
		team: u8,
		ally_team: u8,
		/// A ready to follow, once the server has answered with the seat.
		ready: bool,
		reply: Reply<()>,
	},
	SetReady {
		ready: bool,
		reply: Reply<()>,
	},
	SetSide {
		side: u8,
		reply: Reply<()>,
	},
	PreferSide {
		side: u8,
		reply: Reply<()>,
	},
	ReleaseSeat,
	SetDataDir(Option<PathBuf>),
	AdoptEngine,
	SetOnAdopt(OnAdopt),
	SetAskToEnd(AskToEnd),
	/// Each server's rapid master index, by server id; one without is BAR's.
	SetRapidMasters(BTreeMap<String, String>),
	/// Each server's own map search (`find`), by server id.
	SetMapSearches(BTreeMap<String, String>),
	/// The spring names of BAR's maps; see [`map_searches_for`].
	SetBarMaps(BTreeSet<String>),
	SetBarContent(BarContent),
	SetTheirRapid(TheirRapid),
	SetMapSearch(MapSearch),
	/// Where a map comes from when no search had it; see [`FromHost`].
	SetFromHost(FromHost),
	/// Where a game comes from when it is not the room's rapid's.
	SetGameSources(GameSources),
	SetBarCheck(crate::games::BarCheck),
	SetLaunchHold(LaunchHold),
	/// The disk changed under us — an engine was installed — so the room's
	/// content is worth asking about again.
	RecheckContent,
	/// Where to keep a config to launch with when the user's own settings
	/// would put the game in exclusive full screen. `None` while the
	/// overlay is switched off, which is also when nothing is written.
	SetOverlayConfigDir(Option<PathBuf>),
	/// Whether a game that would cover its display is fitted one column short
	/// of it ([`recoil::window_mode::edge_line`]), with the overlay on.
	SetEdgeLine(bool),
	SetMenuArchive(Option<recoil::MenuArchive>),
	/// What a launch writes ahead of the engine.
	SetLaunchFiles(launch::LaunchFiles),
	/// Where to keep the skirmish room between runs.
	SetSkirmishPath(Option<PathBuf>),
	/// Asks a cluster manager for a room of our own; the runtime joins it
	/// when it appears. Replies with the manager asked.
	RequestPrivateHost {
		server: String,
		reply: Reply<String>,
	},
	/// Joins an empty public autohost, making it ours: in `cluster` where one
	/// is named. Replies with its id.
	HostPublic {
		server: String,
		cluster: Option<String>,
		reply: Reply<u32>,
	},
	/// The clusters with a room free to take, nearest first.
	HostChoices {
		server: String,
		reply: Reply<Vec<HostChoice>>,
	},
	Shutdown,
}

/// Who asked for the latencies, and what they are for, on which server.
enum Wanted {
	Public {
		server: String,
		cluster: Option<String>,
		reply: Reply<u32>,
	},
	Private {
		server: String,
		reply: Reply<String>,
	},
	Choices {
		server: String,
		reply: Reply<Vec<HostChoice>>,
	},
}

impl Wanted {
	/// Whether this ends in taking a room. Two of those at once could land
	/// in one; a list of choices takes nothing, so it measures beside them.
	fn takes_room(&self) -> bool {
		!matches!(self, Wanted::Choices { .. })
	}
}

/// The latencies a request went out to measure, back from the probe task.
struct Probe {
	measured: HashMap<Ipv4Addr, Option<Duration>>,
	wanted: Wanted,
}

/// How long to wait for one echo. Hosts are within a few hundred ms of
/// anywhere; longer only delays the answer for a machine that is down.
const PROBE_TIMEOUT: Duration = Duration::from_secs(1);

impl Command {
	/// Whether the player asking this does something in `room` (server,
	/// battle id), the one we are in. Leaving it is not staying to play.
	fn acts_in(&self, (at, room): &(String, u32)) -> bool {
		match self {
			Self::JoinBattle { server, id, .. } => server == at && id == room,
			Self::Launch { .. }
			| Self::Say { .. }
			| Self::SetOption { .. }
			| Self::DownloadMissing { .. }
			| Self::Ring { .. }
			| Self::AddBot { .. }
			| Self::UpdateBot { .. }
			| Self::RemoveBot { .. }
			| Self::AllowModsOnce { .. }
			| Self::TakeSeat { .. }
			| Self::SetReady { .. }
			| Self::SetSide { .. }
			| Self::ReleaseSeat => true,
			_ => false,
		}
	}
}

/// A command, and whether the app asks it by itself; see [`Client::by_app`].
struct Asked {
	command: Command,
	by_app: bool,
}

/// Handle to the runtime; cheap to clone.
#[derive(Clone)]
pub struct Client {
	tx: mpsc::Sender<Asked>,
	by_app: bool,
}

impl Client {
	/// Spawns the runtime on the current tokio runtime, connecting over TCP/TLS.
	/// `state_dir` is where what was measured is kept between runs — host
	/// latencies, the way into each server; `None` measures afresh each run.
	/// `confined_to` is the only content it may use; `None` is this machine's
	/// installs, found where each lobby keeps them.
	pub fn spawn(
		policy: ThrottlePolicy,
		hardware: Hardware,
		state_dir: Option<PathBuf>,
		confined_to: Option<DataDirs>,
		confinement: Arc<dyn sandbox::Confinement>,
	) -> Self {
		let connector: Connector = Arc::new(|endpoint, policy| {
			Box::pin(async move { Transport::connect(&endpoint, policy).await })
		});
		Self::spawn_with(
			policy,
			hardware,
			connector,
			Arc::new(latency::IcmpEcho),
			state_dir,
			confined_to,
			confinement,
		)
	}

	pub fn spawn_with(
		policy: ThrottlePolicy,
		hardware: Hardware,
		connector: Connector,
		latency: Arc<dyn Latency>,
		state_dir: Option<PathBuf>,
		confined_to: Option<DataDirs>,
		confinement: Arc<dyn sandbox::Confinement>,
	) -> Self {
		let (tx, rx) = mpsc::channel(64);
		let runtime = Runtime::new(
			rx,
			policy,
			hardware,
			connector,
			latency,
			state_dir,
			confined_to,
			confinement,
		);
		tokio::spawn(runtime.run());
		Self { tx, by_app: false }
	}

	/// The handle for what no press of the player's asks. Nothing is fetched
	/// by itself for a room joined through it, whatever the setting says,
	/// until the player does something there: a room's host names the files,
	/// and on the local network may be the one who sends them.
	pub fn by_app(&self) -> Self {
		Self {
			tx: self.tx.clone(),
			by_app: true,
		}
	}

	async fn send(&self, command: Command) -> Result<(), ClientError> {
		let by_app = self.by_app;
		self.tx
			.send(Asked { command, by_app })
			.await
			.map_err(|_| ClientError::Stopped)
	}

	async fn ask<T>(&self, make: impl FnOnce(Reply<T>) -> Command) -> Result<T, ClientError> {
		let (reply, rx) = oneshot::channel();
		self.send(make(reply)).await?;
		rx.await.map_err(|_| ClientError::Stopped)?
	}

	/// Installs the front end; it receives a snapshot immediately.
	pub async fn subscribe(&self, transport: impl UiTransport) -> Result<(), ClientError> {
		self.send(Command::Subscribe(Box::new(transport))).await
	}

	/// Resolves once the login flood is over (the lobby is ready), or with the refusal.
	pub async fn login(
		&self,
		endpoint: Endpoint,
		request: LoginRequest,
	) -> Result<(), ClientError> {
		self.ask(|reply| Command::Login {
			endpoint,
			request,
			reply,
		})
		.await
	}

	/// Logs out of `server`, or of every server with `None`, and stops
	/// coming back to it.
	pub async fn logout(&self, server: Option<String>) -> Result<(), ClientError> {
		self.send(Command::Logout { server }).await
	}

	/// Forgets which way into `host` worked, so the next connect tries every way.
	pub async fn forget_way(&self, host: String) -> Result<(), ClientError> {
		self.send(Command::ForgetWay { host }).await
	}

	/// Logs in to `server` again with its last credentials, now rather than
	/// when the runtime's own retry falls due. Resolves like [`Self::login`].
	///
	/// `endpoint` is the server as it is set up now, where the caller knows:
	/// the one kept from the last login would go on trying ports that have
	/// since been changed, or refusing a plaintext that has since been allowed.
	pub async fn reconnect(
		&self,
		server: String,
		endpoint: Option<Endpoint>,
	) -> Result<(), ClientError> {
		self.ask(|reply| Command::Reconnect {
			server,
			endpoint,
			reply,
		})
		.await
	}

	/// Creates an account. Resolves when the server has accepted or refused it.
	///
	/// The account cannot log in yet: the server emails a code that
	/// [`Self::confirm_agreement`] carries back.
	/// Creates the account and logs in on the same connection.
	///
	/// Answers with the user agreement the server sends instead of a session:
	/// a new account is unverified, and the code that verifies it can only be
	/// sent on a connection that has already tried to log in. Leaving the
	/// connection open is the point — [`Self::confirm_agreement`] needs it.
	pub async fn register(
		&self,
		endpoint: Endpoint,
		request: LoginRequest,
		email: String,
		password: String,
	) -> Result<Vec<String>, ClientError> {
		self.ask(|reply| Command::Register {
			endpoint,
			request,
			email,
			password,
			reply,
		})
		.await
	}

	/// Sends the emailed agreement code for the account now logging in to `server`.
	pub async fn confirm_agreement(&self, server: String, code: String) -> Result<(), ClientError> {
		self.ask(|reply| Command::ConfirmAgreement {
			server,
			code,
			reply,
		})
		.await
	}

	pub async fn snapshot(&self) -> Result<Snapshot, ClientError> {
		let (tx, rx) = oneshot::channel();
		self.send(Command::Snapshot(tx)).await?;
		rx.await.map_err(|_| ClientError::Stopped)
	}

	/// Resolves once `server` is logged in to and its lobby is complete: at
	/// once when it is, else when a login there lands, whoever makes it -- the
	/// app, a person, or the runtime trying again after a refusal.
	pub async fn logged_in(&self, server: String) -> Result<(), ClientError> {
		let (reply, rx) = oneshot::channel();
		self.send(Command::LoggedIn { server, reply }).await?;
		rx.await.map_err(|_| ClientError::Stopped)
	}

	/// Joins room `id` on `server`, leaving any room we are in on another.
	/// Resolves when the host accepted us as a spectator, or with its refusal.
	pub async fn join_battle(
		&self,
		server: String,
		id: u32,
		password: Option<String>,
	) -> Result<(), ClientError> {
		self.ask(|reply| Command::JoinBattle {
			server,
			id,
			password,
			reply,
		})
		.await
	}

	pub async fn leave_battle(&self) -> Result<(), ClientError> {
		self.send(Command::LeaveBattle).await
	}

	/// Connects the engine to the room's game now, or as soon as it is running.
	pub async fn launch(&self, dirs: DataDirs) -> Result<(), ClientError> {
		self.ask(|reply| Command::Launch { dirs, reply }).await
	}

	pub async fn say(&self, text: String) -> Result<(), ClientError> {
		self.ask(|reply| Command::Say { text, reply }).await
	}

	/// `!bSet key value` in the room we are in.
	pub async fn set_option(&self, key: String, value: String) -> Result<(), ClientError> {
		self.ask(|reply| Command::SetOption { key, value, reply })
			.await
	}

	pub async fn join_channel(
		&self,
		server: String,
		room: String,
		key: Option<String>,
	) -> Result<(), ClientError> {
		self.ask(|reply| Command::JoinChannel {
			server,
			room,
			key,
			reply,
		})
		.await
	}

	pub async fn leave_channel(&self, server: String, room: String) -> Result<(), ClientError> {
		self.ask(|reply| Command::LeaveChannel {
			server,
			room,
			reply,
		})
		.await
	}

	pub async fn say_channel(
		&self,
		server: String,
		room: String,
		text: String,
	) -> Result<(), ClientError> {
		self.ask(|reply| Command::SayChannel {
			server,
			room,
			text,
			reply,
		})
		.await
	}

	pub async fn say_private(
		&self,
		server: String,
		user: String,
		text: String,
	) -> Result<(), ClientError> {
		self.ask(|reply| Command::SayPrivate {
			server,
			user,
			text,
			reply,
		})
		.await
	}

	pub async fn list_channels(&self, server: String) -> Result<(), ClientError> {
		self.ask(|reply| Command::ListChannels { server, reply })
			.await
	}

	/// Fetches the game and map the current room needs and we do not have.
	pub async fn download_missing(&self) -> Result<(), ClientError> {
		self.ask(|reply| Command::DownloadMissing { reply }).await
	}

	/// Stops the running download, leaving whatever it already wrote.
	pub async fn stop_download(&self) -> Result<(), ClientError> {
		self.ask(|reply| Command::StopDownload { reply }).await
	}

	/// Stops a paste: what has not left the queue is dropped.
	pub async fn cancel_paste(&self) -> Result<(), ClientError> {
		self.ask(|reply| Command::CancelPaste { reply }).await
	}

	/// Rings someone, which is how you tell a player the room is waiting.
	pub async fn ring(&self, user: String) -> Result<(), ClientError> {
		self.ask(|reply| Command::Ring { user, reply }).await
	}

	/// Adds an AI to the room; it runs on this machine when the game starts.
	/// Its own options, difficulty included, follow once the room has it.
	pub async fn add_bot(
		&self,
		name: String,
		ai: String,
		team: u8,
		ally_team: u8,
		colour: u32,
		options: BTreeMap<String, String>,
	) -> Result<(), ClientError> {
		self.ask(|reply| Command::AddBot {
			name,
			ai,
			team,
			ally_team,
			colour,
			options,
			reply,
		})
		.await
	}

	/// Changes one of our AIs' own options; an empty value restores its default.
	pub async fn set_bot_option(
		&self,
		name: String,
		key: String,
		value: String,
	) -> Result<(), ClientError> {
		self.ask(|reply| Command::SetBotOption {
			name,
			key,
			value,
			reply,
		})
		.await
	}

	/// Moves one of our AIs, or changes its bonus, colour or faction.
	///
	/// The server ignores this for an AI somebody else added, so the caller
	/// checks ownership first or asks the host in chat.
	pub async fn update_bot(
		&self,
		name: String,
		team: u8,
		ally_team: u8,
		handicap: u8,
		colour: u32,
	) -> Result<(), ClientError> {
		self.ask(|reply| Command::UpdateBot {
			name,
			team,
			ally_team,
			handicap,
			colour,
			reply,
		})
		.await
	}

	pub async fn remove_bot(&self, name: String) -> Result<(), ClientError> {
		self.ask(|reply| Command::RemoveBot { name, reply }).await
	}

	/// Whether the engine starts on its own when the room's game does.
	pub async fn set_auto_launch(&self, always: bool) -> Result<(), ClientError> {
		self.ask(|reply| Command::SetAutoLaunch { always, reply })
			.await
	}

	/// The faction every seat starts on, on every server.
	pub async fn prefer_side(&self, side: u8) -> Result<(), ClientError> {
		self.ask(|reply| Command::PreferSide { side, reply }).await
	}

	/// Whether joining a room fetches the game and map it needs by itself.
	pub async fn set_auto_download(&self, on: bool) -> Result<(), ClientError> {
		self.ask(|reply| Command::SetAutoDownload { on, reply })
			.await
	}

	/// Whose code runs, as settings say.
	pub async fn set_mod_trust(&self, trust: Trust) -> Result<(), ClientError> {
		self.ask(|reply| Command::SetModTrust { trust, reply })
			.await
	}

	/// Allows `keys` -- each a mod's key, as its view carries it -- in lobby
	/// `room`, which must be the one we are in, for as long as that lobby
	/// lasts: sandboxed, or with the player's own rights where no sandbox
	/// holds a modded game.
	pub async fn allow_mods_once(
		&self,
		room: u32,
		keys: Vec<String>,
		sandboxed: bool,
	) -> Result<(), ClientError> {
		self.ask(|reply| Command::AllowModsOnce {
			room,
			keys,
			sandboxed,
			reply,
		})
		.await
	}

	/// Who asks GitHub whether a mod's commit is on its branch.
	pub async fn set_track_check(&self, check: TrackCheck) -> Result<(), ClientError> {
		self.send(Command::SetTrackCheck(check)).await
	}

	/// Every set of mods a modded game left settings for, with what changed
	/// against what its launch gave it.
	pub async fn mod_settings(&self) -> Result<Vec<lobby_ui::ModSetView>, ClientError> {
		self.ask(|reply| Command::ModSettings { reply }).await
	}

	/// Folds the set `id`'s changes of `kinds` into the player's own
	/// settings; the sets as they stand after.
	pub async fn fold_in_mod_settings(
		&self,
		id: String,
		kinds: lobby_ui::FoldKinds,
	) -> Result<Vec<lobby_ui::ModSetView>, ClientError> {
		self.ask(|reply| Command::FoldInModSettings { id, kinds, reply })
			.await
	}

	/// Puts the set `id`'s settings back to what its last launch was given;
	/// the sets as they stand after.
	pub async fn discard_mod_settings(
		&self,
		id: String,
	) -> Result<Vec<lobby_ui::ModSetView>, ClientError> {
		self.ask(|reply| Command::DiscardModSettings { id, reply })
			.await
	}

	/// How long the window may go untouched before the connection is dropped
	/// and not retried; `None` keeps it however long. Measured from the last
	/// [`Self::activity`], never while a game is running.
	pub async fn set_idle_timeout(&self, timeout: Option<Duration>) -> Result<(), ClientError> {
		self.ask(|reply| Command::SetIdleTimeout { timeout, reply })
			.await
	}

	/// Someone touched the window. Cheap, and safe to send often.
	pub async fn activity(&self) -> Result<(), ClientError> {
		self.send(Command::Activity).await
	}

	/// Marks us away on every server, so nobody waits on someone who has
	/// stepped out.
	pub async fn set_away(&self, away: bool) -> Result<(), ClientError> {
		self.ask(|reply| Command::SetAway { away, reply }).await
	}

	/// Asks a host how long its game has been going. The answer arrives as a
	/// delta, not as a return value: it comes back as a private message.
	pub async fn request_game_status(
		&self,
		server: String,
		founder: String,
	) -> Result<(), ClientError> {
		self.ask(|reply| Command::RequestGameStatus {
			server,
			founder,
			reply,
		})
		.await
	}

	/// The running engine's process id, for whoever needs to point at its
	/// window. `None` when no engine of ours is running.
	pub async fn engine_pid(&self) -> Result<Option<u32>, ClientError> {
		self.ask(|reply| Command::EnginePid { reply }).await
	}

	/// Stops the running game, if there is one. Answers whether there was.
	///
	/// The game is asked to end and has [`END_GRACE`] to do it in: one ended
	/// by force leaves an empty replay and never tells its server it left,
	/// which then refuses the player until it misses them.
	pub async fn stop_engine(&self) -> Result<bool, ClientError> {
		self.ask(|reply| Command::StopEngine { reply }).await
	}

	/// Opens the room with no server behind it, replacing any already open.
	pub async fn open_skirmish(&self, room: skirmish::Room) -> Result<(), ClientError> {
		self.ask(|reply| Command::OpenSkirmish {
			room: Box::new(room),
			reply,
		})
		.await
	}

	pub async fn close_skirmish(&self) -> Result<(), ClientError> {
		self.ask(|reply| Command::CloseSkirmish { reply }).await
	}

	/// One change to that room.
	pub async fn skirmish(&self, act: skirmish::Act) -> Result<(), ClientError> {
		self.ask(|reply| Command::Skirmish {
			act: Box::new(act),
			reply,
		})
		.await
	}

	/// Writes its script and starts the engine on it.
	pub async fn launch_skirmish(&self) -> Result<(), ClientError> {
		self.ask(|reply| Command::LaunchSkirmish { reply }).await
	}

	/// Starts the engine as the host of the room we are in, on `script`.
	pub async fn launch_hosted(
		&self,
		dirs: DataDirs,
		engine_version: String,
		script: String,
	) -> Result<(), ClientError> {
		self.ask(|reply| Command::LaunchHosted {
			dirs,
			engine_version,
			script,
			reply,
		})
		.await
	}

	pub async fn keep_awake(&self, on: bool) -> Result<(), ClientError> {
		self.send(Command::KeepAwake(on)).await
	}

	/// Fetches whatever of that room's content this machine lacks.
	pub async fn skirmish_download(&self) -> Result<(), ClientError> {
		self.ask(|reply| Command::SkirmishDownload { reply }).await
	}

	/// The room as it stands, for saving it as a preset.
	pub async fn skirmish_room(&self) -> Result<Option<skirmish::Room>, ClientError> {
		let (tx, rx) = oneshot::channel();
		self.send(Command::SkirmishRoom(tx)).await?;
		rx.await
			.map(|held| held.map(|room| *room))
			.map_err(|_| ClientError::Stopped)
	}

	/// Puts a preset back into it.
	pub async fn skirmish_preset(
		&self,
		preset: presets::Preset,
		sections: presets::Sections,
	) -> Result<skirmish::preset::Applied, ClientError> {
		self.ask(|reply| Command::SkirmishPreset {
			preset: Box::new(preset),
			sections,
			reply,
		})
		.await
	}

	/// Starts the engine on a replay file.
	pub async fn play_replay(&self, dirs: DataDirs, path: String) -> Result<(), ClientError> {
		self.ask(|reply| Command::PlayReplay { dirs, path, reply })
			.await
	}

	/// Fetches the game and map of a replay file, where they are missing.
	/// Answered when that has ended: a download that fails says so itself.
	pub async fn fetch_for_replay(&self, dirs: DataDirs, path: String) -> Result<(), ClientError> {
		self.ask(|reply| Command::FetchForReplay { dirs, path, reply })
			.await
	}

	pub async fn friend_action(
		&self,
		server: String,
		action: lobby_core::FriendAction,
		user: String,
	) -> Result<(), ClientError> {
		self.ask(|reply| Command::FriendAction {
			server,
			action,
			user,
			reply,
		})
		.await
	}

	/// Acts on a party on `server`: `target` is who, or the party's id; see
	/// [`lobby_core::Session::party_action`].
	pub async fn party_action(
		&self,
		server: String,
		action: lobby_core::PartyAction,
		target: String,
	) -> Result<(), ClientError> {
		self.ask(|reply| Command::PartyAction {
			server,
			action,
			target,
			reply,
		})
		.await
	}

	/// Says whether we are ready. Only someone playing, or queued to, can be;
	/// while a game runs the ready is for the next one.
	pub async fn set_ready(&self, ready: bool) -> Result<(), ClientError> {
		self.ask(|reply| Command::SetReady { ready, reply }).await
	}

	/// Picks a faction: 0 Armada, 1 Cortex, 2 Random, 3 Legion.
	pub async fn set_side(&self, side: u8) -> Result<(), ClientError> {
		self.ask(|reply| Command::SetSide { side, reply }).await
	}

	/// Takes a player slot. Refused only outside a room — see
	/// [`lobby_core::SeatError`].
	pub async fn take_seat(&self, team: u8, ally_team: u8, ready: bool) -> Result<(), ClientError> {
		self.ask(|reply| Command::TakeSeat {
			team,
			ally_team,
			ready,
			reply,
		})
		.await
	}

	pub async fn release_seat(&self) -> Result<(), ClientError> {
		self.send(Command::ReleaseSeat).await
	}

	/// Where each server's games come from: its rapid master index, by
	/// server id. A server not named here gets BAR's.
	pub async fn set_rapid_masters(
		&self,
		masters: BTreeMap<String, String>,
	) -> Result<(), ClientError> {
		self.send(Command::SetRapidMasters(masters)).await
	}

	/// Where each server's own maps are asked for: its `find`, by server id.
	/// Asked only for a map BAR does not have.
	pub async fn set_map_searches(
		&self,
		searches: BTreeMap<String, String>,
	) -> Result<(), ClientError> {
		self.send(Command::SetMapSearches(searches)).await
	}

	/// BAR's maps by spring name, which decide who a map is asked of. Until
	/// they are known a map is asked of its server's search, else of BAR's.
	pub async fn set_bar_maps(&self, names: BTreeSet<String>) -> Result<(), ClientError> {
		self.send(Command::SetBarMaps(names)).await
	}

	/// Where BAR's own games and maps are, as BAR's launcher config says.
	pub async fn set_bar_content(&self, bar: BarContent) -> Result<(), ClientError> {
		self.send(Command::SetBarContent(bar)).await
	}

	/// Who reads a rapid server that is not BAR's and fetches games from it;
	/// see [`TheirRapid`]. Until one is set, no such server is fetched from.
	pub async fn set_their_rapid(&self, theirs: TheirRapid) -> Result<(), ClientError> {
		self.send(Command::SetTheirRapid(theirs)).await
	}

	/// Who asks a map search and fetches what it names. Until one is set, no
	/// map is fetched from a search.
	pub async fn set_map_search(&self, search: MapSearch) -> Result<(), ClientError> {
		self.send(Command::SetMapSearch(search)).await
	}

	/// Who to ask for a map that no search had. See [`FromHost`].
	pub async fn set_from_host(&self, from_host: FromHost) -> Result<(), ClientError> {
		self.send(Command::SetFromHost(from_host)).await
	}

	/// Where games come from besides the room's rapid; see [`GameSources`].
	pub async fn set_game_sources(&self, sources: GameSources) -> Result<(), ClientError> {
		self.send(Command::SetGameSources(sources)).await
	}

	/// Who says whether a game is BAR; see [`crate::games::BarCheck`].
	pub async fn set_bar_check(&self, check: crate::games::BarCheck) -> Result<(), ClientError> {
		self.send(Command::SetBarCheck(check)).await
	}

	/// What a game we only watch waits for; see [`LaunchHold`].
	pub async fn set_launch_hold(&self, hold: LaunchHold) -> Result<(), ClientError> {
		self.send(Command::SetLaunchHold(hold)).await
	}

	/// Points the content check at a data directory; `None` uses the launcher's.
	pub async fn set_data_dir(&self, data_dir: Option<PathBuf>) -> Result<(), ClientError> {
		self.send(Command::SetDataDir(data_dir)).await
	}

	/// Takes over an engine a lobby before this one left running from the
	/// data directories, once they are known. Asked for, never done on start:
	/// a runtime that looked at the machine by itself took over whatever game
	/// was running there, a test's runtime included.
	pub async fn adopt_engine(&self) -> Result<(), ClientError> {
		self.send(Command::AdoptEngine).await
	}

	/// Who to tell of a game taken over. See [`OnAdopt`].
	pub async fn set_on_adopt(&self, on_adopt: OnAdopt) -> Result<(), ClientError> {
		self.send(Command::SetOnAdopt(on_adopt)).await
	}

	/// How a game is asked to end, where a signal is not the way to.
	pub async fn set_ask_to_end(&self, ask_to_end: AskToEnd) -> Result<(), ClientError> {
		self.send(Command::SetAskToEnd(ask_to_end)).await
	}

	/// Checks the room's content again after something was installed outside
	/// the runtime's own downloads, and fetches what is still missing.
	pub async fn recheck_content(&self) -> Result<(), ClientError> {
		self.send(Command::RecheckContent).await
	}

	/// Where a borderless config may be kept, or `None` to launch with the
	/// user's settings exactly as they are.
	/// Where to keep the skirmish room between runs.
	pub async fn set_skirmish_path(&self, path: Option<PathBuf>) -> Result<(), ClientError> {
		self.send(Command::SetSkirmishPath(path)).await
	}

	/// What a launch writes ahead of the engine: the in-game Escape widget and
	/// the menu, with this run's port and tokens in them.
	pub async fn set_launch_files(&self, files: launch::LaunchFiles) -> Result<(), ClientError> {
		self.send(Command::SetLaunchFiles(files)).await
	}

	/// The LuaMenu archive to launch games against, when there is one.
	///
	/// What it buys is BAR's in-game "Lobby" button, which raises the overlay
	/// instead of quitting. Cleared when the overlay is off, since raising a
	/// lobby that will not come up is worse than the plain Quit button.
	pub async fn set_menu_archive(
		&self,
		menu: Option<recoil::MenuArchive>,
	) -> Result<(), ClientError> {
		self.send(Command::SetMenuArchive(menu)).await
	}

	pub async fn set_overlay_config_dir(&self, dir: Option<PathBuf>) -> Result<(), ClientError> {
		self.send(Command::SetOverlayConfigDir(dir)).await
	}

	pub async fn set_edge_line(&self, on: bool) -> Result<(), ClientError> {
		self.send(Command::SetEdgeLine(on)).await
	}

	/// Joins an empty public autohost; the first person in it becomes its
	/// boss, which is how a public room of your own is made. Which one is
	/// decided by latency and by which cluster has rooms to spare, inside
	/// `cluster` where one is named.
	pub async fn host_public(
		&self,
		server: String,
		cluster: Option<String>,
	) -> Result<u32, ClientError> {
		self.ask(|reply| Command::HostPublic {
			server,
			cluster,
			reply,
		})
		.await
	}

	/// Where on `server` a room could be hosted: the clusters with one free,
	/// nearest first, measured as for hosting.
	pub async fn host_choices(&self, server: String) -> Result<Vec<HostChoice>, ClientError> {
		self.ask(|reply| Command::HostChoices { server, reply })
			.await
	}

	/// Asks a cluster manager for a room of our own; the runtime joins it
	/// when it appears. Returns the manager it asked.
	pub async fn request_private_host(&self, server: String) -> Result<String, ClientError> {
		self.ask(|reply| Command::RequestPrivateHost { server, reply })
			.await
	}

	/// Leaves the room, closes the connection and stops the runtime. A running
	/// engine is left alone; it keeps its own link to the host.
	pub async fn shutdown(&self) {
		let _ = self.send(Command::Shutdown).await;
		self.tx.closed().await;
	}
}

/// What an engine was started with: the directory it writes and the copy of
/// the player's files taken just before, to compare against when it exits;
/// for a modded game, its set of mods and the mods layout it ran in, to keep
/// what it leaves of the player's settings under that set.
#[derive(Clone)]
struct EngineRun {
	write: PathBuf,
	snapshot: Option<PathBuf>,
	set: Option<(crate::modsettings::ModSet, crate::mods::ModsLayout)>,
	home: Option<launch::HomeCopy>,
	replay: bool,
}

/// What a sandboxed BAR game changed in its settings copy, written into the
/// player's own `springsettings.cfg`, and the sandbox's mark taken away so
/// an open game after it is not told it is in the sandbox.
fn home_back(run: &EngineRun) -> std::io::Result<usize> {
	let Some(home) = &run.home else {
		return Ok(0);
	};
	let _ = std::fs::remove_file(run.write.join(crate::mods::CONFINED_MARK));
	let (Ok(before), Ok(after)) = (
		std::fs::read_to_string(&home.before),
		std::fs::read_to_string(&home.copy),
	) else {
		return Ok(0);
	};
	crate::modsettings::write_back(&before, &after, &run.write.join("springsettings.cfg"))
}

/// What a modded game left of the player's settings, kept with its set for
/// the next game of those mods and for the Settings pane; `None` for an open
/// game, which writes the player's own files.
fn capture_at_exit(
	run: &EngineRun,
	at: &str,
) -> Option<std::io::Result<crate::modsettings::Capture>> {
	let (set, mods) = run.set.as_ref()?;
	Some(crate::modsettings::capture(
		&mods.settings,
		set,
		&mods.write,
		at,
	))
}

/// The room's game as last announced, with the secret the engine presents.
struct Game {
	view: GameRunningView,
	script_password: String,
}

enum Next {
	Command(Asked),
	Inbound(String, Inbound),
	Opened(Opened),
	/// The exit code, where there is one to be had.
	EngineExited(Option<i32>),
	Download(DownloadEvent),
	Probe(Probe),
	/// Whether the room's game and map here are the ones it plays, worked out.
	Checked(Checked),
	/// GitHub's word on a mod's branch, by the mod's key.
	Reached(String, Reach),
	Reconnect,
	Idle,
	/// The game asked to end has had its time.
	EndOverdue,
	/// A paste's answers have dried up.
	PasteQuiet,
}

/// The most lines taken from one server before the others are looked at.
const DRAIN_MOST: usize = 256;

/// Completes when the soonest reconnection attempt falls due, and never when
/// none is wanted — so the arm simply does not fire while we are connected.
async fn sleep_until_due(wait: Option<Duration>) {
	match wait {
		Some(wait) => tokio::time::sleep(wait).await,
		None => std::future::pending().await,
	}
}

/// Completes when the window has been idle for long enough to let the server
/// go, and never without a connection to let go of or a limit to reach.
async fn sleep_until_idle(policy: &idle::Idle, connected: bool) {
	match policy.until_due(Instant::now()).filter(|_| connected) {
		Some(wait) => tokio::time::sleep(wait).await,
		None => std::future::pending().await,
	}
}

/// `wait` from now in Unix milliseconds: the page's clock, for a deadline it
/// draws down to.
fn unix_ms_after(wait: std::time::Duration) -> u64 {
	let now = std::time::SystemTime::now()
		.duration_since(std::time::UNIX_EPOCH)
		.unwrap_or_default();
	(now + wait).as_millis() as u64
}

struct Runtime {
	rx: mpsc::Receiver<Asked>,
	policy: ThrottlePolicy,
	hardware: Hardware,
	connector: Connector,
	ui: Option<Box<dyn UiTransport>>,
	/// Every server there is, or was this run, a session with, by id.
	servers: BTreeMap<String, Server>,
	opened_tx: mpsc::Sender<Opened>,
	opened_rx: mpsc::Receiver<Opened>,
	/// Numbers the connects, so one that comes back can be told from the
	/// one now wanted.
	attempts: u64,
	/// Whose turn it is to be listened to first; see [`recv_any`].
	turn: usize,
	engine: Option<Engine>,
	/// What the running engine was started with, to look at when it exits.
	engine_run: Option<EngineRun>,
	engine_status: EngineStatus,
	game: Option<Game>,
	auto_launch: Option<DataDirs>,
	/// Whether to start the engine ourselves when the room's game starts.
	/// Pushed from settings, like the data directory.
	auto_launch_always: bool,
	launch_hold: LaunchHold,
	/// The faction a new session's seats start on. Pushed from settings.
	preferred_side: u8,
	/// Whether joining a room fetches its missing game and map unasked.
	auto_download: bool,
	/// Whether this machine has everything the room needs. Launching without
	/// it produces an engine that quits with a sync error.
	content_ready: bool,
	/// The join being answered, the server it went to, and every ask waiting
	/// on it: a second click on the room on its way joins the first.
	join_reply: Option<(String, Vec<Reply<()>>)>,
	/// Whoever waits for a session, and the server they wait for it on.
	awaiting_login: Vec<(String, oneshot::Sender<()>)>,
	/// The server the running game was reported in-game on, to report its end to.
	in_game_on: Option<String>,
	/// Whether the idle limit is to be ignored, for as long as somebody says so.
	keep_awake: bool,
	/// When the room was asked for, until its state has all arrived: the
	/// `join:` milestones in the log are measured from here.
	join_asked: Option<Instant>,
	/// Where BAR's content lives; `None` falls back to the launcher's directory.
	data_dir: Option<PathBuf>,
	/// The only content directories this runtime may use, when it is not to
	/// look at the machine's installs at all: a test's scratch folder.
	confined_to: Option<DataDirs>,
	/// The boundary a modded game runs inside; a refusal where this
	/// platform has none.
	confinement: Arc<dyn sandbox::Confinement>,
	/// The test of the sandbox last started ahead of a game, and what it was
	/// for where the sandbox failed it.
	proving: Option<JoinHandle<Option<(String, LaunchHow)>>>,
	/// What a launch writes ahead of the engine; pushed by the app.
	launch_files: launch::LaunchFiles,
	/// Whose code runs, as settings say; pushed by the app.
	trust: Trust,
	/// Mods allowed for one lobby only: (server, battle id, the mod's key),
	/// and whether the allowance keeps them sandboxed.
	allowed_once: BTreeMap<(String, u32, String), bool>,
	/// GitHub's word on each pinned mod's branch, by key, for this run; the
	/// positive answers live on in the API cache across runs.
	reaches: HashMap<String, Reach>,
	/// Keys GitHub is being asked about.
	reach_pending: BTreeSet<String>,
	track_check: Option<TrackCheck>,
	reach_tx: mpsc::Sender<(String, Reach)>,
	reach_rx: mpsc::Receiver<(String, Reach)>,
	/// Each server's rapid master index, by server id; see [`Self::rapid_master`].
	rapid_masters: BTreeMap<String, String>,
	map_searches: BTreeMap<String, String>,
	bar_maps: BTreeSet<String>,
	bar: BarContent,
	/// Maps a search said it does not have, kept beside the ways.
	misses: Misses,
	their_rapid: TheirRapid,
	map_search: MapSearch,
	from_host: FromHost,
	on_adopt: Option<OnAdopt>,
	ask_to_end: AskToEnd,
	/// The game asked to end, by process id, and when it is ended by force.
	ending: Option<(u32, Instant)>,
	/// When the last online game ended; see [`HOST_LETS_GO`].
	left_host: Option<Instant>,
	game_sources: GameSources,
	bar_check: crate::games::BarCheck,
	/// Where to put a config that gets the game borderless, when the user's
	/// own would not let the overlay cover it. `None` leaves their settings
	/// entirely alone, which is also what happens when they already work.
	overlay_config_dir: Option<PathBuf>,
	/// See [`Command::SetEdgeLine`].
	edge_line: bool,
	menu_archive: Option<recoil::MenuArchive>,
	/// The room's engine, game, map and mutators the content check last ran
	/// against; scanning the rapid index is too slow to repeat per message.
	checked: Option<RoomContent>,
	/// The lobby (server, battle id) `checked` was checked in: the same
	/// content in another lobby is checked again, since what was allowed
	/// for one lobby does not follow into the next.
	checked_lobby: Option<(String, u32)>,
	/// The room (server, battle) whose host has been told we load mutators,
	/// so it is told once.
	/// When to let the servers go because nobody has touched the window.
	/// Off until the app pushes a limit; the CLI has no window to watch.
	idle: idle::Idle,
	/// A multi-line paste on its way out, counted down as its writes leave.
	paste: Option<PasteProgress>,
	/// What a running pr-downloader was asked for, or `None` when none is.
	downloading: Option<String>,
	/// Stops the running child. Dropping it is what the child watches for.
	download_stop: Option<oneshot::Sender<()>>,
	/// Set while a stop we asked for is still on its way, so the child dying
	/// is reported as stopped rather than as a failure.
	download_stopping: bool,
	/// The room contents we have already fetched for once. A map the CDN does
	/// not have would otherwise be retried forever, since every failed
	/// download ends in another content check.
	auto_fetched: Option<RoomContent>,
	/// The room (server, battle id) the app joined by itself, until the
	/// player does something in it; see [`Client::by_app`].
	held: Option<(String, u32)>,
	download_tx: mpsc::Sender<DownloadEvent>,
	download_rx: mpsc::Receiver<DownloadEvent>,
	latency: Arc<dyn Latency>,
	/// What the host machines answered, kept between runs in `state_dir`
	/// when there is one, so most requests probe one address rather than
	/// every cluster.
	cache: latency::Cache,
	/// The way into each server that worked last, kept beside the cache.
	ways: Ways,
	/// Where both are kept.
	state_dir: Option<PathBuf>,
	probe_tx: mpsc::Sender<Probe>,
	probe_rx: mpsc::Receiver<Probe>,
	check_tx: mpsc::Sender<Checked>,
	check_rx: mpsc::Receiver<Checked>,
	/// The room's content and what it was held to, as last pushed, so a
	/// reloaded window has them from its snapshot.
	content_view: Option<ContentView>,
	content_check: lobby_ui::ContentCheckView,
	/// What the last content check was for, so an answer for a room since
	/// left is let go.
	check_for: Option<CheckKey>,
	/// Whether a room request is out measuring; a second one would only
	/// race the first for the same spare.
	probing: bool,
	projector: Projector,
	batcher: Batcher,
	/// What was said while nobody was listening, kept for whoever listens
	/// next. A snapshot says nothing about what anyone said, and a login made
	/// before the window exists ends before there is anyone to tell: its
	/// message of the day would otherwise go nowhere.
	unheard: Vec<UiMessage>,
	/// The room with no server behind it. Not part of the session: it is still
	/// here after a logout, a dropped connection or a reconnect, which is why
	/// it lives beside `servers` rather than inside one.
	skirmish: Option<skirmish::Room>,
	/// What the skirmish room's (engine, game, map) last checked out as, and
	/// the answer. Scanning the rapid index is far too slow to repeat on every
	/// click, and a room's content only changes when what it asks for does.
	skirmish_checked: Option<((String, String, String), ContentView)>,
	/// Where that room is kept between runs. `None` keeps it nowhere, which is
	/// what the CLI and the tests want.
	skirmish_path: Option<PathBuf>,
	/// A replay asked for while its game or map was still missing, started
	/// once the download that fetches them is done, and the Watch waiting on it.
	replay_waiting: Option<(DataDirs, String, Reply<()>)>,
	/// Who waits for the download of a replay's content and starts it no game.
	fetch_waiting: Option<Reply<()>>,
}

/// A room's engine, and its game and map by name, each with the hash the
/// room announced for it -- `None` for one that is not here or had none --
/// and the mutators it loads, each with whether it is here and where it
/// stands with the player. The check reads the standing; it never decides
/// one.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CheckKey {
	engine: String,
	game: (String, Option<u32>),
	map: (String, Option<u32>),
	mutators: Vec<(lobby_core::Mutator, bool, Standing)>,
}

/// What a room asks this machine for: its engine, game and map by name, and
/// the mutators it loads on top.
type RoomContent = (String, String, String, Vec<lobby_core::Mutator>);

/// A content check's answer.
#[derive(Debug)]
struct Checked {
	key: CheckKey,
	view: lobby_ui::ContentCheckView,
}

/// Where a mutator the room loads is here. One its host pinned to a commit
/// is the build of that commit, found by the file name the room loads it by,
/// so no other copy of the same mod passes for it; any other is found by the
/// name inside it.
fn mutator_archive(
	library: &content::Library,
	engine: &str,
	mutator: &lobby_core::Mutator,
) -> Option<PathBuf> {
	let Some(pin) = &mutator.source else {
		return library.archive_named(engine, &mutator.name);
	};
	let built = content::git::build_name(&pin.repo, &pin.commit);
	if mutator.name != built {
		tracing::warn!(name = %mutator.name, %built, "a pinned mutator the room names otherwise than its build");
		return None;
	}
	library.archive_file(&built)
}

/// Whether the room has said all a fetch needs to know of a mutator. A host
/// sends a room's tags a line at a time, and between two lines a build can be
/// named with no commit yet, or beside the commit of the mutator that held
/// its place before. Asked for then, it would be looked for by its file name
/// where only a build has one, or built from the wrong commit.
fn announced_whole(mutator: &lobby_core::Mutator) -> bool {
	match &mutator.source {
		Some(pin) => mutator.name == content::git::build_name(&pin.repo, &pin.commit),
		None => !content::git::is_build_name(&mutator.name),
	}
}

/// A mutator as the front end shows it: by the name inside it where that is
/// known, else the repository it is built from, else the name the room
/// loads it by.
fn mutator_view(
	mutator: &lobby_core::Mutator,
	here: bool,
	inside: Option<(String, Option<String>)>,
	check: Option<lobby_ui::CheckView>,
	standing: &Standing,
	left_out: Vec<String>,
) -> lobby_ui::MutatorView {
	let (title, description) = inside.unzip();
	lobby_ui::MutatorView {
		key: trust::key(mutator),
		standing: standing_view(standing),
		title: title
			.or_else(|| mutator.source.as_ref().map(|pin| pin.repo.clone()))
			.unwrap_or_else(|| mutator.name.clone()),
		description: description.flatten(),
		name: mutator.name.clone(),
		here,
		check,
		source: mutator
			.source
			.as_ref()
			.map(|pin| format!("github:{}@{}", pin.repo, pin.commit)),
		date: mutator.date.clone(),
		left_out,
	}
}

/// A standing as the front end shows it, each ask with its words.
fn standing_view(standing: &Standing) -> lobby_ui::StandingView {
	use lobby_ui::{StandingView, WhyView};
	match standing {
		Standing::Trusted { sandboxed } => StandingView::Trusted {
			sandboxed: *sandboxed,
		},
		Standing::Checking => StandingView::Checking,
		Standing::Asks(why) => {
			let (why, text) = match why {
				trust::Why::Repo => (
					WhyView::Repo,
					"A repository you have not allowed".to_owned(),
				),
				trust::Why::Commit => (
					WhyView::Commit,
					"A new commit of a repository you allow per commit".to_owned(),
				),
				trust::Why::Unpinned => (
					WhyView::Unpinned,
					"Loaded by name, from no repository: allowed for one lobby at a time"
						.to_owned(),
				),
				trust::Why::Branch(text) => (WhyView::Branch, text.clone()),
			};
			StandingView::Asks { why, text }
		}
	}
}

/// The room's game and map here held to the room's hashes: what
/// `content::checksum` makes of each, as the front end shows it.
fn check_content(dirs: DataDirs, key: &CheckKey) -> lobby_ui::ContentCheckView {
	use content::checksum::Verdict;
	use lobby_ui::CheckView;
	let library = content::Library::new(crate::mods::with_builds(&dirs));
	let find = |name: &str| library.archive_named(&key.engine, name);
	let view = |verdict, hash| match verdict {
		Verdict::Matches => CheckView::Same { hash },
		Verdict::Differs { ours, room } => CheckView::Differs { ours, room },
		Verdict::Unchecked(why) => CheckView::Unchecked { why },
	};
	let held = |path: Option<PathBuf>, hash: Option<u32>| {
		let (path, hash) = (path?, hash?);
		Some(view(
			content::checksum::against_room(&path, hash, &find),
			hash,
		))
	};
	let announced = |mutator: &lobby_core::Mutator| {
		let checksum = mutator.checksum.as_deref()?;
		let path = mutator_archive(&library, &key.engine, mutator)?;
		let hash = content::checksum::announced_hash(checksum)?;
		Some(view(
			content::checksum::against_announced(&path, checksum),
			hash,
		))
	};
	lobby_ui::ContentCheckView {
		game: held(library.archive_named(&key.engine, &key.game.0), key.game.1),
		map: held(library.map_archive(&key.map.0), key.map.1),
		mutators: key
			.mutators
			.iter()
			.map(|(mutator, here, standing)| {
				let archive = mutator_archive(&library, &key.engine, mutator);
				let inside = archive
					.as_ref()
					.and_then(|path| content::map_name::game_and_description(path));
				let left_out = archive
					.as_ref()
					.map(|path| content::git::left_out(path))
					.unwrap_or_default();
				mutator_view(
					mutator,
					*here,
					inside,
					announced(mutator),
					standing,
					left_out,
				)
			})
			.collect(),
	}
}

/// What a pr-downloader child reports back to the runtime.
#[derive(Debug)]
enum DownloadEvent {
	Progress(recoil::Progress),
	/// `search` answered that it has no `map`.
	Missed {
		search: String,
		map: String,
	},
	/// `game` came from somewhere other than rapid, and `from` says where.
	Sourced {
		game: String,
		from: String,
	},
	/// `failure` is why it did not finish, for a person to read; `None` is
	/// done. Empty for a download that was stopped, which nobody is told.
	Finished {
		what: String,
		failure: Option<String>,
	},
}

/// How many of pr-downloader's last lines are kept for a failure's reason.
const TAIL_LINES: usize = 3;

/// Keeps `line` as one of the last few worth repeating: progress redraws and
/// The lines a batch of effects would send.
fn sends_in(effects: &[Effect]) -> impl Iterator<Item = &Envelope> {
	effects.iter().filter_map(|effect| match effect {
		Effect::Send(envelope) => Some(envelope),
		_ => None,
	})
}

/// A paste being sent, counted two ways: lines leaving the socket, and the
/// host's answers coming back. The second is the one the reader waits on.
#[derive(Debug, Clone)]
struct PasteProgress {
	total: u32,
	sent: u32,
	commands: u32,
	applied: u32,
	skipped: u32,
	/// Bytes across the commands, and across those answered: the bar's unit,
	/// since a tweak blob costs the host far more than a short `!bSet`.
	work: u32,
	done: u32,
	/// The commands still awaiting an answer, by weight, in the order they
	/// went out. SPADS answers in order, so each answer is the front one.
	awaiting: VecDeque<u32>,
	/// The last send or answer; a paste the host has gone quiet on ends
	/// [`PASTE_QUIET`] after it.
	last_activity: Instant,
}

/// How long after the last line left, with no answer from the host, a paste
/// is called done anyway. Chat lines and commands SPADS answers with nothing
/// would otherwise leave the bar hanging.
const PASTE_QUIET: Duration = Duration::from_secs(8);

impl PasteProgress {
	fn status(&self) -> PasteStatus {
		PasteStatus::Running {
			total: self.total,
			sent: self.sent,
			commands: self.commands,
			applied: self.applied,
			skipped: self.skipped,
			work: self.work,
			done: self.done,
		}
	}

	fn done(&self, cancelled: bool) -> PasteStatus {
		PasteStatus::Done {
			total: self.total,
			commands: self.commands,
			applied: self.applied,
			skipped: self.skipped,
			cancelled,
		}
	}

	fn answered(&self) -> bool {
		self.sent >= self.total && self.awaiting.is_empty()
	}

	/// When to give up waiting for answers, if everything has left.
	fn quiet_deadline(&self) -> Option<Instant> {
		(self.sent >= self.total).then(|| self.last_activity + PASTE_QUIET)
	}
}

/// Completes when a paste the host has stopped answering should be called
/// done, and never while there is no paste or lines are still leaving.
async fn sleep_until_paste_quiet(paste: &Option<PasteProgress>) {
	match paste.as_ref().and_then(PasteProgress::quiet_deadline) {
		Some(deadline) => tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)).await,
		None => std::future::pending().await,
	}
}

/// blank lines say nothing about a failure.
fn remember_tail(tail: &mut Vec<String>, line: &str) {
	let line = line.trim();
	if line.is_empty() || line.starts_with("[Progress]") {
		return;
	}
	if tail.len() == TAIL_LINES {
		tail.remove(0);
	}
	tail.push(line.to_owned());
}

/// Where `server`'s games are looked for: its own rapid master index if it
/// has one, else BAR's — which is also where a room with no server behind it
/// looks. A mod is never looked for on another server's.
fn master_for(masters: &BTreeMap<String, String>, server: Option<&str>, bars: &str) -> String {
	server
		.and_then(|server| masters.get(server))
		.map_or(bars, String::as_str)
		.to_owned()
}

/// One pr-downloader run to its end, reporting progress on the way; the
/// failure is for a person to read.
async fn run_download(
	run: &recoil::Download,
	progress: &mpsc::Sender<DownloadEvent>,
) -> Result<(), String> {
	let mut child = crate::launch::spawn_download(run)?;
	// Read beside stdout, or a full pipe would stall the child.
	let errors = child.stderr.take().map(|stderr| {
		tokio::spawn(async move {
			let mut said = Vec::new();
			let mut lines = BufReader::new(stderr).lines();
			while let Ok(Some(line)) = lines.next_line().await {
				if pr_downloader_said(&line) {
					said.push(line);
				}
			}
			said
		})
	});
	let mut tail = Vec::new();
	if let Some(mut stdout) = child.stdout.take() {
		// Read raw rather than by line: pr-downloader redraws progress with
		// carriage returns, so a line reader would see one enormous line at
		// the end and no progress at all.
		let mut buffer = String::new();
		let mut chunk = [0_u8; 4096];
		while let Ok(read) = stdout.read(&mut chunk).await {
			if read == 0 {
				break;
			}
			buffer.push_str(&String::from_utf8_lossy(&chunk[..read]));
			for line in recoil::split_output(&mut buffer) {
				remember_tail(&mut tail, &line);
				if let Some(step) = recoil::Progress::parse(&line) {
					let _ = progress.send(DownloadEvent::Progress(step)).await;
				}
			}
		}
	}
	if matches!(child.wait().await, Ok(status) if status.success()) {
		return Ok(());
	}
	// Last, so what went wrong ends the message.
	if let Some(errors) = errors {
		for line in errors.await.unwrap_or_default() {
			remember_tail(&mut tail, &line);
		}
	}
	Err(unpublished(run, &tail).unwrap_or_else(|| failure_reason(&tail)))
}

/// A map run: its map asked of its search by [`MapSearch`] and installed in
/// `maps/`. A search that has no such map is remembered as a miss.
async fn fetch_map(
	run: &recoil::Download,
	search: &MapSearch,
	progress: &mpsc::Sender<DownloadEvent>,
) -> Result<(), String> {
	let Some((_, map)) = run.wants.first() else {
		return Ok(());
	};
	let ask = MapAsk {
		search: run.search_url.clone(),
		map: map.clone(),
		maps: run.data_dir.join("maps"),
	};
	match pumped(progress, |tx| search(ask, tx)).await {
		Ok(()) => Ok(()),
		Err(content::map_search::Error::NotFound { search, map }) => {
			let reason = format!("{search} does not have {map}");
			let _ = progress.send(DownloadEvent::Missed { search, map }).await;
			Err(reason)
		}
		Err(failed) => Err(failed.to_string()),
	}
}

/// Whether a stderr line is pr-downloader's own: its `[Error]` and `[Warn]`
/// lines go there (as of the 2026.09.01 engine), including the search that
/// tells an unpublished game apart. curl's tracing (`* Trying …`) goes there
/// too, and says nothing a person needs.
fn pr_downloader_said(line: &str) -> bool {
	line.starts_with('[')
}

/// What a download that wanted a game and a map came to. The game's failure
/// is the one to tell, and says what became of the map beside it.
fn fetched(game: Option<String>, map: Result<(), String>) -> Result<(), String> {
	match (game, map) {
		(Some(game), Err(map)) => Err(format!("{game}; {map}")),
		(Some(game), Ok(())) => Err(game),
		(None, map) => map,
	}
}

/// Who a map is asked of, in the order they are asked, until one answers.
///
/// BAR's search for one of BAR's maps; the room's server's own for any other
/// -- BAR's again for a server without one, as its rapid is -- so a third
/// party is never asked about BAR's; then springfiles, which is nobody's
/// server and has what no server publishes.
///
/// A third-party search is still never asked for one of BAR's names, so it
/// cannot put its own map under one -- springfiles included. That is why the
/// fallback needs to *know* the name is not BAR's rather than merely not find
/// it in the list: with `bar_maps` empty the list has not loaded, every name
/// is unknown, and the old answer stands.
///
/// The list is as fresh as its last fetch, so a map BAR published since is
/// not in it. It is still found: on BAR's server, BAR's search is the one
/// asked first.
///
/// Never empty, so a map is always looked for somewhere. Before this, a
/// custom map on a server naming no search was refused outright, which is
/// every map in a room on the LAN.
///
/// ponytail: a map is trusted as far as the search that named it -- the md5
/// that same search gave is checked, and nothing checks one search's answer
/// against another's. https at least.
fn map_searches_for(
	bar_maps: &BTreeSet<String>,
	searches: &BTreeMap<String, String>,
	server: Option<&str>,
	map: &str,
	bars: &str,
) -> Vec<String> {
	let own = server
		.and_then(|server| searches.get(server))
		.map_or(bars, String::as_str);
	if bar_maps.contains(map) {
		return vec![bars.to_owned()];
	}
	let mut asked = Vec::new();
	if own.starts_with("https://") {
		asked.push(own.to_owned());
	} else {
		tracing::warn!(search = own, "map search is not https; not asked");
	}
	// Only for a name we know is not BAR's: an unloaded list is not evidence.
	if !bar_maps.is_empty() {
		asked.push(recoil::SPRINGFILES_SEARCH_URL.to_owned());
	}
	asked.dedup();
	asked
}

/// A game run that ended at the search nobody answers: rapid did not know
/// the game, which is an answer about the server and not a broken download.
fn unpublished(run: &recoil::Download, tail: &[String]) -> Option<String> {
	let dead_end = run.search_url == recoil::NO_SEARCH_URL
		&& tail.iter().any(|line| line.contains(recoil::NO_SEARCH_URL));
	dead_end.then(|| {
		let names: Vec<&str> = run.wants.iter().map(|(_, name)| name.as_str()).collect();
		format!(
			"{} is not published by this server's rapid server ({})",
			names.join(", "),
			run.rapid_master
		)
	})
}

/// The failure as a user can report it.
fn failure_reason(tail: &[String]) -> String {
	if tail.is_empty() {
		return "pr-downloader did not finish".into();
	}
	format!("pr-downloader did not finish: {}", tail.join(" | "))
}

impl Runtime {
	fn new(
		rx: mpsc::Receiver<Asked>,
		policy: ThrottlePolicy,
		hardware: Hardware,
		connector: Connector,
		latency: Arc<dyn Latency>,
		state_dir: Option<PathBuf>,
		confined_to: Option<DataDirs>,
		confinement: Arc<dyn sandbox::Confinement>,
	) -> Self {
		// A short queue: progress lines arrive far faster than the front end
		// needs them, and the batcher coalesces what gets through anyway.
		let (download_tx, download_rx) = mpsc::channel(16);
		let (probe_tx, probe_rx) = mpsc::channel(1);
		let (check_tx, check_rx) = mpsc::channel(1);
		let (reach_tx, reach_rx) = mpsc::channel(16);
		let (opened_tx, opened_rx) = mpsc::channel(8);
		let cache = state_dir
			.as_deref()
			.map_or_else(latency::Cache::default, |dir| {
				latency::Cache::load(&dir.join(latency::FILE))
			});
		let misses = state_dir
			.as_deref()
			.map_or_else(Misses::default, |dir| Misses::load(&dir.join(misses::FILE)));
		let ways = state_dir
			.as_deref()
			.map_or_else(Ways::default, |dir| Ways::load(&dir.join(ways::FILE)));
		Self {
			rx,
			policy,
			hardware,
			connector,
			ui: None,
			servers: BTreeMap::new(),
			opened_tx,
			opened_rx,
			attempts: 0,
			turn: 0,
			engine: None,
			engine_status: EngineStatus::Idle,
			game: None,
			auto_launch: None,
			auto_launch_always: true,
			launch_hold: Arc::new(|| false),
			preferred_side: 0,
			auto_download: true,
			content_ready: false,
			join_reply: None,
			awaiting_login: Vec::new(),
			in_game_on: None,
			keep_awake: false,
			join_asked: None,
			data_dir: None,
			confined_to,
			confinement,
			proving: None,
			launch_files: launch::LaunchFiles::default(),
			trust: Trust::default(),
			allowed_once: BTreeMap::new(),
			reaches: HashMap::new(),
			reach_pending: BTreeSet::new(),
			track_check: None,
			reach_tx,
			reach_rx,
			rapid_masters: BTreeMap::new(),
			map_searches: BTreeMap::new(),
			bar_maps: BTreeSet::new(),
			bar: BarContent::default(),
			misses,
			their_rapid: bars_rapid_only(),
			map_search: no_map_search(),
			from_host: no_host(),
			on_adopt: None,
			ask_to_end: Arc::new(orphan::ask_to_end),
			ending: None,
			left_host: None,
			game_sources: rapid_only(),
			bar_check: crate::games::no_bar_check(),
			engine_run: None,
			overlay_config_dir: None,
			edge_line: false,
			menu_archive: None,
			checked: None,
			checked_lobby: None,
			idle: idle::Idle::default(),
			paste: None,
			downloading: None,
			download_stop: None,
			download_stopping: false,
			auto_fetched: None,
			held: None,
			download_tx,
			download_rx,
			latency,
			cache,
			ways,
			state_dir,
			probe_tx,
			probe_rx,
			check_tx,
			check_rx,
			content_view: None,
			content_check: lobby_ui::ContentCheckView::default(),
			check_for: None,
			probing: false,
			skirmish: None,
			skirmish_checked: None,
			skirmish_path: None,
			replay_waiting: None,
			fetch_waiting: None,
			projector: Projector::new(),
			batcher: Batcher::default(),
			unheard: Vec::new(),
		}
	}

	/// Writes the start script and starts the engine on it.
	///
	/// The script goes in the data directory the engine is already reading
	/// under `--isolation`, so it needs no extra path allowance, and it is
	/// overwritten each time rather than accumulating.
	async fn start_skirmish(
		&mut self,
		dirs: DataDirs,
		engine_version: &str,
		skirmish: &recoil::script::Skirmish,
	) -> Result<(), ClientError> {
		if !self.slot_free_for_game() {
			return Err(ClientError::Engine("the engine is already running".into()));
		}
		let path = dirs.write.join("modlobby-skirmish.txt");
		std::fs::create_dir_all(&dirs.write)
			.and_then(|()| std::fs::write(&path, skirmish.script()))
			.map_err(|err| ClientError::Engine(format!("writing the start script: {err}")))?;
		let target = path.to_string_lossy().into_owned();

		// Another game runs in the sandbox, kept like a set of mods; BAR, or
		// any game where there is no sandbox, runs as it always has.
		let game_is = crate::games::game_is(&self.bar_check, &skirmish.game, &dirs).await;
		let sandbox = self.confinement.unavailable().is_none();
		let how = match &game_is {
			GameIs::Other { .. } if sandbox && !outside(&self.trust, &game_is) => {
				LaunchHow::Confined(sandbox::Network::None)
			}
			GameIs::Bar if sandbox && self.trust.sandbox_bar => {
				LaunchHow::Home(sandbox::Network::None)
			}
			_ => LaunchHow::Open,
		};
		let tried = how.clone();
		let set = match &game_is {
			GameIs::Other { key, label } => {
				Some(crate::modsettings::ModSet::of(&[]).on_game(key, label))
			}
			GameIs::Bar => None,
		};
		let mods = crate::mods::layout(&dirs.write);
		self.make_way_for_game();
		let mode = self.launch_mode(how, &mods, set).await;
		let launched = launch::spawn(
			&dirs,
			engine_version,
			target,
			self.overlay_config_dir.as_deref(),
			&self.edge_on(),
			self.menu_archive.clone(),
			&self.launch_files,
			mode,
		)
		.await;
		let launched = match launched {
			Ok(launched) => launched,
			Err(reason) => return Err(self.offered(launch_failed(&game_is, &tried, reason))),
		};
		self.started(launched, dirs.write, false);
		Ok(())
	}

	/// Starts the engine as the game server of the room we are in.
	///
	/// The same script path a skirmish takes, with one thing first: the room
	/// is told we are in game, because that bit going up is what starts every
	/// guest's engine. It goes out before the spawn, as it does when joining,
	/// and comes back down with the engine's exit either way.
	async fn launch_hosted(
		&mut self,
		dirs: DataDirs,
		engine_version: &str,
		script: &str,
	) -> Result<(), ClientError> {
		if !self.slot_free_for_game() {
			return Err(ClientError::Engine("the engine is already running".into()));
		}
		if crate::mods::loads_mutators(script) {
			return Err(ClientError::Engine(
				"hosting a game with mods is not supported yet".into(),
			));
		}
		let Some(server) = self.room() else {
			return Err(ClientError::NotConnected);
		};
		let in_game = self
			.servers
			.get_mut(&server)
			.and_then(|slot| slot.link.as_mut())
			.map(|conn| conn.session.set_in_game(true))
			.ok_or(ClientError::NotConnected)?;
		for effect in in_game {
			if let Effect::Send(envelope) = effect {
				self.send_line(&server, envelope).await?;
			}
		}
		self.in_game_on = Some(server);
		let path = dirs.write.join("modlobby-hosted.txt");
		std::fs::create_dir_all(&dirs.write)
			.and_then(|()| std::fs::write(&path, script))
			.map_err(|err| ClientError::Engine(format!("writing the start script: {err}")))?;
		self.make_way_for_game();
		match launch::spawn_open(
			&dirs,
			engine_version,
			path.to_string_lossy().into_owned(),
			self.overlay_config_dir.as_deref(),
			&self.edge_on(),
			self.menu_archive.clone(),
			&self.launch_files.open,
		) {
			Ok(launched) => {
				self.started(launched, dirs.write, false);
				Ok(())
			}
			Err(reason) => {
				// The bit went up for a game that never started; take it
				// back down, or every guest's engine would try to join it.
				if let Some(server) = self.in_game_on.take()
					&& let Some(conn) = self.link_mut(&server)
				{
					let effects = conn.session.set_in_game(false);
					self.apply_effects(&server, effects).await;
				}
				Err(ClientError::Engine(reason))
			}
		}
	}

	/// Starts the engine on a replay, or first fetches the game and map its
	/// start script names and this machine lacks, and starts it once they are
	/// in. An old replay is mostly games nobody has kept.
	///
	/// `reply` is answered when the replay is up or its fetch has ended, so a
	/// Watch is one request from the click to the game.
	async fn play_replay(&mut self, dirs: DataDirs, path: String, reply: Reply<()>) {
		match self.fetch_for_replay(&dirs, &path).await {
			Ok(true) => self.replay_waiting = Some((dirs, path, reply)),
			Ok(false) => {
				let _ = reply.send(self.launch_replay(dirs, path).await);
			}
			Err(err) => {
				let _ = reply.send(Err(err));
			}
		}
	}

	/// Starts fetching what of the replay's game and map is missing, and says
	/// whether it did.
	async fn fetch_for_replay(&mut self, dirs: &DataDirs, path: &str) -> Result<bool, ClientError> {
		let (version, script) = content::demo::head(path)
			.map(|head| (head.engine, recoil::script_read::parse(&head.script)))
			.unwrap_or_default();
		let named = |key: &str| script.game.get(key).cloned().unwrap_or_default();
		let (game, map) = (named("gametype"), named("mapname"));
		let library = content::Library::new(crate::mods::with_builds(dirs));
		// A script naming no game is launched as it is: `fetch` would take the
		// empty name for a first run asking for BAR.
		let complete = game.is_empty()
			|| (library.has_game(&game) && (map.is_empty() || library.has_map(&map)));
		if complete {
			return Ok(false);
		}
		self.fetch((version, game, map), Vec::new(), None, true)
			.await?;
		Ok(true)
	}

	/// Starts the engine on a replay, with whatever of its content is here.
	///
	/// The engine reads the demo's own header for the engine version it needs,
	/// so the replay's name is the only hint we have about which one to use.
	///
	/// With a game running, the replay starts beside it and the game keeps
	/// what the runtime watches: its status, its overlay, its end.
	async fn launch_replay(&mut self, dirs: DataDirs, path: String) -> Result<(), ClientError> {
		let version = content::replays::engine_of(std::path::Path::new(&path)).unwrap_or_default();

		// A replay of a modded game replays its mods, which is their code
		// running: the same boundary as the game had.
		let mods = crate::mods::layout(&dirs.write);
		// One recorded by a confined game lives in the mods directory and is
		// modded by where it is; any other is modded unless its script can be
		// read and says otherwise.
		let script = content::demo::script(&path).ok();
		let modded = std::path::Path::new(&path).starts_with(mods.write.join("demos"))
			|| script.as_deref().is_none_or(crate::mods::loads_mutators);
		// Another game's replay is that game's code running: in the sandbox
		// too, where there is one.
		let game_name = script
			.as_deref()
			.map(recoil::script_read::parse)
			.and_then(|script| script.game.get("gametype").cloned())
			.unwrap_or_default();
		let game_is = crate::games::game_is(&self.bar_check, &game_name, &dirs).await;
		let other = game_is != GameIs::Bar && !outside(&self.trust, &game_is);
		let sandbox = self.confinement.unavailable().is_none();
		let how = if modded || (other && sandbox) {
			LaunchHow::Confined(sandbox::Network::None)
		} else if game_is == GameIs::Bar && sandbox && self.trust.sandbox_bar {
			LaunchHow::Home(sandbox::Network::None)
		} else {
			LaunchHow::Open
		};
		// A sandboxed launch resets the directories a sandboxed game runs
		// from, so beside a game only an open replay starts.
		let beside = self.engine.is_some();
		if beside && how != LaunchHow::Open {
			return Err(ClientError::Refused(
				"this replay runs in the sandbox, which the running game may be using; watch it once the game ends"
					.into(),
			));
		}
		// A replay keeps no settings: it has no set to keep them under.
		let mode = self.launch_mode(how, &mods, None).await;
		let launched = launch::spawn(
			&dirs,
			&version,
			path,
			self.overlay_config_dir.as_deref(),
			&self.edge_on(),
			self.menu_archive.clone(),
			&self.launch_files,
			mode,
		)
		.await
		.map_err(ClientError::Engine)?;
		if beside {
			// Let go rather than waited on: it is open, so it runs on after
			// its handle is dropped, and asks nothing of us when it ends.
			tracing::info!(pid = ?launched.child.id(), "replay started beside the running game");
			return Ok(());
		}
		self.started(launched, dirs.write, true);
		Ok(())
	}

	/// Bookkeeping for an engine just started, and a word to the user when it
	/// runs on a settings copy of ours rather than their own file.
	fn started(&mut self, launched: launch::Launched, write: PathBuf, replay: bool) {
		let pid = launched.child.id();
		self.engine = Some(match launched.child {
			launch::Started::Child(child) => Engine::Started(Box::new(child)),
			launch::Started::Confined(confined) => Engine::confined(confined),
		});
		let set = launched.set.map(|set| (set, crate::mods::layout(&write)));
		self.engine_run = Some(EngineRun {
			write,
			snapshot: launched.snapshot,
			set,
			home: launched.home,
			replay,
		});
		if let Some(config) = launched.config {
			self.batcher.push(Delta::Notice {
				level: lobby_ui::NoticeLevel::Info,
				text: format!(
					"Your engine settings ask for exclusive fullscreen, which the overlay \
                     cannot cover, so this game runs on a private copy of them: {}",
					config.display()
				),
			});
		}
		self.set_engine(EngineStatus::Running { pid, replay });
	}

	/// Whether a game may start: nothing holds the engine slot, or an open
	/// replay does, which can run on beside the game. A sandboxed one cannot:
	/// a sandboxed launch resets the directories it runs from.
	fn slot_free_for_game(&self) -> bool {
		match &self.engine {
			None => true,
			Some(Engine::Started(_)) => self.engine_run.as_ref().is_some_and(|run| run.replay),
			Some(_) => false,
		}
	}

	/// Whether `server` shows us in a seat of the lobby we are in there.
	fn seated_on(&self, server: &str) -> bool {
		self.link(server)
			.map(|conn| &conn.session.state)
			.and_then(|state| state.users.get(state.me.as_deref()?)?.battle_status)
			.is_some_and(|status| status.player)
	}

	/// The displays a game is fitted one column short of, read as it starts:
	/// none unless the overlay and its edge line are both on.
	fn edge_on(&self) -> Vec<recoil::window_mode::Display> {
		if self.edge_line && self.overlay_config_dir.is_some() {
			launch::displays()
		} else {
			Vec::new()
		}
	}

	/// Hands the slot to a game about to start: an open replay holding it is
	/// let go to run on beside the game, as one started beside a game is.
	fn make_way_for_game(&mut self) {
		let Some(engine) = self.engine.take() else {
			return;
		};
		self.engine_run = None;
		tracing::info!(pid = ?engine.id(), "the replay goes on beside the game");
		self.set_engine(EngineStatus::Idle);
	}

	/// Starts pr-downloader on whatever the room needs and this machine lacks.
	///
	/// The child is not awaited here: progress is streamed to the front end as
	/// it arrives, and the content check runs again when it exits, so a room
	/// that was short a map becomes joinable without anyone asking twice.
	///
	/// `by_hand` is a person asking, which a remembered miss never holds back.
	async fn start_download(&mut self, by_hand: bool) -> Result<(), ClientError> {
		let Some((server, conn)) = self
			.room()
			.and_then(|room| self.link(&room).map(|conn| (room, conn)))
		else {
			return Err(ClientError::Refused("not in a room".into()));
		};
		let room = conn
			.session
			.state
			.my_battle
			.as_ref()
			.and_then(|my| conn.session.state.battles.get(&my.id))
			.ok_or_else(|| ClientError::Refused("not in a room".into()))?;
		let wanted = (
			room.engine_version.clone(),
			room.game_name.clone(),
			room.map_name.clone(),
		);
		let my = conn.session.state.my_battle.as_ref();
		let room_id = my.map_or(0, |my| my.id);
		// Only a mod that may run is fetched; one that asks is said.
		let (mutators, asking): (Vec<_>, Vec<_>) = my
			.map(lobby_core::MyBattle::mutators)
			.unwrap_or_default()
			.into_iter()
			.partition(|mutator| {
				matches!(
					self.standing_of(&server, room_id, mutator),
					Standing::Trusted { .. }
				)
			});
		for mutator in asking {
			self.batcher.push(Delta::Notice {
				level: lobby_ui::NoticeLevel::Warning,
				text: format!(
					"{} needs your OK in the Mods tab before it is fetched",
					mutator.name
				),
			});
		}
		self.fetch(wanted, mutators, Some(server), by_hand).await
	}

	/// Who `map` is asked of, or why nobody is.
	///
	/// A miss is remembered per search, so one that said no today drops out
	/// of the chain and the rest are still asked; only when every one of them
	/// has said no is the fetch held back. Asking by hand forgets them all,
	/// which is what Download is for.
	fn map_searches(
		&mut self,
		server: Option<&str>,
		map: &str,
		by_hand: bool,
	) -> Result<Vec<String>, String> {
		let asked = map_searches_for(
			&self.bar_maps,
			&self.map_searches,
			server,
			map,
			&self.bar.search,
		);
		if by_hand {
			// `count`, not `any`: every one is forgotten, and a short circuit
			// would leave the rest remembered.
			let forgot = asked
				.iter()
				.filter(|search| self.misses.forget(search, map))
				.count();
			if forgot > 0 {
				self.save_misses();
			}
			return Ok(asked);
		}
		let now = latency::unix_now();
		let fresh: Vec<String> = asked
			.into_iter()
			.filter(|search| !self.misses.holds(search, map, now))
			.collect();
		if fresh.is_empty() {
			return Err(format!(
				"{map} was not found earlier today, so it is not looked for again unasked; Download asks again"
			));
		}
		Ok(fresh)
	}

	fn save_misses(&self) {
		if let Some(dir) = self.state_dir.as_deref() {
			self.misses.save(&dir.join(misses::FILE));
		}
	}

	fn rapid_master(&self, server: Option<&str>) -> String {
		master_for(&self.rapid_masters, server, &self.bar.rapid_master)
	}

	/// The same, for the room with no server behind it.
	async fn start_skirmish_download(&mut self) -> Result<(), ClientError> {
		let room = self
			.skirmish
			.as_ref()
			.ok_or_else(|| ClientError::Refused("there is no skirmish room".into()))?;
		let wanted = (room.engine.clone(), room.game.clone(), room.map.clone());
		self.fetch(wanted, Vec::new(), None, true).await
	}

	/// Fetches whatever of an (engine, game, map) and the room's `mutators`
	/// this machine lacks, for a room on `server`: the game and the mutators
	/// through that server's rapid, then the lists; the map from whoever can
	/// have it.
	///
	/// One run at a time: pr-downloader rewrites rapid's repo index on every
	/// run, so two at once corrupt each other's view of it.
	async fn fetch(
		&mut self,
		(engine_version, game, map): (String, String, String),
		mutators: Vec<lobby_core::Mutator>,
		server: Option<String>,
		by_hand: bool,
	) -> Result<(), ClientError> {
		if self.downloading.is_some() {
			return Err(ClientError::Downloading);
		}
		let Some(dirs) = self.data_dirs() else {
			return Err(ClientError::Refused("no BAR data directory".into()));
		};
		let library = content::Library::new(crate::mods::with_builds(&dirs));
		let rapid_master = self.rapid_master(server.as_deref());
		let mut wants = Vec::new();
		// Why what is missing is not asked for.
		let mut refused = Vec::new();
		if !library.has_game(&game) {
			// A room that names no game yet -- a first run -- is asking for
			// BAR; its name is adopted once the download has given it one.
			let want = if game.is_empty() {
				recoil::BAR_GAME_TAG.to_owned()
			} else {
				game.clone()
			};
			if recoil::stale_copy(&want) && rapid_master != self.bar.rapid_master {
				refused.push(format!(
					"{want} is only fetched from BAR's rapid: {rapid_master} has an old copy of it with other contents"
				));
			} else {
				wants.push((recoil::Want::Game, want));
			}
		}
		wants.extend(
			mutators
				.iter()
				.filter(|mutator| announced_whole(mutator))
				.filter(|mutator| mutator_archive(&library, &engine_version, mutator).is_none())
				.map(|mutator| (recoil::Want::Mutator, mutator.name.clone())),
		);
		let mut map_searches = vec![self.bar.search.clone()];
		// No map named is no map to ask for; the picker fetches whichever is chosen.
		if !map.is_empty() && !library.has_map(&map) {
			match self.map_searches(server.as_deref(), &map, by_hand) {
				Ok(searches) => {
					map_searches = searches;
					wants.push((recoil::Want::Map, map.clone()));
				}
				Err(reason) => refused.push(reason),
			}
		}
		if wants.is_empty() {
			return Err(ClientError::Refused(if refused.is_empty() {
				"nothing is missing".into()
			} else {
				refused.join("; ")
			}));
		}
		// What can come still comes; the rest's refusals are said beside it.
		for reason in refused {
			self.batcher.push(Delta::Notice {
				level: lobby_ui::NoticeLevel::Warning,
				text: reason,
			});
		}

		let what = wants
			.iter()
			.map(|(_, name)| name.as_str())
			.collect::<Vec<_>>()
			.join(", ");
		let runs = crate::launch::plan_download(
			&dirs,
			&engine_version,
			wants,
			&rapid_master,
			&map_searches,
		)
		.map_err(ClientError::Refused)?;
		let their_rapid = Arc::clone(&self.their_rapid);
		let map_search = Arc::clone(&self.map_search);
		let from_host = Arc::clone(&self.from_host);
		let sources = Arc::clone(&self.game_sources);
		let room = Room {
			dirs: dirs.clone(),
			engine: engine_version.clone(),
			hash: server
				.as_deref()
				.and_then(|at| self.link(at))
				.and_then(|conn| conn.session.state.my_battle.as_ref())
				.and_then(|my| content::checksum::parse_room_hash(&my.game_hash)),
			mutators,
			bars_master: self.bar.rapid_master.clone(),
		};

		let (stop_tx, stop_rx) = oneshot::channel();
		self.downloading = Some(what.clone());
		self.download_stop = Some(stop_tx);
		self.download_stopping = false;
		self.batcher.push(Delta::Download(DownloadStatus::Running {
			what: what.clone(),
			current: 0,
			total: 0,
		}));

		let events = self.download_tx.clone();
		// Gathered before the runs move into the task, for the last resort:
		// who we are in this room, and what the host will know us by.
		let ask = server
			.as_deref()
			.and_then(|at| self.link(at))
			.map(|conn| Ask {
				server: server.clone(),
				map: map.clone(),
				me: conn.session.state.me.clone().unwrap_or_default(),
				script_password: conn
					.session
					.state
					.my_battle
					.as_ref()
					.map(|my| my.script_password.clone())
					.unwrap_or_default(),
			});
		tokio::spawn(async move {
			let fetchers = Fetchers {
				their_rapid,
				sources,
				map_search,
				from_host,
			};
			let work = fetch_runs(runs, room, fetchers, ask, events.clone());
			// The stop side owns a sender the runtime drops; either the work
			// finishing or that drop ends the wait. Letting the work go is
			// what stops the child — pr-downloader leaves a partial file
			// behind, which its own resume handles on the next attempt.
			let failure = tokio::select! {
				outcome = work => outcome.err(),
				_ = stop_rx => Some(String::new()),
			};
			let _ = events.send(DownloadEvent::Finished { what, failure }).await;
		});

		Ok(())
	}

	/// Sends a room request out to measure the machines it could land on.
	/// Only what the cache does not remember is probed, plus one address it
	/// does, so what is remembered is also checked now and then. The answer
	/// comes back through [`Runtime::on_probe`], so the actor keeps reducing
	/// the server's lines meanwhile.
	fn start_probe(&mut self, ips: Vec<Ipv4Addr>, wanted: Wanted) {
		let takes_room = wanted.takes_room();
		if takes_room && self.probing {
			let refused = ClientError::Refused("still looking for a room".into());
			match wanted {
				Wanted::Public { reply, .. } => {
					let _ = reply.send(Err(refused));
				}
				Wanted::Private { reply, .. } => {
					let _ = reply.send(Err(refused));
				}
				Wanted::Choices { .. } => unreachable!("a list takes no room"),
			}
			return;
		}
		let now = latency::unix_now();
		let due = self.cache.due(&ips, now, rand::random::<f64>());
		tracing::info!(
			probing = due.len(),
			remembered = self.cache.remembered(&ips, now),
			"host latency"
		);
		self.probing |= takes_room;
		let latency = Arc::clone(&self.latency);
		let events = self.probe_tx.clone();
		tokio::spawn(async move {
			let measured = latency::measure(latency, due, PROBE_TIMEOUT).await;
			let _ = events.send(Probe { measured, wanted }).await;
		});
	}

	/// The latencies still worth trusting.
	fn known_rtts(&self) -> lobby_core::Rtts {
		self.cache.known(latency::unix_now())
	}

	/// Picks the room, or the manager, now that the distances are known.
	/// The list is read again here: it may have moved while we measured.
	async fn on_probe(&mut self, probe: Probe) {
		if probe.wanted.takes_room() {
			self.probing = false;
		}
		for (ip, rtt) in &probe.measured {
			tracing::debug!(%ip, ?rtt, "host latency");
		}
		self.cache.record(probe.measured, latency::unix_now());
		if let Some(dir) = self.state_dir.as_deref() {
			self.cache.save(&dir.join(latency::FILE));
		}
		let rtts = self.known_rtts();
		let roll = rand::random::<f64>();
		match probe.wanted {
			Wanted::Public {
				server,
				cluster,
				reply,
			} => {
				let Some(conn) = self.link_mut(&server) else {
					let _ = reply.send(Err(ClientError::NotConnected));
					return;
				};
				let mut spares = conn.session.spare_rooms();
				if let Some(cluster) = &cluster {
					spares.retain(|room| room.cluster == *cluster);
				}
				let Some(id) = hosting::pick(
					&spares,
					&rtts,
					|cluster| conn.session.cluster_load(cluster),
					roll,
				) else {
					let on = cluster.map_or_else(String::new, |cluster| format!(" on {cluster}"));
					let _ = reply.send(Err(ClientError::Refused(format!(
						"no empty autohost{on} right now"
					))));
					return;
				};
				let script_password = format!("{}{}", rand::random::<u16>(), rand::random::<u16>());
				let effects = conn.session.host_public(id, script_password);
				let _ = reply.send(Ok(id));
				self.apply_effects(&server, effects).await;
			}
			Wanted::Private { server, reply } => {
				let Some(conn) = self.link_mut(&server) else {
					let _ = reply.send(Err(ClientError::NotConnected));
					return;
				};
				let Some(manager) = conn.session.pick_cluster_manager(&rtts, roll) else {
					let _ = reply.send(Err(ClientError::Refused(
						"no cluster manager online".into(),
					)));
					return;
				};
				let manager = manager.to_owned();
				match conn.session.request_private_host(&manager) {
					Ok(effects) => {
						let _ = reply.send(Ok(manager));
						self.apply_effects(&server, effects).await;
					}
					Err(err) => {
						let _ = reply.send(Err(ClientError::Refused(err.to_string())));
					}
				}
			}
			Wanted::Choices { server, reply } => {
				let Some(conn) = self.link(&server) else {
					let _ = reply.send(Err(ClientError::NotConnected));
					return;
				};
				let choices = hosting::choices(&conn.session.spare_rooms(), &rtts)
					.into_iter()
					.map(|(cluster, rtt)| HostChoice {
						cluster,
						rtt_ms: rtt.map(|rtt| rtt.as_millis().try_into().unwrap_or(u32::MAX)),
					})
					.collect();
				let _ = reply.send(Ok(choices));
			}
		}
	}

	/// Reports a download's progress, and re-checks content when it ends.
	async fn on_download(&mut self, event: DownloadEvent) {
		match event {
			DownloadEvent::Progress(progress) => {
				let Some(what) = self.downloading.clone() else {
					return;
				};
				self.batcher.push(Delta::Download(DownloadStatus::Running {
					what,
					current: progress.current,
					total: progress.total,
				}));
			}
			DownloadEvent::Missed { search, map } => {
				self.misses.remember(&search, &map, latency::unix_now());
				self.save_misses();
			}
			DownloadEvent::Sourced { game, from } => {
				tracing::info!(%game, %from, "game from outside rapid");
				self.batcher.push(Delta::Notice {
					level: lobby_ui::NoticeLevel::Info,
					text: format!("{game}: {from}"),
				});
			}
			DownloadEvent::Finished { what, failure } => {
				self.downloading = None;
				self.download_stop = None;
				let stopped = std::mem::take(&mut self.download_stopping);
				let status = if stopped {
					DownloadStatus::Idle
				} else if let Some(reason) = failure {
					tracing::warn!(%what, %reason, "download failed");
					self.batcher.push(Delta::Notice {
						level: lobby_ui::NoticeLevel::Warning,
						text: format!("downloading {what}: {reason}"),
					});
					DownloadStatus::Failed { what, reason }
				} else {
					DownloadStatus::Done { what }
				};
				let done = matches!(status, DownloadStatus::Done { .. });
				self.batcher.push(Delta::Download(status));
				// Whatever arrived changes the answer, so ask the disk again.
				self.look_again().await;
				// A failure is already said and a stop was somebody changing
				// their mind, so either ends the Watch without an error.
				if let Some((dirs, path, reply)) = self.replay_waiting.take() {
					let result = if done {
						self.launch_replay(dirs, path).await
					} else {
						Ok(())
					};
					let _ = reply.send(result);
				}
				if let Some(reply) = self.fetch_waiting.take() {
					let _ = reply.send(Ok(()));
				}
			}
		}
	}

	/// Asks the disk again for both rooms, because something arrived or
	/// somebody asked.
	///
	/// The room with no server behind it keeps its own answer, keyed on the
	/// same three names and cached for the same reason — and `refresh_content`
	/// returns at once when there is no connection, so without the second half
	/// an engine put in the folder by hand is found only by restarting the app.
	/// A room opened on a machine with nothing on it names nothing, so it is
	/// also given what has arrived since, and that is written down.
	async fn look_again(&mut self) {
		self.checked = None;
		self.refresh_content().await;
		let dirs = self.data_dirs();
		let adopted = match (self.skirmish.as_mut(), dirs) {
			(Some(room), Some(dirs)) => {
				let library = content::Library::new(dirs);
				room.adopt(&library.installed_engines(), &library.installed_games())
			}
			_ => false,
		};
		if adopted {
			self.remember_skirmish();
		}
		self.skirmish_checked = None;
		self.push_skirmish();
	}

	/// Re-checks the room's content when what it asks for changes, and tells
	/// the room whether we are synced. Nothing claims sync without a disk check.
	async fn refresh_content(&mut self) {
		if self.linked().is_empty() {
			self.checked = None;
			return;
		}
		let Some((server, conn)) = self
			.room()
			.and_then(|room| self.link(&room).map(|conn| (room, conn)))
		else {
			if self.checked.take().is_some() {
				self.set_synced(false).await;
			}
			return;
		};
		let my = conn.session.state.my_battle.as_ref();
		let room = my.and_then(|my| conn.session.state.battles.get(&my.id));
		let game_hash = my.and_then(|my| content::checksum::parse_room_hash(&my.game_hash));
		let Some(room) = room else {
			if self.checked.take().is_some() {
				self.set_synced(false).await;
			}
			return;
		};
		let key = (
			room.engine_version.clone(),
			room.game_name.clone(),
			room.map_name.clone(),
			my.map(lobby_core::MyBattle::mutators).unwrap_or_default(),
		);
		let room_id = my.map_or(0, |my| my.id);
		let map_hash = content::checksum::parse_room_hash(&room.map_hash);
		// The same content in another lobby is another lobby: what was
		// allowed in the first does not follow.
		let lobby = (server.clone(), room_id);
		if self.checked.as_ref() == Some(&key) && self.checked_lobby.as_ref() == Some(&lobby) {
			return;
		}
		let Some(dirs) = self.data_dirs() else {
			return;
		};
		let standings: Vec<Standing> = key
			.3
			.iter()
			.map(|mutator| self.standing_of(&server, room_id, mutator))
			.collect();
		// Mods still waiting on GitHub's word: asked now, once each, so that
		// their standing can settle.
		let to_ask: Vec<(String, lobby_core::GitPin, Option<String>)> = key
			.3
			.iter()
			.zip(&standings)
			.filter(|(_, standing)| matches!(standing, Standing::Checking))
			.filter_map(|(mutator, _)| {
				let pin = mutator.source.clone()?;
				let held = trust::key(mutator);
				(!self.reach_pending.contains(&held)).then_some((held, pin, mutator.track.clone()))
			})
			.collect();
		self.ask_github(to_ask);
		let library = content::Library::new(crate::mods::with_builds(&dirs));
		let available = library.check(&key.0, &key.1, &key.2);
		let mutators: Vec<(lobby_core::Mutator, bool, Standing)> = key
			.3
			.iter()
			.zip(&standings)
			.map(|(mutator, standing)| {
				let here = mutator_archive(&library, &key.0, mutator).is_some();
				(mutator.clone(), here, standing.clone())
			})
			.collect();
		let mutators_here = mutators.iter().all(|(_, here, _)| *here);
		let all_trusted = trust::all_trusted(&standings);
		let mutators_to_fetch = fetchable(&mutators);
		self.start_check(
			CheckKey {
				engine: key.0.clone(),
				game: (key.1.clone(), game_hash.filter(|_| available.game)),
				map: (key.2.clone(), map_hash.filter(|_| available.map)),
				mutators,
			},
			dirs,
		);
		let held = self.held.as_ref() == Some(&lobby);
		self.checked = Some(key.clone());
		self.checked_lobby = Some(lobby);
		let view = ContentView {
			engine: available.engine,
			game: available.game,
			map: available.map,
			held,
		};
		self.content_view = Some(view);
		self.batcher.push(Delta::Content(view));
		// A mutator missing is a game that cannot start: the engine stops at
		// an archive it cannot find. One that asks is a game that must not.
		self.content_ready = available.complete() && mutators_here && all_trusted;
		self.set_synced(self.content_ready).await;
		self.prove_sandbox();

		// Joining a room you have no map for is a request for the map: there is
		// nothing else to do in it. Only what pr-downloader can fetch, only
		// when nothing else is running, and only once per room — a name the
		// CDN does not carry would otherwise be retried by every content check
		// that a failed download itself provokes.
		let fetchable = !available.game || !available.map || mutators_to_fetch;
		if fetchable
			&& self.auto_download
			&& !held
			&& available.engine
			&& self.downloading.is_none()
			&& self.auto_fetched.as_ref() != Some(&key)
		{
			self.auto_fetched = Some(key);
			// A room that cannot fetch its own content is stuck until the
			// user does something, so they hear why.
			if let Err(error) = self.start_download(false).await {
				tracing::warn!(%error, "not fetching the room's content");
				self.batcher.push(Delta::Notice {
					level: lobby_ui::NoticeLevel::Warning,
					text: format!("not fetching the room's content: {error}"),
				});
			}
		}
	}

	/// Where one of the room's mods stands with the player, from the trust
	/// list, what was allowed in this lobby, and GitHub's word so far.
	fn standing_of(&self, server: &str, room: u32, mutator: &lobby_core::Mutator) -> Standing {
		standing_in(
			&self.trust,
			&self.allowed_once,
			&self.reaches,
			self.track_check.is_some(),
			server,
			room,
			mutator,
		)
	}

	/// Forgets GitHub's refusals, so they are asked about again: on leaving a
	/// lobby, on a new way to ask, and on a change of trust.
	fn forget_refusals(&mut self) {
		self.reaches
			.retain(|_, reach| !matches!(reach, Reach::Unknown(_)));
	}

	/// Asks GitHub, once per commit, whether each pinned mod is on its
	/// branch; the answer arrives as [`Next::Reached`]. With nobody to ask,
	/// nothing is asked, and the standing says so for as long as that lasts.
	fn ask_github(&mut self, to_ask: Vec<(String, lobby_core::GitPin, Option<String>)>) {
		for (key, pin, track) in to_ask {
			let Some(check) = &self.track_check else {
				continue;
			};
			self.reach_pending.insert(key.clone());
			let check = Arc::clone(check);
			let tx = self.reach_tx.clone();
			tokio::spawn(async move {
				let reach = check(pin, track).await;
				let _ = tx.send((key, reach)).await;
			});
		}
	}

	async fn on_reached(&mut self, key: String, reach: Reach) {
		self.reach_pending.remove(&key);
		self.reaches.insert(key, reach);
		self.checked = None;
		self.refresh_content().await;
		self.greet_mutator_host().await;
	}

	/// Tells a mutator host, once per room, that this lobby loads what it
	/// announces: the host tells everybody else what the room loads and where
	/// a lobby that loads it is, and holds the start while such a player is
	/// seated. Said to any host whose tags say it runs mutators, whatever it
	/// is called; the tags are the protocol, not a client name.
	async fn greet_mutator_host(&mut self) {
		let room = self.room();
		let greet = room.as_deref().and_then(|server| {
			let state = &self.link(server)?.session.state;
			let my = state.my_battle.as_ref()?;
			if !my.hosts_mutators() || my.greeted_host {
				return None;
			}
			// Not while any of its mods asks: a greeting says we load them.
			let standings: Vec<Standing> = my
				.mutators()
				.iter()
				.map(|mutator| self.standing_of(server, my.id, mutator))
				.collect();
			if !trust::all_trusted(&standings) {
				return None;
			}
			let founder = state.battles.get(&my.id)?.founder.clone();
			Some((server.to_owned(), founder))
		});
		let Some((server, founder)) = greet else {
			return;
		};
		if let Some(my) = self
			.link_mut(&server)
			.and_then(|conn| conn.session.state.my_battle.as_mut())
		{
			my.greeted_host = true;
		}
		// The consenting build's line first, then the old one: a host on
		// either version of the handshake hears one it knows.
		for line in [
			lobby_core::MUTATORS_SUPPORTED_V2,
			lobby_core::MUTATORS_SUPPORTED,
		] {
			let effects = self
				.link_mut(&server)
				.and_then(|conn| conn.session.say_private(&founder, line).ok())
				.unwrap_or_default();
			self.apply_effects(&server, effects).await;
		}
	}

	/// Holds the room's game and map, where they are here, to the hashes the
	/// room announced -- off the actor, since reading a game takes seconds;
	/// the answer comes back as [`Next::Checked`].
	fn start_check(&mut self, key: CheckKey, dirs: DataDirs) {
		let checking = |hash: Option<u32>| hash.map(|_| lobby_ui::CheckView::Checking);
		let view = lobby_ui::ContentCheckView {
			game: checking(key.game.1),
			map: checking(key.map.1),
			mutators: key
				.mutators
				.iter()
				.map(|(mutator, here, standing)| {
					let checking = (*here && mutator.checksum.is_some())
						.then_some(lobby_ui::CheckView::Checking);
					mutator_view(mutator, *here, None, checking, standing, Vec::new())
				})
				.collect(),
		};
		let nothing_to_hold = view.game.is_none()
			&& view.map.is_none()
			&& view.mutators.iter().all(|mutator| mutator.check.is_none());
		self.content_check = view.clone();
		self.batcher.push(Delta::ContentCheck(view));
		if nothing_to_hold {
			self.check_for = None;
			return;
		}
		self.check_for = Some(key.clone());
		let answer = self.check_tx.clone();
		tokio::task::spawn_blocking(move || {
			let view = check_content(dirs, &key);
			let _ = answer.blocking_send(Checked { key, view });
		});
	}

	/// A content check's answer. A game or map that is not the room's is one
	/// the game would desync on -- the engine only warns
	/// (`PreGame.cpp:636-646`) -- so the room hears we are not synced, which
	/// keeps its host from starting with us, as SpringLobby's hash check did.
	/// Held to BAR's own rooms on 2026-09-22: rapid games and maps matched.
	async fn on_checked(&mut self, checked: Checked) {
		if self.check_for.as_ref() != Some(&checked.key) {
			return;
		}
		let mut unsynced = false;
		let parts = [
			(&checked.key.game.0, &checked.view.game),
			(&checked.key.map.0, &checked.view.map),
		]
		.into_iter()
		.chain(
			checked
				.view
				.mutators
				.iter()
				.map(|mutator| (&mutator.name, &mutator.check)),
		);
		for (name, view) in parts {
			match view {
				Some(lobby_ui::CheckView::Differs { ours, room }) => {
					tracing::warn!(%name, ours, room, "not the room's files");
					unsynced = true;
					self.batcher.push(Delta::Notice {
						level: lobby_ui::NoticeLevel::Warning,
						text: format!(
							"{name} here is not the room's (checksum {ours}, the room's {room}); the room is told you are not synced"
						),
					});
				}
				Some(lobby_ui::CheckView::Unchecked { why }) => {
					tracing::info!(%name, %why, "not checked against the room");
				}
				_ => {}
			}
		}
		if unsynced {
			self.content_ready = false;
			self.set_synced(false).await;
		}
		self.content_check = checked.view.clone();
		self.batcher.push(Delta::ContentCheck(checked.view));
	}

	/// Tells every session whether the content is here. Only one in a room
	/// says so to its server; the others keep it for the room they join next.
	async fn set_synced(&mut self, synced: bool) {
		for server in self.linked() {
			if let Some(conn) = self.link_mut(&server) {
				let effects = conn.session.set_synced(synced);
				self.apply_effects(&server, effects).await;
			}
		}
	}

	/// Where BAR content is: the setting or our own directory to write, every
	/// other install on the machine to read -- unless the runtime is confined.
	fn data_dirs(&self) -> Option<DataDirs> {
		if let Some(dirs) = &self.confined_to {
			return Some(dirs.clone());
		}
		launch::data_dirs(self.data_dir.clone())
	}

	async fn run(mut self) {
		loop {
			let connected = self.servers.values().any(|server| server.link.is_some());
			let now = Instant::now();
			let retry = self
				.servers
				.values()
				.filter_map(|server| server.reconnect.until_due(now))
				.min();
			let end_overdue = self.ending.map(|(_, at)| at.saturating_duration_since(now));
			let next = tokio::select! {
				command = self.rx.recv() => match command {
					Some(asked) => Next::Command(asked),
					None => return,
				},
				(server, inbound) = recv_any(&mut self.servers, self.turn) => Next::Inbound(server, inbound),
				Some(opened) = self.opened_rx.recv() => Next::Opened(opened),
				code = wait_engine(&mut self.engine) => Next::EngineExited(code),
				Some(event) = self.download_rx.recv() => Next::Download(event),
				Some(probe) = self.probe_rx.recv() => Next::Probe(probe),
				Some(checked) = self.check_rx.recv() => Next::Checked(checked),
				Some((key, reach)) = self.reach_rx.recv() => Next::Reached(key, reach),
				() = sleep_until_due(retry) => Next::Reconnect,
				() = sleep_until_idle(&self.idle, connected) => Next::Idle,
				() = sleep_until_due(end_overdue) => Next::EndOverdue,
				() = sleep_until_paste_quiet(&self.paste) => Next::PasteQuiet,
			};
			match next {
				Next::Command(Asked {
					command: Command::Shutdown,
					..
				}) => {
					for server in self.linked() {
						self.disconnect(&server).await;
					}
					self.flush();
					return;
				}
				Next::Command(asked) => self.handle_asked(asked).await,
				Next::Opened(opened) => self.on_opened(opened).await,
				Next::Download(event) => self.on_download(event).await,
				Next::Probe(probe) => self.on_probe(probe).await,
				Next::Checked(checked) => self.on_checked(checked).await,
				Next::Reached(key, reach) => self.on_reached(key, reach).await,
				Next::Reconnect => self.try_reconnect().await,
				Next::Idle => self.on_idle().await,
				Next::EndOverdue => self.end_overdue(),
				Next::PasteQuiet => self.paste_quiet(),
				Next::Inbound(server, inbound) => {
					self.handle_inbound(&server, inbound).await;
					// A run at a time, then the next server gets its turn: a
					// login flood is thousands of lines, and another server's
					// room should not wait behind all of them.
					for _ in 0..DRAIN_MOST {
						let Some(more) = self.try_recv_inbound(&server) else {
							break;
						};
						self.handle_inbound(&server, more).await;
					}
					self.turn = self.turn.wrapping_add(1);
					self.refresh_content().await;
					self.greet_mutator_host().await;
				}
				Next::EngineExited(code) => {
					self.engine_exited(code).await;
					// A room entered or changed during the game had no test.
					self.prove_sandbox();
				}
			}
			self.flush();
		}
	}

	/// Runs what was asked. The player's first act in a room the app joined
	/// ends the hold on its files, and what is missing is fetched as in any.
	async fn handle_asked(&mut self, Asked { command, by_app }: Asked) {
		let held = self.held.as_ref();
		if by_app || !held.is_some_and(|room| command.acts_in(room)) {
			return self.handle_command(command, by_app).await;
		}
		self.held = None;
		// A Download that fails or is stopped is not begun again behind it.
		if matches!(command, Command::DownloadMissing { .. }) {
			self.auto_fetched = self.checked.clone();
		}
		self.handle_command(command, by_app).await;
		if !self.content_ready {
			self.checked = None;
			self.refresh_content().await;
		}
	}

	async fn handle_command(&mut self, command: Command, by_app: bool) {
		match command {
			Command::Subscribe(transport) => {
				self.ui = Some(transport);
				self.send_snapshot();
			}
			Command::Login {
				endpoint,
				request,
				reply,
			} => {
				// Logging in is the one activity that needs no window.
				self.idle.active(Instant::now());
				self.connect(endpoint, request, Purpose::Login(reply));
			}
			Command::Logout { server } => {
				// Asked for: stop trying to come back.
				let from = match server {
					Some(server) => vec![server],
					None => self.servers.keys().cloned().collect(),
				};
				for server in from {
					self.log_out(&server).await;
				}
			}
			Command::ForgetWay { host } => self.forget_way(&host),
			// Asked for, so it goes out now: the timer's wait is for a server
			// that dropped everyone at once, not for a person watching.
			Command::Reconnect {
				server,
				endpoint,
				reply,
			} => {
				let Some(slot) = self.servers.get_mut(&server) else {
					let _ = reply.send(Err(ClientError::NoCredentials));
					return;
				};
				let Some((kept, request)) = slot.credentials.clone() else {
					let _ = reply.send(Err(ClientError::NoCredentials));
					return;
				};
				let endpoint = endpoint.unwrap_or(kept);
				slot.reconnect.attempted(Instant::now());
				self.announce_retry(&server);
				tracing::info!(server, "reconnecting on request");
				self.connect(endpoint, request, Purpose::Login(reply));
			}
			Command::Snapshot(tx) => {
				let _ = tx.send(self.snapshot());
			}
			Command::LoggedIn { server, reply } => {
				let ready = self
					.link(&server)
					.is_some_and(|conn| conn.session.state.phase == Some(lobby_core::Phase::Ready));
				if ready {
					let _ = reply.send(());
				} else {
					self.awaiting_login.push((server, reply));
				}
			}
			Command::JoinBattle {
				server,
				id,
				password,
				reply,
			} => {
				// Already on the way there, as from a second click while the host
				// takes its time: the session sends nothing, and this is answered
				// with the first ask.
				let on_its_way = self
					.link(&server)
					.is_some_and(|conn| conn.session.joining() == Some(id));
				if on_its_way
					&& let Some((_, waiting)) =
						self.join_reply.as_mut().filter(|(on, _)| *on == server)
				{
					tracing::info!(server, id, "join: asked again");
					waiting.push(reply);
					return;
				}
				let Some(conn) = self.link_mut(&server) else {
					let _ = reply.send(Err(ClientError::NotConnected));
					return;
				};
				// Already there, as from a click on our own room in the list: the
				// session sends nothing, so nothing would come back to answer this.
				if conn
					.session
					.state
					.my_battle
					.as_ref()
					.is_some_and(|my| my.id == id)
				{
					let _ = reply.send(Ok(()));
					return;
				}
				let script_password = format!("{}{}", rand::random::<u16>(), rand::random::<u16>());
				let effects = conn
					.session
					.join_battle(id, password.as_deref(), script_password);
				if by_app {
					self.held = Some((server.clone(), id));
				}
				self.join_reply = Some((server.clone(), vec![reply]));
				self.join_asked = Some(Instant::now());
				tracing::info!(server, id, "join: asked");
				self.apply_effects(&server, effects).await;
			}
			Command::LeaveBattle => {
				let Some(server) = self.room() else {
					return;
				};
				let Some(conn) = self.link_mut(&server) else {
					return;
				};
				let effects = conn.session.leave_battle();
				self.commit(&server, effects).await;
			}
			Command::Launch { dirs, reply } => {
				let result = if self.linked().is_empty() {
					Err(ClientError::NotConnected)
				} else if !self.slot_free_for_game() {
					Err(ClientError::Engine("already running".into()))
				} else if self.game.is_some() {
					self.launch_engine(dirs).await
				} else {
					self.auto_launch = Some(dirs);
					Ok(())
				};
				let _ = reply.send(result);
			}
			Command::Say { text, reply } => {
				// Not `run_session`: a line past the cap is `TooLong`, its own
				// error, rather than a refusal.
				let burst = self.policy.paste.burst;
				let Some(server) = self.room_or_any() else {
					let _ = reply.send(Err(ClientError::NotConnected));
					return;
				};
				let said = match self.link_mut(&server) {
					Some(conn) => conn.session.say_battle(&text, burst),
					None => {
						let _ = reply.send(Err(ClientError::NotConnected));
						return;
					}
				};
				match said {
					Ok(effects) => {
						let _ = reply.send(Ok(()));
						if let Some(Effect::PasteQueued { lines, skipped }) = effects
							.iter()
							.find(|effect| matches!(effect, Effect::PasteQueued { .. }))
						{
							let weights = sends_in(&effects)
								.filter(|envelope| {
									envelope.line.starts_with("SAYBATTLE !")
										|| envelope.line.starts_with("SAYBATTLE $")
								})
								.map(|envelope| envelope.line.len() as u32)
								.collect();
							self.paste_started(*lines, weights, *skipped);
						}
						self.apply_effects(&server, effects).await;
					}
					Err(err) => {
						let _ = reply.send(Err(err.into()));
					}
				}
			}
			Command::SetOption { key, value, reply } => {
				self.run_room(reply, |_| {
					spring_protocol::battle::set_option(&key, &value)
						.map(|envelope| vec![Effect::Send(envelope)])
				})
				.await;
			}
			Command::JoinChannel {
				server,
				room,
				key,
				reply,
			} => {
				self.run_session(&server, reply, |session| {
					session.join_channel(&room, key.as_deref())
				})
				.await;
			}
			Command::LeaveChannel {
				server,
				room,
				reply,
			} => {
				self.run_session(&server, reply, |session| session.leave_channel(&room))
					.await;
			}
			Command::SayChannel {
				server,
				room,
				text,
				reply,
			} => {
				self.run_session(&server, reply, |session| session.say_channel(&room, &text))
					.await;
			}
			Command::SayPrivate {
				server,
				user,
				text,
				reply,
			} => {
				self.run_session(&server, reply, |session| session.say_private(&user, &text))
					.await;
			}
			Command::ListChannels { server, reply } => {
				self.run_session(&server, reply, |session| {
					Ok::<_, std::convert::Infallible>(session.list_channels())
				})
				.await;
			}
			Command::OpenSkirmish { room, reply } => {
				self.open_skirmish(*room);
				let _ = reply.send(Ok(()));
			}
			Command::CloseSkirmish { reply } => {
				self.close_skirmish();
				let _ = reply.send(Ok(()));
			}
			Command::Skirmish { act, reply } => {
				let result = self.skirmish_act(*act).await;
				let _ = reply.send(result);
			}
			Command::LaunchSkirmish { reply } => {
				let result = self.launch_skirmish().await;
				let _ = reply.send(result);
			}
			Command::LaunchHosted {
				dirs,
				engine_version,
				script,
				reply,
			} => {
				let result = self.launch_hosted(dirs, &engine_version, &script).await;
				let _ = reply.send(result);
			}
			Command::KeepAwake(on) => self.keep_awake = on,
			Command::SkirmishDownload { reply } => {
				let result = self.start_skirmish_download().await;
				let _ = reply.send(result);
			}
			Command::SkirmishRoom(reply) => {
				let _ = reply.send(self.skirmish.clone().map(Box::new));
			}
			Command::SkirmishPreset {
				preset,
				sections,
				reply,
			} => {
				let result = self.skirmish_preset(&preset, sections);
				let _ = reply.send(result);
			}
			Command::PlayReplay { dirs, path, reply } => {
				self.play_replay(dirs, path, reply).await;
			}
			Command::FetchForReplay { dirs, path, reply } => {
				match self.fetch_for_replay(&dirs, &path).await {
					Ok(true) => self.fetch_waiting = Some(reply),
					fetched => {
						let _ = reply.send(fetched.map(drop));
					}
				}
			}
			Command::DownloadMissing { reply } => {
				let result = self.start_download(true).await;
				let _ = reply.send(result);
			}
			Command::CancelPaste { reply } => {
				let answer = self.cancel_paste().await;
				let _ = reply.send(answer);
			}
			Command::StopDownload { reply } => {
				let stopped = self.download_stop.take().is_some();
				self.download_stopping = stopped;
				let answer = if stopped {
					Ok(())
				} else {
					Err(ClientError::Refused("nothing is downloading".into()))
				};
				let _ = reply.send(answer);
			}
			Command::RequestGameStatus {
				server,
				founder,
				reply,
			} => {
				self.run_session(&server, reply, |session| {
					session.request_game_status(&founder)
				})
				.await;
			}
			Command::EnginePid { reply } => {
				let _ = reply.send(Ok(self.engine.as_ref().and_then(Engine::id)));
			}
			Command::StopEngine { reply } => {
				// The child is left in place: the exit is noticed by the same
				// `wait_engine` arm that handles a game closing itself, so
				// there is one path to "the game ended" rather than two.
				let running = self.stop_engine();
				let _ = reply.send(Ok(running));
			}
			Command::SetAutoLaunch { always, reply } => {
				self.auto_launch_always = always;
				let _ = reply.send(Ok(()));
			}
			Command::PreferSide { side, reply } => {
				self.preferred_side = side;
				for link in self
					.servers
					.values_mut()
					.filter_map(|slot| slot.link.as_mut())
				{
					link.session.prefer_side(side);
				}
				let _ = reply.send(Ok(()));
			}
			Command::SetAutoDownload { on, reply } => {
				let turned_on = on && !self.auto_download;
				self.auto_download = on;
				let _ = reply.send(Ok(()));
				// Switched on with a room already joined: fetch now, not on
				// the next room.
				if turned_on {
					self.checked = None;
					self.refresh_content().await;
				}
			}
			Command::SetModTrust { trust, reply } => {
				// Every settings save pushes the trust; the same trust again
				// is not a reason to read the game archives again.
				if trust == self.trust {
					let _ = reply.send(Ok(()));
					return;
				}
				self.trust = trust;
				let _ = reply.send(Ok(()));
				self.forget_refusals();
				self.checked = None;
				self.refresh_content().await;
				self.greet_mutator_host().await;
			}
			Command::AllowModsOnce {
				room,
				keys,
				sandboxed,
				reply,
			} => {
				let lobby = self.room().and_then(|server| {
					let id = self.link(&server)?.session.state.my_battle.as_ref()?.id;
					Some((server, id))
				});
				let Some((server, id)) = lobby else {
					let _ = reply.send(Err(ClientError::Refused("not in a lobby".into())));
					return;
				};
				// Given for the lobby the card was shown in; a click that lands
				// after a hop applies to nothing.
				if id != room {
					let _ = reply.send(Err(ClientError::Refused(
						"that lobby is not the one you are in".into(),
					)));
					return;
				}
				for key in keys {
					self.allowed_once
						.insert((server.clone(), room, key), sandboxed);
				}
				let _ = reply.send(Ok(()));
				self.checked = None;
				self.refresh_content().await;
				self.greet_mutator_host().await;
			}
			Command::ModSettings { reply } => {
				let _ = reply.send(Ok(self.mod_settings()));
			}
			Command::FoldInModSettings { id, kinds, reply } => {
				let folded = self.capture_named(&id).and_then(|(capture, dirs)| {
					crate::modsettings::fold_in(&capture, &dirs.write, &kinds).map_err(|err| {
						ClientError::Refused(format!(
							"the mods' settings were not folded in: {err}"
						))
					})
				});
				let _ = reply.send(folded.map(|_| self.mod_settings()));
			}
			Command::DiscardModSettings { id, reply } => {
				let discarded = self.capture_named(&id).and_then(|(capture, _)| {
					crate::modsettings::discard(&capture).map_err(|err| {
						ClientError::Refused(format!(
							"the mods' settings were not discarded: {err}"
						))
					})
				});
				let _ = reply.send(discarded.map(|_| self.mod_settings()));
			}
			Command::SetTrackCheck(check) => {
				self.track_check = Some(check);
				self.forget_refusals();
				self.checked = None;
				self.refresh_content().await;
			}
			Command::SetIdleTimeout { timeout, reply } => {
				self.idle.set_timeout(timeout);
				let _ = reply.send(Ok(()));
			}
			Command::Activity => self.idle.active(Instant::now()),
			Command::SetAway { away, reply } => {
				self.run_everywhere(reply, |session| session.set_away(away))
					.await;
			}
			Command::Ring { user, reply } => {
				self.run_room(reply, |session| {
					Ok::<_, std::convert::Infallible>(session.ring(&user))
				})
				.await;
			}
			Command::AddBot {
				name,
				ai,
				team,
				ally_team,
				colour,
				options,
				reply,
			} => {
				self.run_room(reply, |session| {
					session.add_bot(&name, &ai, team, ally_team, colour, options)
				})
				.await;
			}
			Command::SetBotOption {
				name,
				key,
				value,
				reply,
			} => {
				self.run_room(reply, |session| session.set_bot_option(&name, &key, &value))
					.await;
			}
			Command::UpdateBot {
				name,
				team,
				ally_team,
				handicap,
				colour,
				reply,
			} => {
				self.run_room(reply, |session| {
					Ok::<_, std::convert::Infallible>(
						session.update_bot(&name, team, ally_team, handicap, colour),
					)
				})
				.await;
			}
			Command::RemoveBot { name, reply } => {
				self.run_room(reply, |session| {
					Ok::<_, std::convert::Infallible>(session.remove_bot(&name))
				})
				.await;
			}
			Command::FriendAction {
				server,
				action,
				user,
				reply,
			} => {
				self.run_session(&server, reply, |session| {
					Ok::<_, std::convert::Infallible>(session.friend_action(action, &user))
				})
				.await;
			}
			Command::PartyAction {
				server,
				action,
				target,
				reply,
			} => {
				self.run_session(&server, reply, |session| {
					session.party_action(action, &target)
				})
				.await;
			}
			Command::SetReady { ready, reply } => {
				self.run_room(reply, |session| session.set_ready(ready))
					.await;
			}
			Command::SetSide { side, reply } => {
				self.run_room(reply, |session| session.set_side(side)).await;
			}
			Command::TakeSeat {
				team,
				ally_team,
				ready,
				reply,
			} => {
				self.run_room(reply, |session| session.take_seat(team, ally_team, ready))
					.await;
			}
			Command::SetOverlayConfigDir(dir) => self.overlay_config_dir = dir,
			Command::SetEdgeLine(on) => self.edge_line = on,
			Command::SetMenuArchive(menu) => self.menu_archive = menu,
			Command::SetLaunchFiles(files) => self.launch_files = files,
			Command::SetSkirmishPath(path) => self.skirmish_path = path,
			Command::SetRapidMasters(masters) => self.rapid_masters = masters,
			Command::SetMapSearches(searches) => self.map_searches = searches,
			Command::SetBarMaps(names) => self.bar_maps = names,
			Command::SetBarContent(bar) => self.bar = bar,
			Command::SetTheirRapid(theirs) => self.their_rapid = theirs,
			Command::SetMapSearch(search) => self.map_search = search,
			Command::SetFromHost(from_host) => self.from_host = from_host,
			Command::SetGameSources(sources) => self.game_sources = sources,
			Command::SetBarCheck(check) => self.bar_check = check,
			Command::SetLaunchHold(hold) => self.launch_hold = hold,
			Command::SetDataDir(data_dir) => {
				// Told on every save of the settings, of which most change
				// something else: the scan below is too slow to repeat for
				// a battle-list filter being clicked.
				if data_dir == self.data_dir {
					return;
				}
				self.data_dir = data_dir;
				// A game left running from this directory's engines is ours.
				self.adopt_engine();
				// Re-check against the new directory.
				self.checked = None;
				self.refresh_content().await;
			}
			Command::AdoptEngine => self.adopt_engine(),
			Command::SetOnAdopt(on_adopt) => self.on_adopt = Some(on_adopt),
			Command::SetAskToEnd(ask_to_end) => self.ask_to_end = ask_to_end,
			Command::RecheckContent => self.look_again().await,
			Command::ReleaseSeat => {
				let Some(server) = self.room() else {
					return;
				};
				let Some(conn) = self.link_mut(&server) else {
					return;
				};
				let effects = conn.session.release_seat();
				self.apply_effects(&server, effects).await;
			}
			Command::HostPublic {
				server,
				cluster,
				reply,
			} => {
				let Some(conn) = self.link(&server) else {
					let _ = reply.send(Err(ClientError::NotConnected));
					return;
				};
				let ips = conn.session.spare_machines();
				self.start_probe(
					ips,
					Wanted::Public {
						server,
						cluster,
						reply,
					},
				);
			}
			Command::HostChoices { server, reply } => {
				let Some(conn) = self.link(&server) else {
					let _ = reply.send(Err(ClientError::NotConnected));
					return;
				};
				let ips = conn.session.spare_machines();
				self.start_probe(ips, Wanted::Choices { server, reply });
			}
			Command::RequestPrivateHost { server, reply } => {
				let Some(conn) = self.link(&server) else {
					let _ = reply.send(Err(ClientError::NotConnected));
					return;
				};
				let ips = conn.session.spare_machines();
				self.start_probe(ips, Wanted::Private { server, reply });
			}
			Command::Register {
				endpoint,
				request,
				email,
				password,
				reply,
			} => self.connect(
				endpoint,
				request,
				Purpose::Register {
					email,
					password,
					reply,
				},
			),
			Command::ConfirmAgreement {
				server,
				code,
				reply,
			} => {
				// Not `run_session`: that answers as soon as the line is
				// queued, which for a code would report a wrong one as a
				// success. The server's reply is the answer — `ACCEPTED` when
				// the code was right (teiserver runs the whole login on it),
				// `DENIED Incorrect code` when it was not — so this waits
				// where a login waits.
				let Some(slot) = self.servers.get_mut(&server) else {
					let _ = reply.send(Err(ClientError::NotConnected));
					return;
				};
				let Some(conn) = slot.link.as_mut() else {
					let _ = reply.send(Err(ClientError::NotConnected));
					return;
				};
				let effects = conn.session.confirm_agreement(&code);
				slot.login_reply = Some(reply);
				self.apply_effects(&server, effects).await;
			}
			Command::Shutdown => unreachable!("handled by the run loop"),
		}
	}

	fn forget_way(&mut self, host: &str) {
		self.ways.forget(host);
		self.ways_changed();
	}

	fn ways_changed(&mut self) {
		if let Some(dir) = self.state_dir.as_deref() {
			self.ways.save(&dir.join(ways::FILE));
		}
		self.batcher.push(Delta::Ways(self.ways_view()));
	}

	/// Each remembered way as it reads: "STLS on 8200, 46 ms".
	fn ways_view(&self) -> BTreeMap<String, String> {
		self.ways
			.iter()
			.map(|(host, way)| (host.clone(), way.to_string()))
			.collect()
	}

	async fn handle_inbound(&mut self, server: &str, inbound: Inbound) {
		match inbound {
			Inbound::Message(event) => {
				let Some(conn) = self
					.servers
					.get_mut(server)
					.and_then(|slot| slot.link.as_mut())
				else {
					return;
				};
				let effects = conn.session.handle(event.clone());
				let deltas = self
					.projector
					.project(&event, &effects, &conn.session.state);
				for delta in deltas {
					self.batcher.push_for(server, delta);
				}
				if matches!(event, spring_protocol::ServerEvent::RequestBattleStatus) {
					self.note_room_state_complete();
				}
				self.apply_effects(server, effects).await;
			}
			Inbound::Policy(event) => match event {
				PolicyEvent::Delayed {
					area,
					pending,
					wait,
				} => {
					tracing::debug!(server, ?area, pending, ?wait, "throttled");
					if area == Area::BattleStatus {
						let until = unix_ms_after(wait);
						let effects: Vec<Effect> = self
							.link_mut(server)
							.and_then(|conn| conn.session.status_held(until))
							.into_iter()
							.collect();
						self.commit(server, effects).await;
					}
				}
				PolicyEvent::Sent { area, lines, .. } => {
					self.paste_sent(area, lines);
					if area == Area::BattleStatus {
						let effects: Vec<Effect> = self
							.link_mut(server)
							.and_then(|conn| conn.session.status_sent())
							.into_iter()
							.collect();
						self.commit(server, effects).await;
					}
				}
				// The status it replaced never leaves, so no answer to it comes.
				PolicyEvent::Coalesced {
					area: Area::BattleStatus,
					..
				} => {
					tracing::info!(server, "policy: a status replaced one still waiting");
					if let Some(conn) = self.link_mut(server) {
						conn.session.status_replaced();
					}
				}
				other => tracing::info!(server, ?other, "policy"),
			},
			Inbound::Closed { reason } => self.connection_lost(server, reason),
		}
	}

	/// Runs one session call and applies whatever it produced. The session's
	/// own error type only ever needs to reach the caller as text.
	async fn run_session<E: std::fmt::Display>(
		&mut self,
		server: &str,
		reply: Reply<()>,
		call: impl FnOnce(&mut lobby_core::Session) -> Result<Vec<Effect>, E>,
	) {
		let Some(conn) = self.link_mut(server) else {
			let _ = reply.send(Err(ClientError::NotConnected));
			return;
		};
		match call(&mut conn.session) {
			Ok(effects) => {
				let _ = reply.send(Ok(()));
				// A command changes what the view shows as surely as a line from
				// the server does: a ready given for later sends nothing, so no
				// echo would ever carry it.
				self.commit(server, effects).await;
			}
			Err(err) => {
				let _ = reply.send(Err(ClientError::Refused(err.to_string())));
			}
		}
	}

	/// A room's command, to the room's server — or, with no room, to one whose
	/// session will say there is none.
	async fn run_room<E: std::fmt::Display>(
		&mut self,
		reply: Reply<()>,
		call: impl FnOnce(&mut lobby_core::Session) -> Result<Vec<Effect>, E>,
	) {
		match self.room_or_any() {
			Some(server) => self.run_session(&server, reply, call).await,
			None => {
				let _ = reply.send(Err(ClientError::NotConnected));
			}
		}
	}

	/// One call on every server there is a link to — away, the friend list —
	/// answered once: done if any server took it.
	async fn run_everywhere(
		&mut self,
		reply: Reply<()>,
		call: impl Fn(&mut lobby_core::Session) -> Vec<Effect>,
	) {
		let linked = self.linked();
		let _ = reply.send(if linked.is_empty() {
			Err(ClientError::NotConnected)
		} else {
			Ok(())
		});
		for server in linked {
			if let Some(conn) = self.link_mut(&server) {
				let effects = call(&mut conn.session);
				self.apply_effects(&server, effects).await;
			}
		}
	}

	/// What a session call produced outside a server line: shown first, then
	/// acted on. `apply_effects` leaves what the projector handles to it, so
	/// effects that skip this reach the runtime but never the view.
	async fn commit(&mut self, server: &str, effects: Vec<Effect>) {
		self.project_effects(server, &effects);
		self.apply_effects(server, effects).await;
	}

	/// Applies what `server`'s session produced.
	async fn apply_effects(&mut self, server: &str, effects: Vec<Effect>) {
		// A queue, not a loop over the argument: joining the private room we
		// asked for produces effects of its own.
		let mut queue: std::collections::VecDeque<Effect> = effects.into();
		while let Some(effect) = queue.pop_front() {
			match effect {
				// The room a cluster manager made for us; joining it is the
				// whole point of having asked.
				Effect::PrivateHostReady { id, password } => {
					let Some(conn) = self.link_mut(server) else {
						continue;
					};
					let script_password =
						format!("{}{}", rand::random::<u16>(), rand::random::<u16>());
					let effects = conn
						.session
						.join_battle(id, Some(&password), script_password);
					queue.extend(effects);
				}
				Effect::PrivateHostOffered { manager, password } => {
					self.batcher.push_for(
						server,
						Delta::Notice {
							level: lobby_ui::NoticeLevel::Info,
							text: format!("{manager} is starting a room; password {password}"),
						},
					);
				}
				Effect::Hosting { founder, alone } => {
					let rtt = self
						.link(server)
						.and_then(|conn| {
							conn.session
								.state
								.battles
								.values()
								.find(|b| b.founder == founder)
						})
						.and_then(|battle| battle.ip.parse().ok())
						.and_then(|ip| self.known_rtts().get(&ip).copied())
						.map_or(String::new(), |rtt| format!(" ({} ms)", rtt.as_millis()));
					let (level, text) = if alone {
						(
							lobby_ui::NoticeLevel::Info,
							format!("joined {founder}{rtt}; you boss it"),
						)
					} else {
						(
							lobby_ui::NoticeLevel::Warning,
							format!(
								"{founder} was not empty by the time we got in; nobody was bossed"
							),
						)
					};
					self.batcher.push_for(server, Delta::Notice { level, text });
				}
				Effect::Send(envelope) => {
					if let Err(err) = self.send_line(server, envelope).await {
						self.connection_lost(server, err.to_string());
						return;
					}
				}
				Effect::Ready => {
					if let Some(slot) = self.servers.get_mut(server) {
						slot.reconnect.stop();
					}
					self.reply_login(server, Ok(()));
					// The snapshot carries `retry_in: None` for the corner.
					self.send_session(server);
					let landed = self.awaiting_login.extract_if(.., |(on, _)| on == server);
					for (_, waiting) in landed {
						let _ = waiting.send(());
					}
					// The friend listings come only when asked for: once here,
					// after the login flood, and after that only when the server
					// says one moved.
					// Without this a filter that depends on it would quietly
					// match nobody.
					if let Some(conn) = self.link_mut(server) {
						let effects = conn.session.refresh_friends();
						queue.extend(effects);
					}
				}
				Effect::LoginDenied { reason } => {
					let refusal = if links::flooded(&reason) {
						ClientError::Refused(reason)
					} else {
						ClientError::LoginDenied(reason)
					};
					self.refuse(server, refusal).await
				}
				Effect::AgreementRequired { text } => {
					// Not a refusal, and never a reason to hang up: this is
					// the one connection the emailed code can be sent on.
					let slot = self.servers.entry(server.to_owned()).or_default();
					if let Some(reply) = slot.register_reply.take() {
						// Registering, so the form is already asking for the
						// code and a notice would only repeat the screen. The
						// agreement itself goes back as the answer, because
						// entering the code is what accepts it.
						let _ = reply.send(Ok(text));
					} else {
						// An older account that never confirmed. Nothing is
						// waiting on an agreement, so this has to be said.
						let login_reply = slot.login_reply.take();
						self.batcher.push_for(
                            server,
                            Delta::Notice {
                                level: lobby_ui::NoticeLevel::Warning,
                                text: "this account must confirm the emailed code before it can log in"
                                    .into(),
                            },
                        );
						if let Some(reply) = login_reply {
							let _ = reply.send(Err(ClientError::Unverified(text)));
						}
					}
				}
				Effect::Registered => {
					// The account exists but is unverified, and only a login
					// binds the emailed code to a connection: the agreement
					// that login is answered with is what the caller waits
					// for. It goes out on a connection of its own. uberserver
					// has put this one in its agreement state, where `LOGIN`
					// is refused (`Insufficient rights`) and `CONFIRMAGREEMENT`
					// has no account to confirm; teiserver answers an
					// unverified login with the agreement on any connection
					// (`spring_in.ex:292`).
					let slot = self.servers.entry(server.to_owned()).or_default();
					let reply = slot.register_reply.take();
					let credentials = slot.credentials.clone();
					self.disconnect(server).await;
					if let (Some(reply), Some((endpoint, request))) = (reply, credentials) {
						self.connect(endpoint, request, Purpose::Agreement(reply));
					}
					return;
				}
				Effect::RegistrationDenied { reason } => {
					let slot = self.servers.entry(server.to_owned()).or_default();
					if let Some(reply) = slot.register_reply.take() {
						let refused = if spring_protocol::login::name_taken(&reason) {
							ClientError::NameTaken(reason)
						} else {
							ClientError::Refused(reason)
						};
						let _ = reply.send(Err(refused));
					}
					// No account was made, so there is nothing to come back to.
					slot.credentials = None;
					self.disconnect(server).await;
				}
				Effect::Redirect { host, port } => {
					self.refuse(
						server,
						ClientError::Refused(format!(
							"server redirects to {host}:{}",
							port.map_or("?".into(), |p| p.to_string())
						)),
					)
					.await
				}
				Effect::Disconnected { reason, flood } => {
					if flood && let Some(conn) = self.link(server) {
						let wait = Duration::from_secs_f64(self.policy.login.after_flood_secs);
						let _ = conn
							.transport
							.trip(Area::Login, Instant::now() + wait)
							.await;
					}
					self.refuse(
						server,
						ClientError::Refused(format!("disconnected: {reason}")),
					)
					.await;
				}
				Effect::Joined { .. } => {
					self.leave_rooms_except(server).await;
					self.reply_join(server, Ok(()));
				}
				Effect::JoinFailed { reason } => self.reply_join(server, Err(reason)),
				Effect::LeftBattle { .. } => {
					self.leave_paste(server).await;
					self.game = None;
					// A launch asked for in that lobby is not asked for in the next.
					self.auto_launch = None;
					self.forget_refusals();
				}
				Effect::PlayingWith { names } => {
					if let Some(game) = self.game.as_mut() {
						game.view.playing_with = Some(names);
						self.batcher
							.push_for(server, Delta::GameRunning(Some(game.view.clone())));
					}
				}
				Effect::Vacated { seats } => {
					if let Some(game) = self.game.as_mut() {
						game.view.vacated = seats.into_iter().map(Into::into).collect();
						self.batcher
							.push_for(server, Delta::GameRunning(Some(game.view.clone())));
					}
				}
				Effect::GameStopped => {
					if self.game.take().is_some() {
						self.batcher.push_for(
							server,
							Delta::Alert {
								kind: lobby_ui::AlertKind::GameEnded,
								text: "your room's game has finished".into(),
							},
						);
					}
				}
				Effect::GameRunning {
					id,
					ip,
					port,
					script_password,
					just_started,
				} => {
					// Raised once here rather than in the projector: the
					// effect fires whenever the host's status changes, and
					// `self.game` already tracks whether it is news. Walking
					// into a game already under way is not news of a start.
					if just_started && self.game.is_none() {
						self.batcher.push_for(
							server,
							Delta::Alert {
								kind: lobby_ui::AlertKind::GameStarting,
								text: "your room's game has started".into(),
							},
						);
					}
					self.game = Some(Game {
						view: GameRunningView {
							id,
							ip,
							port,
							added: just_started,
							playing_with: None,
							vacated: vec![],
						},
						script_password,
					});
					// Either somebody asked to launch before the game existed,
					// or a game started around us and the setting says that is
					// reason enough.
					//
					// `just_started` is the whole distinction: joining a room
					// whose game is already under way reports the same running
					// game, and launching on that would drop anyone who
					// wandered in to look straight into a match they had not
					// asked to watch. Chobby draws the same line — it offers
					// to watch, and starts on its own only when the game does.
					// Never without the content either: that only produces an
					// engine that quits with a sync error.
					// Nor where the engine may not join a hosted game at all:
					// the launch would be refused, and refusing it once per
					// game start is a notice nobody asked for.
					let may_join = self
						.game
						.as_ref()
						.is_some_and(|game| recoil::may_join_hosted_game_at(&game.view.ip));
					// Nor, while a launch is held, for a game we only watch. One
					// we play in starts all the same: the others count on us.
					let held = !self.seated_on(server) && (self.launch_hold)();
					let wanted = self.auto_launch.take().or_else(|| {
						(just_started
							&& self.auto_launch_always
							&& self.content_ready
							&& self.slot_free_for_game()
							&& may_join
							&& !held)
							.then(|| self.data_dirs())
							.flatten()
					});
					if let Some(dirs) = wanted
						&& let Err(err) = self.launch_engine(dirs).await
						&& !matches!(err, ClientError::SandboxRefused { .. })
					{
						// A refusal -- the lobby's mods asking -- is not a fault
						// of ours; a failure to start is.
						let level = if matches!(err, ClientError::Refused(_)) {
							lobby_ui::NoticeLevel::Warning
						} else {
							lobby_ui::NoticeLevel::Error
						};
						self.batcher.push(Delta::Notice {
							level,
							text: err.to_string(),
						});
					}
				}
				Effect::BattleChat {
					ref from,
					ref text,
					announcement: true,
				} if self.paste.is_some() => self.paste_answered(from, text),
				// Projected into deltas; the runtime itself has nothing to do.
				// Everything the projector turns into a delta on its own.
				Effect::LoggedIn { .. }
				| Effect::GameInProgress { .. }
				| Effect::Notice(_)
				| Effect::PasteQueued { .. }
				| Effect::BattleChat { .. }
				| Effect::PrivateChat { .. }
				| Effect::WelcomeLine { .. }
				| Effect::ChannelChat { .. }
				| Effect::ChannelJoined { .. }
				| Effect::ChannelJoinFailed { .. }
				| Effect::ChannelLeft { .. }
				| Effect::ChannelChanged { .. }
				| Effect::ChannelsListed
				| Effect::FriendsChanged
				| Effect::PartyChanged
				| Effect::PartyRefused { .. }
				| Effect::BossChanged
				| Effect::RoomChanged
				| Effect::BotChanged { .. }
				| Effect::ServerSaid { .. }
				| Effect::Motd { .. }
				| Effect::Rung { .. }
				| Effect::ModOptionsChanged { .. }
				| Effect::VoteChanged => {}
			}
		}
	}

	fn project_effects(&mut self, server: &str, effects: &[Effect]) {
		let Some(conn) = self.servers.get(server).and_then(|slot| slot.link.as_ref()) else {
			return;
		};
		let mut deltas = Vec::new();
		self.projector
			.project_effects(effects, &conn.session.state, &mut deltas);
		for delta in deltas {
			self.batcher.push_for(server, delta);
		}
	}

	async fn send_line(&mut self, server: &str, envelope: Envelope) -> Result<(), ClientError> {
		let Some(conn) = self.link(server) else {
			return Err(ClientError::NotConnected);
		};
		conn.transport.send(envelope).await?;
		Ok(())
	}

	/// The window has gone untouched for the limit. A running game is not
	/// idleness, whatever the window says — its player is looking at the
	/// game — so that only pushes the limit out by another period.
	async fn on_idle(&mut self) {
		let now = Instant::now();
		if self.game.is_some() || self.engine.is_some() || self.keep_awake {
			self.idle.active(now);
			return;
		}
		self.idle_disconnect().await;
	}

	async fn launch_engine(&mut self, dirs: DataDirs) -> Result<(), ClientError> {
		if !self.slot_free_for_game() {
			return Err(ClientError::Engine("already running".into()));
		}
		let Some(server) = self.room() else {
			return Err(ClientError::NotConnected);
		};
		// Which game it is decides where it runs; asked before the lobby's
		// state is borrowed, since the answer may take a request.
		let game_name = self
			.servers
			.get(&server)
			.and_then(|slot| slot.link.as_ref())
			.zip(self.game.as_ref())
			.and_then(|(conn, game)| conn.session.state.battles.get(&game.view.id))
			.map(|room| room.game_name.clone())
			.unwrap_or_default();
		let game_is = crate::games::game_is(&self.bar_check, &game_name, &dirs).await;
		let (engine_version, url, how, set, in_game) = {
			let Some(conn) = self
				.servers
				.get_mut(&server)
				.and_then(|slot| slot.link.as_mut())
			else {
				return Err(ClientError::NotConnected);
			};
			let Some(game) = self.game.as_ref() else {
				return Err(ClientError::Engine("no game is running".into()));
			};
			let state = &conn.session.state;
			let me = state.me.clone().unwrap_or_default();
			// A mod that asks is a game that must not start, whatever is on
			// disk. Decided from the lobby as it is now, not from standings
			// worked out before whatever the host sent last: a swap and a
			// start can arrive in one breath.
			let my = state.my_battle.as_ref();
			let room_id = my.map_or(0, |my| my.id);
			let mutators = my.map(lobby_core::MyBattle::mutators).unwrap_or_default();
			let standings: Vec<Standing> = mutators
				.iter()
				.map(|mutator| {
					standing_in(
						&self.trust,
						&self.allowed_once,
						&self.reaches,
						self.track_check.is_some(),
						&server,
						room_id,
						mutator,
					)
				})
				.collect();
			if !trust::all_trusted(&standings) {
				return Err(ClientError::Refused(
					"the lobby's mods need your OK in the Mods tab".into(),
				));
			}
			let room = state
				.battles
				.get(&game.view.id)
				.ok_or_else(|| ClientError::Engine("the room is gone".into()))?;
			// Better a message naming what is missing than an engine that
			// starts and cannot join -- or one that stops at a mutator it
			// cannot find.
			let library = content::Library::new(crate::mods::with_builds(&dirs));
			let available = library.check(&room.engine_version, &room.game_name, &room.map_name);
			let mut missing: Vec<String> =
				available.missing().into_iter().map(str::to_owned).collect();
			missing.extend(
				state
					.my_battle
					.iter()
					.flat_map(lobby_core::MyBattle::mutators)
					.filter(|mutator| {
						mutator_archive(&library, &room.engine_version, mutator).is_none()
					})
					.map(|mutator| {
						let named = mutator
							.source
							.as_ref()
							.map_or(&mutator.name, |pin| &pin.repo);
						format!("the mod {named}")
					}),
			);
			if !missing.is_empty() {
				return Err(ClientError::Engine(format!(
					"this room needs content you do not have: {}",
					missing.join(", ")
				)));
			}
			let engine_version = room.engine_version.clone();
			let url = recoil::spring_url(&me, &game.script_password, &game.view.ip, game.view.port);
			let modded = !mutators.is_empty();
			// What an engine trusted with every mod may resolve: those mods'
			// builds and nothing else.
			let builds: Vec<PathBuf> = mutators
				.iter()
				.filter_map(|mutator| mutator_archive(&library, &room.engine_version, mutator))
				.collect();
			// A build a lobby launches is in use, whenever it was made.
			if let Err(err) = content::builds::used(
				&crate::mods::layout(&dirs.write).builds.join("games"),
				&builds,
				std::time::SystemTime::now(),
			) {
				tracing::warn!(%err, "the builds in use were not recorded");
			}
			let mut how = how_to_launch(
				&standings,
				modded,
				builds,
				&game_is,
				outside(&self.trust, &game_is),
				self.trust.sandbox_bar,
				crate::games::addr_of(&game.view.ip),
			);
			let set = match &game_is {
				GameIs::Bar => modded.then(|| crate::modsettings::ModSet::of(&mutators)),
				GameIs::Other { key, label } => {
					Some(crate::modsettings::ModSet::of(&mutators).on_game(key, label))
				}
			};
			// Where no sandbox can hold it, another game with no mods runs as
			// every game did before games were told apart; mods are refused
			// before the server is told we are in game.
			if matches!(how, LaunchHow::Confined(_) | LaunchHow::Home(_))
				&& let Some(reason) = self.confinement.unavailable()
			{
				if modded {
					return Err(ClientError::Engine(no_sandbox_refusal(&reason)));
				}
				how = LaunchHow::Open;
			}
			(
				engine_version,
				url,
				how,
				set,
				conn.session.set_in_game(true),
			)
		};
		// SPADS /adduser's us to the running game only once the lobby shows us in
		// game; the engine needs a few seconds to reach the host.
		for effect in in_game {
			if let Effect::Send(envelope) = effect {
				self.send_line(&server, envelope).await?;
			}
		}
		if let Some(game) = self.game.as_mut().filter(|game| !game.view.added) {
			game.view.added = true;
			self.batcher
				.push_for(&server, Delta::GameRunning(Some(game.view.clone())));
		}
		self.in_game_on = Some(server);
		let mods = crate::mods::layout(&dirs.write);
		let tried = how.clone();
		self.make_way_for_game();
		let mode = self.launch_mode(how, &mods, set).await;
		tokio::time::sleep(self.host_lets_go_in()).await;
		let launched = launch::spawn(
			&dirs,
			&engine_version,
			url,
			self.overlay_config_dir.as_deref(),
			&self.edge_on(),
			self.menu_archive.clone(),
			&self.launch_files,
			mode,
		)
		.await;
		let launched = match launched {
			Ok(launched) => launched,
			Err(reason) => {
				// The bit went up for a game that never started; take it
				// back down, or the room would show us in a game forever.
				if let Some(server) = self.in_game_on.take()
					&& let Some(conn) = self.link_mut(&server)
				{
					for effect in conn.session.set_in_game(false) {
						if let Effect::Send(envelope) = effect {
							let _ = self.send_line(&server, envelope).await;
						}
					}
				}
				return Err(self.offered(launch_failed(&game_is, &tried, reason)));
			}
		};
		self.started(launched, dirs.write, false);
		Ok(())
	}

	/// `err`, with the way on told to the view when the sandbox refused
	/// another game: the notice offering to run it outside the sandbox.
	fn offered(&mut self, err: ClientError) -> ClientError {
		if let ClientError::SandboxRefused { label, reason, .. } = &err {
			self.batcher.push(Delta::SandboxRefused {
				label: label.clone(),
				text: reason.clone(),
			});
		}
		err
	}

	/// How to start the engine: confined with `network` for a game that loads
	/// mods, open otherwise. The probe's verdict and the grants record live in
	/// the state directory, or the temp directory when there is none.
	fn mode_in<'a>(
		confinement: &Arc<dyn sandbox::Confinement>,
		state_dir: Option<PathBuf>,
		how: LaunchHow,
		mods: &'a crate::mods::ModsLayout,
		set: Option<crate::modsettings::ModSet>,
	) -> launch::Mode<'a> {
		let state = state_dir.unwrap_or_else(|| std::env::temp_dir().join("modlobby"));
		let network = match how {
			LaunchHow::Open => return launch::Mode::Open,
			LaunchHow::Trusted(builds) => return launch::Mode::Trusted { mods, builds },
			LaunchHow::Home(network) => {
				return launch::Mode::Home(launch::Home {
					confinement: Arc::clone(confinement),
					mods,
					network,
					self_exe: sandbox::probe_exe(),
					probe_cache: state.join("sandbox-probe.json"),
					grants_file: state.join("sandbox-grants-bar.json"),
					before: state.join("sandbox-settings.before.cfg"),
				});
			}
			LaunchHow::Confined(network) => network,
		};
		launch::Mode::Confined {
			confinement: Arc::clone(confinement),
			mods,
			network,
			self_exe: sandbox::probe_exe(),
			probe_cache: state.join("sandbox-probe.json"),
			grants_file: state.join("sandbox-grants.json"),
			set,
		}
	}

	/// [`Self::mode_in`] for a launch about to start. One in the sandbox waits
	/// for a test of it under way: both make the same directories afresh.
	async fn launch_mode<'a>(
		&mut self,
		how: LaunchHow,
		mods: &'a crate::mods::ModsLayout,
		set: Option<crate::modsettings::ModSet>,
	) -> launch::Mode<'a> {
		if how != LaunchHow::Open
			&& let Some(proving) = self.proving.take()
		{
			let _ = proving.await;
		}
		Self::mode_in(&self.confinement, self.state_dir.clone(), how, mods, set)
	}

	/// Tests the sandbox the room's game will run in, ahead of the launch that
	/// would otherwise wait seconds for it. A verdict is for what the game may
	/// touch, whichever mods it loads, so a host changing them costs one test.
	fn prove_sandbox(&mut self) {
		let game_on = self.engine.is_some();
		if game_on || !self.content_ready || self.confinement.unavailable().is_some() {
			return;
		}
		let Some((dirs, server)) = self.data_dirs().zip(self.room()) else {
			return;
		};
		let Some(state) = self.link(&server).map(|conn| &conn.session.state) else {
			return;
		};
		let Some(my) = state.my_battle.as_ref() else {
			return;
		};
		let Some(room) = state.battles.get(&my.id) else {
			return;
		};
		let standings: Vec<Standing> = my
			.mutators()
			.iter()
			.map(|mutator| self.standing_of(&server, my.id, mutator))
			.collect();
		let engine = room.engine_version.clone();
		let game_name = room.game_name.clone();
		let addr = crate::games::addr_of(&room.ip);
		let bar_check = Arc::clone(&self.bar_check);
		let trust = self.trust.clone();
		let confinement = Arc::clone(&self.confinement);
		let state_dir = self.state_dir.clone();
		let before = self.proving.take();
		self.proving = Some(tokio::spawn(async move {
			// One at a time, in the order the room changed.
			let failed = match before {
				Some(before) => before.await.ok().flatten(),
				None => None,
			};
			let game = crate::games::game_is(&bar_check, &game_name, &dirs).await;
			let how = how_to_launch(
				&standings,
				!standings.is_empty(),
				Vec::new(),
				&game,
				outside(&trust, &game),
				trust.sandbox_bar,
				addr,
			);
			let this = (engine, how);
			let open = matches!(this.1, LaunchHow::Open | LaunchHow::Trusted(_));
			// Where it failed, the launch tries again and tells the player.
			if open || failed.as_ref() == Some(&this) {
				return failed;
			}
			let mods = crate::mods::layout(&dirs.write);
			let mode = Self::mode_in(&confinement, state_dir, this.1.clone(), &mods, None);
			match launch::prove(&dirs, &this.0, mode).await {
				Ok(()) => None,
				Err(err) => {
					tracing::warn!(%err, "the sandbox failed its test ahead of a game");
					Some(this)
				}
			}
		}));
	}

	/// Every set of mods with a game's settings captured, with its changes.
	fn mod_settings(&self) -> Vec<lobby_ui::ModSetView> {
		let Some(dirs) = self.data_dirs() else {
			return Vec::new();
		};
		let settings = crate::mods::layout(&dirs.write).settings;
		crate::modsettings::captures(&settings)
			.into_iter()
			.filter_map(|(_, capture, _)| crate::modsettings::changes(&capture))
			.collect()
	}

	/// The capture of the set named `id`, found among those held rather
	/// than joined as a path, and the data directories it belongs with.
	fn capture_named(
		&self,
		id: &str,
	) -> Result<(crate::modsettings::Capture, DataDirs), ClientError> {
		let dirs = self
			.data_dirs()
			.ok_or_else(|| ClientError::Refused("no data directory yet".into()))?;
		let settings = crate::mods::layout(&dirs.write).settings;
		let capture = crate::modsettings::captures(&settings)
			.into_iter()
			.find(|(set, _, _)| set.id() == id)
			.map(|(_, capture, _)| capture)
			.ok_or_else(|| ClientError::Refused("no such set of mods".into()))?;
		Ok((capture, dirs))
	}

	/// Asks the game to end; one asked already, or with no window to ask yet,
	/// is ended by force. Whether there was one.
	fn stop_engine(&mut self) -> bool {
		let Some(engine) = self.engine.as_mut() else {
			return false;
		};
		let asked = self.ending.take().map(|(pid, _)| pid);
		if let Some(pid) = engine.id().filter(|pid| asked != Some(*pid))
			&& (self.ask_to_end)(pid)
		{
			tracing::info!(pid, "asked the game to end");
			self.ending = Some((pid, Instant::now() + END_GRACE));
			return true;
		}
		engine.start_kill()
	}

	/// Ends by force the game that was asked to end and has not. A replay
	/// asked to may have made way for a game since, which is left alone.
	fn end_overdue(&mut self) {
		let Some((pid, _)) = self.ending.take() else {
			return;
		};
		if let Some(engine) = self.engine.as_mut().filter(|e| e.id() == Some(pid)) {
			tracing::warn!(pid, "the game did not end when asked; ending it by force");
			engine.start_kill();
		}
	}

	/// What is left of [`HOST_LETS_GO`].
	fn host_lets_go_in(&self) -> Duration {
		self.left_host.map_or(Duration::ZERO, |left| {
			HOST_LETS_GO.saturating_sub(left.elapsed())
		})
	}

	async fn engine_exited(&mut self, code: Option<i32>) {
		self.engine = None;
		self.ending = None;
		self.left_host = self.in_game_on.is_some().then(Instant::now);
		tracing::info!(?code, "engine exited");
		self.set_engine(EngineStatus::Exited { code });
		if let Some(run) = self.engine_run.clone().filter(|run| run.set.is_some()) {
			let at = player_files::rfc3339(std::time::SystemTime::now());
			let kept = tokio::task::spawn_blocking(move || capture_at_exit(&run, &at)).await;
			match kept {
				Ok(Some(Err(err))) => {
					tracing::warn!(%err, "the modded game's settings were not kept");
				}
				Err(err) => tracing::warn!(%err, "the modded game's settings were not kept"),
				Ok(_) => {}
			}
		}
		if let Some(run) = self.engine_run.clone().filter(|run| run.home.is_some()) {
			match tokio::task::spawn_blocking(move || home_back(&run)).await {
				Ok(Ok(0)) => {}
				Ok(Ok(written)) => tracing::info!(written, "BAR's sandboxed settings written back"),
				Ok(Err(err)) => {
					tracing::warn!(%err, "BAR's sandboxed settings were not written back")
				}
				Err(err) => tracing::warn!(%err, "BAR's sandboxed settings were not written back"),
			}
		}
		self.check_player_files();
		if let Some(server) = self.in_game_on.take()
			&& let Some(conn) = self.link_mut(&server)
		{
			let effects = conn.session.set_in_game(false);
			self.apply_effects(&server, effects).await;
		}
	}

	/// The engine rewrites `springsettings.cfg` as it exits and has emptied it
	/// before. A file that lost most of its keys is said so, with where the
	/// copy from before the game is; putting it back is the user's call.
	fn check_player_files(&mut self) {
		let Some(run) = self.engine_run.take() else {
			return;
		};
		let Some(snapshot) = run.snapshot else {
			return;
		};
		let Some(lost) = player_files::collapsed(&run.write, &snapshot) else {
			return;
		};
		tracing::warn!(
			before = lost.before,
			after = lost.after,
			"engine settings collapsed"
		);
		self.batcher.push(Delta::Notice {
			level: lobby_ui::NoticeLevel::Warning,
			text: format!(
				"The game left {} with {} settings where it had {}. The copy taken before \
                 the game is under {}; Settings → Paths can put it back.",
				player_files::SETTINGS,
				lost.after,
				lost.before,
				snapshot.display()
			),
		});
	}

	/// Takes over an engine a lobby before this one started and left running,
	/// so it shows as running, the overlay raises it and its end is noticed.
	/// None of what was started with it is known: its settings snapshot is
	/// not checked, and no server is told it has ended.
	fn adopt_engine(&mut self) {
		if self.engine.is_some() {
			return;
		}
		let Some(dirs) = self.data_dirs() else {
			return;
		};
		let roots = orphan::engine_roots(&dirs);
		let Some(pid) = orphan::orphaned_engine(&orphan::processes(), &roots) else {
			return;
		};
		tracing::info!(pid, "taking over an engine left running");
		self.engine = Some(Engine::Adopted {
			pid,
			next_look: Instant::now(),
		});
		self.set_engine(EngineStatus::Running {
			pid: Some(pid),
			replay: false,
		});
		if let Some(on_adopt) = &self.on_adopt {
			on_adopt(pid);
		}
	}

	fn set_engine(&mut self, status: EngineStatus) {
		self.engine_status = status;
		self.batcher.push(Delta::Engine(status));
	}

	/// The room's deltas go out before the answer: the front end walks into
	/// the room on the answer, and a room view without `myBattle` walks
	/// straight back out.
	///
	/// `result` is the refusal's reason, if any, since every ask waiting on the
	/// join is told it.
	fn reply_join(&mut self, server: &str, result: Result<(), String>) {
		// A join on another server is not this one's to answer.
		if self.join_reply.as_ref().is_some_and(|(on, _)| on != server) {
			return;
		}
		if let Some(asked) = self.join_asked {
			tracing::info!(
				ms = asked.elapsed().as_millis() as u64,
				ok = result.is_ok(),
				"join: answered"
			);
		}
		if result.is_err() {
			self.join_asked = None;
		}
		if let Some((_, waiting)) = self.join_reply.take() {
			self.flush();
			for reply in waiting {
				let _ = reply.send(result.clone().map_err(ClientError::Refused));
			}
		}
	}

	/// `REQUESTBATTLESTATUS` closes the server's room-state burst.
	fn note_room_state_complete(&mut self) {
		if let Some(asked) = self.join_asked.take() {
			tracing::info!(
				ms = asked.elapsed().as_millis() as u64,
				"join: room state complete"
			);
		}
	}

	/// Opens the room with no server behind it.
	///
	/// Keeps the one already open rather than replacing it: "open the room" is
	/// a request for there to be one, and arriving at the page twice should
	/// not throw away what was set up the first time.
	fn open_skirmish(&mut self, mut room: skirmish::Room) {
		if self.skirmish.is_some() {
			return;
		}
		if (self.launch_hold)() {
			room.watch_for_now();
		}
		self.skirmish = Some(room);
		self.skirmish_checked = None;
		self.push_skirmish();
	}

	fn close_skirmish(&mut self) {
		self.skirmish = None;
		self.skirmish_checked = None;
		self.batcher.push(Delta::Skirmish(None));
		self.remember_skirmish();
	}

	/// Does one thing to the skirmish room and tells the front end what the
	/// room is now.
	///
	/// The room says what happened; this decides who needs to hear it. A
	/// change is worth both a line in the log and a new view; an answer is
	/// worth only the line; a click that changed nothing is worth neither.
	async fn skirmish_act(&mut self, act: skirmish::Act) -> Result<(), ClientError> {
		let Some(room) = self.skirmish.as_mut() else {
			return Err(ClientError::Engine("there is no skirmish room".into()));
		};
		let outcome = room.act(act);
		match outcome {
			skirmish::Outcome::Did(said) => {
				self.say_in_skirmish(&said);
				self.push_skirmish();
			}
			skirmish::Outcome::Said(said) => self.say_in_skirmish(&said),
			skirmish::Outcome::Nothing => {}
			skirmish::Outcome::Launch => return self.launch_skirmish().await,
		}
		Ok(())
	}

	/// A line in the skirmish room's own log, which is where its console
	/// answers and where every change to it is recorded.
	fn say_in_skirmish(&mut self, text: &str) {
		let line = self.projector.said(SKIRMISH_ROOM, "setup", text);
		self.batcher.push(Delta::Chat(line));
	}

	/// Puts a preset back into the skirmish room and says what it did.
	fn skirmish_preset(
		&mut self,
		preset: &presets::Preset,
		sections: presets::Sections,
	) -> Result<skirmish::preset::Applied, ClientError> {
		let Some(room) = self.skirmish.as_mut() else {
			return Err(ClientError::Engine("there is no skirmish room".into()));
		};
		let done = skirmish::preset::apply(room, preset, sections);
		self.say_in_skirmish(&format!(
			"loaded {}: {} changed, {} already set, {} AIs",
			preset.name, done.changed, done.already_set, done.bots
		));
		self.push_skirmish();
		Ok(done)
	}

	/// Writes the skirmish room's script and starts the engine on it.
	async fn launch_skirmish(&mut self) -> Result<(), ClientError> {
		let Some(room) = self.skirmish.as_ref() else {
			return Err(ClientError::Engine("there is no skirmish room".into()));
		};
		let Some(dirs) = self.data_dirs() else {
			return Err(ClientError::Engine("no data directory".into()));
		};
		// The same refusal the multiplayer path gives, for the same reason: an
		// engine that starts without the content quits with a sync error, and
		// a message naming what is missing is worth more than that.
		let available = content::Library::new(crate::mods::with_builds(&dirs)).check(
			&room.engine,
			&room.game,
			&room.map,
		);
		if !available.complete() {
			return Err(ClientError::Engine(format!(
				"this game needs content you do not have: {}",
				available.missing().join(", ")
			)));
		}
		let engine = room.engine.clone();
		let script = room.to_script();
		self.start_skirmish(dirs, &engine, &script).await
	}

	/// Writes it down, so closing the lobby does not throw the setup away.
	fn remember_skirmish(&self) {
		let Some(path) = self.skirmish_path.as_ref() else {
			return;
		};
		let Some(room) = self.skirmish.as_ref() else {
			let _ = std::fs::remove_file(path);
			return;
		};
		let Ok(text) = serde_json::to_string(&room.kept()) else {
			return;
		};
		if let Some(dir) = path.parent() {
			let _ = std::fs::create_dir_all(dir);
		}
		// Not worth refusing a change over: the room is right in memory either
		// way, and the next change tries again.
		if let Err(err) = std::fs::write(path, text) {
			tracing::warn!(%err, "the skirmish room was not kept");
		}
	}

	/// The room as the front end sees it, with what this machine has of it.
	fn push_skirmish(&mut self) {
		let content = self.skirmish_content();
		let Some(room) = self.skirmish.as_ref() else {
			return;
		};
		let view = room.view(content);
		self.batcher.push(Delta::Skirmish(Some(Box::new(view))));
		self.remember_skirmish();
	}

	/// Whether this machine has the skirmish room's engine, game and map.
	///
	/// Re-read only when one of the three changes: the answer comes from
	/// scanning the rapid index, which is far too slow to repeat per click.
	fn skirmish_content(&mut self) -> ContentView {
		let absent = ContentView::default();
		let Some(room) = self.skirmish.as_ref() else {
			return absent;
		};
		let key = (room.engine.clone(), room.game.clone(), room.map.clone());
		if let Some((checked, content)) = &self.skirmish_checked
			&& *checked == key
		{
			return *content;
		}
		let Some(dirs) = self.data_dirs() else {
			return absent;
		};
		let available = content::Library::new(dirs).check(&key.0, &key.1, &key.2);
		let content = ContentView {
			engine: available.engine,
			game: available.game,
			map: available.map,
			held: false,
		};
		self.skirmish_checked = Some((key, content));
		content
	}

	fn snapshot(&self) -> Snapshot {
		let servers = self
			.servers
			.keys()
			.filter_map(|id| self.session_snapshot(id))
			.collect();
		let mut snapshot = Snapshot {
			servers,
			engine: self.engine_status,
			..Snapshot::default()
		};
		snapshot.paste = self
			.paste
			.as_ref()
			.map_or(PasteStatus::Idle, PasteProgress::status);
		snapshot.ways = self.ways_view();
		snapshot.content = self.content_view;
		snapshot.content_check = self.content_check.clone();
		// Joined on here rather than built into either constructor, because a
		// skirmish belongs to the machine and a snapshot describes a session.
		snapshot.skirmish = self.skirmish.as_ref().map(|room| {
			let content = self
				.skirmish_checked
				.as_ref()
				.map_or(ContentView::default(), |(_, content)| *content);
			Box::new(room.view(content))
		});
		snapshot
	}

	/// A paste has been handed to the scheduler; `weights` are the bytes of
	/// its commands, in order. With nothing left to send it is done at once,
	/// which is still worth showing: the reader pasted something and should
	/// learn the room already had all of it.
	fn paste_started(&mut self, lines: usize, weights: Vec<u32>, skipped: usize) {
		let progress = PasteProgress {
			total: lines as u32,
			sent: 0,
			commands: weights.len() as u32,
			applied: 0,
			skipped: skipped as u32,
			work: weights.iter().sum(),
			done: 0,
			awaiting: weights.into(),
			last_activity: Instant::now(),
		};
		if lines == 0 {
			self.paste = None;
			self.batcher.push(Delta::Paste(progress.done(false)));
			return;
		}
		self.batcher.push(Delta::Paste(progress.status()));
		self.paste = Some(progress);
	}

	/// A battle-room write left. Any such write counts, so a `!vote` typed
	/// mid-paste nudges the count a line early; it is clamped.
	fn paste_sent(&mut self, area: Area, lines: usize) {
		if !matches!(
			area,
			Area::BattleChat | Area::BattleCommand | Area::BattlePaste
		) {
			return;
		}
		let Some(progress) = self.paste.as_mut() else {
			return;
		};
		progress.sent = (progress.sent + lines as u32).min(progress.total);
		progress.last_activity = Instant::now();
		self.paste_report();
	}

	/// The host said something about a command: the oldest one still waiting
	/// is answered.
	fn paste_answered(&mut self, from: &str, text: &str) {
		if self.paste.is_none() || !self.is_founder(from) {
			return;
		}
		let me = self
			.room()
			.and_then(|room| self.link(&room))
			.and_then(|conn| conn.session.state.me.clone())
			.unwrap_or_default();
		if !lobby_core::spads::answers_command(text, &me) {
			return;
		}
		let Some(progress) = self.paste.as_mut() else {
			return;
		};
		if let Some(weight) = progress.awaiting.pop_front() {
			progress.done += weight;
			progress.applied += 1;
		}
		progress.last_activity = Instant::now();
		self.paste_report();
	}

	/// Everything left and the host has said nothing for a while: done, with
	/// whatever count it reached.
	fn paste_quiet(&mut self) {
		if let Some(progress) = self.paste.take() {
			self.batcher.push(Delta::Paste(progress.done(false)));
		}
	}

	/// Drops what the scheduler still holds of the paste. Lines already on
	/// the wire are the host's now; their answers just stop being counted.
	async fn cancel_paste(&mut self) -> Result<(), ClientError> {
		let Some(progress) = self.paste.take() else {
			return Err(ClientError::Refused("nothing is being pasted".into()));
		};
		if let Some(room) = self.room() {
			self.drop_unsaid(&room).await?;
		}
		self.batcher.push(Delta::Paste(progress.done(true)));
		Ok(())
	}

	/// The room on `server` is behind us, and what was pasted there stays
	/// there. `SAYBATTLE` names no room, so a line still waiting would be said
	/// in the next one.
	async fn leave_paste(&mut self, server: &str) {
		// It fails only on a closed connection, whose queue went with it.
		let _ = self.drop_unsaid(server).await;
		self.forget_paste();
	}

	/// Said even of a paste that is done: the view still shows how it went.
	fn forget_paste(&mut self) {
		self.paste = None;
		self.batcher.push(Delta::Paste(PasteStatus::Idle));
	}

	/// Drops the room lines `server`'s scheduler still holds.
	async fn drop_unsaid(&mut self, server: &str) -> Result<(), ClientError> {
		if let Some(conn) = self.link(server) {
			for area in [Area::BattlePaste, Area::BattleCommand, Area::BattleChat] {
				conn.transport.cancel(area).await?;
			}
		}
		Ok(())
	}

	fn paste_report(&mut self) {
		let finished = self.paste.as_ref().is_some_and(PasteProgress::answered);
		let status = if finished {
			self.paste.take().map(|progress| progress.done(false))
		} else {
			self.paste.as_ref().map(PasteProgress::status)
		};
		if let Some(status) = status {
			self.batcher.push(Delta::Paste(status));
		}
	}

	/// Whether `name` hosts the room we are in.
	fn is_founder(&self, name: &str) -> bool {
		self.room()
			.and_then(|room| self.link(&room))
			.is_some_and(|conn| {
				let state = &conn.session.state;
				state
					.my_battle
					.as_ref()
					.and_then(|my| state.battles.get(&my.id))
					.is_some_and(|battle| battle.founder == name)
			})
	}

	/// A snapshot supersedes whatever deltas were waiting.
	/// Sends the whole state, dropping the pending deltas it supersedes.
	///
	/// Chat is the exception: a snapshot says nothing about what anyone said,
	/// so discarding batched chat would silently swallow whatever arrived in
	/// the moment before it — which is exactly when the message of the day and
	/// the first channel traffic land. What was said with nobody listening
	/// goes first, being older.
	fn send_snapshot(&mut self) {
		let kept = self.pending_beside_snapshot(None);
		let unheard = std::mem::take(&mut self.unheard);
		let snapshot = self.snapshot();
		self.send_ui(UiMessage::Snapshot(Box::new(snapshot)));
		for message in unheard.into_iter().chain(kept) {
			self.send_ui(message);
		}
	}

	/// `server`'s session over again, and nobody else's: what a login ends in.
	fn send_session(&mut self, server: &str) {
		let Some(session) = self.session_snapshot(server) else {
			return;
		};
		let kept = self.pending_beside_snapshot(Some(server));
		self.send_ui(UiMessage::Session(Box::new(session)));
		for message in kept {
			self.send_ui(message);
		}
	}

	/// What is pending, less what a snapshot is about to say anyway: `of`'s
	/// changes — or with `None` everybody's, the machine's included — except
	/// chat lines, the one thing a snapshot does not carry.
	fn pending_beside_snapshot(&mut self, of: Option<&str>) -> Vec<UiMessage> {
		self.batcher
			.take()
			.into_iter()
			.filter_map(|message| {
				let UiMessage::Deltas { server, deltas } = message else {
					return None;
				};
				if of.is_some() && of != server.as_deref() {
					return Some(UiMessage::Deltas { server, deltas });
				}
				chat_lines(server, deltas)
			})
			.collect()
	}

	fn flush(&mut self) {
		for message in self.batcher.take() {
			self.send_ui(message);
		}
	}

	/// With nobody listening, the chat lines in `message` are kept for the
	/// next to listen and the rest is let go: a snapshot will say it.
	fn send_ui(&mut self, message: UiMessage) {
		let Some(ui) = self.ui.as_ref() else {
			if let UiMessage::Deltas { server, deltas } = message
				&& let Some(chat) = chat_lines(server, deltas)
			{
				// ponytail: counted in batches, not lines, and the oldest go
				// first; a runtime nobody ever listens to (the CLI) holds
				// this many and no more.
				if self.unheard.len() == UNHEARD_MAX {
					self.unheard.remove(0);
				}
				self.unheard.push(chat);
			}
			return;
		};
		if ui.send(message).is_err() {
			tracing::info!("ui transport closed");
			self.ui = None;
		}
	}
}

/// How many batches of chat are kept for a listener that has yet to come.
const UNHEARD_MAX: usize = 200;

/// The chat lines among `deltas`, as a message of their own: the one thing a
/// snapshot does not carry. `None` when nothing was said.
fn chat_lines(server: Option<String>, deltas: Vec<Delta>) -> Option<UiMessage> {
	let chat: Vec<Delta> = deltas
		.into_iter()
		.filter(|delta| matches!(delta, Delta::Chat(_)))
		.collect();
	(!chat.is_empty()).then_some(UiMessage::Deltas {
		server,
		deltas: chat,
	})
}

/// The engine the runtime watches: one it started, or one a lobby before it
/// started and left running (see [`orphan`]).
enum Engine {
	Started(Box<Child>),
	/// Inside a confinement, which holds it by its pid and job. Waited on by
	/// one task from the start, since the runtime's own wait is rebuilt on
	/// every turn of its loop; the exit code arrives through the receiver.
	Confined(Arc<sandbox::Confined>, oneshot::Receiver<Option<i32>>),
	/// Known by its process id alone, and looked at every [`ADOPTED_LOOK`].
	Adopted {
		pid: u32,
		next_look: Instant,
	},
}

/// How often an engine taken over is looked for; its end is noticed this late
/// at worst.
// ponytail: polled; a process handle to wait on if a second ever matters.
const ADOPTED_LOOK: Duration = Duration::from_secs(1);

/// How long a game asked to end may take. A loaded one takes two seconds at
/// most on a fast machine.
pub const END_GRACE: Duration = Duration::from_secs(10);

/// How soon after an online game ended the next may start. The host takes up
/// to three seconds to let a player go and answers one back before that with
/// silence; the engine spends the rest of them reaching it.
const HOST_LETS_GO: Duration = Duration::from_millis(2500);

impl Engine {
	/// A confined engine with its waiter started.
	fn confined(confined: Arc<sandbox::Confined>) -> Self {
		let (tx, rx) = oneshot::channel();
		let held = Arc::clone(&confined);
		tokio::spawn(async move {
			let _ = tx.send(held.wait().await);
		});
		Self::Confined(confined, rx)
	}

	fn id(&self) -> Option<u32> {
		match self {
			Self::Started(child) => child.id(),
			Self::Confined(confined, _) => Some(confined.pid),
			Self::Adopted { pid, .. } => Some(*pid),
		}
	}

	/// Ends it by force; the end itself arrives through [`wait_engine`].
	fn start_kill(&mut self) -> bool {
		match self {
			Self::Started(child) => child.start_kill().is_ok(),
			Self::Confined(confined, _) => confined.kill(),
			Self::Adopted { pid, .. } => orphan::kill(*pid),
		}
	}
}

/// How a game is launched: as any game; open but reading the mod builds,
/// because the player trusts every mod it loads with their own rights; or
/// inside the sandbox, with the network the game needs.
#[derive(Debug, Clone, PartialEq, Eq)]
enum LaunchHow {
	Open,
	/// With the lobby's builds, every one trusted outside the sandbox.
	Trusted(Vec<PathBuf>),
	Confined(sandbox::Network),
	/// BAR in the sandbox, by the player's choice, writing its own files.
	Home(sandbox::Network),
}

/// The launch a room calls for. BAR with no mods runs open, and so does
/// another game the player runs outside the sandbox (`outside`); with mods,
/// either runs open only when every mod is trusted outside it too. Every
/// other launch is confined, with the network the server's address takes.
/// A server on this machine cannot be reached from inside, and is the
/// player's own, so a game with no mods there runs open. A replay never
/// comes through here.
fn how_to_launch(
	standings: &[Standing],
	modded: bool,
	builds: Vec<PathBuf>,
	game: &GameIs,
	outside: bool,
	sandbox_bar: bool,
	addr: Addr,
) -> LaunchHow {
	if addr == Addr::Loopback && !modded {
		return LaunchHow::Open;
	}
	if *game == GameIs::Bar && !modded && sandbox_bar {
		return LaunchHow::Home(network_to(addr));
	}
	let trusted_game = *game == GameIs::Bar || outside;
	if trusted_game && !modded {
		return LaunchHow::Open;
	}
	if trusted_game && trust::launch_open(standings) {
		return LaunchHow::Trusted(builds);
	}
	LaunchHow::Confined(network_to(addr))
}

/// The network a sandboxed game needs to reach a server at `addr`.
fn network_to(addr: Addr) -> sandbox::Network {
	match addr {
		Addr::Private => sandbox::Network::Private,
		Addr::Public | Addr::Loopback => sandbox::Network::Outbound,
	}
}

/// What a failed start is: for another game the sandbox held, a refusal
/// that names the game, so the player can run it outside the sandbox.
fn launch_failed(game: &GameIs, how: &LaunchHow, reason: String) -> ClientError {
	match (game, how) {
		(GameIs::Other { key, label }, LaunchHow::Confined(_)) => ClientError::SandboxRefused {
			game: key.clone(),
			label: label.clone(),
			reason,
		},
		_ => ClientError::Engine(reason),
	}
}

/// Whether the player runs this game outside the sandbox; never BAR, which
/// is no other game.
fn outside(trust: &Trust, game: &GameIs) -> bool {
	matches!(game, GameIs::Other { key, .. } if trust.open_games.contains(key))
}

/// Why a modded game cannot start here, with the way it still can: the
/// mods run outside the sandbox once the player says so, in the lobby's
/// Mods tab or for their repositories in Settings.
fn no_sandbox_refusal(reason: &str) -> String {
	format!(
		"{reason}. The mods can still run with the same access as modlobby: allow them so in the Mods tab, or switch the sandbox off for their repositories in Settings › Mods"
	)
}

/// Which of a lobby's mods a fetch may ask for: one that runs, is not here,
/// and has a checksum to be held to. One that asks waits for its OK; one
/// still being checked waits for the answer.
fn fetchable(mutators: &[(lobby_core::Mutator, bool, Standing)]) -> bool {
	mutators.iter().any(|(mutator, here, standing)| {
		!here && announced_whole(mutator) && matches!(standing, Standing::Trusted { .. })
	})
}

/// Where one of a lobby's mods stands with the player, from the trust list,
/// what was allowed in that lobby, and GitHub's word so far. With no way to
/// ask GitHub, a pinned mod that would need its word asks instead.
fn standing_in(
	trust: &Trust,
	allowed_once: &BTreeMap<(String, u32, String), bool>,
	reaches: &HashMap<String, Reach>,
	can_ask: bool,
	server: &str,
	room: u32,
	mutator: &lobby_core::Mutator,
) -> Standing {
	let key = trust::key(mutator);
	let allowed = allowed_once
		.get(&(server.to_owned(), room, key.clone()))
		.copied();
	let no_way = Reach::Unknown("GitHub cannot be asked from here".into());
	let reach = reaches
		.get(&key)
		.or_else(|| (!can_ask && mutator.source.is_some()).then_some(&no_way));
	trust::standing(trust, mutator, reach, allowed)
}

/// Resolves with the exit code when the engine exits; never, when none runs.
///
/// Cancelled and made again on every turn of the runtime's loop, so an
/// adopted engine's next look is kept in the engine rather than here: a busy
/// room would otherwise never let a whole second pass.
async fn wait_engine(engine: &mut Option<Engine>) -> Option<i32> {
	match engine {
		Some(Engine::Started(child)) => child.wait().await.ok().and_then(|status| status.code()),
		Some(Engine::Confined(_, exited)) => exited.await.ok().flatten(),
		Some(Engine::Adopted { pid, next_look }) => loop {
			tokio::time::sleep_until((*next_look).into()).await;
			*next_look = Instant::now() + ADOPTED_LOOK;
			if !orphan::alive(*pid) {
				return None;
			}
		},
		None => std::future::pending().await,
	}
}

#[cfg(test)]
mod tests {
	use lobby_ui::{Collector, IntentView};
	use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};

	use super::*;
	use spring_protocol::Security;

	/// A room's game and the mutators it loads come as separate runs, and one
	/// that cannot be had is told even when another after it cannot be either.
	#[tokio::test]
	async fn every_game_run_that_failed_is_told() {
		let run = |want, name: &str| recoil::Download {
			binary: PathBuf::new(),
			data_dir: PathBuf::new(),
			wants: vec![(want, name.to_owned())],
			rapid_master: String::new(),
			search_url: String::new(),
		};
		let room = Room {
			dirs: DataDirs::only("data"),
			engine: "2026.09.03".into(),
			hash: None,
			mutators: Vec::new(),
			bars_master: String::new(),
		};
		let fetchers = Fetchers {
			their_rapid: bars_rapid_only(),
			sources: Arc::new(|ask, _, _| {
				Box::pin(async move { Some(Err(format!("{} is nowhere", ask.name))) })
			}),
			map_search: no_map_search(),
			from_host: no_host(),
		};
		let (progress, _events) = mpsc::channel(64);

		let told = fetch_runs(
			vec![
				run(recoil::Want::Game, "Game 1"),
				run(recoil::Want::Mutator, "tanks"),
			],
			room,
			fetchers,
			None,
			progress,
		)
		.await;

		assert_eq!(told, Err("Game 1 is nowhere; tanks is nowhere".to_owned()));
	}

	/// What the 2026.09.01 engine's pr-downloader printed to stderr for a game
	/// springrts' rapid does not publish, joining a SplinterFaction room on
	/// lobby.recoilengine.org (2026-09-22); the search line as it reads since
	/// the search went to a scheme curl refuses (2026-12-04).
	#[test]
	fn pr_downloaders_own_lines_are_kept_and_curls_tracing_is_not() {
		let stderr = [
			"*   Trying 127.0.0.1:1...",
			"* connect to 127.0.0.1 port 1 failed: Connection refused",
			"[Error] /build/src/tools/pr-downloader/src/Downloader/Http/HttpDownloader.cpp:220:search():Error downloading nobody://nobody-is-asked?category=game&springname=SplinterFaction%200.1.86",
		];
		let kept: Vec<&str> = stderr
			.into_iter()
			.filter(|line| pr_downloader_said(line))
			.collect();
		assert_eq!(kept.len(), 1);

		let run = recoil::Download {
			binary: "prd".into(),
			data_dir: "data".into(),
			wants: vec![(recoil::Want::Game, "SplinterFaction 0.1.86".into())],
			rapid_master: "https://repos.springrts.com/repos.gz".into(),
			search_url: recoil::NO_SEARCH_URL.into(),
		};
		let tail: Vec<String> = kept.into_iter().map(str::to_owned).collect();
		assert_eq!(
			unpublished(&run, &tail).as_deref(),
			Some(
				"SplinterFaction 0.1.86 is not published by this server's rapid server (https://repos.springrts.com/repos.gz)"
			)
		);
	}

	#[test]
	fn the_rooms_game_is_held_to_its_hash_wherever_it_is_installed() {
		let dir = tempfile::tempdir().unwrap();
		let game = dir.path().join("games").join("Game.sdd");
		std::fs::create_dir_all(&game).unwrap();
		// modtype 4: no implicit "Spring content v1" to find, so no engine is needed.
		std::fs::write(
			game.join("modinfo.lua"),
			"name = 'Game'\nversion = '1'\nmodtype = 4\n",
		)
		.unwrap();
		let dirs = || DataDirs::only(dir.path());
		let ours = content::checksum::room_hash(&content::checksum::single(&game).unwrap());

		let key = |game: &str, hash: Option<u32>| CheckKey {
			engine: "2026.09.01".into(),
			game: (game.into(), hash),
			map: ("Nowhere 1".into(), Some(7)),
			mutators: Vec::new(),
		};
		use lobby_ui::{CheckView, ContentCheckView};
		assert_eq!(
			check_content(dirs(), &key("Game 1", Some(ours))),
			ContentCheckView {
				game: Some(CheckView::Same { hash: ours }),
				map: None,
				mutators: Vec::new(),
			}
		);
		assert_eq!(
			check_content(dirs(), &key("Game 1", Some(ours ^ 1))).game,
			Some(CheckView::Differs {
				ours,
				room: ours ^ 1
			})
		);
		assert_eq!(check_content(dirs(), &key("Game 1", None)).game, None);
		assert_eq!(
			check_content(dirs(), &key("Absent 2", Some(ours))),
			ContentCheckView::default()
		);
	}

	/// A mutator's copy here is held to the checksum its host announced, its
	/// own files only; one that is not here is said to be missing, unchecked.
	#[test]
	fn a_mutator_is_held_to_the_checksum_its_host_announced() {
		let dir = tempfile::tempdir().unwrap();
		let sphere = dir.path().join("games").join("sphere.sdd");
		std::fs::create_dir_all(&sphere).unwrap();
		std::fs::write(
			sphere.join("modinfo.lua"),
			"name = 'Sphere'\nversion = 'v1'\nmutator = '1'\nmodtype = 1\n",
		)
		.unwrap();
		let single = content::checksum::single(&sphere).unwrap();
		let hex = |sum: &[u8]| sum.iter().map(|b| format!("{b:02x}")).collect::<String>();
		let ours = content::checksum::room_hash(&single);
		let mut other = single;
		other[0] ^= 1;

		let mutator = |name: &str, checksum: &str| lobby_core::Mutator {
			name: name.into(),
			checksum: Some(checksum.into()),
			source: None,
			date: None,
			track: None,
		};
		let key = CheckKey {
			engine: "2026.09.01".into(),
			game: ("Game 1".into(), None),
			map: ("Nowhere 1".into(), None),
			mutators: vec![
				(mutator("Sphere v1", &hex(&single)), true, runs()),
				(mutator("Sphere v1", &hex(&other)), true, runs()),
				(mutator("Absent v1", &hex(&single)), false, runs()),
			],
		};
		use lobby_ui::{CheckView, MutatorView};
		assert_eq!(
			check_content(DataDirs::only(dir.path()), &key).mutators,
			[
				MutatorView {
					name: "Sphere v1".into(),
					title: "Sphere v1".into(),
					description: None,
					here: true,
					check: Some(CheckView::Same { hash: ours }),
					source: None,
					date: None,
					key: "name:Sphere v1".into(),
					standing: lobby_ui::StandingView::Trusted { sandboxed: true },
					left_out: Vec::new(),
				},
				MutatorView {
					name: "Sphere v1".into(),
					title: "Sphere v1".into(),
					description: None,
					here: true,
					check: Some(CheckView::Differs {
						ours,
						room: ours ^ 1
					}),
					source: None,
					date: None,
					key: "name:Sphere v1".into(),
					standing: lobby_ui::StandingView::Trusted { sandboxed: true },
					left_out: Vec::new(),
				},
				MutatorView {
					name: "Absent v1".into(),
					title: "Absent v1".into(),
					description: None,
					here: false,
					check: None,
					source: None,
					date: None,
					key: "name:Absent v1".into(),
					standing: lobby_ui::StandingView::Trusted { sandboxed: true },
					left_out: Vec::new(),
				},
			]
		);
	}

	/// A mutator pinned to a commit is its build of that commit, found by the
	/// file name the room loads it by: another copy of the same mod, with the
	/// same name inside it, does not pass for it.
	#[test]
	fn a_mutator_half_announced_is_not_asked_for() {
		let sha = "9108a17078f79d09925edc305ec83bc06c3a7cb3";
		let pin = |repo: &str| lobby_core::GitPin {
			repo: repo.into(),
			commit: sha.into(),
		};
		let mutator = |name: String, source| lobby_core::Mutator {
			name,
			checksum: None,
			source,
			date: None,
			track: None,
		};
		let built = content::git::build_name("dev/sphere", sha);
		assert!(announced_whole(&mutator(
			built.clone(),
			Some(pin("dev/sphere"))
		)));
		assert!(announced_whole(&mutator("Tiny maps v1".into(), None)));
		assert!(
			!announced_whole(&mutator(built.clone(), None)),
			"no commit yet"
		);
		assert!(
			!announced_whole(&mutator(built, Some(pin("dev/tanks")))),
			"its neighbour's commit"
		);
	}

	#[test]
	fn a_pinned_mutator_is_its_build_and_no_other_copy() {
		let sha = "9108a17078f79d09925edc305ec83bc06c3a7cb3";
		let pin = lobby_core::GitPin {
			repo: "dev/sphere".into(),
			commit: sha.into(),
		};
		let built = content::git::build_name(&pin.repo, sha);
		let dir = tempfile::tempdir().unwrap();
		let games = dir.path().join("games");
		let modinfo = "name = 'Sphere'\nversion = 'v1'\nmutator = '1'\n";
		std::fs::create_dir_all(games.join("sphere.sdd")).unwrap();
		std::fs::write(games.join("sphere.sdd").join("modinfo.lua"), modinfo).unwrap();
		let mutator = lobby_core::Mutator {
			name: built.clone(),
			checksum: None,
			source: Some(pin),
			date: Some("2025-10-05T13:32:09Z".into()),
			track: None,
		};
		let library = content::Library::new(DataDirs::only(dir.path()));
		assert_eq!(mutator_archive(&library, "2026.09.01", &mutator), None);

		std::fs::create_dir_all(games.join(&built)).unwrap();
		std::fs::write(games.join(&built).join("modinfo.lua"), modinfo).unwrap();
		std::fs::write(
			games.join(format!("{built}{}", content::git::LEFT_OUT_RECORD)),
			r#"["tools/setup.exe"]"#,
		)
		.unwrap();
		assert_eq!(
			mutator_archive(&library, "2026.09.01", &mutator),
			Some(games.join(&built))
		);
		let key = CheckKey {
			engine: "2026.09.01".into(),
			game: ("Game 1".into(), None),
			map: ("Nowhere 1".into(), None),
			mutators: vec![(mutator, true, runs())],
		};
		assert_eq!(
			check_content(DataDirs::only(dir.path()), &key).mutators,
			[lobby_ui::MutatorView {
				name: built,
				title: "Sphere v1".into(),
				description: None,
				here: true,
				check: None,
				source: Some(format!("github:dev/sphere@{sha}")),
				date: Some("2025-10-05T13:32:09Z".into()),
				key: format!("github:dev/sphere@{sha}"),
				standing: lobby_ui::StandingView::Trusted { sandboxed: true },
				left_out: vec!["tools/setup.exe".into()],
			}]
		);
	}

	/// A standing for a check's key: the check reads it and never decides it.
	fn runs() -> Standing {
		Standing::Trusted { sandboxed: true }
	}

	fn room() -> Room {
		Room {
			dirs: DataDirs::only("data"),
			engine: "2026.09.01".into(),
			hash: Some(1_521_219_441),
			mutators: Vec::new(),
			bars_master: recoil::RAPID_REPO_MASTER.into(),
		}
	}

	fn game_run() -> recoil::Download {
		recoil::Download {
			binary: "no-such-pr-downloader".into(),
			data_dir: "data".into(),
			wants: vec![(recoil::Want::Game, "SplinterFaction 0.1.86".into())],
			rapid_master: "https://repos.springrts.com/repos.gz".into(),
			search_url: recoil::NO_SEARCH_URL.into(),
		}
	}

	/// Sources that answer `before` ahead of rapid and `after` behind it,
	/// and note what they were asked.
	fn sources(
		before: Option<Result<String, String>>,
		after: Option<Result<String, String>>,
		asked: Arc<std::sync::Mutex<Vec<GameAsk>>>,
	) -> GameSources {
		Arc::new(move |ask: GameAsk, _, _| {
			let answer = if ask.after_rapid {
				after.clone()
			} else {
				before.clone()
			};
			asked.lock().unwrap().push(ask);
			Box::pin(async move { answer })
		})
	}

	/// A rapid server that is refused.
	fn refused_rapid(tried: Arc<std::sync::atomic::AtomicBool>) -> TheirRapid {
		Arc::new(move |_, _| {
			tried.store(true, std::sync::atomic::Ordering::Relaxed);
			Box::pin(async { Err("rapid said no".to_owned()) })
		})
	}

	#[tokio::test]
	async fn a_lists_rapid_entry_is_run_against_its_master_and_vetted_as_the_rooms_is() {
		let (tx, _events) = mpsc::channel(8);
		let vetted = Arc::new(std::sync::Mutex::new(Vec::new()));
		let vet: TheirRapid = {
			let vetted = Arc::clone(&vetted);
			Arc::new(move |ask: TheirAsk, _| {
				vetted.lock().unwrap().push(ask.master);
				Box::pin(async { Err("not that one".to_owned()) })
			})
		};
		let elsewhere: GameSources = Arc::new(|ask: GameAsk, _, rapid| {
			Box::pin(async move {
				ask.after_rapid.then_some(())?;
				Some(
					rapid("https://elsewhere/repos.gz".into())
						.await
						.map(|()| "rapid".into()),
				)
			})
		});
		let failure = fetch_game(&game_run(), &room(), &vet, &elsewhere, &tx).await;
		assert_eq!(failure, Some("not that one; not that one".into()));
		assert_eq!(
			*vetted.lock().unwrap(),
			[
				"https://repos.springrts.com/repos.gz",
				"https://elsewhere/repos.gz"
			]
		);
	}

	#[tokio::test]
	async fn an_override_replaces_rapid_rather_than_following_it() {
		let (tx, mut events) = mpsc::channel(8);
		let asked = Arc::default();
		let tried = Arc::default();
		let found = sources(Some(Ok("github fork/SF".into())), None, Arc::clone(&asked));
		let failure = fetch_game(
			&game_run(),
			&room(),
			&refused_rapid(Arc::clone(&tried)),
			&found,
			&tx,
		)
		.await;
		assert_eq!(failure, None);
		assert!(
			!tried.load(std::sync::atomic::Ordering::Relaxed),
			"rapid never asked"
		);
		assert_eq!(asked.lock().unwrap().len(), 1);
		assert!(matches!(
			events.try_recv(),
			Ok(DownloadEvent::Sourced { from, .. }) if from == "github fork/SF"
		));
	}

	#[tokio::test]
	async fn the_lists_are_asked_once_rapid_fails_and_say_why_if_they_fail_too() {
		let (tx, _events) = mpsc::channel(8);
		let tried = Arc::default();

		let asked = Arc::default();
		let found = sources(None, Some(Ok("github SF/SF".into())), Arc::clone(&asked));
		assert_eq!(
			fetch_game(
				&game_run(),
				&room(),
				&refused_rapid(Arc::clone(&tried)),
				&found,
				&tx
			)
			.await,
			None
		);
		let asked: Vec<bool> = asked
			.lock()
			.unwrap()
			.iter()
			.map(|ask| ask.after_rapid)
			.collect();
		assert_eq!(asked, [false, true]);

		let none = sources(
			None,
			Some(Err("no release has 0.1.86".into())),
			Arc::default(),
		);
		assert_eq!(
			fetch_game(
				&game_run(),
				&room(),
				&refused_rapid(Arc::clone(&tried)),
				&none,
				&tx
			)
			.await,
			Some("rapid said no; no release has 0.1.86".into())
		);
		assert_eq!(
			fetch_game(
				&game_run(),
				&room(),
				&refused_rapid(tried),
				&rapid_only(),
				&tx
			)
			.await,
			Some("rapid said no".into())
		);
	}

	#[test]
	fn a_game_that_cannot_be_had_is_told_with_what_became_of_the_map() {
		assert_eq!(fetched(None, Ok(())), Ok(()));
		assert_eq!(fetched(None, Err("no map".into())), Err("no map".into()));
		assert_eq!(
			fetched(Some("no game".into()), Ok(())),
			Err("no game".into())
		);
		assert_eq!(
			fetched(Some("no game".into()), Err("no map".into())),
			Err("no game; no map".into())
		);
	}

	#[test]
	fn a_failure_repeats_the_last_lines_pr_downloader_printed() {
		let mut tail = Vec::new();
		for line in [
			"[Progress] 10% [##   ] 1/10MB",
			"",
			"one",
			"two",
			"three",
			"[Error] no such map",
		] {
			remember_tail(&mut tail, line);
		}
		assert_eq!(tail, ["two", "three", "[Error] no such map"]);
		assert_eq!(
			failure_reason(&tail),
			"pr-downloader did not finish: two | three | [Error] no such map"
		);
	}

	#[test]
	fn a_servers_games_come_from_its_own_rapid_and_everyone_elses_from_bars() {
		let masters = BTreeMap::from([(
			"mods.example".to_owned(),
			"https://mods.example/repos.gz".to_owned(),
		)]);
		assert_eq!(
			master_for(&masters, Some("mods.example"), recoil::RAPID_REPO_MASTER),
			"https://mods.example/repos.gz"
		);
		assert_eq!(
			master_for(
				&masters,
				Some("server4.beyondallreason.info"),
				recoil::RAPID_REPO_MASTER
			),
			recoil::RAPID_REPO_MASTER
		);
		assert_eq!(
			master_for(&masters, None, recoil::RAPID_REPO_MASTER),
			recoil::RAPID_REPO_MASTER
		);
	}

	#[test]
	fn a_map_is_asked_only_of_whoever_can_have_it() {
		let bars = BTreeSet::from(["Supreme Isthmus v2.1".to_owned()]);
		let theirs = BTreeMap::from([(
			"mods.example".to_owned(),
			"https://mods.example/find".to_owned(),
		)]);
		let ask = |bars: &BTreeSet<String>, server, map| {
			map_searches_for(bars, &theirs, server, map, recoil::HTTP_SEARCH_URL)
		};
		let mods = Some("mods.example");
		let bar = recoil::HTTP_SEARCH_URL;
		let files = recoil::SPRINGFILES_SEARCH_URL;

		// One of BAR's names goes to BAR alone. Nowhere else is asked, so
		// nowhere else can answer with its own map under that name.
		assert_eq!(ask(&bars, mods, "Supreme Isthmus v2.1"), [bar]);
		assert_eq!(ask(&bars, None, "Supreme Isthmus v2.1"), [bar]);

		// A name that is not BAR's: the room's own server first, since it is
		// the one that published the room, then the public index.
		assert_eq!(
			ask(&bars, mods, "Bathtub Brawl V2"),
			["https://mods.example/find", files]
		);
		// BAR's own server names no map search, so BAR's stands in for it: a
		// map BAR published since the list was fetched is only there. The
		// fallback is still asked after it.
		assert_eq!(
			ask(
				&bars,
				Some("server4.beyondallreason.info"),
				"Bathtub Brawl V2"
			),
			[bar, files]
		);
		// A room on the LAN, whose server publishes nothing at all: the
		// refusal this replaced is what a custom map used to get.
		assert_eq!(ask(&bars, Some("lan"), "Frosty Cove v1.13"), [bar, files]);

		// BAR's maps not known yet: every name is unknown, which is not the
		// same as known not to be BAR's, so the fallback stays out of it.
		let unknown = BTreeSet::new();
		assert_eq!(
			ask(&unknown, mods, "Anything"),
			["https://mods.example/find"]
		);
		assert_eq!(ask(&unknown, None, "Anything"), [bar]);

		// A search that is not https is not asked; the fallback still is.
		let plain = BTreeMap::from([(
			"mods.example".to_owned(),
			"http://mods.example/find".to_owned(),
		)]);
		assert_eq!(
			map_searches_for(
				&bars,
				&plain,
				mods,
				"Bathtub Brawl V2",
				recoil::HTTP_SEARCH_URL
			),
			[files]
		);

		// A server naming springfiles itself is not asked twice.
		let same = BTreeMap::from([("mods.example".to_owned(), files.to_owned())]);
		assert_eq!(
			map_searches_for(
				&bars,
				&same,
				mods,
				"Bathtub Brawl V2",
				recoil::HTTP_SEARCH_URL
			),
			[files]
		);
	}

	/// A map is asked of its search into the write directory's `maps/`, and a
	/// search without it is a miss to remember; a failure of any other kind
	/// is not.
	#[tokio::test]
	async fn a_map_run_asks_its_search_and_only_not_found_is_a_miss() {
		let run = recoil::Download::runs(
			std::path::Path::new("prd"),
			std::path::Path::new("data"),
			vec![(recoil::Want::Map, "Nowhere v1".into())],
			recoil::RAPID_REPO_MASTER,
			&["https://mods.example/find".to_owned()],
		)
		.remove(0);
		let answering = |answer: fn() -> Result<(), content::map_search::Error>| -> MapSearch {
			Arc::new(move |ask, _| {
				assert_eq!(
					ask,
					MapAsk {
						search: "https://mods.example/find".into(),
						map: "Nowhere v1".into(),
						maps: std::path::Path::new("data").join("maps"),
					}
				);
				Box::pin(async move { answer() })
			})
		};
		let (tx, mut rx) = mpsc::channel(8);

		let none = answering(|| {
			Err(content::map_search::Error::NotFound {
				search: "https://mods.example/find".into(),
				map: "Nowhere v1".into(),
			})
		});
		assert!(fetch_map(&run, &none, &tx).await.is_err());
		assert!(matches!(
			rx.recv().await,
			Some(DownloadEvent::Missed { map, .. }) if map == "Nowhere v1"
		));

		let down = answering(|| Err(content::map_search::Error::Failed("offline".into())));
		assert_eq!(fetch_map(&run, &down, &tx).await, Err("offline".into()));
		assert!(rx.try_recv().is_err());
	}

	/// pr-downloader only ever hears of BAR's rapid. Anyone else's is asked of
	/// [`TheirRapid`], and only what that hands back goes to pr-downloader,
	/// against BAR's master.
	#[tokio::test]
	async fn only_bars_rapid_reaches_pr_downloader() {
		let (tx, _events) = mpsc::channel(8);
		let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
		let theirs = |left: Vec<String>| -> TheirRapid {
			let asked = Arc::clone(&asked);
			Arc::new(move |ask: TheirAsk, _| {
				asked.lock().unwrap().push(ask);
				let left = left.clone();
				Box::pin(async move { Ok(left) })
			})
		};
		// The run's pr-downloader does not exist, so trying it says so.
		let tried = |result: Result<(), String>| {
			result.is_err_and(|why| why.starts_with("spawning pr-downloader"))
		};
		let bars = recoil::RAPID_REPO_MASTER;

		let at_bars = recoil::Download {
			rapid_master: bars.into(),
			..game_run()
		};
		assert!(tried(
			from_rapid(&at_bars, bars, &theirs(vec![]), &tx).await
		));
		assert!(asked.lock().unwrap().is_empty());

		assert_eq!(
			from_rapid(&game_run(), bars, &theirs(vec![]), &tx).await,
			Ok(())
		);
		assert_eq!(
			*asked.lock().unwrap(),
			[TheirAsk {
				master: "https://repos.springrts.com/repos.gz".into(),
				wants: vec!["SplinterFaction 0.1.86".into()],
				write: "data".into(),
			}]
		);

		let left = theirs(vec!["byar:test".into()]);
		assert!(tried(from_rapid(&game_run(), bars, &left, &tx).await));
	}

	#[tokio::test]
	async fn with_nobody_to_read_another_rapid_server_none_is_fetched_from() {
		let ask = TheirAsk {
			master: "https://mods.example/repos.gz".into(),
			wants: Vec::new(),
			write: "data".into(),
		};
		let (tx, _) = mpsc::channel(1);
		assert!(bars_rapid_only()(ask, tx).await.is_err());
	}

	#[test]
	fn a_game_rapid_does_not_know_is_said_to_be_unpublished() {
		let theirs = "https://mods.example/repos.gz";
		let runs = recoil::Download::runs(
			std::path::Path::new("prd"),
			std::path::Path::new("data"),
			vec![(recoil::Want::Game, "Somebody's Mod v1".into())],
			theirs,
			&[recoil::HTTP_SEARCH_URL.to_owned()],
		);
		let asked_nobody = format!(
			"[Error] search():Error downloading {}?category=game&springname=x",
			recoil::NO_SEARCH_URL
		);
		assert_eq!(
			unpublished(&runs[0], &[asked_nobody]).as_deref(),
			Some(
				"Somebody's Mod v1 is not published by this server's rapid server (https://mods.example/repos.gz)"
			)
		);
		assert_eq!(unpublished(&runs[0], &["disk full".into()]), None);
	}

	#[test]
	fn a_silent_failure_still_has_a_reason() {
		assert_eq!(failure_reason(&[]), "pr-downloader did not finish");
	}

	/// A connector whose single connection ends at the returned stream: the fake server.
	fn in_memory() -> (Connector, DuplexStream) {
		let (connector, mut servers) = in_memory_many(1);
		(connector, servers.remove(0))
	}

	/// A connector good for `count` connections, each ending at its own fake server, in order.
	fn in_memory_many(count: usize) -> (Connector, Vec<DuplexStream>) {
		let (client_sides, server_sides): (Vec<_>, Vec<_>) =
			(0..count).map(|_| tokio::io::duplex(64 * 1024)).unzip();
		let client_sides = std::sync::Mutex::new(client_sides.into_iter());
		let connector: Connector = Arc::new(move |_endpoint, policy| {
			let stream = client_sides
				.lock()
				.unwrap()
				.next()
				.expect("a connection left");
			Box::pin(async move {
				let (transport, inbound) = Transport::from_stream(stream, policy);
				Ok((transport, inbound, TEST_WAY))
			})
		});
		(connector, server_sides)
	}

	/// The session's phase, as a caller from before there were several servers asks it.
	fn phase(snapshot: &Snapshot) -> Option<Phase> {
		snapshot.session().and_then(|session| session.phase)
	}

	/// The way every in-memory connection claims to have come in by.
	const TEST_WAY: Way = Way {
		port: 8200,
		security: Security::None,
		ms: 1,
		pin: None,
	};

	type FakeServer = (
		tokio::io::Lines<BufReader<tokio::io::ReadHalf<DuplexStream>>>,
		tokio::io::WriteHalf<DuplexStream>,
	);

	/// Plays the server through one login of `me`: greeting, acceptance, end of the flood.
	async fn accept_login(server: DuplexStream) -> FakeServer {
		accept_login_with(server, b"").await
	}

	/// The same, with `more` of the login flood before its end — a room, say.
	async fn accept_login_with(server: DuplexStream, more: &[u8]) -> FakeServer {
		let (read, mut write) = tokio::io::split(server);
		let mut lines = BufReader::new(read).lines();
		write.write_all(b"TASSERVER 0.38 * 8201 0\n").await.unwrap();
		let sent = lines.next_line().await.unwrap().unwrap();
		assert!(sent.starts_with("LOGIN me "), "{sent}");
		write
			.write_all(b"ACCEPTED me\nADDUSER me SE 1 LuaLobby Chobby\n")
			.await
			.unwrap();
		write.write_all(more).await.unwrap();
		write.write_all(b"LOGININFOEND\n").await.unwrap();
		(lines, write)
	}

	/// A connector that reaches each host's own fake server, and never
	/// answers for a host it has none for: a server that hangs.
	fn in_memory_hosts(hosts: &[&str]) -> (Connector, HashMap<String, DuplexStream>) {
		let mut clients = HashMap::new();
		let mut servers = HashMap::new();
		for host in hosts {
			let (client, server) = tokio::io::duplex(64 * 1024);
			clients.insert((*host).to_owned(), client);
			servers.insert((*host).to_owned(), server);
		}
		let clients = std::sync::Mutex::new(clients);
		let connector: Connector = Arc::new(move |endpoint: Endpoint, policy| {
			let stream = clients.lock().unwrap().remove(&endpoint.host);
			Box::pin(async move {
				let Some(stream) = stream else {
					return std::future::pending().await;
				};
				let (transport, inbound) = Transport::from_stream(stream, policy);
				Ok((transport, inbound, TEST_WAY))
			})
		});
		(connector, servers)
	}

	fn log_in(client: &Client, host: &str) -> tokio::task::JoinHandle<Result<(), ClientError>> {
		let client = client.clone();
		let endpoint = Endpoint::new(host);
		tokio::spawn(async move {
			client
				.login(endpoint, LoginRequest::new("me", "pw", "test", "h h"))
				.await
		})
	}

	/// Every server's phase, by id, as the front end would be told it.
	async fn phases(client: &Client) -> Vec<(String, Option<Phase>)> {
		client
			.snapshot()
			.await
			.unwrap()
			.servers
			.into_iter()
			.map(|server| (server.server, server.phase))
			.collect()
	}

	/// Room 5, hosted by `host`, as a login flood lists it.
	const ROOM: &[u8] =
		b"ADDUSER host DE 2 SPADS\nBATTLEOPENED 5 0 0 host 1.2.3.4 8452 16 0 0 h R\tv\tm\tt\tg\n";

	#[tokio::test]
	async fn a_rooms_command_reaches_the_view_without_a_word_from_the_server() {
		// A ready given while queued sends nothing, so no echo would carry it.
		let (connector, mut servers) = in_memory_hosts(&["a"]);
		let client = spawn(connector);
		let ui = Collector::default();
		client.subscribe(ui.clone()).await.unwrap();
		let a = log_in(&client, "a");
		let (mut lines, mut write) = accept_login_with(servers.remove("a").unwrap(), ROOM).await;
		a.await.unwrap().unwrap();
		let joining = tokio::spawn({
			let client = client.clone();
			async move { client.join_battle("a".into(), 5, None).await }
		});
		line_starting_with(&mut lines, "JOINBATTLE 5").await;
		write
			.write_all(b"JOINBATTLE 5 h\nJOINEDBATTLE 5 me\ns.battle.queue_status 5\tme\n")
			.await
			.unwrap();
		joining.await.unwrap().unwrap();
		let intent_shown = |intent: IntentView| {
			let ui = ui.clone();
			tokio::time::timeout(Duration::from_secs(2), async move {
				loop {
					let shown = ui
						.take()
						.into_iter()
						.filter_map(|m| match m {
							UiMessage::Deltas { deltas, .. } => Some(deltas),
							_ => None,
						})
						.flatten()
						.any(|d| matches!(d, Delta::MyBattle(Some(ref my)) if my.intent == intent));
					if shown {
						return;
					}
					tokio::time::sleep(Duration::from_millis(20)).await;
				}
			})
		};
		// Queued, which is wanting to play.
		assert!(intent_shown(IntentView::Play).await.is_ok());

		client.set_ready(true).await.unwrap();
		assert!(
			intent_shown(IntentView::Ready).await.is_ok(),
			"the view was never told"
		);
		client.shutdown().await;
	}

	#[tokio::test]
	async fn two_servers_are_logged_in_side_by_side() {
		let (connector, mut servers) = in_memory_hosts(&["a", "b"]);
		let client = spawn(connector);
		let a = log_in(&client, "a");
		let b = log_in(&client, "b");
		let _a = accept_login(servers.remove("a").unwrap()).await;
		let _b = accept_login(servers.remove("b").unwrap()).await;
		a.await.unwrap().unwrap();
		b.await.unwrap().unwrap();
		assert_eq!(
			phases(&client).await,
			[
				("a".to_owned(), Some(Phase::Ready)),
				("b".to_owned(), Some(Phase::Ready))
			]
		);
		client.shutdown().await;
	}

	/// Waiting for a login is waiting for one on that server, however long it
	/// takes and whoever makes it; one already there is no wait.
	#[tokio::test]
	async fn a_wait_for_a_login_ends_with_that_servers() {
		let (connector, mut servers) = in_memory_hosts(&["a", "b"]);
		let client = spawn(connector);
		let mut waiting = tokio::spawn({
			let client = client.clone();
			async move { client.logged_in("a".into()).await }
		});

		let b = log_in(&client, "b");
		let _b = accept_login(servers.remove("b").unwrap()).await;
		b.await.unwrap().unwrap();
		let early = tokio::time::timeout(Duration::from_millis(100), &mut waiting).await;
		assert!(early.is_err(), "b is not a");

		let a = log_in(&client, "a");
		let _a = accept_login(servers.remove("a").unwrap()).await;
		a.await.unwrap().unwrap();
		waiting.await.unwrap().unwrap();

		let again = client.logged_in("a".into());
		tokio::time::timeout(Duration::from_secs(2), again)
			.await
			.expect("there already")
			.unwrap();
		client.shutdown().await;
	}

	#[tokio::test]
	async fn a_server_that_hangs_holds_nobody_else_up() {
		let (connector, mut servers) = in_memory_hosts(&["b"]);
		let client = spawn(connector);
		let _hanging = log_in(&client, "slow");
		let b = log_in(&client, "b");
		let _b = accept_login(servers.remove("b").unwrap()).await;
		tokio::time::timeout(Duration::from_secs(2), b)
			.await
			.expect("b is in without waiting on the other")
			.unwrap()
			.unwrap();
		let known = phases(&client).await;
		assert!(known.contains(&("b".to_owned(), Some(Phase::Ready))));
		client.shutdown().await;
	}

	#[tokio::test]
	async fn one_room_at_a_time_and_its_words_go_to_its_server() {
		let (connector, mut servers) = in_memory_hosts(&["a", "b"]);
		let client = spawn(connector);
		let a = log_in(&client, "a");
		let b = log_in(&client, "b");
		let (mut a_lines, mut a_write) =
			accept_login_with(servers.remove("a").unwrap(), ROOM).await;
		let (mut b_lines, mut b_write) =
			accept_login_with(servers.remove("b").unwrap(), ROOM).await;
		a.await.unwrap().unwrap();
		b.await.unwrap().unwrap();

		let joining = tokio::spawn({
			let client = client.clone();
			async move { client.join_battle("a".into(), 5, None).await }
		});
		line_starting_with(&mut a_lines, "JOINBATTLE 5").await;
		a_write
			.write_all(b"JOINBATTLE 5 h\nJOINEDBATTLE 5 me\n")
			.await
			.unwrap();
		joining.await.unwrap().unwrap();

		// The room we are in, asked for again, is answered at once: the server
		// has nothing to say to a join it already granted.
		tokio::time::timeout(
			Duration::from_secs(2),
			client.join_battle("a".into(), 5, None),
		)
		.await
		.expect("answered without the server")
		.unwrap();

		// A join the other server refuses costs nothing: the room is kept.
		let joining = tokio::spawn({
			let client = client.clone();
			async move { client.join_battle("b".into(), 5, None).await }
		});
		line_starting_with(&mut b_lines, "JOINBATTLE 5").await;
		b_write
			.write_all(b"JOINBATTLEFAILED wrong password\n")
			.await
			.unwrap();
		assert!(joining.await.unwrap().is_err());
		let snapshot = client.snapshot().await.unwrap();
		let (kept, _) = snapshot.room().expect("still in the first room");
		assert_eq!(kept.server, "a");

		// The same room number on the other server is another room: once
		// let in there, the first is left.
		let joining = tokio::spawn({
			let client = client.clone();
			async move { client.join_battle("b".into(), 5, None).await }
		});
		line_starting_with(&mut b_lines, "JOINBATTLE 5").await;
		b_write
			.write_all(b"JOINBATTLE 5 h\nJOINEDBATTLE 5 me\n")
			.await
			.unwrap();
		joining.await.unwrap().unwrap();
		line_starting_with(&mut a_lines, "LEAVEBATTLE").await;

		client.say("hello".into()).await.unwrap();
		assert_eq!(
			line_starting_with(&mut b_lines, "SAYBATTLE ").await,
			"SAYBATTLE hello"
		);
		let snapshot = client.snapshot().await.unwrap();
		let (room_server, room) = snapshot.room().expect("a room");
		assert_eq!((room_server.server.as_str(), room.id), ("b", 5));
		client.shutdown().await;
	}

	/// In room 5 with room 6 next door, one command let through a second: a
	/// paste of a few is still going out when we move.
	async fn in_a_room_with_one_next_door() -> (Client, Collector, FakeServer) {
		let mut policy = ThrottlePolicy::default();
		policy.areas.insert(
			Area::BattleCommand,
			spring_protocol::policy::Limit::Window {
				max: 1,
				window_secs: 1.0,
			},
		);
		let (connector, mut servers) = in_memory_hosts(&["a"]);
		let client = spawn_paced(connector, policy);
		let ui = Collector::default();
		client.subscribe(ui.clone()).await.unwrap();
		let a = log_in(&client, "a");
		let next_door = b"ADDUSER host2 DE 3 SPADS\nBATTLEOPENED 6 0 0 host2 1.2.3.4 8453 16 0 0 h R\tv\tm\tt\tg\n";
		let rooms = [ROOM, next_door].concat();
		let mut server = accept_login_with(servers.remove("a").unwrap(), &rooms).await;
		a.await.unwrap().unwrap();
		let_into(&client, &mut server, 5).await;
		(client, ui, server)
	}

	/// Asks for room `id` on "a", and has the server grant it.
	async fn let_into(client: &Client, (lines, write): &mut FakeServer, id: u32) {
		let joining = tokio::spawn({
			let client = client.clone();
			async move { client.join_battle("a".into(), id, None).await }
		});
		line_starting_with(lines, &format!("JOINBATTLE {id}")).await;
		write
			.write_all(format!("JOINBATTLE {id} h\nJOINEDBATTLE {id} me\n").as_bytes())
			.await
			.unwrap();
		joining.await.unwrap().unwrap();
	}

	/// Waits until the view is told of a paste that `fits`.
	async fn paste_shown(ui: &Collector, fits: impl Fn(&PasteStatus) -> bool) {
		tokio::time::timeout(Duration::from_secs(3), async {
			loop {
				let shown = ui
					.take()
					.into_iter()
					.filter_map(|m| match m {
						UiMessage::Deltas { deltas, .. } => Some(deltas),
						_ => None,
					})
					.flatten()
					.any(|d| matches!(d, Delta::Paste(ref paste) if fits(paste)));
				if shown {
					return;
				}
				tokio::time::sleep(Duration::from_millis(20)).await;
			}
		})
		.await
		.expect("the paste looked for");
	}

	/// `SAYBATTLE` names no room, so a line still waiting its turn would be
	/// said in whichever room we are in by then.
	#[tokio::test]
	async fn the_rest_of_a_paste_is_not_said_in_the_next_room() {
		let (client, ui, mut server) = in_a_room_with_one_next_door().await;
		client
			.say("!bset a 1\n!bset b 1\n!bset c 1".into())
			.await
			.unwrap();
		line_starting_with(&mut server.0, "SAYBATTLE !bset a 1").await;
		let_into(&client, &mut server, 6).await;

		// Behind anything left over: commands go out in the order they came.
		client.say("!status".into()).await.unwrap();
		assert_eq!(
			line_starting_with(&mut server.0, "SAYBATTLE ").await,
			"SAYBATTLE !status"
		);
		paste_shown(&ui, |paste| *paste == PasteStatus::Idle).await;
		client.shutdown().await;
	}

	#[tokio::test]
	async fn how_a_paste_went_is_not_told_in_the_next_room() {
		let (client, ui, mut server) = in_a_room_with_one_next_door().await;
		// Chat is answered by nobody, so it is done once it has left.
		client.say("hi\nthere".into()).await.unwrap();
		paste_shown(&ui, |paste| matches!(paste, PasteStatus::Done { .. })).await;

		let_into(&client, &mut server, 6).await;
		paste_shown(&ui, |paste| *paste == PasteStatus::Idle).await;
		client.shutdown().await;
	}

	/// A second click on a room while its host takes its time is the same
	/// join: one `JOINBATTLE` goes out, and both clicks are answered when it
	/// lands.
	/// The room takes five status changes in eight seconds; the sixth waits,
	/// and the seat bar draws the wait from the view.
	#[tokio::test]
	async fn a_status_the_flood_window_holds_reaches_the_view() {
		let (connector, mut servers) = in_memory_hosts(&["a"]);
		let client = spawn(connector);
		let ui = Collector::default();
		client.subscribe(ui.clone()).await.unwrap();
		let a = log_in(&client, "a");
		let (mut lines, mut write) = accept_login_with(servers.remove("a").unwrap(), ROOM).await;
		a.await.unwrap().unwrap();
		let joining = tokio::spawn({
			let client = client.clone();
			async move { client.join_battle("a".into(), 5, None).await }
		});
		line_starting_with(&mut lines, "JOINBATTLE 5").await;
		write
			.write_all(b"JOINBATTLE 5 h\nJOINEDBATTLE 5 me\nREQUESTBATTLESTATUS\n")
			.await
			.unwrap();
		joining.await.unwrap().unwrap();

		client.take_seat(1, 0, false).await.unwrap();
		for side in [1, 0, 1, 0, 1] {
			client.set_side(side).await.unwrap();
		}

		let held_shown = tokio::time::timeout(Duration::from_secs(2), async {
			loop {
				let shown = ui
					.take()
					.into_iter()
					.filter_map(|m| match m {
						UiMessage::Deltas { deltas, .. } => Some(deltas),
						_ => None,
					})
					.flatten()
					.any(
						|d| matches!(d, Delta::MyBattle(Some(ref my)) if my.held_until_ms.is_some()),
					);
				if shown {
					return;
				}
				tokio::time::sleep(Duration::from_millis(20)).await;
			}
		})
		.await;
		assert!(held_shown.is_ok(), "the held status never reached the view");
		client.shutdown().await;
	}

	#[tokio::test]
	async fn a_second_ask_for_the_room_on_its_way_is_answered_with_the_first() {
		let (connector, mut servers) = in_memory_hosts(&["a"]);
		let client = spawn(connector);
		let a = log_in(&client, "a");
		let (mut lines, mut write) = accept_login_with(servers.remove("a").unwrap(), ROOM).await;
		a.await.unwrap().unwrap();

		let first = tokio::spawn({
			let client = client.clone();
			async move { client.join_battle("a".into(), 5, None).await }
		});
		let asked = line_starting_with(&mut lines, "JOINBATTLE 5").await;
		let second = client.join_battle("a".into(), 5, None);
		tokio::pin!(second);
		// One poll puts the ask on the runtime's channel, and the snapshot asked
		// behind it comes back once the runtime has handled it.
		assert!(
			tokio::time::timeout(Duration::ZERO, &mut second)
				.await
				.is_err()
		);
		client.snapshot().await.unwrap();

		let password = asked.rsplit(' ').next().unwrap();
		write
			.write_all(
				format!("JOINBATTLE 5 h\nJOINEDBATTLE 5 me {password}\nREQUESTBATTLESTATUS\n")
					.as_bytes(),
			)
			.await
			.unwrap();
		first.await.unwrap().expect("the first click is answered");
		second.await.expect("the second click is answered");
		loop {
			let line = line_starting_with(&mut lines, "").await;
			assert!(!line.starts_with("JOINBATTLE"), "asked twice: {line}");
			if line.starts_with("MYBATTLESTATUS") {
				break;
			}
		}
		client.shutdown().await;
	}

	#[tokio::test]
	async fn away_reaches_every_server_and_logout_one_or_all() {
		let (connector, mut servers) = in_memory_hosts(&["a", "b"]);
		let client = spawn(connector);
		let a = log_in(&client, "a");
		let b = log_in(&client, "b");
		let (mut a_lines, _a_write) = accept_login(servers.remove("a").unwrap()).await;
		let (mut b_lines, _b_write) = accept_login(servers.remove("b").unwrap()).await;
		a.await.unwrap().unwrap();
		b.await.unwrap().unwrap();

		client.set_away(true).await.unwrap();
		line_starting_with(&mut a_lines, "MYSTATUS").await;
		line_starting_with(&mut b_lines, "MYSTATUS").await;

		client.logout(Some("a".into())).await.unwrap();
		assert_eq!(
			phases(&client).await,
			[("b".to_owned(), Some(Phase::Ready))],
			"logged out of one, the other stays"
		);
		client.logout(None).await.unwrap();
		assert!(phases(&client).await.is_empty(), "and then of every one");
		client.shutdown().await;
	}

	#[tokio::test]
	async fn a_drop_is_retried_for_that_server_alone() {
		let (connector, mut servers) = in_memory_hosts(&["a", "b"]);
		let client = spawn(connector);
		let a = log_in(&client, "a");
		let b = log_in(&client, "b");
		let a_server = accept_login(servers.remove("a").unwrap()).await;
		let _b = accept_login(servers.remove("b").unwrap()).await;
		a.await.unwrap().unwrap();
		b.await.unwrap().unwrap();

		drop(a_server);
		tokio::time::sleep(Duration::from_millis(100)).await;
		let snapshot = client.snapshot().await.unwrap();
		let by_id: HashMap<_, _> = snapshot
			.servers
			.iter()
			.map(|server| (server.server.as_str(), (server.phase, server.retry_in)))
			.collect();
		let (phase, retry_in) = by_id["a"];
		assert_eq!(phase, None);
		assert!(retry_in.is_some(), "a comes back on its own");
		assert_eq!(by_id["b"], (Some(Phase::Ready), None), "b never noticed");
		client.shutdown().await;
	}

	#[tokio::test]
	async fn a_connect_that_lands_after_the_logout_is_dropped() {
		let gate = Arc::new(tokio::sync::Notify::new());
		let (stream, _server) = tokio::io::duplex(1024);
		let stream = std::sync::Mutex::new(Some(stream));
		let connector: Connector = Arc::new({
			let gate = Arc::clone(&gate);
			move |_endpoint, policy| {
				let stream = stream.lock().unwrap().take().expect("one connect");
				let gate = Arc::clone(&gate);
				Box::pin(async move {
					gate.notified().await;
					let (transport, inbound) = Transport::from_stream(stream, policy);
					Ok((transport, inbound, TEST_WAY))
				})
			}
		});
		let client = spawn(connector);
		let login = log_in(&client, "a");
		tokio::time::sleep(Duration::from_millis(50)).await;
		client.logout(Some("a".into())).await.unwrap();
		gate.notify_one();

		assert!(matches!(
			login.await.unwrap(),
			Err(ClientError::Refused(reason)) if reason.contains("logged out")
		));
		assert!(phases(&client).await.is_empty(), "nothing left of it");
	}

	#[tokio::test]
	async fn a_logout_frees_the_server_for_a_new_login_at_once() {
		// The first connect never comes back; the second is answered.
		let (stream, server) = tokio::io::duplex(64 * 1024);
		let streams = std::sync::Mutex::new(vec![Some(stream), None]);
		let connector: Connector = Arc::new(move |_endpoint, policy| {
			let stream = streams.lock().unwrap().pop().expect("two connects");
			Box::pin(async move {
				let Some(stream) = stream else {
					return std::future::pending().await;
				};
				let (transport, inbound) = Transport::from_stream(stream, policy);
				Ok((transport, inbound, TEST_WAY))
			})
		});
		let client = spawn(connector);
		let _hanging = log_in(&client, "a");
		tokio::time::sleep(Duration::from_millis(50)).await;
		assert_eq!(
			phases(&client).await,
			[("a".to_owned(), Some(Phase::Connecting))],
			"a connect that is out shows as one"
		);
		client.logout(Some("a".into())).await.unwrap();

		let again = log_in(&client, "a");
		let _server = accept_login(server).await;
		again.await.unwrap().unwrap();
		assert_eq!(
			phases(&client).await,
			[("a".to_owned(), Some(Phase::Ready))]
		);
		client.shutdown().await;
	}

	/// A content folder nothing is put in. The runtime's tests never see this
	/// machine's installs: a game left running from one is otherwise taken
	/// over, and content missing from them fetched into them.
	fn scratch() -> DataDirs {
		DataDirs::only(std::env::temp_dir().join("modlobby-runtime-tests"))
	}

	fn spawn(connector: Connector) -> Client {
		spawn_paced(connector, ThrottlePolicy::default())
	}

	fn spawn_paced(connector: Connector, policy: ThrottlePolicy) -> Client {
		Client::spawn_with(
			policy,
			Hardware::stub(),
			connector,
			Arc::new(latency::Unmeasured),
			None,
			Some(scratch()),
			Arc::new(sandbox::Refuse {
				reason: "no sandbox in tests".into(),
			}),
		)
	}

	#[tokio::test]
	async fn reconnect_on_request_logs_in_again_with_the_same_credentials() {
		let (connector, mut servers) = in_memory_many(2);
		let second = servers.pop().unwrap();
		let first = servers.pop().unwrap();
		let client = spawn(connector);
		let ui = Collector::default();
		client.subscribe(ui.clone()).await.unwrap();

		let endpoint = Endpoint::new("test");
		let login = tokio::spawn({
			let client = client.clone();
			async move {
				client
					.login(endpoint, LoginRequest::new("me", "pw", "test", "h h"))
					.await
			}
		});
		let server = accept_login(first).await;
		login.await.unwrap().unwrap();

		// The server goes away. The runtime's own retry is armed but waits.
		drop(server);
		tokio::time::sleep(Duration::from_millis(100)).await;
		assert_eq!(phase(&client.snapshot().await.unwrap()), None);

		let reconnect = tokio::spawn({
			let client = client.clone();
			async move { client.reconnect("test".into(), None).await }
		});
		let _server = accept_login(second).await;
		reconnect.await.unwrap().unwrap();
		assert_eq!(phase(&client.snapshot().await.unwrap()), Some(Phase::Ready));
		client.shutdown().await;
	}

	#[tokio::test]
	async fn a_reconnect_goes_over_the_server_as_it_is_set_up_now() {
		let (inner, mut servers) = in_memory_many(2);
		let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
		let connector: Connector = Arc::new({
			let asked = Arc::clone(&asked);
			move |endpoint: Endpoint, policy| {
				asked.lock().unwrap().push(endpoint.allow_plain);
				inner(endpoint, policy)
			}
		});
		let second = servers.pop().unwrap();
		let first = servers.pop().unwrap();
		let client = spawn(connector);
		let login = log_in(&client, "test");
		let server = accept_login(first).await;
		login.await.unwrap().unwrap();

		// Plaintext allowed since: the reconnect is told, and the login's
		// own endpoint is not what goes out again.
		drop(server);
		tokio::time::sleep(Duration::from_millis(100)).await;
		let now = Endpoint {
			allow_plain: true,
			..Endpoint::new("test")
		};
		let reconnect = tokio::spawn({
			let client = client.clone();
			async move { client.reconnect("test".into(), Some(now)).await }
		});
		let _server = accept_login(second).await;
		reconnect.await.unwrap().unwrap();
		assert_eq!(*asked.lock().unwrap(), [false, true]);
		client.shutdown().await;
	}

	#[tokio::test]
	async fn the_way_that_worked_is_tried_first_next_time_until_it_is_forgotten() {
		let (inner, mut servers) = in_memory_many(2);
		let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
		let connector: Connector = Arc::new({
			let asked = Arc::clone(&asked);
			move |endpoint: Endpoint, policy| {
				asked.lock().unwrap().push(endpoint.preferred);
				inner(endpoint, policy)
			}
		});
		let second = servers.pop().unwrap();
		let first = servers.pop().unwrap();
		let client = spawn(connector);
		client.subscribe(Collector::default()).await.unwrap();

		let login = tokio::spawn({
			let client = client.clone();
			async move {
				let request = LoginRequest::new("me", "pw", "test", "h h");
				client.login(Endpoint::new("test"), request).await
			}
		});
		let server = accept_login(first).await;
		login.await.unwrap().unwrap();
		let remembered = client.snapshot().await.unwrap().ways;
		assert_eq!(remembered.get("test"), Some(&TEST_WAY.to_string()));

		drop(server);
		tokio::time::sleep(Duration::from_millis(100)).await;
		let reconnect = tokio::spawn({
			let client = client.clone();
			async move { client.reconnect("test".into(), None).await }
		});
		let _server = accept_login(second).await;
		reconnect.await.unwrap().unwrap();
		assert_eq!(*asked.lock().unwrap(), [None, Some(TEST_WAY)]);

		client.forget_way("TEST".into()).await.unwrap();
		assert!(client.snapshot().await.unwrap().ways.is_empty());
		client.shutdown().await;
	}

	#[tokio::test]
	async fn a_session_is_filed_under_its_server() {
		let (connector, server) = in_memory();
		let client = spawn(connector);
		let ui = Collector::default();
		client.subscribe(ui.clone()).await.unwrap();
		let login = tokio::spawn({
			let client = client.clone();
			async move {
				let request = LoginRequest::new("me", "pw", "test", "h h");
				client.login(Endpoint::new(" Test "), request).await
			}
		});
		let _server = accept_login(server).await;
		login.await.unwrap().unwrap();

		let snapshot = client.snapshot().await.unwrap();
		let servers: Vec<&str> = snapshot.servers.iter().map(|s| s.server.as_str()).collect();
		assert_eq!(
			servers,
			["test"],
			"one session, under the trimmed, lowercased host"
		);
		for message in ui.take() {
			if let UiMessage::Deltas { server, deltas } = message
				&& deltas.iter().any(|delta| matches!(delta, Delta::Phase(_)))
			{
				assert_eq!(server.as_deref(), Some("test"));
			}
		}
		client.shutdown().await;
	}

	#[tokio::test]
	async fn reconnect_before_any_login_has_nothing_to_use() {
		let (connector, _server) = in_memory();
		let client = spawn(connector);
		assert!(matches!(
			client.reconnect("test".into(), None).await,
			Err(ClientError::NoCredentials)
		));
		client.shutdown().await;
	}

	/// Plays the server through a registration: the greeting and the account
	/// made on the first connection, which is then let go; on the second, the
	/// agreement the first login is answered with. The trailing empty
	/// `AGREEMENT ` is teiserver's own (`spring_out.ex:111-121`).
	async fn accept_registration(made_on: DuplexStream, logged_in_on: DuplexStream) -> FakeServer {
		let (read, mut write) = tokio::io::split(made_on);
		let mut lines = BufReader::new(read).lines();
		write.write_all(b"TASSERVER 0.38 * 8201 0\n").await.unwrap();
		let sent = lines.next_line().await.unwrap().unwrap();
		assert!(sent.starts_with("REGISTER me "), "{sent}");
		write.write_all(b"REGISTRATIONACCEPTED\n").await.unwrap();
		// Nothing more on this one: uberserver would refuse a login here.
		assert_eq!(lines.next_line().await.unwrap(), None, "hung up");
		agree(logged_in_on).await
	}

	/// The server answering an unverified account's login with its agreement.
	async fn agree(server: DuplexStream) -> FakeServer {
		let (read, mut write) = tokio::io::split(server);
		let mut lines = BufReader::new(read).lines();
		write.write_all(b"TASSERVER 0.38 * 8201 0\n").await.unwrap();
		let sent = lines.next_line().await.unwrap().unwrap();
		assert!(sent.starts_with("LOGIN me "), "{sent}");
		write
			.write_all(
				b"AGREEMENT Read the terms at https://example/privacy\nAGREEMENT \nAGREEMENTEND\n",
			)
			.await
			.unwrap();
		(lines, write)
	}

	fn registering(client: &Client) -> tokio::task::JoinHandle<Result<Vec<String>, ClientError>> {
		let client = client.clone();
		let endpoint = Endpoint::new("test");
		tokio::spawn(async move {
			client
				.register(
					endpoint,
					LoginRequest::new("me", "pw", "test", "h h"),
					"a@b.c".into(),
					"pw".into(),
				)
				.await
		})
	}

	#[tokio::test]
	async fn registering_logs_in_on_a_fresh_connection_and_answers_with_the_agreement() {
		let (connector, mut servers) = in_memory_many(2);
		let client = spawn(connector);
		let made = registering(&client);
		let _server = accept_registration(servers.remove(0), servers.remove(0)).await;

		let agreement = made.await.unwrap().unwrap();
		assert_eq!(agreement, ["Read the terms at https://example/privacy", ""]);
		// Still connected: the code has nowhere else to go.
		assert_eq!(
			phase(&client.snapshot().await.unwrap()),
			Some(Phase::AwaitingLogin)
		);
		client.shutdown().await;
	}

	#[tokio::test]
	async fn a_confirmed_code_finishes_the_login_that_registering_started() {
		let (connector, mut servers) = in_memory_many(2);
		let client = spawn(connector);
		let made = registering(&client);
		let (mut lines, mut write) =
			accept_registration(servers.remove(0), servers.remove(0)).await;
		made.await.unwrap().unwrap();

		let confirming = tokio::spawn({
			let client = client.clone();
			async move {
				client
					.confirm_agreement("test".into(), "A1B2C3".into())
					.await
			}
		});
		let sent = lines.next_line().await.unwrap().unwrap();
		assert_eq!(sent, "CONFIRMAGREEMENT A1B2C3");
		// teiserver verifies the account and runs the whole login on it.
		write
			.write_all(b"ACCEPTED me\nADDUSER me SE 1 LuaLobby Chobby\nLOGININFOEND\n")
			.await
			.unwrap();

		confirming.await.unwrap().unwrap();
		assert_eq!(phase(&client.snapshot().await.unwrap()), Some(Phase::Ready));
		client.shutdown().await;
	}

	#[tokio::test]
	async fn a_wrong_code_answers_the_caller_rather_than_failing_silently() {
		let (connector, mut servers) = in_memory_many(2);
		let client = spawn(connector);
		let made = registering(&client);
		let (mut lines, mut write) =
			accept_registration(servers.remove(0), servers.remove(0)).await;
		made.await.unwrap().unwrap();

		let confirming = tokio::spawn({
			let client = client.clone();
			async move { client.confirm_agreement("test".into(), "nope".into()).await }
		});
		lines.next_line().await.unwrap().unwrap();
		write.write_all(b"DENIED Incorrect code\n").await.unwrap();

		let answer = confirming.await.unwrap();
		assert!(
			matches!(&answer, Err(ClientError::LoginDenied(reason)) if reason == "Incorrect code"),
			"{answer:?}"
		);
		client.shutdown().await;
	}

	/// Greets with `TASSERVER`, takes the `LOGIN`, and answers it with `denied`.
	async fn deny_login(server: DuplexStream, denied: &[u8]) -> FakeServer {
		let (read, mut write) = tokio::io::split(server);
		let mut lines = BufReader::new(read).lines();
		write.write_all(b"TASSERVER 0.38 * 8201 0\n").await.unwrap();
		let sent = lines.next_line().await.unwrap().unwrap();
		assert!(sent.starts_with("LOGIN me "), "{sent}");
		write.write_all(denied).await.unwrap();
		(lines, write)
	}

	#[tokio::test]
	async fn a_refused_password_is_a_login_denial() {
		let (connector, server) = in_memory();
		let client = spawn(connector);
		let login = log_in(&client, "a");
		let _server = deny_login(server, b"DENIED Invalid password\n").await;

		let answer = login.await.unwrap();
		assert!(
			matches!(&answer, Err(ClientError::LoginDenied(reason)) if reason == "Invalid password"),
			"{answer:?}"
		);
		client.shutdown().await;
	}

	#[tokio::test]
	async fn a_flood_refusal_is_not_a_login_denial() {
		let (connector, server) = in_memory();
		let client = spawn(connector);
		let login = log_in(&client, "a");
		let _server = deny_login(
			server,
			b"DENIED Flood protection - Please wait 20 seconds and try again\n",
		)
		.await;

		let answer = login.await.unwrap();
		assert!(
			matches!(&answer, Err(ClientError::Refused(reason)) if reason.starts_with("Flood protection")),
			"{answer:?}"
		);
		client.shutdown().await;
	}

	#[tokio::test]
	async fn a_registration_the_server_refuses_leaves_nothing_to_reconnect_with() {
		let (connector, mut servers) = in_memory_many(1);
		let client = spawn(connector);
		let made = registering(&client);

		let (read, mut write) = tokio::io::split(servers.remove(0));
		let mut lines = BufReader::new(read).lines();
		write.write_all(b"TASSERVER 0.38 * 8201 0\n").await.unwrap();
		lines.next_line().await.unwrap().unwrap();
		write
			.write_all(b"REGISTRATIONDENIED Username already taken\n")
			.await
			.unwrap();

		let answer = made.await.unwrap();
		assert!(
			matches!(&answer, Err(ClientError::NameTaken(r)) if r == "Username already taken"),
			"{answer:?}"
		);
		// No account was made, so nothing was left behind to come back to.
		assert!(matches!(
			client.reconnect("test".into(), None).await,
			Err(ClientError::NoCredentials)
		));
		client.shutdown().await;
	}

	#[tokio::test]
	async fn an_unconfirmed_account_logging_in_is_answered_with_the_agreement_and_kept_on() {
		let (connector, mut servers) = in_memory_many(1);
		let client = spawn(connector);
		let login = tokio::spawn({
			let client = client.clone();
			async move {
				let request = LoginRequest::new("me", "pw", "test", "h h");
				client.login(Endpoint::new("test"), request).await
			}
		});
		let (mut lines, _write) = agree(servers.remove(0)).await;

		let answer = login.await.unwrap();
		let Err(unverified @ ClientError::Unverified(_)) = answer else {
			panic!("{answer:?}");
		};
		// The server's words, blank lines left out, are what the person reads.
		assert_eq!(
			unverified.to_string(),
			"Read the terms at https://example/privacy"
		);
		// Still connected, for the code.
		let _confirming = tokio::spawn({
			let client = client.clone();
			async move { client.confirm_agreement("test".into(), "9953".into()).await }
		});
		assert_eq!(
			lines.next_line().await.unwrap().unwrap(),
			"CONFIRMAGREEMENT 9953"
		);
		client.shutdown().await;
	}

	#[tokio::test]
	async fn confirming_with_no_connection_says_so() {
		let (connector, _server) = in_memory();
		let client = spawn(connector);
		assert!(matches!(
			client
				.confirm_agreement("test".into(), "A1B2C3".into())
				.await,
			Err(ClientError::NotConnected)
		));
		client.shutdown().await;
	}

	#[tokio::test]
	async fn login_flood_yields_one_snapshot_then_deltas() {
		let (connector, server) = in_memory();
		let (server_read, mut server_write) = tokio::io::split(server);
		let mut server_lines = BufReader::new(server_read).lines();

		let client = Client::spawn_with(
			ThrottlePolicy::default(),
			Hardware::stub(),
			connector,
			Arc::new(latency::Unmeasured),
			None,
			Some(scratch()),
			Arc::new(sandbox::Refuse {
				reason: "no sandbox in tests".into(),
			}),
		);
		let ui = Collector::default();
		client.subscribe(ui.clone()).await.unwrap();

		let endpoint = Endpoint::new("test");
		let login = tokio::spawn({
			let client = client.clone();
			async move {
				client
					.login(endpoint, LoginRequest::new("me", "pw", "test", "h h"))
					.await
			}
		});

		server_write
			.write_all(b"TASSERVER 0.38 * 8201 0\n")
			.await
			.unwrap();
		let sent = server_lines.next_line().await.unwrap().unwrap();
		assert!(sent.starts_with("LOGIN me "), "{sent}");
		server_write
			.write_all(
				b"ACCEPTED me\nADDUSER me SE 1 LuaLobby Chobby\nADDUSER host GB 2 SPADS\n\
                  BATTLEOPENED 5 0 0 host 1.2.3.4 8452 16 0 0 h R\tv\tm\tt\tg\nLOGININFOEND\n",
			)
			.await
			.unwrap();
		login.await.unwrap().unwrap();

		server_write
			.write_all(b"ADDUSER bob DE 3 x\n")
			.await
			.unwrap();
		tokio::time::sleep(Duration::from_millis(100)).await;

		let messages = ui.take();
		let snapshot_at = messages
			.iter()
			.position(|m| matches!(m, UiMessage::Session(s) if s.phase == Some(Phase::Ready)))
			.expect("the session, once ready");
		if let UiMessage::Session(session) = &messages[snapshot_at] {
			assert_eq!(session.server, "test");
			assert_eq!(session.battles.len(), 1);
			assert_eq!(session.users.len(), 2);
		}
		let after: Vec<&Delta> = messages[snapshot_at + 1..]
			.iter()
			.filter_map(|m| match m {
				UiMessage::Deltas { deltas, .. } => Some(deltas.iter()),
				_ => None,
			})
			.flatten()
			.collect();
		assert!(
			after
				.iter()
				.any(|d| matches!(d, Delta::UserAdded(u) if u.name == "bob"))
		);

		assert_eq!(
			client
				.snapshot()
				.await
				.unwrap()
				.session()
				.unwrap()
				.users
				.len(),
			3
		);
		client.shutdown().await;
	}

	/// The app logs in before its window exists, and a quick server has said
	/// all it has to say by the time anyone asks.
	#[tokio::test]
	async fn what_was_said_with_nobody_listening_reaches_the_first_to_listen() {
		let (connector, server) = in_memory();
		let (server_read, mut server_write) = tokio::io::split(server);
		let mut server_lines = BufReader::new(server_read).lines();
		let client = spawn(connector);

		let login = log_in(&client, "test");
		server_write
			.write_all(b"TASSERVER 0.38 * 8201 0\n")
			.await
			.unwrap();
		let sent = server_lines.next_line().await.unwrap().unwrap();
		assert!(sent.starts_with("LOGIN me "), "{sent}");
		server_write
			.write_all(
				b"ACCEPTED me\nMOTD read the rules\nADDUSER me SE 1 LuaLobby Chobby\nLOGININFOEND\n",
			)
			.await
			.unwrap();
		login.await.unwrap().unwrap();

		let ui = Collector::default();
		client.subscribe(ui.clone()).await.unwrap();
		tokio::time::sleep(Duration::from_millis(100)).await;

		let messages = ui.take();
		assert!(
			matches!(messages.first(), Some(UiMessage::Snapshot(_))),
			"the state first, then what was said"
		);
		let said: Vec<&str> = messages
			.iter()
			.filter_map(|message| match message {
				UiMessage::Deltas { deltas, .. } => Some(deltas.iter()),
				_ => None,
			})
			.flatten()
			.filter_map(|delta| match delta {
				Delta::Chat(line) => Some(line.text.as_str()),
				_ => None,
			})
			.collect();
		assert_eq!(said, ["read the rules"]);
		client.shutdown().await;
	}

	#[tokio::test]
	async fn an_untouched_window_lets_the_server_go_and_stays_gone() {
		let (connector, server) = in_memory();
		let (server_read, mut server_write) = tokio::io::split(server);
		let mut server_lines = BufReader::new(server_read).lines();

		let client = Client::spawn_with(
			ThrottlePolicy::default(),
			Hardware::stub(),
			connector,
			Arc::new(latency::Unmeasured),
			None,
			Some(scratch()),
			Arc::new(sandbox::Refuse {
				reason: "no sandbox in tests".into(),
			}),
		);
		let ui = Collector::default();
		client.subscribe(ui.clone()).await.unwrap();
		client
			.set_idle_timeout(Some(Duration::from_millis(300)))
			.await
			.unwrap();

		let endpoint = Endpoint::new("test");
		let login = tokio::spawn({
			let client = client.clone();
			async move {
				client
					.login(endpoint, LoginRequest::new("me", "pw", "test", "h h"))
					.await
			}
		});
		server_write
			.write_all(b"TASSERVER 0.38 * 8201 0\n")
			.await
			.unwrap();
		server_lines.next_line().await.unwrap().unwrap();
		server_write
			.write_all(b"ACCEPTED me\nADDUSER me SE 1 modlobby\nLOGININFOEND\n")
			.await
			.unwrap();
		login.await.unwrap().unwrap();

		// Touching the window inside the limit keeps the connection.
		tokio::time::sleep(Duration::from_millis(200)).await;
		client.activity().await.unwrap();
		tokio::time::sleep(Duration::from_millis(200)).await;
		assert_eq!(
			phase(&client.snapshot().await.unwrap()),
			Some(Phase::Ready),
			"activity resets the limit"
		);

		// Left alone past it, the connection goes, with a word about why.
		tokio::time::sleep(Duration::from_millis(400)).await;
		assert_eq!(phase(&client.snapshot().await.unwrap()), None);
		let deltas: Vec<Delta> = ui
			.take()
			.into_iter()
			.filter_map(|m| match m {
				UiMessage::Deltas { deltas, .. } => Some(deltas),
				_ => None,
			})
			.flatten()
			.collect();
		assert!(deltas.iter().any(|d| matches!(
			d,
			Delta::Notice { level: lobby_ui::NoticeLevel::Info, text } if text.contains("disconnected")
		)));

		// And it does not come back: nothing the fake server reads after the
		// drop is a second LOGIN, and the phase stays down. The read is
		// bounded because the fake server holds its own half of the pipe
		// open, so the client's reader never sees an end to wait for.
		let drained = tokio::time::timeout(Duration::from_millis(300), async {
			while let Some(line) = server_lines.next_line().await.unwrap() {
				assert!(!line.starts_with("LOGIN "), "reconnected: {line}");
			}
		});
		let _ = drained.await;
		assert_eq!(phase(&client.snapshot().await.unwrap()), None);
		client.shutdown().await;
	}

	/// The next line the client sends that starts with `prefix`, skipping
	/// whatever else it had queued.
	async fn line_starting_with(
		lines: &mut tokio::io::Lines<BufReader<tokio::io::ReadHalf<DuplexStream>>>,
		prefix: &str,
	) -> String {
		tokio::time::timeout(Duration::from_secs(5), async {
			loop {
				let line = lines.next_line().await.unwrap().expect("client hung up");
				if line.starts_with(prefix) {
					return line;
				}
			}
		})
		.await
		.unwrap_or_else(|_| panic!("no line starting with {prefix}"))
	}

	/// A client logged in to a fake server that told it `lobby` at login,
	/// and the server's ends of the connection.
	async fn logged_in(
		lobby: &[u8],
	) -> (
		Client,
		tokio::io::Lines<BufReader<tokio::io::ReadHalf<DuplexStream>>>,
		tokio::io::WriteHalf<DuplexStream>,
	) {
		let (connector, server) = in_memory();
		let (server_read, mut server_write) = tokio::io::split(server);
		let mut server_lines = BufReader::new(server_read).lines();
		let client = Client::spawn_with(
			ThrottlePolicy::default(),
			Hardware::stub(),
			connector,
			Arc::new(latency::Unmeasured),
			None,
			Some(scratch()),
			Arc::new(sandbox::Refuse {
				reason: "no sandbox in tests".into(),
			}),
		);
		let endpoint = Endpoint::new("test");
		let login = tokio::spawn({
			let client = client.clone();
			async move {
				client
					.login(endpoint, LoginRequest::new("me", "pw", "test", "h h"))
					.await
			}
		});
		server_write
			.write_all(b"TASSERVER 0.38 * 8201 0\n")
			.await
			.unwrap();
		line_starting_with(&mut server_lines, "LOGIN ").await;
		server_write.write_all(lobby).await.unwrap();
		login.await.unwrap().unwrap();
		(client, server_lines, server_write)
	}

	#[tokio::test]
	async fn hosting_a_public_room_takes_the_spare_and_bosses_it() {
		// One busy room and one spare, on the same cluster.
		let (client, mut server_lines, mut server_write) = logged_in(
			b"ACCEPTED me\nADDUSER me SE 1 LuaLobby Chobby\n\
              ADDUSER Host[EU1][001] DE 2 SPADS\nADDUSER Host[EU1][002] DE 3 SPADS\n\
              ADDUSER alice DE 4 x\n\
              BATTLEOPENED 5 0 0 Host[EU1][001] 1.2.3.4 8452 16 0 0 h R\tv\tm\tt\tg\n\
              BATTLEOPENED 6 0 0 Host[EU1][002] 1.2.3.4 8452 16 0 0 h R\tv\tm\tt\tg\n\
              JOINEDBATTLE 5 alice\nLOGININFOEND\n",
		)
		.await;

		let hosting = tokio::spawn({
			let client = client.clone();
			async move { client.host_public("test".into(), None).await }
		});
		let join = line_starting_with(&mut server_lines, "JOINBATTLE ").await;
		assert!(join.starts_with("JOINBATTLE 6 empty "), "{join}");
		assert_eq!(hosting.await.unwrap().unwrap(), 6);

		server_write
			.write_all(b"JOINBATTLE 6 h\nJOINEDBATTLE 6 me\n")
			.await
			.unwrap();
		assert_eq!(
			line_starting_with(&mut server_lines, "SAYBATTLE ").await,
			"SAYBATTLE !boss me"
		);
		assert_eq!(
			line_starting_with(&mut server_lines, "SAYBATTLE ").await,
			"SAYBATTLE !preset custom"
		);
		client.shutdown().await;
	}

	/// A chosen cluster is where the room is taken, even beside one with more
	/// spares that the automatic choice ranks first.
	#[tokio::test]
	async fn hosting_on_a_chosen_cluster_takes_its_spare() {
		let (client, mut server_lines, _server_write) = logged_in(
			b"ACCEPTED me\nADDUSER me SE 1 LuaLobby Chobby\n\
              ADDUSER Host[EU1][001] DE 2 SPADS\nADDUSER Host[EU1][002] DE 3 SPADS\n\
              ADDUSER Host[US1][001] US 4 SPADS\n\
              BATTLEOPENED 5 0 0 Host[EU1][001] 1.2.3.4 8452 16 0 0 h R\tv\tm\tt\tg\n\
              BATTLEOPENED 6 0 0 Host[EU1][002] 1.2.3.4 8452 16 0 0 h R\tv\tm\tt\tg\n\
              BATTLEOPENED 7 0 0 Host[US1][001] 5.6.7.8 8452 16 0 0 h R\tv\tm\tt\tg\n\
              LOGININFOEND\n",
		)
		.await;

		let listed: Vec<String> = client
			.host_choices("test".into())
			.await
			.unwrap()
			.into_iter()
			.map(|choice| choice.cluster)
			.collect();
		assert_eq!(listed, ["Host[EU1]", "Host[US1]"]);

		let hosting = tokio::spawn({
			let client = client.clone();
			async move {
				client
					.host_public("test".into(), Some("Host[US1]".into()))
					.await
			}
		});
		let join = line_starting_with(&mut server_lines, "JOINBATTLE ").await;
		assert!(join.starts_with("JOINBATTLE 7 "), "{join}");
		assert_eq!(hosting.await.unwrap().unwrap(), 7);
		client.shutdown().await;
	}

	/// Hosting a room's game: the in-game bit goes out before the engine is
	/// started, since it is what starts every guest's engine — and comes
	/// back down when ours could not start, or they would all be joining
	/// nothing.
	#[tokio::test]
	async fn a_hosted_launch_says_in_game_first_and_takes_it_back_on_failure() {
		let (connector, server) = in_memory();
		let (server_read, mut server_write) = tokio::io::split(server);
		let mut server_lines = BufReader::new(server_read).lines();
		let client = Client::spawn_with(
			ThrottlePolicy::default(),
			Hardware::stub(),
			connector,
			Arc::new(latency::Unmeasured),
			None,
			Some(scratch()),
			Arc::new(sandbox::Refuse {
				reason: "no sandbox in tests".into(),
			}),
		);
		let login = log_in(&client, "test");
		server_write
			.write_all(b"TASSERVER 0.38 * 8201 0\n")
			.await
			.unwrap();
		line_starting_with(&mut server_lines, "LOGIN ").await;
		server_write
			.write_all(b"ACCEPTED me\nADDUSER me SE 1 LuaLobby Chobby\n")
			.await
			.unwrap();
		server_write.write_all(ROOM).await.unwrap();
		server_write.write_all(b"LOGININFOEND\n").await.unwrap();
		login.await.unwrap().unwrap();

		let join = tokio::spawn({
			let client = client.clone();
			async move { client.join_battle("test".into(), 5, None).await }
		});
		line_starting_with(&mut server_lines, "JOINBATTLE ").await;
		server_write
			.write_all(b"JOINBATTLE 5 h\nJOINEDBATTLE 5 me\nREQUESTBATTLESTATUS\n")
			.await
			.unwrap();
		join.await.unwrap().unwrap();
		line_starting_with(&mut server_lines, "MYBATTLESTATUS ").await;

		let dir = tempfile::tempdir().unwrap();
		let result = client
			.launch_hosted(
				DataDirs::only(dir.path()),
				"0.0.0".into(),
				"[game] {}\n".into(),
			)
			.await;
		assert!(matches!(result, Err(ClientError::Engine(_))), "{result:?}");
		assert_eq!(
			line_starting_with(&mut server_lines, "MYSTATUS ").await,
			"MYSTATUS 1"
		);
		assert_eq!(
			line_starting_with(&mut server_lines, "MYSTATUS ").await,
			"MYSTATUS 0"
		);
		assert_eq!(
			std::fs::read_to_string(dir.path().join("modlobby-hosted.txt")).unwrap(),
			"[game] {}\n"
		);
		client.shutdown().await;
	}

	/// A demo file as the engine writes one: the header up to `scriptSize`,
	/// padded to the header size it declares, then the start script.
	fn demo_with(script: &str) -> Vec<u8> {
		let header_size: i32 = 320;
		let mut bytes = Vec::new();
		bytes.extend_from_slice(b"spring demofile\0");
		bytes.extend_from_slice(&5i32.to_le_bytes());
		bytes.extend_from_slice(&header_size.to_le_bytes());
		bytes.resize(304, 0);
		bytes.extend_from_slice(&(script.len() as i32).to_le_bytes());
		bytes.resize(header_size as usize, 0);
		bytes.extend_from_slice(script.as_bytes());
		bytes
	}

	/// A replay whose script loads a mutator takes the confinement, and a
	/// platform with none says so rather than starting the engine unconfined.
	#[tokio::test]
	async fn a_replay_of_a_modded_game_launches_confined() {
		let (connector, _server) = in_memory();
		let client = Client::spawn_with(
			ThrottlePolicy::default(),
			Hardware::stub(),
			connector,
			Arc::new(latency::Unmeasured),
			None,
			Some(scratch()),
			Arc::new(sandbox::Refuse {
				reason: "no sandbox in this test".into(),
			}),
		);
		let dir = tempfile::tempdir().unwrap();
		let demos = dir.path().join("demos");
		std::fs::create_dir_all(&demos).unwrap();
		let replay = demos.join("2026-10-18_modded_0.0.0.sdf");
		// No game named, so nothing to fetch before the launch.
		std::fs::write(
			&replay,
			demo_with("[game]\n{\n\tmutator0 = github-x-y-abc.sdd;\n}\n"),
		)
		.unwrap();
		let result = client
			.play_replay(
				DataDirs::only(dir.path()),
				replay.to_string_lossy().into_owned(),
			)
			.await;
		match result {
			Err(ClientError::Engine(reason)) => {
				assert!(reason.contains("no sandbox in this test"), "{reason}")
			}
			other => panic!("{other:?}"),
		}
		client.shutdown().await;
	}

	/// An old replay's game is long gone from most machines, and the engine
	/// started without it only stops at its own error screen. So it is asked
	/// for, which with no data directory set is refused, rather than launched.
	#[tokio::test]
	async fn a_replay_whose_game_is_missing_is_fetched_not_launched() {
		let (connector, _server) = in_memory();
		let client = Client::spawn_with(
			ThrottlePolicy::default(),
			Hardware::stub(),
			connector,
			Arc::new(latency::Unmeasured),
			None,
			Some(scratch()),
			Arc::new(sandbox::Refuse {
				reason: "no sandbox in this test".into(),
			}),
		);
		let dir = tempfile::tempdir().unwrap();
		let demos = dir.path().join("demos");
		std::fs::create_dir_all(&demos).unwrap();
		let replay = demos.join("2024-10-23_19-00-26-147_Plate_105.1.1-2590-gb9462a0 BAR105.sdf");
		std::fs::write(
			&replay,
			demo_with(
				"[game]\n{\n\tgametype = Beyond All Reason test-1-abc;\n\tmapname = Plate;\n}\n",
			),
		)
		.unwrap();
		let result = client
			.play_replay(
				DataDirs::only(dir.path()),
				replay.to_string_lossy().into_owned(),
			)
			.await;
		assert!(matches!(result, Err(ClientError::Refused(_))), "{result:?}");
		client.shutdown().await;
	}

	/// A runtime whose engine slot holds `engine`, playing a replay or not.
	fn holding(engine: Engine, replay: bool) -> Runtime {
		let (connector, _server) = in_memory();
		let (_tx, rx) = mpsc::channel(1);
		let mut runtime = Runtime::new(
			rx,
			ThrottlePolicy::default(),
			Hardware::stub(),
			connector,
			Arc::new(latency::Unmeasured),
			None,
			Some(scratch()),
			Arc::new(sandbox::Refuse {
				reason: "no sandbox in this test".into(),
			}),
		);
		runtime.engine = Some(engine);
		runtime.engine_run = replay.then(|| EngineRun {
			write: scratch().write,
			snapshot: None,
			set: None,
			home: None,
			replay: true,
		});
		runtime
	}

	/// A runtime with a game running, which the test's own process stands in
	/// for.
	fn in_game() -> Runtime {
		holding(
			Engine::Adopted {
				pid: std::process::id(),
				next_look: Instant::now(),
			},
			false,
		)
	}

	/// Its failure is a notice of the download's own, and whoever waits looks on
	/// the disk for what came.
	#[tokio::test]
	async fn a_failed_download_still_answers_who_waits_for_a_replays_content() {
		let mut runtime = in_game();
		let (reply, answer) = oneshot::channel();
		runtime.fetch_waiting = Some(reply);
		let over = DownloadEvent::Finished {
			what: "Beyond All Reason test-1".into(),
			failure: Some("not found".into()),
		};
		runtime.on_download(over).await;
		assert!(matches!(answer.await, Ok(Ok(()))));
	}

	/// A sandboxed launch remakes the directories the test of the sandbox is
	/// using, so it waits for that test to end; an open one uses none of them.
	#[tokio::test]
	async fn only_a_sandboxed_launch_waits_for_the_test_under_way() {
		use std::sync::atomic::{AtomicBool, Ordering};
		let mut runtime = in_game();
		let mods = crate::mods::layout(&scratch().write);
		let (end, ended) = oneshot::channel::<()>();
		runtime.proving = Some(tokio::spawn(async move {
			let _ = ended.await;
			None
		}));

		tokio::time::timeout(
			Duration::from_secs(5),
			runtime.launch_mode(LaunchHow::Open, &mods, None),
		)
		.await
		.expect("an open launch goes ahead");

		let over = Arc::new(AtomicBool::new(false));
		tokio::spawn({
			let over = Arc::clone(&over);
			async move {
				tokio::time::sleep(Duration::from_millis(50)).await;
				over.store(true, Ordering::SeqCst);
				let _ = end.send(());
			}
		});
		let how = LaunchHow::Confined(sandbox::Network::Outbound);
		runtime.launch_mode(how, &mods, None).await;
		assert!(over.load(Ordering::SeqCst), "launched during the test");
	}

	/// A skirmish to start, which finds no engine on this machine.
	fn skirmish() -> recoil::script::Skirmish {
		recoil::script::Skirmish::free_for_all(
			"Beyond All Reason test-1-abc",
			"Plate",
			"me",
			recoil::script::StartPos::Fixed,
			Vec::new(),
		)
	}

	/// A replay of `script` in a fresh data directory's replays.
	fn replay_of(script: &str) -> (tempfile::TempDir, String) {
		let dir = tempfile::tempdir().unwrap();
		let demos = dir.path().join("demos");
		std::fs::create_dir_all(&demos).unwrap();
		let replay = demos.join("2026-12-10_Plate_0.0.0.sdf");
		std::fs::write(&replay, demo_with(script)).unwrap();
		(dir, replay.to_string_lossy().into_owned())
	}

	/// A game running is no reason to turn a replay away: it goes on to its
	/// launch, which here finds no engine.
	#[tokio::test]
	async fn a_replay_beside_a_running_game_goes_on_to_its_launch() {
		let mut runtime = in_game();
		let (dir, replay) = replay_of("[game]\n{\n}\n");
		match runtime
			.launch_replay(DataDirs::only(dir.path()), replay)
			.await
		{
			Err(ClientError::Engine(reason)) => assert!(reason.contains("no engine"), "{reason}"),
			other => panic!("{other:?}"),
		}
	}

	/// A sandboxed launch resets the sandbox's directories, which a running
	/// game may be playing from, so a replay that needs the sandbox waits.
	#[tokio::test]
	async fn a_sandboxed_replay_beside_a_running_game_is_refused() {
		let mut runtime = in_game();
		let (dir, replay) = replay_of("[game]\n{\n\tmutator0 = github-x-y-abc.sdd;\n}\n");
		let result = runtime
			.launch_replay(DataDirs::only(dir.path()), replay)
			.await;
		assert!(matches!(result, Err(ClientError::Refused(_))), "{result:?}");
	}

	/// An open replay in the slot runs on beside a game starting: the game
	/// goes on to its launch, which here finds no engine, with the slot its own.
	#[tokio::test]
	async fn a_game_starts_with_an_open_replay_left_running_beside_it() {
		// The test binary asked for a test it does not have: a real process,
		// gone at once, which nothing here waits on.
		let child = tokio::process::Command::new(std::env::current_exe().unwrap())
			.args(["--exact", "no test has this name"])
			.stdout(std::process::Stdio::null())
			.stderr(std::process::Stdio::null())
			.spawn()
			.unwrap();
		let mut runtime = holding(Engine::Started(Box::new(child)), true);
		let dirs = scratch();
		match runtime.start_skirmish(dirs, "0.0.0", &skirmish()).await {
			Err(ClientError::Engine(reason)) => assert!(reason.contains("no engine"), "{reason}"),
			other => panic!("{other:?}"),
		}
		assert!(runtime.engine.is_none(), "the replay was let go");
		assert_eq!(runtime.engine_status, EngineStatus::Idle);
	}

	/// A sandboxed replay runs from the directories a sandboxed launch
	/// resets, so a game waits for it rather than starting over it.
	#[tokio::test]
	async fn a_game_waits_for_a_sandboxed_replay() {
		let (_exited, exit) = oneshot::channel();
		let confined = sandbox::Confined::new(
			99,
			Box::new(Counting {
				waiting: Arc::default(),
				ended: Arc::default(),
			}),
		);
		let mut runtime = holding(Engine::Confined(Arc::new(confined), exit), true);
		let result = runtime
			.start_skirmish(scratch(), "0.0.0", &skirmish())
			.await;
		assert!(
			matches!(&result, Err(ClientError::Engine(reason)) if reason.contains("already running")),
			"{result:?}"
		);
		assert!(runtime.engine.is_some(), "the replay keeps the slot");
	}

	#[tokio::test]
	async fn hosting_a_modded_game_is_refused_in_this_version() {
		let (connector, server) = in_memory();
		let (server_read, mut server_write) = tokio::io::split(server);
		let mut server_lines = BufReader::new(server_read).lines();
		let client = Client::spawn_with(
			ThrottlePolicy::default(),
			Hardware::stub(),
			connector,
			Arc::new(latency::Unmeasured),
			None,
			Some(scratch()),
			Arc::new(sandbox::Refuse {
				reason: "no sandbox in this test".into(),
			}),
		);
		let login = log_in(&client, "test");
		server_write
			.write_all(b"TASSERVER 0.38 * 8201 0\n")
			.await
			.unwrap();
		line_starting_with(&mut server_lines, "LOGIN ").await;
		server_write
			.write_all(b"ACCEPTED me\nADDUSER me SE 1 LuaLobby Chobby\n")
			.await
			.unwrap();
		server_write.write_all(ROOM).await.unwrap();
		server_write.write_all(b"LOGININFOEND\n").await.unwrap();
		login.await.unwrap().unwrap();

		let join = tokio::spawn({
			let client = client.clone();
			async move { client.join_battle("test".into(), 5, None).await }
		});
		line_starting_with(&mut server_lines, "JOINBATTLE ").await;
		server_write
			.write_all(b"JOINBATTLE 5 h\nJOINEDBATTLE 5 me\nREQUESTBATTLESTATUS\n")
			.await
			.unwrap();
		join.await.unwrap().unwrap();
		line_starting_with(&mut server_lines, "MYBATTLESTATUS ").await;

		let dir = tempfile::tempdir().unwrap();
		let result = client
			.launch_hosted(
				DataDirs::only(dir.path()),
				"0.0.0".into(),
				"[game] {\n\tmutator0 = x.sdd;\n}\n".into(),
			)
			.await;
		match result {
			Err(ClientError::Engine(reason)) => assert!(reason.contains("mods"), "{reason}"),
			other => panic!("{other:?}"),
		}
		assert!(
			!dir.path().join("modlobby-hosted.txt").exists(),
			"refused before anything was written"
		);
		client.shutdown().await;
	}

	/// A guard that only remembers whether it was asked to end the engine.
	struct Remembering(Arc<std::sync::atomic::AtomicBool>);

	impl sandbox::Guard for Remembering {
		fn kill(&self) -> bool {
			self.0.store(true, std::sync::atomic::Ordering::SeqCst);
			true
		}

		fn wait(&self) -> Option<i32> {
			Some(0)
		}
	}

	#[test]
	fn stopping_a_confined_engine_kills_its_job() {
		let killed = Arc::new(std::sync::atomic::AtomicBool::new(false));
		let (_never, exited) = oneshot::channel();
		let mut engine = Engine::Confined(
			Arc::new(sandbox::Confined::new(
				4242,
				Box::new(Remembering(killed.clone())),
			)),
			exited,
		);
		assert_eq!(engine.id(), Some(4242));
		assert!(engine.start_kill());
		assert!(killed.load(std::sync::atomic::Ordering::SeqCst));
	}

	/// A runtime with a game that can be asked to end or not, whether it was
	/// ended by force, and what keeps it running.
	fn stoppable(
		can_be_asked: bool,
	) -> (
		Runtime,
		Arc<std::sync::atomic::AtomicBool>,
		oneshot::Sender<Option<i32>>,
	) {
		let forced = Arc::new(std::sync::atomic::AtomicBool::new(false));
		let (runs, exited) = oneshot::channel();
		let confined = sandbox::Confined::new(4242, Box::new(Remembering(forced.clone())));
		let mut runtime = holding(Engine::Confined(Arc::new(confined), exited), false);
		runtime.ask_to_end = Arc::new(move |pid| {
			assert_eq!(pid, 4242);
			can_be_asked
		});
		(runtime, forced, runs)
	}

	/// A game ended by force never tells its server it left, which refuses
	/// the player's next start for as long as it takes to miss them.
	#[tokio::test]
	async fn a_game_is_asked_to_end_and_forced_only_when_it_stays() {
		let (mut runtime, forced, _runs) = stoppable(true);
		let forced = || forced.load(std::sync::atomic::Ordering::SeqCst);
		assert!(runtime.stop_engine());
		assert!(!forced(), "it was asked");

		let (pid, _) = runtime.ending.expect("a limit to how long it may take");
		runtime.ending = Some((pid, Instant::now()));
		let (_commands, rx) = mpsc::channel(1);
		runtime.rx = rx;
		tokio::spawn(runtime.run());
		tokio::time::timeout(Duration::from_secs(5), async {
			while !forced() {
				tokio::time::sleep(Duration::from_millis(5)).await;
			}
		})
		.await
		.expect("it stayed past the limit");
	}

	#[tokio::test]
	async fn a_game_is_forced_when_asked_twice_or_not_askable() {
		let (mut runtime, forced, _runs) = stoppable(true);
		runtime.stop_engine();
		assert!(runtime.stop_engine());
		assert!(forced.load(std::sync::atomic::Ordering::SeqCst), "twice");

		let (mut runtime, forced, _runs) = stoppable(false);
		assert!(runtime.stop_engine());
		assert!(
			forced.load(std::sync::atomic::Ordering::SeqCst),
			"no window yet"
		);
	}

	#[tokio::test]
	async fn only_a_host_just_left_is_given_time_to_let_go() {
		let mut runtime = in_game();
		runtime.engine_exited(Some(0)).await;
		assert_eq!(runtime.host_lets_go_in(), Duration::ZERO, "a skirmish");

		let mut runtime = in_game();
		runtime.in_game_on = Some("a server".into());
		runtime.engine_exited(Some(0)).await;
		assert!(!runtime.host_lets_go_in().is_zero(), "just left");
		runtime.left_host = Instant::now().checked_sub(HOST_LETS_GO);
		assert_eq!(runtime.host_lets_go_in(), Duration::ZERO, "time enough");
	}

	#[tokio::test]
	async fn the_limit_of_one_game_never_ends_the_next() {
		let (mut runtime, forced, _runs) = stoppable(true);
		runtime.ending = Some((4240, Instant::now()));
		runtime.end_overdue();
		assert!(!forced.load(std::sync::atomic::Ordering::SeqCst));
	}

	/// A guard that counts how many waits are in flight at once; `kill`
	/// ends them.
	struct Counting {
		waiting: Arc<std::sync::atomic::AtomicUsize>,
		ended: Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
	}

	impl sandbox::Guard for Counting {
		fn kill(&self) -> bool {
			let (ended, wake) = &*self.ended;
			*ended.lock().unwrap() = true;
			wake.notify_all();
			true
		}

		fn wait(&self) -> Option<i32> {
			self.waiting
				.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
			let (ended, wake) = &*self.ended;
			let mut done = ended.lock().unwrap();
			while !*done {
				done = wake.wait(done).unwrap();
			}
			Some(7)
		}
	}

	/// The runtime rebuilds its engine wait on every turn of its loop; a
	/// confined engine is waited on once, however many turns go by, and the
	/// exit code still arrives.
	#[tokio::test]
	async fn a_confined_engine_is_waited_on_once_however_often_the_loop_turns() {
		let waiting = Arc::new(std::sync::atomic::AtomicUsize::new(0));
		let ended = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
		let confined = Arc::new(sandbox::Confined::new(
			99,
			Box::new(Counting {
				waiting: waiting.clone(),
				ended: ended.clone(),
			}),
		));
		let mut engine = Some(Engine::confined(confined.clone()));
		for _ in 0..20 {
			let _ = tokio::time::timeout(Duration::from_millis(5), wait_engine(&mut engine)).await;
		}
		tokio::time::sleep(Duration::from_millis(50)).await;
		assert_eq!(
			waiting.load(std::sync::atomic::Ordering::SeqCst),
			1,
			"one waiter, not one per turn"
		);
		confined.kill();
		let code = tokio::time::timeout(Duration::from_secs(2), wait_engine(&mut engine))
			.await
			.expect("the exit arrives");
		assert_eq!(code, Some(7));
	}

	/// What is asked for a room's mutator says so: the sources fetch it
	/// into the builds root, which only a confined launch reads.
	#[tokio::test]
	async fn a_mutators_ask_says_it_is_one() {
		let (tx, _events) = mpsc::channel(8);
		let asked = Arc::default();
		let found = sources(
			Some(Ok("github dev/sphere".into())),
			None,
			Arc::clone(&asked),
		);
		let mut room = room();
		room.mutators.push(lobby_core::Mutator {
			name: "Sphere v1".into(),
			checksum: None,
			source: None,
			date: None,
			track: None,
		});
		let run = recoil::Download {
			wants: vec![(recoil::Want::Mutator, "Sphere v1".into())],
			..game_run()
		};
		fetch_game(&run, &room, &refused_rapid(Arc::default()), &found, &tx).await;
		fetch_game(
			&game_run(),
			&room,
			&refused_rapid(Arc::default()),
			&found,
			&tx,
		)
		.await;
		let asked: Vec<bool> = asked
			.lock()
			.unwrap()
			.iter()
			.map(|ask| ask.mutator)
			.collect();
		assert_eq!(asked, [true, false]);
	}

	// ---------------------------------------------------------- mods: consent

	const SPHERE_SHA: &str = "9108a17078f79d09925edc305ec83bc06c3a7cb3";
	const OTHER_SHA: &str = "0000000000000000000000000000000000000000";

	/// The lobby's host says it runs mods and loads one: pinned to `sha`, or
	/// by name alone.
	fn mod_tags(sha: Option<&str>) -> Vec<u8> {
		let mut line = String::from(
			"SETSCRIPTTAGS game/mutatorhost=0.6.0\tgame/mutator0=github-dev-sphere-9108a17078f7.sdd",
		);
		if let Some(sha) = sha {
			line.push_str(&format!("\tgame/mutator0source=github:dev/sphere@{sha}"));
		}
		line.push('\n');
		line.into_bytes()
	}

	/// Whether the client greets the host within `ms`.
	async fn greeting_within(lines: &mut Lines, ms: u64) -> bool {
		tokio::time::timeout(Duration::from_millis(ms), async {
			loop {
				let line = lines.next_line().await.unwrap().expect("client hung up");
				if line.starts_with("SAYPRIVATE host I support mutators") {
					return;
				}
			}
		})
		.await
		.is_ok()
	}

	/// The standings the view was last told of, once a content check carries
	/// mutators and `fits` says so.
	async fn standings_shown(
		ui: &Collector,
		fits: impl Fn(&[lobby_ui::StandingView]) -> bool,
	) -> Vec<lobby_ui::StandingView> {
		tokio::time::timeout(Duration::from_secs(3), async {
			loop {
				let found = ui
					.take()
					.into_iter()
					.filter_map(|m| match m {
						UiMessage::Deltas { deltas, .. } => Some(deltas),
						_ => None,
					})
					.flatten()
					.filter_map(|d| match d {
						Delta::ContentCheck(view) => Some(
							view.mutators
								.iter()
								.map(|mutator| mutator.standing.clone())
								.collect::<Vec<_>>(),
						),
						_ => None,
					})
					.filter(|standings| !standings.is_empty() && fits(standings))
					.last();
				if let Some(found) = found {
					return found;
				}
				tokio::time::sleep(Duration::from_millis(20)).await;
			}
		})
		.await
		.expect("a content check with the standings looked for")
	}

	type Lines = tokio::io::Lines<BufReader<tokio::io::ReadHalf<DuplexStream>>>;

	/// A client logged in on "a", joined to room 5 and told of it, with a
	/// checker that answers `reach` about any commit.
	async fn joined_mods_lobby(
		reach: content::git::Reach,
	) -> (Client, Collector, Lines, tokio::io::WriteHalf<DuplexStream>) {
		let (connector, mut servers) = in_memory_hosts(&["a"]);
		let client = spawn(connector);
		let ui = Collector::default();
		client.subscribe(ui.clone()).await.unwrap();
		client
			.set_track_check(Arc::new(move |_, _| {
				let reach = reach.clone();
				Box::pin(async move { reach })
			}))
			.await
			.unwrap();
		let a = log_in(&client, "a");
		let (mut lines, mut write) = accept_login_with(servers.remove("a").unwrap(), ROOM).await;
		a.await.unwrap().unwrap();
		let joining = tokio::spawn({
			let client = client.clone();
			async move { client.join_battle("a".into(), 5, None).await }
		});
		line_starting_with(&mut lines, "JOINBATTLE 5").await;
		write
			.write_all(b"JOINBATTLE 5 h\nJOINEDBATTLE 5 me\n")
			.await
			.unwrap();
		joining.await.unwrap().unwrap();
		(client, ui, lines, write)
	}

	fn trust_sphere(sandboxed: bool) -> crate::trust::Trust {
		crate::trust::Trust {
			trusted: vec![crate::trust::Trusted {
				repo: "dev/sphere".into(),
				commit: None,
				per_commit: false,
				sandboxed,
			}],
			..Default::default()
		}
	}

	fn asks(standing: &lobby_ui::StandingView, why: lobby_ui::WhyView) -> bool {
		matches!(standing, lobby_ui::StandingView::Asks { why: held, .. } if *held == why)
	}

	/// The greeting says the consenting build's line first, then the old one,
	/// so a host on either version of the handshake hears it.
	#[tokio::test]
	async fn the_greeting_sends_the_new_line_first() {
		let (client, ui, mut lines, mut write) =
			joined_mods_lobby(content::git::Reach::OnBranch("main".into())).await;
		write.write_all(&mod_tags(Some(SPHERE_SHA))).await.unwrap();
		standings_shown(&ui, |s| asks(&s[0], lobby_ui::WhyView::Repo)).await;
		client.set_mod_trust(trust_sphere(true)).await.unwrap();
		// The second line is paced like any chat line: a few seconds behind.
		let said = tokio::time::timeout(Duration::from_secs(10), async {
			let mut said = Vec::new();
			while said.len() < 2 {
				let line = lines.next_line().await.unwrap().expect("client hung up");
				if line.starts_with("SAYPRIVATE host ") {
					said.push(line);
				}
			}
			said
		})
		.await
		.expect("two greeting lines");
		assert_eq!(
			said,
			[
				"SAYPRIVATE host I support mutators [automatic] 2",
				"SAYPRIVATE host I support mutators [automatic]"
			]
		);
		client.shutdown().await;
	}

	/// A host may forget a player who leaves, so coming back to the same room
	/// says it again.
	#[tokio::test]
	async fn a_room_left_and_joined_again_is_greeted_again() {
		let (client, ui, mut lines, mut write) =
			joined_mods_lobby(content::git::Reach::OnBranch("main".into())).await;
		write.write_all(&mod_tags(Some(SPHERE_SHA))).await.unwrap();
		standings_shown(&ui, |s| asks(&s[0], lobby_ui::WhyView::Repo)).await;
		client.set_mod_trust(trust_sphere(true)).await.unwrap();
		assert!(greeting_within(&mut lines, 10_000).await, "never greeted");
		assert!(greeting_within(&mut lines, 10_000).await, "one line only");

		client.leave_battle().await.unwrap();
		line_starting_with(&mut lines, "LEAVEBATTLE").await;
		write.write_all(b"LEFTBATTLE 5 me\n").await.unwrap();
		let joining = tokio::spawn({
			let client = client.clone();
			async move { client.join_battle("a".into(), 5, None).await }
		});
		line_starting_with(&mut lines, "JOINBATTLE 5").await;
		write
			.write_all(b"JOINBATTLE 5 h\nJOINEDBATTLE 5 me\n")
			.await
			.unwrap();
		joining.await.unwrap().unwrap();
		write.write_all(&mod_tags(Some(SPHERE_SHA))).await.unwrap();

		assert!(
			greeting_within(&mut lines, 10_000).await,
			"the same room, joined again, was not greeted"
		);
		client.shutdown().await;
	}

	#[tokio::test]
	async fn a_lobby_whose_mod_is_not_allowed_is_not_greeted_and_shows_why() {
		let (client, ui, mut lines, mut write) =
			joined_mods_lobby(content::git::Reach::OnBranch("main".into())).await;
		write.write_all(&mod_tags(Some(SPHERE_SHA))).await.unwrap();
		let shown = standings_shown(&ui, |s| asks(&s[0], lobby_ui::WhyView::Repo)).await;
		assert_eq!(shown.len(), 1);
		assert!(
			!greeting_within(&mut lines, 300).await,
			"greeted an unallowed lobby"
		);
		client.shutdown().await;
	}

	#[tokio::test]
	async fn allowing_the_repository_greets_the_host_and_clears_the_ask() {
		let (client, ui, mut lines, mut write) =
			joined_mods_lobby(content::git::Reach::OnBranch("main".into())).await;
		write.write_all(&mod_tags(Some(SPHERE_SHA))).await.unwrap();
		standings_shown(&ui, |s| asks(&s[0], lobby_ui::WhyView::Repo)).await;
		client.set_mod_trust(trust_sphere(true)).await.unwrap();
		assert!(greeting_within(&mut lines, 2000).await, "never greeted");
		let shown = standings_shown(&ui, |s| {
			s[0] == lobby_ui::StandingView::Trusted { sandboxed: true }
		})
		.await;
		assert_eq!(shown.len(), 1);
		client.shutdown().await;
	}

	#[tokio::test]
	async fn a_check_that_cannot_be_made_asks_with_its_reason() {
		let (client, ui, mut lines, mut write) = joined_mods_lobby(content::git::Reach::Unknown(
			"GitHub's hourly allowance of requests for this address is used up".into(),
		))
		.await;
		client.set_mod_trust(trust_sphere(true)).await.unwrap();
		write.write_all(&mod_tags(Some(SPHERE_SHA))).await.unwrap();
		let shown = standings_shown(&ui, |s| asks(&s[0], lobby_ui::WhyView::Branch)).await;
		match &shown[0] {
			lobby_ui::StandingView::Asks { text, .. } => {
				assert!(text.contains("allowance"), "{text}")
			}
			other => panic!("{other:?}"),
		}
		assert!(!greeting_within(&mut lines, 300).await);
		client.shutdown().await;
	}

	/// Room 6, as room 5 but on the local network: another sandbox.
	const LAN_ROOM: &[u8] =
		b"ADDUSER lan DE 2 SPADS\nBATTLEOPENED 6 0 0 lan 192.168.1.5 8452 16 0 0 h R\tv\tm\tt\tg\n";

	/// All that rooms 5 and 6 need, and the mod of [`mod_tags`] built.
	fn content_of_the_rooms(dir: &std::path::Path) -> DataDirs {
		let data = dir.join("data");
		let builds = crate::mods::layout(&data).builds;
		for (path, text) in [
			(data.join("engine/v").join(recoil::ENGINE_BINARY), ""),
			(data.join("maps/m.sd7"), ""),
			(data.join("games/g.sdd/modinfo.lua"), "name = 'g'\n"),
			(
				builds.join("games/github-dev-sphere-9108a17078f7.sdd/modinfo.lua"),
				"name = 'Sphere'\n",
			),
		] {
			std::fs::create_dir_all(path.parent().unwrap()).unwrap();
			std::fs::write(path, text).unwrap();
		}
		DataDirs::only(data)
	}

	async fn enter(
		client: &Client,
		lines: &mut Lines,
		write: &mut tokio::io::WriteHalf<DuplexStream>,
		room: u32,
	) {
		let joining = tokio::spawn({
			let client = client.clone();
			async move { client.join_battle("a".into(), room, None).await }
		});
		line_starting_with(lines, &format!("JOINBATTLE {room}")).await;
		write
			.write_all(format!("JOINBATTLE {room} h\nJOINEDBATTLE {room} me\n").as_bytes())
			.await
			.unwrap();
		joining.await.unwrap().unwrap();
	}

	type Tests = Arc<std::sync::Mutex<Vec<sandbox::Network>>>;

	/// A client on server "a", which lists rooms 5 and 6, in neither yet,
	/// with a sandbox that holds or does not and the tests made of it.
	async fn in_the_rooms(
		dir: &std::path::Path,
		dirs: DataDirs,
		holds: bool,
	) -> (Client, Tests, Lines, tokio::io::WriteHalf<DuplexStream>) {
		// On Linux the test runs a helper shipped beside modlobby, and nothing
		// ships beside a test binary. It is copied but never run here.
		let helper = sandbox::probe_exe();
		if !helper.exists() {
			std::fs::write(&helper, "").unwrap();
		}
		let tests = Tests::default();
		let (connector, mut servers) = in_memory_hosts(&["a"]);
		let client = Client::spawn_with(
			ThrottlePolicy::default(),
			Hardware::stub(),
			connector,
			Arc::new(latency::Unmeasured),
			Some(dir.join("state")),
			Some(dirs),
			Arc::new(crate::launch::confined::Tested {
				holds,
				tests: Arc::clone(&tests),
			}),
		);
		client
			.set_track_check(Arc::new(|_, _| {
				Box::pin(async { content::git::Reach::OnBranch("main".into()) })
			}))
			.await
			.unwrap();
		client.set_mod_trust(trust_sphere(true)).await.unwrap();
		let a = log_in(&client, "a");
		let rooms = [ROOM, LAN_ROOM].concat();
		let (lines, write) = accept_login_with(servers.remove("a").unwrap(), &rooms).await;
		a.await.unwrap().unwrap();
		(client, tests, lines, write)
	}

	/// The tests made of the sandbox, once there are `count`.
	async fn tested(tests: &Tests, count: usize) -> Vec<sandbox::Network> {
		let seen = || tests.lock().unwrap().clone();
		let all = tokio::time::timeout(Duration::from_secs(10), async {
			while seen().len() < count {
				tokio::time::sleep(Duration::from_millis(20)).await;
			}
		});
		assert!(all.await.is_ok(), "{count} expected: {:?}", seen());
		seen()
	}

	/// [`in_the_rooms`], which play a map this machine lacks and only their
	/// host has, and the maps that host is asked for. It sends none.
	async fn short_of_the_map(
		dir: &std::path::Path,
	) -> (
		Client,
		mpsc::UnboundedReceiver<String>,
		Lines,
		tokio::io::WriteHalf<DuplexStream>,
	) {
		let dirs = content_of_the_rooms(dir);
		std::fs::remove_file(dirs.write.join("maps/m.sd7")).unwrap();
		std::fs::write(
			dirs.write.join("engine/v").join(recoil::DOWNLOADER_BINARY),
			"",
		)
		.unwrap();
		let (client, _, lines, write) = in_the_rooms(dir, dirs, true).await;
		let (tell, asked) = mpsc::unbounded_channel();
		client
			.set_from_host(Arc::new(move |ask, _| {
				tell.send(ask.map).unwrap();
				Box::pin(async { Err("not sent".to_owned()) })
			}))
			.await
			.unwrap();
		(client, asked, lines, write)
	}

	async fn next_asked(asked: &mut mpsc::UnboundedReceiver<String>) -> Option<String> {
		let next = tokio::time::timeout(Duration::from_millis(300), asked.recv());
		next.await.ok().flatten()
	}

	#[tokio::test]
	async fn a_room_joined_by_hand_asks_its_host_for_the_map_at_once() {
		let dir = tempfile::tempdir().unwrap();
		let (client, mut asked, mut lines, mut write) = short_of_the_map(dir.path()).await;

		enter(&client, &mut lines, &mut write, 6).await;
		assert_eq!(next_asked(&mut asked).await.as_deref(), Some("m"));
		assert!(!client.snapshot().await.unwrap().content.unwrap().held);
		client.shutdown().await;
	}

	/// The setting is on, as it is by default, and is not what fetches here:
	/// the player's first act is, whatever it is, and the app's own is none.
	#[tokio::test]
	async fn a_room_the_app_joined_asks_its_host_for_nothing_before_the_player_acts() {
		for download in [true, false] {
			let dir = tempfile::tempdir().unwrap();
			let (client, mut asked, mut lines, mut write) = short_of_the_map(dir.path()).await;
			let app = client.by_app();

			enter(&app, &mut lines, &mut write, 6).await;
			app.take_seat(0, 0, false).await.unwrap();
			client.set_auto_download(false).await.unwrap();
			client.set_auto_download(true).await.unwrap();
			assert_eq!(next_asked(&mut asked).await, None);
			let content = client.snapshot().await.unwrap().content.unwrap();
			assert!(content.held && !content.map, "{content:?}");

			if download {
				client.download_missing().await.unwrap();
			} else {
				client.set_ready(true).await.unwrap();
			}
			assert_eq!(next_asked(&mut asked).await.as_deref(), Some("m"));
			// The host has said no once, which is not asked over again.
			assert_eq!(next_asked(&mut asked).await, None, "{download}");
			assert!(!client.snapshot().await.unwrap().content.unwrap().held);
			client.shutdown().await;
		}
	}

	/// While a game runs nothing is tested, so its end is when a room entered
	/// or changed meanwhile gets its test. The verdict taken away here stands
	/// for one the running game kept from being made.
	#[tokio::test]
	async fn a_game_ending_tests_the_sandbox_of_its_room() {
		let dir = tempfile::tempdir().unwrap();
		let dirs = content_of_the_rooms(dir.path());
		// The test binary stands in for the engine: it does not know the
		// engine's options, so it ends at once.
		crate::launch::confined::stand_in(
			std::env::current_exe().unwrap(),
			&dirs.write.join("engine/v").join(recoil::ENGINE_BINARY),
		);
		let (client, tests, mut lines, mut write) =
			in_the_rooms(dir.path(), dirs.clone(), true).await;
		enter(&client, &mut lines, &mut write, 5).await;
		tested(&tests, 1).await;
		let verdict = dir.path().join("state/sandbox-probe.json");
		tokio::time::timeout(Duration::from_secs(5), async {
			while !verdict.exists() {
				tokio::time::sleep(Duration::from_millis(20)).await;
			}
		})
		.await
		.expect("the verdict is kept");
		std::fs::remove_file(&verdict).unwrap();

		client
			.launch_hosted(dirs, "v".into(), "[game]\n{\n}\n".into())
			.await
			.unwrap();
		tested(&tests, 2).await;
		client.shutdown().await;
	}

	/// Entering a room tests the sandbox its game will run in, with nobody
	/// asking for a launch. What is tested does not depend on which mods the
	/// room loads, so a host changing them starts no other test -- nor another
	/// try where the sandbox failed. A room on the local network takes another
	/// sandbox, and its test comes last here: tests run one at a time, so any
	/// the mods had started would be before it.
	#[tokio::test]
	async fn entering_a_room_tests_its_sandbox_once_however_its_mods_change() {
		for holds in [true, false] {
			let dir = tempfile::tempdir().unwrap();
			let dirs = content_of_the_rooms(dir.path());
			let (client, tests, mut lines, mut write) = in_the_rooms(dir.path(), dirs, holds).await;
			let ui = Collector::default();
			client.subscribe(ui.clone()).await.unwrap();

			enter(&client, &mut lines, &mut write, 5).await;
			assert_eq!(tested(&tests, 1).await, [sandbox::Network::Outbound]);

			write.write_all(&mod_tags(Some(SPHERE_SHA))).await.unwrap();
			standings_shown(&ui, |s| {
				s[0] == lobby_ui::StandingView::Trusted { sandboxed: true }
			})
			.await;

			client.leave_battle().await.unwrap();
			line_starting_with(&mut lines, "LEAVEBATTLE").await;
			write.write_all(b"LEFTBATTLE 5 me\n").await.unwrap();
			enter(&client, &mut lines, &mut write, 6).await;
			assert_eq!(
				tested(&tests, 2).await,
				[sandbox::Network::Outbound, sandbox::Network::Private],
				"holds: {holds}"
			);
			client.shutdown().await;
		}
	}

	/// Only a game we watch waits while a launch is held. A seat in it is a
	/// promise to the others, and with nothing held every game brings its
	/// engine up. The launch shows as the in-game status that goes before it;
	/// the engine here is an empty file, so nothing runs.
	#[tokio::test]
	async fn a_held_launch_keeps_back_only_a_game_we_watch() {
		for (held, seat, launches) in [(false, 0, true), (true, 0, false), (true, 1 << 10, true)] {
			let dir = tempfile::tempdir().unwrap();
			let dirs = content_of_the_rooms(dir.path());
			let (client, tests, mut lines, mut write) = in_the_rooms(dir.path(), dirs, false).await;
			client
				.set_launch_hold(Arc::new(move || held))
				.await
				.unwrap();
			enter(&client, &mut lines, &mut write, 6).await;
			// Tested once the content is known to be here.
			tested(&tests, 1).await;

			let start = format!("CLIENTBATTLESTATUS me {seat} 0\nCLIENTSTATUS lan 65\n");
			write.write_all(start.as_bytes()).await.unwrap();
			// The start is dealt with once a snapshot has the game, so a launch
			// it brought is said before this line.
			let told = tokio::time::timeout(Duration::from_secs(5), async {
				let started = |snapshot: Snapshot| {
					let session = snapshot.session();
					session.is_some_and(|session| session.game_running.is_some())
				};
				while !started(client.snapshot().await.unwrap()) {
					tokio::time::sleep(Duration::from_millis(20)).await;
				}
			});
			told.await.expect("the game's start is seen");
			client.say("after".into()).await.unwrap();
			let next = tokio::time::timeout(Duration::from_secs(5), async {
				loop {
					let line = lines.next_line().await.unwrap().expect("client hung up");
					if line == "MYSTATUS 1" || line == "SAYBATTLE after" {
						return line;
					}
				}
			})
			.await
			.expect("a launch, or the word after it");
			assert_eq!(next == "MYSTATUS 1", launches, "held: {held}, seat: {seat}");
			client.shutdown().await;
		}
	}

	/// A skirmish seats the player as it opens, but not while a launch is
	/// held. The seat they had is still the one written down.
	#[tokio::test]
	async fn a_skirmish_opened_while_launches_are_held_is_watched_for_now() {
		for held in [false, true] {
			let dir = tempfile::tempdir().unwrap();
			let path = dir.path().join("skirmish.json");
			let client = spawn(in_memory().0);
			client
				.set_launch_hold(Arc::new(move || held))
				.await
				.unwrap();
			client.set_skirmish_path(Some(path.clone())).await.unwrap();
			let mut room = skirmish::Room::new("me", "game", "map", "engine");
			room.set_side(3);
			client.open_skirmish(room.clone()).await.unwrap();

			let open = client.skirmish_room().await.unwrap().unwrap();
			assert_eq!(open.seat().is_none(), held);
			let text = std::fs::read_to_string(&path).unwrap();
			let kept: skirmish::Room = serde_json::from_str(&text).unwrap();
			assert_eq!(kept.seat(), room.seat(), "held: {held}");
			client.shutdown().await;
		}
	}

	/// A launch no sandbox can hold is refused with the platform's reason and
	/// the way out: the mods can still run with the player's own rights.
	#[test]
	fn the_refusal_where_no_sandbox_holds_the_game_names_the_way_out() {
		let text = no_sandbox_refusal("this build has none for this platform yet");
		assert!(
			text.starts_with("this build has none for this platform yet"),
			"{text}"
		);
		assert!(text.contains("same access as modlobby"), "{text}");
		assert!(text.contains("Mods tab"), "{text}");
		assert!(text.contains("Settings › Mods"), "{text}");
	}

	#[tokio::test]
	async fn an_allowance_dies_with_the_commit_it_was_given_for() {
		let (client, ui, _lines, mut write) =
			joined_mods_lobby(content::git::Reach::OnBranch("main".into())).await;
		write.write_all(&mod_tags(Some(SPHERE_SHA))).await.unwrap();
		standings_shown(&ui, |s| asks(&s[0], lobby_ui::WhyView::Repo)).await;
		client
			.allow_mods_once(5, vec![format!("github:dev/sphere@{SPHERE_SHA}")], true)
			.await
			.unwrap();
		let elsewhere = client
			.allow_mods_once(6, vec![format!("github:dev/sphere@{SPHERE_SHA}")], true)
			.await;
		assert!(
			elsewhere.is_err(),
			"an allowance for another lobby is refused"
		);
		standings_shown(&ui, |s| {
			s[0] == lobby_ui::StandingView::Trusted { sandboxed: true }
		})
		.await;
		write.write_all(&mod_tags(Some(OTHER_SHA))).await.unwrap();
		standings_shown(&ui, |s| asks(&s[0], lobby_ui::WhyView::Repo)).await;
		client.shutdown().await;
	}

	#[tokio::test]
	async fn revoking_trust_refuses_the_launch_even_after_the_greeting() {
		let (client, ui, mut lines, mut write) =
			joined_mods_lobby(content::git::Reach::OnBranch("main".into())).await;
		client.set_mod_trust(trust_sphere(true)).await.unwrap();
		write.write_all(&mod_tags(Some(SPHERE_SHA))).await.unwrap();
		assert!(greeting_within(&mut lines, 2000).await, "never greeted");
		client
			.set_mod_trust(crate::trust::Trust::default())
			.await
			.unwrap();
		standings_shown(&ui, |s| asks(&s[0], lobby_ui::WhyView::Repo)).await;
		// The host's game starts; a launch now is refused for the mods, not
		// for the missing content.
		write.write_all(b"CLIENTSTATUS host 65\n").await.unwrap();
		tokio::time::sleep(Duration::from_millis(100)).await;
		let err = client.launch(scratch()).await.unwrap_err();
		assert!(
			matches!(&err, ClientError::Refused(text) if text.contains("Mods tab")),
			"{err:?}"
		);
		client.shutdown().await;
	}

	#[tokio::test]
	async fn a_mod_by_name_asks_and_is_never_fetched_on_its_own() {
		let (client, ui, _lines, mut write) =
			joined_mods_lobby(content::git::Reach::OnBranch("main".into())).await;
		write.write_all(&mod_tags(None)).await.unwrap();
		standings_shown(&ui, |s| asks(&s[0], lobby_ui::WhyView::Unpinned)).await;
		// Asked by hand, the fetch leaves it out and says why.
		let _ = client.download_missing().await;
		let said = tokio::time::timeout(Duration::from_secs(2), async {
			loop {
				let found = ui
					.take()
					.into_iter()
					.filter_map(|m| match m {
						UiMessage::Deltas { deltas, .. } => Some(deltas),
						_ => None,
					})
					.flatten()
					.find_map(|d| match d {
						Delta::Notice { text, .. } if text.contains("Mods tab") => Some(text),
						_ => None,
					});
				if let Some(text) = found {
					return text;
				}
				tokio::time::sleep(Duration::from_millis(20)).await;
			}
		})
		.await
		.expect("a notice saying the mod needs an OK");
		assert!(said.contains("github-dev-sphere"), "{said}");
		client.shutdown().await;
	}

	/// Only every mod trusted outside the sandbox opens the engine; a commit
	/// GitHub could not vouch for keeps it confined, whatever the list says.
	#[test]
	fn an_unvouched_commit_of_a_whitelisted_repo_runs_confined() {
		let open = Standing::Trusted { sandboxed: false };
		let boxed = Standing::Trusted { sandboxed: true };
		let unvouched = Standing::Asks(trust::Why::Branch("offline".into()));
		let build = || {
			vec![PathBuf::from(
				"mod-builds/games/github-dev-a-000000000000.sdd",
			)]
		};
		assert_eq!(
			how_to_launch(
				&[unvouched],
				true,
				build(),
				&GameIs::Bar,
				false,
				false,
				Addr::Public
			),
			LaunchHow::Confined(sandbox::Network::Outbound)
		);
		assert_eq!(
			how_to_launch(
				std::slice::from_ref(&open),
				true,
				build(),
				&GameIs::Bar,
				false,
				false,
				Addr::Public
			),
			LaunchHow::Trusted(build())
		);
		assert_eq!(
			how_to_launch(
				&[open.clone(), boxed],
				true,
				build(),
				&GameIs::Bar,
				false,
				false,
				Addr::Public
			),
			LaunchHow::Confined(sandbox::Network::Outbound)
		);
		assert_eq!(
			how_to_launch(
				&[open, Standing::Checking],
				true,
				build(),
				&GameIs::Bar,
				false,
				false,
				Addr::Public
			),
			LaunchHow::Confined(sandbox::Network::Outbound)
		);
		assert_eq!(
			how_to_launch(
				&[],
				false,
				Vec::new(),
				&GameIs::Bar,
				false,
				false,
				Addr::Public
			),
			LaunchHow::Open
		);
	}

	fn mcl() -> GameIs {
		GameIs::Other {
			key: "mechcommander: legacy".into(),
			label: "MechCommander: Legacy".into(),
		}
	}

	#[test]
	fn a_failed_confined_launch_of_another_game_offers_running_outside() {
		let confined = LaunchHow::Confined(sandbox::Network::Outbound);
		assert!(matches!(
			launch_failed(&mcl(), &confined, "the probe failed".into()),
			ClientError::SandboxRefused { game, label, reason }
				if game == "mechcommander: legacy"
					&& label == "MechCommander: Legacy"
					&& reason == "the probe failed"
		));
		assert!(matches!(
			launch_failed(&mcl(), &LaunchHow::Open, "no engine".into()),
			ClientError::Engine(reason) if reason == "no engine"
		));
		assert!(matches!(
			launch_failed(&GameIs::Bar, &confined, "the probe failed".into()),
			ClientError::Engine(reason) if reason == "the probe failed"
		));
	}

	#[test]
	fn a_game_run_outside_the_sandbox_runs_open() {
		let trust = Trust {
			open_games: ["mechcommander: legacy".to_owned()].into(),
			..Trust::default()
		};
		assert!(outside(&trust, &mcl()));
		assert!(!outside(&Trust::default(), &mcl()));
		assert!(!outside(&trust, &GameIs::Bar));
	}

	#[test]
	fn bar_with_the_switch_runs_home() {
		assert_eq!(
			how_to_launch(
				&[],
				false,
				Vec::new(),
				&GameIs::Bar,
				false,
				true,
				Addr::Public
			),
			LaunchHow::Home(sandbox::Network::Outbound)
		);
		assert_eq!(
			how_to_launch(
				&[],
				false,
				Vec::new(),
				&GameIs::Bar,
				false,
				true,
				Addr::Private
			),
			LaunchHow::Home(sandbox::Network::Private)
		);
	}

	#[test]
	fn bar_on_loopback_stays_open() {
		assert_eq!(
			how_to_launch(
				&[],
				false,
				Vec::new(),
				&GameIs::Bar,
				false,
				true,
				Addr::Loopback
			),
			LaunchHow::Open
		);
	}

	#[test]
	fn bar_without_mods_runs_open() {
		assert_eq!(
			how_to_launch(
				&[],
				false,
				Vec::new(),
				&GameIs::Bar,
				false,
				false,
				Addr::Private
			),
			LaunchHow::Open
		);
	}

	#[test]
	fn another_game_runs_confined() {
		assert_eq!(
			how_to_launch(&[], false, Vec::new(), &mcl(), false, false, Addr::Public),
			LaunchHow::Confined(sandbox::Network::Outbound)
		);
	}

	#[test]
	fn another_game_on_a_lan_gets_the_private_network() {
		assert_eq!(
			how_to_launch(&[], false, Vec::new(), &mcl(), false, false, Addr::Private),
			LaunchHow::Confined(sandbox::Network::Private)
		);
	}

	#[test]
	fn a_loopback_lobby_runs_open() {
		assert_eq!(
			how_to_launch(&[], false, Vec::new(), &mcl(), false, false, Addr::Loopback),
			LaunchHow::Open
		);
	}

	#[test]
	fn another_game_with_trusted_mods_stays_confined_unless_outside() {
		let open = Standing::Trusted { sandboxed: false };
		let build = || {
			vec![PathBuf::from(
				"mod-builds/games/github-dev-a-000000000000.sdd",
			)]
		};
		assert_eq!(
			how_to_launch(
				std::slice::from_ref(&open),
				true,
				build(),
				&mcl(),
				false,
				false,
				Addr::Public
			),
			LaunchHow::Confined(sandbox::Network::Outbound)
		);
		assert_eq!(
			how_to_launch(
				std::slice::from_ref(&open),
				true,
				build(),
				&mcl(),
				true,
				false,
				Addr::Public
			),
			LaunchHow::Trusted(build())
		);
		assert_eq!(
			how_to_launch(&[], false, Vec::new(), &mcl(), true, false, Addr::Public),
			LaunchHow::Open
		);
	}

	/// The notices the view was told of, newest last, once one says `text`.
	async fn notice_saying(ui: &Collector, text: &str) -> String {
		tokio::time::timeout(Duration::from_secs(3), async {
			loop {
				let found = ui
					.take()
					.into_iter()
					.filter_map(|m| match m {
						UiMessage::Deltas { deltas, .. } => Some(deltas),
						_ => None,
					})
					.flatten()
					.find_map(|d| match d {
						Delta::Notice { text: said, .. } if said.contains(text) => Some(said),
						_ => None,
					});
				if let Some(said) = found {
					return said;
				}
				tokio::time::sleep(Duration::from_millis(20)).await;
			}
		})
		.await
		.unwrap_or_else(|_| panic!("no notice saying {text:?}"))
	}

	/// A host that swaps the mod's commit and starts the game in one breath:
	/// the launch decides from the lobby as it is now, not from the standings
	/// worked out before the swap.
	#[tokio::test]
	async fn a_swap_and_a_start_in_one_write_launch_on_fresh_standings() {
		let (client, ui, mut lines, mut write) =
			joined_mods_lobby(content::git::Reach::OnBranch("main".into())).await;
		client.set_mod_trust(trust_sphere(true)).await.unwrap();
		write.write_all(&mod_tags(Some(SPHERE_SHA))).await.unwrap();
		assert!(greeting_within(&mut lines, 2000).await);
		standings_shown(&ui, |s| {
			s[0] == lobby_ui::StandingView::Trusted { sandboxed: true }
		})
		.await;
		// Asked before the game exists: the launch waits for the start.
		client.launch(scratch()).await.unwrap();
		let mut swap = mod_tags(Some(OTHER_SHA));
		swap.extend_from_slice(b"CLIENTSTATUS host 65\n");
		write.write_all(&swap).await.unwrap();
		let said = notice_saying(&ui, "Mods tab").await;
		assert!(!said.contains("content you do not have"), "{said}");
		client.shutdown().await;
	}

	/// GitHub's refusal is not forever: once there is a way to ask again,
	/// the mod is asked about again.
	#[tokio::test]
	async fn a_refused_answer_is_asked_again_once_github_can_be_asked() {
		let (client, ui, _lines, mut write) = joined_mods_lobby(content::git::Reach::Unknown(
			"GitHub's hourly allowance of requests for this address is used up".into(),
		))
		.await;
		client.set_mod_trust(trust_sphere(true)).await.unwrap();
		write.write_all(&mod_tags(Some(SPHERE_SHA))).await.unwrap();
		standings_shown(&ui, |s| asks(&s[0], lobby_ui::WhyView::Branch)).await;
		client
			.set_track_check(Arc::new(|_, _| {
				Box::pin(async { content::git::Reach::OnBranch("main".into()) })
			}))
			.await
			.unwrap();
		standings_shown(&ui, |s| {
			s[0] == lobby_ui::StandingView::Trusted { sandboxed: true }
		})
		.await;
		client.shutdown().await;
	}

	/// The same trust pushed again -- every settings save does -- is not a
	/// reason to read the game archives again.
	#[tokio::test]
	async fn the_same_trust_pushed_again_checks_nothing_again() {
		let (client, ui, _lines, mut write) =
			joined_mods_lobby(content::git::Reach::OnBranch("main".into())).await;
		client.set_mod_trust(trust_sphere(true)).await.unwrap();
		write.write_all(&mod_tags(Some(SPHERE_SHA))).await.unwrap();
		standings_shown(&ui, |s| {
			s[0] == lobby_ui::StandingView::Trusted { sandboxed: true }
		})
		.await;
		tokio::time::sleep(Duration::from_millis(100)).await;
		let _ = ui.take();
		client.set_mod_trust(trust_sphere(true)).await.unwrap();
		tokio::time::sleep(Duration::from_millis(200)).await;
		let checked_again = ui
			.take()
			.into_iter()
			.filter_map(|m| match m {
				UiMessage::Deltas { deltas, .. } => Some(deltas),
				_ => None,
			})
			.flatten()
			.any(|d| matches!(d, Delta::ContentCheck(_)));
		assert!(!checked_again, "the same trust re-ran the content check");
		client.shutdown().await;
	}

	/// An allowance given in one lobby does not follow you into another with
	/// the very same mods: it was given for that lobby.
	#[tokio::test]
	async fn an_allowance_stays_in_the_lobby_it_was_given_for() {
		let (client, ui, mut lines, mut write) =
			joined_mods_lobby(content::git::Reach::OnBranch("main".into())).await;
		write.write_all(&mod_tags(Some(SPHERE_SHA))).await.unwrap();
		standings_shown(&ui, |s| asks(&s[0], lobby_ui::WhyView::Repo)).await;
		// Given with the player's own rights, as the card does where no
		// sandbox holds a modded game.
		client
			.allow_mods_once(5, vec![format!("github:dev/sphere@{SPHERE_SHA}")], false)
			.await
			.unwrap();
		standings_shown(&ui, |s| {
			s[0] == lobby_ui::StandingView::Trusted { sandboxed: false }
		})
		.await;
		// Another lobby of the same host, with the same mods.
		write
			.write_all(b"BATTLEOPENED 6 0 0 host 1.2.3.4 8453 16 0 0 h R\tv\tm\tt\tg2\n")
			.await
			.unwrap();
		client.leave_battle().await.unwrap();
		line_starting_with(&mut lines, "LEAVEBATTLE").await;
		write.write_all(b"LEFTBATTLE 5 me\n").await.unwrap();
		let joining = tokio::spawn({
			let client = client.clone();
			async move { client.join_battle("a".into(), 6, None).await }
		});
		line_starting_with(&mut lines, "JOINBATTLE 6").await;
		write
			.write_all(b"JOINBATTLE 6 h\nJOINEDBATTLE 6 me\n")
			.await
			.unwrap();
		joining.await.unwrap().unwrap();
		write.write_all(&mod_tags(Some(SPHERE_SHA))).await.unwrap();
		standings_shown(&ui, |s| asks(&s[0], lobby_ui::WhyView::Repo)).await;
		client.shutdown().await;
	}

	/// Which of a lobby's mods a fetch may ask for: only those that run and
	/// are not here, with a checksum to hold them to.
	#[test]
	fn only_a_mod_that_runs_and_is_missing_is_fetchable() {
		let sum = "ab".repeat(64);
		let mutator = lobby_core::Mutator {
			name: "Sphere v1".into(),
			checksum: Some(sum),
			source: None,
			date: None,
			track: None,
		};
		let runs = Standing::Trusted { sandboxed: true };
		let asking = Standing::Asks(trust::Why::Unpinned);
		assert!(fetchable(&[(mutator.clone(), false, runs.clone())]));
		assert!(
			!fetchable(&[(mutator.clone(), true, runs.clone())]),
			"already here"
		);
		assert!(
			!fetchable(&[(mutator.clone(), false, asking)]),
			"asks first"
		);
		assert!(
			!fetchable(&[(mutator, false, Standing::Checking)]),
			"not settled"
		);
	}

	/// A modded game's exit keeps what it left of the player's settings
	/// with its set, whatever its exit code was; an open game keeps nothing
	/// here, since it writes the player's own files.
	#[test]
	fn an_exit_without_a_code_still_captures() {
		let dir = tempfile::tempdir().unwrap();
		let data = dir.path().join("data");
		let mods = crate::mods::layout(&data);
		std::fs::create_dir_all(mods.write.join("LuaUI").join("Config")).unwrap();
		std::fs::write(
			mods.write.join("springsettings.cfg"),
			"Fullscreen = 0
",
		)
		.unwrap();
		let set = crate::modsettings::ModSet::of(&[lobby_core::Mutator {
			name: "github-dev-sphere-000000000000.sdd".into(),
			checksum: None,
			source: Some(lobby_core::GitPin {
				repo: "dev/sphere".into(),
				commit: "0".repeat(40),
			}),
			date: None,
			track: None,
		}]);
		let run = EngineRun {
			write: data.clone(),
			snapshot: None,
			set: Some((set.clone(), mods.clone())),
			home: None,
			replay: false,
		};
		let capture = capture_at_exit(&run, "2026-10-22T10:00:00Z")
			.expect("a modded run keeps its settings")
			.unwrap();
		assert_eq!(
			capture.set(),
			Some((set, Some("2026-10-22T10:00:00Z".into())))
		);
		assert!(capture.after().join("springsettings.cfg").is_file());
		let open = EngineRun {
			write: data,
			snapshot: None,
			set: None,
			home: None,
			replay: false,
		};
		assert!(capture_at_exit(&open, "2026-10-22T10:00:00Z").is_none());
	}
}
