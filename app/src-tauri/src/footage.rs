//! Combat footage for the Wrapped film: asked for by the player, made out of
//! the recordings their film already draws from, and served to the page still
//! by still as `footage://localhost/<battle>/<shot>/<number>`.
//!
//! Every part of that address is a name of ours and never a path. On Windows
//! the webview spells the scheme `http://footage.localhost/`, which is why the
//! CSP names both forms.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use footage::reel::{self, Reel};
use footage::shelf::Shelf;
use footage::shots::{SHOT, Scan};
use footage::studio::{self, Battle, Step, Studio};
use futures_util::stream::{self, StreamExt};
use lobby_runtime::ClientError;
use serde::Serialize;
use settings::resume::{FootageBattle, Generation};
use tauri::http::{Request, Response, StatusCode, header};
use tauri::ipc::Channel;
use tauri::{Manager, Runtime, State, UriSchemeContext, UriSchemeResponder};
use tokio::sync::{Mutex, Notify, SetOnce};

use crate::commands::{ApiError, Result, data_dirs};
use crate::state::App;
use crate::wrapped;

pub const SCHEME: &str = "footage";
/// How long to wait before asking again whether another download is done.
const BUSY: Duration = Duration::from_secs(2);

/// What filming would download first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ts_rs::TS)]
#[ts(export)]
pub struct FootageNeeds {
	engines: Vec<String>,
	games: Vec<String>,
	maps: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum FootageWork {
	/// The engine, game or map it was played with is on its way.
	Fetching,
	/// A match is being played, which goes first.
	Waiting,
	Loading,
	/// The recording is played once to find its moments.
	Searching,
	Filming,
}

#[derive(Debug, Clone, Serialize, ts_rs::TS)]
#[ts(export)]
pub struct FootageProgress {
	/// The battle at work, by its place in the film. Several are at once.
	#[ts(type = "number")]
	battle: usize,
	work: FootageWork,
	/// How much of this work is done, from 0 to 1: at 1 it has no more to say.
	share: f64,
}

/// Why each battle could not be filmed, by its place.
type Failures = Vec<Option<String>>;

/// The one filming there may be.
#[derive(Default)]
pub struct Filming {
	busy: Mutex<()>,
	stop: Notify,
	run: std::sync::Mutex<Option<Arc<Run>>>,
}

/// A filming under way. It outlives the page that asked for it.
struct Run {
	generation: Generation,
	told: std::sync::Mutex<Told>,
	ended: SetOnce<Result<Failures>>,
}

/// The page that hears of a filming, and the last it was told of each battle.
struct Told {
	page: Channel<FootageProgress>,
	last: BTreeMap<usize, FootageProgress>,
}

impl Filming {
	pub fn under_way(&self) -> bool {
		self.busy.try_lock().is_err()
	}

	fn now(&self) -> Option<Arc<Run>> {
		let run = self.run.lock().expect("the filming").clone();
		run.filter(|_| self.under_way())
	}

	/// Runs `film` for `generation` and tells `page` of it. Where that very
	/// filming is under way, its page was loaded again: it goes on, and `page`
	/// is the one that is told. Any other is ended first.
	async fn run<F: Future<Output = Result<Failures>>>(
		&self,
		generation: Generation,
		page: Channel<FootageProgress>,
		film: impl FnOnce(Arc<Run>) -> F,
	) -> Result<Failures> {
		if let Some(run) = self.now().filter(|run| run.generation == generation) {
			run.follow(page);
			return run.ended.wait().await.clone();
		}
		self.stop.notify_waiters();
		let _busy = self.busy.lock().await;
		let run = Arc::new(Run {
			generation,
			told: std::sync::Mutex::new(Told {
				page,
				last: BTreeMap::new(),
			}),
			ended: SetOnce::new(),
		});
		*self.run.lock().expect("the filming") = Some(run.clone());
		let ended = tokio::select! {
			failures = film(run.clone()) => failures,
			() = self.stop.notified() => {
				tracing::info!("wrapped: filming was stopped");
				Err(ApiError::new("stopped", "stopped"))
			}
		};
		*self.run.lock().expect("the filming") = None;
		let _ = run.ended.set(ended.clone());
		ended
	}
}

impl Run {
	fn say(&self, said: FootageProgress) {
		let mut told = self.told.lock().expect("what was told");
		let _ = told.page.send(said.clone());
		told.last.insert(said.battle, said);
	}

	/// Tells `page` from here on, and first how far it is.
	fn follow(&self, page: Channel<FootageProgress>) {
		let mut told = self.told.lock().expect("what was told");
		for said in told.last.values() {
			let _ = page.send(said.clone());
		}
		told.page = page;
	}
}

fn home(app: &App) -> PathBuf {
	wrapped::folder(app).join("footage")
}

fn error(err: studio::Error) -> ApiError {
	ApiError::new("footage", err.to_string())
}

/// What a battle's footage is kept under: a replay id is letters and digits.
fn name(account: u32, game_id: &str) -> Result<String> {
	let id = wrapped::replay_id(game_id)?;
	Ok(format!("{}-{account}", id.as_str()))
}

/// What is kept of a battle.
pub(crate) fn shelf(app: &App, account: u32, game_id: &str) -> Result<Shelf> {
	Ok(Shelf::new(home(app).join(name(account, game_id)?)))
}

/// Whether a battle was searched for footage, or filmed.
pub(crate) fn searched_before(app: &App, account: u32, game_id: &str) -> bool {
	name(account, game_id).is_ok_and(|name| home(app).join(name).is_dir())
}

/// The folders of `account`'s battles in `home`: those with a [`name`] of
/// theirs, and nothing else that may be there.
fn battles_of(home: &Path, account: u32) -> Vec<PathBuf> {
	let ending = format!("-{account}");
	let theirs = |entry: &std::fs::DirEntry| {
		let name = entry.file_name();
		let id = name.to_str().and_then(|name| name.strip_suffix(&ending));
		// No link, which would lead somewhere else.
		id.is_some_and(|id| wrapped::replay_id(id).is_ok())
			&& entry.file_type().is_ok_and(|kind| kind.is_dir())
	};
	let entries = std::fs::read_dir(home).into_iter().flatten().flatten();
	entries.filter(theirs).map(|entry| entry.path()).collect()
}

/// How much the files in `dir` take.
fn size(dir: &Path) -> u64 {
	let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
	entries
		.map(|entry| match entry.metadata() {
			Ok(kept) if kept.is_dir() => size(&entry.path()),
			Ok(kept) => kept.len(),
			Err(_) => 0,
		})
		.sum()
}

/// How many bytes [`wrapped_footage_delete`] frees.
#[tauri::command]
pub async fn wrapped_footage_size(app: State<'_, App>, account: u32) -> Result<u64> {
	let home = home(&app);
	blocking(move || battles_of(&home, account).iter().map(|dir| size(dir)).sum()).await
}

/// Deletes all there is of `account`'s battles, searches too: also of those
/// that are in its film no more.
#[tauri::command]
pub async fn wrapped_footage_delete(
	app: State<'_, App>,
	filming: State<'_, Filming>,
	account: u32,
) -> Result<()> {
	delete(&filming, home(&app), account).await
}

async fn delete(filming: &Filming, home: PathBuf, account: u32) -> Result<()> {
	// Held until it is done, so none begins meanwhile.
	let Ok(_idle) = filming.busy.try_lock() else {
		return Err(ApiError::new("footage", "a generation is running"));
	};
	let deleted = blocking(move || -> std::io::Result<()> {
		let battles = battles_of(&home, account);
		// One that will not go keeps none of the others.
		let tried: Vec<_> = battles.iter().map(std::fs::remove_dir_all).collect();
		tried.into_iter().collect()
	});
	deleted
		.await?
		.map_err(|err| ApiError::new("io", format!("deleting the footage: {err}")))
}

/// The footage there is of a film's battles.
#[tauri::command]
pub async fn wrapped_footage(
	app: State<'_, App>,
	account: u32,
	battles: Vec<FootageBattle>,
) -> Result<Reel> {
	let home = home(&app);
	let named = battles
		.iter()
		.map(|battle| {
			let recording = wrapped::recording(&app, &battle.game_id)?;
			Ok((name(account, &battle.game_id)?, battle.won, recording))
		})
		.collect::<Result<Vec<_>>>()?;
	blocking(move || {
		let named: Vec<_> = named
			.into_iter()
			.map(|(name, won, recording)| {
				let battle = Battle::read(&recording, account, won).ok();
				(name, won, battle.map(|battle| battle.frames))
			})
			.collect();
		reel::here(&home, &named)
	})
	.await
}

/// What filming `battles` would download, by the recordings that are here.
#[tauri::command]
pub async fn wrapped_footage_needs(
	app: State<'_, App>,
	account: u32,
	battles: Vec<FootageBattle>,
) -> Result<FootageNeeds> {
	let library = content::Library::new(data_dirs(&app)?);
	let recordings = battles
		.iter()
		.map(|battle| wrapped::recording(&app, &battle.game_id))
		.collect::<Result<Vec<_>>>()?;
	blocking(move || {
		let mut needs = FootageNeeds::default();
		let add = |names: &mut Vec<String>, name: String, here: bool| {
			if !here && !names.contains(&name) {
				names.push(name);
			}
		};
		for recording in recordings {
			let Ok(battle) = Battle::read(&recording, account, true) else {
				continue;
			};
			let here = library.has_engine(&battle.engine);
			add(&mut needs.engines, battle.engine, here);
			let here = library.has_game(&battle.game);
			add(&mut needs.games, battle.game, here);
			let here = library.has_map(&battle.map);
			add(&mut needs.maps, battle.map, here);
		}
		needs
	})
	.await
}

/// How many engines a filming of so many `battles` would search with now, by
/// the memory and the cores that are free. It looks at them for a second.
#[tauri::command]
pub async fn wrapped_engines(battles: usize) -> Result<usize> {
	blocking(move || studio::slots(battles).len()).await
}

/// Films `battles`, one after the other, and says why for each that could not
/// be. What was finished before is not done again. For the filming that is
/// under way it answers when that ends.
#[tauri::command]
pub async fn wrapped_film(
	app: State<'_, App>,
	filming: State<'_, Filming>,
	window: tauri::Window,
	account: u32,
	battles: Vec<FootageBattle>,
	progress: Channel<FootageProgress>,
) -> Result<Failures> {
	let generation = Generation { account, battles };
	let (app, window) = (&*app, &window);
	let film = |run: Arc<Run>| async move { film(app, window, &run).await };
	filming.run(generation, progress, film).await
}

/// What is being filmed, for a page that was loaded again since.
#[tauri::command]
pub fn wrapped_filming(filming: State<'_, Filming>) -> Option<Generation> {
	filming.now().map(|run| run.generation.clone())
}

/// Ends the filming. What was finished stays.
#[tauri::command]
pub async fn wrapped_film_cancel(filming: State<'_, Filming>) -> Result<()> {
	filming.stop.notify_waiters();
	Ok(())
}

async fn film(app: &App, window: &tauri::Window, run: &Run) -> Result<Failures> {
	let account = run.generation.account;
	let battles = &run.generation.battles;
	let dirs = data_dirs(app)?;
	let count = battles.len();
	let engines = studio::Engines::default();
	let studios: Vec<Studio> = blocking(move || studio::slots(count))
		.await?
		.into_iter()
		.map(|slot| {
			// The first is where a single engine always worked.
			let folder = match slot.number {
				0 => "studio".to_owned(),
				number => format!("studio-{number}"),
			};
			Studio::new(
				dirs.clone(),
				&wrapped::folder(app).join(folder),
				sandbox::platform(),
				studio::playing(&dirs),
			)
			.beside(slot, &engines)
		})
		.collect();
	let home = home(app);
	let tell = Teller(run);

	// Side by side, each in a studio that is free.
	let free = FreeStudios::new(studios.iter().collect());
	let (free, home) = (&free, home.as_path());
	let searches: Vec<_> = battles
		.iter()
		.enumerate()
		.map(|(at, battle)| async move {
			let found = searched(app, window, account, (at, battle), home, free, tell).await;
			tell.say(at, FootageWork::Searching, 1.0);
			(at, found)
		})
		.collect();
	let mut found: Vec<_> = stream::iter(searches)
		.buffer_unordered(studios.len())
		.collect()
		.await;
	found.sort_by_key(|(at, _)| *at);
	let mut failures = vec![None; battles.len()];
	let searched: Vec<Option<(Battle, Shelf, Scan)>> = found
		.into_iter()
		.map(|(at, found)| found.map_err(|err| failures[at] = Some(err.message)).ok())
		.collect();

	// Which moment goes to which battle hangs on all of them.
	let known: Vec<_> = searched
		.iter()
		.map(|found| found.as_ref().map(|(battle, _, scan)| (scan, battle.won)))
		.collect();
	for (at, shots) in reel::plan(&known).iter().enumerate() {
		let Some(Some((battle, shelf, _))) = searched.get(at) else {
			continue;
		};
		if let Err(err) = studios[0]
			.film(battle, shots, shelf, &tell.step(at, FootageWork::Filming))
			.await
		{
			failures[at] = Some(err.to_string());
		}
		tell.say(at, FootageWork::Filming, 1.0);
	}
	for (battle, reason) in battles.iter().zip(&failures) {
		if let Some(reason) = reason {
			tracing::warn!(battle = %battle.game_id, %reason, "wrapped: no footage");
		}
	}
	Ok(failures)
}

/// The studios no search works in.
type FreeStudios<'a> = std::sync::Mutex<Vec<&'a Studio>>;

/// Says to the page how far each battle is.
#[derive(Clone, Copy)]
struct Teller<'a>(&'a Run);

impl Teller<'_> {
	fn say(self, battle: usize, work: FootageWork, share: f64) {
		self.0.say(FootageProgress {
			battle,
			work,
			share,
		});
	}

	fn step(self, battle: usize, playing: FootageWork) -> impl Fn(Step) + Sync {
		move |step| match step {
			Step::Waiting => self.say(battle, FootageWork::Waiting, 0.0),
			Step::Loading => self.say(battle, FootageWork::Loading, 0.0),
			Step::Playing(share) => self.say(battle, playing, share),
		}
	}
}

/// What a battle's search found, made in a studio that is free.
async fn searched(
	app: &App,
	window: &tauri::Window,
	account: u32,
	(at, battle): (usize, &FootageBattle),
	home: &Path,
	free: &FreeStudios<'_>,
	tell: Teller<'_>,
) -> Result<(Battle, Shelf, Scan)> {
	let shelf = Shelf::new(home.join(name(account, &battle.game_id)?));
	tell.say(at, FootageWork::Fetching, 0.0);
	let battle = ready(app, window, account, battle).await?;
	let studio = free.lock().expect("the free studios").pop();
	let studio = studio.expect("a studio for each search at once");
	let scan = studio
		.search(&battle, &shelf, &tell.step(at, FootageWork::Searching))
		.await;
	free.lock().expect("the free studios").push(studio);
	Ok((battle, shelf, scan.map_err(error)?))
}

/// A battle with everything it was played with here: its recording, engine,
/// game and map.
async fn ready(
	app: &App,
	window: &tauri::Window,
	account: u32,
	battle: &FootageBattle,
) -> Result<Battle> {
	let path = wrapped::fetch_recording(app, &battle.game_id, battle.recording.as_deref()).await?;
	let won = battle.won;
	let battle = {
		let path = path.clone();
		blocking(move || Battle::read(&path, account, won))
			.await?
			.map_err(error)?
	};
	let dirs = data_dirs(app)?;
	let library = Arc::new(content::Library::new(dirs.clone()));
	if !library.has_engine(&battle.engine) {
		// A filming that is stopped leaves no half an engine: the download goes
		// on to its end, and holds up the next one.
		let (window, version) = (window.clone(), battle.engine.clone());
		tauri::async_runtime::spawn(async move {
			crate::engine::get(&window.state::<App>(), &window, &version).await
		})
		.await
		.map_err(|err| ApiError::new("io", err.to_string()))??;
	}
	let lacking = |battle: &Battle| {
		[&battle.game, &battle.map]
			.into_iter()
			.zip([library.has_game(&battle.game), library.has_map(&battle.map)])
			.find_map(|(name, here)| (!here).then(|| name.clone()))
	};
	while lacking(&battle).is_some() {
		let path = path.to_string_lossy().into_owned();
		match app.client.fetch_for_replay(dirs.clone(), path).await {
			// It may be this one's, asked for before the filming was stopped.
			Err(ClientError::Downloading) => tokio::time::sleep(BUSY).await,
			fetched => {
				fetched?;
				break;
			}
		}
	}
	match lacking(&battle) {
		Some(name) => Err(ApiError::new(
			"footage",
			format!("{name} could not be downloaded"),
		)),
		None => Ok(battle),
	}
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T> {
	tokio::task::spawn_blocking(work)
		.await
		.map_err(|err| ApiError::new("io", err.to_string()))
}

/// Serves one still.
pub fn serve<R: Runtime>(
	ctx: UriSchemeContext<'_, R>,
	request: Request<Vec<u8>>,
	responder: UriSchemeResponder,
) {
	let still = still(
		&home(&ctx.app_handle().state::<App>()),
		request.uri().path(),
	);
	tauri::async_runtime::spawn(async move {
		let bytes = match still {
			Some(path) => tokio::fs::read(path).await.ok(),
			None => None,
		};
		responder.respond(answer(bytes));
	});
}

fn answer(still: Option<Vec<u8>>) -> Response<Vec<u8>> {
	Response::builder()
		.status(if still.is_some() {
			StatusCode::OK
		} else {
			StatusCode::NOT_FOUND
		})
		.header(header::CONTENT_TYPE, "image/jpeg")
		// The page reads the bytes itself, which counts as another origin.
		.header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
		// It is on this disk already.
		.header(header::CACHE_CONTROL, "no-store")
		.body(still.unwrap_or_default())
		.expect("a response from static headers")
}

/// `/<battle>/<shot>/<number>`, each a plain name.
fn still(home: &Path, path: &str) -> Option<PathBuf> {
	let mut names = path.strip_prefix('/')?.split('/');
	let (battle, shot, number) = (names.next()?, names.next()?, names.next()?);
	let plain = |name: &str| {
		let ours = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-';
		!name.is_empty() && name.bytes().all(ours)
	};
	let number = number.parse().ok().filter(|n| (0..SHOT).contains(n))?;
	(names.next().is_none() && plain(battle) && plain(shot))
		.then(|| Shelf::new(home.join(battle)).still(shot, number))
}

#[cfg(test)]
mod tests {
	use tauri::async_runtime::block_on;

	use super::*;

	type Heard = Arc<std::sync::Mutex<Vec<String>>>;

	/// A page, and what it hears.
	fn page() -> (Channel<FootageProgress>, Heard) {
		let heard = Heard::default();
		let hears = Arc::clone(&heard);
		let page = Channel::new(move |said| {
			let said: serde_json::Value = said.deserialize()?;
			hears
				.lock()
				.unwrap()
				.push(format!("{} {}", said["battle"], said["share"]));
			Ok(())
		});
		(page, heard)
	}

	fn of(account: u32) -> Generation {
		Generation {
			account,
			battles: vec![],
		}
	}

	fn searching(battle: usize, share: f64) -> FootageProgress {
		FootageProgress {
			battle,
			work: FootageWork::Searching,
			share,
		}
	}

	#[test]
	fn a_page_loaded_again_follows_the_filming_that_goes_on() {
		let filming = Filming::default();
		let ((before, _), (after, heard)) = (page(), page());
		let reloaded = Notify::new();
		let film = async |run: Arc<Run>| {
			run.say(searching(0, 0.25));
			run.say(searching(1, 1.0));
			run.say(searching(0, 0.5));
			reloaded.notified().await;
			run.say(searching(0, 0.75));
			Ok(vec![None, Some("the engine crashed".to_owned())])
		};
		let again = async {
			assert_eq!(filming.now().unwrap().generation, of(7));
			let anew = async |_| panic!("filmed a second time");
			let following = filming.run(of(7), after, anew);
			let goes_on = async { reloaded.notify_one() };
			tokio::join!(following, goes_on).0
		};
		let (first, second) =
			block_on(async { tokio::join!(filming.run(of(7), before, film), again) });
		assert_eq!(*heard.lock().unwrap(), ["0 0.5", "1 1.0", "0 0.75"]);
		let failures = vec![None, Some("the engine crashed".to_owned())];
		assert_eq!(first.unwrap(), failures);
		assert_eq!(second.unwrap(), failures);
		assert!(filming.now().is_none());
		assert!(!filming.under_way());
	}

	#[test]
	fn another_filming_ends_the_one_under_way() {
		let filming = Filming::default();
		let endless = async |_| std::future::pending().await;
		let other = filming.run(of(8), page().0, async |_| Ok(vec![]));
		let (first, second) =
			block_on(async { tokio::join!(filming.run(of(7), page().0, endless), other) });
		assert_eq!(first.unwrap_err().code, "stopped");
		assert!(second.unwrap().is_empty());
	}

	const BATTLE: &str = "0123456789abcdef0123456789abcdef";

	/// Puts files into `home`, each of ten bytes.
	fn fill(home: &Path, files: &[&str]) {
		for file in files {
			let path = home.join(file);
			std::fs::create_dir_all(path.parent().unwrap()).unwrap();
			std::fs::write(path, [0; 10]).unwrap();
		}
	}

	fn names(home: &Path) -> Vec<String> {
		let entries = std::fs::read_dir(home).unwrap();
		let mut names: Vec<_> = entries
			.map(|entry| entry.unwrap().file_name().into_string().unwrap())
			.collect();
		names.sort();
		names
	}

	#[test]
	fn an_accounts_battles_are_deleted_and_nothing_else_is() {
		let dir = tempfile::tempdir().unwrap();
		let home = dir.path().join("footage");
		let earlier = BATTLE.replace('0', "f");
		fill(
			&home,
			&[
				&format!("{BATTLE}-7/end.txt"),
				&format!("{BATTLE}-7/damage-910-1/007.jpg"),
				&format!("{BATTLE}-7/damage-910-1/008.part"),
				&format!("{earlier}-7/unfit.txt"),
			],
		);
		let others = [
			format!("{BATTLE}-17"),
			format!("{BATTLE}-7-7"),
			BATTLE.to_owned(),
			"-7".to_owned(),
			"studio-7".to_owned(),
			format!("{}-7", BATTLE.replace("ef", "EE")),
		];
		let kept = others.each_ref().map(|name| format!("{name}/end.txt"));
		fill(&home, &kept.each_ref().map(String::as_str));
		fill(dir.path(), &["studio/games", "recordings/a.sdfz"]);
		// A file is no battle, whatever its name.
		std::fs::write(home.join(format!("{}-7", BATTLE.replace('1', "a"))), "").unwrap();

		let before = size(dir.path());
		let freed: u64 = battles_of(&home, 7).iter().map(|dir| size(dir)).sum();
		assert_eq!(freed, 40);
		block_on(delete(&Filming::default(), home.clone(), 7)).unwrap();
		assert_eq!(size(dir.path()), before - freed);
		assert_eq!(battles_of(&home, 7), [] as [PathBuf; 0]);
		for other in &others {
			assert_eq!(size(&home.join(other)), 10, "{other}");
		}
		assert_eq!(names(dir.path()), ["footage", "recordings", "studio"]);

		// There is nothing left, and then not even the folder.
		block_on(delete(&Filming::default(), home.clone(), 7)).unwrap();
		std::fs::remove_dir_all(&home).unwrap();
		block_on(delete(&Filming::default(), home, 7)).unwrap();
	}

	#[test]
	fn nothing_is_deleted_under_a_generation() {
		let dir = tempfile::tempdir().unwrap();
		let battle = format!("{BATTLE}-7/end.txt");
		fill(dir.path(), &[&battle]);
		let filming = Filming::default();
		let film = async |_| {
			let refused = delete(&filming, dir.path().to_owned(), 7).await;
			assert!(refused.is_err());
			Ok(vec![])
		};
		block_on(filming.run(of(8), page().0, film)).unwrap();
		assert!(dir.path().join(battle).is_file());
	}

	#[test]
	fn a_still_is_asked_for_by_names_and_never_by_a_path() {
		let home = Path::new("home");
		assert_eq!(
			still(home, "/ab12-7/damage-910-1/7"),
			Some(home.join("ab12-7").join("damage-910-1").join("007.jpg"))
		);
		for path in [
			"/ab12-7/damage-910/180",
			"/ab12-7/damage-910/-1",
			"/ab12-7/damage-910/7/7",
			"/ab12-7/../7",
			"/..%2fab/damage/7",
			"/C:/damage/7",
			"//damage/7",
			"/ab12-7/7",
		] {
			assert_eq!(still(home, path), None, "{path}");
		}
	}
}
