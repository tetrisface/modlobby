//! Where a modded game lives on this machine, and what a confined engine may
//! touch: its own write directory beside the normal one, the builds of the
//! mods it loads, and a policy over the content it reads.
//!
//! Nothing a mod writes is ever read by an unconfined launch: the mods write
//! directory is never a read directory of a normal one, and what the engine
//! scans for code or content is wiped before every modded launch.

use std::ffi::OsString;
use std::io;
use std::path::{Component, Path, PathBuf};

use sandbox::{CONTENT_SUBDIRS, Network, Policy, Root, scrubbed_env};

/// The two directories of modded play, beside the normal data directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModsLayout {
	/// The one directory a confined engine writes: `<parent>/mods-data`.
	pub write: PathBuf,
	/// Where the builds of pinned mods go, read-only to the engine:
	/// `<parent>/mod-builds`.
	pub builds: PathBuf,
	/// The views a confined engine reads instead of the real data roots:
	/// `<parent>/mods-view/<n>`, each holding only links to one root's
	/// content subdirectories.
	pub views: PathBuf,
	/// The record of every grant made for the container, beside the data
	/// it covers: one per Windows user, whatever config dir is in use.
	pub grants: PathBuf,
	/// What modded games left of the player's settings, kept per set of
	/// mods: `<parent>/mods-settings/<set>/`, read by modlobby alone.
	pub settings: PathBuf,
}

pub fn layout(own_data_dir: &Path) -> ModsLayout {
	let parent = own_data_dir.parent().unwrap_or(own_data_dir);
	ModsLayout {
		write: parent.join("mods-data"),
		builds: parent.join("mod-builds"),
		views: parent.join("mods-view"),
		grants: parent.join("sandbox-grants.json"),
		settings: parent.join("mods-settings"),
	}
}

/// Moves builds of pinned mods out of `write/games`, where modlobby put
/// them before the builds root existed and where an open launch could
/// resolve them by name, into the builds root.
/// `dirs` with the builds root among the read directories, for a content
/// check: never for a launch, where an open engine must not resolve a
/// build by name.
pub fn with_builds(dirs: &content::DataDirs) -> content::DataDirs {
	let builds = layout(&dirs.write).builds;
	let mut dirs = dirs.clone();
	if !dirs.read.contains(&builds) {
		dirs.read.push(builds);
	}
	dirs
}

pub fn adopt_builds(write: &Path, mods: &ModsLayout) -> io::Result<()> {
	let Ok(entries) = std::fs::read_dir(write.join("games")) else {
		return Ok(());
	};
	for entry in entries.filter_map(Result::ok) {
		let name = entry.file_name();
		let Some(text) = name.to_str() else {
			continue;
		};
		if !content::git::is_build_name(text) {
			continue;
		}
		let into = mods.builds.join("games");
		std::fs::create_dir_all(&into)?;
		let target = into.join(&name);
		if target.exists() {
			std::fs::remove_dir_all(entry.path())?;
			continue;
		}
		std::fs::rename(entry.path(), target)?;
	}
	Ok(())
}

/// One real data root as a confined engine sees it: a directory of ours
/// holding a link per content subdirectory the root has, at the same path
/// under it, and nothing else.
/// The engine opens every directory it finds under a root and makes a
/// fatal of one it cannot open; a view has none it cannot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
	pub dir: PathBuf,
	/// The real content directories the links lead to.
	pub subdirs: Vec<PathBuf>,
}

/// The views for `roots`, made afresh under `mods.views`: a root that is
/// missing or has no content subdirectory gets none. The real roots are
/// never written to; only the links are made and removed.
pub fn views(mods: &ModsLayout, roots: impl IntoIterator<Item = PathBuf>) -> io::Result<Vec<View>> {
	views_of(mods, roots, CONTENT_SUBDIRS)
}

/// [`views`] that show only `subdirs` of each root.
pub fn views_of(
	mods: &ModsLayout,
	roots: impl IntoIterator<Item = PathBuf>,
	subdirs: &[&str],
) -> io::Result<Vec<View>> {
	// std's remove_dir_all unlinks a junction rather than descending into it.
	match std::fs::remove_dir_all(&mods.views) {
		Ok(()) => {}
		Err(err) if err.kind() == io::ErrorKind::NotFound => {}
		Err(err) => return Err(err),
	}
	let mut seen: Vec<PathBuf> = Vec::new();
	let mut views = Vec::new();
	for real in roots {
		if seen.contains(&real) || !real.is_dir() {
			continue;
		}
		seen.push(real.clone());
		let shown: Vec<(&str, PathBuf)> = subdirs
			.iter()
			.map(|sub| (*sub, content_dir(&real, sub)))
			.filter(|(_, target)| target.is_dir())
			.collect();
		if shown.is_empty() {
			continue;
		}
		let dir = mods.views.join(views.len().to_string());
		for (sub, target) in &shown {
			let at = under(&dir, sub);
			std::fs::create_dir_all(at.parent().expect("a view entry is under the view"))?;
			show(&at, target)?;
		}
		let subdirs = shown.into_iter().map(|(_, target)| target).collect();
		views.push(View { dir, subdirs });
	}
	Ok(views)
}

/// A view for a launch trusted with its mods: `games/` holding a link to
/// each of `builds` and nothing else, so an open engine reading it can
/// resolve exactly the lobby's builds -- never the builds root, where the
/// host's start script could name any build ever made. Remade every launch.
pub fn trusted_view(mods: &ModsLayout, builds: &[PathBuf]) -> io::Result<PathBuf> {
	let dir = mods.views.join("trusted");
	// std's remove_dir_all unlinks a link rather than descending into it.
	match std::fs::remove_dir_all(&dir) {
		Ok(()) => {}
		Err(err) if err.kind() == io::ErrorKind::NotFound => {}
		Err(err) => return Err(err),
	}
	let games = dir.join("games");
	std::fs::create_dir_all(&games)?;
	for build in builds {
		let name = build
			.file_name()
			.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "a build with no name"))?;
		link(&games.join(name), build)?;
	}
	Ok(dir)
}

/// `root`'s content directory `sub`, at its target when the directory is
/// itself a link: a grant stops at a link, so it belongs on the directory.
pub(crate) fn content_dir(root: &Path, sub: &str) -> PathBuf {
	let dir = under(root, sub);
	match std::fs::read_link(&dir) {
		Ok(target) => folded(&dir.parent().unwrap_or(root).join(target)),
		Err(_) => dir,
	}
}

/// `sub`, spelled with `/`, under `dir` with the platform's separators.
fn under(dir: &Path, sub: &str) -> PathBuf {
	sub.split('/')
		.fold(dir.to_path_buf(), |path, part| path.join(part))
}

/// One entry of a real content directory: itself, or a link and where it
/// says it leads.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Entry {
	Plain,
	Link(PathBuf),
}

/// Where each entry of `dir` is shown from when the directory holds a link:
/// a plain entry at itself, a link at its target, read against `dir` as the
/// file system reads it. `None` when no entry is a link: the directory is
/// then linked whole.
fn each_entry(dir: &Path, entries: Vec<(OsString, Entry)>) -> Option<Vec<(OsString, PathBuf)>> {
	if !entries
		.iter()
		.any(|(_, entry)| matches!(entry, Entry::Link(_)))
	{
		return None;
	}
	let shown = entries
		.into_iter()
		.map(|(name, entry)| {
			let target = match entry {
				Entry::Plain => dir.join(&name),
				Entry::Link(target) => folded(&dir.join(target)),
			};
			(name, target)
		})
		.collect();
	Some(shown)
}

/// `path` with its `.` and `..` folded away, lexically, as a link's relative
/// target is read against the directory the link is in.
fn folded(path: &Path) -> PathBuf {
	let mut out = PathBuf::new();
	for component in path.components() {
		match component {
			Component::ParentDir => {
				out.pop();
			}
			Component::CurDir => {}
			other => out.push(other),
		}
	}
	out
}

/// Makes `at` show the real content directory `real`: one link to the whole
/// directory, unless it holds a link, when `at` is a directory of links, one
/// per entry at its own target. A relative link resolves against the path it
/// is reached by, so through a link to the whole directory it would lead
/// nowhere (the BAR launcher's dev mode makes `games/BYAR-Chobby.sdd` one).
/// A link to nothing is left out.
fn show(at: &Path, real: &Path) -> io::Result<()> {
	let mut entries = Vec::new();
	for entry in std::fs::read_dir(real)? {
		let entry = entry?;
		let kind = if entry.file_type()?.is_symlink() {
			Entry::Link(std::fs::read_link(entry.path())?)
		} else {
			Entry::Plain
		};
		entries.push((entry.file_name(), kind));
	}
	let Some(each) = each_entry(real, entries) else {
		return link(at, real);
	};
	std::fs::create_dir_all(at)?;
	for (name, target) in each {
		let shown = at.join(&name);
		if target.is_dir() {
			link(&shown, &target)?;
		} else if target.is_file() {
			link_file(&shown, &target)?;
		} else {
			tracing::warn!(entry = %shown.display(), target = %target.display(), "a link to nothing, left out of the view");
		}
	}
	Ok(())
}

#[cfg(windows)]
fn link(at: &Path, target: &Path) -> io::Result<()> {
	junction::create(target, at)
}

/// A hard link where the volume allows one, else a symbolic link, which
/// needs Developer Mode or admin; a file that can be neither is left out.
#[cfg(windows)]
fn link_file(at: &Path, target: &Path) -> io::Result<()> {
	if std::fs::hard_link(target, at).is_ok() {
		return Ok(());
	}
	if let Err(err) = std::os::windows::fs::symlink_file(target, at) {
		tracing::warn!(entry = %at.display(), %err, "a file that cannot be linked, left out of the view");
	}
	Ok(())
}

#[cfg(not(windows))]
fn link_file(at: &Path, target: &Path) -> io::Result<()> {
	std::os::unix::fs::symlink(target, at)
}

#[cfg(not(windows))]
fn link(at: &Path, target: &Path) -> io::Result<()> {
	std::os::unix::fs::symlink(target, at)
}

/// The directories that survive a reset of the mods write directory, each
/// as a directory and nothing else: what the engine writes for the player
/// (replays, screenshots) or for itself, and never reads as code.
pub const KEPT_DIRS: &[&str] = &["cache", "demos", "fontcache", "screenshots"];
/// The files that survive, each as a file and nothing else.
pub const KEPT_FILES: &[&str] = &["infolog.txt", "uikeys.txt"];

/// Removes everything from `write` but [`KEPT_DIRS`] and [`KEPT_FILES`],
/// and a keeper that is not of its kind; makes the directory when it is
/// not there yet. An allowlist, because the engine reads code from paths
/// no list of ours would name (`LuaIntro`, a raw-first `VFS.Include`), and
/// a mod can create anything under any name.
pub fn reset(write: &Path) -> io::Result<()> {
	std::fs::create_dir_all(write)?;
	for entry in std::fs::read_dir(write)? {
		let entry = entry?;
		let name = entry.file_name();
		let name = name.to_string_lossy();
		let is_dir = entry.file_type()?.is_dir();
		let keep = (is_dir
			&& KEPT_DIRS
				.iter()
				.any(|kept| kept.eq_ignore_ascii_case(&name)))
			|| (!is_dir
				&& KEPT_FILES
					.iter()
					.any(|kept| kept.eq_ignore_ascii_case(&name)));
		if keep {
			continue;
		}
		if is_dir {
			std::fs::remove_dir_all(entry.path())?;
		} else {
			std::fs::remove_file(entry.path())?;
		}
	}
	Ok(())
}

/// What the config pins over the player's values. Sockets off is the one
/// thing between mod Lua and the network while the container has it; the
/// keys are read-only to Lua, and the engine refuses `io.open` on a file of
/// this name, so the file is rewritten before every launch all the same.
pub const PINNED: &[(&str, &str)] = &[
	("LuaSocketEnabled", "0"),
	("TCPAllowConnect", ""),
	("TCPAllowListen", ""),
	("UDPAllowListen", ""),
];

/// Writes `<write>/springsettings.cfg` afresh with [`PINNED`] and the
/// borderless keys over the player's settings: `theirs` when the last game
/// of the same mods left some, else those read from `data_dirs`, fitted to
/// [`recoil::window_mode::edge_line`] on `edge_on`. Where it is.
pub fn write_config(
	mods: &ModsLayout,
	data_dirs: &[&Path],
	engine_version: &str,
	theirs: Option<&str>,
	edge_on: &[recoil::window_mode::Display],
) -> io::Result<PathBuf> {
	let path = mods.write.join("springsettings.cfg");
	let text = match theirs {
		Some(theirs) => recoil::window_mode::config_text_over(theirs, PINNED),
		None => recoil::window_mode::config_text(data_dirs, engine_version, PINNED),
	};
	std::fs::write(&path, recoil::window_mode::edge_line(&text, edge_on))?;
	Ok(path)
}

/// The player's files a modded game may have, besides their own widgets and
/// their widget configs ([`seed`]): their hotkeys, BAR's keybind profiles
/// and blueprints, which the game reads as data. Never the settings file,
/// which [`write_config`] makes.
const SEEDED: &[&str] = &[
	"uikeys.txt",
	"LuaUI/Config/keybind_profiles.json",
	"LuaUI/Config/blueprints.json",
];
/// The player's own widgets, copied whole: they run in their open games
/// with more rights than the sandbox gives.
const WIDGETS: &str = "LuaUI/Widgets";
/// Where a widget handler keeps its config, one `<game>.lua` per game.
const WIDGET_CONFIGS: &str = "LuaUI/Config";

/// A file in the mods write directory that says the game runs inside the
/// sandbox, for Lua that behaves differently there. Written after every
/// reset, so an open game never sees it.
pub const CONFINED_MARK: &str = "modlobby-confined";

/// Copies into the mods write directory, from the player's data directory,
/// what a modded game may have of theirs: [`SEEDED`], their widgets, and of
/// each widget handler config what [`crate::modsettings::widgets::carried`]
/// admits -- which widgets are on and their plain settings, never chat
/// history. One-way, before every launch: nothing a modded game writes
/// comes back by itself.
pub fn seed(mods: &ModsLayout, from: &Path) -> io::Result<()> {
	for name in SEEDED {
		let source = from.join(name);
		if !source.is_file() {
			continue;
		}
		let target = mods.write.join(name);
		if let Some(parent) = target.parent() {
			std::fs::create_dir_all(parent)?;
		}
		std::fs::copy(&source, target)?;
	}
	copy_tree(&from.join(WIDGETS), &mods.write.join(WIDGETS))?;
	let Ok(configs) = std::fs::read_dir(from.join(WIDGET_CONFIGS)) else {
		return Ok(());
	};
	for entry in configs {
		let entry = entry?;
		let path = entry.path();
		if !path.is_file() || path.extension().is_none_or(|ext| ext != "lua") {
			continue;
		}
		let Ok(text) = std::fs::read_to_string(&path) else {
			continue;
		};
		let config = match crate::modsettings::lua::read(&text) {
			Ok(config) => config,
			Err(why) => {
				tracing::warn!(file = %path.display(), %why, "a widget config is not data; none of it carried");
				continue;
			}
		};
		let carried = crate::modsettings::widgets::carried(&config);
		let target = mods.write.join(WIDGET_CONFIGS).join(entry.file_name());
		if let Some(parent) = target.parent() {
			std::fs::create_dir_all(parent)?;
		}
		std::fs::write(target, crate::modsettings::lua::write(&carried))?;
	}
	Ok(())
}

/// Every file under `from`, copied under `to`; nothing when `from` is not a
/// directory.
fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
	if !from.is_dir() {
		return Ok(());
	}
	std::fs::create_dir_all(to)?;
	for entry in std::fs::read_dir(from)? {
		let entry = entry?;
		let target = to.join(entry.file_name());
		if entry.file_type()?.is_dir() {
			copy_tree(&entry.path(), &target)?;
		} else {
			std::fs::copy(entry.path(), target)?;
		}
	}
	Ok(())
}

/// What a confined engine may touch for this launch: the engine's own
/// directory to execute, each view listable with its content directories
/// readable, and the mods write directory to write. The probe adds its own
/// small directory on top (`probe::ensure`).
pub fn policy(
	engine: &recoil::EngineLayout,
	views: &[View],
	mods: &ModsLayout,
	network: Network,
	grants_file: PathBuf,
) -> Policy {
	let mut exe_dirs = vec![engine.bin.clone()];
	if engine.content != engine.bin {
		exe_dirs.push(engine.content.clone());
	}
	let roots = views
		.iter()
		.map(|view| Root {
			dir: view.dir.clone(),
			subdirs: view.subdirs.clone(),
		})
		.collect();
	Policy {
		exe_dirs,
		roots,
		write: mods.write.clone(),
		read_only: Vec::new(),
		network,
		env: scrubbed_env(std::env::vars_os()),
		grants_file,
		profile: sandbox::Profile::Mods,
	}
}

/// Whether a start script might load mutators: any mention of a mutator
/// key, however it is spelled, laid out or commented. The engine's own
/// parser skips comments before a key and loads what it finds, so a script
/// we cannot read with certainty is treated as modded.
pub fn loads_mutators(script: &str) -> bool {
	script.to_ascii_lowercase().contains("mutator")
}

#[cfg(test)]
mod tests {
	use super::*;

	fn touch(path: &Path) {
		std::fs::create_dir_all(path.parent().unwrap()).unwrap();
		std::fs::write(path, b"x").unwrap();
	}

	#[test]
	fn the_layout_sits_beside_the_normal_data_dir() {
		let mods = layout(Path::new("C:/u/AppData/Local/modlobby/data"));
		assert_eq!(
			mods.write,
			PathBuf::from("C:/u/AppData/Local/modlobby/mods-data")
		);
		assert_eq!(
			mods.builds,
			PathBuf::from("C:/u/AppData/Local/modlobby/mod-builds")
		);
	}

	#[test]
	fn the_reset_removes_what_the_engine_scans_and_keeps_the_rest() {
		let dir = tempfile::tempdir().unwrap();
		let write = dir.path().join("mods-data");
		for rel in [
			"LuaUI/Widgets/x.lua",
			"games/a.sdd/modinfo.lua",
			"maps/m.sd7",
			"cache/ArchiveCache22.lua",
			"demos/d.sdfz",
			"infolog.txt",
			"springsettings.cfg",
			"uikeys.txt",
		] {
			touch(&write.join(rel));
		}
		reset(&write).unwrap();
		assert!(!write.join("LuaUI").exists());
		assert!(!write.join("games").exists());
		assert!(!write.join("maps").exists());
		assert!(
			!write.join("springsettings.cfg").exists(),
			"written afresh after the reset"
		);
		assert!(write.join("cache/ArchiveCache22.lua").is_file());
		assert!(write.join("demos/d.sdfz").is_file());
		assert!(write.join("infolog.txt").is_file());
		assert!(write.join("uikeys.txt").is_file());
	}

	#[test]
	fn a_reset_of_a_dir_that_does_not_exist_yet_creates_it() {
		let dir = tempfile::tempdir().unwrap();
		let write = dir.path().join("mods-data");
		reset(&write).unwrap();
		assert!(write.is_dir());
	}

	#[test]
	fn the_config_pins_sockets_off_and_borderless_over_the_players_values() {
		let dir = tempfile::tempdir().unwrap();
		let theirs = dir.path().join("data");
		std::fs::create_dir_all(&theirs).unwrap();
		std::fs::write(
			theirs.join("springsettings.cfg"),
			"LuaSocketEnabled = 1\nFullscreen = 1\nname = ann\nMaxParticles = 5000\n",
		)
		.unwrap();
		let mods = layout(&theirs);
		std::fs::create_dir_all(&mods.write).unwrap();
		let config = write_config(&mods, &[&theirs], "2026.09.01", None, &[]).unwrap();
		assert_eq!(config, mods.write.join("springsettings.cfg"));
		let text = std::fs::read_to_string(&config).unwrap();
		let value = |key: &str| {
			text.lines()
				.find_map(|line| line.split_once('=').filter(|(k, _)| k.trim() == key))
				.map(|(_, v)| v.trim().to_owned())
		};
		assert_eq!(value("LuaSocketEnabled").as_deref(), Some("0"));
		assert_eq!(value("TCPAllowConnect").as_deref(), Some(""));
		assert_eq!(value("Fullscreen").as_deref(), Some("0"));
		assert_eq!(value("WindowBorderless").as_deref(), Some("1"));
		assert_eq!(
			value("MaxParticles").as_deref(),
			Some("5000"),
			"their other settings carry over"
		);
	}

	#[test]
	fn the_config_is_written_afresh_every_time() {
		let dir = tempfile::tempdir().unwrap();
		let mods = layout(&dir.path().join("data"));
		std::fs::create_dir_all(&mods.write).unwrap();
		std::fs::write(
			mods.write.join("springsettings.cfg"),
			"LuaSocketEnabled = 1\n",
		)
		.unwrap();
		write_config(&mods, &[], "2026.09.01", None, &[]).unwrap();
		let text = std::fs::read_to_string(mods.write.join("springsettings.cfg")).unwrap();
		assert!(text.contains("LuaSocketEnabled = 0"), "{text}");
		assert!(!text.contains("LuaSocketEnabled = 1"), "{text}");
	}

	#[test]
	fn the_seed_copies_hotkeys_and_never_the_widget_configs() {
		let dir = tempfile::tempdir().unwrap();
		let theirs = dir.path().join("data");
		touch(&theirs.join("uikeys.txt"));
		touch(&theirs.join("springsettings.cfg"));
		touch(&theirs.join("LuaUI/Config/BYAR.lua"));
		let mods = layout(&theirs);
		std::fs::create_dir_all(&mods.write).unwrap();
		seed(&mods, &theirs).unwrap();
		assert!(mods.write.join("uikeys.txt").is_file());
		assert!(
			!mods.write.join("LuaUI").exists(),
			"BYAR.lua holds chat history"
		);
		assert!(
			!mods.write.join("springsettings.cfg").exists(),
			"the config is written, not seeded"
		);
	}

	fn engine_in(dir: &Path) -> recoil::EngineLayout {
		recoil::EngineLayout {
			bin: dir.join("engine/2026.09.01"),
			content: dir.join("engine/2026.09.01"),
			frameworks: None,
		}
	}

	#[test]
	fn a_missing_root_is_left_out_of_the_policy() {
		let dir = tempfile::tempdir().unwrap();
		let data = dir.path().join("data");
		std::fs::create_dir_all(data.join("games")).unwrap();
		let mods = layout(&data);
		let views = views(&mods, [data.clone(), dir.path().join("gone")]).unwrap();
		let policy = policy(
			&engine_in(dir.path()),
			&views,
			&mods,
			sandbox::Network::None,
			dir.path().join("g.json"),
		);
		assert_eq!(policy.roots.len(), 1);
		assert_eq!(policy.roots[0].subdirs, vec![data.join("games")]);
		assert!(
			policy.roots[0].dir.starts_with(&mods.views),
			"the engine reads the view, not the root"
		);
	}

	/// The BAR launcher's dev mode links `games/BYAR-Chobby.sdd` to a checkout
	/// by a relative path. A relative link resolves against the path it is
	/// reached by, so through a link to the whole directory it points at
	/// nothing; such a directory is shown entry by entry, each at its own
	/// target, and a link to nothing is left out.
	#[cfg(windows)]
	#[test]
	fn a_content_dir_with_a_relative_link_is_viewed_entry_by_entry() {
		let dir = tempfile::tempdir().unwrap();
		let data = dir.path().join("install").join("data");
		let games = data.join("games");
		touch(&games.join("Beyond-All-Reason.sdd").join("modinfo.lua"));
		touch(&games.join("extra.sdz"));
		touch(
			&dir.path()
				.join("checkout")
				.join("BYAR-Chobby")
				.join("modinfo.lua"),
		);
		// Three up from `games`: data, install, then the temp dir.
		if let Err(err) = std::os::windows::fs::symlink_dir(
			"..\\..\\..\\checkout\\BYAR-Chobby",
			games.join("BYAR-Chobby.sdd"),
		) {
			eprintln!("skipped: a symbolic link needs Developer Mode or admin here: {err}");
			return;
		}
		std::os::windows::fs::symlink_dir("..\\nowhere", games.join("Gone.sdd")).unwrap();
		let mods = layout(&dir.path().join("own").join("deeper").join("data"));
		let views = views(&mods, [data.clone()]).unwrap();
		let shown = views[0].dir.join("games");
		assert!(
			shown.join("BYAR-Chobby.sdd").join("modinfo.lua").is_file(),
			"a relative link is shown at its own target"
		);
		assert!(
			shown
				.join("Beyond-All-Reason.sdd")
				.join("modinfo.lua")
				.is_file()
		);
		assert!(shown.join("extra.sdz").is_file(), "a file is shown too");
		assert!(
			!shown.join("Gone.sdd").exists(),
			"a link to nothing is left out"
		);
		assert_eq!(
			views[0].subdirs,
			vec![games.clone()],
			"the grants still cover the real directory"
		);
	}

	/// A plain entry is shown at itself, a link at where it leads, a
	/// relative link's target read from the directory the link is in. A
	/// directory with no link in it is linked whole.
	#[test]
	fn a_views_entries_resolve_links_against_the_real_directory() {
		let games = Path::new("C:/i/data/games");
		// `D:/…` is relative on Unix, where it would join onto `games`.
		let absolute = if cfg!(windows) {
			"D:/elsewhere/Abs"
		} else {
			"/elsewhere/Abs"
		};
		let entries = vec![
			(OsString::from("Beyond-All-Reason.sdd"), Entry::Plain),
			(
				OsString::from("BYAR-Chobby.sdd"),
				Entry::Link(PathBuf::from("../../checkout/BYAR-Chobby")),
			),
			(
				OsString::from("Abs.sdd"),
				Entry::Link(PathBuf::from(absolute)),
			),
		];
		assert_eq!(
			each_entry(games, entries),
			Some(vec![
				(
					OsString::from("Beyond-All-Reason.sdd"),
					PathBuf::from("C:/i/data/games/Beyond-All-Reason.sdd")
				),
				(
					OsString::from("BYAR-Chobby.sdd"),
					PathBuf::from("C:/i/checkout/BYAR-Chobby")
				),
				(OsString::from("Abs.sdd"), PathBuf::from(absolute)),
			])
		);
		assert_eq!(
			each_entry(games, vec![(OsString::from("a.sdd"), Entry::Plain)]),
			None,
			"no link: the directory is linked whole"
		);
	}

	#[test]
	fn a_root_contributes_only_the_content_subdirs_it_has() {
		let dir = tempfile::tempdir().unwrap();
		let data = dir.path().join("data");
		std::fs::create_dir_all(data.join("games")).unwrap();
		std::fs::create_dir_all(data.join("pool")).unwrap();
		std::fs::create_dir_all(data.join("LuaMenu/Config")).unwrap();
		let mods = layout(&data);
		let views = views(&mods, [data.clone()]).unwrap();
		let policy = policy(
			&engine_in(dir.path()),
			&views,
			&mods,
			sandbox::Network::None,
			dir.path().join("g.json"),
		);
		assert_eq!(
			policy.roots[0].subdirs,
			vec![data.join("games"), data.join("pool")]
		);
	}

	/// Players keep widgets in the install they started with, the BAR
	/// launcher's above all: a view shows them, and nothing else of `LuaUI`.
	#[test]
	fn a_view_shows_the_roots_widgets_and_nothing_else_of_luaui() {
		let dir = tempfile::tempdir().unwrap();
		let data = dir.path().join("install").join("data");
		touch(&data.join("LuaUI").join("Widgets").join("w.lua"));
		touch(&data.join("LuaUI").join("Config").join("BYAR.lua"));
		let mods = layout(&dir.path().join("own").join("data"));
		let views = views(&mods, [data.clone()]).unwrap();
		let shown = views[0].dir.join("LuaUI");
		assert!(shown.join("Widgets").join("w.lua").is_file());
		assert!(
			!shown.join("Config").exists(),
			"BYAR.lua holds chat history"
		);
		assert_eq!(views[0].subdirs, vec![data.join("LuaUI").join("Widgets")]);
	}

	/// A widgets folder that is itself a link -- to a checkout, by a
	/// relative path -- is shown and granted at its target: a grant stops at
	/// a link.
	#[cfg(windows)]
	#[test]
	fn a_linked_widgets_folder_is_viewed_at_its_target() {
		let dir = tempfile::tempdir().unwrap();
		let data = dir.path().join("install").join("data");
		let checkout = dir.path().join("checkout").join("Widgets");
		touch(&checkout.join("w.lua"));
		std::fs::create_dir_all(data.join("LuaUI")).unwrap();
		// Three up from `LuaUI`: data, install, then the temp dir.
		if let Err(err) = std::os::windows::fs::symlink_dir(
			"..\\..\\..\\checkout\\Widgets",
			data.join("LuaUI").join("Widgets"),
		) {
			eprintln!("skipped: a symbolic link needs Developer Mode or admin here: {err}");
			return;
		}
		let mods = layout(&dir.path().join("own").join("deeper").join("data"));
		let views = views(&mods, [data.clone()]).unwrap();
		assert!(
			views[0]
				.dir
				.join("LuaUI")
				.join("Widgets")
				.join("w.lua")
				.is_file()
		);
		assert_eq!(views[0].subdirs, vec![checkout]);
	}

	#[test]
	fn the_policy_writes_only_the_mods_dir_and_reads_the_builds() {
		let dir = tempfile::tempdir().unwrap();
		let data = dir.path().join("data");
		std::fs::create_dir_all(&data).unwrap();
		let mods = layout(&data);
		std::fs::create_dir_all(mods.builds.join("games")).unwrap();
		let views = views(&mods, [data.clone(), mods.builds.clone()]).unwrap();
		let policy = policy(
			&engine_in(dir.path()),
			&views,
			&mods,
			sandbox::Network::Outbound,
			dir.path().join("g.json"),
		);
		assert_eq!(policy.write, mods.write);
		assert!(
			policy
				.roots
				.iter()
				.any(|root| root.subdirs == vec![mods.builds.join("games")])
		);
		assert_eq!(policy.network, sandbox::Network::Outbound);
		assert!(
			policy
				.exe_dirs
				.contains(&dir.path().join("engine/2026.09.01"))
		);
	}

	#[test]
	fn a_script_loading_mutators_is_recognised_however_it_is_spelled() {
		assert!(loads_mutators(
			"[game]\n{\n\tMutator0 = github-x-y.sdd;\n}\n"
		));
		assert!(loads_mutators("[GAME]{mutator0=x;}"));
		assert!(
			loads_mutators("[game]\n{\n\tmutator1=x;\n}\n"),
			"any mutator key counts: the engine, not our parser, decides what loads"
		);
		assert!(!loads_mutators("[game]\n{\n\tgametype = BAR;\n}\n"));
	}

	/// The engine's own parser skips comments before a key and loads what
	/// it finds; a script we cannot read with certainty is treated as modded.
	#[test]
	fn a_script_that_might_load_mutators_counts_as_modded() {
		assert!(loads_mutators("[game]{/*x*/mutator0=github-a-b-c.sdd;}"));
		assert!(loads_mutators(
			"[game]\n{\n\t// mutator0 = x;\n\tgametype = g;\n}\n"
		));
		assert!(
			loads_mutators("[game]\n{\n\tMUTATOR1=x;\n}\n"),
			"any mutator key at all"
		);
		assert!(!loads_mutators(
			"[game]\n{\n\tgametype = Beyond All Reason;\n}\n"
		));
	}

	#[test]
	fn the_layout_keeps_the_grants_record_beside_the_mods_dir() {
		let mods = layout(Path::new("C:/u/AppData/Local/modlobby/data"));
		assert_eq!(
			mods.grants,
			PathBuf::from("C:/u/AppData/Local/modlobby/sandbox-grants.json")
		);
	}

	/// Only what is known to be safe survives a reset: a mod can create a
	/// directory under any name, and the engine reads code from paths no
	/// list of ours would name (`LuaIntro`, a raw-first `VFS.Include`).
	#[test]
	fn the_reset_keeps_only_the_allowed_entries_and_fixes_their_kind() {
		let dir = tempfile::tempdir().unwrap();
		let write = dir.path().join("mods-data");
		for rel in [
			"LuaIntro/main.lua",
			"Terraform Brush/x.lua",
			"cache/ArchiveCache22.lua",
			"demos/d.sdfz",
			"fontcache/f.bin",
			"screenshots/screen00001.png",
			"infolog.txt",
			"uikeys.txt",
			"springsettings.cfg",
			"modlobby-ingame.txt",
			"ruins_blueprints_temp.txt",
		] {
			touch(&write.join(rel));
		}
		// A file where a kept directory belongs, planted to break the next reset.
		std::fs::remove_dir_all(write.join("demos")).unwrap();
		std::fs::write(write.join("demos"), b"not a dir").unwrap();
		reset(&write).unwrap();
		let mut left: Vec<String> = std::fs::read_dir(&write)
			.unwrap()
			.map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
			.collect();
		left.sort();
		assert_eq!(
			left,
			vec![
				"cache",
				"fontcache",
				"infolog.txt",
				"screenshots",
				"uikeys.txt"
			]
		);
		assert!(write.join("cache/ArchiveCache22.lua").is_file());
		assert!(
			!write.join("demos").exists(),
			"a file in a directory's place is gone"
		);
	}

	/// Builds made before the builds root existed sit in the normal write
	/// dir's `games/`, where an open launch could resolve them by name.
	#[test]
	fn builds_left_in_the_write_dir_are_moved_into_the_builds_root() {
		let dir = tempfile::tempdir().unwrap();
		let data = dir.path().join("data");
		let stray = data
			.join("games")
			.join("github-owner-repo-0123456789ab.sdd");
		touch(&stray.join("modinfo.lua"));
		touch(
			&data
				.join("games")
				.join("Some Game v1.sdd")
				.join("modinfo.lua"),
		);
		let mods = layout(&data);
		adopt_builds(&data, &mods).unwrap();
		assert!(!stray.exists());
		assert!(
			mods.builds
				.join("games")
				.join("github-owner-repo-0123456789ab.sdd")
				.join("modinfo.lua")
				.is_file()
		);
		assert!(
			data.join("games").join("Some Game v1.sdd").is_dir(),
			"a game is not a build"
		);
	}

	/// A content check sees the builds root; asking twice adds it once.
	#[test]
	fn with_builds_adds_the_builds_root_once() {
		let dir = tempfile::tempdir().unwrap();
		let dirs = content::DataDirs::only(dir.path().join("data"));
		let once = with_builds(&dirs);
		let twice = with_builds(&once);
		assert_eq!(once.read, [layout(&dirs.write).builds]);
		assert_eq!(twice.read, once.read);
		assert!(!dirs.read.iter().any(|read| read.ends_with("mod-builds")));
	}

	/// What a modded game gets of the player's LuaUI: their own widgets,
	/// which widgets are on and each widget's plain settings; never chat
	/// history, and never the other files in the config directory.
	#[test]
	fn the_seed_carries_the_players_widgets_their_selection_and_plain_settings() {
		let dir = tempfile::tempdir().unwrap();
		let data = dir.path().join("data");
		let mods = layout(&data);
		for (rel, text) in [
			("uikeys.txt", "bind esc quitmenu"),
			("LuaUI/Widgets/gui_metal_tracker.lua", "-- tracker"),
			("LuaUI/Widgets/lib/helper.lua", "-- helper"),
			(
				"LuaUI/Config/BYAR.lua",
				"-- Widget Custom data and order, order = 0 disabled widget\nreturn {\n\tallowUserWidgets = true,\n\tdata = {\n\t\tChat = {\n\t\t\tinputHistory = {\n\t\t\t\t\"hello everyone\",\n\t\t\t},\n\t\t\torgLinesPacked = \"0|secret line\",\n\t\t},\n\t\t[\"Commander Name Tags\"] = {\n\t\t\tnameScaling = true,\n\t\t},\n\t},\n\torder = {\n\t\t[\"API Builder Queue\"] = 130,\n\t\t[\"API LOS Combiner GL4\"] = 0,\n\t\tChat = 7,\n\t},\n}\n",
			),
			(
				"LuaUI/Config/keybind_profiles.json",
				"{\"active\": \"mine\"}",
			),
			("LuaUI/Config/blueprints.json", "[]"),
			("LuaUI/Config/pip_history.bin", "bin"),
		] {
			let path = data.join(rel);
			std::fs::create_dir_all(path.parent().unwrap()).unwrap();
			std::fs::write(path, text).unwrap();
		}
		std::fs::create_dir_all(&mods.write).unwrap();
		seed(&mods, &data).unwrap();
		let read = |rel: &str| std::fs::read_to_string(mods.write.join(rel)).ok();
		assert_eq!(read("uikeys.txt").as_deref(), Some("bind esc quitmenu"));
		assert_eq!(
			read("LuaUI/Widgets/gui_metal_tracker.lua").as_deref(),
			Some("-- tracker")
		);
		assert_eq!(
			read("LuaUI/Widgets/lib/helper.lua").as_deref(),
			Some("-- helper")
		);
		let byar = read("LuaUI/Config/BYAR.lua").expect("the config is carried");
		assert!(byar.contains("Chat = 7,"), "{byar}");
		assert!(byar.contains("nameScaling = true,"), "{byar}");
		assert!(!byar.contains("secret line"), "{byar}");
		assert!(!byar.contains("inputHistory"), "{byar}");
		assert_eq!(
			read("LuaUI/Config/keybind_profiles.json").as_deref(),
			Some("{\"active\": \"mine\"}"),
			"BAR's keybind profiles are the player's, as data"
		);
		assert_eq!(read("LuaUI/Config/blueprints.json").as_deref(), Some("[]"));
		assert!(read("LuaUI/Config/pip_history.bin").is_none());
	}

	/// A player with no LuaUI yet is seeded nothing, not an error.
	#[test]
	fn the_seed_is_fine_without_any_luaui() {
		let dir = tempfile::tempdir().unwrap();
		let data = dir.path().join("data");
		let mods = layout(&data);
		std::fs::create_dir_all(&mods.write).unwrap();
		seed(&mods, &data).unwrap();
		assert!(!mods.write.join("LuaUI").exists());
	}

	/// A widget config that is not data -- a call planted in it, a value no
	/// literal holds -- carries nothing, not even which widgets are on.
	#[test]
	fn a_widget_config_that_is_not_data_carries_nothing() {
		let dir = tempfile::tempdir().unwrap();
		let data = dir.path().join("data");
		let mods = layout(&data);
		let path = data.join("LuaUI/Config/BYAR.lua");
		std::fs::create_dir_all(path.parent().unwrap()).unwrap();
		std::fs::write(
			&path,
			"return {
	order = {
		Chat = 7,
	},
	data = {
		x = f(),
	},
}
",
		)
		.unwrap();
		std::fs::create_dir_all(&mods.write).unwrap();
		seed(&mods, &data).unwrap();
		assert!(!mods.write.join("LuaUI/Config/BYAR.lua").exists());
	}
}
