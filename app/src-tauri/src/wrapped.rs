//! The Wrapped tab: a player's year from pve.bar, the build orders out of
//! their own recordings, and the film or picture the page made, saved.
//!
//! Everything here answers something the player did. Nothing is asked for at
//! start-up or in the background.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use content::build_orders::{self, BuildOrders};
use content::remote_replay::{self, ReplayId};
use content::{DataDirs, Library};
use modoptions::unitdefs;
use serde::Serialize;
use tauri::ipc::{Channel, InvokeBody, Request};
use tauri::{AppHandle, Manager, State};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};
use tokio::sync::Mutex;

use crate::commands::{ApiError, Result, data_dirs_of};
use crate::footage;
use crate::state::App;

/// How long a film waits for the sizes in a battle's game: they are read in a
/// moment, unless the disk is slow.
const PATIENCE: Duration = Duration::from_secs(2);

/// How much of the season file has arrived.
#[derive(Debug, Clone, Serialize, ts_rs::TS)]
#[ts(export)]
pub struct WrappedProgress {
	#[ts(type = "number")]
	got: u64,
	#[ts(type = "number | null")]
	total: Option<u64>,
}

/// The kinds of file the page may save. Its bytes are the page's, so the name
/// and the folder are not.
#[derive(Debug, Clone, Copy, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum WrappedFile {
	Mp4,
	Webm,
	Png,
}

impl WrappedFile {
	fn extension(self) -> &'static str {
		match self {
			WrappedFile::Mp4 => "mp4",
			WrappedFile::Webm => "webm",
			WrappedFile::Png => "png",
		}
	}
}

/// The file being saved, and the last one that was.
#[derive(Default)]
pub struct Saving {
	part: Mutex<Option<tokio::fs::File>>,
	saved: Mutex<Option<PathBuf>>,
}

pub(crate) fn folder(app: &App) -> PathBuf {
	app.settings.dir().join("cache").join("wrapped")
}

fn part(app: &App) -> PathBuf {
	folder(app).join("saving.part")
}

fn io(doing: &str) -> impl Fn(std::io::Error) -> ApiError {
	move |err| ApiError::new("io", format!("{doing}: {err}"))
}

/// The year of `account`, its ID on BAR's server.
#[tauri::command]
pub async fn wrapped_season(
	app: State<'_, App>,
	account: u32,
	progress: Channel<WrappedProgress>,
) -> Result<::wrapped::Answer> {
	let filmed = |game_id: &str| footage::searched_before(&app, account, game_id);
	app.wrapped
		.season(account, SystemTime::now(), filmed, |got, total| {
			let _ = progress.send(WrappedProgress { got, total });
		})
		.await
		.map_err(|err| {
			tracing::warn!(error = %err, "wrapped: no season");
			ApiError::new("wrapped", err.to_string())
		})
}

/// The build orders `account`'s side gave in one battle, from its recording:
/// fetched from BAR's archive the first time and kept.
///
/// `recording` is the archive's name for it. BAR is asked for the name only
/// when pve.bar did not know it.
///
/// How large each building is, the engine has said where the battle was
/// searched for footage. Else the game's own files may tell, if they are here.
#[tauri::command]
pub async fn wrapped_build_orders(
	app: State<'_, App>,
	account: u32,
	game_id: String,
	recording: Option<String>,
) -> Result<BuildOrders> {
	let path = fetch_recording(&app, &game_id, recording.as_deref()).await?;
	let shelf = footage::shelf(&app, account, &game_id)?;
	let dirs = data_dirs_of(&app);
	let recording = path.clone();
	let (mut orders, searched) = tokio::task::spawn_blocking(move || {
		build_orders::read(&recording, account).map(|orders| (orders, shelf.sizes()))
	})
	.await
	.map_err(|err| ApiError::new("replay", err.to_string()))?
	.map_err(|err| ApiError::new("replay", err.to_string()))?;
	let sizes = match searched {
		Some(sizes) => sizes,
		None => {
			let read = tokio::task::spawn_blocking(move || sizes_in_game(dirs?, &path));
			let read = tokio::time::timeout(PATIENCE, read).await;
			let sizes = read.ok().and_then(|sizes| sizes.ok()?);
			sizes.filter(|sizes| orders.fit(sizes)).unwrap_or_default()
		}
	};
	orders.size(sizes);
	Ok(orders)
}

/// The sizes the files of a recording's game give its units, if it is here.
fn sizes_in_game(dirs: DataDirs, recording: &Path) -> Option<BTreeMap<u32, unitdefs::Size>> {
	let script = recoil::script_read::parse(&content::demo::script(recording).ok()?);
	let game = script.game.get("gametype")?;
	let ais: Vec<&str> = script.ais.values().map(|ai| &*ai.short_name).collect();
	Some(unitdefs::sizes(&script.modoptions, &ais, || {
		Library::new(dirs).package_texts(game, "units/")
	}))
}

pub(crate) fn replay_id(game_id: &str) -> Result<ReplayId> {
	ReplayId::parse(game_id).map_err(|err| ApiError::new("input", err.to_string()))
}

/// Where a battle's recording is kept.
pub(crate) fn recording(app: &App, game_id: &str) -> Result<PathBuf> {
	let name = format!("{}.sdfz", replay_id(game_id)?.as_str());
	Ok(folder(app).join("recordings").join(name))
}

/// A battle's recording, fetched from BAR's archive unless it is here.
pub(crate) async fn fetch_recording(
	app: &App,
	game_id: &str,
	archived: Option<&str>,
) -> Result<PathBuf> {
	let path = recording(app, game_id)?;
	remote_replay::fetch_to(
		&app.http,
		&remote_replay::BAR,
		&replay_id(game_id)?,
		archived,
		&path,
	)
	.await
	.map_err(|err| ApiError::new("replay", err.to_string()))?;
	Ok(path)
}

/// Where the player's files go. Linux knows the folder only from a file that
/// not every desktop writes.
fn downloads(handle: &AppHandle) -> Result<PathBuf> {
	let path = handle.path();
	path.download_dir()
		.or_else(|_| path.home_dir().map(|home| home.join("Downloads")))
		.map_err(|err| ApiError::new("io", format!("finding Downloads: {err}")))
}

/// Begins a file, dropping one that was never finished.
#[tauri::command]
pub async fn wrapped_save_begin(app: State<'_, App>, saving: State<'_, Saving>) -> Result<()> {
	let mut part_file = saving.part.lock().await;
	tokio::fs::create_dir_all(folder(&app))
		.await
		.map_err(io("making the folder"))?;
	let file = tokio::fs::File::create(part(&app))
		.await
		.map_err(io("starting the file"))?;
	*part_file = Some(file);
	Ok(())
}

/// Writes the request's bytes at the place its `position` header names: a
/// video's index is written last and belongs near the top.
#[tauri::command]
pub async fn wrapped_save_write(saving: State<'_, Saving>, request: Request<'_>) -> Result<()> {
	let position = request
		.headers()
		.get("position")
		.and_then(|value| value.to_str().ok())
		.and_then(|value| value.parse().ok());
	let (InvokeBody::Raw(bytes), Some(position)) = (request.body(), position) else {
		return Err(ApiError::new("input", "not a piece of a file"));
	};
	let mut part = saving.part.lock().await;
	let file = part
		.as_mut()
		.ok_or_else(|| ApiError::new("input", "no file was begun"))?;
	file.seek(std::io::SeekFrom::Start(position))
		.await
		.map_err(io("writing the file"))?;
	file.write_all(bytes).await.map_err(io("writing the file"))
}

/// Moves the finished file to the player's Downloads, and says where it is.
/// `battle` names the one it is of, where it is not the whole film.
#[tauri::command]
pub async fn wrapped_save_finish(
	app: State<'_, App>,
	saving: State<'_, Saving>,
	handle: AppHandle,
	player: String,
	kind: WrappedFile,
	battle: Option<String>,
) -> Result<String> {
	let mut file = saving
		.part
		.lock()
		.await
		.take()
		.ok_or_else(|| ApiError::new("input", "no file was begun"))?;
	file.flush().await.map_err(io("finishing the file"))?;
	// Windows moves no file that is open.
	drop(file.into_std().await);

	let downloads = downloads(&handle)?;
	let part = part(&app);
	let saved = tokio::task::spawn_blocking(move || {
		std::fs::create_dir_all(&downloads)?;
		let title = title(&player, battle.as_deref().unwrap_or_default());
		let target = free_name(&downloads, &title, kind.extension());
		// Downloads may be on another drive, which a rename does not reach.
		if std::fs::rename(&part, &target).is_err() {
			std::fs::copy(&part, &target)?;
			std::fs::remove_file(&part)?;
		}
		Ok(target)
	})
	.await
	.map_err(|err| ApiError::new("io", err.to_string()))?
	.map_err(io("saving to Downloads"))?;
	let shown = saved.display().to_string();
	*saving.saved.lock().await = Some(saved);
	Ok(shown)
}

/// Drops the file that was begun, also one that could not be finished.
#[tauri::command]
pub async fn wrapped_save_cancel(app: State<'_, App>, saving: State<'_, Saving>) -> Result<()> {
	let mut file = saving.part.lock().await;
	if let Some(file) = file.take() {
		drop(file.into_std().await);
	}
	let _ = tokio::fs::remove_file(part(&app)).await;
	Ok(())
}

/// Shows the last saved file in the system's file manager.
#[tauri::command]
pub async fn wrapped_show_saved(saving: State<'_, Saving>) -> Result<()> {
	let saved = saving.saved.lock().await;
	let path = saved
		.as_ref()
		.ok_or_else(|| ApiError::new("input", "nothing was saved"))?;
	tauri_plugin_opener::reveal_item_in_dir(path)
		.map_err(|err| ApiError::new("io", err.to_string()))
}

/// The file's name, with what a file system may refuse left out of the
/// player's and the battle's.
fn title(player: &str, battle: &str) -> String {
	let plain = |name: &str| -> String {
		name.chars()
			.filter(|letter| letter.is_alphanumeric() || " []_-".contains(*letter))
			.take(64)
			.collect()
	};
	let name = format!("pve.bar 2026 Wrapped {} {}", plain(player), plain(battle));
	name.trim_end().to_owned()
}

/// `<title>.<extension>`, or the first of `<title> (2)`, `(3)` and on that is
/// not taken.
fn free_name(folder: &Path, title: &str, extension: &str) -> PathBuf {
	std::iter::once(String::new())
		.chain((2..).map(|copy| format!(" ({copy})")))
		.map(|copy| folder.join(format!("{title}{copy}.{extension}")))
		.find(|path| !path.exists())
		.expect("a number is always free")
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_saved_file_stays_in_its_folder_and_replaces_nothing() {
		let dir = tempfile::tempdir().unwrap();
		let name = title("..\\..\\[tag]Me:x", "");
		assert_eq!(name, "pve.bar 2026 Wrapped [tag]Mex");
		let first = free_name(dir.path(), &name, "mp4");
		std::fs::write(&first, b"film").unwrap();
		let second = free_name(dir.path(), &name, "mp4");
		assert_eq!(second, dir.path().join(format!("{name} (2).mp4")));
		let battle = title("Me", "../Full: Metal Plate 9 May");
		assert_eq!(battle, "pve.bar 2026 Wrapped Me Full Metal Plate 9 May");
	}
}
