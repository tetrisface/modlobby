//! Reading one file back out of an installed game.
//!
//! Rapid does not keep a game as an archive on disk. It keeps a package index
//! at `packages/<md5>.sdp` listing every file with its own hash, and the
//! contents in a shared pool at `pool/<hh>/<rest>.gz`, so two versions sharing
//! a file store it once. Getting `modoptions.lua` out therefore means reading
//! the index, finding the entry, and decompressing one pool object.
//!
//! Both formats are pr-downloader's, which is what wrote them:
//!
//! - The `.sdp` is gzip, holding records of `<u8 name length><name><16 byte
//!   md5><4 byte crc32><4 byte size>` until end of file
//!   (`FileSystem.cpp:parseSdp`).
//! - A pool object is `pool/<first two hex chars>/<remaining thirty>.gz`
//!   (`FileSystem.cpp:getPoolFilename`), gzip again.
//!
//! Reading these directly is what lets the app use the game's own data — the
//! modoption table with its real names and descriptions — without shipping a
//! copy of it. bar-lobby does the same thing through its own archive layer
//! (`game-provider.ts:200`); Chobby asks the engine's Lua VM.

use std::io::Read;
use std::path::{Path, PathBuf};

use flate2::read::GzDecoder;

/// A file's worth of index record, before the name and hash.
const MD5_BYTES: usize = 16;
const RECORD_TAIL: usize = MD5_BYTES + 4 + 4;

/// A ceiling on one file read out of a pool object.
///
/// `modoptions.lua` is about 100 KB. This is generous enough for any Lua in a
/// game archive and small enough that a corrupt length cannot ask for a
/// gigabyte.
const MOST_WE_WILL_READ: u64 = 32 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum Error {
	#[error("{0}")]
	Io(#[from] std::io::Error),
	#[error("{0} is not a readable rapid package")]
	Malformed(PathBuf),
	#[error("{file} is not in this game")]
	Missing { file: String },
	#[error("the pool is missing the contents of {file}")]
	NotPooled { file: String },
}

/// Every file the package lists, as name and content hash.
///
/// The hash is hex, which is how the pool is keyed.
fn index(sdp: &Path) -> Result<Vec<(String, String)>, Error> {
	let records =
		records(std::fs::File::open(sdp)?)?.ok_or_else(|| Error::Malformed(sdp.to_path_buf()))?;
	Ok(records
		.into_iter()
		.map(|record| (record.name, record.md5))
		.collect())
}

/// One file a package lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Record {
	pub name: String,
	/// Of the file's contents, in hex: made here from sixteen bytes, so it is
	/// always a hash and never a path.
	pub md5: String,
	/// Unpacked.
	pub size: u32,
}

/// The records of a gzipped `.sdp`; `None` for one that is not.
pub(crate) fn records(packed: impl Read) -> Result<Option<Vec<Record>>, Error> {
	let mut bytes = Vec::new();
	GzDecoder::new(packed)
		.take(MOST_WE_WILL_READ)
		.read_to_end(&mut bytes)?;

	let mut files = Vec::new();
	let mut at = 0usize;
	while at < bytes.len() {
		let length = usize::from(bytes[at]);
		at += 1;
		let end = at + length + RECORD_TAIL;
		if length == 0 || end > bytes.len() {
			return Ok(None);
		}
		let name = String::from_utf8_lossy(&bytes[at..at + length]).into_owned();
		let md5 = &bytes[at + length..at + length + MD5_BYTES];
		let size = &bytes[end - 4..end];
		files.push(Record {
			name,
			md5: md5.iter().map(|byte| format!("{byte:02x}")).collect(),
			size: u32::from_be_bytes([size[0], size[1], size[2], size[3]]),
		});
		at = end;
	}
	Ok(Some(files))
}

/// Where the pool keeps the contents of a file with this hash.
pub(crate) fn pooled(data_dir: &Path, md5: &str) -> PathBuf {
	let (head, rest) = md5.split_at(2.min(md5.len()));
	data_dir.join("pool").join(head).join(format!("{rest}.gz"))
}

/// Every file a rapid package lists, with where the pool keeps its contents
/// (gzipped): the package's data directory is the one its `packages/` is in.
pub fn pooled_files(sdp: &Path) -> Result<Vec<(String, PathBuf)>, Error> {
	let data_dir = sdp
		.parent()
		.and_then(Path::parent)
		.ok_or_else(|| Error::Malformed(sdp.to_path_buf()))?;
	Ok(index(sdp)?
		.into_iter()
		.map(|(name, md5)| {
			let object = pooled(data_dir, &md5);
			(name, object)
		})
		.collect())
}

/// Every file name the rapid package with this md5 lists.
pub fn package_files(data_dir: &Path, package_md5: &str) -> Result<Vec<String>, Error> {
	let sdp = data_dir.join("packages").join(format!("{package_md5}.sdp"));
	Ok(index(&sdp)?.into_iter().map(|(name, _)| name).collect())
}

/// Every file under `prefix` in the unpacked game directory `game`, as paths
/// the archive would list them by (`units/armcom.lua`).
pub fn unpacked_files(game: &Path, prefix: &str) -> Vec<String> {
	let mut found = Vec::new();
	walk(&game.join(prefix), prefix.trim_end_matches('/'), &mut found);
	found
}

fn walk(dir: &Path, relative: &str, out: &mut Vec<String>) {
	let Ok(entries) = std::fs::read_dir(dir) else {
		return;
	};
	for entry in entries.flatten() {
		let name = entry.file_name().to_string_lossy().into_owned();
		let path = format!("{relative}/{name}");
		if entry.path().is_dir() {
			walk(&entry.path(), &path, out);
		} else {
			out.push(path);
		}
	}
}

/// One file's contents, out of the rapid package with this md5.
pub fn from_package(data_dir: &Path, package_md5: &str, file: &str) -> Result<Vec<u8>, Error> {
	let sdp = data_dir.join("packages").join(format!("{package_md5}.sdp"));
	let wanted = file.to_ascii_lowercase();
	let (_, content_md5) = index(&sdp)?
		.into_iter()
		// Archive names are compared without case: the engine's own virtual
		// file system is case-insensitive, and games are not consistent.
		.find(|(name, _)| name.to_ascii_lowercase() == wanted)
		.ok_or_else(|| Error::Missing {
			file: file.to_owned(),
		})?;

	let object = pooled(data_dir, &content_md5);
	let handle = std::fs::File::open(&object).map_err(|_| Error::NotPooled {
		file: file.to_owned(),
	})?;
	Ok(unpack(handle)?)
}

/// The contents of the pool's file at `object`.
pub(crate) fn unpooled(object: &Path) -> std::io::Result<Vec<u8>> {
	unpack(std::fs::File::open(object)?)
}

fn unpack(object: std::fs::File) -> std::io::Result<Vec<u8>> {
	let mut contents = Vec::new();
	GzDecoder::new(object)
		.take(MOST_WE_WILL_READ)
		.read_to_end(&mut contents)?;
	Ok(contents)
}

#[cfg(test)]
mod tests {
	use std::io::Write;

	use super::*;

	/// Writes a package and its pool objects, laid out as rapid does.
	fn install(dir: &Path, files: &[(&str, &[u8])]) -> String {
		std::fs::create_dir_all(dir.join("packages")).unwrap();
		let mut index = Vec::new();
		for (name, contents) in files {
			// The pool is keyed by the content's hash; any stable stand-in
			// does for a test, since nothing here verifies it.
			let md5: [u8; 16] = std::array::from_fn(|i| {
				name.as_bytes()
					.get(i)
					.copied()
					.unwrap_or(contents.len() as u8)
			});
			let hex: String = md5.iter().map(|byte| format!("{byte:02x}")).collect();

			index.push(name.len() as u8);
			index.extend_from_slice(name.as_bytes());
			index.extend_from_slice(&md5);
			index.extend_from_slice(&[0, 0, 0, 0]);
			index.extend_from_slice(&(contents.len() as u32).to_be_bytes());

			let object = pooled(dir, &hex);
			std::fs::create_dir_all(object.parent().unwrap()).unwrap();
			let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
			gz.write_all(contents).unwrap();
			std::fs::write(object, gz.finish().unwrap()).unwrap();
		}

		let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
		gz.write_all(&index).unwrap();
		let package = "abc123";
		std::fs::write(
			dir.join("packages").join(format!("{package}.sdp")),
			gz.finish().unwrap(),
		)
		.unwrap();
		package.to_owned()
	}

	#[test]
	fn a_file_comes_back_out_of_the_package_and_the_pool() {
		let dir = tempfile::tempdir().unwrap();
		let package = install(
			dir.path(),
			&[
				("modoptions.lua", b"return { { key = 'x' } }"),
				("luaai.lua", b"return {}"),
			],
		);
		let got = from_package(dir.path(), &package, "modoptions.lua").unwrap();
		assert_eq!(got, b"return { { key = 'x' } }");
	}

	#[test]
	fn a_folder_of_a_game_is_read_in_one_go_and_a_missing_game_has_nothing() {
		let dir = tempfile::tempdir().unwrap();
		let files: [(&str, &[u8]); 3] = [
			("Units/wind.lua", b"wind"),
			("modinfo.lua", b"x"),
			("units/lab.lua", b"lab"),
		];
		let package = install(dir.path(), &files);
		let md5 = "0".repeat(32);
		let sdp = |name: &str| dir.path().join("packages").join(format!("{name}.sdp"));
		std::fs::rename(sdp(&package), sdp(&md5)).unwrap();
		let repo = dir.path().join("rapid").join("host").join("byar");
		std::fs::create_dir_all(&repo).unwrap();
		let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
		writeln!(gz, "byar:test,{md5},,Game 1").unwrap();
		std::fs::write(repo.join("versions.gz"), gz.finish().unwrap()).unwrap();

		let library = crate::Library::new(crate::DataDirs::only(dir.path()));
		let units = [("Units/wind.lua", "wind"), ("units/lab.lua", "lab")]
			.map(|(name, text)| (name.to_owned(), text.to_owned()));
		assert_eq!(library.package_texts("Game 1", "units/"), units);
		assert!(library.package_texts("Game 2", "units/").is_empty());
	}

	#[test]
	fn the_name_is_matched_without_case_as_the_engine_does() {
		let dir = tempfile::tempdir().unwrap();
		let package = install(dir.path(), &[("ModOptions.lua", b"upper")]);
		assert_eq!(
			from_package(dir.path(), &package, "modoptions.lua").unwrap(),
			b"upper"
		);
	}

	#[test]
	fn a_file_the_game_does_not_have_says_so() {
		let dir = tempfile::tempdir().unwrap();
		let package = install(dir.path(), &[("modinfo.lua", b"x")]);
		assert!(matches!(
			from_package(dir.path(), &package, "modoptions.lua"),
			Err(Error::Missing { .. })
		));
	}

	#[test]
	fn contents_missing_from_the_pool_are_told_apart_from_a_missing_entry() {
		let dir = tempfile::tempdir().unwrap();
		let package = install(dir.path(), &[("modoptions.lua", b"x")]);
		std::fs::remove_dir_all(dir.path().join("pool")).unwrap();
		assert!(matches!(
			from_package(dir.path(), &package, "modoptions.lua"),
			Err(Error::NotPooled { .. })
		));
	}

	#[test]
	fn a_truncated_index_is_refused_rather_than_read_past() {
		let dir = tempfile::tempdir().unwrap();
		let package = install(dir.path(), &[("modoptions.lua", b"x")]);
		// A record that claims a longer name than the file holds.
		let path = dir.path().join("packages").join(format!("{package}.sdp"));
		let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
		gz.write_all(&[200, b'a', b'b']).unwrap();
		std::fs::write(&path, gz.finish().unwrap()).unwrap();
		assert!(matches!(
			from_package(dir.path(), &package, "modoptions.lua"),
			Err(Error::Malformed(_))
		));
	}
}
