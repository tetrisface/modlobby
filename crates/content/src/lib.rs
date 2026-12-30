//! Whether this machine can actually play a given room.
//!
//! A lobby that claims to be synced when it is not is worse than one that
//! admits it: SPADS will start a game the client cannot join. So every check
//! here is exact — a file that either exists or does not — and anything that
//! cannot be resolved counts as missing.
//!
//! - **Engine**: a directory under `<data>/engine` holding the binary.
//! - **Game**: rapid maps a version's display name to an MD5
//!   (`<data>/rapid/<repo>/<name>/versions.gz`, `tag,md5,depends,name`), and
//!   the package is present when `<data>/packages/<md5>.sdp` exists.
//! - **Map**: the display name lowercased with spaces as underscores, which is
//!   how BAR names the archives (`Supreme Isthmus v2.1` →
//!   `supreme_isthmus_v2.1.sd7`).

pub mod api;
pub mod archive;
pub mod build_orders;
pub mod builds;
pub mod checksum;
pub mod demo;
pub mod fetch;
pub mod game_cache;
pub mod git;
pub mod http;
pub mod launcher;
pub mod map_index;
pub mod map_minimap;
pub mod map_name;
pub mod map_search;
pub mod map_thumb;
pub mod peek;
pub mod rapid;
mod rapid_fetch;
pub mod release;
pub mod remote_replay;
pub mod replays;
pub mod sources;
pub mod translation;

use std::cmp::Ordering;
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Archive extensions BAR ships maps and games in; `.sdd` is an unpacked directory.
const ARCHIVES: [&str; 3] = ["sd7", "sdz", "sdd"];

/// What a room needs, and whether we have it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Availability {
	pub engine: bool,
	pub game: bool,
	pub map: bool,
}

impl Availability {
	/// Only then may we tell the room we are synced.
	pub fn complete(&self) -> bool {
		self.engine && self.game && self.map
	}

	/// What is missing, for a message worth reading.
	pub fn missing(&self) -> Vec<&'static str> {
		[
			("engine", self.engine),
			("game", self.game),
			("map", self.map),
		]
		.into_iter()
		.filter(|(_, have)| !have)
		.map(|(what, _)| what)
		.collect()
	}
}

/// Where BAR content is: the one directory modlobby writes, and any it only
/// reads. The read directories are other lobbies' installs. Their files are
/// used and never touched, so a half-written download of ours cannot appear
/// in their view, and theirs can at worst be missing from ours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataDirs {
	pub write: PathBuf,
	pub read: Vec<PathBuf>,
}

impl DataDirs {
	pub fn only(write: impl Into<PathBuf>) -> Self {
		Self {
			write: write.into(),
			read: Vec::new(),
		}
	}

	/// Every directory, the writable one first.
	pub fn all(&self) -> impl Iterator<Item = &Path> {
		std::iter::once(self.write.as_path()).chain(self.read.iter().map(PathBuf::as_path))
	}
}

/// A checkout of a game's own repository under `games/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DevGame {
	/// The name its `modinfo.lua` gives, which every checkout of a game shares.
	pub name: String,
	/// Its folder's name, which the engine takes for a game's name too.
	pub folder: String,
}

impl From<PathBuf> for DataDirs {
	fn from(write: PathBuf) -> Self {
		Self::only(write)
	}
}

impl From<&PathBuf> for DataDirs {
	fn from(write: &PathBuf) -> Self {
		Self::only(write)
	}
}

impl From<&Path> for DataDirs {
	fn from(write: &Path) -> Self {
		Self::only(write)
	}
}

/// What is installed across the data directories, read only.
#[derive(Debug, Clone)]
pub struct Library {
	dirs: DataDirs,
}

/// See [`Library::replay_listing`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplayListing {
	/// Each `demos` directory that could be listed.
	pub listed: Vec<PathBuf>,
	pub entries: Vec<replays::Entry>,
}

/// Whether `text` is an MD5 in hex. What a rapid index or a map search gives
/// as one is joined onto paths, and anything else there could be a path
/// itself: on Windows a `\\host\share` one is a network login to that host.
pub fn is_md5(text: &str) -> bool {
	text.len() == 32 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// One `tag,md5,depends,name` line of a rapid index.
struct RapidEntry {
	tag: String,
	md5: String,
	name: String,
}

/// What each game archive calls itself, kept for the process: finding one
/// means opening every archive under `games/`, and a `.sd7` has to be
/// decompressed up to its `modinfo.lua`. Keyed by the file's size and time,
/// so a replaced archive is read again.
mod game_names {
	use std::collections::HashMap;
	use std::path::{Path, PathBuf};
	use std::sync::{Mutex, OnceLock};
	use std::time::SystemTime;

	type Seen = (u64, Option<SystemTime>, Option<String>);

	pub(super) fn of(path: &Path) -> Option<String> {
		static SEEN: OnceLock<Mutex<HashMap<PathBuf, Seen>>> = OnceLock::new();
		let meta = std::fs::metadata(path).ok()?;
		let stamp = (meta.len(), meta.modified().ok());
		let seen = SEEN.get_or_init(Mutex::default);
		if let Some((len, time, name)) = seen.lock().ok()?.get(path)
			&& (*len, *time) == stamp
		{
			return name.clone();
		}
		let name = crate::map_name::game_of_archive(path);
		seen.lock()
			.ok()?
			.insert(path.to_path_buf(), (stamp.0, stamp.1, name.clone()));
		name
	}
}

impl Library {
	pub fn new(dirs: impl Into<DataDirs>) -> Self {
		Self { dirs: dirs.into() }
	}

	pub fn dirs(&self) -> &DataDirs {
		&self.dirs
	}

	/// Where downloads go.
	pub fn write_dir(&self) -> &Path {
		&self.dirs.write
	}

	fn any_has(&self, relative: impl AsRef<Path>) -> bool {
		self.dirs.all().any(|dir| dir.join(&relative).exists())
	}

	pub fn check(&self, engine_version: &str, game: &str, map: &str) -> Availability {
		Availability {
			engine: self.has_engine(engine_version),
			game: self.has_game(game),
			map: self.has_map(map),
		}
	}

	pub fn has_engine(&self, version: &str) -> bool {
		self.find_engine(version).is_some()
	}

	/// The installed engine for `version`, ours before anyone else's.
	pub fn find_engine(&self, version: &str) -> Option<recoil::EngineLayout> {
		self.dirs
			.all()
			.find_map(|dir| recoil::find_engine(dir, version))
	}

	/// Where an engine AI declares its own options, in any installed engine.
	pub fn find_ai_options(&self, version: &str, ai: &str) -> Option<PathBuf> {
		let engine = self.find_engine(version)?;
		recoil::ai_options_file(&engine.content, ai)
	}

	/// A pr-downloader to run: `version`'s own from whichever data directory
	/// has it, else the newest engine's. The binary does not care which engine
	/// it came with, and a newer one carries the fixes.
	pub fn find_downloader(&self, version: &str) -> Option<PathBuf> {
		let beside = |version: &str| {
			self.find_engine(version)
				.map(|engine| engine.downloader())
				.filter(|path| path.is_file())
		};
		beside(version).or_else(|| {
			self.installed_engines()
				.iter()
				.find_map(|installed| beside(installed))
		})
	}

	/// Every engine version installed anywhere, newest first.
	pub fn installed_engines(&self) -> Vec<String> {
		let mut versions: Vec<String> = self
			.dirs
			.all()
			.flat_map(recoil::installed_engines)
			.collect();
		versions.sort();
		versions.dedup();
		newest_first(&mut versions);
		versions
	}

	/// The skirmish AIs any installed engine ships.
	pub fn installed_ais(&self) -> Vec<String> {
		let mut ais: Vec<String> = self.dirs.all().flat_map(recoil::installed_ais).collect();
		ais.sort();
		ais.dedup();
		ais
	}

	/// Every replay anywhere, newest first.
	pub fn replays(&self) -> Vec<replays::Replay> {
		let mut found: Vec<replays::Replay> = self.dirs.all().flat_map(replays::list).collect();
		found.sort_by(|a, b| b.played_at.cmp(&a.played_at));
		found
	}

	/// Every replay anywhere, newest first, with no file opened; and which
	/// demos directories could be listed, so that one that could not is not
	/// taken for one whose games were all deleted.
	pub fn replay_listing(&self) -> ReplayListing {
		let mut listing = ReplayListing::default();
		for dir in self.dirs.all() {
			let Ok(entries) = replays::entries(dir) else {
				continue;
			};
			listing.listed.push(dir.join("demos"));
			listing.entries.extend(entries);
		}
		listing
			.entries
			.sort_by(|a, b| b.played_at.cmp(&a.played_at));
		listing
	}

	/// The map archive named after its display name.
	pub fn has_map(&self, display_name: &str) -> bool {
		self.map_file(display_name, &ARCHIVES).is_some()
	}

	/// The map archive in any data directory whose file name is the one BAR
	/// would give `display_name`, with an extension among `exts`.
	///
	/// Compared with the case folded away, because only BAR's own downloads
	/// are lowercased: a map installed by hand keeps whatever capitalisation
	/// its author gave the file. An exact comparison finds such a map on
	/// Windows and macOS, whose file systems fold case for us, and misses it
	/// on Linux -- where the room would then offer to download a map that is
	/// sitting right there.
	fn map_file(&self, display_name: &str, exts: &[&str]) -> Option<PathBuf> {
		let stem = archive_stem(display_name);
		if stem.is_empty() {
			return None;
		}
		self.dirs.all().find_map(|dir| {
			std::fs::read_dir(dir.join("maps"))
				.ok()?
				.filter_map(Result::ok)
				.find_map(|entry| {
					let path = entry.path();
					let ext = path.extension()?.to_str()?.to_ascii_lowercase();
					if !exts.contains(&ext.as_str()) {
						return None;
					}
					(path.file_stem()?.to_str()?.to_ascii_lowercase() == stem).then_some(path)
				})
		})
	}

	/// The archive a map's display name resolves to, where one is on the disk.
	///
	/// The same name-to-file rule [`Self::has_map`] asks with, so anything
	/// that says it has a map can also hand over the file. `.sdd` is a
	/// directory rather than a file and so is not offered.
	pub fn map_archive(&self, display_name: &str) -> Option<PathBuf> {
		self.map_file(display_name, &["sd7", "sdz"])
			.filter(|path| path.is_file())
	}

	/// What a map can be read from, an unpacked `.sdd` included, by the same
	/// name-to-file rule. The comparison is against what the directory lists,
	/// so a name cannot reach anything outside it.
	pub fn map_source(&self, display_name: &str) -> Option<PathBuf> {
		self.map_file(display_name, &ARCHIVES)
	}

	/// A rapid package whose display name matches, downloaded into `packages/`.
	///
	/// Unpacked `games/*.sdd` are deliberately not matched by name: their
	/// directory is named for the repository (`Beyond-All-Reason.sdd`), not for
	/// the version a room asks for, so any match would be a guess. Reading the
	/// name out of each `modinfo.lua` is what that would take.
	pub fn has_game(&self, display_name: &str) -> bool {
		self.rapid_md5(display_name)
			.is_some_and(|md5| self.any_has(Path::new("packages").join(format!("{md5}.sdp"))))
			|| self.game_archive(display_name).is_some()
	}

	/// The archive named `name` that a game on `engine` would load: one of
	/// that engine's own base archives, else a game installed as a file, else
	/// a rapid package.
	///
	/// A `rapid://<tag>` name is the version that tag points at here, as the
	/// engine reads one (`RapidHandler.cpp`, `GetRapidPackageFromTag`): how a
	/// mod depends on whichever BAR build `byar:test` is.
	pub fn archive_named(&self, engine: &str, name: &str) -> Option<PathBuf> {
		let tagged;
		let name = match name.strip_prefix("rapid://") {
			Some(tag) => {
				tagged = self.rapid_entries().find(|entry| entry.tag == tag)?.name;
				tagged.as_str()
			}
			None => name,
		};
		let base = self
			.find_engine(engine)
			.map(|found| found.content.join("base"));
		let mut pending: Vec<PathBuf> = base.into_iter().collect();
		while let Some(dir) = pending.pop() {
			for path in std::fs::read_dir(&dir)
				.into_iter()
				.flatten()
				.filter_map(Result::ok)
				.map(|entry| entry.path())
			{
				if path.is_dir() && path.extension().is_none() {
					pending.push(path);
				} else if game_names::of(&path).as_deref() == Some(name) {
					return Some(path);
				}
			}
		}
		self.game_archive(name).or_else(|| self.rapid_package(name))
	}

	/// The rapid package of the game `display_name`, in whichever data
	/// directory has it.
	fn rapid_package(&self, display_name: &str) -> Option<PathBuf> {
		let md5 = self.rapid_md5(display_name)?;
		self.dirs
			.all()
			.map(|dir| dir.join("packages").join(format!("{md5}.sdp")))
			.find(|sdp| sdp.is_file())
	}

	/// An archive under `games/` by its file name, in any data directory: how
	/// the engine finds an archive no name inside it answers to. `None` for a
	/// name that is not one plain file name.
	pub fn archive_file(&self, file_name: &str) -> Option<PathBuf> {
		let plain = !file_name.is_empty()
			&& !file_name.starts_with('.')
			&& !file_name.contains(['/', '\\', ':']);
		if !plain {
			return None;
		}
		self.dirs
			.all()
			.map(|dir| dir.join("games").join(file_name))
			.find(|path| path.exists())
	}

	/// `display_name`: one a download that was not rapid's put there, or one
	/// put there by hand. Asked of each archive's `modinfo.lua`, since the
	/// engine goes by that and not by the file's name.
	pub fn game_archive(&self, display_name: &str) -> Option<PathBuf> {
		self.dirs
			.all()
			.filter_map(|dir| std::fs::read_dir(dir.join("games")).ok())
			.flatten()
			.filter_map(Result::ok)
			.map(|entry| entry.path())
			.find(|path| game_names::of(path).as_deref() == Some(display_name))
			.or_else(|| self.dev_folder(display_name))
	}

	/// One file out of the installed game, by the version a room reports.
	///
	/// Rapid first, then the unpacked `games/*.sdd` of that name, for anyone
	/// running a checkout of the game itself. `None` when the game is not
	/// installed, which is a normal state and not an error.
	pub fn game_file(&self, display_name: &str, file: &str) -> Option<Vec<u8>> {
		if let Some(md5) = self.rapid_md5(display_name)
			&& let Some(bytes) = self
				.dirs
				.all()
				.find_map(|dir| archive::from_package(dir, &md5, file).ok())
		{
			return Some(bytes);
		}
		std::fs::read(self.unpacked_game(display_name)?.join(file)).ok()
	}

	/// The unpacked `games/*.sdd` whose `modinfo.lua` names it `display_name`.
	fn unpacked_game(&self, display_name: &str) -> Option<PathBuf> {
		self.game_archive(display_name).filter(|game| game.is_dir())
	}

	/// What `read` makes of `game`, or while that version has no answer -- it
	/// is not installed, is damaged, or says it in a way `read` does not know
	/// -- of the newest installed version of the same game that has one. With
	/// the version that answered.
	///
	/// For describing a game, never for playing it: a launch and a sync check
	/// are about the one version.
	pub fn read_nearest<T>(
		&self,
		game: &str,
		read: impl Fn(&str) -> Option<T>,
	) -> Option<(String, T)> {
		let others = || {
			self.installed_games()
				.into_iter()
				.filter(|name| name != game && line(name) == line(game))
		};
		std::iter::once(game.to_owned())
			.chain(std::iter::once_with(others).flatten())
			.find_map(|version| read(&version).map(|found| (version, found)))
	}

	/// Every file under `prefix` in the game with this display name --
	/// `units/` for what the game can build. Empty when the game is not here.
	pub fn game_files(&self, display_name: &str, prefix: &str) -> Vec<String> {
		let wanted = prefix.to_ascii_lowercase();
		if let Some(md5) = self.rapid_md5(display_name)
			&& let Some(files) = self
				.dirs
				.all()
				.find_map(|dir| archive::package_files(dir, &md5).ok())
		{
			return files
				.into_iter()
				.filter(|file| file.to_ascii_lowercase().starts_with(&wanted))
				.collect();
		}
		self.unpacked_game(display_name)
			.map(|game| archive::unpacked_files(&game, prefix))
			.unwrap_or_default()
	}

	/// The text of every file under `prefix` in the rapid package of that name,
	/// by the file's: [`Self::game_file`] looks for the package anew each time.
	pub fn package_texts(&self, display_name: &str, prefix: &str) -> Vec<(String, String)> {
		let Some(package) = self
			.rapid_md5(display_name)
			.map(|md5| Path::new("packages").join(format!("{md5}.sdp")))
		else {
			return Vec::new();
		};
		let files = self
			.dirs
			.all()
			.find_map(|dir| archive::pooled_files(&dir.join(&package)).ok());
		files
			.unwrap_or_default()
			.into_iter()
			.filter(|(file, _)| file.to_ascii_lowercase().starts_with(prefix))
			.filter_map(|(file, object)| Some((file, archive::unpooled(&object).ok()?)))
			.map(|(file, bytes)| (file, String::from_utf8_lossy(&bytes).into_owned()))
			.collect()
	}

	/// Scans every rapid index for the version with this display name.
	fn rapid_md5(&self, display_name: &str) -> Option<String> {
		// An index line whose name field is empty would otherwise answer for
		// a room that names no game at all, and report it as installed.
		if display_name.is_empty() {
			return None;
		}
		self.rapid_entries()
			.find(|entry| entry.name == display_name)
			.map(|entry| entry.md5)
	}

	/// The rapid package the engine loads for `display_name`, installed
	/// here, by its md5. `None` when no index here lists one, when it is not
	/// installed, or when a file under `games/` carries the name too: the
	/// engine finds a game by the name inside it, so no package can vouch
	/// for what it would load then.
	pub fn package_of(&self, display_name: &str) -> Option<String> {
		if self.game_archive(display_name).is_some() {
			return None;
		}
		let md5 = self.rapid_md5(display_name)?;
		self.any_has(Path::new("packages").join(format!("{md5}.sdp")))
			.then_some(md5)
	}

	/// Whether an index kept for `host` (`<data>/rapid/<host>/<repo>/versions.gz`)
	/// lists `display_name` as the package `md5`: what is known of a
	/// server's word without asking it.
	pub fn listed_under(&self, host: &str, display_name: &str, md5: &str) -> bool {
		self.dirs
			.all()
			.filter_map(|dir| std::fs::read_dir(dir.join("rapid").join(host)).ok())
			.flatten()
			.filter_map(Result::ok)
			.filter_map(|repo| std::fs::File::open(repo.path().join("versions.gz")).ok())
			.flat_map(|file| {
				BufReader::new(GzDecoder::new(file))
					.lines()
					.map_while(Result::ok)
			})
			.any(|line| {
				// tag,md5,depends,name
				let fields: Vec<&str> = line.splitn(4, ',').map(str::trim).collect();
				matches!(fields.as_slice(), [_, held, _, name] if *held == md5 && *name == display_name)
			})
	}

	/// Every line of every rapid index, read as it is asked for.
	///
	/// ponytail: the first index to hold a tag answers for it; the engine
	/// prefers repos.springrts.com's and warns about any other tie, which no
	/// index here has yet.
	fn rapid_entries(&self) -> impl Iterator<Item = RapidEntry> {
		self.rapid_indexes()
			.into_iter()
			.filter_map(|index| std::fs::File::open(index).ok())
			.flat_map(|file| {
				BufReader::new(GzDecoder::new(file))
					.lines()
					.map_while(Result::ok)
			})
			.filter_map(|line| {
				// tag,md5,depends,name
				let mut fields = line.split(',');
				let (Some(tag), Some(md5), Some(_depends), Some(name)) =
					(fields.next(), fields.next(), fields.next(), fields.next())
				else {
					return None;
				};
				if !is_md5(md5.trim()) {
					return None;
				}
				Some(RapidEntry {
					tag: tag.trim().to_owned(),
					md5: md5.trim().to_owned(),
					name: name.trim().to_owned(),
				})
			})
	}

	/// `<data>/rapid/<repo host>/<repo>/versions.gz`.
	fn rapid_indexes(&self) -> Vec<PathBuf> {
		let mut found = Vec::new();
		for hosts in self
			.dirs
			.all()
			.filter_map(|dir| std::fs::read_dir(dir.join("rapid")).ok())
		{
			for host in hosts.filter_map(Result::ok) {
				let Ok(repos) = std::fs::read_dir(host.path()) else {
					continue;
				};
				for repo in repos.filter_map(Result::ok) {
					let index = repo.path().join("versions.gz");
					if index.is_file() {
						found.push(index);
					}
				}
			}
		}
		found
	}
}

/// A map's spring name, guessed from its archive's file name.
///
/// As near an inverse of [`archive_stem`] as there is: the underscores were
/// spaces. The capitalisation is gone unless the file happens to have kept
/// it, and it does not have to be recovered -- the engine resolves a map name
/// by splitting it on whitespace and looking for each word, case folded, in
/// the names it scanned (`ArchiveNameResolver::GetMap`). What it cannot
/// resolve is a name with the underscores still in it: that is one word,
/// matching nothing, and the game stops before it starts with `Dependent
/// archive "..." not found`.
///
/// Only for a map the published index has never heard of -- one installed by
/// hand -- where there is nothing else to go on.
///
/// ponytail: a file named nothing like the map inside it (`mymap.sd7` holding
/// `Totally Different`) is still unresolvable; reading `mapinfo.lua` out of
/// the archive is what that would take.
pub fn map_name_from_stem(stem: &str) -> String {
	stem.replace('_', " ")
}

impl Library {
	/// The name a map calls itself, which is the name a room has to use.
	///
	/// The archive is asked before the file name is guessed from, because the
	/// guess is only right when the file was named after the map: most of
	/// BAR's are lowercase on disk and their maps are not. A guess that is
	/// wrong does not read oddly, it stops the game starting --
	/// `content::map_name` has the engine's own words for it.
	pub fn map_spring_name(&self, stem: &str) -> String {
		self.map_archive(stem)
			.as_deref()
			.and_then(map_name::of_archive)
			.unwrap_or_else(|| map_name_from_stem(stem))
	}
}

/// `Supreme Isthmus v2.1` → `supreme_isthmus_v2.1`, the archive naming BAR uses.
fn archive_stem(display_name: &str) -> String {
	display_name
		.trim()
		.to_lowercase()
		.replace(' ', "_")
		// A name is a file name here; anything that could escape the directory
		// must not survive.
		.replace(['/', '\\'], "")
}

#[cfg(test)]
mod tests {
	use std::io::Write;

	use super::*;

	#[test]
	fn a_map_can_be_read_from_its_archive_or_unpacked() {
		let dir = tempfile::tempdir().unwrap();
		let maps = dir.path().join("maps");
		std::fs::create_dir_all(maps.join("unpacked_1.0.sdd")).unwrap();
		std::fs::write(maps.join("packed_1.0.sd7"), b"").unwrap();
		let library = Library::new(dir.path().to_path_buf());

		assert_eq!(
			library.map_source("Packed 1.0"),
			Some(maps.join("packed_1.0.sd7"))
		);
		assert_eq!(
			library.map_source("Unpacked 1.0"),
			Some(maps.join("unpacked_1.0.sdd"))
		);
		assert_eq!(library.map_source("Absent 1.0"), None);
	}

	#[test]
	fn a_map_name_cannot_walk_out_of_the_maps_directory() {
		let dir = tempfile::tempdir().unwrap();
		std::fs::create_dir_all(dir.path().join("maps")).unwrap();
		std::fs::write(dir.path().join("secret_1.0.sd7"), b"").unwrap();
		let library = Library::new(dir.path().to_path_buf());

		assert_eq!(library.map_source("../secret 1.0"), None);
		assert_eq!(library.map_source("..\\secret 1.0"), None);
	}

	fn library() -> (tempfile::TempDir, Library) {
		let dir = tempfile::tempdir().unwrap();
		let root = dir.path();
		let engine = root.join("engine").join("recoil_2026.07.04");
		std::fs::create_dir_all(&engine).unwrap();
		std::fs::write(engine.join(recoil::ENGINE_BINARY), b"").unwrap();
		std::fs::create_dir_all(root.join("maps")).unwrap();
		std::fs::write(root.join("maps").join("supreme_isthmus_v2.1.sd7"), b"").unwrap();
		std::fs::create_dir_all(root.join("games").join("My Mod.sdd")).unwrap();
		std::fs::create_dir_all(root.join("packages")).unwrap();
		std::fs::write(
			root.join("packages")
				.join("abc12300000000000000000000000000.sdp"),
			b"",
		)
		.unwrap();

		let repo = root.join("rapid").join("repos-cdn.example").join("byar");
		std::fs::create_dir_all(&repo).unwrap();
		let mut index = flate2::write::GzEncoder::new(
			std::fs::File::create(repo.join("versions.gz")).unwrap(),
			flate2::Compression::fast(),
		);
		writeln!(
			index,
			"byar:git:aaa,abc12300000000000000000000000000,,Beyond All Reason test-31115-21dbf79"
		)
		.unwrap();
		writeln!(
			index,
			"byar:git:bbb,dddddddddddddddddddddddddddddddd,,Beyond All Reason test-99999-ffffff"
		)
		.unwrap();
		writeln!(
			index,
			"byar:test,abc12300000000000000000000000000,,Beyond All Reason test-31115-21dbf79"
		)
		.unwrap();
		writeln!(index, r"evil:test,\\evil.example\share\x,,Evil Game v1").unwrap();
		index.finish().unwrap();

		let library = Library::new(root);
		(dir, library)
	}

	#[test]
	fn package_of_names_the_rapid_package_the_engine_loads() {
		let (dir, library) = library();
		assert_eq!(
			library.package_of("Beyond All Reason test-31115-21dbf79"),
			Some("abc12300000000000000000000000000".to_owned())
		);
		assert_eq!(
			library.package_of("Beyond All Reason test-99999-ffffff"),
			None,
			"listed, not installed"
		);
		assert_eq!(library.package_of("Nothing v1"), None);
		// A file under games/ carrying the name is what the engine finds by
		// that name too: no package can vouch for it.
		std::fs::create_dir_all(dir.path().join("games").join("Shadow.sdd")).unwrap();
		std::fs::write(
			dir.path()
				.join("games")
				.join("Shadow.sdd")
				.join("modinfo.lua"),
			"name = \"Beyond All Reason\"
version = \"test-31115-21dbf79\"
",
		)
		.unwrap();
		assert_eq!(
			library.package_of("Beyond All Reason test-31115-21dbf79"),
			None
		);
	}

	#[test]
	fn listed_under_reads_the_index_kept_for_that_host() {
		let (_dir, library) = library();
		let name = "Beyond All Reason test-31115-21dbf79";
		let md5 = "abc12300000000000000000000000000";
		assert!(library.listed_under("repos-cdn.example", name, md5));
		assert!(!library.listed_under("elsewhere.example", name, md5));
		assert!(!library.listed_under(
			"repos-cdn.example",
			name,
			"dddddddddddddddddddddddddddddddd"
		));
	}

	#[test]
	fn a_room_we_can_play_reports_complete() {
		let (_dir, library) = library();
		let check = library.check(
			"2026.07.04",
			"Beyond All Reason test-31115-21dbf79",
			"Supreme Isthmus v2.1",
		);
		assert_eq!(
			check,
			Availability {
				engine: true,
				game: true,
				map: true
			}
		);
		assert!(check.complete());
		assert!(check.missing().is_empty());
	}

	/// An md5 is joined onto the package path, and on Windows a `\\host`
	/// path there is a network login to that host on the lookup alone.
	#[test]
	fn an_index_line_naming_its_package_by_a_path_is_never_read() {
		let (_dir, library) = library();
		assert!(library.rapid_md5("Evil Game v1").is_none());
		assert!(library.rapid_entries().all(|entry| is_md5(&entry.md5)));
	}

	#[test]
	fn a_rapid_tag_names_the_version_it_points_at_here() {
		let (dir, library) = library();
		let sdp = dir
			.path()
			.join("packages")
			.join("abc12300000000000000000000000000.sdp");
		assert_eq!(
			library.archive_named("2026.07.04", "rapid://byar:test"),
			Some(sdp)
		);
		assert_eq!(
			library.archive_named("2026.07.04", "rapid://byar:stable"),
			None
		);
		assert_eq!(library.archive_named("2026.07.04", "byar:test"), None);
	}

	#[test]
	fn anything_unresolved_counts_as_missing() {
		let (_dir, library) = library();
		// Known to rapid, but the package was never downloaded.
		let check = library.check(
			"2025.01.01",
			"Beyond All Reason test-99999-ffffff",
			"Some Other Map 1.0",
		);
		assert_eq!(
			check,
			Availability {
				engine: false,
				game: false,
				map: false
			}
		);
		assert!(!check.complete());
		assert_eq!(check.missing(), ["engine", "game", "map"]);
		// A game rapid has never heard of is missing, not an error.
		assert!(!library.has_game("Something Invented"));
	}

	/// A known gap, asserted so it is a decision rather than a surprise: an
	/// unpacked mod is invisible here until `modinfo.lua` is read.
	#[test]
	fn an_unpacked_sdd_is_not_matched_by_name() {
		let (_dir, library) = library();
		assert!(
			library
				.write_dir()
				.join("games")
				.join("My Mod.sdd")
				.is_dir()
		);
		assert!(!library.has_game("My Mod"));
	}

	#[test]
	fn a_game_installed_as_a_file_is_found_by_the_name_inside_it() {
		let dir = tempfile::tempdir().unwrap();
		let games = dir.path().join("games");
		std::fs::create_dir_all(games.join("SplinterFaction.sdd")).unwrap();
		std::fs::write(
			games.join("SplinterFaction.sdd").join("modinfo.lua"),
			"local modinfo = {\n\tname = \"SplinterFaction\",\n\tversion = \"0.1.86\",\n}\n",
		)
		.unwrap();
		let library = Library::new(DataDirs::only(dir.path()));
		assert!(library.has_game("SplinterFaction 0.1.86"));
		assert!(!library.has_game("SplinterFaction 0.1.87"));
	}

	#[test]
	fn only_a_games_own_checkout_is_a_dev_game() {
		let dir = tempfile::tempdir().unwrap();
		for (folder, name, version, modtype) in [
			("BAR.sdd", "Beyond All Reason", "$VERSION", 1),
			("BAR-feature.sdd", "Beyond All Reason", "$VERSION", 1),
			("BYAR-Chobby.sdd", "BYAR Chobby", "$VERSION", 5),
			("Packaged.sdd", "SplinterFaction", "0.1.86", 1),
		] {
			let game = dir.path().join("games").join(folder);
			std::fs::create_dir_all(&game).unwrap();
			std::fs::write(
				game.join("modinfo.lua"),
				format!(
					"return {{\n\tname = \"{name}\",\n\tversion = \"{version}\",\n\tmodtype = {modtype},\n}}\n"
				),
			)
			.unwrap();
		}
		let library = Library::new(DataDirs::only(dir.path()));
		let folders: Vec<String> = library
			.dev_games()
			.into_iter()
			.map(|game| format!("{} in {}", game.name, game.folder))
			.collect();
		assert_eq!(
			folders,
			[
				"Beyond All Reason $VERSION in BAR-feature.sdd",
				"Beyond All Reason $VERSION in BAR.sdd",
			]
		);
		assert!(library.has_game("Beyond All Reason $VERSION"));
		assert!(library.has_game("BAR-feature.sdd"), "told from its twin");
		assert!(!library.has_game("BYAR-Chobby.sdd"));
		// The newest of these is what a fresh room picks: never a checkout.
		assert!(library.installed_games().is_empty());
	}

	/// An unpacked game answers for the name its `modinfo.lua` gives, and
	/// only for that: another game's files are not this one's.
	#[test]
	fn an_unpacked_game_answers_only_for_its_own_name() {
		let dir = tempfile::tempdir().unwrap();
		for (folder, name) in [("A.sdd", "alpha"), ("B.sdd", "beta")] {
			let game = dir.path().join("games").join(folder);
			std::fs::create_dir_all(game.join("units")).unwrap();
			std::fs::write(
				game.join("modinfo.lua"),
				format!("local modinfo = {{\n\tname = \"{name}\",\n\tversion = \"1\",\n}}\n"),
			)
			.unwrap();
			std::fs::write(game.join("modoptions.lua"), name).unwrap();
			std::fs::write(game.join("units").join(format!("{name}.lua")), "").unwrap();
		}
		let library = Library::new(DataDirs::only(dir.path()));
		assert_eq!(
			library.game_file("beta 1", "modoptions.lua").as_deref(),
			Some(&b"beta"[..])
		);
		assert_eq!(library.game_files("beta 1", "units/"), ["units/beta.lua"]);
		assert_eq!(library.game_file("gamma 1", "modoptions.lua"), None);
		assert!(library.game_files("gamma 1", "units/").is_empty());
	}

	#[test]
	fn a_name_cannot_escape_the_data_directory() {
		let (_dir, library) = library();
		assert!(!library.has_map("../../etc/passwd"));
		assert_eq!(archive_stem("a/b\\c"), "abc");
	}
}

/// By name, then newest first within a name.
///
/// Neither of the two things this orders sorts right as plain text.
///
/// Engines are dated — `2026.07.04` — but an engine built from source is
/// `local-build`, which as text comes above every date and would otherwise be
/// the one a fresh room picked.
///
/// Games are worse: the list is every rapid package on the disk, so `Beyond
/// All Reason test-31232-3649678` sits beside `BYAR Chobby test-4627-9d085d9`,
/// and "newest" across two different things means nothing. Sorting the *name*
/// up and the *version* down is what keeps each game's own versions together
/// with its newest at the top, and puts the game whose name comes first at the
/// top of the lot — which is the only ordering between two of them that is
/// about anything at all.
///
/// So: text ascending, because it is a name; numbers descending, because they
/// are a version; and a name with no numbers in it last, which is where a
/// hand-built engine belongs among the releases.
pub fn newest_first(names: &mut [String]) {
	names.sort_by(|a, b| {
		// A name that says nothing about when it is goes to the bottom.
		has_digit(b)
			.cmp(&has_digit(a))
			.then_with(|| compare(&natural(a), &natural(b)))
			.then_with(|| a.cmp(b))
	});
}

/// The newest of `published` in the same line as `current`, when there is one
/// newer than `current` itself.
///
/// `current` is sorted along with the rest rather than looked up among them,
/// so a version nothing publishes -- a local build, one rapid has dropped --
/// is compared and not assumed stale.
pub fn newer_than(current: &str, published: &[String]) -> Option<String> {
	let ours = line(current);
	let mut same: Vec<String> = published
		.iter()
		.filter(|name| line(name) == ours)
		.cloned()
		.collect();
	same.push(current.to_owned());
	newest_first(&mut same);
	same.into_iter().next().filter(|newest| newest != current)
}

/// A game's line: its name up to where its version starts, which is what
/// keeps `Beyond All Reason test-31232` from being offered as an update to
/// `BYAR Chobby test-4627`.
fn line(name: &str) -> &str {
	name.split(|c: char| c.is_ascii_digit())
		.next()
		.unwrap_or("")
}

fn has_digit(name: &str) -> bool {
	name.chars().any(|c| c.is_ascii_digit())
}

fn compare(left: &[Run], right: &[Run]) -> Ordering {
	for pair in left.iter().zip(right.iter()) {
		let order = match pair {
			(Run::Text(a), Run::Text(b)) => a.cmp(b),
			(Run::Number(a), Run::Number(b)) => b.cmp(a),
			// A name that opens with its version outranks one behind a prefix,
			// so `2026.07.04` is offered above `recoil_2025.04.04`.
			(Run::Number(_), Run::Text(_)) => Ordering::Less,
			(Run::Text(_), Run::Number(_)) => Ordering::Greater,
		};
		if order != Ordering::Equal {
			return order;
		}
	}
	left.len().cmp(&right.len())
}

/// A name as the runs it is made of: text compared as text, digits as digits.
///
/// `u64` because a build number is at most a few million and a date has no
/// component that could overflow; anything longer than a `u64` is not a
/// version and falls back to being compared as the text it is.
fn natural(name: &str) -> Vec<Run> {
	let mut runs = Vec::new();
	let mut rest = name;
	while !rest.is_empty() {
		let digits = rest.starts_with(|c: char| c.is_ascii_digit());
		let end = rest
			.find(|c: char| c.is_ascii_digit() != digits)
			.unwrap_or(rest.len());
		let (run, tail) = rest.split_at(end);
		runs.push(match run.parse::<u64>() {
			Ok(number) if digits => Run::Number(number),
			_ => Run::Text(run.to_ascii_lowercase()),
		});
		rest = tail;
	}
	runs
}

/// A stretch of one kind.
#[derive(Debug, PartialEq, Eq)]
enum Run {
	Text(String),
	Number(u64),
}

impl Library {
	/// Every game version whose package is actually on the disk, newest name
	/// first. Rapid lists far more than is installed, so the `.sdp` decides:
	/// looked up in one listing of them, since asking the disk about each of a
	/// hundred thousand index lines takes seconds.
	pub fn installed_games(&self) -> Vec<String> {
		let packages: HashSet<OsString> = self
			.dirs
			.all()
			.filter_map(|dir| std::fs::read_dir(dir.join("packages")).ok())
			.flatten()
			.filter_map(Result::ok)
			.map(|entry| entry.file_name())
			.collect();
		let mut names: Vec<String> = self
			.rapid_entries()
			.filter(|entry| {
				!entry.name.is_empty()
					&& packages.contains(OsStr::new(&format!("{}.sdp", entry.md5)))
			})
			.map(|entry| entry.name)
			.collect();
		names.sort();
		names.dedup();
		newest_first(&mut names);
		names
	}

	/// Every checkout of a game's own repository under `games/`: a folder
	/// whose `modinfo.lua` still has the placeholder a packager writes the
	/// version over. A lobby menu's checkout is no game to play.
	pub fn dev_games(&self) -> Vec<DevGame> {
		// The engine passes over a second archive of the same file name.
		let mut seen = HashSet::new();
		let mut found: Vec<DevGame> = self
			.dirs
			.all()
			.filter_map(|dir| std::fs::read_dir(dir.join("games")).ok())
			.flatten()
			.filter_map(Result::ok)
			.map(|entry| entry.path())
			.filter(|path| path.is_dir())
			.filter_map(|path| {
				let folder = path.file_name()?.to_str()?.to_owned();
				let modinfo = map_name::modinfo(&path)?;
				let name = map_name::compose(&modinfo)?;
				(checksum::modtype(&modinfo) == 1
					&& name.ends_with(git::PLACEHOLDER)
					&& seen.insert(folder.to_lowercase()))
				.then_some(DevGame { name, folder })
			})
			.collect();
		found.sort_by(|a, b| (&a.name, &a.folder).cmp(&(&b.name, &b.folder)));
		found
	}

	/// The checkout in the folder `name`: how one of several checkouts of a
	/// game is told from the others, as the engine takes a file name too.
	fn dev_folder(&self, name: &str) -> Option<PathBuf> {
		if !name.ends_with(".sdd") {
			return None;
		}
		self.dev_games()
			.iter()
			.any(|game| game.folder == name)
			.then(|| self.archive_file(name))?
	}

	/// The archive file name of every installed map, without its extension.
	///
	/// This is the lowercased, underscored form — `acidicquarry_5.17` — not
	/// the spring name the engine wants in a start script. Recovering the
	/// capitalisation is the caller's problem, because nothing on disk records it.
	pub fn installed_map_files(&self) -> Vec<String> {
		let mut names: Vec<String> = self
			.dirs
			.all()
			.filter_map(|dir| std::fs::read_dir(dir.join("maps")).ok())
			.flatten()
			.filter_map(Result::ok)
			.filter_map(|entry| {
				let path = entry.path();
				let extension = path.extension()?.to_str()?;
				if extension != "sd7" && extension != "sdz" {
					return None;
				}
				Some(path.file_stem()?.to_str()?.to_owned())
			})
			.collect();
		names.sort();
		names.dedup();
		names
	}
}

#[cfg(test)]
mod union_tests {
	use super::*;

	/// Ours is empty; theirs has an engine, a map and a replay.
	fn split() -> (tempfile::TempDir, tempfile::TempDir, Library) {
		let ours = tempfile::tempdir().unwrap();
		let theirs = tempfile::tempdir().unwrap();
		let engine = theirs.path().join("engine").join("recoil_2026.07.04");
		std::fs::create_dir_all(&engine).unwrap();
		std::fs::write(engine.join(recoil::ENGINE_BINARY), b"").unwrap();
		std::fs::create_dir_all(theirs.path().join("maps")).unwrap();
		std::fs::write(
			theirs.path().join("maps").join("supreme_isthmus_v2.1.sd7"),
			b"",
		)
		.unwrap();
		std::fs::create_dir_all(theirs.path().join("demos")).unwrap();
		std::fs::write(
			theirs
				.path()
				.join("demos")
				.join("2026-08-29_13-17-21-351_Supreme Isthmus v2.1_2026.07.04.sdfz"),
			// An empty demo is a game still running, which `replays` leaves out.
			b"x",
		)
		.unwrap();
		let library = Library::new(DataDirs {
			write: ours.path().to_path_buf(),
			read: vec![theirs.path().to_path_buf()],
		});
		(ours, theirs, library)
	}

	#[test]
	fn another_installs_content_counts_as_ours_to_read() {
		let (_ours, theirs, library) = split();
		assert!(library.has_engine("2026.07.04"));
		assert!(library.has_map("Supreme Isthmus v2.1"));
		assert_eq!(
			library.find_engine("2026.07.04").unwrap(),
			recoil::EngineLayout::flat(theirs.path().join("engine").join("recoil_2026.07.04"))
		);
		assert_eq!(library.installed_engines(), ["2026.07.04"]);
		assert_eq!(library.installed_map_files(), ["supreme_isthmus_v2.1"]);
		assert_eq!(library.replays().len(), 1);
	}

	#[test]
	fn our_own_copy_wins_over_theirs() {
		let (ours, _theirs, library) = split();
		let engine = ours.path().join("engine").join("2026.07.04");
		std::fs::create_dir_all(&engine).unwrap();
		std::fs::write(engine.join(recoil::ENGINE_BINARY), b"").unwrap();
		assert_eq!(
			library.find_engine("2026.07.04").unwrap(),
			recoil::EngineLayout::flat(engine)
		);
		assert_eq!(library.installed_engines(), ["2026.07.04"], "listed once");
	}

	/// The room's own engine brings its pr-downloader from whichever install
	/// has it. Another stands in only when none does, and then the newest, not
	/// the folder name that sorts first.
	#[test]
	fn the_rooms_own_downloader_then_the_newest() {
		let (ours, theirs, library) = split();
		let install = |root: &Path, name: &str| {
			let dir = root.join("engine").join(name);
			std::fs::create_dir_all(&dir).unwrap();
			std::fs::write(dir.join(recoil::ENGINE_BINARY), b"").unwrap();
			std::fs::write(dir.join(recoil::DOWNLOADER_BINARY), b"").unwrap();
			dir.join(recoil::DOWNLOADER_BINARY)
		};
		install(ours.path(), "105.1.1-2590-gb9462a0 BAR105");
		let newest = install(ours.path(), "2026.09.02");
		let rooms = install(theirs.path(), "recoil_2025.06.24");

		assert_eq!(library.find_downloader("2025.06.24"), Some(rooms));
		assert_eq!(library.find_downloader("2025.01.6"), Some(newest));
	}
}

#[cfg(test)]
mod hand_installed_tests {
	use super::*;

	/// A map nobody publishes: installed by hand, under the capitalisation
	/// its author gave the file, and named by that file because the index has
	/// never heard of it.
	fn dropped_in(name: &str) -> (tempfile::TempDir, Library) {
		let dir = tempfile::tempdir().unwrap();
		let maps = dir.path().join("maps");
		std::fs::create_dir_all(&maps).unwrap();
		std::fs::write(maps.join(name), b"not really an archive").unwrap();
		let library = Library::new(dir.path());
		(dir, library)
	}

	/// The bug this fixes: the room took the file's name for the map's, and
	/// the engine stopped with `Dependent archive "frostycove_v1.13" not
	/// found` -- one word with an underscore in it resolves to nothing.
	#[test]
	fn a_file_name_becomes_a_name_the_engine_can_resolve() {
		assert_eq!(
			map_name_from_stem("FrostyCove_v1.13"),
			"FrostyCove v1.13",
			"the underscores were spaces"
		);
		// And it is the name the file is found by again, whichever case it
		// came in: the round trip is what the room checks with.
		assert_eq!(
			archive_stem(&map_name_from_stem("FrostyCove_v1.13")),
			"frostycove_v1.13"
		);
		assert_eq!(
			map_name_from_stem("supreme_isthmus_v2.1"),
			"supreme isthmus v2.1"
		);
	}

	#[test]
	fn a_map_keeping_its_own_capitalisation_is_found_on_every_file_system() {
		let (_dir, library) = dropped_in("FrostyCove_v1.13.sd7");
		let name = map_name_from_stem("FrostyCove_v1.13");
		assert!(library.has_map(&name), "the room must not call it missing");
		assert!(
			library.map_archive(&name).is_some(),
			"and the host must be able to hand the file over"
		);
		// The lowercased spelling BAR would have used finds it too.
		assert!(library.has_map("frostycove v1.13"));
		assert!(!library.has_map("Some Other Map v1"));
	}

	#[test]
	fn a_directory_map_counts_as_installed_but_is_not_handed_over() {
		let dir = tempfile::tempdir().unwrap();
		std::fs::create_dir_all(dir.path().join("maps").join("Loose_Map_v1.sdd")).unwrap();
		let library = Library::new(dir.path());
		assert!(library.has_map("Loose Map v1"));
		assert_eq!(
			library.map_archive("Loose Map v1"),
			None,
			"not one file to send"
		);
	}
}

#[cfg(test)]
mod listing_tests {
	use std::io::Write;

	use super::*;

	#[test]
	fn only_maps_are_listed_and_only_by_stem() {
		let dir = tempfile::tempdir().unwrap();
		let maps = dir.path().join("maps");
		std::fs::create_dir_all(&maps).unwrap();
		for name in [
			"acidicquarry_5.17.sd7",
			"acidicquarry_5.17.sd7.md5.gz",
			"old_map.sdz",
			"notes.txt",
		] {
			std::fs::write(maps.join(name), b"x").unwrap();
		}

		assert_eq!(
			Library::new(dir.path()).installed_map_files(),
			vec!["acidicquarry_5.17", "old_map"]
		);
	}

	#[test]
	fn a_replay_listing_names_only_the_demos_directories_it_could_read() {
		let dir = tempfile::tempdir().unwrap();
		let write = dir.path().join("write");
		let demos = write.join("demos");
		std::fs::create_dir_all(&demos).unwrap();
		std::fs::write(
			demos.join("2026-08-29_09-14-10-623_Ditched_V1_2026.07.04.sdfz"),
			b"x",
		)
		.unwrap();
		let library = Library::new(DataDirs {
			write,
			read: vec![dir.path().join("unplugged")],
		});

		let listing = library.replay_listing();

		assert_eq!(listing.listed, vec![demos]);
		assert_eq!(listing.entries.len(), 1);
	}

	#[test]
	fn a_directory_with_no_maps_lists_nothing() {
		let dir = tempfile::tempdir().unwrap();
		assert!(Library::new(dir.path()).installed_map_files().is_empty());
		assert!(Library::new(dir.path()).installed_games().is_empty());
	}

	fn ordered(names: &[&str]) -> Vec<String> {
		let mut held: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
		newest_first(&mut held);
		held
	}

	#[test]
	fn engines_come_newest_first_with_a_hand_built_one_last() {
		// As text `local-build` outranks every date, which would make it the
		// one a fresh room picked.
		assert_eq!(
			ordered(&["2025.04.01", "local-build", "2026.07.04", "2026.07.03"]),
			["2026.07.04", "2026.07.03", "2025.04.01", "local-build"]
		);
	}

	#[test]
	fn a_build_number_is_compared_as_a_number_not_as_text() {
		// The day BAR's build number gains a digit, text ordering puts the
		// newest game at the bottom.
		assert_eq!(
			ordered(&[
				"Beyond All Reason test-9999-aaa",
				"Beyond All Reason test-100000-bbb",
				"Beyond All Reason test-31232-ccc",
			]),
			[
				"Beyond All Reason test-100000-bbb",
				"Beyond All Reason test-31232-ccc",
				"Beyond All Reason test-9999-aaa",
			]
		);
	}

	fn published() -> Vec<String> {
		[
			"Beyond All Reason test-31232-ccc",
			"BYAR Chobby test-4627-9d0",
		]
		.iter()
		.map(|n| (*n).to_owned())
		.collect()
	}

	#[test]
	fn a_newer_version_is_offered_only_from_the_games_own_line() {
		assert_eq!(
			newer_than("Beyond All Reason test-31115-aaa", &published()).as_deref(),
			Some("Beyond All Reason test-31232-ccc")
		);
		// Current, and ahead of everything rapid lists, both mean no offer.
		assert_eq!(
			newer_than("Beyond All Reason test-31232-ccc", &published()),
			None
		);
		assert_eq!(
			newer_than("Beyond All Reason test-99999-zzz", &published()),
			None
		);
		// Nothing of this game's is published, so there is nothing to say.
		assert_eq!(newer_than("Zero-K v1.2", &published()), None);
	}

	#[test]
	fn a_test_engine_ahead_of_the_one_bar_plays_on_is_left_alone() {
		let plays_on = ["2026.09.03".to_owned()];
		assert_eq!(
			newer_than("2026.09.02", &plays_on).as_deref(),
			Some("2026.09.03")
		);
		assert_eq!(newer_than("2026.11.06", &plays_on), None);
	}

	#[test]
	fn a_date_outranks_a_prefixed_one_rather_than_sorting_under_its_prefix() {
		assert_eq!(
			ordered(&["recoil_2025.04.04", "2026.07.04"]),
			["2026.07.04", "recoil_2025.04.04"]
		);
	}

	#[test]
	fn names_with_nothing_to_go_on_are_at_least_alphabetical() {
		assert_eq!(
			ordered(&["local-build", "another-build"]),
			["another-build", "local-build"]
		);
	}

	/// Three BAR packages and a Chobby one on the disk; rapid lists a fourth
	/// BAR version that is not.
	fn several_versions() -> (tempfile::TempDir, Library) {
		let dir = tempfile::tempdir().unwrap();
		let repo = dir.path().join("rapid").join("repos.example").join("byar");
		std::fs::create_dir_all(&repo).unwrap();
		std::fs::create_dir_all(dir.path().join("packages")).unwrap();
		let mut index = flate2::write::GzEncoder::new(
			std::fs::File::create(repo.join("versions.gz")).unwrap(),
			flate2::Compression::fast(),
		);
		for (digit, name, installed) in [
			("1", "Beyond All Reason test-900-aaa", true),
			("2", "Beyond All Reason test-1100-bbb", true),
			("3", "Beyond All Reason test-1000-ccc", true),
			("4", "Beyond All Reason test-1200-ddd", false),
			("5", "BYAR Chobby test-9999-eee", true),
		] {
			let md5 = digit.repeat(32);
			writeln!(index, "byar:git:{digit},{md5},,{name}").unwrap();
			if installed {
				let package = dir.path().join("packages").join(format!("{md5}.sdp"));
				std::fs::write(package, b"").unwrap();
			}
		}
		index.finish().unwrap();
		let library = Library::new(DataDirs::only(dir.path()));
		(dir, library)
	}

	/// The versions `read_nearest` asks for `game`, in order, when `readable`
	/// says which of them has an answer; and the one that gave it.
	fn asked(
		library: &Library,
		game: &str,
		readable: impl Fn(&str) -> bool,
	) -> (Vec<String>, Option<String>) {
		let asked = std::cell::RefCell::new(Vec::new());
		let answer = library.read_nearest(game, |version| {
			asked.borrow_mut().push(version.to_owned());
			readable(version).then_some(())
		});
		(asked.into_inner(), answer.map(|(version, ())| version))
	}

	#[test]
	fn a_version_that_is_here_answers_for_itself() {
		let (_dir, library) = several_versions();
		let game = "Beyond All Reason test-900-aaa";
		assert_eq!(
			asked(&library, game, |version| library.has_game(version)),
			(vec![game.to_owned()], Some(game.to_owned())),
			"the newer ones are not even asked"
		);
	}

	#[test]
	fn a_missing_version_is_answered_by_the_newest_one_here() {
		let (_dir, library) = several_versions();
		let (_, answered) = asked(&library, "Beyond All Reason test-1200-ddd", |version| {
			library.has_game(version)
		});
		assert_eq!(answered.as_deref(), Some("Beyond All Reason test-1100-bbb"));
	}

	#[test]
	fn a_version_that_cannot_be_read_is_passed_over() {
		let (_dir, library) = several_versions();
		let (asked, answered) = asked(&library, "Beyond All Reason test-1100-bbb", |version| {
			version.contains("test-900")
		});
		assert_eq!(answered.as_deref(), Some("Beyond All Reason test-900-aaa"));
		assert_eq!(asked.len(), 3, "each version once: {asked:?}");
	}

	#[test]
	fn another_game_never_answers() {
		let (_dir, library) = several_versions();
		assert_eq!(
			asked(&library, "SplinterFaction 0.1.86", |_| false),
			(vec!["SplinterFaction 0.1.86".to_owned()], None)
		);
		let (asked, _) = asked(&library, "BYAR Chobby test-1-fff", |_| false);
		assert!(asked.iter().all(|name| name.starts_with("BYAR Chobby")));
	}

	/// The games list is every rapid package on the disk, so BAR sits beside
	/// the Chobby menu archive. "Newest" across the two means nothing; what
	/// keeps a room from opening on the lobby menu is ordering the name up and
	/// the version down.
	#[test]
	fn each_games_versions_stay_together_with_its_newest_on_top() {
		assert_eq!(
			ordered(&[
				"BYAR Chobby test-4627-9d085d9",
				"Beyond All Reason test-31221-719595a",
				"BYAR Chobby test-4600-aaaaaaa",
				"Beyond All Reason test-31232-3649678",
			]),
			[
				"Beyond All Reason test-31232-3649678",
				"Beyond All Reason test-31221-719595a",
				"BYAR Chobby test-4627-9d085d9",
				"BYAR Chobby test-4600-aaaaaaa",
			]
		);
	}
}
