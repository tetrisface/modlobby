//! The engine's runs through a recording.
//!
//! Always in modlobby's sandbox with no network, in folders of its own: the
//! recording holds other people's words and the game's Lua reads them. The
//! player's content is read through links and none of their widgets, settings
//! or replays are seen.

use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use content::DataDirs;
use lobby_runtime::mods::{self, ModsLayout};
use lobby_runtime::{launch, orphan};
use sandbox::{Confined, Confinement};

use crate::shelf::Shelf;
use crate::shots::{FPS, FootageMoment, SHOT, Scan, Shot};

/// The film's size.
pub(crate) const SIZE: (u32, u32) = (1920, 1080);
/// How often the engine's log is read.
const POLL: Duration = Duration::from_millis(250);
/// How often a match is looked for: it lists every process.
const LOOK: Duration = Duration::from_secs(2);
/// How long the engine may say nothing: a large map loads for minutes on an
/// old computer.
const STALL: Duration = Duration::from_secs(600);
/// How long the engine may take to end after its last word.
const QUIT: Duration = Duration::from_secs(10);
/// How far a replay may go past its recording's end, in frames. The engine
/// itself never ends one.
const PAST: i32 = 60 * FPS;
/// What is left of the memory for the player's own game.
const KEPT: u64 = 8 << 30;
/// What a search takes in a large battle, 6 GB, and some more.
const NEED: u64 = 7 << 30;
/// The cores an engine keeps busy.
const CORES: usize = 3;
/// Cores with less work than this between them, in percent of all they can
/// do, are free for an engine.
const IDLE: f32 = 10.0;
/// How long the cores are watched for.
const SAMPLE: Duration = Duration::from_secs(1);
/// What a run may write before its pictures are made into stills, and more.
const ROOM: u64 = 3 << 30;

#[derive(Debug, thiserror::Error)]
pub enum Error {
	#[error("the recording cannot be read: {0}")]
	Recording(#[from] content::demo::Error),
	#[error("the recording has no team of this player's own")]
	NoTeam,
	#[error("engine {0} is not installed")]
	NoEngine(String),
	#[error("{0}")]
	Sandbox(String),
	#[error("the disk needs 3 GB free")]
	NoRoom,
	#[error("{0}")]
	Io(#[from] io::Error),
	#[error("a match started")]
	Match,
	/// From the checksum of this frame on.
	#[error("the engine does not play this recording as the battle was")]
	Desync(i32),
	#[error("the game did not start modlobby's camera")]
	NoCamera,
	#[error("the game ran out of memory for its scripts")]
	Memory,
	#[error("the engine stood still for ten minutes")]
	Stalled,
	#[error("the engine ended before the recording did")]
	Ended,
	#[error("the recording ends another way than the battle did")]
	Outcome,
	#[error("filming stopped: {0}")]
	Camera(String),
	/// What an earlier search of the same recording came to.
	#[error("{0}")]
	Unfit(String),
}

/// A recording, and whose battle it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Battle {
	pub recording: PathBuf,
	pub engine: String,
	pub game: String,
	pub map: String,
	pub team: u32,
	/// The team's allies' number.
	pub side: u32,
	pub won: bool,
	/// Nobody else was there, watching or playing.
	pub alone: bool,
	/// How long it was, in frames of the game.
	pub frames: i32,
}

impl Battle {
	/// `account`'s battle as the start of its recording has it.
	pub fn read(recording: &Path, account: u32, won: bool) -> Result<Self, Error> {
		let head = content::demo::head(recording)?;
		let script = recoil::script_read::parse(&head.script);
		let playing = || script.players.values().filter(|player| !player.spectator);
		let team = playing()
			.find(|player| player.account_id == Some(account))
			.and_then(|player| player.team)
			// Two people on one team: whose hits these are cannot be told.
			.filter(|team| {
				playing()
					.filter(|player| player.team == Some(*team))
					.count()
					== 1
			})
			.ok_or(Error::NoTeam)?;
		let side = script.teams.get(&team).and_then(|team| team.ally_team);
		let named = |key: &str| script.game.get(key).cloned().unwrap_or_default();
		Ok(Self {
			recording: recording.to_owned(),
			engine: head.engine,
			game: named("gametype"),
			map: named("mapname"),
			team,
			side: side.ok_or(Error::NoTeam)?,
			won,
			alone: script.players.len() == 1,
			// One that was cut short has no end to go by.
			frames: (head.length.ok_or(Error::Outcome)?.game as i32).saturating_mul(FPS),
		})
	}
}

/// How far a run is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
	/// A match is being played; the run starts, or starts over, after it.
	Waiting,
	/// The engine starts and loads the map.
	Loading,
	/// It plays the recording, from 0 to 1.
	Playing(f64),
}

/// Whether the player runs an engine besides the process given.
pub type Playing = Arc<dyn Fn(Option<u32>) -> bool + Send + Sync>;

/// Looks for a match among the engines in `dirs`.
pub fn playing(dirs: &DataDirs) -> Playing {
	let roots = orphan::engine_roots(dirs);
	Arc::new(move |own| {
		let mut processes = orphan::processes();
		processes.retain(|process| Some(process.pid) != own);
		orphan::engine_runs(&processes, &roots)
	})
}

/// An engine's place among those that search side by side, and the logical
/// CPUs it is held to, a bit each: two engines left alone take the same.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Slot {
	pub number: u16,
	pub cpus: Option<u64>,
}

/// The engines that may search `wanted` battles side by side on this
/// computer now.
pub fn slots(wanted: usize) -> Vec<Slot> {
	let mut system = sysinfo::System::new();
	system.refresh_memory();
	system.refresh_cpu_usage();
	std::thread::sleep(SAMPLE);
	system.refresh_cpu_usage();
	let usage: Vec<f32> = system.cpus().iter().map(sysinfo::Cpu::cpu_usage).collect();
	let cores = sysinfo::System::physical_core_count().unwrap_or(usage.len());
	side_by_side(
		system.available_memory(),
		&usage,
		usage.len() / cores.max(1),
		wanted,
	)
}

/// One engine for each battle, as far as the `free` memory goes besides a
/// game of the player's own, each on three cores that have next to nothing
/// to do:
/// `usage` is each logical CPU's in percent, `threads` of them to a core.
fn side_by_side(free: u64, usage: &[f32], threads: usize, wanted: usize) -> Vec<Slot> {
	let most = (free.saturating_sub(KEPT) / NEED).min(wanted as u64) as usize;
	let block = CORES * threads.max(1);
	let blocks: Vec<u64> = usage
		.chunks_exact(block)
		.take(64 / block)
		.enumerate()
		.filter(|(_, cpus)| cpus.iter().sum::<f32>() < IDLE * block as f32)
		.map(|(at, _)| ((1 << block) - 1) << (at * block))
		.take(most)
		.collect();
	if blocks.len() < 2 {
		return vec![Slot::default()];
	}
	blocks
		.into_iter()
		.zip(0..)
		.map(|(cpus, number)| Slot {
			number,
			cpus: Some(cpus),
		})
		.collect()
}

/// The engine folders the studios of one generation play from, and their
/// starts one at a time. The sandbox keeps what it granted for each studio,
/// and to it all studios are one: a start takes back what it does not name,
/// which would be the folder the engine of the search beside it runs from.
#[derive(Debug, Clone, Default)]
pub struct Engines(Arc<tokio::sync::Mutex<Vec<PathBuf>>>);

/// The folders a start names: `own`, and those `held` of the studios beside
/// it, which its own are added to.
fn named(held: &mut Vec<PathBuf>, own: Vec<PathBuf>) -> Vec<PathBuf> {
	for dir in own {
		if !held.contains(&dir) {
			held.push(dir);
		}
	}
	held.clone()
}

pub struct Studio {
	dirs: DataDirs,
	folders: ModsLayout,
	confinement: Arc<dyn Confinement>,
	playing: Playing,
	/// Held while pictures are made into stills, which outlives a run that is
	/// stopped: the next one clears the folder they are read from.
	developing: Arc<Mutex<()>>,
	quit: Duration,
	slot: Slot,
	engines: Engines,
}

/// What a run is for.
#[derive(Clone, Copy)]
enum Run<'a> {
	Search,
	Film(&'a [Shot], &'a Shelf),
}

impl Studio {
	/// Works in `home`, with the content of `dirs`.
	pub fn new(
		dirs: DataDirs,
		home: &Path,
		confinement: Arc<dyn Confinement>,
		playing: Playing,
	) -> Self {
		Self {
			dirs,
			folders: ModsLayout {
				write: home.join("work"),
				builds: home.join("builds"),
				views: home.join("view"),
				grants: home.join("sandbox-grants.json"),
				settings: home.join("settings"),
			},
			confinement,
			playing,
			developing: Arc::default(),
			quit: QUIT,
			slot: Slot::default(),
			engines: Engines::default(),
		}
	}

	/// Searches beside other engines, at `slot`, with `engines` in common.
	/// Filming stays one at a time.
	pub fn beside(mut self, slot: Slot, engines: &Engines) -> Self {
		self.slot = slot;
		self.engines = engines.clone();
		self
	}

	/// Plays the battle once without pictures, to find its moments. A battle
	/// searched before is not played again.
	pub async fn search(
		&self,
		battle: &Battle,
		shelf: &Shelf,
		say: &(dyn Fn(Step) + Sync),
	) -> Result<Scan, Error> {
		if let Some(found) = shelf.scan() {
			return Ok(found);
		}
		if let Some(why) = shelf.unfit(battle.frames) {
			return Err(Error::Unfit(why));
		}
		let said = self.run(battle, Run::Search, say).await;
		settle(said, battle, shelf, &self.config())?;
		shelf.scan().ok_or(Error::Ended)
	}

	/// Films those of `shots` that are not on the shelf, in one run.
	pub async fn film(
		&self,
		battle: &Battle,
		shots: &[Shot],
		shelf: &Shelf,
		say: &(dyn Fn(Step) + Sync),
	) -> Result<(), Error> {
		loop {
			let mut missing: Vec<Shot> = shots.to_vec();
			missing.retain(|shot| !shelf.has(shot));
			// The camera never goes back.
			missing.sort_by_key(|shot| shot.start);
			if missing.is_empty() {
				return Ok(());
			}
			match self.run(battle, Run::Film(&missing, shelf), say).await {
				// Shots that were finished are not filmed again.
				Err(Error::Match) => {}
				Err(Error::Desync(at)) => {
					for shot in &missing {
						shelf.drop_shot(shot)?;
					}
					return Err(Error::Desync(at));
				}
				Ok(_) if missing.iter().all(|shot| shelf.has(shot)) => return Ok(()),
				Ok(_) => return Err(Error::Ended),
				Err(err) => return Err(err),
			}
		}
	}

	/// The engine's last word on a run. A search that gives way to a match
	/// starts over after it; a film decides for itself what is left.
	async fn run(
		&self,
		battle: &Battle,
		run: Run<'_>,
		say: &(dyn Fn(Step) + Sync),
	) -> Result<Said, Error> {
		loop {
			while self.is_playing(None).await {
				say(Step::Waiting);
				tokio::time::sleep(LOOK).await;
			}
			say(Step::Loading);
			let engine = self.start(battle, run).await?;
			match (self.follow(engine, battle, run, say).await, run) {
				(Err(Error::Match), Run::Search) => {}
				(said, _) => return said,
			}
		}
	}

	async fn is_playing(&self, own: Option<u32>) -> bool {
		let playing = Arc::clone(&self.playing);
		blocking(move || playing(own)).await
	}

	fn config(&self) -> PathBuf {
		self.folders.write.join("LuaUI").join("Config")
	}

	async fn start(&self, battle: &Battle, run: Run<'_>) -> Result<Engine, Error> {
		if let Some(reason) = self.confinement.unavailable() {
			return Err(Error::Sandbox(reason));
		}
		let engine = content::Library::new(self.dirs.clone())
			.find_engine(&battle.engine)
			.filter(|engine| engine.bin.join(recoil::HEADLESS_BINARY).is_file())
			.ok_or_else(|| Error::NoEngine(battle.engine.clone()))?;
		let (widget, film) = match run {
			Run::Search => (search_widget(battle.team), false),
			Run::Film(shots, _) => (film_widget(shots), true),
		};
		let library = content::Library::new(self.dirs.clone());
		let game = battle.game.clone();
		let folders = self.folders.clone();
		let roots: Vec<PathBuf> = self.dirs.all().map(Path::to_owned).collect();
		let recording = battle.recording.clone();
		let developing = Arc::clone(&self.developing);
		let slot = self.slot;
		let (command, mut policy) = blocking(move || {
			let _done = developing.lock();
			if !room_for(&folders.write, ROOM) {
				return Err(Error::NoRoom);
			}
			// BAR's own widgets fill the memory its game shares with them, and a
			// search is seen by nobody.
			let off = if film {
				Vec::new()
			} else {
				widgets_of(&library, &game)
			};
			let recording = prepare(&folders.write, &recording, &widget, &off, film, slot)?;
			let views = mods::views_of(&folders, roots, CONTENT)?;
			let network = sandbox::Network::None;
			let grants = folders.grants.clone();
			let policy = mods::policy(&engine, &views, &folders, network, grants);
			let launch = recoil::Launch {
				engine,
				data_dir: folders.write.clone(),
				read_dirs: views.into_iter().map(|view| view.dir).collect(),
				target: recording.to_string_lossy().into_owned(),
				config: Some(folders.write.join(SETTINGS)),
				menu: None,
			};
			let command = if film {
				launch.command()
			} else {
				launch.headless()
			};
			Ok((command, policy))
		})
		.await?;
		// Held until the engine runs: the next start then names its folder.
		let mut engines = self.engines.0.lock().await;
		policy.exe_dirs = named(&mut engines, std::mem::take(&mut policy.exe_dirs));
		sandbox::probe::ensure(
			&self.confinement,
			&policy,
			&sandbox::probe_exe(),
			&self.folders.write.with_file_name("sandbox-probe.json"),
			&launch::os_build(),
			env!("CARGO_PKG_VERSION"),
		)
		.await
		.map_err(Error::Sandbox)?;
		tracing::info!(engine = %battle.engine, film, "playing a recording out of sight");
		let confinement = Arc::clone(&self.confinement);
		let cpus = slot.cpus.filter(|_| !film);
		blocking(move || confinement.spawn_unseen(&command, &policy, cpus))
			.await
			.map(|confined| Engine(Arc::new(confined)))
			.map_err(Error::Sandbox)
	}

	/// Follows a run by the engine's log until the engine ends, and says how
	/// far it is.
	async fn follow(
		&self,
		engine: Engine,
		battle: &Battle,
		run: Run<'_>,
		say: &(dyn Fn(Step) + Sync),
	) -> Result<Said, Error> {
		let last = match run {
			Run::Search => battle.frames,
			Run::Film(shots, _) => shots
				.iter()
				.map(|shot| shot.start + SHOT)
				.max()
				.unwrap_or(0),
		};
		let mut log = Log::of(&self.folders.write);
		let mut said = None;
		let mut differs = None;
		let (mut heard, mut looked) = (Instant::now(), Instant::now());
		let end = battle.frames.saturating_add(PAST);
		let mut stills = tokio::task::JoinSet::new();
		let ended = engine.0.wait();
		tokio::pin!(ended);
		let mut over = false;
		let done = loop {
			tokio::select! {
				_ = &mut ended => over = true,
				() = tokio::time::sleep(POLL) => {}
			}
			let words = log.read()?;
			match words.into_iter().find_map(|word| match word {
				Ok(Said::Frame(frame) | Said::Over(frame, _)) if !(0..=end).contains(&frame) => {
					Some(Error::Outcome)
				}
				Ok(Said::Frame(frame)) => {
					heard = Instant::now();
					say(Step::Playing(
						f64::from(frame.clamp(0, last)) / f64::from(last.max(1)),
					));
					None
				}
				// Two who agree are right, and what plays here is not the battle.
				Ok(word @ Said::Differs(frame, _)) => {
					let lost = battle.alone || differs.as_ref() == Some(&word);
					differs = Some(word);
					lost.then_some(Error::Desync(frame))
				}
				Ok(word) => {
					heard = Instant::now();
					said = Some(word);
					None
				}
				Err(err) => Some(err),
			}) {
				Some(err) => break Err(err),
				None if over || (said.is_some() && heard.elapsed() >= self.quit) => {
					break said.ok_or(Error::Ended);
				}
				None if heard.elapsed() > STALL => break Err(Error::Stalled),
				None => {}
			}
			if looked.elapsed() > LOOK {
				if self.is_playing(Some(engine.0.pid)).await {
					break Err(Error::Match);
				}
				looked = Instant::now();
			}
			if let Run::Film(shots, shelf) = run {
				match stills.try_join_next() {
					Some(taken) => taken.map_err(io::Error::other)??,
					None if stills.is_empty() => {
						stills.spawn_blocking(self.take(shots, shelf));
					}
					None => {}
				}
			}
		};
		if !over {
			engine.0.kill();
			ended.await;
		}
		if let Run::Film(shots, shelf) = run
			&& !matches!(done, Err(Error::Desync(_)))
		{
			// The lock keeps this behind a take still under way.
			blocking(self.take(shots, shelf)).await?;
			// What waited for the widget's word on a flood is not wanted again.
			let _ = std::fs::remove_dir_all(self.config().join(FRAMES));
		}
		done
	}

	/// Moves the pictures that are done to the shelf.
	fn take(&self, shots: &[Shot], shelf: &Shelf) -> impl FnOnce() -> io::Result<()> + use<> {
		let frames = self.config().join(FRAMES);
		let (shots, shelf) = (shots.to_vec(), shelf.clone());
		let developing = Arc::clone(&self.developing);
		move || {
			let _developing = developing.lock();
			shelf.take(&frames, &shots)
		}
	}
}

/// How often `scan.lua` writes out what it found, in frames. Checksums are
/// compared more often than that.
const WRITTEN: i32 = 900;

/// The frame a search is good to, and whether that is the battle's end. A
/// replay that left the real battle in its second half keeps what came
/// before: everybody's checksums agreed up to there.
fn kept(said: Result<Said, Error>, battle: &Battle) -> Result<(i32, bool), Error> {
	// The last time all was written out before the checksum that differs.
	let agreed = |differs: i32| (differs.div_euclid(WRITTEN) - 1) * WRITTEN;
	match said {
		Ok(Said::Over(end, winner)) => {
			// One side wins, or the recording was cut short.
			let winner: u32 = winner.parse().map_err(|_| Error::Outcome)?;
			if (winner == battle.side) == battle.won {
				Ok((end, true))
			} else {
				Err(Error::Outcome)
			}
		}
		Err(Error::Desync(at)) if agreed(at) >= battle.frames / 2 => Ok((agreed(at), false)),
		Ok(_) => Err(Error::Ended),
		Err(err) => Err(err),
	}
}

/// Keeps what a search came to: what it left in `found`, or that its battle
/// cannot be filmed, which the same recording says every time it is played.
fn settle(
	said: Result<Said, Error>,
	battle: &Battle,
	shelf: &Shelf,
	found: &Path,
) -> Result<(), Error> {
	match kept(said, battle) {
		Ok((end, whole)) => Ok(shelf.keep_scan(found, battle.team, end, whole)?),
		Err(err @ (Error::Desync(_) | Error::Outcome)) => {
			shelf.keep_unfit(battle.frames, &err.to_string())?;
			Err(err)
		}
		Err(err) => Err(err),
	}
}

/// A running engine, ended when nobody follows it any more.
struct Engine(Arc<Confined>);

impl Drop for Engine {
	fn drop(&mut self) {
		self.0.kill();
	}
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
	tokio::task::spawn_blocking(work)
		.await
		.expect("a run's own work does not panic")
}

/// Whether the disk `dir` is on has `bytes` free, as far as can be told.
fn room_for(dir: &Path, bytes: u64) -> bool {
	sysinfo::Disks::new_with_refreshed_list()
		.iter()
		.filter(|disk| dir.starts_with(disk.mount_point()))
		.max_by_key(|disk| disk.mount_point().components().count())
		.is_none_or(|disk| disk.available_space() >= bytes)
}

/// What a run sees of the data directories. The player's widgets, which any
/// other game may load, would draw into the film.
const CONTENT: &[&str] = &["games", "maps", "packages", "pool", "rapid"];

const SETTINGS: &str = "springsettings.cfg";
/// Where `capture.lua` puts its pictures, under the widgets' own folder.
const FRAMES: &str = "frames";

fn search_widget(team: u32) -> String {
	include_str!("scan.lua")
		.replace("TEAM_ID", &team.to_string())
		.replace("STOP_FRAME", "-1")
}

fn film_widget(shots: &[Shot]) -> String {
	let rows: Vec<String> = shots
		.iter()
		.map(|shot| {
			let kind = match shot.moment {
				_ if shot.card.is_some() => "victory",
				FootageMoment::Wide => "wide",
				FootageMoment::Damage => "damage",
				FootageMoment::Close => "close",
				_ => "kills",
			};
			let (start, x, z) = (shot.start, shot.x, shot.z);
			let (sx, sz) = shot.origin.unwrap_or((x, z));
			format!("{{start={start}, x={x}, z={z}, sx={sx}, sz={sz}, kind=\"{kind}\"}}")
		})
		.collect();
	let card = shots.iter().find_map(|shot| shot.card).unwrap_or(1);
	include_str!("capture.lua")
		.replace("SHOTS", &format!("{{{}}}", rows.join(", ")))
		.replace("ULTRA", "true")
		.replace("SHOT_LENGTH", &SHOT.to_string())
		.replace("VICTORY_NUMBER", &card.to_string())
		.replace("WIDTH", &SIZE.0.to_string())
		.replace("HEIGHT", &SIZE.1.to_string())
}

/// Makes the run's folder afresh and copies the recording there. What the
/// engine learnt about the archives stays: reading them all takes a minute.
fn prepare(
	write: &Path,
	recording: &Path,
	widget: &str,
	off: &[String],
	film: bool,
	slot: Slot,
) -> io::Result<PathBuf> {
	// An engine that was just ended lets go of its files a moment later.
	let mut tries = 0;
	while let Err(err) = clear(write) {
		tries += 1;
		if tries == 20 {
			return Err(err);
		}
		std::thread::sleep(Duration::from_millis(100));
	}
	let ui = write.join("LuaUI");
	std::fs::create_dir_all(ui.join("Widgets"))?;
	std::fs::create_dir_all(ui.join("Config").join(FRAMES))?;
	std::fs::write(ui.join("Widgets").join("wrapped.lua"), widget)?;
	std::fs::write(ui.join("Config").join("BYAR.lua"), widget_config(off, film))?;
	std::fs::write(write.join(SETTINGS), settings(film, slot))?;
	if !film {
		// BAR's loading screen switches the ground's mesh back on. An empty one
		// in the run's own folder is read in its place.
		std::fs::create_dir(write.join("LuaIntro"))?;
		std::fs::write(write.join("LuaIntro").join("main.lua"), "")?;
	}
	let demos = write.join("demos");
	std::fs::create_dir(&demos)?;
	let copy = demos.join(recording.file_name().ok_or(io::ErrorKind::InvalidInput)?);
	std::fs::copy(recording, &copy)?;
	Ok(copy)
}

/// The names of the widgets `game` ships.
fn widgets_of(library: &content::Library, game: &str) -> Vec<String> {
	["luaui/widgets/", "luaui/rmlwidgets/"]
		.iter()
		.flat_map(|folder| library.game_files(game, folder))
		.filter(|file| file.ends_with(".lua"))
		.filter_map(|file| library.game_file(game, &file))
		.filter_map(|text| widgets::local::declared_name(&text))
		.collect()
}

/// The widget settings of a run: ours is on, and those in `off` are not.
fn widget_config(off: &[String], film: bool) -> String {
	let off: String = off
		.iter()
		.filter(|name| !name.contains(['"', '\\', '\n']))
		.map(|name| format!(", [\"{name}\"] = {}", widgets::config::DISABLED))
		.collect();
	// BAR shakes the camera by the clock: how much of it a picture gets hangs
	// on how long the one before took to save.
	let data = if film {
		"CameraShake = {powerScale = 0}"
	} else {
		""
	};
	format!("return {{order = {{Wrapped = 1{off}}}, data = {{{data}}}, allowUserWidgets = true}}\n")
}

fn clear(write: &Path) -> io::Result<()> {
	mods::reset(write)?;
	for left in ["demos", "screenshots"] {
		match std::fs::remove_dir_all(write.join(left)) {
			Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
			_ => {}
		}
	}
	match std::fs::remove_file(write.join(LOG)) {
		Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
		_ => Ok(()),
	}
}

/// Where the first run plays its recording from, and each beside it one
/// further. The engine's own default is left to the game the player may start
/// meanwhile.
const PORT: u16 = 8453;

/// The engine's settings: a window of the film's size, everything the player
/// would see at its best, and all else off.
fn settings(film: bool, slot: Slot) -> String {
	let cores = std::thread::available_parallelism().map_or(1, usize::from);
	let held = slot
		.cpus
		.filter(|_| !film)
		.map_or(cores, |cpus| cpus.count_ones() as usize);
	let threads = (cores / 4).clamp(1, 6).min(held);
	let port = PORT + slot.number;
	let (width, height) = SIZE;
	let (shadows, smoothing) = if film { (4096, 4) } else { (2048, 0) };
	// A search draws nothing: the memory the engine sets aside for pictures,
	// for the ground's mesh and for its scripts is 2 GB it never fills.
	// The engine's own server hands a recording out no faster than keeps the
	// one watching at 60 % of a core, or at 75 % when told to go by the
	// busiest player.
	let lean = if film {
		""
	} else {
		"UseLuaMemPools = 0\nTextureMemPoolSize = 0\nROAM = 0\nSpeedControl = 2\n"
	};
	format!(
		"Fullscreen = 0
WindowBorderless = 0
WindowState = 0
XResolutionWindowed = {width}
YResolutionWindowed = {height}
Sound = 0
LogFlushLevel = 0
WorkerThreadCount = {threads}
LuaSocketEnabled = 0
HostPortDefault = {port}
VSync = 0
MinSimDrawBalance = 0.001
MinDrawFPS = 1
WatchdogTimeout = 240
VFSCacheArchiveFiles = 0
PreloadModels = 0
FPSClampPos = 0
UnitIconDist = 10000
Shadows = 1
ShadowMapSize = {shadows}
MSAALevel = {smoothing}
{lean}"
	)
}

const LOG: &str = "infolog.txt";

/// What a run's widget says in the engine's log.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Said {
	/// The frame it is at.
	Frame(i32),
	/// Somebody who was there had another battle at a frame, by its checksum.
	Differs(i32, String),
	/// The game was over at a frame, and who won.
	Over(i32, String),
	/// Every shot is taken.
	Filmed,
}

/// The engine's log as it grows.
struct Log {
	path: PathBuf,
	read: u64,
	/// A line that has not ended yet.
	rest: Vec<u8>,
}

impl Log {
	fn of(write: &Path) -> Self {
		Self {
			path: write.join(LOG),
			read: 0,
			rest: Vec::new(),
		}
	}

	/// What was said since the last time.
	fn read(&mut self) -> io::Result<Vec<Result<Said, Error>>> {
		let mut file = match std::fs::File::open(&self.path) {
			Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
			file => file?,
		};
		file.seek(SeekFrom::Start(self.read))?;
		self.read += file.read_to_end(&mut self.rest)? as u64;
		let whole = self.rest.iter().rposition(|byte| *byte == b'\n');
		let lines: Vec<u8> = self.rest.drain(..whole.map_or(0, |at| at + 1)).collect();
		Ok(String::from_utf8_lossy(&lines)
			.lines()
			.filter_map(said)
			.collect())
	}
}

/// What one line of the log means for a run. Only what follows the engine's
/// own stamp counts: players' chat is in there too.
fn said(line: &str) -> Option<Result<Said, Error>> {
	let (_, line) = line.strip_prefix("[t=")?.split_once("][f=")?;
	let (_, line) = line.split_once("] ")?;
	if let Some(other) = line.strip_prefix("Error: [DESYNC WARNING] checksum ") {
		let (theirs, rest) = other.split_once(' ')?;
		let (_, frame) = rest.rsplit_once(' ')?;
		return Some(Ok(Said::Differs(
			frame.trim_end().parse().ok()?,
			theirs.to_owned(),
		)));
	}
	if line.starts_with("Removed widget: Wrapped") {
		return Some(Err(Error::NoCamera));
	}
	// A paused recording can go on without its widgets.
	if line.starts_with("Fatal: [spring_lua_alloc_log_error]") {
		return Some(Err(Error::Memory));
	}
	let line = line.strip_prefix("WRAPPED ")?.trim_end();
	let words: Vec<&str> = line.split(", ").collect();
	Some(Ok(match words.as_slice() {
		["frame", frame] | ["captured", _, _, frame] => Said::Frame(frame.parse().ok()?),
		["result", frame, winner] => Said::Over(frame.parse().ok()?, (*winner).to_owned()),
		// Nobody won.
		["result", frame] => Said::Over(frame.strip_suffix(',')?.parse().ok()?, String::new()),
		["complete"] => Said::Filmed,
		["ready" | "scan" | "quality default" | "quality ultra", ..] => return None,
		_ => return Some(Err(Error::Camera(line.to_owned()))),
	}))
}

#[cfg(test)]
mod tests {
	use std::sync::atomic::{AtomicBool, Ordering};

	use super::*;

	/// An engine that runs until it is ended.
	#[derive(Clone, Default)]
	struct Stand(Arc<AtomicBool>);

	impl sandbox::Guard for Stand {
		fn kill(&self) -> bool {
			!self.0.swap(true, Ordering::SeqCst)
		}

		fn wait(&self) -> Option<i32> {
			while !self.0.load(Ordering::SeqCst) {
				std::thread::sleep(Duration::from_millis(5));
			}
			Some(0)
		}
	}

	fn battle() -> Battle {
		Battle {
			recording: PathBuf::new(),
			engine: String::new(),
			game: String::new(),
			map: String::new(),
			team: 3,
			side: 0,
			won: true,
			alone: false,
			frames: 80_000,
		}
	}

	/// What a search makes of an engine that writes `log` and ends when it
	/// `ends`, while a match runs or not; and whether the engine was ended.
	async fn followed(log: &str, ends: bool, playing: bool) -> (Result<Said, Error>, bool) {
		followed_in(&battle(), log, ends, playing).await
	}

	async fn followed_in(
		battle: &Battle,
		log: &str,
		ends: bool,
		playing: bool,
	) -> (Result<Said, Error>, bool) {
		let dir = tempfile::tempdir().unwrap();
		let mut studio = Studio::new(
			DataDirs::only(dir.path()),
			dir.path(),
			Arc::new(sandbox::Refuse {
				reason: String::new(),
			}),
			Arc::new(move |own| own == Some(7) && playing),
		);
		std::fs::create_dir_all(&studio.folders.write).unwrap();
		std::fs::write(studio.folders.write.join(LOG), log).unwrap();
		studio.quit = Duration::ZERO;
		let stand = Stand(Arc::new(AtomicBool::new(ends)));
		let engine = Engine(Arc::new(Confined::new(7, Box::new(stand.clone()))));
		let said = studio.follow(engine, battle, Run::Search, &|_| {}).await;
		(said, stand.0.load(Ordering::SeqCst))
	}

	#[tokio::test]
	async fn a_run_ends_with_the_engines_last_word() {
		let log = "[t=00:12:58.939442][f=0072630] WRAPPED result, 72630, 0\n";
		let (said, _) = followed(log, true, false).await;
		assert_eq!(said.unwrap(), Said::Over(72_630, "0".into()));
		let (said, _) =
			followed("[t=00:00:01.0][f=0000030] WRAPPED frame, 30\n", true, false).await;
		assert!(matches!(said, Err(Error::Ended)), "{said:?}");
	}

	#[tokio::test]
	async fn an_engine_gone_wrong_or_in_the_way_of_a_match_is_ended() {
		let (said, ended) = followed("", false, true).await;
		assert!(matches!(said, Err(Error::Match)) && ended, "{said:?}");
	}

	#[tokio::test]
	async fn an_engine_that_hangs_after_its_last_word_is_ended_and_the_word_counts() {
		let log = "[t=00:12:58.939442][f=0072630] WRAPPED result, 72630, 0\n";
		let (said, ended) = followed(log, false, true).await;
		assert_eq!(said.unwrap(), Said::Over(72_630, "0".into()));
		assert!(ended);
	}

	/// The engine makes frames for ever after a recording that ended without
	/// a game over.
	#[tokio::test]
	async fn a_replay_that_outlasts_its_recording_is_ended() {
		let log = "[t=00:12:58.939442][f=0082000] WRAPPED frame, 82000\n";
		let (said, ended) = followed(log, false, false).await;
		assert!(matches!(said, Err(Error::Outcome)) && ended, "{said:?}");
	}

	#[test]
	fn a_search_switches_off_the_widgets_its_game_ships() {
		let dir = tempfile::tempdir().unwrap();
		let game = dir.path().join("games").join("BAR.sdd");
		for (file, text) in [
			(
				"modinfo.lua",
				"local modinfo = {\n\tname = \"BAR\",\n\tversion = \"1\",\n}\n",
			),
			(
				"luaui/widgets/gui_a.lua",
				"function widget:GetInfo() return { name = \"Panel A\" } end",
			),
			(
				"luaui/rmlwidgets/b/b.lua",
				"function widget:GetInfo() return { name = 'Page B' } end",
			),
			("luaui/widgets/helper.lua", "return {}"),
		] {
			let path = game.join(file);
			std::fs::create_dir_all(path.parent().unwrap()).unwrap();
			std::fs::write(path, text).unwrap();
		}
		let library = content::Library::new(DataDirs::only(dir.path()));
		let names = widgets_of(&library, "BAR 1");
		assert_eq!(names, ["Panel A", "Page B"]);

		assert_eq!(
			widget_config(&names, false),
			"return {order = {Wrapped = 1, [\"Panel A\"] = 0, [\"Page B\"] = 0}, data = {}, \
			 allowUserWidgets = true}\n"
		);
		assert!(widget_config(&[], true).contains("data = {CameraShake = {powerScale = 0}}"));
	}

	/// In the game itself somebody may have lost sync, and the recording has
	/// that too.
	#[tokio::test]
	async fn a_replay_is_lost_when_two_who_were_there_agree_on_another_battle() {
		let differs = |player: u32, sum: &str| {
			format!(
				"[t=00:39:53.217072][f=0000303] Error: [DESYNC WARNING] checksum {sum} from demo \
				 player {player} (Somebody) does not match our checksum f148b53b for \
				 frame-number 300\n"
			)
		};
		let end = "[t=00:12:58.939442][f=0072630] WRAPPED result, 72630, 0\n";
		let theirs = [
			"[t=00:39:53.1][f=0000301] Sync error for Somebody in frame 300\n",
			&differs(8, "713b51f0"),
			&differs(9, "1111aaaa"),
			end,
		]
		.concat();
		let (said, _) = followed(&theirs, true, false).await;
		assert_eq!(said.unwrap(), Said::Over(72_630, "0".into()));

		let ours = [differs(8, "713b51f0"), differs(0, "713b51f0")].concat();
		let (said, ended) = followed(&ours, false, false).await;
		assert!(matches!(said, Err(Error::Desync(300))) && ended, "{said:?}");
	}

	/// Nobody else can say whose battle is the right one.
	#[tokio::test]
	async fn a_lone_players_word_is_enough_that_a_replay_is_lost() {
		let line = "[t=00:39:53.2][f=0000303] Error: [DESYNC WARNING] checksum 713b51f0 from demo \
		            player 0 (Somebody) does not match our checksum f148b53b for frame-number 300\n";
		let alone = Battle {
			alone: true,
			..battle()
		};
		let (said, _) = followed_in(&alone, line, false, false).await;
		assert!(matches!(said, Err(Error::Desync(300))), "{said:?}");
	}

	#[test]
	fn engines_side_by_side_leave_room_for_the_players_own_game() {
		const GB: u64 = 1 << 30;
		let cpus = |slots: Vec<Slot>| slots.iter().map(|slot| slot.cpus).collect::<Vec<_>>();
		let idle = [0.0_f32; 32];
		// One game of the player's, and two engines of three cores each.
		assert_eq!(
			side_by_side(KEPT + 2 * NEED + GB, &idle, 2, 3),
			[
				Slot {
					number: 0,
					cpus: Some(0x3f)
				},
				Slot {
					number: 1,
					cpus: Some(0x3f << 6)
				}
			]
		);
		// Too little for two, or one battle: one engine as it always was.
		assert_eq!(
			side_by_side(KEPT + 2 * NEED - GB, &idle, 2, 3),
			[Slot::default()]
		);
		assert_eq!(side_by_side(64 * GB, &idle, 2, 1), [Slot::default()]);
		assert_eq!(side_by_side(64 * GB, &[90.0; 8], 2, 3), [Slot::default()]);
		// Cores at work are left to what works on them. What a desktop does in
		// passing is no such work: an engine gives way to it.
		let mut busy = idle;
		(busy[7], busy[20]) = (100.0, 40.0);
		assert_eq!(
			cpus(side_by_side(64 * GB, &busy, 2, 3)),
			[Some(0x3f), Some(0x3f << 12), Some(0x3f << 18)]
		);
	}

	/// A film's ground is drawn with the mesh a search does without.
	#[test]
	fn only_a_search_gives_up_what_the_engine_keeps_for_drawing() {
		assert!(settings(false, Slot::default()).contains("ROAM = 0"));
		assert!(!settings(true, Slot::default()).contains("ROAM"));
	}

	/// The second of two battles on one engine is done first, and its studio
	/// goes on with a battle on another engine.
	#[test]
	fn a_start_leaves_the_engine_of_the_search_beside_it_its_folder() {
		use std::cell::RefCell;
		use std::collections::BTreeSet;

		let dir = tempfile::tempdir().unwrap();
		// What the sandbox's one identity may read.
		let granted = RefCell::new(BTreeSet::new());
		let start = |studio: &str, named: &[PathBuf]| {
			sandbox::grants::Grants::load(&dir.path().join(studio))
				.reconcile(
					named,
					|path, _| granted.borrow().contains(path),
					|path, _| {
						granted.borrow_mut().insert(path.to_owned());
						Ok(())
					},
					|path| {
						granted.borrow_mut().remove(path);
						Ok(())
					},
				)
				.unwrap();
		};
		let (old, new) = (PathBuf::from("engine/old"), PathBuf::from("engine/new"));
		let mut engines = Vec::new();
		for studio in ["first", "second"] {
			start(studio, &named(&mut engines, vec![old.clone()]));
		}
		start("second", &named(&mut engines, vec![new.clone()]));
		assert_eq!(*granted.borrow(), BTreeSet::from([new, old]));
	}

	#[test]
	fn an_engine_beside_another_plays_from_a_port_of_its_own() {
		let port = |slot: Slot| {
			let settings = settings(false, slot);
			let line = settings.lines().find(|line| line.starts_with("HostPort"));
			line.map(str::to_owned)
		};
		assert_eq!(port(Slot::default()).unwrap(), "HostPortDefault = 8453");
		let second = Slot {
			number: 1,
			cpus: Some(0x3f << 6),
		};
		assert_eq!(port(second).unwrap(), "HostPortDefault = 8454");
	}

	#[test]
	fn a_replay_that_leaves_the_battle_late_keeps_what_came_before() {
		let battle = Battle {
			frames: 117_000,
			..battle()
		};
		let over = |winner: &str| Ok(Said::Over(117_141, winner.into()));
		assert_eq!(kept(over("0"), &battle).unwrap(), (117_141, true));
		assert!(matches!(kept(over("1"), &battle), Err(Error::Outcome)));
		// The search had written out all it found a little before.
		let late = kept(Err(Error::Desync(103_140)), &battle);
		assert_eq!(late.unwrap(), (101_700, false));
		let early = kept(Err(Error::Desync(40_000)), &battle);
		assert!(matches!(early, Err(Error::Desync(40_000))), "{early:?}");
	}

	#[test]
	fn a_battle_that_cannot_be_filmed_is_searched_once() {
		let dir = tempfile::tempdir().unwrap();
		let (battle, shelf) = (battle(), Shelf::new(dir.path().join("battle")));
		// It left the real battle in its first half.
		let early = settle(Err(Error::Desync(300)), &battle, &shelf, dir.path());
		assert!(matches!(early, Err(Error::Desync(300))), "{early:?}");
		assert_eq!(
			shelf.unfit(battle.frames).as_deref(),
			Some("the engine does not play this recording as the battle was")
		);
		// Another recording under its name was not searched yet.
		assert_eq!(shelf.unfit(battle.frames + FPS), None);

		// What may go well the next time is tried again.
		let other = Shelf::new(dir.path().join("other"));
		let stalled = settle(Err(Error::Stalled), &battle, &other, dir.path());
		assert!(matches!(stalled, Err(Error::Stalled)), "{stalled:?}");
		assert_eq!(other.unfit(battle.frames), None);
	}

	#[test]
	fn the_log_is_read_as_it_grows_and_players_words_are_not_the_engines() {
		let dir = tempfile::tempdir().unwrap();
		let mut log = Log::of(dir.path());
		assert!(log.read().unwrap().is_empty(), "no log yet");
		let mut add = |text: &str| {
			use std::io::Write;
			let path = dir.path().join(LOG);
			let mut file = std::fs::File::options()
				.create(true)
				.append(true)
				.open(path)
				.unwrap();
			file.write_all(text.as_bytes()).unwrap();
			log.read()
				.unwrap()
				.into_iter()
				.map(|word| word.unwrap())
				.collect::<Vec<_>>()
		};
		assert_eq!(
			add("[t=00:00:01.0][f=0000900] WRAPPED frame, 900\r\n[t=00:00:02.0][f=0001800] WRAP"),
			[Said::Frame(900)]
		);
		assert_eq!(
			add(
				"PED captured, 1, 30, 1800\n[t=00:00:03.0][f=0001900] <Some] one> Sync error\n\
				 [t=00:00:03.0][f=0001900] <me> WRAPPED complete\n"
			),
			[Said::Frame(1800)]
		);
		assert_eq!(
			add("[t=00:00:03.0][f=0001900] WRAPPED complete\n"),
			[Said::Filmed]
		);
		assert_eq!(
			add("[t=00:43:53.0][f=0079015] WRAPPED result, 79015, \n"),
			[Said::Over(79_015, String::new())]
		);
	}
}
