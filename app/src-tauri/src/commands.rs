//! The commands the webview may invoke. Each one is a thin translation to the
//! runtime client or the settings store; errors cross as `{ code, message }`.

use std::collections::BTreeMap;
use std::future::Future;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use lobby_runtime::{ClientError, launch, player_files};
use lobby_ui::UiMessage;
use serde::Serialize;
use settings::model::{Builtin, ServerEntry};
use settings::{CredentialError, Settings, credentials};
use spring_protocol::{Endpoint, LoginRequest, TransportError, server_id};
use tauri::ipc::Channel;
use tauri::{Manager, State};
use tweaks::{DiffView, Kind, Prepared, Slot, TweakView};

use crate::state::App;
use crate::transport::ChannelTransport;

pub(crate) const LOBBY_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiError {
	pub code: &'static str,
	pub message: String,
}

impl ApiError {
	pub(crate) fn new(code: &'static str, message: impl Into<String>) -> Self {
		Self {
			code,
			message: message.into(),
		}
	}
}

impl From<ClientError> for ApiError {
	fn from(err: ClientError) -> Self {
		let code = match &err {
			ClientError::NotConnected => "notConnected",
			ClientError::AlreadyConnected => "alreadyConnected",
			ClientError::Transport(TransportError::NoEncryption(_)) => "noEncryption",
			ClientError::Transport(TransportError::CertificateChanged { .. }) => {
				"certificateChanged"
			}
			ClientError::Transport(_) => "transport",
			ClientError::Refused(_) | ClientError::Downloading => "refused",
			ClientError::LoginDenied(_) => "loginDenied",
			ClientError::TooLong(_) => "tooLong",
			ClientError::Engine(_) => "engine",
			ClientError::SandboxRefused { .. } => "sandboxRefused",
			ClientError::Stopped => "stopped",
			ClientError::NoCredentials => "noCredentials",
			ClientError::Unverified(_) => "unverified",
			ClientError::NameTaken(_) => "nameTaken",
		};
		Self::new(code, err.to_string())
	}
}

impl From<settings::Error> for ApiError {
	fn from(err: settings::Error) -> Self {
		Self::new("settings", err.to_string())
	}
}

impl From<CredentialError> for ApiError {
	fn from(err: CredentialError) -> Self {
		Self::new("credentials", err.to_string())
	}
}

impl From<tweaks::Error> for ApiError {
	fn from(err: tweaks::Error) -> Self {
		let code = match &err {
			tweaks::Error::Base64(_) => "base64",
			tweaks::Error::Utf8 => "utf8",
			tweaks::Error::Lua(_) => "lua",
			tweaks::Error::Underscore(_) => "underscore",
			tweaks::Error::Json(_) => "json",
			tweaks::Error::Boxes(_) => "boxes",
		};
		Self::new(code, err.to_string())
	}
}

pub(crate) type Result<T> = std::result::Result<T, ApiError>;

/// Installs the channel the runtime streams into; a snapshot arrives at once.
#[tauri::command]
pub async fn subscribe(
	app: State<'_, App>,
	overlay: State<'_, std::sync::Arc<crate::overlay::Controller>>,
	channel: Channel<UiMessage>,
) -> Result<()> {
	// The front end is up and asking: the last of the startup milestones.
	tracing::debug!(ms = crate::since_start(), "startup: front end subscribed");
	app.client
		.subscribe(ChannelTransport {
			channel,
			overlay: overlay.inner().clone(),
		})
		.await?;
	Ok(())
}

/// Logs in to `server` — an id, the host lowercased — with the given
/// password or the remembered one. Resolves when the lobby is ready, with the
/// settings as the login left them. `remember` keeps the password in the OS
/// keyring, never the file.
#[tauri::command]
pub async fn login(
	app: State<'_, App>,
	server: String,
	username: String,
	password: Option<String>,
	remember: bool,
	auto_login: bool,
) -> Result<Settings> {
	log_in(&app, &server, username, password, remember, auto_login).await
}

/// What [`login`] does, for a caller that holds the app rather than a
/// command's view of it: the logins the start makes by itself.
pub(crate) async fn log_in(
	app: &App,
	server: &str,
	username: String,
	password: Option<String>,
	remember: bool,
	auto_login: bool,
) -> Result<Settings> {
	if username.trim().is_empty() {
		return Err(ApiError::new("input", "a username is required"));
	}
	let entry = entry(app, server)?;
	let password = match password.filter(|p| !p.is_empty()) {
		Some(password) => password,
		None => credentials::password(&*app.credentials, server, &username)?
			.ok_or_else(|| ApiError::new("input", "no password given or remembered"))?,
	};
	let request = LoginRequest::new(
		&username,
		&password,
		LOBBY_VERSION,
		app.hardware.lobby_hash.clone(),
	);

	guarded_login(app, server, app.client.login(endpoint(&entry), request)).await?;

	remember_account(app, server, username, &password, remember, auto_login)
}

/// The server the settings list under `server`, by its id.
fn entry(app: &App, server: &str) -> Result<ServerEntry> {
	app.settings
		.get()
		.servers
		.into_iter()
		.find(|entry| server_id(&entry.host) == server)
		.ok_or_else(|| ApiError::new("input", format!("no server {server} in the settings")))
}

/// Which server an entry names, and what it may be reached by. The way in
/// is found by trying.
fn endpoint(entry: &ServerEntry) -> Endpoint {
	Endpoint {
		host: entry.host.clone(),
		ports: entry.ports.clone(),
		allow_plain: entry.allow_unencrypted,
		preferred: None,
		roots_only: entry.builtin == Some(Builtin::Bar),
	}
}

/// Keeps the account a session was just opened as: the password in the OS
/// keyring, the rest beside it in the settings file. Answers with the
/// settings as written, which the caller applies: our own write raises no
/// change event, so this is how the front end learns of it — and a copy
/// that never learned would save the old account back over the new.
///
/// Shared by logging in and by confirming a new account's code, because both
/// end in a session and there is one thing worth remembering about either.
/// Written only after the server has said yes, so a failed attempt leaves
/// nothing behind.
fn remember_account(
	app: &App,
	server: &str,
	username: String,
	password: &str,
	remember: bool,
	auto_login: bool,
) -> Result<Settings> {
	if remember {
		credentials::keep(&*app.credentials, server, &username, password)?;
	} else {
		credentials::forget(&*app.credentials, server, &username)?;
	}
	Ok(app.settings.update(|s| {
		if let Some(entry) = s
			.servers
			.iter_mut()
			.find(|entry| server_id(&entry.host) == server)
		{
			entry.username = username;
		}
		s.account.remember_password = remember;
		// Without a remembered password there is nothing to log in with.
		s.account.auto_login = auto_login && remember;
	})?)
}

/// Tries the last login again, now rather than when the runtime's own retry
/// falls due, under `server`'s flood guard — over the server as the settings
/// have it now, so ports changed or plaintext allowed since the login take
/// hold.
///
/// With nothing held from this run — logged out of, or never logged in to —
/// the keyring's password for the server's account is used instead: asking
/// to reconnect is asking to be let back in, not to be shown a form for what
/// is already known. Fails with `noCredentials` only when neither has one.
#[tauri::command]
pub async fn reconnect(app: State<'_, App>, server: String) -> Result<()> {
	// Gone from the settings: what the login used is all there is.
	let entry = entry(&app, &server).ok();
	let kept = guarded_login(
		&app,
		&server,
		app.client
			.reconnect(server.clone(), entry.as_ref().map(endpoint)),
	)
	.await;
	if !matches!(&kept, Err(err) if err.code == "noCredentials") {
		return kept;
	}
	let Some(entry) = entry.filter(|entry| !entry.username.trim().is_empty()) else {
		return kept;
	};
	let Some(password) = credentials::password(&*app.credentials, &server, &entry.username)? else {
		return kept;
	};
	let request = LoginRequest::new(
		&entry.username,
		&password,
		LOBBY_VERSION,
		app.hardware.lobby_hash.clone(),
	);
	guarded_login(&app, &server, app.client.login(endpoint(&entry), request)).await
}

/// One login attempt under `server`'s flood guard, whichever command makes
/// it. The server counts logins whether or not they succeed; sending one it
/// would refuse only wastes the allowance.
async fn guarded_login(
	app: &App,
	server: &str,
	attempt: impl Future<Output = std::result::Result<(), ClientError>>,
) -> Result<()> {
	let guard = &app.login_guard;
	let asked = SystemTime::now();
	if let Some(wait) = guard.wait(server, asked) {
		return Err(throttled(wait));
	}
	let result = attempt.await;
	// Counted as of when it was asked for, and only if a login went out: one
	// that stopped here costs the server's allowance nothing, and counting it
	// would hold the next — the real one — back for twenty seconds.
	if reached_the_server(&result) {
		guard.record_attempt(server, asked);
	}
	match result {
		Ok(()) => {
			guard.record_success(server, SystemTime::now());
			Ok(())
		}
		Err(err) => {
			if settings::is_flood_refusal(&err.to_string()) {
				guard.record_refusal(server, SystemTime::now());
			}
			Err(err.into())
		}
	}
}

/// Whether a login attempt got as far as sending one: nothing to log in with,
/// or a login already under way, never did.
fn reached_the_server(result: &std::result::Result<(), ClientError>) -> bool {
	!matches!(
		result,
		Err(ClientError::NoCredentials | ClientError::AlreadyConnected)
	)
}

/// Seconds a login to `server` must wait for teiserver's limit to lapse; 0 when clear.
#[tauri::command]
pub fn login_wait(app: State<'_, App>, server: String) -> u64 {
	app.login_guard
		.wait(&server, SystemTime::now())
		.map_or(0, |wait| wait.as_secs())
}

fn throttled(wait: Duration) -> ApiError {
	ApiError::new(
		"throttled",
		format!(
			"teiserver refuses a login within 20 seconds of the last; waiting {}s",
			wait.as_secs()
		),
	)
}

/// Creates an account and logs in on it, answering with the user agreement.
///
/// A new account is unverified: the server emails a code, and answers the
/// login that follows with its agreement rather than with a session.
/// [`confirm_agreement`] finishes the job, on the connection this leaves open.
#[tauri::command]
pub async fn register(
	app: State<'_, App>,
	server: String,
	username: String,
	password: String,
	email: String,
) -> Result<Vec<String>> {
	if let Some(problem) = spring_protocol::login::name_problem(&username) {
		return Err(ApiError::new("input", problem));
	}
	if password.is_empty() {
		return Err(ApiError::new("input", "a password is required"));
	}
	if !email.contains('@') || email.contains(' ') {
		return Err(ApiError::new("input", "an email address is required"));
	}

	let entry = entry(&app, &server)?;
	let request = LoginRequest::new(
		&username,
		&password,
		LOBBY_VERSION,
		app.hardware.lobby_hash.clone(),
	);

	// No login guard here. `REGISTER` never reaches teiserver's flood check —
	// `spring_in.ex:335` goes straight to `CacheUser.register_user_with_md5`
	// — and that check is keyed by account, so the login that follows starts
	// from zero on an account that did not exist a moment ago. Counting it
	// here throttled nothing but that login.
	Ok(app
		.client
		.register(endpoint(&entry), request, email, password)
		.await?)
}

/// Sends the emailed code, which is what finishes a new account's first login.
///
/// The server verifies the account and completes the login on the same
/// connection (`spring_in.ex:353` ends in `do_login_accepted`), so this
/// resolves the way a login does — and, like a login, it is where the account
/// becomes the one this machine remembers.
#[tauri::command]
pub async fn confirm_agreement(
	app: State<'_, App>,
	server: String,
	username: String,
	password: String,
	code: String,
	remember: bool,
	auto_login: bool,
) -> Result<Settings> {
	if code.trim().is_empty() {
		return Err(ApiError::new("input", "the emailed code is required"));
	}
	app.client
		.confirm_agreement(server.clone(), code.trim().to_owned())
		.await?;
	remember_account(&app, &server, username, &password, remember, auto_login)
}

/// Why a username would be refused, answered without asking the server.
///
/// The rules are teiserver's own and purely mechanical, so a typo costs
/// neither a round trip nor the one login it allows per twenty seconds.
/// Whether the name is taken only the server can say, and it does.
#[tauri::command]
pub fn name_problem(username: String) -> Option<String> {
	spring_protocol::login::name_problem(&username)
}

/// Logs out of `server`, or of every server with none named.
#[tauri::command]
pub async fn logout(app: State<'_, App>, server: Option<String>) -> Result<()> {
	app.client.logout(server).await?;
	Ok(())
}

/// Reads the rapid master index at `url` and says what it lists, or why it
/// cannot be one: for the person typing a server's rapid address in.
#[tauri::command]
pub async fn check_rapid(app: State<'_, App>, url: String) -> Result<content::rapid::RapidSummary> {
	let url = url.trim();
	app.rapid.vet(url).await.map_err(rapid_refusal)?;
	app.rapid.summary(url).await.map_err(rapid_refusal)
}

/// The games `server`'s own rapid publishes, newest first, each by the tag
/// that fetches it: what a room there can be switched to. Empty for a
/// server with no rapid of its own. Only names are read here; a game is
/// held to BAR's names when it is fetched.
#[tauri::command]
pub async fn rapid_games(
	app: State<'_, App>,
	server: String,
) -> Result<Vec<content::rapid::Published>> {
	let Some(master) = entry(&app, &server)?.rapid else {
		return Ok(Vec::new());
	};
	let published = app
		.rapid
		.published(&master)
		.await
		.map_err(|err| ApiError::new("network", err.to_string()))?;
	Ok(content::rapid::switchable(&published))
}

/// Whether `url` answers like a map search, for the person typing one in.
#[tauri::command]
pub async fn check_map_search(app: State<'_, App>, url: String) -> Result<()> {
	content::map_search::check(&app.http, url.trim())
		.await
		.map_err(|reason| ApiError::new("input", reason))
}

/// Wrong input, not the app's failing: the address is the user's.
fn rapid_refusal(err: content::rapid::Error) -> ApiError {
	ApiError::new("input", err.to_string())
}

/// Where BAR's lobby, games and maps are, as its launcher config said at
/// this start: what an empty address on a server card stands for.
#[tauri::command]
pub async fn bar_config(app: State<'_, App>) -> Result<content::launcher::BarConfig> {
	Ok(app.bar.clone())
}

/// Forgets which way into `host` worked -- and the certificate trusted
/// there, if one was -- so the next connect tries every way.
#[tauri::command]
pub async fn forget_way(app: State<'_, App>, host: String) -> Result<()> {
	app.client.forget_way(host).await?;
	Ok(())
}

#[tauri::command]
pub async fn join_battle(
	app: State<'_, App>,
	server: String,
	id: u32,
	password: Option<String>,
) -> Result<()> {
	// A room on the LAN is reached first, then joined; and a room that will
	// not be there after a restart is not one to offer back.
	if server_id(&server) == lan::LAN_ID {
		crate::lan::ensure_connected(&app, id).await?;
		app.client
			.join_battle(server, lan::BATTLE_ID, password)
			.await?;
		return Ok(());
	}
	app.client.join_battle(server.clone(), id, password).await?;
	// Remembered only once the host has let us in, so a room that refused us
	// is never offered back.
	app.rejoin.remember(&server, id);
	Ok(())
}

#[tauri::command]
pub async fn leave_battle(app: State<'_, App>) -> Result<()> {
	app.client.leave_battle().await?;
	// Leaving on purpose is the one case where we should not be asked about it
	// again; a crash never gets here, which is exactly the point.
	app.rejoin.forget();
	Ok(())
}

/// A room, and the server it is on.
#[derive(Debug, Clone, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BattleOn {
	pub server: String,
	pub id: u32,
}

/// The room we were in when the app last stopped, if it stopped without
/// leaving. The caller checks it is still open before offering it.
#[tauri::command]
pub fn remembered_battle(app: State<'_, App>) -> Option<BattleOn> {
	app.rejoin
		.remembered()
		.map(|(server, id)| BattleOn { server, id })
}

/// Drops the offer without joining anything.
#[tauri::command]
pub fn forget_battle(app: State<'_, App>) {
	app.rejoin.forget();
}

/// Connects the engine to the room's game as a spectator, now or when it starts.
#[tauri::command]
pub async fn launch(app: State<'_, App>) -> Result<()> {
	app.client.launch(data_dirs(&app)?).await?;
	Ok(())
}

#[tauri::command]
pub async fn say_battle(app: State<'_, App>, text: String) -> Result<()> {
	app.client.say(text).await?;
	Ok(())
}

#[tauri::command]
pub async fn join_channel(
	app: State<'_, App>,
	server: String,
	room: String,
	key: Option<String>,
) -> Result<()> {
	app.client.join_channel(server, room, key).await?;
	Ok(())
}

#[tauri::command]
pub async fn leave_channel(app: State<'_, App>, server: String, room: String) -> Result<()> {
	app.client.leave_channel(server, room).await?;
	Ok(())
}

#[tauri::command]
pub async fn say_channel(
	app: State<'_, App>,
	server: String,
	room: String,
	text: String,
) -> Result<()> {
	app.client.say_channel(server, room, text).await?;
	Ok(())
}

#[tauri::command]
pub async fn say_private(
	app: State<'_, App>,
	server: String,
	user: String,
	text: String,
) -> Result<()> {
	app.client.say_private(server, user, text).await?;
	Ok(())
}

/// Asks for the server's channel directory; it arrives as a `Directory` delta.
#[tauri::command]
pub async fn list_channels(app: State<'_, App>, server: String) -> Result<()> {
	app.client.list_channels(server).await?;
	Ok(())
}

/// What this machine can start a game with.
#[tauri::command]
pub async fn skirmish_options(app: State<'_, App>) -> Result<SkirmishOptions> {
	let library = content::Library::new(data_dirs(&app)?);
	// Spring names, not file names: what a room, a start script and `!map`
	// all want. The published index answers for BAR's maps and the archive
	// for everyone else's, so a picker never has to guess one.
	let index = app.map_index().await;
	let maps = library
		.installed_map_files()
		.into_iter()
		.map(|stem| match index.names.get(&stem) {
			Some(known) => known.clone(),
			None => library.map_spring_name(&stem),
		})
		.collect();
	Ok(SkirmishOptions {
		games: library.installed_games(),
		dev_games: library.dev_games(),
		maps,
		engines: library.installed_engines(),
		ais: library.installed_ais(),
	})
}

/// The newest version of `game`'s own line that BAR's rapid publishes, when
/// it is newer than `game` itself.
///
/// A room on the server is kept current by its host; a skirmish is the one
/// room nobody updates, so it asks. BAR's master index is the one asked
/// because a skirmish has no server whose rapid it would use instead.
///
/// A rapid server that cannot be reached is not news: there is simply no
/// newer version to report.
#[tauri::command]
pub async fn newer_game(app: State<'_, App>, game: String) -> Result<Option<String>> {
	let Ok(names) = app.rapid.bar_names().await else {
		return Ok(None);
	};
	Ok(content::newer_than(&game, &names))
}

/// What an engine AI declares it can be told.
///
/// `AIOptions.lua` is the same `local options = { … }` table a game's
/// `modoptions.lua` is, so the same parser reads it and the same rows draw it.
/// An empty answer means the AI ships no options, or is not installed for the
/// engine asked about — neither is a failure.
#[tauri::command]
pub async fn ai_options(
	app: State<'_, App>,
	engine: String,
	ai: String,
) -> Result<Vec<modoptions::ModOption>> {
	let Some(dirs) = data_dirs_of(&app) else {
		return Ok(Vec::new());
	};
	disk_work(move || {
		let Some(path) = content::Library::new(dirs).find_ai_options(&engine, &ai) else {
			return Ok(Vec::new());
		};
		let Ok(text) = std::fs::read_to_string(path) else {
			return Ok(Vec::new());
		};
		modoptions::ai::parse(&ai, &text).map_err(|err| ApiError::new("aiOptions", err.to_string()))
	})
	.await?
}

/// Where the skirmish room is kept between runs.
pub fn skirmish_path(app: &App) -> std::path::PathBuf {
	app.settings.dir().join("skirmish.json")
}

/// The room as it was left last time.
///
/// A file that will not parse is ignored rather than complained about: it is a
/// convenience, the room it describes is one nobody has asked for yet, and the
/// next change overwrites it.
fn remembered_skirmish(app: &State<'_, App>) -> Option<skirmish::Room> {
	let text = std::fs::read_to_string(skirmish_path(app)).ok()?;
	serde_json::from_str(&text)
		.inspect_err(|err| tracing::debug!(%err, "the kept skirmish room could not be read"))
		.ok()
}

/// A map's spring name, which is what a start script names it by.
///
/// What is on disk is the archive's file name -- underscored, and lowercased
/// if BAR put it there -- and nothing in it records the capitalisation, so
/// the name comes from BAR's published index, the same one the minimaps do.
/// A map the index has never heard of has its name read back out of the file
/// name instead, which the engine can resolve; the file name itself, with its
/// underscores, is a name it cannot.
async fn spring_name(app: &State<'_, App>, map: String) -> String {
	if map.is_empty() {
		return map;
	}
	let index = app.map_index().await;
	if let Some(known) = index.names.get(&map) {
		return known.clone();
	}
	// Not one BAR publishes: the archive is the only place its name is
	// written down, and a map on the LAN is never anywhere else.
	match data_dirs_of(app) {
		Some(dirs) => content::Library::new(dirs).map_spring_name(&map),
		None => content::map_name_from_stem(&map),
	}
}

/// The name to play under.
///
/// A skirmish needs no account, so someone who has never logged in still needs
/// something to appear as.
pub(crate) fn player_name(app: &App) -> String {
	app.settings
		.get()
		.servers
		.into_iter()
		.map(|entry| entry.username)
		.find(|name| !name.trim().is_empty())
		.unwrap_or_else(|| "Player".to_owned())
}

/// Opens the room with no server behind it, on whatever this machine has.
///
/// The newest of each is the useful guess: it is what a person who installed
/// BAR yesterday wants, and every part of it can be changed in the room.
#[tauri::command]
pub async fn skirmish_open(
	app: State<'_, App>,
	game: Option<String>,
	map: Option<String>,
	engine: Option<String>,
) -> Result<()> {
	// The one left from last time, if nothing has been asked for and nothing
	// is open. Read here rather than in the runtime so that restoring and
	// building a fresh one are the same decision, made once.
	if game.is_none() && map.is_none() && engine.is_none() {
		if app.client.skirmish_room().await?.is_some() {
			return Ok(());
		}
		if let Some(room) = remembered_skirmish(&app) {
			app.client.open_skirmish(room).await?;
			return Ok(());
		}
	}
	let library = content::Library::new(data_dirs(&app)?);
	// The newest, which is what both lists are ordered by and what somebody
	// who installed BAR yesterday wants. Every part of it can be changed in
	// the room afterwards.
	let newest = |asked: Option<String>, from: Vec<String>| {
		asked
			.filter(|asked| !asked.is_empty())
			.or_else(|| from.into_iter().next())
			.unwrap_or_default()
	};
	let mut room = skirmish::Room::new(
		player_name(&app),
		newest(game, library.installed_games()),
		// Maps have no newest; the list is alphabetical and the first of it is
		// at least the same one every time.
		spring_name(&app, newest(map, library.installed_map_files())).await,
		newest(engine, library.installed_engines()),
	);
	room.set_side(app.settings.get().play.last_side);
	app.client.open_skirmish(room).await?;
	Ok(())
}

#[tauri::command]
pub async fn skirmish_close(app: State<'_, App>) -> Result<()> {
	app.client.close_skirmish().await?;
	Ok(())
}

/// One change to that room. Every way it can change comes through here, which
/// is what makes its log a complete account of what happened to it.
#[tauri::command]
pub async fn skirmish_act(app: State<'_, App>, act: skirmish::Act) -> Result<()> {
	app.client.skirmish(act).await?;
	Ok(())
}

/// Writes its script and starts the engine on it.
#[tauri::command]
pub async fn skirmish_launch(app: State<'_, App>) -> Result<()> {
	app.client.launch_skirmish().await?;
	Ok(())
}

/// Fetches whatever of the skirmish room's engine, game and map is missing.
#[tauri::command]
pub async fn skirmish_download_missing(app: State<'_, App>) -> Result<()> {
	app.client.skirmish_download().await?;
	Ok(())
}

/// Puts a tweak in one of the room's slots.
///
/// Prepared exactly as it would be for a room on the server, then handed to
/// the same `!bSet` the console takes — so what the editor copies to the
/// clipboard and what it sends here are one command, not two code paths.
///
/// The length gauge is not enforced. Its cap is the server's chat limit, and
/// there is no chat here: a tweak too big to say in a room still fits in a
/// start script perfectly well.
#[tauri::command]
pub async fn skirmish_tweak_send(
	app: State<'_, App>,
	lua: String,
	slot: Slot,
	direct: bool,
	minify: bool,
) -> Result<Prepared> {
	let prepared = tweaks::prepare(&lua, slot, direct, minify)?;
	app.client
		.skirmish(skirmish::Act::Say {
			text: prepared.command.clone(),
		})
		.await?;
	Ok(prepared)
}

/// Clears a slot the way Chobby does, with the literal `0`.
#[tauri::command]
pub async fn skirmish_tweak_clear(app: State<'_, App>, slot: Slot) -> Result<()> {
	app.client
		.skirmish(skirmish::Act::Say {
			text: tweaks::command::clear(slot),
		})
		.await?;
	Ok(())
}

/// Says whether we are ready. Only someone playing, or queued to, can be;
/// while a game runs the ready is for the next one.
#[tauri::command]
pub async fn set_ready(app: State<'_, App>, ready: bool) -> Result<()> {
	app.client.set_ready(ready).await?;
	Ok(())
}

/// Picks a faction: 0 Armada, 1 Cortex, 2 Random, 3 Legion.
#[tauri::command]
pub async fn set_side(app: State<'_, App>, side: u8) -> Result<()> {
	app.client.set_side(side).await?;
	Ok(())
}

/// Every replay in any BAR data directory, newest first. Each one's header is
/// read for its length, which is disk work for hundreds of files.
#[tauri::command]
pub async fn list_replays(app: State<'_, App>) -> Result<Vec<ReplayView>> {
	// A modded game records into the mods directory; its replay is listed
	// with the rest, and played confined by where it is.
	let library = content::Library::new(with_mods_demos(data_dirs(&app)?));
	disk_work(move || {
		library
			.replays()
			.into_iter()
			.map(ReplayView::from)
			.collect()
	})
	.await
}

/// `dirs` with the mods write directory among the read directories, for
/// listing replays only: never for a launch.
pub(crate) fn with_mods_demos(mut dirs: content::DataDirs) -> content::DataDirs {
	dirs.read
		.push(lobby_runtime::mods::layout(&dirs.write).write);
	dirs
}

/// Plays a replay. The engine takes a demo file where it would take a
/// `spring://` URL, so this is the launch path with a different target.
///
/// An old replay's engine is fetched first, the way BAR's debug launcher
/// does: the runtime fetches the game and map with pr-downloader, which ships
/// inside an engine.
#[tauri::command]
pub async fn play_replay(app: State<'_, App>, window: tauri::Window, path: String) -> Result<()> {
	let dirs = data_dirs(&app)?;
	let replay = listed_replay(&dirs, &path)?;
	if let Some(version) = content::replays::engine_of(&replay) {
		crate::engine::get(&app, &window, &version).await?;
	}
	app.client.play_replay(dirs, path).await?;
	Ok(())
}

/// Plays a replay somebody else played, by its BAR replay id: fetched from
/// BAR's archive into this machine's `demos/` first, unless it is already
/// there, then played the way the Replays page plays one.
///
/// The id is checked before it is asked about, and the file before it is
/// played (`content::remote_replay`).
#[tauri::command]
pub async fn play_remote_replay(
	app: State<'_, App>,
	window: tauri::Window,
	game_id: String,
) -> Result<()> {
	let path = fetch_remote_replay(&app, &game_id).await?;
	play_replay(app, window, path.to_string_lossy().into_owned()).await
}

/// Somebody else's replay, by its BAR replay id, in this machine's `demos/`:
/// fetched from BAR's archive unless it is already there.
pub(crate) async fn fetch_remote_replay(app: &App, game_id: &str) -> Result<PathBuf> {
	let id = content::remote_replay::ReplayId::parse(game_id)
		.map_err(|err| ApiError::new("input", err.to_string()))?;
	let dirs = data_dirs(app)?;
	content::remote_replay::fetch(&app.http, &content::remote_replay::BAR, &id, &dirs.write)
		.await
		.map_err(|err| {
			tracing::warn!(error = %err, "replay: not fetched");
			ApiError::new("replay", err.to_string())
		})
}

/// `path`, if it is a replay in a directory the Replays page lists: a path
/// from the front end is not a reason to read or hand the engine anything
/// else on the disk.
pub(crate) fn listed_replay(dirs: &content::DataDirs, path: &str) -> Result<PathBuf> {
	let replay = PathBuf::from(path);
	let listed = with_mods_demos(dirs.clone())
		.all()
		.any(|dir| replay.parent() == Some(dir.join("demos").as_path()));
	if !listed || !replay.is_file() {
		return Err(ApiError::new(
			"input",
			"not a replay in the demos directory",
		));
	}
	Ok(replay)
}

/// Fetches whatever the current room needs and this machine does not have.
/// Progress arrives as `Download` deltas.
#[tauri::command]
pub async fn download_missing(app: State<'_, App>) -> Result<()> {
	app.client.download_missing().await?;
	Ok(())
}

/// Looks at what is installed again, for an engine that arrived from outside
/// this app.
///
/// Not the same as [`download_missing`], which fetches with pr-downloader out
/// of the named engine and so can do nothing at all when the engine is what is
/// missing. The answer is cached against the room's engine, game and map
/// because it comes of scanning the rapid index, which is far too slow to
/// repeat per click; a bundle dropped into the engine folder by hand changes
/// none of those three names, so nothing invalidates the cache and only being
/// asked finds it.
#[tauri::command]
pub async fn recheck_content(app: State<'_, App>) -> Result<()> {
	app.client.recheck_content().await?;
	Ok(())
}

/// BAR's map index: each map's picture and its spring name.
#[tauri::command]
pub async fn map_index(app: State<'_, App>) -> Result<content::map_index::MapIndex> {
	Ok(app.map_index().await)
}

/// BAR's news, and how much of it has turned up since it was last looked at.
///
/// Both in one answer so the count on the tab and the page behind it cannot
/// disagree about what the feed held.
#[tauri::command]
pub async fn news(app: State<'_, App>) -> Result<news::NewsFeed> {
	let items = app.news().await;
	let unread = app.news_read.unread(news::SOURCE, &items);
	Ok(news::NewsFeed { items, unread })
}

/// Remembers what the list showed, which is what clears the count.
#[tauri::command]
pub async fn mark_news_read(app: State<'_, App>) -> Result<()> {
	app.news_read.mark_read(news::SOURCE, &app.news().await);
	Ok(())
}

/// Makes the pictures of `maps` at `tiles`, and whole at `whole`, ahead of
/// time, in the order given,
/// so a room joined from the list shows its map at once rather than after a
/// download and a decode. One worker, so it never takes more than a core; a
/// map with no picture to be had is left out. See `content::map_thumb`.
#[tauri::command]
pub async fn warm_map_pictures(
	app: State<'_, App>,
	maps: Vec<String>,
	tiles: Vec<content::map_thumb::Tile>,
	whole: Vec<content::map_thumb::Tile>,
) -> Result<()> {
	let index = app.map_index().await;
	let library = data_dirs_of(&app).map(content::Library::new);
	let mut seen = std::collections::HashSet::new();
	let jobs = maps
		.iter()
		.filter_map(|name| {
			index
				.pictures_of(name, || library.as_ref()?.map_source(name))
				.next()
		})
		.filter(|picture| seen.insert(picture.clone()))
		.map(|picture| content::map_thumb::Job {
			picture,
			tiles: tiles.clone(),
			whole: whole.clone(),
		})
		.collect();
	app.thumbs.warm(jobs);
	Ok(())
}

/// Asks a room's host how long its game has been going. The answer comes back
/// as a `GameStartedAgo` delta, because SPADS replies by private message.
#[tauri::command]
pub async fn request_game_status(
	app: State<'_, App>,
	server: String,
	founder: String,
) -> Result<()> {
	app.client.request_game_status(server, founder).await?;
	Ok(())
}

/// A game's option table, and which installed version it was read from.
#[derive(Debug, Clone, Default, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GameOptions {
	/// The version `options` came out of: the one asked about, or the newest
	/// installed one that stands in for it. `None` when none here has a table
	/// that can be read.
	pub version: Option<String>,
	/// Whether the version asked about is on this machine.
	pub installed: bool,
	pub options: Vec<modoptions::ModOption>,
}

/// BAR's modoption table, read out of the installed game.
///
/// Not shipped with the app. The names and descriptions in `modoptions.lua`
/// are BAR's writing under GPL v2, and every player already has the file — so
/// this reads theirs rather than redistributing a copy, which is what
/// bar-lobby and Chobby both do. It also means the table always matches the
/// game version the room is actually running.
///
/// While that version cannot be read, the newest installed one that can stands
/// in for it, and the answer names it. With none, the room shows what it holds
/// by key.
#[tauri::command]
pub async fn game_modoptions(app: State<'_, App>, game: String) -> Result<GameOptions> {
	let Some(dirs) = data_dirs_of(&app) else {
		return Ok(GameOptions::default());
	};
	let cache = app.game_files.clone();
	disk_work(move || {
		let library = content::Library::new(dirs);
		let read = library.read_nearest(&game, |version| {
			let bytes = cache.game_file(&library, version, "modoptions.lua")?;
			modoptions::parse(&String::from_utf8_lossy(&bytes))
				.inspect_err(
					|err| tracing::warn!(version, %err, "modoptions.lua could not be read"),
				)
				.ok()
		});
		let installed = library.has_game(&game);
		let (version, options) = read.unzip();
		GameOptions {
			version,
			installed,
			options: options.unwrap_or_default(),
		}
	})
	.await
}

/// An AI a room can be given.
#[derive(Debug, Clone, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AiChoice {
	/// What `ADDBOT` names it: an engine AI's directory, or a Lua AI's `name`.
	pub name: String,
	/// Implemented by the game in Lua rather than shipped by the engine. Such
	/// an AI is a game mode -- one per room, and nothing to give a bonus to.
	pub lua: bool,
}

/// The AIs a room running `game` can be given: what the installed engines
/// ship, then what the game implements in Lua.
///
/// The engine's `AI/Skirmish/` only holds the AIs compiled against it (BARb,
/// NullAI…). BAR's Scavengers and Raptors are Lua AIs, declared by the game in
/// its `luaai.lua`; that is read out of the installed game the way
/// `game_modoptions` reads its option table, another version standing in for
/// one that cannot be read. With no version here only the engine's list is
/// offered.
#[tauri::command]
pub async fn game_ais(app: State<'_, App>, game: String) -> Result<Vec<AiChoice>> {
	let Some(dirs) = data_dirs_of(&app) else {
		return Ok(Vec::new());
	};
	let cache = app.game_files.clone();
	disk_work(move || {
		let library = content::Library::new(dirs);
		let mut choices: Vec<AiChoice> = library
			.installed_ais()
			.into_iter()
			.map(|name| AiChoice { name, lua: false })
			.collect();

		let read = library.read_nearest(&game, |version| {
			let bytes = cache.game_file(&library, version, "luaai.lua")?;
			modoptions::luaai::parse(&String::from_utf8_lossy(&bytes))
				.inspect_err(|err| tracing::warn!(version, %err, "luaai.lua could not be read"))
				.ok()
		});
		let Some((_, lua_ais)) = read else {
			return choices;
		};
		for ai in lua_ais {
			if choices.iter().all(|choice| choice.name != ai.name) {
				choices.push(AiChoice {
					name: ai.name,
					lua: true,
				});
			}
		}
		choices.sort_by_key(|choice| ai_rank(&choice.name));
		choices
	})
	.await
}

/// The order AIs are offered in: BARb, Raptors, Scavengers, then the rest as
/// found. The stable sort keeps that rest in its own order.
fn ai_rank(name: &str) -> u8 {
	let name = name.to_ascii_lowercase();
	if name.contains("barb") {
		0
	} else if name.contains("raptor") {
		1
	} else if name.contains("scav") {
		2
	} else {
		3
	}
}

/// Runs a read of the installed game off the main thread. Opening a rapid
/// package costs tens of milliseconds, and a sync command pays them on the
/// thread that paints the window.
pub(crate) async fn disk_work<T: Send + 'static>(
	work: impl FnOnce() -> T + Send + 'static,
) -> Result<T> {
	tauri::async_runtime::spawn_blocking(work)
		.await
		.map_err(|err| ApiError::new("disk", err.to_string()))
}

/// Records whether the last room was joined as a player, which is what the
/// `remember` join posture remembers. Written on its own so taking a seat does
/// not rewrite every other setting.
#[tauri::command]
pub fn remember_played(app: State<'_, App>, played: bool) -> Result<Settings> {
	Ok(app
		.settings
		.update(|current| current.play.last_was_player = played)?)
}

/// Records the faction last picked, which every seat starts on from then on,
/// in this run and the next.
#[tauri::command]
pub async fn remember_side(app: State<'_, App>, side: u8) -> Result<Settings> {
	let written = app
		.settings
		.update(|current| current.play.last_side = side)?;
	app.client.prefer_side(side).await?;
	Ok(written)
}

/// Flashes the taskbar entry of the running engine, if it has a window yet.
///
/// Answers whether it did, so the caller can fall back to flashing the lobby:
/// when a game is starting the engine may not have opened a window, and when
/// one has ended it may already be gone.
#[tauri::command]
pub async fn flash_engine(app: State<'_, App>) -> Result<bool> {
	let Some(pid) = app.client.engine_pid().await? else {
		return Ok(false);
	};
	Ok(crate::flash::flash_process(pid))
}

/// Whether the running engine's window is the one in front, where news about
/// its game is already on screen.
#[tauri::command]
pub async fn engine_in_front(app: State<'_, App>) -> Result<bool> {
	let Some(pid) = app.client.engine_pid().await? else {
		return Ok(false);
	};
	#[cfg(windows)]
	return Ok(crate::win::owns_foreground(pid));
	// Nothing to ask elsewhere, so the alert goes out as it always did.
	#[cfg(not(windows))]
	{
		let _ = pid;
		Ok(false)
	}
}

/// Whether the running engine has opened a window yet. A game that is loading
/// has none, and until it does the room has nothing to go back to.
#[tauri::command]
pub async fn engine_has_window(app: State<'_, App>) -> Result<bool> {
	let Some(pid) = app.client.engine_pid().await? else {
		return Ok(false);
	};
	#[cfg(windows)]
	return Ok(!crate::win::visible_windows_of(pid).is_empty());
	// Nothing to ask elsewhere: answering yes locks nothing, which is what the
	// room did before it asked.
	#[cfg(not(windows))]
	{
		let _ = pid;
		Ok(true)
	}
}

/// Whether the window is currently sitting over a running game.
#[tauri::command]
pub fn overlay_active(overlay: State<'_, std::sync::Arc<crate::overlay::Controller>>) -> bool {
	overlay.is_over()
}

/// Stops the running game, leaving the lobby up. Answers whether there was one.
#[tauri::command]
pub async fn stop_game(app: State<'_, App>) -> Result<bool> {
	Ok(app.client.stop_engine().await?)
}

/// Ends the game and closes modlobby, which is what a game's own Quit does.
///
/// The game's end is waited for, so one that will not end by itself is still
/// ended by the runtime.
#[tauri::command]
pub async fn quit_all(app: State<'_, App>, handle: tauri::AppHandle) -> Result<()> {
	let _ = app.client.stop_engine().await;
	let ended = async {
		while let Ok(Some(_)) = app.client.engine_pid().await {
			tokio::time::sleep(std::time::Duration::from_millis(50)).await;
		}
	};
	let limit = lobby_runtime::END_GRACE + std::time::Duration::from_secs(1);
	let _ = tokio::time::timeout(limit, ended).await;
	// The game was ended, not sent back to its menu, so nothing will ask for
	// the widget or the menu archive again. Taken out here, because the exit
	// handler would leave them for any engine it still sees.
	if let Some(held) = handle.try_state::<crate::InGameHandle>() {
		drop(held.lock().expect("in-game").take());
	}
	handle.exit(0);
	Ok(())
}

/// Closes the lobby, leaving a running game alone.
///
/// Different from [`quit_all`] on purpose: the game is its own process and
/// closing the lobby window is not a statement about it — the same bargain
/// every other lobby offers.
#[tauri::command]
pub fn shutdown(handle: tauri::AppHandle) {
	handle.exit(0);
}

/// The page has drawn its overlay dress: the window shown see-through for
/// it can become visible.
#[tauri::command]
pub fn overlay_painted(overlay: State<'_, std::sync::Arc<crate::overlay::Controller>>) {
	overlay.painted();
}

/// The same thing the hotkey does, for people who would rather click.
#[tauri::command]
pub fn overlay_toggle(overlay: State<'_, std::sync::Arc<crate::overlay::Controller>>) {
	overlay.hotkey();
}

/// Marks us away, or back.
#[tauri::command]
pub async fn set_away(app: State<'_, App>, away: bool) -> Result<()> {
	app.client.set_away(away).await?;
	Ok(())
}

/// Someone touched the window; the idle disconnect counts from here.
#[tauri::command]
pub async fn activity(app: State<'_, App>) -> Result<()> {
	app.client.activity().await?;
	Ok(())
}

/// Adds an AI to the room, with what it is told about itself. It runs on this
/// machine when the game starts.
#[tauri::command]
pub async fn add_bot(
	app: State<'_, App>,
	name: String,
	ai: String,
	team: u8,
	ally_team: u8,
	colour: u32,
	options: BTreeMap<String, String>,
) -> Result<()> {
	app.client
		.add_bot(name, ai, team, ally_team, colour, options)
		.await?;
	Ok(())
}

/// Changes one of our AIs' own options; an empty value restores its default.
#[tauri::command]
pub async fn set_bot_option(
	app: State<'_, App>,
	name: String,
	key: String,
	value: String,
) -> Result<()> {
	app.client.set_bot_option(name, key, value).await?;
	Ok(())
}

/// Moves one of our AIs, or changes its bonus, colour or faction.
///
/// Only for an AI we added: the server drops the message for anyone else's,
/// silently, so the caller asks the host in chat instead.
#[tauri::command]
pub async fn update_bot(
	app: State<'_, App>,
	name: String,
	team: u8,
	ally_team: u8,
	handicap: u8,
	colour: u32,
) -> Result<()> {
	app.client
		.update_bot(name, team, ally_team, handicap, colour)
		.await?;
	Ok(())
}

/// Removes an AI by name; whether we may is the server's call.
#[tauri::command]
pub async fn remove_bot(app: State<'_, App>, name: String) -> Result<()> {
	app.client.remove_bot(name).await?;
	Ok(())
}

/// Rings someone in the room, which is how a host says the game is waiting.
#[tauri::command]
pub async fn ring(app: State<'_, App>, user: String) -> Result<()> {
	app.client.ring(user).await?;
	Ok(())
}

/// Stops the running download. What it already wrote stays on disk, and
/// pr-downloader picks up from there when it is asked again.
#[tauri::command]
pub async fn stop_download(app: State<'_, App>) -> Result<()> {
	app.client.stop_download().await?;
	Ok(())
}

/// Stops a paste. What has not left the queue is dropped; what has is the
/// host's already.
#[tauri::command]
pub async fn cancel_paste(app: State<'_, App>) -> Result<()> {
	app.client.cancel_paste().await?;
	Ok(())
}

/// `request`, `accept`, `decline` or `remove`. The server tells the other side
/// what changed, never us, so the runtime asks for the listings afterwards.
#[tauri::command]
pub async fn friend_action(
	app: State<'_, App>,
	server: String,
	action: String,
	user: String,
) -> Result<()> {
	let action: lobby_runtime::FriendAction =
		action
			.parse()
			.map_err(|err: lobby_runtime::UnknownFriendAction| {
				ApiError::new("input", err.to_string())
			})?;
	app.client.friend_action(server, action, user).await?;
	Ok(())
}

/// `invite`, `cancel`, `accept`, `decline` or `leave`. `target` is who, for
/// the first two, and the party's id for the next two. The server tells
/// everyone in the party what changed, us among them.
#[tauri::command]
pub async fn party_action(
	app: State<'_, App>,
	server: String,
	action: String,
	target: String,
) -> Result<()> {
	let action: lobby_runtime::PartyAction =
		action
			.parse()
			.map_err(|err: lobby_runtime::UnknownPartyAction| {
				ApiError::new("input", err.to_string())
			})?;
	app.client.party_action(server, action, target).await?;
	Ok(())
}

/// Sets one modoption: `!bSet <key> <value>`, in Chobby's casing.
///
/// SPADS decides what happens next, not us. `[bSet]` is granted as
/// `battle,pv:player:stopped|100:0` (`commands_default.conf`), so a player
/// below level 100 has this auto-converted into a vote by `autoCallvote`, and
/// a spectator below 100 is refused -- but BarManager raises every boss to
/// 100, so a boss sets it seated or not. The refusal arrives as chat, which is
/// why nothing here tries to predict it; the view's `setRefusal` says why
/// ahead of time only where the refusal is certain.
#[tauri::command]
pub async fn set_option(app: State<'_, App>, key: String, value: String) -> Result<()> {
	if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
		return Err(ApiError::new("input", "a modoption key is alphanumeric"));
	}
	// Printable ASCII: SPADS takes the rest of the line as the value, and a
	// control character would break the chat line. What the value may be is
	// the host's battle preset's to say.
	if !value.chars().all(|c| c == ' ' || c.is_ascii_graphic()) {
		return Err(ApiError::new(
			"input",
			"a modoption value is printable ASCII",
		));
	}

	let command = format!("!bSet {key} {value}");
	if command.len() > spring_protocol::policy::saybattle_max_len(&command) {
		return Err(ApiError::new("tooLong", "the command is too long to send"));
	}
	app.client.set_option(key, value).await?;
	Ok(())
}

#[tauri::command]
pub async fn vote(app: State<'_, App>, choice: String) -> Result<()> {
	if !matches!(choice.as_str(), "y" | "n" | "b") {
		return Err(ApiError::new("input", "vote must be y, n or b"));
	}
	app.client.say(format!("!vote {choice}")).await?;
	Ok(())
}

/// Takes a player slot. The runtime refuses this in a public room — a slot
/// there belongs to someone else — so it only succeeds in a room we were given.
#[tauri::command]
pub async fn take_seat(app: State<'_, App>, team: u8, ally_team: u8, ready: bool) -> Result<()> {
	app.client.take_seat(team, ally_team, ready).await?;
	Ok(())
}

#[tauri::command]
pub async fn release_seat(app: State<'_, App>) -> Result<()> {
	app.client.release_seat().await?;
	Ok(())
}

/// Asks a cluster manager for a room of our own; the runtime joins it when it
/// appears. This is the sandbox where taking a seat is allowed.
#[tauri::command]
pub async fn request_private_host(app: State<'_, App>, server: String) -> Result<String> {
	Ok(app.client.request_private_host(server).await?)
}

/// Joins an empty public autohost, which makes it your room. The runtime
/// picks one by latency and by which cluster has rooms to spare, inside
/// `cluster` where one is named.
#[tauri::command]
pub async fn host_public(
	app: State<'_, App>,
	server: String,
	cluster: Option<String>,
) -> Result<u32> {
	Ok(app.client.host_public(server, cluster).await?)
}

/// The clusters on `server` with a room free to take, nearest first.
#[tauri::command]
pub async fn host_choices(
	app: State<'_, App>,
	server: String,
) -> Result<Vec<lobby_ui::HostChoice>> {
	Ok(app.client.host_choices(server).await?)
}

#[tauri::command]
pub fn get_settings(app: State<'_, App>) -> Settings {
	app.settings.get()
}

/// What was done at this start about a settings file that did not parse, if
/// anything: the front end shows it once, as a warning.
#[tauri::command]
pub fn settings_recovered(app: State<'_, App>) -> Option<String> {
	app.settings.recovered().map(str::to_owned)
}

/// Replaces the settings; the file keeps the user's comments and layout.
/// What the runtime, the overlay and the in-game files go by is told to them
/// here: the file watcher, which tells them of an edit made in the file, skips
/// our own write.
#[tauri::command]
pub async fn update_settings(
	app: State<'_, App>,
	handle: tauri::AppHandle,
	settings: Settings,
) -> Result<Settings> {
	let written = app.settings.update(|current| *current = settings)?;
	crate::push_settings(&handle, &written).await;
	Ok(written)
}

/// What the Mods tab's consent card asks to be allowed: a repository, at
/// the commit the lobby loads it at.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrustAsk {
	pub repo: String,
	pub commit: String,
}

/// `trusted` with `asks` allowed, `sandboxed` as the card said. A listed
/// repository is asked about as its entries say: one allowed whole covers
/// the ask already; one allowed a commit at a time, or known only by commits
/// of it, gains this commit. A repository not listed yet starts as
/// `new_per_commit` says, and allowed whole it keeps the commit it was
/// allowed at. An ask an entry already covers adds nothing, except that an
/// ask with the player's own rights opens the entry covering it: the newer
/// word.
pub fn merged(
	trusted: &[settings::model::Trusted],
	asks: &[TrustAsk],
	new_per_commit: bool,
	sandboxed: bool,
	now: &str,
) -> Vec<settings::model::Trusted> {
	let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
	let mut kept = trusted.to_vec();
	for ask in asks {
		let listed = kept.iter().any(|entry| same(&entry.repo, &ask.repo));
		let covering = kept.iter_mut().find(|entry| {
			same(&entry.repo, &ask.repo)
				&& match &entry.commit {
					None => !entry.per_commit,
					Some(held) => same(held, &ask.commit),
				}
		});
		if let Some(entry) = covering {
			entry.sandboxed &= sandboxed;
			continue;
		}
		let per_commit = listed || new_per_commit;
		kept.push(settings::model::Trusted {
			repo: ask.repo.clone(),
			commit: per_commit.then(|| ask.commit.clone()),
			per_commit: false,
			allowed_at: (!per_commit).then(|| ask.commit.clone()),
			sandboxed,
			since: now.to_owned(),
		});
	}
	kept
}

/// Allows what the Mods tab's consent card asked for -- sandboxed, or with
/// the player's own rights where no sandbox holds a modded game -- and tells
/// the runtime, which then fetches, greets and launches as the standings
/// allow.
#[tauri::command]
pub async fn trust_mods(
	app: State<'_, App>,
	handle: tauri::AppHandle,
	asks: Vec<TrustAsk>,
	sandboxed: bool,
) -> Result<Settings> {
	// Held to what a host may announce: a list entry is never wider.
	if let Some(ask) = asks.iter().find(|ask| {
		lobby_runtime::GitPin::parse(&format!("github:{}@{}", ask.repo, ask.commit)).is_none()
	}) {
		return Err(ApiError::new(
			"input",
			format!("not a repository and commit: {}@{}", ask.repo, ask.commit),
		));
	}
	let now = lobby_runtime::player_files::rfc3339(std::time::SystemTime::now());
	let written = app.settings.update(|current| {
		current.mods.trusted = merged(
			&current.mods.trusted,
			&asks,
			current.mods.new_per_commit,
			sandboxed,
			&now,
		);
	})?;
	crate::push_settings(&handle, &written).await;
	Ok(written)
}

/// Runs a game other than BAR outside the sandbox from now on, with the
/// player's own rights: what the notice offers when the sandbox refused it,
/// and Settings › Mods lists.
#[tauri::command]
pub async fn run_game_outside_sandbox(
	app: State<'_, App>,
	handle: tauri::AppHandle,
	label: String,
) -> Result<Settings> {
	let (game, label) = lobby_runtime::games::game_key(Some(label.clone()), &label);
	let since = lobby_runtime::player_files::rfc3339(std::time::SystemTime::now());
	let written = app.settings.update(|current| {
		let games = &mut current.mods.open_games;
		games.retain(|held| held.game != game);
		games.push(settings::model::OpenGame { game, label, since });
	})?;
	crate::push_settings(&handle, &written).await;
	Ok(written)
}

/// Allows mods in one lobby only, for as long as it lasts: those loaded by
/// name alone, and commits GitHub could not put on a branch. Sandboxed, or
/// with the player's own rights where no sandbox holds a modded game.
#[tauri::command]
pub async fn allow_mods_once(
	app: State<'_, App>,
	room: u32,
	keys: Vec<String>,
	sandboxed: bool,
) -> Result<()> {
	Ok(app.client.allow_mods_once(room, keys, sandboxed).await?)
}

/// Why this machine cannot sandbox a modded game, for the consent card to
/// say; `None` where it can.
#[tauri::command]
pub async fn sandbox_unavailable(app: State<'_, App>) -> Result<Option<String>> {
	Ok(app.sandbox.unavailable())
}

/// Every set of mods a modded game left settings for, with what changed
/// against what its launch gave it.
#[tauri::command]
pub async fn mod_settings(app: State<'_, App>) -> Result<Vec<lobby_ui::ModSetView>> {
	Ok(app.client.mod_settings().await?)
}

/// Folds a set's changes of `kinds` into the player's own settings; the
/// sets as they stand after.
#[tauri::command]
pub async fn fold_in_mod_settings(
	app: State<'_, App>,
	id: String,
	kinds: lobby_ui::FoldKinds,
) -> Result<Vec<lobby_ui::ModSetView>> {
	Ok(app.client.fold_in_mod_settings(id, kinds).await?)
}

/// Puts a set's settings back to what its last launch was given; the sets
/// as they stand after.
#[tauri::command]
pub async fn discard_mod_settings(
	app: State<'_, App>,
	id: String,
) -> Result<Vec<lobby_ui::ModSetView>> {
	Ok(app.client.discard_mod_settings(id).await?)
}

/// Records which channels to rejoin next time. Written on its own rather than
/// through the whole settings object, so a join never races a setting the user
/// is editing in the file at the same moment.
#[tauri::command]
pub fn remember_channels(
	app: State<'_, App>,
	server: String,
	channels: Vec<String>,
) -> Result<Settings> {
	Ok(app.settings.update(|current| {
		if let Some(entry) = current
			.servers
			.iter_mut()
			.find(|entry| server_id(&entry.host) == server)
		{
			entry.channels = channels;
		}
	})?)
}

#[tauri::command]
pub fn has_password(app: State<'_, App>, server: String, username: String) -> Result<bool> {
	Ok(credentials::password(&*app.credentials, &server, &username)?.is_some())
}

/// The usernames with a password kept for `server`, for a login form with
/// no name to start from.
#[tauri::command]
pub fn kept_usernames(app: State<'_, App>, server: String) -> Result<Vec<String>> {
	Ok(credentials::usernames(&*app.credentials, &server)?)
}

#[tauri::command]
pub fn clear_password(app: State<'_, App>, server: String, username: String) -> Result<()> {
	Ok(credentials::forget(&*app.credentials, &server, &username)?)
}

/// The webview's console, written into the same file as everything else so a
/// UI error and the protocol traffic around it sit on one timeline.
#[tauri::command]
pub fn log_message(level: String, message: String) {
	match level.as_str() {
		"error" => tracing::error!(target: "webview", "{message}"),
		"warn" => tracing::warn!(target: "webview", "{message}"),
		"debug" => tracing::debug!(target: "webview", "{message}"),
		_ => tracing::info!(target: "webview", "{message}"),
	}
}

#[tauri::command]
pub fn open_log_dir(app: State<'_, App>) -> Result<()> {
	open(app.settings.dir().join("logs"))
}

#[tauri::command]
pub fn open_settings_file(app: State<'_, App>) -> Result<()> {
	open(app.settings.path())
}

#[tauri::command]
pub fn open_data_dir(app: State<'_, App>) -> Result<()> {
	let dirs = data_dirs(&app)?;
	// Opening a directory that is not there yet opens nothing; make it.
	std::fs::create_dir_all(&dirs.write)
		.map_err(|err| ApiError::new("io", format!("making the data directory: {err}")))?;
	open(dirs.write)
}

/// The folder maps are installed in, for a map that arrives by hand: one
/// published nowhere pr-downloader can reach it, which is every map outside
/// BAR's own pool.
///
/// Made if it is not there, as [`open_data_dir`] makes its own: a button that
/// names a folder and then opens nothing is worse than no button.
#[tauri::command]
pub fn open_maps_dir(app: State<'_, App>) -> Result<()> {
	let maps = data_dirs(&app)?.write.join("maps");
	std::fs::create_dir_all(&maps)
		.map_err(|err| ApiError::new("io", format!("making the maps directory: {err}")))?;
	open(maps)
}

/// The folder a game added by hand goes in, an archive or a checkout of its
/// repository. Rapid's downloads are kept elsewhere, as pieces of files.
#[tauri::command]
pub fn open_games_dir(app: State<'_, App>) -> Result<()> {
	let games = data_dirs(&app)?.write.join("games");
	std::fs::create_dir_all(&games)
		.map_err(|err| ApiError::new("io", format!("making the games directory: {err}")))?;
	open(games)
}

/// The folder a game played from here records its replay in. The list also
/// reads other installs' `demos`, but this is where the new ones land.
#[tauri::command]
pub fn open_replays_dir(app: State<'_, App>) -> Result<()> {
	let demos = data_dirs(&app)?.write.join("demos");
	std::fs::create_dir_all(&demos)
		.map_err(|err| ApiError::new("io", format!("making the replays directory: {err}")))?;
	open(demos)
}

/// The folder captured game settings are kept in, or one set's folder in
/// it. The id comes from the webview, so it must be what
/// `ModSet::id` makes -- sixteen lowercase hex digits -- and name a folder
/// that is there: never a path of the webview's choosing.
fn mod_settings_dir(root: &Path, id: Option<&str>) -> Option<PathBuf> {
	let Some(id) = id else {
		return Some(root.to_path_buf());
	};
	let well_formed = id.len() == 16
		&& id
			.bytes()
			.all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
	let dir = root.join(id);
	(well_formed && dir.is_dir()).then_some(dir)
}

/// Where modlobby keeps what each sandboxed game left of the player's
/// settings, for a player who repairs or merges those files by hand.
#[tauri::command]
pub fn open_mod_settings_dir(app: State<'_, App>, id: Option<String>) -> Result<()> {
	let root = lobby_runtime::mods::layout(&data_dirs(&app)?.write).settings;
	std::fs::create_dir_all(&root)
		.map_err(|err| ApiError::new("io", format!("making the settings folder: {err}")))?;
	let dir = mod_settings_dir(&root, id.as_deref())
		.ok_or_else(|| ApiError::new("input", "not a set of mods"))?;
	open(dir)
}

/// One data directory's widgets folder; BAR loads every one of them.
///
/// Only a directory the engine is given: the path comes from the webview, and
/// that is no reason to open whatever it names. Ours is made if it is not there
/// yet; another lobby's install is never written to.
#[tauri::command]
pub fn open_widgets_dir(app: State<'_, App>, dir: String) -> Result<()> {
	let dirs = data_dirs(&app)?;
	let dir = PathBuf::from(dir);
	if !dirs.all().any(|known| known == dir) {
		return Err(ApiError::new("input", "not one of the data directories"));
	}
	let widgets = dir.join(widgets::manage::WIDGETS_DIR);
	if dir == dirs.write {
		std::fs::create_dir_all(&widgets)
			.map_err(|err| ApiError::new("io", format!("making the widgets directory: {err}")))?;
	}
	open(widgets)
}

/// The player's files — engine settings, hotkeys, widget state — as the
/// Settings page shows them: where they can be copied from, and the copies
/// taken before each launch.
#[derive(Debug, Clone, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayerFilesView {
	/// The data directory the engine writes, where the files live.
	pub write: String,
	/// Other installs on this machine whose settings are worth copying.
	pub sources: Vec<String>,
	/// Snapshot directories, newest first; each is named for when it was
	/// taken, in UTC.
	pub snapshots: Vec<String>,
}

fn shown(paths: Vec<PathBuf>) -> Vec<String> {
	paths
		.into_iter()
		.map(|path| path.to_string_lossy().into_owned())
		.collect()
}

#[tauri::command]
pub async fn player_files(app: State<'_, App>) -> Result<PlayerFilesView> {
	let dirs = data_dirs(&app)?;
	disk_work(move || PlayerFilesView {
		write: dirs.write.to_string_lossy().into_owned(),
		sources: shown(player_files::sources(&dirs)),
		snapshots: shown(player_files::snapshots(&dirs.write)),
	})
	.await
}

/// Copies another install's player files over ours, or puts a snapshot back,
/// after snapshotting what is there now. `from` must be one of the places
/// [`player_files`] offers. Refused while a game runs, since the engine
/// rewrites these files as it exits. How many files were copied.
#[tauri::command]
pub async fn import_player_files(app: State<'_, App>, from: String) -> Result<u32> {
	let dirs = data_dirs(&app)?;
	if app.client.engine_pid().await?.is_some() {
		return Err(ApiError::new(
			"engine",
			"wait for the game to end; it writes these files as it exits",
		));
	}
	let from = PathBuf::from(from);
	disk_work(move || {
		let offered = player_files::sources(&dirs)
			.into_iter()
			.chain(player_files::snapshots(&dirs.write))
			.any(|dir| dir == from);
		if !offered {
			return Err(ApiError::new(
				"input",
				"not an install or a snapshot the settings can be copied from",
			));
		}
		player_files::import(&dirs.write, &from, SystemTime::now())
			.map(|count| count as u32)
			.map_err(|err| ApiError::new("io", format!("copying the player's files: {err}")))
	})
	.await?
}

/// A commit on GitHub, as the Mods pane asks after one.
#[derive(Debug, Clone, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CommitView {
	pub sha: String,
	/// When it was committed, as GitHub says.
	pub date: Option<String>,
}

/// The newest commit of `repo`'s `branch`, the default branch when `None`:
/// what updating a mod from GitHub would move it to, asked before the room
/// is, so an update that changes nothing is never put to a vote.
#[tauri::command]
pub async fn newest_commit(
	app: State<'_, App>,
	repo: String,
	branch: Option<String>,
) -> Result<CommitView> {
	let plain = |part: &str| {
		!part.is_empty()
			&& part
				.bytes()
				.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
	};
	let whole = repo
		.split_once('/')
		.is_some_and(|(owner, name)| plain(owner) && plain(name));
	if !whole {
		return Err(ApiError::new(
			"input",
			format!("{repo:?} is not owner/repo"),
		));
	}
	let cache = app
		.settings
		.dir()
		.join("cache")
		.join(content::api::CACHE_DIR);
	let api = content::api::Api::github(Some(cache));
	let reference = branch.as_deref().unwrap_or("HEAD");
	let commit = content::git::commit_of(&app.http, &api, &repo, reference)
		.await
		.map_err(|err| ApiError::new("network", err))?;
	Ok(CommitView {
		date: commit.date().map(str::to_owned),
		sha: commit.sha,
	})
}

/// Opens a link from chat in the system browser.
///
/// Only `http` and `https`: chat is text other people wrote, and handing an
/// arbitrary scheme to the shell would let anyone in a channel decide what
/// this machine opens.
#[tauri::command]
pub fn open_url(url: String) -> Result<()> {
	let allowed = url.starts_with("https://") || url.starts_with("http://");
	// Quotes and control characters have no business in a URL and are how a
	// crafted line would try to break out of whatever opens it.
	let suspicious = url.chars().any(char::is_control) || url.contains('"') || url.contains("'");
	if !allowed || suspicious {
		return Err(ApiError::new("input", "only http and https links open"));
	}
	tauri_plugin_opener::open_url(url, None::<&str>)
		.map_err(|err| ApiError::new("opener", err.to_string()))
}

/// The stack a thread doing Lua work gets.
///
/// StyLua and full_moon walk a tweak's tables recursively, and the first time
/// twenty slots were decoded on joining a room, a fourteen kilobyte
/// `tweakunits` table went past the main thread's megabyte in a debug build.
/// A thread of our own, sized for the deepest table anyone publishes, costs
/// one spawn per call -- and the calls are debounced.
const LUA_STACK: usize = 64 << 20;

/// Runs Lua work off the main thread, on a stack with room to recurse.
async fn lua_work<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T> {
	tauri::async_runtime::spawn_blocking(move || {
		std::thread::Builder::new()
			.stack_size(LUA_STACK)
			.spawn(work)
			.map_err(|err| ApiError::new("lua", err.to_string()))?
			.join()
			.map_err(|_| ApiError::new("lua", "the Lua worker panicked"))
	})
	.await
	.map_err(|err| ApiError::new("lua", err.to_string()))?
}

/// Decodes a stored slot value for display: the text, formatted, name, summary.
#[tauri::command]
pub async fn tweak_decode(app: State<'_, App>, blob: String, kind: Kind) -> Result<TweakView> {
	let config = stylua(&app);
	Ok(lua_work(move || tweaks::decode(&blob, kind, &config)).await??)
}

/// Formats a payload for the editor's Format action: Lua with the user's
/// `stylua.toml`, the start-box override as JSON.
#[tauri::command]
pub async fn tweak_format(app: State<'_, App>, lua: String, kind: Kind) -> Result<String> {
	let config = stylua(&app);
	Ok(lua_work(move || tweaks::format(&lua, kind, &config)).await??)
}

/// Encodes and measures — the gauge the editor shows. Sends nothing. The Lua
/// goes as written unless `minify` asks otherwise.
#[tauri::command]
pub async fn tweak_prepare(
	lua: String,
	slot: Slot,
	direct: bool,
	minify: bool,
) -> Result<Prepared> {
	Ok(lua_work(move || tweaks::prepare(&lua, slot, direct, minify)).await??)
}

/// Prepares again here rather than trusting the webview, refuses anything the
/// server would truncate, then says it in the room.
#[tauri::command]
pub async fn tweak_send(
	app: State<'_, App>,
	lua: String,
	slot: Slot,
	direct: bool,
	minify: bool,
) -> Result<Prepared> {
	let prepared = tweaks::prepare(&lua, slot, direct, minify)?;
	if !prepared.gauge.fits {
		return Err(ApiError::new(
			"tooLong",
			format!(
				"the command is {} characters; the server keeps {}",
				prepared.gauge.command, prepared.gauge.cap
			),
		));
	}
	app.client.say(prepared.command.clone()).await?;
	Ok(prepared)
}

/// Clears a slot the way Chobby does, with the literal `0`.
#[tauri::command]
pub async fn tweak_clear(app: State<'_, App>, slot: Slot) -> Result<()> {
	app.client.say(tweaks::command::clear(slot)).await?;
	Ok(())
}

/// Both sides formatted, then diffed — what a vote would change.
#[tauri::command]
pub async fn tweak_diff(
	app: State<'_, App>,
	kind: Kind,
	current: String,
	proposed: String,
) -> Result<DiffView> {
	let config = stylua(&app);
	lua_work(move || {
		let side = |blob: &str| {
			if blob.is_empty() {
				return String::new();
			}
			tweaks::decode(blob, kind, &config)
				.map_or_else(|_| blob.to_owned(), |view| view.formatted)
		};
		tweaks::diff::diff(&side(&current), &side(&proposed))
	})
	.await
}

/// The units a game has, for completing and checking `tweakunits` keys;
/// another installed version's while this one is missing.
#[tauri::command]
pub async fn game_unit_names(app: State<'_, App>, game: String) -> Result<Vec<String>> {
	let Some(dirs) = data_dirs_of(&app) else {
		return Ok(Vec::new());
	};
	disk_work(move || {
		let library = content::Library::new(dirs);
		let read = library.read_nearest(&game, |version| {
			Some(library.game_files(version, "units/")).filter(|files| !files.is_empty())
		});
		let (_, files) = read.unwrap_or_default();
		tweaks::assist::unit_names(&files)
	})
	.await
}

/// The engine's weapon tags, dumped by the installed engine once and kept.
///
/// `spring --list-def-tags` starts the engine far enough to register every
/// tag and prints them as JSON. It takes a second or two, so the dump is
/// cached beside the settings, one file per engine version.
#[tauri::command]
pub async fn engine_def_tags(app: State<'_, App>, version: String) -> Result<tweaks::DefTags> {
	let cache = app
		.settings
		.dir()
		.join("cache")
		.join(format!("deftags-{}.json", safe_name(&version)));
	let json = match std::fs::read_to_string(&cache) {
		Ok(text) => text,
		Err(_) => {
			let dirs = data_dirs_of(&app).ok_or_else(|| {
				ApiError::new("deftags", "no data directory to find an engine in")
			})?;
			let engine = content::Library::new(dirs)
				.find_engine(&version)
				.ok_or_else(|| {
					ApiError::new("deftags", format!("engine {version} is not installed"))
				})?;
			let text = tauri::async_runtime::spawn_blocking(move || dump_def_tags(&engine.bin))
				.await
				.map_err(|err| ApiError::new("deftags", err.to_string()))??;
			if let Some(parent) = cache.parent() {
				// The cache is a convenience; failing to keep it costs a rerun.
				let _ = std::fs::create_dir_all(parent);
			}
			let _ = std::fs::write(&cache, &text);
			text
		}
	};
	tweaks::assist::parse_def_tags(&json).map_err(|err| ApiError::new("deftags", err.to_string()))
}

fn dump_def_tags(engine_dir: &std::path::Path) -> Result<String> {
	let mut command = std::process::Command::new(engine_dir.join(recoil::ENGINE_BINARY));
	command.current_dir(engine_dir).arg("--list-def-tags");
	#[cfg(windows)]
	{
		use std::os::windows::process::CommandExt;
		const CREATE_NO_WINDOW: u32 = 0x0800_0000;
		command.creation_flags(CREATE_NO_WINDOW);
	}
	let output = command
		.output()
		.map_err(|err| ApiError::new("deftags", format!("running the engine: {err}")))?;
	if !output.status.success() {
		return Err(ApiError::new(
			"deftags",
			format!("the engine exited with {}", output.status),
		));
	}
	Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// A version string as one file name segment.
fn safe_name(text: &str) -> String {
	text.chars()
		.map(|c| {
			if c.is_alphanumeric() || "-_.".contains(c) {
				c
			} else {
				'_'
			}
		})
		.collect()
}

/// The data directories, for the commands where having none is an empty
/// answer rather than an error.
pub(crate) fn data_dirs_of(app: &App) -> Option<content::DataDirs> {
	launch::data_dirs(app.settings.get().paths.data_dir)
}

/// Where the Lua stops making sense, and what it names: markers and an outline.
#[tauri::command]
pub async fn tweak_check(lua: String, kind: Kind) -> Result<tweaks::Check> {
	lua_work(move || tweaks::check(&lua, kind)).await
}

/// Two payloads of one kind, formatted alike and diffed -- what the editor compares.
#[tauri::command]
pub async fn tweak_diff_text(
	app: State<'_, App>,
	kind: Kind,
	left: String,
	right: String,
) -> Result<DiffView> {
	let config = stylua(&app);
	lua_work(move || {
		let side =
			|text: &str| tweaks::format(text, kind, &config).unwrap_or_else(|_| text.to_owned());
		tweaks::diff::diff(&side(&left), &side(&right))
	})
	.await
}

/// What a draft is kept as: a tweak's Lua, or the start boxes' JSON.
const DRAFT_EXTENSIONS: [&str; 2] = ["lua", "json"];

/// The drafts on disk, as file names: `walls.lua`, `arena.json`.
#[tauri::command]
pub fn list_drafts(app: State<'_, App>) -> Result<Vec<String>> {
	let dir = drafts_dir(&app);
	let Ok(entries) = std::fs::read_dir(&dir) else {
		return Ok(Vec::new());
	};
	let mut files: Vec<String> = entries
		.filter_map(std::result::Result::ok)
		.filter_map(|entry| entry.file_name().into_string().ok())
		.filter(|file| draft_file(file).as_deref() == Some(file.as_str()))
		.collect();
	files.sort();
	Ok(files)
}

#[tauri::command]
pub fn read_draft(app: State<'_, App>, file: String) -> Result<String> {
	let path = draft_path(&app, &file)?;
	std::fs::read_to_string(&path).map_err(|err| ApiError::new("draft", err.to_string()))
}

/// Drafts are plain files beside the settings, so they can be edited, backed
/// up and version-controlled like anything else.
///
/// An existing file is overwritten only on `replace`: the webview numbers a
/// new draft past the names it knows, and one written beside it meanwhile is
/// refused rather than lost.
#[tauri::command]
pub fn save_draft(app: State<'_, App>, file: String, text: String, replace: bool) -> Result<()> {
	let path = draft_path(&app, &file)?;
	if let Some(parent) = path.parent() {
		std::fs::create_dir_all(parent).map_err(|err| ApiError::new("draft", err.to_string()))?;
	}
	let written = if replace {
		std::fs::write(&path, text)
	} else {
		std::fs::File::create_new(&path).and_then(|mut out| out.write_all(text.as_bytes()))
	};
	written.map_err(|err| match err.kind() {
		std::io::ErrorKind::AlreadyExists => {
			ApiError::new("input", format!("a draft \"{file}\" already exists"))
		}
		_ => ApiError::new("draft", err.to_string()),
	})
}

#[tauri::command]
pub fn delete_draft(app: State<'_, App>, file: String) -> Result<()> {
	let path = draft_path(&app, &file)?;
	match std::fs::remove_file(&path) {
		Ok(()) => Ok(()),
		Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
		Err(err) => Err(ApiError::new("draft", err.to_string())),
	}
}

fn stylua(app: &App) -> tweaks::Config {
	let path = app.settings.get().tweaks.stylua_config;
	tweaks::lua::load_config(path.as_deref()).unwrap_or_else(|_| tweaks::lua::default_config())
}

fn drafts_dir(app: &App) -> PathBuf {
	app.settings.dir().join("drafts")
}

/// A draft file as it may be written: one path segment, a draft's extension,
/// and a name of letters, digits, `-_ ()` and spaces, anything else made `_`.
/// `None` when there is no name or no draft's extension. The name comes from
/// the webview; `fileSafe` in `lib/tweakspace.ts` mirrors its rule.
fn draft_file(file: &str) -> Option<String> {
	let (name, extension) = file.rsplit_once('.')?;
	if !DRAFT_EXTENSIONS.contains(&extension) {
		return None;
	}
	let safe: String = name
		.chars()
		.map(|c| {
			if c.is_alphanumeric() || "-_ ()".contains(c) {
				c
			} else {
				'_'
			}
		})
		.collect();
	let safe = safe.trim();
	(!safe.is_empty()).then(|| format!("{safe}.{extension}"))
}

fn draft_path(app: &App, file: &str) -> Result<PathBuf> {
	let safe = draft_file(file)
		.ok_or_else(|| ApiError::new("input", "a draft needs a name and a .lua or .json file"))?;
	Ok(drafts_dir(app).join(safe))
}

/// Where BAR content is: the directory we write, chosen or our own, and every
/// other lobby's install to read. Fails only on a machine with no home
/// directory, which is the one case a setting can fix.
pub(crate) fn data_dirs(app: &App) -> Result<content::DataDirs> {
	launch::data_dirs(app.settings.get().paths.data_dir).ok_or_else(|| {
		ApiError::new(
			"input",
			"no home directory to keep BAR content under; set paths.dataDir",
		)
	})
}

pub(crate) fn open(path: PathBuf) -> Result<()> {
	tauri_plugin_opener::open_path(path, None::<&str>)
		.map_err(|err| ApiError::new("opener", err.to_string()))
}

/// A replay as the front end lists it.
#[derive(Debug, Clone, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReplayView {
	pub path: String,
	pub played_at: String,
	pub map: String,
	pub engine: String,
	#[ts(type = "number")]
	pub bytes: u64,
	/// Seconds of game time, which stops for pauses and counts the whole game
	/// even for someone who joined late. `null` for a game left before it ended.
	pub game_seconds: Option<u32>,
	/// Seconds on the clock, from the game starting to it ending.
	pub wall_seconds: Option<u32>,
}

impl From<content::replays::Replay> for ReplayView {
	fn from(replay: content::replays::Replay) -> Self {
		Self {
			path: replay.path.to_string_lossy().into_owned(),
			played_at: replay.played_at,
			map: replay.map,
			engine: replay.engine,
			bytes: replay.bytes,
			game_seconds: replay.length.map(|length| length.game),
			wall_seconds: replay.length.map(|length| length.wall),
		}
	}
}

/// What a skirmish can be built from on this machine.
#[derive(Debug, Clone, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SkirmishOptions {
	pub games: Vec<String>,
	pub dev_games: Vec<content::DevGame>,
	/// Archive file names, lowercased and underscored.
	pub maps: Vec<String>,
	pub engines: Vec<String>,
	pub ais: Vec<String>,
}

#[cfg(test)]
mod tests {
	#[test]
	fn mod_settings_dir_takes_only_an_existing_id() {
		use super::mod_settings_dir;
		let dir = tempfile::tempdir().unwrap();
		let root = dir.path();
		let id = "0123456789abcdef";
		std::fs::create_dir(root.join(id)).unwrap();
		assert_eq!(mod_settings_dir(root, Some(id)), Some(root.join(id)));
		assert_eq!(mod_settings_dir(root, None), Some(root.to_path_buf()));
		for crafted in [
			"..\\x",
			"C:\\Windows",
			"0123456789abcde",
			"0123456789abcdef0",
			"0123456789ABCDEF",
			"fedcba9876543210",
		] {
			assert_eq!(mod_settings_dir(root, Some(crafted)), None, "{crafted}");
		}
	}

	#[test]
	fn a_login_that_never_left_is_not_counted_against_the_server() {
		use super::{ClientError, reached_the_server};
		assert!(!reached_the_server(&Err(ClientError::NoCredentials)));
		assert!(!reached_the_server(&Err(ClientError::AlreadyConnected)));
		assert!(reached_the_server(&Ok(())));
		assert!(reached_the_server(&Err(ClientError::LoginDenied(
			"wrong password".into()
		))));
	}

	#[test]
	fn a_refused_account_has_a_code_of_its_own() {
		use super::{ApiError, ClientError};
		let denied = ApiError::from(ClientError::LoginDenied("Invalid password".into()));
		assert_eq!(
			(denied.code, denied.message.as_str()),
			("loginDenied", "Invalid password")
		);
	}

	use super::ai_rank;

	#[test]
	fn bar_s_own_ais_come_first_and_the_rest_keep_their_order() {
		let mut names = vec!["NullAI", "ScavengersAI", "CircuitAI", "RaptorsAI", "BARb"];
		names.sort_by_key(|name| ai_rank(name));
		assert_eq!(
			names,
			["BARb", "RaptorsAI", "ScavengersAI", "NullAI", "CircuitAI"]
		);
	}

	use super::draft_file;

	#[test]
	fn a_draft_file_is_one_safe_segment_of_lua_or_json() {
		assert_eq!(
			draft_file("walls (2).lua").as_deref(),
			Some("walls (2).lua")
		);
		assert_eq!(
			draft_file(" T3: v1.2.json").as_deref(),
			Some("T3_ v1_2.json")
		);
		assert_eq!(draft_file("../../x.lua").as_deref(), Some("______x.lua"));
		assert_eq!(draft_file("walls.txt"), None);
		assert_eq!(draft_file("walls"), None);
		assert_eq!(draft_file(" .lua"), None);
	}

	/// What the consent card sends becomes trust entries: a listed
	/// repository as its own entries say, whatever the default for new ones;
	/// a new one as that default says; never one that an entry already
	/// covers.
	#[test]
	fn merging_asks_follows_each_repositorys_own_choice() {
		use super::{TrustAsk, merged};
		use settings::model::Trusted;
		let sha = "9108a17078f79d09925edc305ec83bc06c3a7cb3";
		let other = "0000000000000000000000000000000000000000";
		let now = "2026-10-22T10:00:00Z";
		let whole = Trusted {
			repo: "dev/sphere".into(),
			commit: None,
			per_commit: false,
			allowed_at: None,
			sandboxed: true,
			since: "2026-10-01T00:00:00Z".into(),
		};
		let ask = |repo: &str| TrustAsk {
			repo: repo.into(),
			commit: sha.into(),
		};
		let this_commit = |repo: &str| Trusted {
			repo: repo.into(),
			commit: Some(sha.into()),
			since: now.into(),
			..whole.clone()
		};
		// Allowed whole covers the ask, even where new ones start per commit.
		assert_eq!(
			merged(
				std::slice::from_ref(&whole),
				&[ask("dev/sphere")],
				true,
				true,
				now
			),
			std::slice::from_ref(&whole)
		);
		// Per commit, the repository's entry covers nothing: the ask adds the
		// commit, or the card's Allow would do nothing at all.
		let one_at_a_time = Trusted {
			per_commit: true,
			..whole.clone()
		};
		assert_eq!(
			merged(
				std::slice::from_ref(&one_at_a_time),
				&[ask("dev/sphere")],
				false,
				true,
				now
			),
			[one_at_a_time, this_commit("dev/sphere")]
		);
		// Known only by another commit: this one is added alone, and the
		// default for new repositories never widens it to the whole.
		let known = Trusted {
			commit: Some(other.into()),
			..whole.clone()
		};
		assert_eq!(
			merged(
				std::slice::from_ref(&known),
				&[ask("dev/sphere")],
				false,
				true,
				now
			),
			[known, this_commit("dev/sphere")]
		);
		assert_eq!(
			merged(&[], &[ask("dev/tiny")], false, true, now),
			[Trusted {
				repo: "dev/tiny".into(),
				allowed_at: Some(sha.into()),
				since: now.into(),
				..whole.clone()
			}]
		);
		assert_eq!(
			merged(&[], &[ask("dev/tiny")], true, true, now),
			[this_commit("dev/tiny")]
		);
		// The same ask twice adds once.
		assert_eq!(
			merged(&[], &[ask("dev/tiny"), ask("dev/tiny")], false, true, now).len(),
			1
		);
	}

	/// Where no sandbox holds a modded game, the card allows with the
	/// player's own rights: a new entry says so, and an entry that already
	/// covers the ask, sandboxed, is turned open -- the ask is the player's
	/// newer word. A sandboxed ask never turns an open entry back.
	#[test]
	fn an_ask_with_the_players_rights_is_kept_open_and_opens_a_covering_entry() {
		use super::{TrustAsk, merged};
		use settings::model::Trusted;
		let now = "2026-10-31T12:00:00Z";
		let sha = "9108a17078f79d09925edc305ec83bc06c3a7cb3";
		let ask = |repo: &str| TrustAsk {
			repo: repo.into(),
			commit: sha.into(),
		};
		assert_eq!(
			merged(&[], &[ask("dev/tiny")], false, false, now),
			[Trusted {
				repo: "dev/tiny".into(),
				commit: None,
				per_commit: false,
				allowed_at: Some(sha.into()),
				sandboxed: false,
				since: now.into(),
			}]
		);
		let boxed = Trusted {
			repo: "dev/sphere".into(),
			commit: None,
			per_commit: false,
			allowed_at: None,
			sandboxed: true,
			since: "2026-10-01T00:00:00Z".into(),
		};
		let opened = merged(
			std::slice::from_ref(&boxed),
			&[ask("dev/sphere")],
			false,
			false,
			now,
		);
		assert_eq!(opened.len(), 1);
		assert!(!opened[0].sandboxed, "{opened:?}");
		assert_eq!(
			opened[0].since, boxed.since,
			"the entry is the same one, opened"
		);
		let open = Trusted {
			sandboxed: false,
			..boxed.clone()
		};
		assert_eq!(
			merged(
				std::slice::from_ref(&open),
				&[ask("dev/sphere")],
				false,
				true,
				now
			),
			std::slice::from_ref(&open),
			"a sandboxed ask leaves an open entry as the player set it"
		);
	}
}
