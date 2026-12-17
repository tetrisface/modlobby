//! The record of every path the container was granted, so what is no longer
//! in the policy can be taken back, and nothing is left on a directory
//! modlobby has forgotten about; and of when each grant was made, so one
//! nothing has changed under since is not made again.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How much earlier than a grant began its time is recorded. The filesystem
/// stamps a change with a clock that moves in steps of up to ~16 ms, so a
/// change just after the grant began can carry a time just before it; this
/// counts it as after instead. Too early costs a grant made once more.
pub(crate) const MARGIN: Duration = Duration::from_secs(2);

#[derive(serde::Serialize, serde::Deserialize)]
struct Entry {
	path: PathBuf,
	/// Milliseconds since 1970 that the last grant counts from: when it
	/// began, less [`MARGIN`]. `None` for one that never finished.
	since: Option<u64>,
}

pub struct Grants {
	path: PathBuf,
	held: BTreeMap<PathBuf, Option<u64>>,
}

impl Grants {
	/// The record at `path`; one that is missing or unreadable holds nothing,
	/// and the next save replaces it. A record from before grants were timed,
	/// a list of paths, holds them untimed.
	pub fn load(path: &Path) -> Self {
		let text = std::fs::read_to_string(path).unwrap_or_default();
		let held = serde_json::from_str::<Vec<Entry>>(&text)
			.map(|entries| {
				entries
					.into_iter()
					.map(|entry| (entry.path, entry.since))
					.collect()
			})
			.or_else(|_| {
				serde_json::from_str::<Vec<PathBuf>>(&text)
					.map(|paths| paths.into_iter().map(|path| (path, None)).collect())
			})
			.unwrap_or_default();
		Self {
			path: path.to_path_buf(),
			held,
		}
	}

	pub fn held(&self) -> BTreeSet<PathBuf> {
		self.held.keys().cloned().collect()
	}

	/// Revokes what is held but no longer wanted, then grants what is wanted
	/// and records the result.
	///
	/// A grant reaches only what is there when it is made: a file moved into
	/// a content directory later keeps the permissions it came with. So a
	/// path is granted again unless `unchanged` says nothing under it has
	/// changed since its last grant, which it is asked with. `grant` is told
	/// that time too, `None` when no grant finished: what arrived since is all
	/// that can lack it.
	pub fn reconcile(
		&mut self,
		wanted: &[PathBuf],
		mut unchanged: impl FnMut(&Path, SystemTime) -> bool,
		mut grant: impl FnMut(&Path, Option<SystemTime>) -> Result<(), String>,
		mut revoke: impl FnMut(&Path) -> Result<(), String>,
	) -> Result<(), String> {
		let wanted_set: BTreeSet<PathBuf> = wanted.iter().cloned().collect();
		for stale in self.held.keys().filter(|path| !wanted_set.contains(*path)) {
			revoke(stale)?;
		}
		self.held.retain(|path, _| wanted_set.contains(path));
		self.save()?;
		for path in wanted {
			let since = self.held.get(path).copied().flatten().map(time_of);
			if since.is_some_and(|since| unchanged(path, since)) {
				continue;
			}
			// On record before it is made, untimed: a grant interrupted
			// halfway is still a grant to take back, and one to make again.
			self.held.insert(path.clone(), None);
			self.save()?;
			let began = SystemTime::now();
			grant(path, since)?;
			self.held
				.insert(path.clone(), Some(millis_of(began - MARGIN)));
		}
		self.save()
	}

	/// Written whole or not at all: a torn record would read as empty and
	/// forget every grant.
	fn save(&self) -> Result<(), String> {
		let held: Vec<Entry> = self
			.held
			.iter()
			.map(|(path, since)| Entry {
				path: path.clone(),
				since: *since,
			})
			.collect();
		let text = serde_json::to_string_pretty(&held).map_err(|err| err.to_string())?;
		let failed = |err: std::io::Error| {
			format!(
				"recording the sandbox grants in {}: {err}",
				self.path.display()
			)
		};
		if let Some(parent) = self.path.parent() {
			std::fs::create_dir_all(parent).map_err(failed)?;
		}
		let fresh = self.path.with_extension("json.tmp");
		std::fs::write(&fresh, text).map_err(failed)?;
		std::fs::rename(&fresh, &self.path).map_err(failed)
	}
}

fn millis_of(time: SystemTime) -> u64 {
	time.duration_since(UNIX_EPOCH).map_or(0, |since| {
		u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
	})
}

fn time_of(millis: u64) -> SystemTime {
	UNIX_EPOCH + Duration::from_millis(millis)
}

#[cfg(test)]
mod tests {
	use super::*;
	use std::cell::RefCell;
	use std::time::{Duration, SystemTime};

	fn paths(names: &[&str]) -> Vec<PathBuf> {
		names.iter().map(PathBuf::from).collect()
	}

	fn held(file: &Path) -> BTreeSet<PathBuf> {
		Grants::load(file).held()
	}

	#[test]
	fn a_grant_no_longer_in_the_policy_is_revoked() {
		let dir = tempfile::tempdir().unwrap();
		let file = dir.path().join("sandbox-grants.json");
		std::fs::write(&file, r#"["C:/old/games", "C:/kept/games"]"#).unwrap();
		let mut grants = Grants::load(&file);
		let revoked = RefCell::new(Vec::new());
		grants
			.reconcile(
				&paths(&["C:/kept/games"]),
				|_, _| false,
				|_, _| Ok(()),
				|path| {
					revoked.borrow_mut().push(path.to_path_buf());
					Ok(())
				},
			)
			.unwrap();
		assert_eq!(revoked.into_inner(), paths(&["C:/old/games"]));
		assert_eq!(held(&file), paths(&["C:/kept/games"]).into_iter().collect());
	}

	/// A grant reaches the files that are there when it is made; a file moved
	/// in later keeps the permissions it came with. So a grant is made again
	/// unless the caller can tell nothing under it changed since the last one,
	/// which it is asked with when that one began, less a margin. The grant
	/// made again is told the same time: only what arrived since can lack it.
	#[test]
	fn a_grant_is_made_again_unless_nothing_changed_since_the_last() {
		let dir = tempfile::tempdir().unwrap();
		let file = dir.path().join("sandbox-grants.json");
		let wanted = paths(&["C:/kept/games", "C:/new/maps"]);
		let before = SystemTime::now();
		Grants::load(&file)
			.reconcile(&wanted, |_, _| true, |_, _| Ok(()), |_| Ok(()))
			.unwrap();
		let after = SystemTime::now();

		let asked = RefCell::new(Vec::new());
		let granted = RefCell::new(Vec::new());
		Grants::load(&file)
			.reconcile(
				&wanted,
				|path, since| {
					asked.borrow_mut().push(since);
					path == Path::new("C:/kept/games")
				},
				|path, since| {
					granted.borrow_mut().push((path.to_path_buf(), since));
					Ok(())
				},
				|_| Ok(()),
			)
			.unwrap();
		let granted = granted.into_inner();
		assert_eq!(
			granted
				.iter()
				.map(|(path, _)| path.clone())
				.collect::<Vec<_>>(),
			paths(&["C:/new/maps"])
		);
		let told = granted.iter().map(|(_, since)| since.expect("a time"));
		for since in asked.into_inner().into_iter().chain(told) {
			assert!(since >= before - MARGIN - Duration::from_millis(1));
			assert!(since <= after - MARGIN);
		}
	}

	/// A record from before grants were timed, or one whose grant never
	/// finished, says nothing about what is under the path: granted again,
	/// told no time, so whole.
	#[test]
	fn a_grant_without_a_time_is_made_again() {
		let dir = tempfile::tempdir().unwrap();
		let file = dir.path().join("sandbox-grants.json");
		std::fs::write(&file, r#"["C:/kept/games"]"#).unwrap();
		let granted = RefCell::new(Vec::new());
		Grants::load(&file)
			.reconcile(
				&paths(&["C:/kept/games"]),
				|_, _| true,
				|path, since| {
					granted.borrow_mut().push((path.to_path_buf(), since));
					Ok(())
				},
				|_| Ok(()),
			)
			.unwrap();
		assert_eq!(
			granted.into_inner(),
			vec![(PathBuf::from("C:/kept/games"), None)]
		);
	}

	#[test]
	fn a_missing_or_broken_record_holds_nothing() {
		let dir = tempfile::tempdir().unwrap();
		assert!(held(&dir.path().join("none.json")).is_empty());
		let broken = dir.path().join("broken.json");
		std::fs::write(&broken, "{not json").unwrap();
		assert!(held(&broken).is_empty());
	}

	/// A grant is on record before it is made: a crash in the middle of
	/// making it must not leave an entry nobody knows to take back, nor one
	/// that reads as finished.
	#[test]
	fn a_grant_is_recorded_before_it_is_made() {
		let dir = tempfile::tempdir().unwrap();
		let file = dir.path().join("sandbox-grants.json");
		let err = Grants::load(&file)
			.reconcile(
				&paths(&["C:/new/games"]),
				|_, _| true,
				|_, _| Err("crashed mid-grant".into()),
				|_| Ok(()),
			)
			.unwrap_err();
		assert_eq!(err, "crashed mid-grant");
		assert_eq!(held(&file), paths(&["C:/new/games"]).into_iter().collect());
		let granted = RefCell::new(0);
		Grants::load(&file)
			.reconcile(
				&paths(&["C:/new/games"]),
				|_, _| true,
				|_, _| {
					*granted.borrow_mut() += 1;
					Ok(())
				},
				|_| Ok(()),
			)
			.unwrap();
		assert_eq!(granted.into_inner(), 1, "an unfinished grant is made again");
	}
}
