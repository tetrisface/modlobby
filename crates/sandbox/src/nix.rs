//! What a sandbox needs from the Nix store, on a host like NixOS that keeps
//! every program and library there and reaches them through links from
//! `/run` and `/lib64`.
//!
//! The sandbox gets the closure of what it runs, never the whole store: the
//! store also holds the system's configuration and the user's own generated
//! files.

use std::path::{Path, PathBuf};

use crate::bwrap::System;

pub const STORE: &str = "/nix/store";

/// Every store path named in `bytes`, found as Nix finds a file's
/// references: `/nix/store/`, a 32-character hash, `-` and a name.
pub fn references(bytes: &[u8]) -> Vec<PathBuf> {
	const PREFIX: &[u8] = b"/nix/store/";
	let in_hash = |byte: &u8| b"0123456789abcdfghijklmnpqrsvwxyz".contains(byte);
	let in_name = |byte: &u8| byte.is_ascii_alphanumeric() || b"+-._?=".contains(byte);
	let mut found: Vec<PathBuf> = Vec::new();
	let mut from = 0;
	while let Some(offset) = bytes[from..]
		.windows(PREFIX.len())
		.position(|window| window == PREFIX)
	{
		let start = from + offset;
		let entry_at = start + PREFIX.len();
		let end = bytes[entry_at..]
			.iter()
			.position(|byte| !in_name(byte))
			.map_or(bytes.len(), |len| entry_at + len);
		from = entry_at;
		let entry = &bytes[entry_at..end];
		let hashed = entry.len() > 33 && entry[..32].iter().all(in_hash) && entry[32] == b'-';
		let path = PathBuf::from(String::from_utf8_lossy(&bytes[start..end]).into_owned());
		if hashed && !found.contains(&path) {
			found.push(path);
		}
	}
	found
}

/// The store path `path` lies in.
pub fn store_path(path: &Path) -> Option<PathBuf> {
	let entry = path.strip_prefix(STORE).ok()?.components().next()?;
	Some(Path::new(STORE).join(entry))
}

/// The pieces of the sandbox's root for `ends`, each a path the sandbox
/// names paired with where it ends in the store: `closure` bound, and a link
/// from each path to its end that the binds and `system` do not already
/// hold. A link goes straight to the end, so the store paths on the way
/// there -- the system's own among them, named after the host -- never
/// show inside.
pub fn pieces(ends: &[(PathBuf, PathBuf)], closure: &[PathBuf], system: &[System]) -> Vec<System> {
	let mut pieces: Vec<System> = closure.iter().cloned().map(System::Bind).collect();
	let mut ends = ends.to_vec();
	// A path before the paths below it, which its link then holds.
	ends.sort();
	for (path, end) in ends {
		let held = system.iter().chain(&pieces).any(|piece| match piece {
			System::Bind(bound) => path.starts_with(bound),
			System::Link { at, .. } => path.starts_with(at),
		});
		if path != end && !held {
			pieces.push(System::Link { at: path, to: end });
		}
	}
	pieces
}

#[cfg(test)]
mod tests {
	use super::*;

	const GLIBC: &str = "/nix/store/0123456789abcdfghijklmnpqrsvwxyz-glibc-2.40-66";
	const GCC: &str = "/nix/store/zyxwvsrqpnmlkjihgfdcba9876543210-gcc-14.3.0-lib";

	/// The helper's loader and every directory of its run path, which a
	/// colon joins: missing one, the helper cannot start inside.
	#[test]
	fn the_loader_and_each_run_path_entry_are_references() {
		let bytes = format!(
			"\x7fELF\0{GLIBC}/lib/ld-linux-x86-64.so.2\0\0{GLIBC}/lib:{GCC}/lib\0\
			 /nix/store/tooshort-name\0{GLIBC}/lib\0"
		);
		assert_eq!(
			references(bytes.as_bytes()),
			[PathBuf::from(GLIBC), PathBuf::from(GCC)]
		);
	}

	/// nix-ld's loader is under `/lib64`, which the sandbox binds whole; the
	/// engine's libraries come by `/run/current-system`, whose store path is
	/// named after the host and is not in any closure.
	#[test]
	fn a_path_gets_a_link_to_its_end_unless_the_root_already_holds_it() {
		let drivers = PathBuf::from("/nix/store/d-graphics-drivers");
		let nix_ld = PathBuf::from("/nix/store/n-nix-ld");
		let libraries = PathBuf::from("/nix/store/l-ld-library-path");
		let ends = [
			(PathBuf::from("/run/opengl-driver"), drivers.clone()),
			(
				PathBuf::from("/lib64/ld-linux-x86-64.so.2"),
				nix_ld.join("libexec/nix-ld"),
			),
			(
				PathBuf::from("/run/current-system/sw/share/nix-ld/lib/ld.so"),
				PathBuf::from(GLIBC).join("lib/ld-linux-x86-64.so.2"),
			),
			(
				PathBuf::from("/run/current-system/sw/share/nix-ld/lib"),
				libraries.join("share/nix-ld/lib"),
			),
			(
				PathBuf::from(GLIBC).join("lib"),
				PathBuf::from(GLIBC).join("lib"),
			),
		];
		let closure = [
			drivers.clone(),
			nix_ld.clone(),
			libraries.clone(),
			GLIBC.into(),
		];
		let system = [System::Bind("/usr".into()), System::Bind("/lib64".into())];
		assert_eq!(
			pieces(&ends, &closure, &system),
			[
				System::Bind(drivers.clone()),
				System::Bind(nix_ld),
				System::Bind(libraries.clone()),
				System::Bind(GLIBC.into()),
				System::Link {
					at: "/run/current-system/sw/share/nix-ld/lib".into(),
					to: libraries.join("share/nix-ld/lib"),
				},
				System::Link {
					at: "/run/opengl-driver".into(),
					to: drivers,
				},
			]
		);
	}
}
