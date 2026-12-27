//! Which in-game files a launch writes, and where, as the settings say.
//!
//! Armed once the control socket is up, and again whenever the settings
//! change, so switching the overlay, in-game Escape or the data directory
//! takes hold at the next game rather than the next start.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use lobby_runtime::launch::LaunchFiles;

use super::{Actions, InGame, menu, watch_file, widget};

/// What the settings ask of the in-game files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
	/// The write directory they go in; `None` where no data directory is found.
	pub dir: Option<PathBuf>,
	/// The Escape widget.
	pub widget: bool,
	/// The menu archive, for BAR's in-game "Lobby" button.
	pub menu: bool,
	/// The edge line, which the menu keeps during a game. Windows only, as the
	/// line is.
	pub edge_line: bool,
}

impl Wanted {
	/// The menu archive buys BAR's in-game "Lobby" button, and what that
	/// button does is raise the overlay -- so it is only worth launching with
	/// where the overlay is on to be raised. The same goes for the widget: its
	/// file channel gets no "no" back, so with the overlay off it could only
	/// swallow Escape.
	pub fn of(settings: &settings::Settings) -> Self {
		let overlay = settings.overlay.enabled;
		Self {
			// The widget goes in the directory we write; the engine reads
			// `LuaUI/Widgets` from every data directory it is given.
			dir: lobby_runtime::launch::data_dirs(settings.paths.data_dir.clone())
				.map(|dirs| dirs.write),
			widget: overlay && settings.overlay.in_game_escape,
			menu: overlay,
			edge_line: cfg!(windows) && overlay && settings.overlay.edge_line,
		}
	}

	/// The directory, where anything is to go in it.
	fn armed_dir(&self) -> Option<&Path> {
		self.dir.as_deref().filter(|_| self.widget || self.menu)
	}
}

/// The in-game files as last armed, and what arms them again.
pub struct Arming {
	held: crate::InGameHandle,
	client: lobby_runtime::Client,
	actions: Arc<dyn Actions>,
	armed: tokio::sync::Mutex<Armed>,
}

#[derive(Default)]
struct Armed {
	/// `None` until the control socket is up and has been armed.
	wanted: Option<Wanted>,
	/// The polls of the in-game file under `wanted`'s directory.
	watches: Vec<tokio::task::JoinHandle<()>>,
}

impl Arming {
	pub fn new(
		held: crate::InGameHandle,
		client: lobby_runtime::Client,
		actions: Arc<dyn Actions>,
	) -> Self {
		Self {
			held,
			client,
			actions,
			armed: tokio::sync::Mutex::default(),
		}
	}

	/// Hands the next launch the files `settings` ask for. Nothing until the
	/// control socket is up, which arms it then.
	pub async fn arm(&self, settings: &settings::Settings) {
		let wanted = Wanted::of(settings);
		let mut armed = self.armed.lock().await;
		if armed.wanted.as_ref() == Some(&wanted) {
			return;
		}
		let (files, file_token) = {
			let mut held = self.held.lock().expect("in-game");
			let Some(ingame) = held.as_mut() else {
				return;
			};
			let files = rearm(ingame, &wanted, menu::engine_running_anywhere);
			(files, ingame.file_token.clone())
		};
		if armed.wanted.as_ref().and_then(Wanted::armed_dir) != wanted.armed_dir() {
			for watch in armed.watches.drain(..) {
				watch.abort();
			}
			if let Some(dir) = wanted.armed_dir() {
				armed.watches = watches(dir, &file_token, &self.actions);
			}
		}
		// Handed over, not written: a lobby beside this one may share the
		// directory, and a game has to ask the lobby that launched it, so its
		// launch is what writes them.
		let _ = self.client.set_launch_files(files).await;
		let menu = wanted
			.armed_dir()
			.filter(|_| wanted.menu)
			.map(|dir| recoil::MenuArchive {
				name: menu::menu_name(),
				dir: menu::dir(dir),
			});
		let _ = self.client.set_menu_archive(menu).await;
		tracing::info!(
			dir = ?wanted.dir,
			widget = wanted.widget,
			menu = wanted.menu,
			"in-game files armed"
		);
		armed.wanted = Some(wanted);
	}
}

/// The files a launch writes for `wanted`, once what this run put in for the
/// last arming is taken back out: no longer wanted, or wanted elsewhere.
fn rearm(ingame: &mut InGame, wanted: &Wanted, engine_running: impl Fn() -> bool) -> LaunchFiles {
	ingame.uninstall_with(engine_running);
	wanted
		.armed_dir()
		.map(|dir| ingame.launch_files(dir, wanted.widget, wanted.menu, wanted.edge_line))
		.unwrap_or_default()
}

/// Where the socket does not answer -- a user widget has none since BAR
/// #9547, and a game inside the sandbox none at all -- the Escape widget and
/// the menu's Lobby button append to a file in the write directory of the
/// game: the open one or the mods one, both watched here under a token of the
/// file's own (the socket's must never be readable inside the sandbox).
fn watches(
	dir: &Path,
	file_token: &str,
	actions: &Arc<dyn Actions>,
) -> Vec<tokio::task::JoinHandle<()>> {
	let mods = lobby_runtime::mods::layout(dir);
	[dir, mods.write.as_path()]
		.into_iter()
		.map(|write_dir| {
			watch_file(
				widget::file(write_dir),
				file_token.to_owned(),
				menu::main_file(&menu::dir(dir)),
				actions.clone(),
			)
		})
		.collect()
}

#[cfg(test)]
mod tests {
	use super::super::tests::{a_run, launch_from};
	use super::*;

	fn wanted(dir: &Path, widget: bool, menu: bool) -> Wanted {
		Wanted {
			dir: Some(dir.to_owned()),
			widget,
			menu,
			edge_line: false,
		}
	}

	#[test]
	fn escape_switched_off_takes_this_runs_widget_back_out() {
		let home = tempfile::tempdir().unwrap();
		let mut ingame = a_run(4242, "abc", "filesecret");
		let (widget_file, menu_dir) = launch_from(&mut ingame, home.path());

		let files = rearm(&mut ingame, &wanted(home.path(), false, true), || false);

		assert!(!widget_file.exists(), "the widget a launch wrote is gone");
		assert!(
			!files
				.open
				.iter()
				.any(|(path, _)| path.ends_with("modlobby_escape.lua")),
			"and the next launch writes none"
		);
		assert!(
			files
				.open
				.iter()
				.any(|(path, _)| path.ends_with("main.lua"))
		);
		// Taken out and handed over again: the next launch puts it back.
		assert!(!menu_dir.exists());
	}

	#[test]
	fn a_moved_data_directory_takes_the_files_along() {
		let (old, new) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
		let mut ingame = a_run(4242, "abc", "filesecret");
		let (widget_file, _) = launch_from(&mut ingame, old.path());

		let files = rearm(&mut ingame, &wanted(new.path(), true, true), || false);
		lobby_runtime::launch::write_files(new.path(), &files.open).unwrap();

		assert!(!widget_file.exists());
		assert!(widget::path(new.path()).is_file());
	}

	#[test]
	fn the_overlay_switched_off_hands_a_launch_nothing() {
		let home = tempfile::tempdir().unwrap();
		let mut ingame = a_run(4242, "abc", "filesecret");
		let (widget_file, menu_dir) = launch_from(&mut ingame, home.path());

		let files = rearm(&mut ingame, &wanted(home.path(), false, false), || false);

		assert_eq!(files, LaunchFiles::default());
		assert!(!widget_file.exists());
		assert!(!menu_dir.exists());
	}
}
