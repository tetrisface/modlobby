//! What every command can reach: the runtime client, the settings store, the
//! credential store and this machine's identity.

use std::sync::Arc;

use content::launcher::BarConfig;
use lobby_runtime::{Client, Hardware, IcmpEcho, platform};
use settings::model::Builtin;
use settings::{
	CredentialStore, KeyringStore, LoginGuard, MemoryStore, RejoinMemory, Store, UpdateMemory,
	credentials,
};
use spring_protocol::{ThrottlePolicy, server_id};

/// How long a map index that could not be fetched is not asked for again.
///
/// Long enough that a server having a bad minute is not asked for a megabyte
/// thirty times, short enough that the pictures come back in the same sitting.
const MAP_INDEX_RETRY_AFTER: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// How long a widget-usage document that could not be fetched is not asked
/// for again, when the service did not name a wait of its own.
///
/// The page is a tab somebody can click back onto; without this, a service
/// that is down is asked once per visit.
const WIDGET_USAGE_RETRY_AFTER: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// The map index for this run: what was loaded and when, or when loading last
/// failed.
#[derive(Default)]
struct MapIndexHeld {
	index: Option<(content::map_index::MapIndex, std::time::Instant)>,
	failed_at: Option<std::time::Instant>,
}

/// The widget usage for this run: what was loaded and when it was last
/// confirmed, or when loading last failed and how long it earned before being
/// asked again.
#[derive(Default)]
struct WidgetUsageHeld {
	usage: Option<(Arc<widgets::Usage>, std::time::Instant)>,
	failed: Option<(std::time::Instant, std::time::Duration)>,
	/// A re-check is under way; readers keep the copy they have meanwhile.
	rechecking: bool,
}

/// Keeps what a load brought, or records why it brought nothing.
///
/// A failure leaves any document already held in place, with its old check
/// time, so it is tried again once the service's wait is over.
fn keep_widget_usage(
	held: &mut WidgetUsageHeld,
	loaded: widgets::Loaded,
) -> Option<Arc<widgets::Usage>> {
	match loaded.usage.map(Arc::new) {
		Some(usage) => {
			held.usage = Some((usage.clone(), std::time::Instant::now()));
			held.failed = None;
			Some(usage)
		}
		None => {
			let hold = loaded.retry_after.unwrap_or(WIDGET_USAGE_RETRY_AFTER);
			tracing::warn!(?hold, "widget usage unavailable");
			held.failed = Some((std::time::Instant::now(), hold));
			None
		}
	}
}

pub struct App {
	pub client: Client,
	/// The sandbox modded games run in here, the one the runtime launches
	/// through; asked whether it can run at all.
	pub sandbox: Arc<dyn sandbox::Confinement>,
	pub settings: Store,
	pub credentials: Arc<dyn CredentialStore>,
	/// The servers the settings listed when last pushed, so one they drop is
	/// noticed however it was dropped.
	pub servers: crate::servers::Listed,
	pub hardware: Hardware,
	/// Keeps us under teiserver's login limit across restarts.
	pub login_guard: LoginGuard,
	/// The room to offer back after a restart.
	pub rejoin: RejoinMemory,
	/// When a newer release was last looked for.
	pub update_memory: UpdateMemory,
	/// Saved room setups, next to the settings they sit beside.
	pub presets: presets::Store,
	/// The settings of games already played, read from their replays.
	pub game_history: Arc<crate::game_history::Held>,
	/// The one client every HTTP request leaves through: pooled, and named.
	pub http: reqwest::Client,
	/// Reads a rapid server that is not BAR's before anything is fetched
	/// from it; shared with the runtime, so BAR's names are read once.
	pub rapid: std::sync::Arc<content::rapid::Vetter>,
	/// The pve.bar stats service, with what it has already answered this run.
	pub pve: pve::Service,
	/// The same service's live games list, which is where the battle list
	/// reads what other rooms last scored.
	pub pve_listed: pve::Listed,
	/// The same service's hardest clears of each mode, kept a few minutes.
	pub pve_hardest: pve::Hardest,
	/// lavabalance's ratings, mirrored by pve.bar, kept on disk between runs.
	pub lava: ::lava::Service,
	/// Each player's PvE year, asked for only by the Wrapped tab.
	pub wrapped: ::wrapped::Service,
	/// Those of the running game's people, as it started.
	pub lava_started: crate::lava::Started,
	/// BAR's map index for this run, loaded the first time anything asks.
	map_index: tokio::sync::Mutex<MapIndexHeld>,
	/// What of BAR's news has already been read, kept between runs.
	pub news_read: news::Memory,
	/// The news for this run, loaded the first time anything asks.
	news: tokio::sync::Mutex<Option<Vec<news::NewsItem>>>,
	/// What BAR players actually run, loaded the first time anything asks.
	/// The document is rebuilt weekly and cached on disk between runs, so once
	/// a run is plenty.
	widget_usage: tokio::sync::Mutex<WidgetUsageHeld>,
	/// The map pictures at tile size, made here and kept under `cache/`.
	pub thumbs: content::map_thumb::Service,
	/// Chat translation's engine and language models, kept under `cache/`.
	pub translation: content::translation::Store,
	/// Files read out of installed games — `modoptions.lua`, `luaai.lua` —
	/// kept for the run, since a rapid version never changes. Shared, so a
	/// command can read through it off the main thread.
	pub game_files: Arc<content::game_cache::GameFileCache>,
	/// Held for the length of an engine download, so two never overlap.
	pub engine_downloads: tokio::sync::Mutex<()>,
	/// The local network: where the `lan` server points, and the room hosted.
	pub lan: crate::lan::Lan,
	/// Where BAR's lobby, games and maps are, as BAR's launcher config said
	/// at this start.
	pub bar: BarConfig,
	/// Whether that was fetched recently enough to stand for the run.
	bar_fresh: bool,
}

impl App {
	/// Spawns the runtime on Tauri's async runtime, around settings already
	/// open: opening them is the one thing that can fail, and it fails before
	/// there is a log to say so in (see `run`).
	pub fn open(settings: Store) -> Self {
		// First, because building it installs the crypto provider that every
		// TLS user in the process — the lobby transport included — relies on
		// being there; without one, rustls panics rather than guesses.
		let http = content::http::client(env!("CARGO_PKG_VERSION"));
		let cache_dir = settings.dir().join("cache");
		let credentials = credential_store();
		// Before anything connects, so BAR's entry is where BAR says it is.
		let held = content::launcher::cached(&cache_dir, std::time::SystemTime::now());
		follow_bar(&settings, credentials.as_ref(), &held.applied, &held.config);
		content::launcher::mark_applied(&cache_dir, &held.config);
		let hardware = platform::detect();
		let lan = crate::lan::Lan::default();
		let sandbox = sandbox::platform();
		let client = tauri::async_runtime::block_on(async {
			Client::spawn_with(
				ThrottlePolicy::default(),
				hardware.clone(),
				crate::lan::connector(lan.target()),
				Arc::new(IcmpEcho),
				Some(settings.dir().to_path_buf()),
				None,
				Arc::clone(&sandbox),
			)
		});
		// After BAR's entry has followed its launcher config, which carries
		// the password along itself.
		let servers = crate::servers::Listed::new(settings.get().servers);
		Self {
			servers,
			login_guard: LoginGuard::new(settings.dir()),
			rejoin: RejoinMemory::new(settings.dir()),
			update_memory: UpdateMemory::new(settings.dir()),
			presets: presets::Store::new(settings.dir()),
			game_history: Arc::new(crate::game_history::Held::new(game_history::Store::new(
				settings.dir().join("history"),
			))),
			news_read: news::Memory::new(settings.dir()),
			client,
			sandbox,
			settings,
			credentials,
			hardware,
			pve: pve::Service::new(http.clone(), pve::ENDPOINT),
			pve_listed: pve::Listed::new(http.clone(), pve::LIVE_GAMES_ENDPOINT),
			pve_hardest: pve::Hardest::new(http.clone(), pve::HARDEST_CLEARS_ENDPOINT),
			lava: ::lava::Service::new(http.clone(), ::lava::ENDPOINT, &cache_dir),
			lava_started: crate::lava::Started::default(),
			wrapped: ::wrapped::Service::new(
				http.clone(),
				::wrapped::ENDPOINT,
				cache_dir.join("wrapped"),
			),
			thumbs: content::map_thumb::Service::new(http.clone(), &cache_dir),
			translation: content::translation::Store::new(
				http.clone(),
				cache_dir.join("translation"),
			),
			rapid: std::sync::Arc::new(content::rapid::Vetter::new(
				http.clone(),
				held.config.rapid_master.clone(),
			)),
			http,
			map_index: tokio::sync::Mutex::new(MapIndexHeld::default()),
			news: tokio::sync::Mutex::new(None),
			widget_usage: tokio::sync::Mutex::new(WidgetUsageHeld::default()),
			game_files: Arc::new(content::game_cache::GameFileCache::new()),
			engine_downloads: tokio::sync::Mutex::new(()),
			lan,
			bar: held.config,
			bar_fresh: held.fresh,
		}
	}

	/// Asks for BAR's launcher config again once the copy on disk is a week
	/// old. What it says takes hold at the next start, before anything
	/// connects; a server moved mid-session would be a stranger thing.
	pub async fn refresh_bar_config(&self) {
		if self.bar_fresh {
			return;
		}
		let fetched = content::launcher::refresh(
			&self.http,
			content::launcher::CONFIG_URL,
			&self.settings.dir().join("cache"),
			std::time::SystemTime::now(),
		)
		.await;
		match fetched {
			Ok(config) if config != self.bar => {
				tracing::info!(
					?config,
					"BAR's launcher config changed; it takes hold at the next start"
				)
			}
			Ok(_) => tracing::debug!("BAR's launcher config: as it was"),
			Err(err) => tracing::warn!(%err, "BAR's launcher config: not refreshed"),
		}
	}

	/// BAR's map index: each map's picture and its spring name.
	///
	/// Held for [`content::map_index::FRESH_FOR`] and then asked for again,
	/// so a map published during a run gets its picture in that run. An empty
	/// answer — offline on a first run — is not kept, so the next ask tries
	/// again rather than leaving the whole session without pictures.
	pub async fn map_index(&self) -> content::map_index::MapIndex {
		let mut held = self.map_index.lock().await;
		if let Some((index, at)) = held.index.as_ref()
			&& at.elapsed() < content::map_index::FRESH_FOR
		{
			return index.clone();
		}
		let kept = held
			.index
			.as_ref()
			.map(|(index, _)| index.clone())
			.unwrap_or_default();
		// An empty index is not kept, so a run that started offline gets the
		// pictures once the network is back. But it is asked for by every
		// picture on the screen, and a server that is down would otherwise be
		// asked for a megabyte of JSON thirty times per battle list until it
		// came back. A failure is remembered for a while instead.
		if let Some(failed) = held.failed_at
			&& failed.elapsed() < MAP_INDEX_RETRY_AFTER
		{
			return kept;
		}
		// A server that cannot be reached answers with the stale copy from
		// disk, which is held for another while like a fresh one: asked
		// again then, not on every picture meanwhile.
		let index = content::map_index::load(
			&self.http,
			content::map_index::INDEX_URL,
			&self.settings.dir().join("cache"),
			std::time::SystemTime::now(),
		)
		.await;
		if index.is_empty() {
			held.failed_at = Some(std::time::Instant::now());
			return kept;
		}
		held.index = Some((index.clone(), std::time::Instant::now()));
		// Whose maps are BAR's decides who a map is asked of.
		let names = index.names.values().cloned().collect();
		let _ = self.client.set_bar_maps(names).await;
		index
	}

	/// The published widget-usage document, held for the run.
	///
	/// The fetch itself is the cheap part — [`widgets::load`] answers from
	/// disk while its copy is fresh and asks the server with `If-None-Match`
	/// when it is not — so this holds the parsed document rather than the
	/// bytes, and remembers a failure so a service that is down is not asked
	/// again on every visit to the page.
	///
	/// A failure returns `None` rather than an error: usage is decoration on a
	/// widget list, and a page that renders without the numbers is a better
	/// outcome than one that refuses to render.
	///
	/// Shared, not copied: every widget picture looks its URL up here, and the
	/// document is megabytes of nested maps.
	///
	/// **Re-checked once it is an hour old** ([`widgets::FRESH_FOR`]), so a
	/// lobby left open across the weekly rebuild notices it. The re-check goes
	/// through the same disk cache and `If-None-Match`, so it is nearly always a
	/// bodiless `304`; it runs without the lock, and anyone asking meanwhile --
	/// the page, every widget picture -- is answered with the copy held. A
	/// re-check that fails keeps that copy: a week-old document beats none.
	pub async fn widget_usage(&self) -> Option<Arc<widgets::Usage>> {
		let mut held = self.widget_usage.lock().await;
		let stale = match &held.usage {
			Some((usage, checked)) if held.rechecking || checked.elapsed() < widgets::FRESH_FOR => {
				return Some(usage.clone());
			}
			Some((usage, _)) => Some(usage.clone()),
			None => None,
		};
		// The wait the service named is the one kept; ours only stands in when
		// it named none.
		if let Some((failed_at, hold)) = held.failed
			&& failed_at.elapsed() < hold
		{
			return stale;
		}
		if stale.is_none() {
			// The first load keeps the lock, so callers arriving together share
			// one request rather than each making their own.
			let loaded = self.load_widget_usage().await;
			return keep_widget_usage(&mut held, loaded);
		}
		held.rechecking = true;
		drop(held);
		let loaded = self.load_widget_usage().await;
		let mut held = self.widget_usage.lock().await;
		held.rechecking = false;
		keep_widget_usage(&mut held, loaded).or(stale)
	}

	/// When the usage document this run holds was built, after the same
	/// hourly re-check [`Self::widget_usage`] makes.
	///
	/// The page asks this every hour instead of for the document: a few bytes
	/// across the bridge rather than megabytes, and the document itself only
	/// when this says the weekly rebuild has happened.
	pub async fn widget_usage_generated_at(&self) -> Option<String> {
		self.widget_usage()
			.await
			.map(|usage| usage.generated_at.clone())
	}

	async fn load_widget_usage(&self) -> widgets::Loaded {
		widgets::load(
			&self.http,
			widgets::ENDPOINT,
			&self.settings.dir().join("cache"),
			std::time::SystemTime::now(),
		)
		.await
	}

	/// Whether `name`, as the engine finds it in `dirs`, is BAR, for the
	/// runtime's `games::BarCheck`: the package the engine would load, held to
	/// BAR's rapid index as fetched this run and to the copy of it on disk,
	/// which also knows what BAR published since (`games::bar_from`). `None`
	/// when neither can say: the game is then another game.
	pub async fn is_bar(&self, name: &str, dirs: content::DataDirs) -> Option<bool> {
		let library = content::Library::new(dirs);
		let Some(md5) = library.package_of(name) else {
			// Not a rapid package, or one a file under `games/` shadows:
			// nothing BAR published can vouch for what the engine loads.
			return Some(false);
		};
		let fetched = match self.rapid.is_bars(name, &md5).await {
			Ok(answer) => Some(answer),
			Err(err) => {
				tracing::warn!(%err, "BAR's rapid index: not asked; trying the copy on disk");
				None
			}
		};
		let on_disk = self
			.rapid
			.bars_host()
			.is_some_and(|host| library.listed_under(&host, name, &md5));
		lobby_runtime::games::bar_from(fetched, on_disk)
	}

	/// A game from outside the room's rapid (`content::sources`), for the
	/// runtime's [`lobby_runtime::GameSources`]. Before rapid only the
	/// player's overrides answer; after it, modlobby's list and then the hub,
	/// whose copy is asked for again once it is a day old, and last
	/// springfiles. BAR's own names are never looked for anywhere but BAR's
	/// rapid, and springfiles, asked by name, only once BAR's names are known.
	/// A list's rapid entry is fetched by the runtime's `rapid`, and forge
	/// answers are kept under the config's `cache/forge/`. A mutator whose
	/// host pinned a commit is built from it where an override would be
	/// asked, unless the player has one.
	pub async fn game_from_sources(
		&self,
		ask: lobby_runtime::GameAsk,
		progress: tokio::sync::mpsc::Sender<recoil::Progress>,
		rapid: lobby_runtime::RapidRun,
	) -> Option<Result<String, String>> {
		use content::sources;
		let bars = self.rapid.bar_names().await;
		if bars.as_ref().is_ok_and(|names| names.contains(&ask.name)) {
			return None;
		}
		let springfiles_too = ask.after_rapid && bars.is_ok();
		let found = if ask.after_rapid {
			let cache = self.settings.dir().join("cache");
			let now = std::time::SystemTime::now();
			let (mut hub, fresh) = sources::cached(&cache, now);
			if !fresh {
				match sources::refresh(&self.http, sources::HUB_URL, &cache, now).await {
					Ok(list) => hub = list,
					Err(err) => tracing::warn!(%err, "coilbox's hub list: not refreshed"),
				}
			}
			sources::resolve(&ask.name, &[], &sources::shipped(), &hub)
		} else {
			let overrides: Vec<(String, sources::Target)> = self
				.settings
				.get()
				.games
				.overrides
				.into_iter()
				.map(|kept| (kept.name, kept.source))
				.collect();
			sources::resolve(&ask.name, &overrides, &[], &[])
		};
		let pin = ask
			.pin
			.clone()
			.filter(|_| !ask.after_rapid && found.is_empty());
		if found.is_empty() && !springfiles_too && pin.is_none() {
			return None;
		}
		// A mutator fetched by name goes where only a confined launch reads;
		// a game where it always went.
		let games = if ask.mutator {
			lobby_runtime::mods::layout(&ask.dirs.write)
				.builds
				.join("games")
		} else {
			ask.dirs.write.join("games")
		};
		let cache = self
			.settings
			.dir()
			.join("cache")
			.join(content::api::CACHE_DIR);
		let api = content::api::Api::github(Some(cache));
		let from_rapid = |master: String| -> std::pin::Pin<
			Box<dyn std::future::Future<Output = Result<std::path::PathBuf, String>> + Send>,
		> {
			let (rapid, dirs) = (rapid.clone(), ask.dirs.clone());
			let (engine, name) = (ask.engine.clone(), ask.name.clone());
			Box::pin(async move {
				rapid(master).await?;
				content::Library::new(lobby_runtime::mods::with_builds(&dirs))
					.archive_named(&engine, &name)
					.ok_or_else(|| format!("{name} is not where rapid puts it"))
			})
		};
		let report = |current, total| {
			let _ = progress.try_send(recoil::Progress { current, total });
		};
		if let Some(pin) = pin {
			// A pinned mod's build goes where only modlobby writes and a
			// confined engine only reads, never into the write directory.
			let builds = lobby_runtime::mods::layout(&ask.dirs.write)
				.builds
				.join("games");
			let built = content::git::build_commit(
				&self.http,
				&api,
				&pin.repo,
				&pin.commit,
				None,
				&builds,
				&content::git::Budget::default(),
				content::git::program_or_archive,
				report,
			)
			.await
			.map(|path| sources::Fetched {
				from: format!("git {}@{}, pinned by the room", pin.repo, &pin.commit[..7]),
				path,
				built: true,
			});
			return Some(match built {
				Ok(fetched) => hold_to_room(fetched, ask).await,
				Err(reason) => Err(reason),
			});
		}
		let springfiles = || {
			sources::springfiles(
				&self.http,
				recoil::SPRINGFILES_SEARCH_URL,
				&ask.name,
				&games,
				report,
			)
		};
		let listed = sources::fetch(
			&self.http,
			&api,
			&ask.name,
			&found,
			&games,
			&from_rapid,
			report,
		)
		.await;
		let fetched = match listed {
			Some(Ok(fetched)) => Ok(fetched),
			Some(Err(listed)) if springfiles_too => springfiles()
				.await
				.map_err(|more| format!("{listed}; {more}")),
			None if springfiles_too => springfiles().await,
			other => other?,
		};
		Some(match fetched {
			Ok(fetched) => hold_to_room(fetched, ask).await,
			Err(reason) => Err(reason),
		})
	}

	/// Whether `sha` is on `branch` of `repo` -- its default branch when none
	/// is named -- as GitHub says, with its answers kept under the config's
	/// `cache/forge/`.
	pub async fn on_branch(
		&self,
		repo: &str,
		sha: &str,
		branch: Option<&str>,
	) -> content::git::Reach {
		let cache = self
			.settings
			.dir()
			.join("cache")
			.join(content::api::CACHE_DIR);
		let api = content::api::Api::github(Some(cache));
		content::git::on_branch(&self.http, &api, repo, sha, branch).await
	}

	/// BAR's news, newest first.
	///
	/// Loaded once per run, from the disk cache while that is inside the hour
	/// it is trusted for. An empty answer — offline, or a first run with no
	/// network — is not kept, so the next ask tries again rather than leaving
	/// the whole session with an empty page.
	pub async fn news(&self) -> Vec<news::NewsItem> {
		let mut held = self.news.lock().await;
		if let Some(items) = held.as_ref() {
			return items.clone();
		}
		let items = news::load(
			&self.http,
			news::FEED_URL,
			&self.settings.dir().join("cache"),
			std::time::SystemTime::now(),
		)
		.await;
		if !items.is_empty() {
			*held = Some(items.clone());
		}
		items
	}
}

/// A game fetched from outside rapid, held to the hash its room announced
/// (a mutator to the checksum its host announced for it): kept when it has
/// the room's checksum, set aside where the engine will not load it when it
/// has not, and kept with a word said when it could not be told.
async fn hold_to_room(
	fetched: content::sources::Fetched,
	ask: lobby_runtime::GameAsk,
) -> Result<String, String> {
	use content::checksum::{Verdict, against_announced, against_room, announced_hash};
	let set_aside = |why: String| {
		let kept = content::sources::set_aside(&fetched.path, &ask.dirs.write)
			.map(|aside| format!("set aside in {}", aside.display()))
			.unwrap_or_else(|err| format!("and could not be set aside: {err}"));
		Err(format!("{}: {why}; {kept}", fetched.from))
	};
	let room = match &ask.checksum {
		Some(checksum) => announced_hash(checksum),
		None => ask.room_hash,
	};
	let Some(room) = room else {
		// A mutator built from the commit its host pinned was proved file by
		// file against that commit as it was built; that is its check.
		if fetched.built && ask.pin.is_some() {
			return Ok(format!("{}; each file as the commit has it", fetched.from));
		}
		if fetched.built {
			return set_aside(
				"a build is only kept once its checksum is a room's, and there is no room".into(),
			);
		}
		return Ok(fetched.from);
	};
	let path = fetched.path.clone();
	let dirs = ask.dirs.clone();
	let engine = ask.engine.clone();
	let checksum = ask.checksum.clone();
	let verdict = tokio::task::spawn_blocking(move || match checksum {
		Some(checksum) => against_announced(&path, &checksum),
		None => {
			let library = content::Library::new(dirs);
			against_room(&path, room, &|name| library.archive_named(&engine, name))
		}
	})
	.await
	.unwrap_or_else(|err| Verdict::Unchecked(err.to_string()));
	match verdict {
		Verdict::Matches => Ok(format!("{}; checksum {room}, the room's", fetched.from)),
		Verdict::Unchecked(why) if fetched.built => set_aside(format!(
			"a build is only kept once its checksum is the room's, which could not be checked ({why})"
		)),
		Verdict::Unchecked(why) => {
			tracing::warn!(game = ask.name, %why, "not checked against the room");
			Ok(format!(
				"{} (not checked against the room: {why})",
				fetched.from
			))
		}
		Verdict::Differs { ours, room } => set_aside(format!(
			"not the room's files (checksum {ours}, the room's {room})"
		)),
	}
}

/// Moves BAR's entry with BAR's launcher config: whatever of its host, port
/// and name still says what the config said when last followed (`was`) now
/// says what it says (`now`), and a password kept for the old host is kept
/// for the new one too. What somebody set otherwise stays theirs: a host
/// typed over BAR's is somewhere they chose to go.
fn follow_bar(settings: &Store, store: &dyn CredentialStore, was: &BarConfig, now: &BarConfig) {
	if was == now {
		return;
	}
	let mut carried = Vec::new();
	let followed = settings.update(|settings| {
		let bars = settings
			.servers
			.iter_mut()
			.filter(|entry| entry.builtin == Some(Builtin::Bar));
		for entry in bars {
			if entry.host == was.host {
				entry.host.clone_from(&now.host);
				if !entry.username.is_empty() {
					carried.push(entry.username.clone());
				}
			}
			if entry.ports == [was.port] {
				entry.ports = vec![now.port];
			}
			if entry.name == was.name {
				entry.name.clone_from(&now.name);
			}
		}
	});
	if let Err(err) = followed {
		tracing::warn!(%err, "BAR's server could not follow its launcher config");
		return;
	}
	let (from, to) = (server_id(&was.host), server_id(&now.host));
	if from == to {
		return;
	}
	tracing::info!(%from, %to, "BAR's lobby moved, as its launcher config says");
	for username in carried {
		let moved = credentials::password(store, &from, &username).and_then(|kept| match kept {
			Some(password) => credentials::keep(store, &to, &username, &password),
			None => Ok(()),
		});
		if let Err(err) = moved {
			tracing::warn!(%err, %username, "the password did not move with BAR's lobby");
		}
	}
}

/// Set to `memory` to keep passwords for this run only, in memory.
///
/// The OS keyring is per user, not per `MODLOBBY_CONFIG_DIR`: a second
/// instance on a scratch config still reads, overwrites and deletes the real
/// one's passwords, and a login with "remember" off deletes one. A test run
/// sets this so it can log in without touching anything that outlives it.
pub const CREDENTIALS_ENV: &str = "MODLOBBY_CREDENTIALS";

fn credential_store() -> Arc<dyn CredentialStore> {
	if std::env::var(CREDENTIALS_ENV).is_ok_and(|store| store == "memory") {
		tracing::warn!(
			"{CREDENTIALS_ENV}=memory: passwords are kept in memory for this run and forgotten with it"
		);
		return Arc::new(MemoryStore::default());
	}
	Arc::new(KeyringStore)
}

#[cfg(test)]
mod tests {
	use settings::model::ServerEntry;

	use super::*;

	#[test]
	fn bars_entry_follows_the_config_but_keeps_what_was_set_by_hand() {
		let dir = tempfile::tempdir().unwrap();
		let store = Store::open(dir.path()).unwrap();
		store
			.update(|settings| {
				settings.servers[0].username = "me".into();
				settings.servers[0].name = "Main".into();
			})
			.unwrap();
		let passwords = MemoryStore::default();
		credentials::keep(&passwords, settings::model::DEFAULT_HOST, "me", "secret").unwrap();

		let was = BarConfig::default();
		let now = BarConfig {
			host: "server5.beyondallreason.info".into(),
			port: 8300,
			name: "BAR 5".into(),
			..BarConfig::default()
		};
		follow_bar(&store, &passwords, &was, &now);

		assert_eq!(
			store.get().servers[0],
			ServerEntry {
				host: now.host.clone(),
				ports: vec![8300],
				name: "Main".into(),
				username: "me".into(),
				..ServerEntry::bar()
			}
		);
		assert_eq!(
			credentials::password(&passwords, "server5.beyondallreason.info", "me").unwrap(),
			Some("secret".into())
		);

		// A host typed over BAR's is not moved.
		store
			.update(|settings| settings.servers[0].host = "integration.example".into())
			.unwrap();
		follow_bar(&store, &passwords, &now, &was);
		assert_eq!(store.get().servers[0].host, "integration.example");
	}
}
