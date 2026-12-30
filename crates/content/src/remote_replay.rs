//! A replay somebody else played, fetched from BAR's replay archive so it can
//! be watched here.
//!
//! The PvE stats lists name games by their BAR replay id; BAR's API says which
//! file the archive keeps each one under. The id, the name and the bytes are
//! each checked before anything lands where the engine reads:
//!
//! - the id is 32 lowercase hex digits, so it is safe in an address;
//! - the name is one replay file named the way the engine names them, so it
//!   cannot leave `demos/` or pass for anything else;
//! - the file is a replay whose header carries the id that was asked for,
//!   checked in `demos/.incoming/` before it is moved beside the others.
//!
//! A replay already downloaded is played from disk, not fetched again.

use std::path::{Path, PathBuf};

use tokio::io::AsyncWriteExt;

use crate::demo;

/// Where BAR answers about one replay: `<api><id>`.
pub const REPLAY_API: &str = "https://api.bar-rts.com/replays/";

/// Where BAR's archive keeps the files: `<files><file name>`.
pub const REPLAY_FILES: &str =
	"https://storage.uk.cloud.ovh.net/v1/AUTH_10286efc0d334efd917d476d7183232e/BAR/demos/";

/// The most one replay may be. A long 8v8 is tens of megabytes; this stops an
/// answer that never ends from filling the disk.
pub const MOST: u64 = 512 << 20;

/// Downloads arrive here, inside `demos/` so the move is a rename on one
/// drive, and in a directory so the replay list never shows a half file.
const INCOMING: &str = ".incoming";

/// The two addresses and the size limit, which a test replaces.
#[derive(Debug, Clone, Copy)]
pub struct Archive<'a> {
	pub api: &'a str,
	pub files: &'a str,
	pub most: u64,
}

/// BAR's own.
pub const BAR: Archive<'static> = Archive {
	api: REPLAY_API,
	files: REPLAY_FILES,
	most: MOST,
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
	#[error("{0:?} is not a BAR replay id")]
	NotAnId(String),
	#[error("BAR's replay list: {0}")]
	Api(String),
	#[error("BAR's replay list names a file this will not write: {0:?}")]
	FileName(String),
	#[error("downloading the replay: {0}")]
	Download(String),
	#[error("the archive's file is not replay {0}")]
	Mismatch(String),
	#[error("{0}")]
	Io(#[from] std::io::Error),
}

/// A BAR replay id, checked: 32 lowercase hex digits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayId(String);

impl ReplayId {
	pub fn parse(text: &str) -> Result<Self, Error> {
		let plain = text.len() == 32
			&& text
				.bytes()
				.all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
		if !plain {
			return Err(Error::NotAnId(text.chars().take(40).collect()));
		}
		Ok(Self(text.to_owned()))
	}

	pub fn as_str(&self) -> &str {
		&self.0
	}

	/// Whether a replay header's `GameID` is this replay: the id is its hex.
	fn is(&self, game_id: &[u8; 16]) -> bool {
		let hex: String = game_id.iter().map(|byte| format!("{byte:02x}")).collect();
		hex == self.0
	}
}

/// The archive's name for the replay, from BAR's answer about it.
pub fn file_name(answer: &serde_json::Value, id: &ReplayId) -> Result<String, Error> {
	if answer.get("id").and_then(serde_json::Value::as_str) != Some(id.as_str()) {
		return Err(Error::Api("it answered about another replay".to_owned()));
	}
	let name = answer
		.get("fileName")
		.and_then(serde_json::Value::as_str)
		.ok_or_else(|| Error::Api("it named no file".to_owned()))?;
	checked(name)
}

fn checked(name: &str) -> Result<String, Error> {
	if !engine_named(name) {
		return Err(Error::FileName(name.chars().take(120).collect()));
	}
	Ok(name.to_owned())
}

/// `<date>_<time>_<map>_<engine>.sdfz`, one file name and nothing a file
/// system would read as more: no separators, no drive or stream colon, no
/// characters Windows refuses, nothing hidden.
fn engine_named(name: &str) -> bool {
	let Some(stem) = name.strip_suffix(".sdfz") else {
		return false;
	};
	name.len() <= 255
		&& !name.starts_with('.')
		&& !name
			.chars()
			.any(|character| character.is_control() || "/\\:*?\"<>|".contains(character))
		&& crate::replays::parse_name(stem).is_some()
}

/// The replay at `data_dir/demos/`, fetched from `archive` unless it is there.
pub async fn fetch(
	http: &reqwest::Client,
	archive: &Archive<'_>,
	id: &ReplayId,
	data_dir: &Path,
) -> Result<PathBuf, Error> {
	let name = ask_name(http, archive, id).await?;
	let target = data_dir.join("demos").join(&name);
	fetch_to(http, archive, id, Some(&name), &target).await?;
	Ok(target)
}

/// The replay at `target`, fetched from `archive` unless it is there. BAR is
/// asked for the archive's name of it only when the caller has none.
pub async fn fetch_to(
	http: &reqwest::Client,
	archive: &Archive<'_>,
	id: &ReplayId,
	name: Option<&str>,
	target: &Path,
) -> Result<(), Error> {
	if carries(target, id) {
		return Ok(());
	}
	let name = match name {
		Some(name) => checked(name)?,
		None => ask_name(http, archive, id).await?,
	};

	let incoming = target.with_file_name(INCOMING);
	tokio::fs::create_dir_all(&incoming).await?;
	let part = incoming.join(format!("{}.sdfz", id.as_str()));
	let mut url = reqwest::Url::parse(archive.files)
		.map_err(|err| Error::Download(format!("the archive's address: {err}")))?;
	url.path_segments_mut()
		.map_err(|()| Error::Download("the archive's address takes no path".to_owned()))?
		.pop_if_empty()
		.push(&name);
	let downloaded = download(http, url, &part, archive.most).await;
	if downloaded.is_ok() && carries(&part, id) {
		tokio::fs::rename(&part, target).await?;
		return Ok(());
	}
	let _ = tokio::fs::remove_file(&part).await;
	downloaded?;
	Err(Error::Mismatch(id.as_str().to_owned()))
}

async fn ask_name(
	http: &reqwest::Client,
	archive: &Archive<'_>,
	id: &ReplayId,
) -> Result<String, Error> {
	let answer = ask(http, &format!("{}{}", archive.api, id.as_str())).await?;
	file_name(&answer, id)
}

/// Whether `path` is a replay whose header names `id`.
fn carries(path: &Path, id: &ReplayId) -> bool {
	path.is_file()
		&& demo::head(path)
			.ok()
			.and_then(|head| head.game_id)
			.is_some_and(|game_id| id.is(&game_id))
}

async fn ask(http: &reqwest::Client, url: &str) -> Result<serde_json::Value, Error> {
	let response = http
		.get(url)
		.send()
		.await
		.map_err(|err| Error::Api(err.to_string()))?;
	if !response.status().is_success() {
		return Err(Error::Api(format!("it answered {}", response.status())));
	}
	response
		.json()
		.await
		.map_err(|err| Error::Api(format!("its answer is not JSON: {err}")))
}

/// `url` to `into`, from the start, refusing more than `most` bytes.
async fn download(
	http: &reqwest::Client,
	url: reqwest::Url,
	into: &Path,
	most: u64,
) -> Result<(), Error> {
	// Stored bytes, not a compressed transfer of them: the header check reads
	// the file as the archive keeps it.
	let mut response = http
		.get(url)
		.header(reqwest::header::ACCEPT_ENCODING, "identity")
		.send()
		.await
		.map_err(|err| Error::Download(err.to_string()))?;
	if !response.status().is_success() {
		return Err(Error::Download(format!(
			"the archive answered {}",
			response.status()
		)));
	}
	if response.content_length().is_some_and(|size| size > most) {
		return Err(Error::Download(format!(
			"the replay is past {} MiB",
			most >> 20
		)));
	}
	let mut file = tokio::fs::File::create(into).await?;
	let mut got = 0_u64;
	while let Some(chunk) = response
		.chunk()
		.await
		.map_err(|err| Error::Download(format!("the download stopped: {err}")))?
	{
		got += chunk.len() as u64;
		if got > most {
			return Err(Error::Download(format!(
				"the replay is past {} MiB",
				most >> 20
			)));
		}
		file.write_all(&chunk).await?;
	}
	file.flush().await?;
	Ok(())
}

#[cfg(test)]
mod tests {
	use std::io::Write;

	use wiremock::matchers::{method, path};
	use wiremock::{Mock, MockServer, ResponseTemplate};

	use super::*;

	const ID: &str = "e0b78b6ae2f7c5e070e5fb79809e7971";
	const NAME: &str = "2026-08-24_03-17-52-397_Mithril Mountain v2.0.1_2026.07.04.sdfz";
	const STORED: &str =
		"/BAR/demos/2026-08-24_03-17-52-397_Mithril%20Mountain%20v2.0.1_2026.07.04.sdfz";

	fn id() -> ReplayId {
		ReplayId::parse(ID).unwrap()
	}

	/// A replay as the archive stores it: gzip around a version 5 header
	/// whose `GameID` is `game_id`, then a demo stream.
	fn sdfz(game_id: &str) -> Vec<u8> {
		let script = b"[GAME]{}";
		let mut bytes = vec![0_u8; 352];
		bytes[..15].copy_from_slice(b"spring demofile");
		bytes[16..20].copy_from_slice(&5_i32.to_le_bytes());
		bytes[20..24].copy_from_slice(&352_i32.to_le_bytes());
		bytes[304..308].copy_from_slice(&(script.len() as i32).to_le_bytes());
		for (at, pair) in game_id.as_bytes().chunks(2).enumerate() {
			bytes[280 + at] = u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap();
		}
		bytes.extend_from_slice(script);
		bytes.extend(std::iter::repeat_n(0xA5_u8, 4096));
		let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
		gzip.write_all(&bytes).unwrap();
		gzip.finish().unwrap()
	}

	async fn archive(stored: ResponseTemplate, downloads: u64) -> MockServer {
		let server = MockServer::start().await;
		Mock::given(method("GET"))
			.and(path(format!("/replays/{ID}")))
			.respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
				"id": ID,
				"fileName": NAME,
				"startTime": "2026-08-24T03:17:52.000Z",
			})))
			.mount(&server)
			.await;
		Mock::given(method("GET"))
			.and(path(STORED))
			.respond_with(stored)
			.expect(downloads)
			.mount(&server)
			.await;
		server
	}

	fn addresses(server: &MockServer) -> (String, String) {
		(
			format!("{}/replays/", server.uri()),
			format!("{}/BAR/demos/", server.uri()),
		)
	}

	fn left_in(demos: &Path) -> Vec<String> {
		let mut names: Vec<String> = std::fs::read_dir(demos)
			.unwrap()
			.filter_map(Result::ok)
			.filter(|entry| entry.path().is_file())
			.map(|entry| entry.file_name().to_string_lossy().into_owned())
			.collect();
		names.sort();
		names
	}

	#[test]
	fn only_a_replay_id_is_an_id() {
		assert_eq!(id().as_str(), ID);
		for wrong in [
			"",
			"E0B78B6AE2F7C5E070E5FB79809E7971",
			"../../../../etc/passwd/aaaaaaaaaa",
			"e0b7",
		] {
			assert!(ReplayId::parse(wrong).is_err(), "{wrong}");
		}
	}

	#[test]
	fn the_archive_name_must_be_one_replay_file_named_as_the_engine_names_them() {
		let answer = |name: &str| serde_json::json!({"id": ID, "fileName": name});
		assert_eq!(file_name(&answer(NAME), &id()).unwrap(), NAME);
		// Old engines put a space in their version; those names are real.
		let old = "2024-10-05_00-58-55-123_To Kill The Middle_105.1.1-2511-g747f18b BAR105.sdfz";
		assert_eq!(file_name(&answer(old), &id()).unwrap(), old);
		for wrong in [
			"../2026-08-24_03-17-52-397_Map_2026.07.04.sdfz",
			"2026-08-24_03-17-52-397_Map/x_2026.07.04.sdfz",
			"2026-08-24_03-17-52-397_Map\\x_2026.07.04.sdfz",
			"C:2026-08-24_03-17-52-397_Map_2026.07.04.sdfz",
			"2026-08-24_03-17-52-397_Map_2026.07.04.exe",
			".2026-08-24_03-17-52-397_Map_2026.07.04.sdfz",
			"replay.sdfz",
			"2026-08-24_03-17-52-397_Map\n_2026.07.04.sdfz",
		] {
			assert!(
				matches!(file_name(&answer(wrong), &id()), Err(Error::FileName(_))),
				"{wrong:?}"
			);
		}
		let other = serde_json::json!({"id": "fd39ee6511683bd7bf0ea618fe19ea22", "fileName": NAME});
		assert!(matches!(file_name(&other, &id()), Err(Error::Api(_))));
		assert!(matches!(
			file_name(&serde_json::json!({"id": ID}), &id()),
			Err(Error::Api(_))
		));
	}

	#[tokio::test]
	async fn a_replay_arrives_beside_the_others_and_is_not_fetched_twice() {
		let server = archive(ResponseTemplate::new(200).set_body_bytes(sdfz(ID)), 1).await;
		let (api, files) = addresses(&server);
		let data = tempfile::tempdir().unwrap();
		let archive = Archive {
			api: &api,
			files: &files,
			most: MOST,
		};

		let path = fetch(&crate::http::client("test"), &archive, &id(), data.path())
			.await
			.unwrap();

		assert_eq!(path, data.path().join("demos").join(NAME));
		assert_eq!(
			demo::head(&path)
				.unwrap()
				.game_id
				.map(|game| id().is(&game)),
			Some(true)
		);
		assert_eq!(left_in(&data.path().join("demos")), [NAME]);
		// The replay list sees it, and nothing half-done beside it.
		let listed: Vec<String> = crate::replays::entries(data.path())
			.unwrap()
			.into_iter()
			.map(|entry| entry.map)
			.collect();
		assert_eq!(listed, ["Mithril Mountain v2.0.1"]);

		let again = fetch(&crate::http::client("test"), &archive, &id(), data.path())
			.await
			.unwrap();
		assert_eq!(again, path);
	}

	#[tokio::test]
	async fn a_replay_whose_name_is_known_is_fetched_without_asking_bar() {
		let server = MockServer::start().await;
		Mock::given(method("GET"))
			.and(path(STORED))
			.respond_with(ResponseTemplate::new(200).set_body_bytes(sdfz(ID)))
			.expect(1)
			.mount(&server)
			.await;
		let (api, files) = addresses(&server);
		let dir = tempfile::tempdir().unwrap();
		let target = dir.path().join("mine.sdfz");
		let archive = Archive {
			api: &api,
			files: &files,
			most: MOST,
		};

		// The second time it is there, and nothing is asked for at all.
		for _ in 0..2 {
			fetch_to(
				&crate::http::client("test"),
				&archive,
				&id(),
				Some(NAME),
				&target,
			)
			.await
			.unwrap();
		}

		assert!(carries(&target, &id()));
		let asked = server.received_requests().await.unwrap();
		assert_eq!(asked.len(), 1, "{asked:?}");
	}

	#[tokio::test]
	async fn a_name_from_elsewhere_is_held_to_the_same_rule_as_bars() {
		let dir = tempfile::tempdir().unwrap();
		let error = fetch_to(
			&crate::http::client("test"),
			&BAR,
			&id(),
			Some("../../2026-08-24_03-17-52-397_Map_2026.07.04.sdfz"),
			&dir.path().join("mine.sdfz"),
		)
		.await
		.unwrap_err();
		assert!(matches!(error, Error::FileName(_)), "{error}");
	}

	#[tokio::test]
	async fn another_games_file_or_no_replay_at_all_is_thrown_away() {
		for stored in [
			sdfz("fd39ee6511683bd7bf0ea618fe19ea22"),
			b"<html>not found</html>".to_vec(),
		] {
			let server = archive(ResponseTemplate::new(200).set_body_bytes(stored), 1).await;
			let (api, files) = addresses(&server);
			let data = tempfile::tempdir().unwrap();
			let archive = Archive {
				api: &api,
				files: &files,
				most: MOST,
			};

			let error = fetch(&crate::http::client("test"), &archive, &id(), data.path())
				.await
				.unwrap_err();

			assert!(matches!(error, Error::Mismatch(_)), "{error}");
			assert!(left_in(&data.path().join("demos")).is_empty());
			assert!(left_in(&data.path().join("demos").join(INCOMING)).is_empty());
		}
	}

	#[tokio::test]
	async fn a_file_past_the_limit_is_stopped_and_removed() {
		let server = archive(
			ResponseTemplate::new(200).set_body_bytes(vec![0_u8; 8 * 1024]),
			1,
		)
		.await;
		let (api, files) = addresses(&server);
		let data = tempfile::tempdir().unwrap();
		let archive = Archive {
			api: &api,
			files: &files,
			most: 1024,
		};

		let error = fetch(&crate::http::client("test"), &archive, &id(), data.path())
			.await
			.unwrap_err();

		assert!(matches!(error, Error::Download(_)), "{error}");
		assert!(left_in(&data.path().join("demos").join(INCOMING)).is_empty());
	}
}
