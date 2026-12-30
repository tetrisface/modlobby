//! Launching the Recoil engine the way spring-launcher and bar-lobby do:
//! `spring --write-dir <data> --isolation <spring://… | script.txt>`.
//!
//! No I/O beyond reading the engine directory; spawning is the caller's job so
//! the command line stays unit-testable.

pub mod script;
pub mod script_read;
pub mod window_mode;

pub use window_mode::{WindowMode, window_mode};

use std::path::{Path, PathBuf};
use std::process::Command;

/// Engine binary inside an engine directory.
pub const ENGINE_BINARY: &str = if cfg!(windows) {
	"spring.exe"
} else {
	"spring"
};

/// The engine that draws nothing, beside it.
pub const HEADLESS_BINARY: &str = if cfg!(windows) {
	"spring-headless.exe"
} else {
	"spring-headless"
};

/// Where the parts of an installed engine are.
///
/// On Windows and Linux an engine directory is flat: `spring`, `pr-downloader`,
/// `AI/` and `base/` all sit in it together. A macOS build is an application
/// bundle and splits those across `Contents/MacOS` and `Contents/Resources`,
/// with the libraries it links in `Contents/Frameworks`. Everything that
/// reaches into an engine goes through this, so exactly one place knows the
/// difference and a bundle cannot be half-handled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineLayout {
	/// Holds `spring` and `pr-downloader`, and is the working directory.
	pub bin: PathBuf,
	/// Holds `AI/Skirmish`, `base/`, and the engine's own content.
	pub content: PathBuf,
	/// The bundle's libraries. `None` for a flat install, which needs none.
	pub frameworks: Option<PathBuf>,
}

impl EngineLayout {
	/// Reads an engine directory, or `None` where there is no engine in it.
	pub fn at(root: &Path) -> Option<Self> {
		if root.join(ENGINE_BINARY).is_file() {
			return Some(Self {
				bin: root.to_owned(),
				content: root.to_owned(),
				frameworks: None,
			});
		}
		Self::bundle(root).or_else(|| {
			std::fs::read_dir(root)
				.ok()?
				.filter_map(Result::ok)
				.find_map(|entry| Self::bundle(&entry.path()))
		})
	}

	/// The layout of an `.app`, whether it was named as one or found inside a
	/// version directory. Recognised by the engine being where a bundle puts
	/// it rather than by the extension, so an oddly named one still works.
	fn bundle(path: &Path) -> Option<Self> {
		let contents = path.join("Contents");
		let bin = contents.join("MacOS");
		if !bin.join(ENGINE_BINARY).is_file() {
			return None;
		}
		Some(Self {
			content: contents.join("Resources"),
			frameworks: Some(contents.join("Frameworks")),
			bin,
		})
	}

	/// A flat install, where everything is in the one directory. What every
	/// platform but macOS ships, and what a hand-assembled tree looks like.
	pub fn flat(dir: impl Into<PathBuf>) -> Self {
		let dir = dir.into();
		Self {
			bin: dir.clone(),
			content: dir,
			frameworks: None,
		}
	}

	pub fn engine(&self) -> PathBuf {
		self.bin.join(ENGINE_BINARY)
	}

	pub fn downloader(&self) -> PathBuf {
		self.bin.join(DOWNLOADER_BINARY)
	}

	/// The engine version a bundle declares, when it declares one.
	///
	/// A bundle knows what it is -- the Apple Silicon build writes
	/// `EngineVersion` into its `Info.plist` beside its own port version -- so
	/// a person can drop the app into the engine folder under whatever name
	/// they like and be understood, rather than having to rename it to the
	/// `recoil_<version>` the launcher happens to use. A flat install has
	/// nothing to read and keeps being named by its directory.
	pub fn declared_version(&self) -> Option<String> {
		let plist = self.frameworks.as_ref()?.parent()?.join("Info.plist");
		plist_string(&std::fs::read_to_string(plist).ok()?, "EngineVersion")
	}

	/// Whether the engine and its content are in different places, which is
	/// only true of a bundle.
	pub fn bundled(&self) -> bool {
		self.frameworks.is_some()
	}

	/// What a bundled engine needs in its environment to draw anything.
	///
	/// The macOS build has no native OpenGL 4.6, so it renders through zink on
	/// Vulkan on Metal and needs to be told so: the driver, the Vulkan ICD to
	/// load and the version to claim. Its own launcher script sets exactly this
	/// before running the engine, and an engine started without it comes up
	/// blank. A flat install needs none of it, so this is empty there and the
	/// same code path serves every platform.
	///
	/// MoltenVK is preferred over KosmicKrisp, which needs Metal 4 and so
	/// macOS 26; MoltenVK works everywhere the build does. The two MVK settings
	/// are the bundle author's, against a command pool that is not thread safe
	/// under threaded submission and argument buffers that hold plain pointers.
	pub fn environment(&self) -> Vec<(&'static str, std::ffi::OsString)> {
		let Some(frameworks) = self.frameworks.as_ref() else {
			return Vec::new();
		};
		let icds = self.content.join("vulkan").join("icd.d");
		let icd = ["moltenvk_icd.json", "kosmickrisp_mesa_icd.aarch64.json"]
			.into_iter()
			.map(|name| icds.join(name))
			.find(|path| path.is_file());
		let mut env: Vec<(&'static str, std::ffi::OsString)> = vec![
			("EGL_PLATFORM", "surfaceless".into()),
			("GALLIUM_DRIVER", "zink".into()),
			("MESA_LOADER_DRIVER_OVERRIDE", "zink".into()),
			("MESA_GL_VERSION_OVERRIDE", "4.6".into()),
			("DYLD_FALLBACK_LIBRARY_PATH", frameworks.clone().into()),
		];
		if let Some(icd) = icd {
			let moltenvk = icd
				.file_name()
				.is_some_and(|name| name == "moltenvk_icd.json");
			env.push(("VK_ICD_FILENAMES", icd.clone().into()));
			env.push(("VK_DRIVER_FILES", icd.into()));
			if moltenvk {
				env.push(("MVK_CONFIG_USE_COMMAND_POOLING", "0".into()));
				env.push(("MVK_CONFIG_USE_METAL_ARGUMENT_BUFFERS", "0".into()));
			}
		}
		env
	}
}

/// The string value of `key` in an XML property list.
///
/// A plist is XML, but the two lines that matter here are
/// `<key>Name</key><string>value</string>` and nothing about them needs a
/// parser: a whole XML dependency to read one version out of one file would be
/// the larger mistake. Whitespace and a line break between the two tags are
/// allowed for, since Apple's own tools write it both ways.
fn plist_string(plist: &str, key: &str) -> Option<String> {
	let after = plist.split_once(&format!("<key>{key}</key>"))?.1;
	let open = after.find("<string>")? + "<string>".len();
	let close = after[open..].find("</string>")? + open;
	// Only when the value really is the next tag, not some later key's.
	if after[..open].contains("<key>") {
		return None;
	}
	Some(after[open..close].trim().to_owned())
}

/// What the engine is handed to join somebody else's hosted game, rather than
/// a start script or a replay of its own.
pub const JOIN_SCHEME: &str = "spring://";

/// Whether the engine on this platform may be run against a hosted game.
///
/// False on macOS. Beyond All Reason publishes no Apple engine, so the only
/// one that exists is a third-party build whose author asks that it not reach
/// the community servers until they approve it — and enforces that by
/// neutering Chobby's server address, which modlobby never reads. Chatting in
/// a room costs the servers nothing and is left alone; *playing* is what this
/// stops, and it stops it at the one place the engine is started rather than
/// by hiding buttons, so no path can arrive at it by another route.
pub const fn may_join_hosted_games() -> bool {
	cfg!(not(target_os = "macos"))
}

/// Whether this target is somebody else's hosted game.
pub fn is_hosted_game(target: &str) -> bool {
	target.starts_with(JOIN_SCHEME)
}

/// Whether the engine here may join a game hosted at `host`: anywhere, where
/// it may join hosted games at all, and on this machine or its own network
/// otherwise. The Apple build's author asks that it stay off the community
/// servers; a game in the next room is nobody's server.
pub fn may_join_hosted_game_at(host: &str) -> bool {
	may_join_hosted_games() || is_local_network(host)
}

/// A loopback, private (RFC 1918) or link-local address, or `localhost`.
fn is_local_network(host: &str) -> bool {
	let host = host.trim_matches(['[', ']']);
	if host.eq_ignore_ascii_case("localhost") {
		return true;
	}
	match host.parse::<std::net::IpAddr>() {
		Ok(std::net::IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
		Ok(std::net::IpAddr::V6(ip)) => {
			ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local()
		}
		Err(_) => false,
	}
}

/// The host in `spring://user:password@host:port`.
fn host_of(url: &str) -> &str {
	let rest = url.strip_prefix(JOIN_SCHEME).unwrap_or(url);
	let rest = rest.rsplit_once('@').map_or(rest, |(_, after)| after);
	rest.rsplit_once(':').map_or(rest, |(host, _)| host)
}

/// Why the engine must not be started on `target`, when it must not.
///
/// Split from the platform answer so it can be exercised both ways from any
/// machine: an invariant only ever tested on the platform it fires on is one
/// nobody notices breaking.
pub fn refuse_target(target: &str, may_join: bool) -> Option<String> {
	if !is_hosted_game(target) || may_join || is_local_network(host_of(target)) {
		return None;
	}
	Some(
        "this build cannot join hosted games: the only Beyond All Reason engine for macOS is a          third-party build its author asks not be used on the community servers. Skirmish          against AI and replays still run."
            .to_owned(),
    )
}

/// `spring://<user>:<script password>@<host>:<port>` — what Chobby hands the
/// engine to join a hosted game (`liblobby/lobby/lobby.lua` `ConnectToBattle`,
/// parsed in `rts/System/SpringApp.cpp`).
pub fn spring_url(username: &str, script_password: &str, host: &str, port: u16) -> String {
	format!("{JOIN_SCHEME}{username}:{script_password}@{host}:{port}")
}

/// The engine under `<data>/engine` holding `version`, as the BAR launcher
/// names them (`2026.07.04` → `recoil_2026.07.04`), and only if it has a binary.
pub fn find_engine(data_dir: &Path, version: &str) -> Option<EngineLayout> {
	let suffix = format!("_{version}");
	std::fs::read_dir(data_dir.join("engine"))
		.ok()?
		.filter_map(Result::ok)
		.map(|entry| entry.path())
		.filter_map(|path| {
			let named = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
			let named = named == version || named.ends_with(&suffix);
			EngineLayout::at(&path).map(|layout| (named, layout))
		})
		.find(|(named, layout)| *named || layout.declared_version().as_deref() == Some(version))
		.map(|(_, layout)| layout)
}

/// Every engine installed under `<data>/engine`, in directory order.
fn engine_layouts(data_dir: &Path) -> Vec<(std::ffi::OsString, EngineLayout)> {
	let Ok(entries) = std::fs::read_dir(data_dir.join("engine")) else {
		return Vec::new();
	};
	entries
		.filter_map(Result::ok)
		.filter_map(|entry| {
			EngineLayout::at(&entry.path()).map(|layout| (entry.file_name(), layout))
		})
		.collect()
}

/// One engine invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
	pub engine: EngineLayout,
	/// The BAR data directory (`--write-dir`); `--isolation` keeps the engine from reading anything else.
	pub data_dir: PathBuf,
	/// Directories the engine may read and never writes: other lobbies'
	/// installs. `SPRING_DATADIR` is honoured even under `--isolation`
	/// (`DataDirLocater::LocateDataDirs`, level 3), and only the first
	/// directory located, the write dir, is ever written to.
	pub read_dirs: Vec<PathBuf>,
	/// A `spring://` URL or a start-script path.
	pub target: String,
	/// `--config`, when the user's own settings would defeat the overlay.
	///
	/// Exclusive: the engine reads and writes only this file, which is how
	/// their `springsettings.cfg` survives a modlobby launch untouched. See
	/// [`window_mode::borderless_config`].
	pub config: Option<PathBuf>,
	/// `--menu`, when there is a menu archive to launch against.
	pub menu: Option<MenuArchive>,
}

/// A LuaMenu archive to start the engine with.
///
/// Carries where it is as well as what it is called, because the two have to
/// agree before the name reaches the command line: `--menu` naming an archive
/// the scanner did not find throws a `content_error` out of `Init`
/// (`VFSHandler.cpp:215`) and the engine never opens a window. A game that
/// will not start is a far worse failure than a missing button, so the check
/// happens here, at the point of use, rather than wherever the archive was
/// written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuArchive {
	/// The `name` from its `modinfo.lua`, which is what the scanner indexes.
	pub name: String,
	pub dir: PathBuf,
}

impl MenuArchive {
	/// Whether the engine will find it. Only `modinfo.lua` matters: without
	/// one the scanner does not index the directory at all.
	pub fn found(&self) -> bool {
		self.dir.join("modinfo.lua").is_file()
	}
}

impl Launch {
	/// Mirrors `bar-lobby/src/main/game/game.ts`.
	pub fn command(&self) -> Command {
		self.run(ENGINE_BINARY)
	}

	/// The same launch by the engine that draws nothing and has no window.
	pub fn headless(&self) -> Command {
		self.run(HEADLESS_BINARY)
	}

	fn run(&self, binary: &str) -> Command {
		let mut cmd = Command::new(self.engine.bin.join(binary));
		cmd.current_dir(&self.engine.bin)
			.arg("--write-dir")
			.arg(&self.data_dir)
			.arg("--isolation");
		// `join_paths` uses the same separator the engine splits on: `;` on
		// Windows, `:` elsewhere. A bundled engine carries its own base
		// content and skirmish AIs inside it, so the bundle is a read
		// directory of its own -- last, because ours comes first.
		let read_dirs = self
			.read_dirs
			.iter()
			.cloned()
			.chain(self.engine.bundled().then(|| self.engine.content.clone()));
		if let Ok(read_dirs) = std::env::join_paths(read_dirs)
			&& !read_dirs.is_empty()
		{
			cmd.env("SPRING_DATADIR", read_dirs);
		}
		// Blank without it, on a build that renders through zink.
		for (key, value) in self.engine.environment() {
			cmd.env(key, value);
		}
		if let Some(config) = &self.config {
			cmd.arg("--config").arg(config);
		}
		if let Some(menu) = self.menu.as_ref().filter(|menu| menu.found()) {
			cmd.arg("--menu").arg(&menu.name);
		}
		// A replay is served by a game server the engine starts here, on
		// `HostIPDefault`'s `localhost` unless told otherwise. Windows answers
		// that with `::1` first, which BAR's 2025.06.24 `spring.exe` cannot
		// bind ("the requested address is not valid in its context") though
		// its own spring-headless can. IPv4 loopback works on every engine.
		if is_replay(&self.target) {
			cmd.arg("--server").arg("127.0.0.1");
		}
		cmd.arg(&self.target);
		cmd
	}
}

/// Whether the engine takes `target` for a replay: BAR's extensions, as the
/// engine's own `IsDemoExtension` reads them.
fn is_replay(target: &str) -> bool {
	Path::new(target)
		.extension()
		.and_then(|ext| ext.to_str())
		.is_some_and(|ext| ext.eq_ignore_ascii_case("sdfz") || ext.eq_ignore_ascii_case("sdf"))
}

#[cfg(test)]
mod tests {
	use super::*;

	/// Builds a macOS-shaped engine: an `.app` inside the version directory,
	/// with the binary, the content and the libraries in their three places.
	fn bundled_engine(root: &Path) -> PathBuf {
		let app = root
			.join("engine")
			.join("recoil_2026.07.04")
			.join("BAR Launcher.app");
		let contents = app.join("Contents");
		std::fs::create_dir_all(contents.join("MacOS")).unwrap();
		std::fs::create_dir_all(contents.join("Resources").join("vulkan").join("icd.d")).unwrap();
		std::fs::create_dir_all(contents.join("Frameworks")).unwrap();
		std::fs::write(contents.join("MacOS").join(ENGINE_BINARY), b"").unwrap();
		std::fs::write(
			contents
				.join("Resources")
				.join("vulkan")
				.join("icd.d")
				.join("moltenvk_icd.json"),
			b"{}",
		)
		.unwrap();
		app
	}

	fn scratch(name: &str) -> PathBuf {
		let root = std::env::temp_dir().join(format!("recoil-{name}-{}", std::process::id()));
		let _ = std::fs::remove_dir_all(&root);
		root
	}

	/// The real Info.plist the Apple Silicon build ships, trimmed to the keys
	/// that matter here -- note the port version comes first, so reading the
	/// wrong one is a live mistake.
	const BUNDLE_PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
  <key>CFBundleExecutable</key><string>launcher</string>
  <key>CFBundleShortVersionString</key><string>0.15.0</string>
  <key>EngineVersion</key><string>2026.07.04</string>
  <key>PortVersion</key><string>0.15.0</string>
</dict></plist>"#;

	#[test]
	fn a_bundle_says_which_engine_it_holds() {
		assert_eq!(
			plist_string(BUNDLE_PLIST, "EngineVersion").as_deref(),
			Some("2026.07.04")
		);
		assert_eq!(
			plist_string(BUNDLE_PLIST, "CFBundleShortVersionString").as_deref(),
			Some("0.15.0")
		);
		assert_eq!(plist_string(BUNDLE_PLIST, "Nothing"), None);
		// A key whose value is missing must not borrow the next key's.
		assert_eq!(
			plist_string(
				"<key>Alone</key><key>Other</key><string>x</string>",
				"Alone"
			),
			None
		);
	}

	/// Dropped in under any name and still understood, which is the whole
	/// point: nobody should have to rename an app to `recoil_2026.07.04`.
	#[test]
	fn a_bundle_is_found_by_the_version_it_declares_not_its_folder() {
		let root = scratch("declared");
		let app = bundled_engine(&root);
		// Rename the version directory to something meaningless.
		let odd = root.join("engine").join("dropped-here");
		std::fs::rename(app.parent().unwrap(), &odd).unwrap();
		std::fs::write(
			odd.join("BAR Launcher.app")
				.join("Contents")
				.join("Info.plist"),
			BUNDLE_PLIST,
		)
		.unwrap();

		assert_eq!(installed_engines(&root), ["2026.07.04"]);
		assert!(
			find_engine(&root, "2026.07.04").is_some(),
			"found by what it says it is"
		);
		assert!(find_engine(&root, "2020.01.01").is_none());

		std::fs::remove_dir_all(&root).unwrap();
	}

	#[test]
	fn a_flat_engine_keeps_everything_in_one_place() {
		let root = scratch("flat");
		std::fs::create_dir_all(&root).unwrap();
		std::fs::write(root.join(ENGINE_BINARY), b"").unwrap();

		let layout = EngineLayout::at(&root).expect("an engine");
		assert_eq!(layout, EngineLayout::flat(&root));
		assert!(!layout.bundled());
		assert!(
			layout.environment().is_empty(),
			"nothing to say about drawing on a platform with its own OpenGL"
		);

		std::fs::remove_dir_all(&root).unwrap();
	}

	/// The macOS build is an application bundle, so the binary, the content and
	/// the libraries are three different directories.
	#[test]
	fn a_bundled_engine_is_found_inside_its_app() {
		let root = scratch("bundle");
		let app = bundled_engine(&root);

		let layout = find_engine(&root, "2026.07.04").expect("an engine in the bundle");
		assert_eq!(
			layout.engine(),
			app.join("Contents").join("MacOS").join(ENGINE_BINARY)
		);
		assert_eq!(
			layout.downloader(),
			app.join("Contents").join("MacOS").join(DOWNLOADER_BINARY)
		);
		assert_eq!(layout.content, app.join("Contents").join("Resources"));
		assert!(layout.bundled());
		// And it is listed as an installed version like any other.
		assert_eq!(installed_engines(&root), ["2026.07.04"]);

		std::fs::remove_dir_all(&root).unwrap();
	}

	/// Without this the engine comes up blank: the macOS build has no native
	/// OpenGL 4.6 and renders through zink on Vulkan on Metal.
	#[test]
	fn a_bundled_engine_carries_its_graphics_environment() {
		let root = scratch("env");
		let app = bundled_engine(&root);
		let layout = find_engine(&root, "2026.07.04").unwrap();

		let env: std::collections::HashMap<_, _> = layout.environment().into_iter().collect();
		assert_eq!(env.get("GALLIUM_DRIVER").unwrap(), "zink");
		assert_eq!(env.get("MESA_GL_VERSION_OVERRIDE").unwrap(), "4.6");
		assert_eq!(
			env.get("DYLD_FALLBACK_LIBRARY_PATH").unwrap(),
			app.join("Contents").join("Frameworks").as_os_str()
		);
		// MoltenVK is preferred, and brings its own two corrections with it.
		assert!(
			env.get("VK_ICD_FILENAMES")
				.unwrap()
				.to_string_lossy()
				.ends_with("moltenvk_icd.json")
		);
		assert_eq!(env.get("MVK_CONFIG_USE_COMMAND_POOLING").unwrap(), "0");

		std::fs::remove_dir_all(&root).unwrap();
	}

	/// The bundle carries the base content and the skirmish AIs inside it, so
	/// the engine has to be told to read from itself.
	#[test]
	fn a_bundle_is_a_read_directory_of_its_own() {
		let root = scratch("readdirs");
		let app = bundled_engine(&root);
		let launch = Launch {
			engine: find_engine(&root, "2026.07.04").unwrap(),
			data_dir: root.join("write"),
			read_dirs: vec![root.join("theirs")],
			target: "script.txt".into(),
			config: None,
			menu: None,
		};

		let cmd = launch.command();
		let (_, datadir) = cmd
			.get_envs()
			.filter_map(|(k, v)| v.map(|v| (k, v)))
			.find(|(k, _)| *k == "SPRING_DATADIR")
			.expect("read directories");
		let dirs: Vec<PathBuf> = std::env::split_paths(datadir).collect();
		assert_eq!(
			dirs,
			vec![root.join("theirs"), app.join("Contents").join("Resources")],
			"ours first, the bundle last"
		);

		std::fs::remove_dir_all(&root).unwrap();
	}

	/// A replay's own server listens on IPv4 loopback: the `::1` Windows gives
	/// for `localhost` stops BAR's 2025.06.24 at its loading screen. A game
	/// joined by URL has no server of ours to place.
	#[test]
	fn a_replay_is_served_on_ipv4_loopback() {
		let root = scratch("replay-server");
		bundled_engine(&root);
		let args = |target: &str| -> Vec<String> {
			let launch = Launch {
				engine: find_engine(&root, "2026.07.04").unwrap(),
				data_dir: root.join("write"),
				read_dirs: Vec::new(),
				target: target.into(),
				config: None,
				menu: None,
			};
			let cmd = launch.command();
			cmd.get_args()
				.map(|arg| arg.to_string_lossy().into_owned())
				.collect()
		};

		let replay = args("demos/2026-05-28_13-54-14-924_Ancient Bastion_2025.06.24.sdfz");
		assert!(
			replay
				.windows(2)
				.any(|pair| pair == ["--server", "127.0.0.1"]),
			"{replay:?}"
		);
		assert!(!args("spring://me@host:8452").contains(&"--server".to_owned()));

		std::fs::remove_dir_all(&root).unwrap();
	}

	/// A directory of configuration with no library for this platform is an AI
	/// that fails at game start; not offering it is the honest answer.
	#[test]
	fn an_ai_without_a_library_is_not_offered() {
		let root = scratch("ais");
		bundled_engine(&root);
		let skirmish = root
			.join("engine")
			.join("recoil_2026.07.04")
			.join("BAR Launcher.app")
			.join("Contents")
			.join("Resources")
			.join("AI")
			.join("Skirmish");
		std::fs::create_dir_all(skirmish.join("BARb").join("stable")).unwrap();
		std::fs::create_dir_all(skirmish.join("Ghost").join("stable")).unwrap();
		std::fs::write(skirmish.join("BARb").join("stable").join(AI_LIBRARY), b"").unwrap();

		assert_eq!(installed_ais(&root), ["BARb"], "Ghost has no library");

		std::fs::remove_dir_all(&root).unwrap();
	}

	/// An AI's name comes from whoever added the bot, a LAN guest included.
	#[test]
	fn an_ai_named_by_a_path_is_never_looked_up() {
		let root = scratch("ai-options");
		let skirmish = root.join("AI").join("Skirmish");
		std::fs::create_dir_all(skirmish.join("BARb").join("stable")).unwrap();
		std::fs::write(
			skirmish.join("BARb").join("stable").join("AIOptions.lua"),
			b"",
		)
		.unwrap();
		// Outside the engine's AIs, reachable by climbing out of them.
		std::fs::create_dir_all(root.join("elsewhere").join("v")).unwrap();
		std::fs::write(root.join("elsewhere").join("v").join("AIOptions.lua"), b"").unwrap();

		assert!(ai_options_file(&root, "BARb").is_some());
		for named in [
			r"..\..\elsewhere",
			"../../elsewhere",
			r"\\evil.example\share",
			"..",
		] {
			assert_eq!(ai_options_file(&root, named), None, "{named}");
		}

		std::fs::remove_dir_all(&root).unwrap();
	}

	/// The invariant the macOS support rests on: a hosted game never starts
	/// the engine where the engine may not join one, and everything local
	/// still does.
	#[test]
	fn a_hosted_game_is_refused_where_the_engine_may_not_join_one() {
		let url = spring_url("me", "4242", "1.2.3.4", 8452);
		assert!(is_hosted_game(&url));
		assert!(refuse_target(&url, false).is_some());
		assert!(
			refuse_target(&url, true).is_none(),
			"allowed everywhere else"
		);
	}

	/// The author's ask is about the community servers. A game hosted by the
	/// person across the table is refused nowhere.
	#[test]
	fn a_game_on_the_local_network_is_nobodys_server() {
		for host in [
			"192.168.1.5",
			"10.0.0.2",
			"172.16.4.4",
			"127.0.0.1",
			"localhost",
			"fd12::1",
		] {
			let url = spring_url("me", "4242", host, 8452);
			assert!(refuse_target(&url, false).is_none(), "{host}");
			assert!(may_join_hosted_game_at(host), "{host}");
		}
		for host in [
			"78.46.100.74",
			"172.32.0.1",
			"2001:db8::1",
			"server4.beyondallreason.info",
		] {
			let url = spring_url("me", "4242", host, 8452);
			assert!(refuse_target(&url, false).is_some(), "{host}");
			assert_eq!(
				may_join_hosted_game_at(host),
				may_join_hosted_games(),
				"{host}"
			);
		}
		assert_eq!(host_of("spring://me:pw@1.2.3.4:8452"), "1.2.3.4");
		assert_eq!(host_of("spring://me:p@ss@[fd12::1]:8452"), "[fd12::1]");
	}

	#[test]
	fn a_skirmish_and_a_replay_are_this_machines_own_business() {
		for target in [
			"C:/data/modlobby-skirmish.txt",
			"/Users/ann/Library/Application Support/modlobby/data/demos/x.sdfz",
		] {
			assert!(!is_hosted_game(target));
			assert!(
				refuse_target(target, false).is_none(),
				"{target} needs no server"
			);
		}
	}

	#[test]
	fn url_matches_chobby() {
		assert_eq!(
			spring_url("me", "4242", "1.2.3.4", 8452),
			"spring://me:4242@1.2.3.4:8452"
		);
	}

	#[test]
	fn finds_engine_by_version_suffix_with_binary() {
		let root = std::env::temp_dir().join(format!("recoil-test-{}", std::process::id()));
		let engine = root.join("engine").join("recoil_2026.07.04");
		std::fs::create_dir_all(&engine).unwrap();
		std::fs::write(engine.join(ENGINE_BINARY), b"").unwrap();
		std::fs::create_dir_all(root.join("engine").join("recoil_2025.04.01")).unwrap();

		assert_eq!(
			find_engine(&root, "2026.07.04"),
			Some(EngineLayout::flat(engine))
		);
		assert_eq!(find_engine(&root, "2025.04.01"), None, "no binary");
		assert_eq!(find_engine(&root, "1999.01.01"), None);

		std::fs::remove_dir_all(root).unwrap();
	}

	#[test]
	fn command_mirrors_bar_lobby() {
		let launch = Launch {
			engine: EngineLayout::flat("C:/e"),
			data_dir: "C:/d".into(),
			read_dirs: Vec::new(),
			target: "spring://me:1@h:2".into(),
			config: None,
			menu: None,
		};
		let cmd = launch.command();
		let args: Vec<String> = cmd
			.get_args()
			.map(|a| a.to_string_lossy().into_owned())
			.collect();
		assert_eq!(
			args,
			["--write-dir", "C:/d", "--isolation", "spring://me:1@h:2"]
		);
		assert!(cmd.get_program().to_string_lossy().ends_with(ENGINE_BINARY));
		assert!(
			cmd.get_envs().all(|(key, _)| key != "SPRING_DATADIR"),
			"nothing to read from, nothing to tell the engine"
		);
	}

	#[test]
	fn other_installs_are_handed_to_the_engine_as_read_only_data_dirs() {
		let launch = Launch {
			engine: EngineLayout::flat("C:/e"),
			data_dir: "C:/d".into(),
			read_dirs: vec!["/launcher".into(), "/bar-lobby".into()],
			target: "spring://me:1@h:2".into(),
			config: None,
			menu: None,
		};
		let cmd = launch.command();
		let datadir = cmd
			.get_envs()
			.find(|(key, _)| *key == "SPRING_DATADIR")
			.and_then(|(_, value)| value)
			.expect("SPRING_DATADIR");
		let separator = if cfg!(windows) { ";" } else { ":" };
		assert_eq!(
			datadir.to_string_lossy(),
			format!("/launcher{separator}/bar-lobby")
		);
		// The write dir is still the only `--write-dir`.
		let args: Vec<String> = cmd
			.get_args()
			.map(|a| a.to_string_lossy().into_owned())
			.collect();
		assert_eq!(&args[..2], ["--write-dir", "C:/d"]);
	}

	/// The engine dies during startup on a menu it cannot find, so a name only
	/// reaches the command line once its archive is on disk.
	#[test]
	fn a_menu_the_scanner_would_not_find_is_left_off() {
		let root = std::env::temp_dir().join("modlobby-menu-arg-test");
		let archive = root.join("games").join("shim.sdd");
		let _ = std::fs::remove_dir_all(&root);

		let menu = MenuArchive {
			name: "modlobby chobby shim".into(),
			dir: archive.clone(),
		};
		assert!(!menu.found(), "nothing written yet");

		let launch = Launch {
			engine: EngineLayout::flat("C:/e"),
			data_dir: "C:/d".into(),
			read_dirs: Vec::new(),
			target: "spring://me:1@h:2".into(),
			config: None,
			menu: Some(menu.clone()),
		};
		let args = |launch: &Launch| -> Vec<String> {
			launch
				.command()
				.get_args()
				.map(|a| a.to_string_lossy().into_owned())
				.collect()
		};
		assert!(!args(&launch).contains(&"--menu".to_string()));

		std::fs::create_dir_all(&archive).unwrap();
		std::fs::write(archive.join("modinfo.lua"), "return {}").unwrap();
		assert!(menu.found());
		let with = args(&launch);
		assert!(with.contains(&"--menu".to_string()));
		assert!(with.contains(&"modlobby chobby shim".to_string()));

		std::fs::remove_dir_all(&root).unwrap();
	}

	#[test]
	fn a_borderless_config_goes_on_the_command_line_before_the_target() {
		let launch = Launch {
			engine: EngineLayout::flat("C:/e"),
			data_dir: "C:/d".into(),
			read_dirs: Vec::new(),
			target: "spring://me:1@h:2".into(),
			config: Some("C:/mine/springsettings.cfg".into()),
			menu: None,
		};
		let args: Vec<String> = launch
			.command()
			.get_args()
			.map(|a| a.to_string_lossy().into_owned())
			.collect();
		assert_eq!(
			args,
			[
				"--write-dir",
				"C:/d",
				"--isolation",
				"--config",
				"C:/mine/springsettings.cfg",
				"spring://me:1@h:2",
			]
		);
	}
}

/// What a loadable skirmish AI is called on this platform.
pub const AI_LIBRARY: &str = if cfg!(windows) {
	"SkirmishAI.dll"
} else if cfg!(target_os = "macos") {
	"libSkirmishAI.dylib"
} else {
	"libSkirmishAI.so"
};

/// pr-downloader binary inside an engine directory. It ships as part of an
/// engine, so a data directory with no engine cannot fetch anything.
pub const DOWNLOADER_BINARY: &str = if cfg!(windows) {
	"pr-downloader.exe"
} else {
	"pr-downloader"
};

/// Gives the two binaries modlobby spawns their executable bit back.
///
/// An engine archive is 7z, which carries Windows attributes only, so an
/// unpacked `spring` and `pr-downloader` arrive as plain files on Unix. The
/// shared objects beside them are `dlopen`ed and need only reading. A binary
/// the archive did not ship is not an error here; launching reports that.
#[cfg(unix)]
pub fn mark_executable(engine_dir: &Path) -> std::io::Result<()> {
	use std::os::unix::fs::PermissionsExt;
	for binary in [ENGINE_BINARY, DOWNLOADER_BINARY] {
		let path = engine_dir.join(binary);
		let Ok(metadata) = std::fs::metadata(&path) else {
			continue;
		};
		let mut permissions = metadata.permissions();
		permissions.set_mode(permissions.mode() | 0o755);
		std::fs::set_permissions(&path, permissions)?;
	}
	Ok(())
}

/// Windows has no executable bit; the archive's files run as unpacked.
#[cfg(not(unix))]
pub fn mark_executable(_engine_dir: &Path) -> std::io::Result<()> {
	Ok(())
}

#[cfg(all(test, unix))]
mod executable_tests {
	use super::*;
	use std::os::unix::fs::PermissionsExt;

	fn mode(path: &Path) -> u32 {
		std::fs::metadata(path).unwrap().permissions().mode() & 0o777
	}

	#[test]
	fn the_unpacked_binaries_become_executable() {
		let engine = tempfile::tempdir().unwrap();
		for name in [ENGINE_BINARY, "libunitsync.so"] {
			let path = engine.path().join(name);
			std::fs::write(&path, b"").unwrap();
			std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
		}

		mark_executable(engine.path()).unwrap();

		assert_eq!(mode(&engine.path().join(ENGINE_BINARY)), 0o755);
		assert_eq!(mode(&engine.path().join("libunitsync.so")), 0o644);
		assert!(!engine.path().join(DOWNLOADER_BINARY).exists());
	}
}

/// What to fetch: a game by rapid tag or name, and a map by its spring name —
/// the same strings a room reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
	Game,
	/// An archive the room loads on top of its game. pr-downloader fetches
	/// it as it does a game; only what it is held to afterwards differs.
	Mutator,
	Map,
}

/// One download run: games and mutators by pr-downloader, from rapid; or one
/// map, asked of one search by `content::map_search`.
///
/// Never two at a time: pr-downloader rewrites rapid's repo index every time
/// it runs, so two at once fight over the same file, and it parallelises
/// within a single run anyway (`bar-lobby/src/main/content/pr-downloader.ts:70`).
/// Games and maps are separate runs, one after the other; see [`Download::runs`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
	pub binary: PathBuf,
	/// `--filesystem-writepath`: the BAR data directory.
	pub data_dir: PathBuf,
	pub wants: Vec<(Want, String)>,
	/// `PRD_RAPID_REPO_MASTER`: the index of indexes games are found in.
	pub rapid_master: String,
	/// For a map run, the search its map is asked of. pr-downloader itself is
	/// never handed one; see [`Download::command`].
	pub search_url: String,
}

/// What fetches each game a rapid index publishes, by the game's name: a tag
/// such as `mcl:git:d2ca10c…`.
pub type Tags = std::collections::BTreeMap<String, String>;

/// Where pr-downloader looks for BAR's content.
///
/// Without these it falls back to springrts.com, which does not carry BAR and
/// fails with nothing more useful than `Error occurred while downloading: 1`.
/// The values are BAR's own published endpoints
/// (`bar-lobby/src/main/json/model/config.ts`).
pub const RAPID_REPO_MASTER: &str = "https://repos-cdn.beyondallreason.dev/repos.gz";
pub const HTTP_SEARCH_URL: &str = "https://files-cdn.beyondallreason.dev/find";
/// Springfiles: pr-downloader's own default search (`pr-downloader/src/Util.h`)
/// and the oldest public index of Spring maps.
///
/// The last thing asked for a map nobody else has. It is nobody's server, so
/// it is not asked first -- a room's own server knows its own maps, and BAR's
/// knows BAR's -- but a map neither publishes has lived here for fifteen
/// years, which is where a custom map on a LAN comes from.
pub const SPRINGFILES_SEARCH_URL: &str = "https://springfiles.springrts.com/json.php";
/// Games published outside BAR under one of BAR's own names but with other
/// contents, each looked at and let through: `(name, md5)`. A server whose
/// rapid lists one is not refused for it, but the game itself is only ever
/// fetched from BAR's.
///
/// springrts' `bar` repo is BAR's rapid from 2019, before BAR kept its own.
/// Its builds left out `luaui/images/Ranks/rank{1,2,3}.png` -- 6542 files
/// against git's 6545, the rest byte for byte the same -- and this is the one
/// of its 37 names BAR's index still lists (checked 2026-09-21).
pub const STALE_COPIES: &[(&str, &str)] = &[(
	"Beyond all Reason test-11420-8448c1d",
	"01d65c48a165bc14a6d044e698bc0830",
)];

/// Whether `name` is only to be fetched from BAR's rapid; see [`STALE_COPIES`].
pub fn stale_copy(name: &str) -> bool {
	STALE_COPIES.iter().any(|(stale, _)| *stale == name)
}

/// The game the launcher installs, as a rapid tag pr-downloader resolves: what
/// a room that names no game yet is asking for.
pub const BAR_GAME_TAG: &str = "byar:test";
/// A search URL nothing answers on, for a run that must not ask anybody.
///
/// pr-downloader asks its search URL, by name, for any game rapid does not
/// know — `find?category=game&springname=<the name>` — and that cannot be
/// switched off. A game from somebody else's rapid server is no business of
/// BAR's servers, which would be asked for a mod they have never heard of
/// every time such a room was joined. So a game run gets this instead: the
/// question dies on this machine, in curl, which supports no such scheme and
/// so opens no socket. A closed local port did the same, but Windows takes
/// two seconds to give up on one. A game rapid does not have is the app's to
/// look for elsewhere, never under one of BAR's names (`content::sources`).
pub const NO_SEARCH_URL: &str = "nobody://nobody-is-asked";
/// pr-downloader prefers rapid's streamer, and BAR's returns an HTTP error:
/// `streamer.cgi?<md5>` fails with "Couldn't download files for <md5>". BAR
/// ships `prdRapidUseStreamer` defaulting to `"false"` for this reason.
pub const RAPID_USE_STREAMER: &str = "false";

/// The variable pr-downloader reads its own request rate limit from.
pub const MAX_REQS_ENV: &str = "PRD_MAX_HTTP_REQS_PER_SEC";

/// The most requests a second modlobby will make of BAR's servers through
/// pr-downloader.
///
/// A guard against a runaway, not a "never faster than this" -- and the
/// arithmetic that separates the two is worth having in view. With the
/// streamer off a game arrives as one HTTP request per rapid pool file: a BAR
/// install is some 36 000 of them averaging 56 KB, so a limit on request
/// *starts* is a limit on bandwidth of about 56 KB times the number. At 200 a
/// second that was 11 MB/s, a throttle on any fibre line. At 3 000 it is
/// 170 MB/s, about 1.3 Gbit/s -- past what a residential line does, so a
/// first install runs at whatever the link allows -- while a retry storm or a
/// loop reinvoking the downloader is still bounded to something the CDN can
/// absorb. bar-lobby sets no limit at all, so this makes modlobby gentler than
/// the official client without making it slower.
pub const MAX_HTTP_REQS_PER_SEC: u32 = 3_000;

/// The limit to hand the child, never raising one somebody already set.
///
/// Not a plain minimum, because pr-downloader spells "no limit" `0`
/// (`Throttler::get_token` returns true whenever the rate is zero), and the
/// smallest of `0` and a ceiling is no ceiling. It also reads anything it
/// cannot parse as unlimited -- `getMaxReqsPerSecLimit` returns `false` from a
/// function returning `unsigned` -- so a value we do not understand is replaced
/// rather than passed on, and the child always gets a number it will honour.
///
/// Takes the setting rather than reading it, so both the raising and the
/// lowering can be tested without a process to set variables on.
pub fn max_reqs_per_sec(existing: Option<&str>) -> u32 {
	existing
		.and_then(|value| value.trim().parse::<u32>().ok())
		.filter(|limit| *limit > 0)
		.map_or(MAX_HTTP_REQS_PER_SEC, |limit| {
			limit.min(MAX_HTTP_REQS_PER_SEC)
		})
}

impl Download {
	/// The runs that fetch `wants`, in order: the games from `rapid_master`
	/// with nobody to ask by name, then the maps, which only a search finds —
	/// `map_search`, which the caller picks so that a map's name goes only to
	/// whoever can have it.
	/// Two runs because the search URL is one setting for a whole run, and
	/// the two kinds need opposite answers to "whom may a name be sent to".
	pub fn runs(
		binary: &Path,
		data_dir: &Path,
		wants: Vec<(Want, String)>,
		rapid_master: &str,
		map_searches: &[String],
	) -> Vec<Self> {
		let (games, maps): (Vec<_>, Vec<_>) =
			wants.into_iter().partition(|(want, _)| *want != Want::Map);
		let one = |wants: Vec<(Want, String)>, search_url: &str| Self {
			binary: binary.to_path_buf(),
			data_dir: data_dir.to_path_buf(),
			wants,
			rapid_master: rapid_master.to_owned(),
			search_url: search_url.to_owned(),
		};
		let mut runs = Vec::new();
		if !games.is_empty() {
			runs.push(one(games, NO_SEARCH_URL));
		}
		// The same maps once per search, in the order they are to be asked.
		// Each is an alternative to the last rather than more work: the
		// caller stops at whichever answers. See [`Self::has_games`].
		if !maps.is_empty() {
			runs.extend(
				map_searches
					.iter()
					.map(|search| one(maps.clone(), search.as_str())),
			);
		}
		runs
	}

	/// Whether this run fetches games or mutators, and so reads a rapid index.
	pub fn has_games(&self) -> bool {
		self.wants.iter().any(|(want, _)| *want != Want::Map)
	}

	/// The pr-downloader child for this run's games and mutators.
	///
	/// It is never handed a map, nor a search to ask: it takes a search's
	/// answer's word for what each file is and where it goes, and unpacks one
	/// calling itself an engine by the paths inside it. A map is fetched by
	/// `content::map_search` instead.
	pub fn command(&self) -> Command {
		let mut cmd = Command::new(&self.binary);
		cmd.env("PRD_RAPID_REPO_MASTER", &self.rapid_master)
			.env("PRD_HTTP_SEARCH_URL", NO_SEARCH_URL)
			.env("PRD_RAPID_USE_STREAMER", RAPID_USE_STREAMER)
			.env(
				MAX_REQS_ENV,
				max_reqs_per_sec(std::env::var(MAX_REQS_ENV).ok().as_deref()).to_string(),
			)
			.arg("--filesystem-writepath")
			.arg(&self.data_dir);
		for (_, name) in self.wants.iter().filter(|(want, _)| *want != Want::Map) {
			cmd.arg("--download-game").arg(name);
		}
		cmd
	}
}

/// Splits pr-downloader's output into lines.
///
/// It redraws progress with carriage returns rather than newlines, so a reader
/// that only splits on `\n` sees one enormous line at the end and no progress
/// at all. Both count as a break here.
pub fn split_output(buffer: &mut String) -> Vec<String> {
	let Some(end) = buffer.rfind(['\r', '\n']) else {
		return Vec::new();
	};
	let complete: String = buffer.drain(..=end).collect();
	complete
		.split(['\r', '\n'])
		.filter(|part| !part.is_empty())
		.map(str::to_owned)
		.collect()
}

/// How far along a download is, read off a `[Progress]` line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
	pub current: u64,
	pub total: u64,
}

impl Progress {
	/// pr-downloader ends a progress line with `<current>/<total>`. A total of
	/// zero or one means it has not worked out the size yet, which bar-lobby
	/// also skips rather than reporting as a percentage of nothing.
	pub fn parse(line: &str) -> Option<Self> {
		let line = line.trim();
		if !line.starts_with("[Progress]") {
			return None;
		}
		let (current, total) = line.rsplit_once(' ')?.1.split_once('/')?;
		let progress = Self {
			current: current.trim().parse().ok()?,
			total: total.trim().parse().ok()?,
		};
		(progress.total > 1).then_some(progress)
	}

	pub fn fraction(self) -> f64 {
		if self.total == 0 {
			return 0.0;
		}
		self.current as f64 / self.total as f64
	}
}

#[cfg(test)]
mod download_tests {
	use super::*;

	fn env_of(download: &Download, key: &str) -> Option<String> {
		download
			.command()
			.get_envs()
			.find(|(name, _)| name.to_string_lossy() == key)
			.and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
	}

	#[test]
	fn a_game_is_never_asked_for_by_name_and_a_map_is_asked_of_bar() {
		let theirs = "https://rapid.example/repos.gz";
		let runs = Download::runs(
			Path::new("C:/e/pr-downloader.exe"),
			Path::new("C:/bar"),
			vec![
				(Want::Map, "Supreme Isthmus v2.1".into()),
				(Want::Game, "Somebody's Mod v1".into()),
			],
			theirs,
			&["https://maps.example/find".to_owned()],
		);
		let [games, maps] = runs.as_slice() else {
			panic!("a run for the games, then one for the maps: {runs:?}");
		};
		assert!(games.has_games() && !maps.has_games());
		let args: Vec<_> = games
			.command()
			.get_args()
			.map(|a| a.to_string_lossy().into_owned())
			.collect();
		assert_eq!(
			args,
			[
				"--filesystem-writepath",
				"C:/bar",
				"--download-game",
				"Somebody's Mod v1"
			]
		);
		// The mod's name goes to its own rapid server's index and nowhere
		// else: what rapid does not know dies on this machine.
		assert_eq!(
			env_of(games, "PRD_RAPID_REPO_MASTER").as_deref(),
			Some(theirs)
		);
		assert_eq!(
			env_of(games, "PRD_HTTP_SEARCH_URL").as_deref(),
			Some(NO_SEARCH_URL)
		);
		// The map is the search's to answer, and pr-downloader never hears of
		// it: neither the name nor the search.
		assert_eq!(maps.search_url, "https://maps.example/find");
		assert_eq!(
			env_of(maps, "PRD_HTTP_SEARCH_URL").as_deref(),
			Some(NO_SEARCH_URL)
		);
		assert!(
			!maps
				.command()
				.get_args()
				.any(|arg| arg == "--download-map" || arg == "Supreme Isthmus v2.1")
		);
	}

	#[test]
	fn nothing_of_a_kind_is_no_run_for_it() {
		let runs = Download::runs(
			Path::new("prd"),
			Path::new("C:/bar"),
			vec![(Want::Map, "Pinewood_Derby_V1".into())],
			RAPID_REPO_MASTER,
			&[HTTP_SEARCH_URL.to_owned()],
		);
		assert_eq!(runs.len(), 1);
		assert!(!runs[0].has_games());
	}

	/// The map is asked of each search in turn, as one run apiece: the caller
	/// stops at whichever answers, so this is one download's worth of work
	/// and not three.
	#[test]
	fn a_map_gets_a_run_per_search_and_a_game_still_gets_one() {
		let searches = [
			HTTP_SEARCH_URL.to_owned(),
			"https://mods.example/find".to_owned(),
			SPRINGFILES_SEARCH_URL.to_owned(),
		];
		let runs = Download::runs(
			Path::new("prd"),
			Path::new("C:/bar"),
			vec![
				(Want::Map, "Frosty Cove v1.13".into()),
				(Want::Game, "Somebody's Mod v1".into()),
			],
			RAPID_REPO_MASTER,
			&searches,
		);
		let asked: Vec<&str> = runs.iter().map(|run| run.search_url.as_str()).collect();
		assert_eq!(
			asked,
			[
				// The game's, which asks nobody by name.
				NO_SEARCH_URL,
				HTTP_SEARCH_URL,
				"https://mods.example/find",
				SPRINGFILES_SEARCH_URL,
			]
		);
		assert_eq!(runs.iter().filter(|run| run.has_games()).count(), 1);
		// Every map run wants the same map; they differ only in who is asked.
		for run in runs.iter().filter(|run| !run.has_games()) {
			assert_eq!(run.wants, [(Want::Map, "Frosty Cove v1.13".to_owned())]);
		}
	}

	/// A mutator is asked of rapid by name as a game is, so it rides in the
	/// game run and never reaches a map search.
	#[test]
	fn a_mutator_is_fetched_in_the_game_run_as_a_game_is() {
		let runs = Download::runs(
			Path::new("prd"),
			Path::new("C:/bar"),
			vec![
				(Want::Map, "Frosty Cove v1.13".into()),
				(Want::Mutator, "Sphere v1".into()),
				(Want::Game, "Somebody's Mod v1".into()),
			],
			RAPID_REPO_MASTER,
			&[HTTP_SEARCH_URL.to_owned()],
		);
		assert_eq!(runs.len(), 2);
		assert_eq!(runs[0].search_url, NO_SEARCH_URL);
		assert!(runs[0].has_games());
		let args: Vec<String> = runs[0]
			.command()
			.get_args()
			.map(|arg| arg.to_string_lossy().into_owned())
			.collect();
		let asked: Vec<&[String]> = args
			.windows(2)
			.filter(|pair| pair[0] == "--download-game")
			.collect();
		assert_eq!(asked.len(), 2);
		assert_eq!(asked[0][1], "Sphere v1");
		assert_eq!(runs[1].wants, [(Want::Map, "Frosty Cove v1.13".to_owned())]);
	}

	#[test]
	fn the_cdn_is_named_because_the_default_one_has_no_bar_content() {
		let download = Download {
			binary: "prd".into(),
			data_dir: "C:/bar".into(),
			wants: vec![(Want::Game, BAR_GAME_TAG.into())],
			rapid_master: RAPID_REPO_MASTER.into(),
			search_url: NO_SEARCH_URL.into(),
		};
		let cmd = download.command();
		let env: Vec<_> = cmd
			.get_envs()
			.map(|(k, v)| {
				(
					k.to_string_lossy().into_owned(),
					v.map(|v| v.to_string_lossy().into_owned()),
				)
			})
			.collect();
		assert!(env.contains(&(
			"PRD_RAPID_REPO_MASTER".into(),
			Some(RAPID_REPO_MASTER.into())
		)));
		assert!(env.contains(&("PRD_HTTP_SEARCH_URL".into(), Some(NO_SEARCH_URL.into()))));
		// Without this the rapid streamer is preferred, and BAR's fails.
		assert!(env.contains(&(
			"PRD_RAPID_USE_STREAMER".into(),
			Some(RAPID_USE_STREAMER.into())
		)));
		// A rate limit always goes over, and it is never pr-downloader's
		// spelling of "unlimited" -- which is what an absent or unreadable one
		// would leave it with.
		let limit: u32 = env
			.iter()
			.find(|(key, _)| key == MAX_REQS_ENV)
			.and_then(|(_, value)| value.as_deref())
			.expect("a rate limit is handed over")
			.parse()
			.expect("a number pr-downloader can read");
		assert!((1..=MAX_HTTP_REQS_PER_SEC).contains(&limit));
	}

	/// The ceiling is one, not a floor and not a replacement: somebody who has
	/// asked for less traffic than modlobby would make keeps their answer.
	#[test]
	fn the_request_rate_is_capped_without_raising_a_lower_one() {
		// Every way of saying "no limit" to pr-downloader becomes the ceiling:
		// unset, its own zero, and anything it would fail to parse -- which it
		// treats as zero rather than as an error.
		assert_eq!(max_reqs_per_sec(None), MAX_HTTP_REQS_PER_SEC);
		assert_eq!(max_reqs_per_sec(Some("0")), MAX_HTTP_REQS_PER_SEC);
		assert_eq!(max_reqs_per_sec(Some("")), MAX_HTTP_REQS_PER_SEC);
		assert_eq!(
			max_reqs_per_sec(Some("as fast as you like")),
			MAX_HTTP_REQS_PER_SEC
		);
		assert_eq!(max_reqs_per_sec(Some("-1")), MAX_HTTP_REQS_PER_SEC);
		// Above it comes down, below it is left alone.
		assert_eq!(max_reqs_per_sec(Some("100000")), MAX_HTTP_REQS_PER_SEC);
		assert_eq!(max_reqs_per_sec(Some(" 5 ")), 5);
		assert_eq!(max_reqs_per_sec(Some("1")), 1);
	}

	#[test]
	fn progress_redrawn_with_carriage_returns_still_splits() {
		// What pr-downloader actually writes: one line, many updates.
		let mut buffer = String::from("[Progress] 10% 1/10\r[Progress] 50% 5/10\r");
		let lines = split_output(&mut buffer);
		assert_eq!(
			lines
				.iter()
				.filter_map(|l| Progress::parse(l))
				.collect::<Vec<_>>(),
			vec![
				Progress {
					current: 1,
					total: 10
				},
				Progress {
					current: 5,
					total: 10
				},
			]
		);

		// A partial update is held back until its terminator arrives.
		buffer.push_str("[Progress] 60% 6/1");
		assert!(split_output(&mut buffer).is_empty());
		buffer.push_str("0\n");
		assert_eq!(
			split_output(&mut buffer)
				.iter()
				.filter_map(|l| Progress::parse(l))
				.collect::<Vec<_>>(),
			vec![Progress {
				current: 6,
				total: 10
			}]
		);
	}

	#[test]
	fn progress_is_read_off_the_trailing_byte_counts() {
		assert_eq!(
			Progress::parse("[Progress] 45% [==========>          ] 4500/10000"),
			Some(Progress {
				current: 4500,
				total: 10000
			})
		);
		assert_eq!(
			Progress::parse("[Progress] 45% [=====] 4500/10000").map(Progress::fraction),
			Some(0.45)
		);
	}

	#[test]
	fn a_size_it_does_not_know_yet_is_not_progress() {
		// Reporting a percentage of nothing would show a full bar at the start.
		assert_eq!(Progress::parse("[Progress] 0% [ ] 0/0"), None);
		assert_eq!(Progress::parse("[Progress] 0% [ ] 0/1"), None);
		assert_eq!(Progress::parse("Downloading something 1/2"), None);
		assert_eq!(Progress::parse(""), None);
	}
}

/// Every engine version installed, newest name first.
pub fn installed_engines(data_dir: &Path) -> Vec<String> {
	let mut versions: Vec<String> = engine_layouts(data_dir)
		.into_iter()
		.filter_map(|(dir, layout)| {
			if let Some(declared) = layout.declared_version() {
				return Some(declared);
			}
			let name = dir.to_str()?.to_owned();
			// The launcher names them `recoil_<version>`; anything else is
			// taken as the version itself, which is how `find_engine` reads them.
			Some(
				name.rsplit_once('_')
					.map_or(name.clone(), |(_, v)| v.to_owned()),
			)
		})
		.collect();
	versions.sort();
	versions.dedup();
	versions.reverse();
	versions
}

/// Where an engine AI declares its own options.
///
/// `<engine>/AI/Skirmish/<name>/<version>/AIOptions.lua`, of which the version
/// is a directory the AI names itself (`stable`, `0.1`). The first found is
/// taken: an engine ships one build of each AI, and a second would be an
/// install somebody assembled by hand.
///
/// The file is the same `local options = { … }` table a game's `modoptions.lua`
/// is, so whatever reads one reads the other.
///
/// `ai` is whatever the bot's owner named, so only one plain directory name is
/// looked up: anything else could reach elsewhere, and on Windows a
/// `\\host\share` path is a network login to that host on the lookup alone.
pub fn ai_options_file(content_dir: &Path, ai: &str) -> Option<PathBuf> {
	let plain = !ai.is_empty() && ai != "." && ai != ".." && !ai.contains(['/', '\\', ':']);
	if !plain {
		return None;
	}
	let versions = std::fs::read_dir(content_dir.join("AI").join("Skirmish").join(ai)).ok()?;
	versions
		.filter_map(Result::ok)
		.map(|version| version.path().join("AIOptions.lua"))
		.find(|path| path.is_file())
}

/// The skirmish AIs any installed engine ships.
pub fn installed_ais(data_dir: &Path) -> Vec<String> {
	let mut ais: Vec<String> = engine_layouts(data_dir)
		.into_iter()
		.flat_map(|(_, engine)| {
			std::fs::read_dir(engine.content.join("AI").join("Skirmish"))
				.into_iter()
				.flatten()
				.filter_map(Result::ok)
				.filter(|ai| has_ai_library(&ai.path()))
				.filter_map(|ai| ai.file_name().to_str().map(str::to_owned))
		})
		.collect();
	ais.sort();
	ais.dedup();
	ais
}

/// Whether an AI directory holds a library this platform can load.
///
/// The directory alone means nothing: an engine can ship `AI/Skirmish/BARb`
/// with configuration and scripts and no build for the platform in hand, and
/// listing it then offers a choice that fails at game start rather than at the
/// picker. The engine loads `SkirmishAI.dll` / `libSkirmishAI.dylib` /
/// `libSkirmishAI.so` from the AI's own version directory
/// (`AI/Interfaces/C/src/Interface.cpp`).
fn has_ai_library(ai_dir: &Path) -> bool {
	let Ok(versions) = std::fs::read_dir(ai_dir) else {
		return false;
	};
	versions
		.filter_map(Result::ok)
		.any(|version| version.path().join(AI_LIBRARY).is_file())
}
