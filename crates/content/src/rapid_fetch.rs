//! A rapid package fetched by modlobby itself rather than by pr-downloader:
//! its `.sdp`, then every pool file it lists that is not here yet, each held
//! to the md5 the package gives it before it is kept, and the `.sdp` last, so
//! the engine never finds a package with files missing. Formats as in
//! [`crate::archive`].
//!
//! Everything is written under one data directory's `packages/`, `pool/` and
//! `rapid/`, at a path made here: a package's md5 checked to be one, a pool
//! file's from the sixteen bytes its package gives, an index's from its
//! repo's address with anything that would climb refused.

use std::io::{Read as _, Write as _};
use std::path::{Component, Path, PathBuf};

use flate2::read::GzDecoder;
use md5::Digest as _;

use crate::archive::{self, Record};
use crate::rapid::Error;

/// How many pool files are asked for at once.
const AT_ONCE: usize = 16;

/// The most a `.sdp` may be on the wire. BAR's are about a megabyte.
const MOST_SDP: u64 = 64 << 20;

/// The package `md5` from the repo at `repo`, into `write`. `report` hears
/// the unpacked bytes fetched so far, of those missing.
pub(crate) async fn package(
	http: &reqwest::Client,
	repo: &str,
	md5: &str,
	write: &Path,
	report: &mut (dyn FnMut(u64, u64) + Send),
) -> Result<(), Error> {
	if !crate::is_md5(md5) {
		return Err(Error::Unsafe(md5.to_owned()));
	}
	let sdp = write.join("packages").join(format!("{md5}.sdp"));
	let url = format!("{repo}/packages/{md5}.sdp");
	let (packed, fetched) = match std::fs::read(&sdp) {
		Ok(held) => (held, false),
		Err(_) => (bounded(http, &url, MOST_SDP).await?, true),
	};
	let records = archive::records(packed.as_slice())
		.ok()
		.flatten()
		.ok_or_else(|| Error::Fetch {
			url: url.clone(),
			reason: "not a rapid package".into(),
		})?;
	pool_files(http, repo, write, missing(write, records), report).await?;
	if fetched {
		keep(write, &sdp, &packed)?;
	}
	Ok(())
}

/// The records whose pool file is not here yet, each content once: two
/// files of a package can be the same bytes.
fn missing(write: &Path, records: Vec<Record>) -> Vec<Record> {
	let mut missing: Vec<Record> = Vec::new();
	for record in records {
		let here = archive::pooled(write, &record.md5).exists();
		if !here && !missing.iter().any(|held| held.md5 == record.md5) {
			missing.push(record);
		}
	}
	missing
}

/// Every one of `records` from the repo's pool, [`AT_ONCE`] at a time.
async fn pool_files(
	http: &reqwest::Client,
	repo: &str,
	write: &Path,
	records: Vec<Record>,
	report: &mut (dyn FnMut(u64, u64) + Send),
) -> Result<(), Error> {
	let total = records.iter().map(|record| u64::from(record.size)).sum();
	let mut done = 0;
	report(done, total);
	let mut queue = records.into_iter();
	// Dropped on the first failure, which stops the rest.
	let mut running = tokio::task::JoinSet::new();
	loop {
		while running.len() < AT_ONCE
			&& let Some(record) = queue.next()
		{
			let (http, write) = (http.clone(), write.to_path_buf());
			let url = format!("{repo}/pool/{}/{}.gz", &record.md5[..2], &record.md5[2..]);
			running.spawn(async move { pool_file(&http, &url, &write, &record).await });
		}
		let Some(joined) = running.join_next().await else {
			return Ok(());
		};
		done += joined.map_err(|err| Error::Io(err.to_string()))??;
		report(done, total);
	}
}

/// One pool file, kept as it came (gzipped) once its unpacked contents are
/// the md5 its package gives them, as pr-downloader checks it. Its unpacked
/// size.
async fn pool_file(
	http: &reqwest::Client,
	url: &str,
	write: &Path,
	record: &Record,
) -> Result<u64, Error> {
	let size = u64::from(record.size);
	// Gzip makes a tiny or random file a little larger, never much.
	let packed = bounded(http, url, size * 2 + (64 << 10)).await?;
	let mut unpacked = Vec::new();
	GzDecoder::new(packed.as_slice())
		// One byte past the size, so a file longer than its package says
		// fails the md5 rather than filling memory.
		.take(size + 1)
		.read_to_end(&mut unpacked)
		.map_err(|err| Error::Fetch {
			url: url.to_owned(),
			reason: format!("not gzip: {err}"),
		})?;
	let got = crate::fetch::hex(&md5::Md5::digest(&unpacked));
	if got != record.md5 {
		return Err(Error::Fetch {
			url: url.to_owned(),
			reason: format!("its md5 is {got}, not the {} its package gives", record.md5),
		});
	}
	keep(write, &archive::pooled(write, &record.md5), &packed)?;
	Ok(size)
}

/// `index` (unpacked) kept where pr-downloader keeps a repo's: what the
/// engine finds a `rapid://` tag in, and what says which game a package is.
pub(crate) fn keep_index(write: &Path, repo: &str, index: &str) -> Result<(), Error> {
	let dir = index_dir(write, repo).ok_or_else(|| Error::Unsafe(repo.to_owned()))?;
	let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
	packed
		.write_all(index.as_bytes())
		.map_err(|err| Error::Io(err.to_string()))?;
	let packed = packed.finish().map_err(|err| Error::Io(err.to_string()))?;
	keep(write, &dir.join("versions.gz"), &packed)
}

/// `rapid/<host>/<path>`, as pr-downloader names a repo's directory (a port
/// after a `-`); `None` for an address with a part that is no plain name.
pub(crate) fn index_dir(write: &Path, repo: &str) -> Option<PathBuf> {
	let url = reqwest::Url::parse(repo).ok()?;
	let host = url.host_str()?.replace(':', "-");
	let host = match url.port() {
		Some(port) => format!("{host}-{port}"),
		None => host,
	};
	let mut dir = write.join("rapid").join(host);
	for segment in url.path_segments()?.filter(|segment| !segment.is_empty()) {
		let plain = segment != "." && segment != ".." && !segment.contains(['\\', ':', '%']);
		if !plain {
			return None;
		}
		dir.push(segment);
	}
	Some(dir)
}

/// `url`'s answer, refused past `most` bytes.
async fn bounded(http: &reqwest::Client, url: &str, most: u64) -> Result<Vec<u8>, Error> {
	let failed = |reason: String| Error::Fetch {
		url: url.to_owned(),
		reason,
	};
	let mut response = http
		.get(url)
		.send()
		.await
		.and_then(reqwest::Response::error_for_status)
		.map_err(|err| failed(err.to_string()))?;
	let mut bytes = Vec::new();
	while let Some(chunk) = response
		.chunk()
		.await
		.map_err(|err| failed(err.to_string()))?
	{
		bytes.extend_from_slice(&chunk);
		if bytes.len() as u64 > most {
			return Err(failed(format!("more than the {most} bytes it can be")));
		}
	}
	Ok(bytes)
}

/// Where under a data directory a rapid fetch may write.
const FENCE: [&str; 3] = ["packages", "pool", "rapid"];

/// Whether `path` is inside one of `write`'s [`FENCE`] directories, by
/// plain names only. Every path written here is made of checked parts; this
/// is the one gate they all pass, so a mistake in making one is refused
/// rather than written.
fn fenced(write: &Path, path: &Path) -> bool {
	let Ok(inside) = path.strip_prefix(write) else {
		return false;
	};
	let mut parts = inside.components();
	let first = parts.next();
	matches!(first, Some(Component::Normal(dir)) if FENCE.iter().any(|ok| dir == *ok))
		&& parts.all(|part| matches!(part, Component::Normal(_)))
}

/// `bytes` at `path`, by way of a staging file beside it, so nothing reads a
/// half-written one. Only inside the [`FENCE`].
fn keep(write: &Path, path: &Path, bytes: &[u8]) -> Result<(), Error> {
	let io = |err: std::io::Error| Error::Io(format!("{}: {err}", path.display()));
	let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
		return Err(Error::Unsafe(path.display().to_string()));
	};
	if !fenced(write, path) {
		return Err(Error::Unsafe(path.display().to_string()));
	}
	std::fs::create_dir_all(dir).map_err(io)?;
	let staging = dir.join(format!(".{}.part", name.to_string_lossy()));
	std::fs::write(&staging, bytes).map_err(io)?;
	std::fs::rename(&staging, path).map_err(io)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn only_rapids_own_directories_are_written() {
		let write = Path::new("data");
		assert!(fenced(write, &archive::pooled(write, &"ab".repeat(16))));
		assert!(fenced(write, &write.join("packages").join("x.sdp")));
		assert!(fenced(
			write,
			&write.join("rapid").join("host").join("versions.gz")
		));
		let mut outside = vec![
			write.join("springsettings.cfg"),
			write.join("engine").join("spring.exe"),
			write.join("packages").join("..").join("engine").join("x"),
			Path::new("elsewhere").join("pool").join("x"),
		];
		// Elsewhere a backslash is a letter of a file name.
		if cfg!(windows) {
			outside.push(write.join("packages").join(r"\\evil.example\share\x.sdp"));
		}
		for outside in outside {
			assert!(!fenced(write, &outside), "{}", outside.display());
		}
		assert!(matches!(
			keep(write, &write.join("games").join("x.sdz"), b""),
			Err(Error::Unsafe(_))
		));
	}

	#[test]
	fn a_repos_index_stays_under_rapid_as_pr_downloader_keeps_it() {
		let write = Path::new("data");
		let rapid = write.join("rapid");
		assert_eq!(
			index_dir(write, "https://repos.example/mods"),
			Some(rapid.join("repos.example").join("mods"))
		);
		assert_eq!(
			index_dir(write, "https://repos.example:8443/a/mods"),
			Some(rapid.join("repos.example-8443").join("a").join("mods"))
		);
		// The address is read as a URL, so a `..`, written with either slash,
		// is resolved against it and climbs no further than the host.
		for climbing in [
			"https://repos.example/a/../../../mods",
			r"https://repos.example/a\..\..\mods",
			"https://repos.example/a/%2e%2e/%2E%2E/mods",
		] {
			assert_eq!(
				index_dir(write, climbing),
				Some(rapid.join("repos.example").join("mods")),
				"{climbing}"
			);
		}
		assert_eq!(index_dir(write, "https://repos.example/a%5Cb"), None);
		assert_eq!(index_dir(write, "not an address"), None);
	}
}
