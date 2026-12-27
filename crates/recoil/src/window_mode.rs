//! Whether a game can be covered by another window, and what to do when it
//! cannot — without touching a file the user did not give us.
//!
//! An always-on-top window sits over a borderless game and loses to an
//! exclusive-fullscreen one, which takes the display mode with it. The engine's
//! own defaults are `Fullscreen = true`, `WindowBorderless = false`
//! (`GlobalRendering.cpp:73-74`) — exclusive — while BAR ships the opposite in
//! `springsettings.cfg:31,102`. So in practice the answer is usually already
//! the good one, and this whole module stays out of the way.
//!
//! When it is not, the fix is a launch flag, not an edit. `--config <file>` is
//! exclusive: `ConfigHandler::Instantiate` uses it *instead of* the default
//! locations (`ConfigHandler.cpp:420-422`), and `writableSource` is
//! `locations.front()` (`:87`), so the engine both reads and writes only that
//! file. Handing it a copy of our own leaves the user's `springsettings.cfg`
//! untouched — including by the engine, which otherwise rewrites it on the way
//! out. Someone trying modlobby and going back to Chobby finds their settings
//! exactly as they left them.
//!
//! The command line cannot do it alone: `--window` is inert, because
//! `SetFullScreen` assigns `fullScreen` twice and the second line discards the
//! flag (`GlobalRendering.cpp:1417-1418`). There is no environment variable —
//! the engine reads `SPRING_DATADIR` and `SPRING_ISOLATED`, and nothing that
//! reaches an individual config key.

use std::path::{Path, PathBuf};

/// How the engine will open its window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowMode {
	/// A window, bordered or not. Another window can cover it.
	Windowed,
	/// Borderless full-screen — what BAR ships, and what the overlay wants.
	Borderless,
	/// A real display-mode change. Nothing reliably sits on top of this.
	Exclusive,
}

impl WindowMode {
	/// Whether an always-on-top window can be expected to cover the game.
	pub fn can_be_covered(self) -> bool {
		!matches!(self, WindowMode::Exclusive)
	}
}

/// The engine's config cascade, most specific first.
///
/// `ConfigLocater::GetDefaultLocations` walks the data directories in the
/// engine's own order — the write dir, then each read-only one — and in each
/// prefers the versioned file to the plain one (`ConfigLocater.cpp:54-58,84-92`).
/// The first definition of a key wins (`ConfigHandler.cpp:415-434`), so a key
/// the write dir never mentions is still settled by another lobby's install
/// read beside it.
fn candidates(data_dirs: &[&Path], engine_version: &str) -> Vec<PathBuf> {
	let mut paths = Vec::new();
	for dir in data_dirs {
		if !engine_version.is_empty() {
			paths.push(dir.join(format!("springsettings-{engine_version}.cfg")));
		}
		paths.push(dir.join("springsettings.cfg"));
	}
	paths
}

/// The `key = value` a config line carries, or `None` for a blank or a comment.
///
/// One definition of the engine's line grammar, because three things need it —
/// reading a key, rewriting one, and copying a whole file — and a config we
/// parse one way and rewrite another is a config we corrupt.
pub fn setting(line: &str) -> Option<(&str, &str)> {
	let line = line.trim();
	if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
		return None;
	}
	let (name, value) = line.split_once('=')?;
	Some((name.trim(), value.trim()))
}

/// Reads `key = value` the way the engine's config does: first definition
/// wins, `#` and `//` are comments, whitespace is not significant.
fn value_of(text: &str, key: &str) -> Option<String> {
	text.lines()
		.filter_map(setting)
		.find(|(name, _)| name.eq_ignore_ascii_case(key))
		.map(|(_, value)| value.to_owned())
}

fn truthy(value: &str) -> bool {
	!matches!(value.trim(), "0" | "false" | "False" | "")
}

/// How an engine reading `data_dirs`, write dir first, is configured to open
/// its window.
pub fn window_mode(data_dirs: &[&Path], engine_version: &str) -> WindowMode {
	let mut fullscreen = None;
	let mut borderless = None;

	for path in candidates(data_dirs, engine_version) {
		let Ok(text) = std::fs::read_to_string(&path) else {
			continue;
		};
		// First file to define a key wins, so only fill what is still unknown.
		if fullscreen.is_none() {
			fullscreen = value_of(&text, "Fullscreen").map(|value| truthy(&value));
		}
		if borderless.is_none() {
			borderless = value_of(&text, "WindowBorderless").map(|value| truthy(&value));
		}
	}

	// The engine's own defaults when a key is absent everywhere.
	let fullscreen = fullscreen.unwrap_or(true);
	let borderless = borderless.unwrap_or(false);

	match (fullscreen, borderless) {
		(true, _) => WindowMode::Exclusive,
		(false, true) => WindowMode::Borderless,
		(false, false) => WindowMode::Windowed,
	}
}

/// Rewrites `text` so each key holds the wanted value, touching nothing else.
///
/// The first definition of a key is the one the engine reads, so that is the
/// one rewritten; later definitions of the same key are dropped rather than
/// left to contradict it. A key the file never mentions is appended.
pub fn set_keys(text: &str, wanted: &[(&str, &str)]) -> String {
	let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
	let mut written = vec![false; wanted.len()];
	let mut out: Vec<String> = Vec::new();

	for line in text.lines() {
		let name = setting(line).map(|(name, _)| name);

		match wanted
			.iter()
			.position(|(key, _)| name.is_some_and(|name| name.eq_ignore_ascii_case(key)))
		{
			Some(index) if written[index] => {} // a later definition; the engine ignores it
			Some(index) => {
				let (key, value) = wanted[index];
				out.push(format!("{key} = {value}"));
				written[index] = true;
			}
			None => out.push(line.to_owned()),
		}
	}

	for (index, (key, value)) in wanted.iter().enumerate() {
		if !written[index] {
			out.push(format!("{key} = {value}"));
		}
	}

	let mut text = out.join(newline);
	text.push_str(newline);
	text
}

/// The user's settings as the engine would resolve them, flattened into one
/// file's worth of text.
///
/// `--config` is exclusive, so a copy has to carry everything, not just the
/// keys we care about. Later files contribute only the keys earlier ones did
/// not mention, which is the cascade's own first-definition-wins rule.
fn flattened(data_dirs: &[&Path], engine_version: &str) -> String {
	let mut seen: Vec<String> = Vec::new();
	let mut out: Vec<String> = Vec::new();

	for path in candidates(data_dirs, engine_version) {
		let Ok(text) = std::fs::read_to_string(&path) else {
			continue;
		};
		for line in text.lines() {
			let Some((name, _)) = setting(line) else {
				continue;
			};
			let name = name.to_ascii_lowercase();
			if seen.contains(&name) {
				continue;
			}
			seen.push(name);
			out.push(line.trim().to_owned());
		}
	}

	out.push(String::new());
	out.join("\n")
}

/// What the copy pins: the mode, and where a borderless window goes.
///
/// The engine's own recipe for a borderless window is `Fullscreen = 0`,
/// `WindowBorderless = 1`, `WindowPosX = 0`, `WindowPosY = 0`
/// (`GlobalRendering.cpp:73-74,83-84`). Its default `WindowPosY` is 32 — room for a
/// title bar a borderless window does not have — and the window is then
/// clamped to what is left of the screen (`GetWindowPosSizeBounded`): 32 px
/// down, 32 px short, and the taskbar over the bottom. A position they set
/// themselves is kept, since that is how the game stays on the monitor they
/// chose.
///
/// A full-screen setup also gets the display's size, `0` to the engine
/// (`GetCfgWinRes`): its windowed keys hold whatever some earlier window
/// left there, and a borderless window short of the display has the
/// taskbar over its bottom edge.
fn pinned(theirs: &str) -> Vec<(&'static str, &'static str)> {
	let mut keys = vec![("Fullscreen", "0"), ("WindowBorderless", "1")];
	keys.extend(
		["WindowPosX", "WindowPosY"]
			.into_iter()
			.filter(|key| value_of(theirs, key).is_none())
			.map(|key| (key, "0")),
	);
	if value_of(theirs, "Fullscreen").is_none_or(|value| truthy(&value)) {
		keys.extend([("XResolutionWindowed", "0"), ("YResolutionWindowed", "0")]);
	}
	keys
}

/// A display, in the desktop's pixels, where the engine places its window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Display {
	pub x: i32,
	pub y: i32,
	pub width: i32,
	pub height: i32,
}

/// `copy` with a borderless window that would cover a display fitted one
/// column short of it, at its corner; anything else, or anything at all with
/// no `displays`, as it was.
///
/// On some displays every switch away from a game whose picture covers the
/// display exactly goes black for a second or more, and one column short it
/// never does. The lobby then stretches the window, but not the picture, over
/// that column, so the taskbar still hides (`overlay::edge` in the app).
pub fn edge_line(copy: &str, displays: &[Display]) -> String {
	let number = |key: &str| value_of(copy, key).and_then(|value| value.parse::<i32>().ok());
	let borderless = value_of(copy, "Fullscreen").is_some_and(|value| !truthy(&value))
		&& value_of(copy, "WindowBorderless").is_some_and(|value| truthy(&value));
	// The engine's defaults: `GlobalRendering.cpp`'s `WindowPosX/Y` configs.
	let (x, y) = (
		number("WindowPosX").unwrap_or(0),
		number("WindowPosY").unwrap_or(32),
	);
	let (width, height) = (
		number("XResolutionWindowed").unwrap_or(0),
		number("YResolutionWindowed").unwrap_or(0),
	);
	if !borderless {
		return copy.to_owned();
	}
	// The saved place goes stale (another main display, a window put back a
	// pixel off), so a window of a display's size, or a column narrower, is
	// that display's, the one whose corner is nearest the saved place first.
	let off = |display: &&Display| display.x.abs_diff(x).max(display.y.abs_diff(y));
	let sized = displays
		.iter()
		.filter(|display| {
			(width == display.width || width + 1 == display.width) && height == display.height
		})
		.min_by_key(off);
	// A size of 0 is the display's own (`GetCfgWinRes`).
	let covers = |display: &&Display| {
		width <= 0 || height <= 0 || (width >= display.width && height >= display.height)
	};
	let Some(display) = sized.or_else(|| {
		displays
			.iter()
			.find(|display| off(display) <= 1 && covers(display))
	}) else {
		return copy.to_owned();
	};
	let (x, y) = (display.x.to_string(), display.y.to_string());
	let width = (display.width - 1).to_string();
	let height = display.height.to_string();
	set_keys(
		copy,
		&[
			("WindowPosX", &x),
			("WindowPosY", &y),
			("XResolutionWindowed", &width),
			("YResolutionWindowed", &height),
		],
	)
}

/// The player's settings flattened into one file's worth of text, with the
/// borderless keys pinned and `extra` pinned on top: a config to launch an
/// engine with that carries everything else of theirs.
pub fn config_text(data_dirs: &[&Path], engine_version: &str, extra: &[(&str, &str)]) -> String {
	config_text_over(&flattened(data_dirs, engine_version), extra)
}

/// [`config_text`] over settings already in hand as one file's text, rather
/// than read from the data directories: what a modded game left behind,
/// say, with the same keys pinned over it.
pub fn config_text_over(theirs: &str, extra: &[(&str, &str)]) -> String {
	let mut keys = pinned(theirs);
	let more: Vec<(&str, &str)> = extra
		.iter()
		.filter(|(key, _)| !keys.iter().any(|(held, _)| held.eq_ignore_ascii_case(key)))
		.copied()
		.collect();
	keys.extend(more);
	set_keys(theirs, &keys)
}

/// The player's settings as an open launch resolves them, flattened into one
/// file for `--config`, with the borderless keys pinned only when the
/// overlay needs them, as an open launch would: what a sandboxed BAR runs
/// on, since a confined engine reads nothing but that one file.
///
/// With only the engine's defaults below the copy, a key set to its default
/// would be deleted from it rather than written, and the change lost on the
/// way back to their own file; `StoreDefaultSettings` keeps it written.
pub fn settings_copy(data_dirs: &[&Path], engine_version: &str, borderless: bool) -> String {
	let theirs = flattened(data_dirs, engine_version);
	let mut keys = if borderless {
		pinned(&theirs)
	} else {
		Vec::new()
	};
	keys.push(("StoreDefaultSettings", "1"));
	set_keys(&theirs, &keys)
}

/// Where modlobby keeps the config it launches with, and what seeded it.
fn ours(config_dir: &Path) -> (PathBuf, PathBuf) {
	(
		config_dir.join("springsettings.cfg"),
		config_dir.join("springsettings.seed.cfg"),
	)
}

/// A config file to launch with that gets the game borderless, and fitted to
/// [`edge_line`] on `displays`, leaving the user's own alone. `None` when their
/// settings already give that.
///
/// The seed records the copy as first written. While that is still what would
/// be written now, the copy is left as the engine last wrote it — so a graphics
/// option changed inside a modlobby-launched game survives the next launch.
/// When it is not, because their settings changed or what is pinned did, the
/// copy is made afresh: a change made in Chobby is the more recent word on the
/// subject.
pub fn borderless_config(
	data_dirs: &[&Path],
	engine_version: &str,
	config_dir: &Path,
	displays: &[Display],
) -> std::io::Result<Option<PathBuf>> {
	let theirs = flattened(data_dirs, engine_version);
	let fresh = if window_mode(data_dirs, engine_version).can_be_covered() {
		let fitted = edge_line(&theirs, displays);
		if fitted == theirs {
			return Ok(None);
		}
		fitted
	} else {
		edge_line(&set_keys(&theirs, &pinned(&theirs)), displays)
	};

	let (config, seed) = ours(config_dir);

	let unchanged = std::fs::read_to_string(&seed).is_ok_and(|last| last == fresh);
	if unchanged && config.is_file() {
		return Ok(Some(config));
	}

	std::fs::create_dir_all(config_dir)?;
	std::fs::write(&seed, &fresh)?;
	std::fs::write(&config, &fresh)?;
	Ok(Some(config))
}

#[cfg(test)]
mod tests {
	use super::*;

	fn dir() -> tempfile::TempDir {
		tempfile::tempdir().unwrap()
	}

	#[test]
	fn a_copy_pins_borderless_only_when_asked() {
		let home = dir();
		std::fs::write(
			home.path().join("springsettings.cfg"),
			"Fullscreen = 1\nXResolution = 2560\n",
		)
		.unwrap();
		let dirs = [home.path()];
		let plain = settings_copy(&dirs, "2026.07.03", false);
		assert!(plain.contains("Fullscreen = 1"), "{plain}");
		assert!(plain.contains("XResolution = 2560"), "{plain}");
		assert!(!plain.contains("WindowBorderless"), "{plain}");
		let borderless = settings_copy(&dirs, "2026.07.03", true);
		assert!(borderless.contains("Fullscreen = 0"), "{borderless}");
		assert!(borderless.contains("WindowBorderless = 1"), "{borderless}");
		assert!(borderless.contains("XResolution = 2560"), "{borderless}");
	}

	#[test]
	fn what_bar_ships_can_be_covered() {
		let home = dir();
		std::fs::write(
			home.path().join("springsettings.cfg"),
			"Fullscreen = 0\nWindowBorderless = 1\n",
		)
		.unwrap();
		assert_eq!(
			window_mode(&[home.path()], "2026.07.04"),
			WindowMode::Borderless
		);
		assert!(window_mode(&[home.path()], "2026.07.04").can_be_covered());
	}

	#[test]
	fn no_config_at_all_is_the_engines_default_which_cannot_be_covered() {
		let home = dir();
		// `Fullscreen` defaults to true in the engine, so the honest answer for
		// a machine that has never run the game is "exclusive".
		assert_eq!(
			window_mode(&[home.path()], "2026.07.04"),
			WindowMode::Exclusive
		);
		assert!(!window_mode(&[home.path()], "2026.07.04").can_be_covered());
	}

	#[test]
	fn the_versioned_file_wins_where_it_speaks() {
		let home = dir();
		std::fs::write(
			home.path().join("springsettings.cfg"),
			"Fullscreen = 1\nWindowBorderless = 0\n",
		)
		.unwrap();
		std::fs::write(
			home.path().join("springsettings-2026.07.04.cfg"),
			"Fullscreen = 0\n",
		)
		.unwrap();

		// The versioned file settles `Fullscreen`; the plain one still answers
		// for `WindowBorderless`, which it did not mention.
		assert_eq!(
			window_mode(&[home.path()], "2026.07.04"),
			WindowMode::Windowed
		);
		// And a different engine version does not read that file at all.
		assert_eq!(
			window_mode(&[home.path()], "2025.01.01"),
			WindowMode::Exclusive
		);
	}

	/// modlobby writes to a directory of its own and reads the other lobbies'
	/// installs beside it, and so does the engine: a fresh write dir with no
	/// window keys still opens the way the BAR install next to it says.
	#[test]
	fn a_key_the_write_dir_leaves_out_is_settled_by_the_install_beside_it() {
		let write = dir();
		let bar = dir();
		let mine = dir();
		std::fs::write(write.path().join("springsettings.cfg"), "Shadows = 1\n").unwrap();
		std::fs::write(
			bar.path().join("springsettings.cfg"),
			"Fullscreen = 0\nWindowBorderless = 1\n",
		)
		.unwrap();

		let dirs = [write.path(), bar.path()];
		assert_eq!(window_mode(&dirs, ""), WindowMode::Borderless);
		assert_eq!(
			borderless_config(&dirs, "", mine.path(), &[]).unwrap(),
			None,
			"the engine would already open borderless; a copy would only lose keys"
		);
	}

	#[test]
	fn the_copy_carries_the_install_beside_it_and_the_write_dir_wins() {
		let write = dir();
		let bar = dir();
		let mine = dir();
		std::fs::write(
			write.path().join("springsettings.cfg"),
			"Fullscreen = 1\nShadows = 1\n",
		)
		.unwrap();
		std::fs::write(
			bar.path().join("springsettings.cfg"),
			"Shadows = 4\nMSAALevel = 4\n",
		)
		.unwrap();

		let config = borderless_config(&[write.path(), bar.path()], "", mine.path(), &[])
			.unwrap()
			.unwrap();
		let copy = std::fs::read_to_string(config).unwrap();
		assert!(copy.contains("Shadows = 1"), "the write dir spoke first");
		assert!(
			copy.contains("MSAALevel = 4"),
			"and the install filled the rest"
		);
	}

	#[test]
	fn comments_and_spacing_are_read_the_way_the_engine_reads_them() {
		let home = dir();
		std::fs::write(
			home.path().join("springsettings.cfg"),
			"# a comment\n// another\n\n   Fullscreen=0   \nWINDOWBORDERLESS = true\n",
		)
		.unwrap();
		assert_eq!(window_mode(&[home.path()], ""), WindowMode::Borderless);
	}

	#[test]
	fn the_first_definition_of_a_key_is_the_one_that_counts() {
		let home = dir();
		std::fs::write(
			home.path().join("springsettings.cfg"),
			"Fullscreen = 0\nWindowBorderless = 1\nFullscreen = 1\n",
		)
		.unwrap();
		assert_eq!(window_mode(&[home.path()], ""), WindowMode::Borderless);
	}

	#[test]
	fn nothing_is_launched_with_when_the_settings_already_work() {
		let home = dir();
		let mine = dir();
		std::fs::write(
			home.path().join("springsettings.cfg"),
			"Fullscreen = 0\nWindowBorderless = 1\n",
		)
		.unwrap();

		let config = borderless_config(&[home.path()], "2026.07.04", mine.path(), &[]).unwrap();
		assert_eq!(config, None, "no copy, no flag, nothing to explain");
		assert!(!mine.path().join("springsettings.cfg").exists());
	}

	#[test]
	fn the_copy_carries_their_settings_and_never_touches_their_file() {
		let home = dir();
		let mine = dir();
		let theirs = home.path().join("springsettings.cfg");
		let original = "Fullscreen = 1\r\nVSync = 2\r\nShadows = 1\r\n";
		std::fs::write(&theirs, original).unwrap();

		let config = borderless_config(&[home.path()], "2026.07.04", mine.path(), &[])
			.unwrap()
			.expect("a config to launch with");

		let copy = std::fs::read_to_string(&config).unwrap();
		assert!(copy.contains("Fullscreen = 0"));
		assert!(copy.contains("WindowBorderless = 1"));
		assert!(copy.contains("VSync = 2"), "and everything else they set");
		assert!(copy.contains("Shadows = 1"));

		// The whole point: going back to Chobby finds it as they left it.
		assert_eq!(std::fs::read_to_string(&theirs).unwrap(), original);
	}

	/// The engine's default `WindowPosY` is 32, and a borderless window placed
	/// there is clamped 32 px short: the game opens shifted down with the
	/// taskbar over its bottom edge.
	#[test]
	fn the_copy_puts_the_borderless_window_in_the_corner() {
		let home = dir();
		let mine = dir();
		std::fs::write(home.path().join("springsettings.cfg"), "Fullscreen = 1\n").unwrap();

		let config = borderless_config(&[home.path()], "", mine.path(), &[])
			.unwrap()
			.unwrap();
		let copy = std::fs::read_to_string(config).unwrap();
		assert!(copy.contains("WindowPosX = 0"));
		assert!(copy.contains("WindowPosY = 0"));
	}

	/// Full-screen, the window is the display's size, whatever size the
	/// windowed keys still hold from some earlier window: BAR's "Window
	/// 3840 × 2160" leaves 2134 on a 4K display, the title bar taken off. A
	/// borderless window that size stops short of the bottom edge, and the
	/// taskbar stays up over the game. A borderless window they sized
	/// themselves keeps its size.
	#[test]
	fn a_full_screen_setup_gets_the_displays_size() {
		let full_screen =
			"Fullscreen = 1\nXResolutionWindowed = 3840\nYResolutionWindowed = 2134\n";
		let copy = config_text_over(full_screen, &[]);
		assert!(copy.contains("XResolutionWindowed = 0"), "{copy}");
		assert!(copy.contains("YResolutionWindowed = 0"), "{copy}");
		assert!(!copy.contains("2134"), "{copy}");

		let theirs = "Fullscreen = 0\nWindowBorderless = 1\nYResolutionWindowed = 1000\n";
		let copy = config_text_over(theirs, &[]);
		assert!(copy.contains("YResolutionWindowed = 1000"), "{copy}");
	}

	const FOUR_K_RIGHT: Display = Display {
		x: 2560,
		y: 0,
		width: 3840,
		height: 2160,
	};
	const PRIMARY: Display = Display {
		x: 0,
		y: 0,
		width: 2560,
		height: 1440,
	};

	/// A borderless window covering its display is fitted one column short of
	/// the display it is placed on: the picture must not cover the display
	/// exactly, or switching away from the game goes black on some displays.
	#[test]
	fn the_edge_line_fits_a_covering_window_one_column_short_of_its_display() {
		let pinned = config_text_over("Fullscreen = 1\nWindowPosX = 2560\nWindowPosY = 0\n", &[]);
		let fitted = edge_line(&pinned, &[PRIMARY, FOUR_K_RIGHT]);
		assert!(fitted.contains("XResolutionWindowed = 3839"), "{fitted}");
		assert!(fitted.contains("YResolutionWindowed = 2160"), "{fitted}");
		assert!(fitted.contains("WindowPosX = 2560"), "{fitted}");

		let mine = "Fullscreen = 0\nWindowBorderless = 1\nWindowPosX = 0\nWindowPosY = 0\n\
			XResolutionWindowed = 2560\nYResolutionWindowed = 1440\n";
		let fitted = edge_line(mine, &[PRIMARY, FOUR_K_RIGHT]);
		assert!(fitted.contains("XResolutionWindowed = 2559"), "{fitted}");
	}

	/// The engine saves its window's place on the desktop, which goes stale:
	/// making another display the main one moves every display's corner, and a
	/// window put back by hand can land a pixel off. A window of a display's
	/// size goes back to that display's corner, or the lobby never stretches it
	/// and the taskbar stays up.
	#[test]
	fn the_edge_line_puts_a_window_of_a_displays_size_in_its_corner() {
		let saved = |x: i32| {
			format!(
				"Fullscreen = 0\nWindowBorderless = 1\nWindowPosX = {x}\nWindowPosY = 0\n\
				XResolutionWindowed = 3839\nYResolutionWindowed = 2160\n"
			)
		};
		let four_k_main = Display {
			x: 0,
			..FOUR_K_RIGHT
		};
		let left = Display {
			x: -2560,
			..PRIMARY
		};
		for x in [1, 2560] {
			let fitted = edge_line(&saved(x), &[four_k_main, left]);
			assert!(fitted.contains("WindowPosX = 0\n"), "{fitted}");
			assert!(fitted.contains("XResolutionWindowed = 3839"), "{fitted}");
		}
		for x in [0, 1] {
			let fitted = edge_line(&saved(x), &[PRIMARY, FOUR_K_RIGHT]);
			assert!(fitted.contains("WindowPosX = 2560\n"), "{fitted}");
			assert!(fitted.contains("XResolutionWindowed = 3839"), "{fitted}");
		}
	}

	/// Moved to another display with Win+Shift+Arrow, a stretched window is
	/// saved a pixel up and left of that display's corner. It covers the display
	/// all the same, and belongs to the one whose corner is nearest: a pixel off
	/// can be on the display beside it, or on none.
	#[test]
	fn the_edge_line_takes_a_place_a_pixel_off_a_corner_for_that_corner() {
		let left = Display {
			x: -2560,
			..PRIMARY
		};
		let full_screen = |x: i32| {
			config_text_over(
				&format!("Fullscreen = 1\nWindowPosX = {x}\nWindowPosY = -1\n"),
				&[],
			)
		};
		let sized = |x: i32| {
			set_keys(
				&full_screen(x),
				&[
					("XResolutionWindowed", "2560"),
					("YResolutionWindowed", "1440"),
				],
			)
		};
		for (saved, corner) in [(-2561, -2560), (-1, 0)] {
			for copy in [full_screen(saved), sized(saved)] {
				let fitted = edge_line(&copy, &[left, PRIMARY]);
				assert!(
					fitted.contains(&format!("WindowPosX = {corner}\n")),
					"{fitted}"
				);
				assert!(fitted.contains("WindowPosY = 0\n"), "{fitted}");
				assert!(fitted.contains("XResolutionWindowed = 2559"), "{fitted}");
			}
		}
	}

	/// Only a borderless window that covers its display is touched: a window
	/// they sized or placed themselves, an exclusive full screen, and every
	/// copy when the setting is off are left exactly as they were.
	#[test]
	fn the_edge_line_leaves_every_other_window_alone() {
		let cases = [
			"Fullscreen = 0\nWindowBorderless = 1\nWindowPosX = 2560\nWindowPosY = 0\n\
				XResolutionWindowed = 1920\nYResolutionWindowed = 1080\n",
			"Fullscreen = 0\nWindowBorderless = 1\nWindowPosX = 2600\nWindowPosY = 40\n",
			"Fullscreen = 1\nWindowBorderless = 0\nWindowPosX = 2560\nWindowPosY = 0\n",
			"Fullscreen = 0\nWindowBorderless = 0\nWindowPosX = 2560\nWindowPosY = 0\n",
		];
		for copy in cases {
			assert_eq!(edge_line(copy, &[PRIMARY, FOUR_K_RIGHT]), copy);
		}
		let covering = config_text_over("Fullscreen = 1\n", &[]);
		assert_eq!(edge_line(&covering, &[]), covering);
	}

	/// Settings that already give a borderless full screen need no copy of
	/// ours, until the edge line asks for a size they do not have.
	#[test]
	fn a_borderless_setup_gets_a_copy_only_for_the_edge_line() {
		let home = dir();
		let mine = dir();
		std::fs::write(
			home.path().join("springsettings.cfg"),
			"Fullscreen = 0\nWindowBorderless = 1\nWindowPosX = 0\nWindowPosY = 0\n",
		)
		.unwrap();
		assert_eq!(
			borderless_config(&[home.path()], "", mine.path(), &[]).unwrap(),
			None
		);

		let config = borderless_config(&[home.path()], "", mine.path(), &[PRIMARY])
			.unwrap()
			.unwrap();
		let copy = std::fs::read_to_string(config).unwrap();
		assert!(copy.contains("XResolutionWindowed = 2559"), "{copy}");
		assert!(copy.contains("YResolutionWindowed = 1440"), "{copy}");
	}

	/// A sandboxed engine reads only the copy, so the engine's defaults are
	/// all that sits below it, and a key set back to its default is deleted
	/// instead of written (`ConfigHandlerImpl::SetString`). The write-back
	/// then never sees the change: BAR's Borderless sets `Fullscreen = 1`,
	/// the default, and the next game opened windowed again.
	#[test]
	fn the_sandbox_copy_keeps_a_key_set_to_the_engines_default() {
		let home = dir();
		std::fs::write(home.path().join("springsettings.cfg"), "Fullscreen = 0\n").unwrap();
		for borderless in [false, true] {
			let copy = settings_copy(&[home.path()], "", borderless);
			assert!(copy.contains("StoreDefaultSettings = 1"), "{copy}");
		}
	}

	/// A second monitor to the left sits at a negative X; a position they set
	/// is which monitor they play on, not something to correct.
	#[test]
	fn a_window_position_they_chose_is_kept() {
		let home = dir();
		let mine = dir();
		std::fs::write(
			home.path().join("springsettings.cfg"),
			"Fullscreen = 1\nWindowPosX = -2560\nWindowPosY = 0\n",
		)
		.unwrap();

		let config = borderless_config(&[home.path()], "", mine.path(), &[])
			.unwrap()
			.unwrap();
		let copy = std::fs::read_to_string(config).unwrap();
		assert!(copy.contains("WindowPosX = -2560"));
		assert_eq!(copy.matches("WindowPosX").count(), 1);
	}

	#[test]
	fn the_versioned_file_is_what_gets_copied_when_it_is_what_the_engine_reads() {
		let home = dir();
		let mine = dir();
		std::fs::write(
			home.path().join("springsettings.cfg"),
			"Fullscreen = 0\nVSync = 2\n",
		)
		.unwrap();
		std::fs::write(
			home.path().join("springsettings-2026.07.04.cfg"),
			"Fullscreen = 1\n",
		)
		.unwrap();

		let config = borderless_config(&[home.path()], "2026.07.04", mine.path(), &[])
			.unwrap()
			.expect("the versioned file forces fullscreen, so a copy is needed");

		let copy = std::fs::read_to_string(config).unwrap();
		assert_eq!(copy.matches("Fullscreen").count(), 1);
		assert!(copy.contains("Fullscreen = 0"));
		// The plain file still contributes the keys the versioned one is silent
		// about, exactly as the engine's cascade would.
		assert!(copy.contains("VSync = 2"));
	}

	#[test]
	fn a_setting_changed_inside_a_game_survives_the_next_launch() {
		let home = dir();
		let mine = dir();
		std::fs::write(home.path().join("springsettings.cfg"), "Fullscreen = 1\n").unwrap();

		let config = borderless_config(&[home.path()], "", mine.path(), &[])
			.unwrap()
			.unwrap();
		// The engine writes to the file it was handed; pretend it did.
		std::fs::write(
			&config,
			"Fullscreen = 0\nWindowBorderless = 1\nShadows = 2\n",
		)
		.unwrap();

		let again = borderless_config(&[home.path()], "", mine.path(), &[])
			.unwrap()
			.unwrap();
		assert_eq!(again, config);
		assert!(
			std::fs::read_to_string(&again)
				.unwrap()
				.contains("Shadows = 2"),
			"reseeding here would silently undo what they changed in-game"
		);
	}

	#[test]
	fn changing_a_setting_in_chobby_is_the_more_recent_word_and_wins() {
		let home = dir();
		let mine = dir();
		let theirs = home.path().join("springsettings.cfg");
		std::fs::write(&theirs, "Fullscreen = 1\nShadows = 1\n").unwrap();

		let config = borderless_config(&[home.path()], "", mine.path(), &[])
			.unwrap()
			.unwrap();
		assert!(
			std::fs::read_to_string(&config)
				.unwrap()
				.contains("Shadows = 1")
		);

		std::fs::write(&theirs, "Fullscreen = 1\nShadows = 3\n").unwrap();
		let again = borderless_config(&[home.path()], "", mine.path(), &[])
			.unwrap()
			.unwrap();

		let copy = std::fs::read_to_string(&again).unwrap();
		assert!(copy.contains("Shadows = 3"));
		assert!(copy.contains("Fullscreen = 0"), "and still borderless");
	}

	/// A copy an earlier modlobby wrote — seeded from their settings verbatim,
	/// pinning only the mode — is what left the window 32 px down. It must be
	/// made afresh without them having to find and delete it.
	#[test]
	fn a_copy_made_by_an_older_recipe_is_made_afresh() {
		let home = dir();
		let mine = dir();
		let theirs = "Fullscreen = 1\n";
		std::fs::write(home.path().join("springsettings.cfg"), theirs).unwrap();
		let (config, seed) = ours(mine.path());
		std::fs::write(&seed, theirs).unwrap();
		std::fs::write(
			&config,
			"Fullscreen = 0\nWindowBorderless = 1\nYResolutionWindowed = 1408\n",
		)
		.unwrap();

		borderless_config(&[home.path()], "", mine.path(), &[])
			.unwrap()
			.unwrap();
		let copy = std::fs::read_to_string(&config).unwrap();
		assert!(copy.contains("WindowPosY = 0"));
		assert!(
			!copy.contains("1408"),
			"the size the engine clamped it to goes with it"
		);
	}
}
