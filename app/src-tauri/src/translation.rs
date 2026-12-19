//! Chat translation: which language pairs have a model, fetching one, and
//! handing its files to the worker that runs the engine in the webview.

use content::translation::{Error, TranslationModels, TranslationPack};
use serde::Serialize;
use tauri::State;
use tauri::ipc::{Channel, Response};

use crate::commands::{ApiError, Result};
use crate::state::App;

/// How far one pair's fetch is: bytes of all its files still to come.
#[derive(Debug, Clone, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TranslationProgress {
	#[ts(type = "number")]
	got: u64,
	#[ts(type = "number")]
	total: u64,
}

#[tauri::command]
pub async fn translation_models(app: State<'_, App>) -> Result<TranslationModels> {
	Ok(app.translation.models())
}

/// Fetches what translating `from` into `to` takes and is not here yet.
/// Asked for by a click on a line, never on its own.
#[tauri::command]
pub async fn translation_pack(
	app: State<'_, App>,
	from: String,
	to: String,
	progress: Channel<TranslationProgress>,
) -> Result<TranslationPack> {
	app.translation
		.get(&from, &to, |got, total| {
			let _ = progress.send(TranslationProgress { got, total });
		})
		.await
		.map_err(|err| {
			let code = match &err {
				Error::Unknown(_) => "notFound",
				Error::Fetch(_) | Error::Corrupt(_) => "network",
				Error::Io(_) => "io",
			};
			ApiError::new(code, err.to_string())
		})
}

/// One file of a fetched pair, as bytes.
#[tauri::command]
pub async fn translation_file(app: State<'_, App>, id: String) -> Result<Response> {
	let path = app
		.translation
		.path(&id)
		.ok_or_else(|| ApiError::new("notFound", "no such translation file"))?;
	let bytes = tokio::fs::read(&path)
		.await
		.map_err(|err| ApiError::new("io", format!("reading {}: {err}", path.display())))?;
	Ok(Response::new(bytes))
}
