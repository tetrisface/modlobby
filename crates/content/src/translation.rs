//! What chat translation runs on: Mozilla's Bergamot engine and its language
//! models, the ones Firefox translates pages with. Fetched the first time a
//! language pair is asked for, and kept under the cache from then on.
//!
//! Only files `translation/models.json` names are fetched, from Firefox's own
//! CDN, and each is checked against the SHA-256 written there before and after
//! it is unpacked. That file is regenerated with
//! `scripts/translation-models.ts`, so a model changes with a release of ours
//! and never under one.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use ts_rs::TS;

use crate::fetch::{self, hash_file, sweep_stale_parts};

/// Where Firefox fetches the same files from.
pub const CDN: &str = "https://firefox-settings-attachments.cdn.mozilla.net/";

/// A part-fetched model is worth resuming for a week.
const STALE_PART_AFTER: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Debug, thiserror::Error)]
pub enum Error {
	#[error("there is no model for {0}")]
	Unknown(String),
	#[error(transparent)]
	Fetch(#[from] fetch::Error),
	#[error("{0} did not match its checksum")]
	Corrupt(String),
	#[error("{0}")]
	Io(String),
}

/// One file as the registry lists it: packed on the CDN, unpacked on disk.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct File {
	pub name: String,
	/// Under [`CDN`].
	pub path: String,
	pub size: u64,
	pub sha256: String,
	pub bytes: u64,
	pub unpacked_sha256: String,
}

#[derive(Debug, Deserialize)]
pub struct Manifest {
	pub engine: File,
	/// By the language translated from, then into. Each holds a `model`, a
	/// `lex` shortlist and a `vocab`, or a `srcvocab` and `trgvocab` pair.
	pub models: BTreeMap<String, BTreeMap<String, BTreeMap<String, File>>>,
}

impl Manifest {
	pub fn pinned() -> &'static Manifest {
		static PINNED: OnceLock<Manifest> = OnceLock::new();
		PINNED.get_or_init(|| {
			serde_json::from_str(include_str!("translation/models.json"))
				.expect("models.json is written by our own script")
		})
	}

	fn named(&self, id: &str) -> Option<&File> {
		std::iter::once(&self.engine)
			.chain(
				self.models
					.values()
					.flat_map(BTreeMap::values)
					.flat_map(BTreeMap::values),
			)
			.find(|file| file.unpacked_sha256 == id)
	}
}

/// The models there are, and what fetching each costs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TranslationModels {
	/// Bytes to download for the engine, which every model needs once.
	#[ts(type = "number")]
	pub engine: u64,
	pub pairs: Vec<TranslationPair>,
}

/// A pair of languages there is a model for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TranslationPair {
	/// The registry's codes: `de`, `zh-Hans`.
	pub from: String,
	pub to: String,
	/// Bytes to download, nothing once it is here.
	#[ts(type = "number")]
	pub size: u64,
}

/// One pair's files, ready to load. Each is named by the SHA-256 of its
/// bytes, which is also what [`Store::path`] takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TranslationPack {
	pub engine: String,
	/// By kind: `model`, `lex`, `vocab` or `srcvocab` and `trgvocab`.
	pub files: BTreeMap<String, PackFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PackFile {
	pub id: String,
	/// The registry's file name, which tells the engine how the model packs
	/// its weights.
	pub name: String,
}

/// The files on disk, one fetch at a time.
pub struct Store {
	http: reqwest::Client,
	cdn: String,
	dir: PathBuf,
	manifest: &'static Manifest,
	busy: tokio::sync::Mutex<()>,
}

impl Store {
	pub fn new(http: reqwest::Client, dir: PathBuf) -> Self {
		Self::with(http, CDN, dir, Manifest::pinned())
	}

	pub fn with(
		http: reqwest::Client,
		cdn: &str,
		dir: PathBuf,
		manifest: &'static Manifest,
	) -> Self {
		Self {
			http,
			cdn: cdn.to_owned(),
			dir,
			manifest,
			busy: tokio::sync::Mutex::new(()),
		}
	}

	pub fn models(&self) -> TranslationModels {
		let pairs = self.manifest.models.iter().flat_map(|(from, into)| {
			into.iter().map(move |(to, files)| TranslationPair {
				from: from.clone(),
				to: to.clone(),
				size: files.values().map(|file| self.missing(file)).sum(),
			})
		});
		TranslationModels {
			engine: self.missing(&self.manifest.engine),
			pairs: pairs.collect(),
		}
	}

	/// Fetches what translating `from` into `to` needs and is not here yet.
	/// `report` hears `(got, total)` over everything still to fetch.
	pub async fn get(
		&self,
		from: &str,
		to: &str,
		mut report: impl FnMut(u64, u64),
	) -> Result<TranslationPack, Error> {
		let files = self
			.manifest
			.models
			.get(from)
			.and_then(|into| into.get(to))
			.ok_or_else(|| Error::Unknown(format!("{from} into {to}")))?;
		// Two lines asking for the same pair fetch it once: the second finds
		// it here.
		let _one_at_a_time = self.busy.lock().await;
		std::fs::create_dir_all(&self.dir)
			.map_err(|err| Error::Io(format!("making {}: {err}", self.dir.display())))?;
		sweep_stale_parts(&self.dir, STALE_PART_AFTER);

		let wanted: Vec<&File> = std::iter::once(&self.manifest.engine)
			.chain(files.values())
			.filter(|file| self.missing(file) > 0)
			.collect();
		let total = wanted.iter().map(|file| file.size).sum();
		let mut done = 0;
		report(0, total);
		for file in wanted {
			self.fetch(file, |got| report(done + got, total)).await?;
			done += file.size;
		}

		Ok(TranslationPack {
			engine: self.manifest.engine.unpacked_sha256.clone(),
			files: files
				.iter()
				.map(|(kind, file)| {
					let id = file.unpacked_sha256.clone();
					let name = file.name.clone();
					(kind.clone(), PackFile { id, name })
				})
				.collect(),
		})
	}

	/// The file named `id`, when the manifest names it and it is here. Nothing
	/// else under the cache is reachable this way.
	pub fn path(&self, id: &str) -> Option<PathBuf> {
		let file = self.manifest.named(id)?;
		let path = self.dir.join(&file.unpacked_sha256);
		path.is_file().then_some(path)
	}

	/// The packed size still to fetch: nothing once the file is here.
	fn missing(&self, file: &File) -> u64 {
		if self.dir.join(&file.unpacked_sha256).is_file() {
			0
		} else {
			file.size
		}
	}

	async fn fetch(&self, file: &File, mut report: impl FnMut(u64)) -> Result<(), Error> {
		let part = self.dir.join(format!(".{}.part", file.unpacked_sha256));
		let url = format!("{}{}", self.cdn, file.path);
		fetch::resumable(&self.http, &url, &part, file.size, |got, _| report(got)).await?;

		let (file, dir) = (file.clone(), self.dir.clone());
		tokio::task::spawn_blocking(move || unpack(&file, &part, &dir))
			.await
			.map_err(|err| Error::Io(format!("unpacking: {err}")))?
	}
}

/// Checks the packed file, unpacks it beside the others and checks that too.
/// Nothing reaches its final name unchecked, and a file that fails either
/// check is removed, so the next try starts clean.
fn unpack(file: &File, part: &Path, dir: &Path) -> Result<(), Error> {
	let io = |what: &str, err: std::io::Error| Error::Io(format!("{what} {}: {err}", file.name));
	let packed = hash_file::<Sha256>(part).map_err(|err| io("reading", err))?;
	if packed != file.sha256 {
		let _ = std::fs::remove_file(part);
		return Err(Error::Corrupt(file.name.clone()));
	}

	let unpacking = dir.join(format!(".{}.unpacking.part", file.unpacked_sha256));
	let unpacked = (|| {
		let mut reader = std::io::BufReader::new(std::fs::File::open(part)?);
		let mut decoder =
			ruzstd::decoding::StreamingDecoder::new(&mut reader).map_err(std::io::Error::other)?;
		let mut out = Hashed {
			inner: std::fs::File::create(&unpacking)?,
			hasher: Sha256::new(),
		};
		std::io::copy(&mut decoder, &mut out)?;
		out.inner.sync_all()?;
		Ok(fetch::hex(&out.hasher.finalize()))
	})();
	let _ = std::fs::remove_file(part);
	let unpacked = unpacked.map_err(|err| io("unpacking", err))?;
	if unpacked != file.unpacked_sha256 {
		let _ = std::fs::remove_file(&unpacking);
		return Err(Error::Corrupt(file.name.clone()));
	}
	std::fs::rename(&unpacking, dir.join(&file.unpacked_sha256)).map_err(|err| io("keeping", err))
}

/// Hashes what passes through on its way to disk.
struct Hashed {
	inner: std::fs::File,
	hasher: Sha256,
}

impl std::io::Write for Hashed {
	fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
		let written = self.inner.write(buf)?;
		self.hasher.update(&buf[..written]);
		Ok(written)
	}

	fn flush(&mut self) -> std::io::Result<()> {
		self.inner.flush()
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use wiremock::matchers::path;
	use wiremock::{Mock, MockServer, ResponseTemplate};

	/// `bytes` as the registry would list them, packed.
	fn listed(name: &str, bytes: &[u8]) -> (File, Vec<u8>) {
		let packed =
			ruzstd::encoding::compress_to_vec(bytes, ruzstd::encoding::CompressionLevel::Fastest);
		let file = File {
			name: name.into(),
			path: format!("files/{name}.zst"),
			size: packed.len() as u64,
			sha256: fetch::sha256_hex(&packed),
			bytes: bytes.len() as u64,
			unpacked_sha256: fetch::sha256_hex(bytes),
		};
		(file, packed)
	}

	/// `body` at `file`'s place on `server`, asked for `times` times.
	async fn serve(server: &MockServer, file: &File, body: Vec<u8>, times: u64) {
		Mock::given(path(format!("/{}", file.path)))
			.respond_with(ResponseTemplate::new(200).set_body_bytes(body))
			.expect(times)
			.mount(server)
			.await;
	}

	/// A store on `server` whose one pair, `xx` into `en`, has a model and a
	/// vocab.
	fn store(server: &MockServer, dir: &Path, engine: &File, model: &File, vocab: &File) -> Store {
		let files = BTreeMap::from([
			("model".into(), model.clone()),
			("vocab".into(), vocab.clone()),
		]);
		let manifest = Box::leak(Box::new(Manifest {
			engine: engine.clone(),
			models: BTreeMap::from([("xx".to_owned(), BTreeMap::from([("en".to_owned(), files)]))]),
		}));
		Store::with(
			crate::http::client("test"),
			&format!("{}/", server.uri()),
			dir.to_path_buf(),
			manifest,
		)
	}

	#[tokio::test]
	async fn a_language_is_fetched_unpacked_and_named_by_its_checksum() {
		let server = MockServer::start().await;
		let dir = tempfile::tempdir().unwrap();
		let (engine, engine_zst) = listed("engine.wasm", b"wasm bytes");
		let (model, model_zst) = listed("model.xxen.intgemm.alphas.bin", &[7; 4096]);
		let (vocab, vocab_zst) = listed("vocab.xxen.spm", b"vocab");
		serve(&server, &engine, engine_zst, 1).await;
		serve(&server, &model, model_zst, 1).await;
		serve(&server, &vocab, vocab_zst, 1).await;
		let store = store(&server, dir.path(), &engine, &model, &vocab);
		let models = store.models();
		assert_eq!(models.engine, engine.size);
		assert_eq!(models.pairs[0].size, model.size + vocab.size);

		let mut heard = Vec::new();
		let pack = store
			.get("xx", "en", |got, total| heard.push((got, total)))
			.await
			.unwrap();

		let total = engine.size + model.size + vocab.size;
		assert_eq!(heard.last(), Some(&(total, total)));
		let model_path = store.path(&pack.files["model"].id).unwrap();
		assert_eq!(std::fs::read(model_path).unwrap(), vec![7; 4096]);
		assert_eq!(pack.engine, engine.unpacked_sha256);
		// Here now, so nothing more to fetch: the mocks' expect(1) holds it.
		let models = store.models();
		assert_eq!((models.engine, models.pairs[0].size), (0, 0));
		store.get("xx", "en", |_, _| {}).await.unwrap();
	}

	#[tokio::test]
	async fn a_file_that_does_not_match_its_checksum_is_not_kept() {
		let server = MockServer::start().await;
		let dir = tempfile::tempdir().unwrap();
		let (engine, engine_zst) = listed("engine.wasm", b"wasm bytes");
		let (model, _) = listed("model.xxen.intgemm.alphas.bin", &[7; 4096]);
		let (_, tampered) = listed("model.xxen.intgemm.alphas.bin", &[8; 4096]);
		let (vocab, vocab_zst) = listed("vocab.xxen.spm", b"vocab");
		serve(&server, &engine, engine_zst, 1).await;
		serve(&server, &model, tampered, 1).await;
		// Stopped at the model: nothing after it is fetched.
		serve(&server, &vocab, vocab_zst, 0).await;
		let store = store(&server, dir.path(), &engine, &model, &vocab);

		let err = store.get("xx", "en", |_, _| {}).await.unwrap_err();

		assert!(matches!(err, Error::Corrupt(_)), "{err}");
		assert_eq!(store.path(&model.unpacked_sha256), None);
		let left: Vec<_> = std::fs::read_dir(dir.path())
			.unwrap()
			.map(|entry| entry.unwrap().file_name().into_string().unwrap())
			.collect();
		assert_eq!(left, vec![engine.unpacked_sha256.clone()]);
	}

	#[test]
	fn only_files_the_manifest_names_can_be_read() {
		let dir = tempfile::tempdir().unwrap();
		std::fs::write(dir.path().join("settings.jsonc"), "{}").unwrap();
		let store = Store::new(crate::http::client("test"), dir.path().to_path_buf());

		assert_eq!(store.path("settings.jsonc"), None);
		assert_eq!(store.path("../settings.jsonc"), None);
	}

	#[test]
	fn every_pinned_pair_has_a_model_and_its_vocabulary() {
		let models = &Manifest::pinned().models;
		assert!(models["zh-Hans"].contains_key("en"));
		assert!(models["en"].contains_key("sv"));
		for (from, into) in models {
			for (to, files) in into {
				let vocab = files.contains_key("vocab")
					|| (files.contains_key("srcvocab") && files.contains_key("trgvocab"));
				assert!(
					files.contains_key("model") && vocab,
					"{from} into {to}: {:?}",
					files.keys()
				);
			}
		}
	}
}
