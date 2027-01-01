//! The Tauri adapter: wires the webview to `lobby-runtime` and `settings`.
//! Nothing in here knows the protocol; commands translate calls, the channel
//! transport forwards `UiMessage`s, settings changes are emitted as events.

mod autologin;
mod boxes;
mod commands;
mod engine;
#[cfg(test)]
mod fake_lobby;
mod flash;
mod footage;
mod game_history;
mod ingame;
mod lan;
mod lava;
mod logging;
mod overlay;
mod presets;
mod resume;
mod screen;
mod servers;
mod state;
mod thumbs;
mod translation;
mod transport;
mod update;
mod widgets;
mod win;
mod wrapped;

use tauri::{Emitter, Manager};

/// The overlay's slice of the settings file.
fn overlay_settings(settings: &settings::Settings) -> overlay::OverlaySettings {
	overlay::OverlaySettings {
		enabled: settings.overlay.enabled,
		hotkey: settings.overlay.hotkey.clone(),
		return_focus_to_game: settings.overlay.return_focus_to_game,
		in_game_escape: settings.overlay.in_game_escape,
		edge_line: settings.overlay.edge_line,
	}
}

/// Where a borderless copy of the engine config may be kept, or `None` to
/// launch against the user's settings exactly as they are.
///
/// Switched off with the overlay, because that is the only thing the copy is
/// for: someone who is not using the overlay should get the game they
/// configured, and nothing of ours should appear on disk.
/// The setting's `0` is the runtime's "never".
fn idle_timeout(settings: &settings::Settings) -> Option<std::time::Duration> {
	match settings.connection.idle_disconnect_minutes {
		0 => None,
		minutes => Some(std::time::Duration::from_secs(u64::from(minutes) * 60)),
	}
}

fn overlay_config_dir(settings: &settings::Settings) -> Option<std::path::PathBuf> {
	settings
		.overlay
		.enabled
		.then(|| settings::config_dir().join("engine"))
}

/// What the page would otherwise open by asking for, one call behind another
/// while the first screen is drawn without the answers. Handed over with the
/// page instead, as a script that runs ahead of the page's own.
#[derive(serde::Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
struct Boot {
	settings: settings::Settings,
	/// What was done at this start about a settings file that did not parse.
	recovered: Option<String>,
	/// The version the start is installing ahead of the app, if one was kept.
	kept_update: Option<String>,
	version: update::VersionView,
	/// Where an update's restart left the player, on the start it ends in.
	resumed: Option<resume::Resumed>,
}

fn boot_script(app: &state::App, staged: &update::Staged, resume: &resume::Resume) -> String {
	let boot = Boot {
		settings: app.settings.get(),
		recovered: app.settings.recovered().map(str::to_owned),
		kept_update: staged.resuming().map(str::to_owned),
		version: update::app_version(),
		resumed: resume.resumed(),
	};
	// JSON is a JavaScript expression as it stands.
	let boot = serde_json::to_string(&boot).expect("boot serialises");
	format!("window.__MODLOBBY_BOOT__ = {boot};")
}

/// Tells the runtime, the overlay and the in-game files what the settings now
/// say. The one way they learn of it, whoever changed them: the file watcher
/// for an edit made in the file, and `update_settings` for one made in the app
/// — whose own write the watcher skips, so without this a box ticked on the
/// Settings page took hold only at the next start.
pub(crate) async fn push_settings(handle: &tauri::AppHandle, settings: &settings::Settings) {
	let app = handle.state::<state::App>();
	let client = &app.client;
	handle
		.state::<logging::LogFilter>()
		.set(&settings.logging.filter);
	servers::forget(
		client,
		&*app.credentials,
		app.servers.replace(&settings.servers),
	)
	.await;
	// The content check needs to know where BAR keeps its files.
	let _ = client.set_data_dir(settings.paths.data_dir.clone()).await;
	let _ = client.set_auto_launch(settings.play.auto_launch).await;
	let _ = client.set_auto_download(settings.play.auto_download).await;
	let _ = client.set_mod_trust(trust_of(&settings.mods)).await;
	let _ = client.prefer_side(settings.play.last_side).await;
	let _ = client
		.set_overlay_config_dir(overlay_config_dir(settings))
		.await;
	let _ = client.set_edge_line(settings.overlay.edge_line).await;
	let _ = client.set_idle_timeout(idle_timeout(settings)).await;
	let _ = client
		.set_rapid_masters(per_server(settings, |entry| entry.rapid.as_deref()))
		.await;
	let _ = client
		.set_map_searches(per_server(settings, |entry| entry.maps.as_deref()))
		.await;
	handle
		.state::<std::sync::Arc<overlay::Controller>>()
		.settings_changed(overlay_settings(settings));
	handle
		.state::<std::sync::Arc<ingame::Arming>>()
		.arm(settings)
		.await;
}

/// The settings' trust list as the runtime takes it.
fn trust_of(mods: &settings::model::Mods) -> lobby_runtime::trust::Trust {
	lobby_runtime::trust::Trust {
		trusted: mods
			.trusted
			.iter()
			.map(|entry| lobby_runtime::trust::Trusted {
				repo: entry.repo.clone(),
				commit: entry.commit.clone(),
				per_commit: entry.per_commit,
				sandboxed: entry.sandboxed,
			})
			.collect(),
		sandbox_bar: mods.sandbox_bar,
		open_games: mods
			.open_games
			.iter()
			.map(|entry| entry.game.clone())
			.collect(),
	}
}

/// One of a server's own addresses — its rapid index, its map search — by
/// server id. A server without one is left out, and BAR's is used for it.
fn per_server(
	settings: &settings::Settings,
	address: impl Fn(&settings::model::ServerEntry) -> Option<&str>,
) -> std::collections::BTreeMap<String, String> {
	settings
		.servers
		.iter()
		.filter_map(|entry| {
			let address = address(entry)?.trim();
			(!address.is_empty())
				.then(|| (spring_protocol::server_id(&entry.host), address.to_owned()))
		})
		.collect()
}

/// The live in-game socket, or nothing if it could not be bound.
///
/// Dropping it takes the widget back out of the user's data directory, which
/// is why it is held rather than leaked and why the exit handler reaches for
/// it explicitly.
pub(crate) type InGameHandle = std::sync::Arc<std::sync::Mutex<Option<ingame::InGame>>>;

/// What the in-game widget is allowed to do, and who decides.
///
/// The overlay controller answers "is this our game", so a game launched from
/// another lobby while modlobby is open is told `no` and keeps its own Escape.
struct InGameActions {
	overlay: std::sync::Arc<overlay::Controller>,
	client: lobby_runtime::Client,
}

impl ingame::Actions for InGameActions {
	fn raise(&self) -> bool {
		self.overlay.raise()
	}

	fn quit_game(&self) -> bool {
		if !self.overlay.armed_for_game() {
			return false;
		}
		// The widget is waiting on a reply, so this cannot block on the
		// runtime; the answer is "yes, this is ours and the stop is on its way".
		let client = self.client.clone();
		tauri::async_runtime::spawn(async move {
			let _ = client.stop_engine().await;
		});
		true
	}

	fn game_loaded(&self) -> bool {
		self.overlay.game_loaded()
	}

	fn game_running(&self) -> bool {
		self.overlay.armed_for_game()
	}
}

/// When `run` began, for the `startup:` milestones in the log.
static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// Milliseconds since the process began starting up.
pub(crate) fn since_start() -> u128 {
	STARTED
		.get()
		.map(|started| started.elapsed().as_millis())
		.unwrap_or(0)
}

/// Under `scripts/dev-runner.ts`, goes when the runner goes.
///
/// Tauri restarts the app on a Rust edit by stopping the runner, as it
/// stopped `cargo run`. On Windows bun's job ends the app first and this never
/// fires; elsewhere nothing else would, and each restart would leave another
/// lobby behind. The engine is not the runner's to end either way: it plays
/// on, and the lobby that comes back takes it over (`lobby_runtime::orphan`).
#[cfg(debug_assertions)]
fn exit_with_dev_runner(app: tauri::AppHandle) {
	let Some(runner) = std::env::var("MODLOBBY_DEV_RUNNER")
		.ok()
		.and_then(|pid| pid.parse().ok())
	else {
		return;
	};
	std::thread::spawn(move || {
		// ponytail: a second to notice, and a pid reused inside it is missed.
		while lobby_runtime::orphan::alive(runner) {
			std::thread::sleep(std::time::Duration::from_secs(1));
		}
		tracing::info!("the dev runner is gone; exiting with it");
		app.exit(0);
	});
}

/// Says why the app is not starting, and stops. For the moment before there
/// is a window: a release build has no console, so this is a box as well as a
/// log line, and the exit is a plain failure rather than a panic.
fn fatal(message: &str) -> ! {
	tracing::error!("{message}");
	eprintln!("{message}");
	alert(message);
	std::process::exit(1)
}

/// A box for what has to be said before, or instead of, a window of our own.
/// Windows only: elsewhere the log and stderr are what there is.
fn alert(message: &str) {
	#[cfg(windows)]
	win::alert("modlobby", message);
	#[cfg(not(windows))]
	let _ = message;
}

/// Every panic reaches the log. One on the main thread also ends the process,
/// and a release build has no console to say so in, so that one is told in a
/// box as well, like [`fatal`].
fn report_panics() {
	let default = std::panic::take_hook();
	std::panic::set_hook(Box::new(move |info| {
		tracing::error!(%info, "panic");
		default(info);
		if std::thread::current().name() == Some("main") {
			alert(&format!("modlobby stopped unexpectedly.\n\n{info}"));
		}
	}));
}

/// The repo's own `.env`, by where this crate sits in it. Never searched for:
/// `dotenvy::dotenv()` walks up from the working directory, which for an app
/// is wherever it was started, and loads the first `.env` it meets.
#[cfg(debug_assertions)]
fn repo_dotenv() -> dotenvy::Result<std::path::PathBuf> {
	let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.env");
	dotenvy::from_path(&path).map(|()| path)
}

pub fn run() {
	STARTED.get_or_init(std::time::Instant::now);
	report_panics();
	// Before anything reads the environment: the config dir and the update
	// switch both come from it. A release build reads no `.env` at all.
	#[cfg(debug_assertions)]
	let dotenv = Some(repo_dotenv());
	#[cfg(not(debug_assertions))]
	let dotenv: Option<dotenvy::Result<std::path::PathBuf>> = None;
	let config_dir = settings::config_dir();
	// Before the settings, so that reading them is logged; their filter is
	// applied once they are. Held for the life of the process: dropping it
	// stops the file writer.
	let logging = logging::start(&config_dir);
	tracing::debug!(ms = since_start(), "startup: logging up");
	// A file that does not parse is kept and started past (`Store::open`).
	// What is left is one that cannot be read at all, and no window opens
	// without settings, so it is told where the user is looking.
	let settings = settings::Store::open(config_dir)
		.unwrap_or_else(|err| fatal(&format!("modlobby cannot start.\n\n{err}")));
	let log_filter = logging.filter();
	log_filter.set(&settings.get().logging.filter);
	tracing::debug!(ms = since_start(), "startup: settings read");
	let app = state::App::open(settings);
	tracing::debug!(ms = since_start(), "startup: app opened");
	match dotenv {
		Some(Ok(path)) => tracing::info!(path = %path.display(), "loaded .env"),
		Some(Err(err)) if err.not_found() => {}
		Some(Err(err)) => tracing::warn!(%err, "ignoring .env"),
		None => {}
	}

	// Picks up a download an earlier run left waiting.
	let staged = update::Staged::open(app.settings.dir());
	let resume = resume::Resume::open(app.settings.dir());
	let boot = boot_script(&app, &staged, &resume);

	let builder = tauri::Builder::default();
	// Lets an agent drive this window through the Tauri MCP server. Debug
	// builds only, and opt-in even there: the socket takes any local client,
	// browser pages included, since it checks neither Origin nor a token.
	#[cfg(debug_assertions)]
	let builder = if std::env::var_os("MODLOBBY_MCP_BRIDGE").is_some() {
		builder.plugin(
			tauri_plugin_mcp_bridge::Builder::new()
				.bind_address("127.0.0.1")
				.build(),
		)
	} else {
		builder
	};
	let built = builder
		// Held from here rather than from `setup`, so the logins the start
		// makes by itself need not wait for a window to begin.
		.manage(staged)
		.manage(resume)
		.manage(app)
		.manage(wrapped::Saving::default())
		.manage(footage::Filming::default())
		.manage(log_filter.clone())
		.manage(autologin::StartLogins::default())
		.append_invoke_initialization_script(boot)
		.plugin(tauri_plugin_opener::init())
		.plugin(tauri_plugin_notification::init())
		.plugin(tauri_plugin_updater::Builder::new().build())
		// Where the window was and how big it was, kept between runs — a lobby
		// is a window you arrange once and then live with. Fullscreen is
		// deliberately not part of it: the lobby's fullscreen is its own
		// (`screen.rs`), and an OS-level fullscreen restored at startup is
		// exactly the stuck state that made the toggle look dead.
		.plugin(
			tauri_plugin_window_state::Builder::default()
				.with_state_flags(
					// Neither the frame nor fullscreen is something this
					// window remembers: it is frameless by design (the nav
					// is its title bar), and a saved `decorated: true` --
					// which one buggy build wrote -- would put the OS bar
					// over the page's own on every start after.
					tauri_plugin_window_state::StateFlags::all()
						- tauri_plugin_window_state::StateFlags::FULLSCREEN
						- tauri_plugin_window_state::StateFlags::DECORATIONS,
				)
				.build(),
		)
		.plugin(
			// The handler fires on press and release; only one of those is an
			// instruction.
			tauri_plugin_global_shortcut::Builder::new()
				.with_handler(|app, _shortcut, event| {
					use tauri_plugin_global_shortcut::ShortcutState;
					if event.state() != ShortcutState::Pressed {
						return;
					}
					if let Some(overlay) = app.try_state::<std::sync::Arc<overlay::Controller>>() {
						overlay.hotkey();
					}
				})
				.build(),
		)
		.setup(move |tauri_app| {
			// Tauri is built, and the window and its webview exist, by now.
			tracing::debug!(ms = since_start(), "startup: window up");
			let app = tauri_app.state::<state::App>();
			// The overlay needs a window, so it is built here rather than in
			// `App::open`, and Tauri holds it beside the app state.
			let controller = std::sync::Arc::new(overlay::Controller::new(
				overlay_settings(&app.settings.get()),
				std::sync::Arc::new(overlay::surface::TauriSurface::new(
					overlay::surface::main_window(tauri_app.handle())
						.ok_or("the main window is missing")?,
				)),
				std::sync::Arc::new(overlay::foreground::Windows),
				std::sync::Arc::new(overlay::hotkey::GlobalHotkey::new(
					tauri_app.handle().clone(),
				)),
			));
			tauri_app.manage(controller.clone());
			#[cfg(windows)]
			if let Some(window) = overlay::surface::main_window(tauri_app.handle()) {
				let controller = controller.clone();
				overlay::surface::when_page_lost(&window, move || controller.page_lost());
			}
			tauri_app.manage(screen::Screen::default());

			// Escape inside a game. The listener is bound before anything is
			// written, so the widget always names a port that answers.
			let actions = std::sync::Arc::new(InGameActions {
				overlay: controller.clone(),
				client: app.client.clone(),
			});
			let file_actions: std::sync::Arc<dyn ingame::Actions> = actions.clone();
			// And Escape while the game cannot hear it.
			tauri::async_runtime::spawn(
				overlay::escape::Listener::new(
					controller.clone(),
					std::sync::Arc::new(overlay::foreground::Windows),
					std::sync::Arc::new(overlay::escape::Windows),
				)
				.run(),
			);
			// And the game's window over the column the edge line leaves.
			#[cfg(windows)]
			tauri::async_runtime::spawn(overlay::edge::Edge::new(controller.clone()).run());
			// Held by the app so it lives as long as the process, and so the
			// exit handler can drop it — dropping is what removes the widget.
			let held: InGameHandle = std::sync::Arc::new(std::sync::Mutex::new(None));
			tauri_app.manage(held.clone());
			let arming = std::sync::Arc::new(ingame::Arming::new(
				held.clone(),
				app.client.clone(),
				file_actions,
			));
			tauri_app.manage(arming.clone());
			let settings_now = app.settings.clone();
			tauri::async_runtime::spawn(async move {
				let wanted = ingame::Wanted::of(&settings_now.get());
				if let Some(dir) = wanted.dir.as_deref() {
					ingame::sweep(dir, wanted.widget, wanted.menu);
				}
				match ingame::InGame::start(actions).await {
					Ok(ingame) => {
						tracing::info!(port = ingame.port, "in-game control socket up");
						*held.lock().expect("in-game") = Some(ingame);
						arming.arm(&settings_now.get()).await;
					}
					Err(err) => tracing::warn!(%err, "no in-game control socket"),
				}
			});

			let mut watch = app.settings.watch()?;
			let handle = tauri_app.handle().clone();
			let client = app.client.clone();
			let vetter = std::sync::Arc::clone(&app.rapid);
			let bar = lobby_runtime::BarContent {
				rapid_master: app.bar.rapid_master.clone(),
				search: app.bar.search.clone(),
			};
			let at_start = app.settings.get();
			// Beside the settings and the preset book, because it is the same
			// kind of thing: what this person has set up, kept for next time.
			let skirmish_path = commands::skirmish_path(&app);
			let map_search_handle = handle.clone();
			let from_host_handle = handle.clone();
			let sources_handle = handle.clone();
			let bar_handle = handle.clone();
			let filming_handle = handle.clone();
			let track_handle = handle.clone();
			let (adopt_asked, adopted) = tokio::sync::oneshot::channel();
			tauri::async_runtime::spawn(async move {
				// Ahead of the settings below, whose data directory can be what
				// finds a game left running. The overlay cannot tell that game
				// from one of ours by the news of it running.
				let taking_over = controller.clone();
				let _ = client
					.set_on_adopt(std::sync::Arc::new(move |pid: u32| {
						taking_over.taken_over(pid)
					}))
					.await;
				#[cfg(windows)]
				let _ = client
					.set_ask_to_end(std::sync::Arc::new(win::ask_to_close))
					.await;
				// Whoever reads another server's rapid and fetches its games;
				// without one the runtime fetches from BAR's only.
				let _ = client
					.set_their_rapid(std::sync::Arc::new(
						move |ask: lobby_runtime::TheirAsk, progress| {
							let vetter = std::sync::Arc::clone(&vetter);
							Box::pin(async move {
								let report = |current, total| {
									let _ = progress.try_send(recoil::Progress { current, total });
								};
								vetter
									.fetch(&ask.master, &ask.wants, &ask.write, report)
									.await
									.map_err(|err| err.to_string())
							})
						},
					))
					.await;
				// Who asks a map search and fetches the map it names.
				let _ = client
					.set_map_search(std::sync::Arc::new(move |ask, progress| {
						let handle = map_search_handle.clone();
						Box::pin(async move {
							let Some(app) = handle.try_state::<state::App>() else {
								return Err(content::map_search::Error::Failed(
									"the app is not up".into(),
								));
							};
							let report = |current, total| {
								let _ = progress.try_send(recoil::Progress { current, total });
							};
							content::map_search::fetch(
								&app.http,
								&ask.search,
								&ask.map,
								&ask.maps,
								report,
							)
							.await
							.map(|_| ())
						})
					}))
					.await;
				// And the last resort for a map: the room's own host, which
				// is playing it and so has the file even where no search
				// does. Only a room on the local network has such a host.
				let _ = client
					.set_from_host(std::sync::Arc::new(move |ask, say| {
						let handle = from_host_handle.clone();
						Box::pin(async move { lan::map_from_host(&handle, ask, say).await })
					}))
					.await;
				// Games the room's rapid does not have: the player's
				// overrides, modlobby's list, coilbox's hub.
				let _ = client
					.set_game_sources(std::sync::Arc::new(move |ask, progress, rapid| {
						let handle = sources_handle.clone();
						Box::pin(async move {
							let app = handle.try_state::<state::App>()?;
							app.game_from_sources(ask, progress, rapid).await
						})
					}))
					.await;
				// Who says a game is BAR: every other game runs in the
				// sandbox, like a set of mods.
				let _ = client
					.set_bar_check(std::sync::Arc::new(move |name, dirs| {
						let handle = bar_handle.clone();
						Box::pin(async move {
							let app = handle.try_state::<state::App>()?;
							app.is_bar(&name, dirs).await
						})
					}))
					.await;
				// The engine films a battle for the better part of an hour and
				// starts over after a game: one only watched waits for a click.
				let _ = client
					.set_launch_hold(std::sync::Arc::new(move || {
						filming_handle.state::<footage::Filming>().under_way()
					}))
					.await;
				// Who asks GitHub whether a mod's commit is on its branch,
				// before a trusted repository's mod may run.
				let _ = client
					.set_track_check(std::sync::Arc::new(move |pin, track| {
						let handle = track_handle.clone();
						Box::pin(async move {
							let Some(app) = handle.try_state::<state::App>() else {
								return content::git::Reach::Unknown("the app is not up".into());
							};
							app.on_branch(&pin.repo, &pin.commit, track.as_deref())
								.await
						})
					}))
					.await;
				let _ = client.set_bar_content(bar).await;
				push_settings(&handle, &at_start).await;
				// What the builds root collected and should not keep: staging a
				// build never finished, games set aside, builds nobody asked
				// for in months. Off the async threads; nothing waits for it.
				let swept_from = at_start.paths.data_dir.clone();
				tokio::task::spawn_blocking(move || {
					let Some(dirs) = lobby_runtime::launch::data_dirs(swept_from) else {
						return;
					};
					let mods = lobby_runtime::mods::layout(&dirs.write);
					let gone = content::builds::sweep(
						&mods.builds.join("games"),
						&dirs.write,
						std::time::SystemTime::now(),
					);
					if !gone.is_empty() {
						tracing::info!(
							count = gone.len(),
							"stale builds, parts and quarantined games swept"
						);
					}
				});
				// Once the data directory is known: a game a lobby before this
				// one left running from it is ours to show, and to end.
				let _ = client.adopt_engine().await;
				// The runtime takes its commands in order, so whoever asks it
				// about a running game from here on is answered with that one
				// known.
				let _ = adopt_asked.send(());
				let _ = client.set_skirmish_path(Some(skirmish_path)).await;
				// BAR's maps decide who a map is asked of, so they are had
				// before a room is, and not only once the battle list wants
				// its pictures. From the disk cache on all but a first run.
				if let Some(app) = handle.try_state::<state::App>() {
					let _ = app.map_index().await;
					app.refresh_bar_config().await;
				}
				while let Some(event) = watch.recv().await {
					if let settings::SettingsEvent::Changed(settings) = &event {
						push_settings(&handle, settings).await;
					}
					let _ = handle.emit("settings", &event);
				}
			});
			let check_updates = app.settings.get().updates.automatic && update::enabled();
			// Whether the last session went wrong decides how soon the look
			// is due. A panic counts as going wrong too: one in a spawned task
			// unwinds without taking the process, which would then end
			// cleanly and look like a session that did not.
			if app.update_memory.began() {
				tracing::info!("the last session went wrong; the next look comes sooner");
			}
			let memory = app.update_memory.clone();
			let previous = std::panic::take_hook();
			std::panic::set_hook(Box::new(move |info| {
				memory.note_trouble();
				previous(info);
			}));
			// A download an earlier run kept is installed from here, ahead of
			// the app, so the manifest is asked while the page is still
			// loading; the page waits on the answer before it draws the app.
			let updates = tauri_app.handle().clone();
			tauri::async_runtime::spawn(async move {
				// The install does not restart under a running game, and a game
				// a lobby before this one left running is not known before the
				// runtime has been asked to look for it.
				let _ = adopted.await;
				let _ = update::resume(&updates).await;
				// The start's logins, which wait behind that install where
				// there is one to make. With nothing kept they are under way
				// already (see below `build`) and this only joins them.
				// The lobby an update's restart left is rejoined as they land.
				let logins = updates.clone();
				tauri::async_runtime::spawn(async move {
					tokio::join!(autologin::run(&logins), resume::run(&logins));
				});
				// One small request when a look is due, and the nav says what
				// it found -- fetching it too when `updates.download` says so.
				// After the install, so it finds the kept download settled
				// rather than half taken.
				if check_updates {
					update::daily(updates).await;
				}
			});
			#[cfg(debug_assertions)]
			exit_with_dev_runner(tauri_app.handle().clone());
			tracing::debug!(ms = since_start(), "startup: setup done");
			Ok(())
		})
		.register_asynchronous_uri_scheme_protocol(thumbs::SCHEME, thumbs::serve)
		.register_asynchronous_uri_scheme_protocol(footage::SCHEME, footage::serve)
		.invoke_handler(tauri::generate_handler![
			lava::lava_room,
			widgets::widget_usage,
			widgets::widget_usage_generated_at,
			widgets::widget_installed,
			widgets::widget_install,
			widgets::widget_update,
			widgets::widget_disable,
			widgets::widget_enable,
			widgets::widget_delete,
			commands::subscribe,
			commands::login,
			commands::logout,
			commands::forget_way,
			commands::bar_config,
			commands::check_rapid,
			commands::rapid_games,
			commands::check_map_search,
			commands::reconnect,
			commands::register,
			commands::confirm_agreement,
			commands::name_problem,
			commands::login_wait,
			commands::log_message,
			commands::open_log_dir,
			commands::join_battle,
			commands::leave_battle,
			commands::remembered_battle,
			commands::forget_battle,
			commands::launch,
			commands::say_battle,
			commands::vote,
			commands::set_option,
			commands::join_channel,
			commands::leave_channel,
			commands::say_channel,
			commands::say_private,
			commands::list_channels,
			commands::download_missing,
			commands::recheck_content,
			commands::map_index,
			commands::news,
			commands::mark_news_read,
			commands::warm_map_pictures,
			commands::stop_download,
			commands::cancel_paste,
			commands::ring,
			commands::add_bot,
			commands::set_bot_option,
			commands::update_bot,
			commands::remove_bot,
			commands::set_away,
			commands::activity,
			commands::overlay_active,
			commands::overlay_toggle,
			commands::overlay_painted,
			commands::stop_game,
			commands::quit_all,
			commands::shutdown,
			screen::is_fullscreen,
			screen::toggle_fullscreen,
			boxes::start_boxes,
			boxes::decode_boxes,
			boxes::current_arrangement,
			boxes::encode_boxes,
			boxes::describe_map_option,
			engine::download_engine,
			engine::newer_engine,
			translation::translation_models,
			translation::translation_pack,
			translation::translation_file,
			lan::lan_host,
			lan::lan_start,
			lan::lan_stop,
			lan::lan_status,
			lan::lan_join_address,
			lan::lan_rooms,
			update::app_version,
			update::check_update,
			update::install_update,
			update::resume_update,
			update::kept_update,
			autologin::auto_login,
			autologin::login_holds,
			update::note_trouble,
			resume::note_view,
			resume::note_generation,
			resume::noted_generation,
			resume::rejoined,
			commands::flash_engine,
			commands::engine_in_front,
			commands::engine_has_window,
			commands::remember_played,
			commands::remember_side,
			commands::game_modoptions,
			presets::pve_score,
			presets::pve_hardest_clears,
			presets::pve_listed_scores,
			presets::list_presets,
			presets::chobby_presets_path,
			presets::open_presets_file,
			presets::save_preset,
			presets::preset_from_replay,
			presets::remote_replay_apply,
			presets::skirmish_remote_replay_apply,
			presets::remote_replay_save_preset,
			presets::delete_preset,
			presets::rename_preset,
			presets::plan_preset,
			presets::apply_preset,
			presets::import_presets,
			presets::export_presets,
			game_history::game_history,
			game_history::game_history_scan,
			game_history::game_history_blob,
			game_history::game_history_values,
			game_history::game_history_apply,
			game_history::game_history_save_preset,
			commands::request_game_status,
			commands::remember_channels,
			commands::skirmish_options,
			commands::game_ais,
			commands::newer_game,
			commands::skirmish_open,
			commands::skirmish_close,
			commands::skirmish_act,
			commands::skirmish_launch,
			commands::ai_options,
			commands::skirmish_download_missing,
			commands::skirmish_tweak_send,
			commands::skirmish_tweak_clear,
			boxes::skirmish_start_boxes,
			boxes::skirmish_current_arrangement,
			presets::skirmish_pve_score,
			presets::skirmish_save_preset,
			presets::skirmish_apply_preset,
			game_history::skirmish_game_history_apply,
			commands::list_replays,
			commands::play_replay,
			commands::play_remote_replay,
			commands::friend_action,
			commands::party_action,
			commands::get_settings,
			commands::settings_recovered,
			commands::update_settings,
			commands::has_password,
			commands::kept_usernames,
			commands::clear_password,
			commands::open_settings_file,
			commands::open_data_dir,
			commands::open_maps_dir,
			commands::open_games_dir,
			wrapped::wrapped_season,
			wrapped::wrapped_build_orders,
			wrapped::wrapped_save_begin,
			wrapped::wrapped_save_write,
			wrapped::wrapped_save_finish,
			wrapped::wrapped_save_cancel,
			wrapped::wrapped_show_saved,
			footage::wrapped_footage,
			footage::wrapped_footage_needs,
			footage::wrapped_footage_size,
			footage::wrapped_footage_delete,
			footage::wrapped_engines,
			footage::wrapped_film,
			footage::wrapped_filming,
			footage::wrapped_film_cancel,
			commands::open_replays_dir,
			commands::open_mod_settings_dir,
			commands::run_game_outside_sandbox,
			commands::open_widgets_dir,
			commands::player_files,
			commands::import_player_files,
			commands::open_url,
			commands::newest_commit,
			commands::trust_mods,
			commands::allow_mods_once,
			commands::sandbox_unavailable,
			commands::mod_settings,
			commands::fold_in_mod_settings,
			commands::discard_mod_settings,
			commands::take_seat,
			commands::set_ready,
			commands::set_side,
			commands::release_seat,
			commands::request_private_host,
			commands::host_public,
			commands::host_choices,
			commands::tweak_decode,
			commands::tweak_format,
			commands::tweak_prepare,
			commands::tweak_send,
			commands::tweak_clear,
			commands::tweak_diff,
			commands::tweak_check,
			commands::game_unit_names,
			commands::engine_def_tags,
			commands::tweak_diff_text,
			commands::list_drafts,
			commands::read_draft,
			commands::save_draft,
			commands::delete_draft,
		])
		.build(tauri::generate_context!())
		.expect("building modlobby");
	tracing::debug!(ms = since_start(), "startup: tauri built");
	// The logins the start makes by itself begin here, with the window still
	// to come: it takes about as long to appear as a connection does to open.
	// Not ahead of a kept update, though, whose install `setup` begins.
	if built.state::<update::Staged>().resuming().is_none() {
		let handle = built.handle().clone();
		tauri::async_runtime::spawn(async move {
			autologin::run(&handle).await;
		});
	}
	built.run(|handle, event| {
		// After the window-state plugin has put the window back: a shape it
		// cannot tell from a maximized one is made one, or it is saved and
		// restored as it is on every run after.
		if matches!(event, tauri::RunEvent::Ready)
			&& let Some(window) = handle.get_webview_window("main")
		{
			screen::heal_restored(&window);
		}
		// Before the window-state plugin looks at the window, which it
		// does on `Exit`: closed over a game, the window is in the
		// overlay's shape, and that is not the shape to open in next time.
		if matches!(event, tauri::RunEvent::ExitRequested { .. })
			&& let Some(overlay) = handle.try_state::<std::sync::Arc<overlay::Controller>>()
		{
			overlay.shut_down();
		}
		if !matches!(event, tauri::RunEvent::Exit) {
			return;
		}
		let game_running = engine_running(handle);
		tracing::info!(game_running, "exiting");
		if let Some(app) = handle.try_state::<state::App>() {
			app.update_memory.ended();
		}
		let Some(held) = handle.try_state::<InGameHandle>() else {
			return;
		};
		let Some(mut ingame) = held.lock().expect("in-game").take() else {
			return;
		};
		// Leaving a widget behind that talks to a port nobody answers is
		// harmless — it stops consuming Escape — but tidying up is the
		// whole promise, so it is done on the way out. Not from under a
		// running game, though: the engine asks for the menu archive
		// again when the player quits to it, and finding it gone is a
		// content error in their face.
		if game_running {
			ingame.leave_behind();
		}
		// Dropping is what removes whatever is still tracked.
		drop(ingame);
	});
}

/// Whether a game we launched is still running, asked of the runtime on the
/// way out.
///
/// No answer counts as running: the two files are inert when left behind and
/// harmful when taken from under an engine, so a runtime that has stopped or
/// does not answer in time gets the safe reading.
fn engine_running(handle: &tauri::AppHandle) -> bool {
	let Some(app) = handle.try_state::<state::App>() else {
		return false;
	};
	let client = app.client.clone();
	tauri::async_runtime::block_on(async move {
		let asked =
			tokio::time::timeout(std::time::Duration::from_millis(500), client.engine_pid());
		match asked.await {
			Ok(Ok(pid)) => pid.is_some(),
			Ok(Err(_)) | Err(_) => true,
		}
	})
}
