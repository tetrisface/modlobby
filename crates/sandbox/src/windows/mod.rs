//! A Windows AppContainer around the engine.
//!
//! The container is a token the kernel checks when the process opens a file,
//! a key or a socket: by default it can read the system's directories and
//! nothing of the user's, so the policy's grants are everything the engine
//! sees. A job object takes the clipboard and the desktop away, the
//! child-process policy takes `Spring.Start` away, and the capability list
//! decides whether it has the network at all.

mod acl;
mod desktop;
mod env;
mod job;
mod process;
mod sid;
mod winsta;

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{PSID, SID_AND_ATTRIBUTES};
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};

use crate::grants::Grants;
use crate::{Confined, Confinement, Guard, Network, Policy};

/// The mods profile's name, made at start to find out whether AppContainers
/// work here. Its SID is a hash of this, the same on every machine; every
/// launch runs as its policy's [`crate::Profile`].
pub const PROFILE: &str = "modlobby.engine";

/// `SE_GROUP_ENABLED`, on a capability in the token.
const SE_GROUP_ENABLED: u32 = 0x4;

pub struct AppContainer {
	sid: sid::Sid,
}

impl AppContainer {
	pub fn new() -> Result<Self, String> {
		Ok(Self {
			sid: sid::Sid::profile(PROFILE)?,
		})
	}

	/// Everything the policy grants, and what was granted last time and is
	/// not in it any more, reconciled through the record in
	/// `policy.grants_file`.
	fn grants(&self, sid: &sid::Sid, policy: &Policy) -> Result<(), String> {
		let container = sid;
		let sid = sid.as_psid();
		let plan = plan(policy);
		let wanted: Vec<PathBuf> = plan.iter().map(|(path, _, _)| path.clone()).collect();
		let planned = |path: &Path| {
			plan.iter()
				.find(|(planned, _, _)| planned == path)
				.map(|(_, access, inherit)| (*access, *inherit))
				.expect("a wanted path is a planned one")
		};
		Grants::load(&policy.grants_file).reconcile(
			&wanted,
			// The entry is still exactly the one planned, and nothing has
			// arrived under it that the last grant could not have reached.
			|path, since| {
				let (access, inherit) = planned(path);
				acl::holds(path, sid, access, inherit) && !changed_since(path, inherit, since)
			},
			|path, since| {
				let (access, inherit) = planned(path);
				let began = std::time::Instant::now();
				// Still handed down from here: only what arrived since can
				// lack it. Mending is the quick way to the same grant, so
				// any trouble with it costs the whole one.
				let mended = match since {
					Some(since)
						if inherit == acl::Inherit::Tree
							&& acl::holds(path, sid, access, inherit) =>
					{
						mend(path, container, access, since)
							.inspect_err(|err| tracing::warn!(%err, "granting whole"))
							.ok()
					}
					_ => None,
				};
				let done = match mended {
					Some(count) => format!("{count} mended"),
					None => {
						acl::grant(path, sid, access, inherit)?;
						"granted whole".to_owned()
					}
				};
				let ms = began.elapsed().as_millis();
				if ms >= 100 {
					tracing::info!(path = %path.display(), ms, done, "sandbox grant");
				}
				Ok(())
			},
			|path| {
				// A directory that is gone has nothing left to revoke.
				if !path.exists() {
					return Ok(());
				}
				acl::revoke(path, sid)
			},
		)
	}
}

/// Each path the policy grants, with its access and whether it inherits:
/// the engine's directory read and execute; each root listable and its
/// content directories readable, with whatever they link to; the write
/// directory everything.
fn plan(policy: &Policy) -> Vec<(PathBuf, u32, acl::Inherit)> {
	let mut plan: Vec<(PathBuf, u32, acl::Inherit)> = policy
		.exe_dirs
		.iter()
		.map(|dir| (dir.clone(), acl::READ | acl::EXECUTE, acl::Inherit::Tree))
		.collect();
	for root in &policy.roots {
		// Inherited: a root holds only links, and a link is opened through
		// an entry of its own, which has to carry the grant. Propagation
		// stops at the link; the target gets its own grant below.
		plan.push((root.dir.clone(), acl::READ, acl::Inherit::Tree));
		for dir in &root.subdirs {
			if !dir.is_dir() {
				continue;
			}
			plan.extend(
				linked_dirs(dir)
					.into_iter()
					.map(|target| (target, acl::READ, acl::Inherit::Tree)),
			);
			plan.push((dir.clone(), acl::READ, acl::Inherit::Tree));
		}
	}
	if policy.read_only.is_empty() {
		plan.push((policy.write.clone(), acl::ALL, acl::Inherit::Tree));
		add_parents(policy, &mut plan);
		return plan;
	}
	// No write grant may reach a read-only place: the container's own access
	// check ignores a deny for its SID. So the write directory is granted
	// with the files directly in it, each directory in it but the read-only
	// ones whole, and those only to read. Without the right to delete what
	// is in the write directory, a read-only place cannot be renamed away
	// and replaced either.
	plan.push((
		policy.write.clone(),
		acl::MODIFY & !acl::DELETE_CHILD,
		acl::Inherit::Files,
	));
	plan.extend(
		own_dirs(&policy.write)
			.into_iter()
			.filter(|dir| !policy.read_only.contains(dir))
			.map(|dir| (dir, acl::MODIFY, acl::Inherit::Tree)),
	);
	// Links are followed from these alone: anywhere else in the write
	// directory the game could have made one, to let itself in.
	for place in policy
		.read_only
		.iter()
		.filter(|place| content_target(place))
	{
		plan.push((place.clone(), acl::READ | acl::EXECUTE, acl::Inherit::Tree));
		plan.extend(
			linked_dirs(place)
				.into_iter()
				.map(|target| (target, acl::READ, acl::Inherit::Tree)),
		);
	}
	add_parents(policy, &mut plan);
	plan
}

/// The directory above each place the engine looks a data directory up --
/// the write directory, each root, each engine directory -- listable and no
/// more: an older engine's `stat` searches it for the name, and without it
/// finds no write directory and crashes. Names only, never what they hold,
/// and never a drive, the user's profile or above it.
fn add_parents(policy: &Policy, plan: &mut Vec<(PathBuf, u32, acl::Inherit)>) {
	let dirs = std::iter::once(&policy.write)
		.chain(policy.roots.iter().map(|root| &root.dir))
		.chain(policy.exe_dirs.iter());
	for parent in dirs.filter_map(|dir| dir.parent()) {
		let parent = parent.to_path_buf();
		if !content_target(&parent) || plan.iter().any(|(held, _, _)| *held == parent) {
			continue;
		}
		plan.push((parent, acl::LIST, acl::Inherit::This));
	}
}

/// Whether anything may have arrived under `path` since `since` that a grant
/// reaching as far as `inherit` would not have reached.
///
/// Whatever arrives in a folder -- created, moved or renamed in -- changes
/// that folder's modified time, so a grant's whole reach is checked by
/// walking its folders without opening a file. Each folder's time is read
/// from the folder itself: the copy in its parent's listing is updated
/// lazily. Links are not followed: a grant stops at a link, and its target
/// is granted, and checked, on its own. Anything unreadable counts as a
/// change, which costs a grant.
fn changed_since(path: &Path, inherit: acl::Inherit, since: std::time::SystemTime) -> bool {
	let changed = |dir: &Path| modified_since(dir, since);
	match inherit {
		acl::Inherit::This => false,
		acl::Inherit::Files => changed(path),
		acl::Inherit::Tree => {
			let mut pending = vec![path.to_path_buf()];
			while let Some(dir) = pending.pop() {
				if changed(&dir) {
					return true;
				}
				let Ok(entries) = std::fs::read_dir(&dir) else {
					return true;
				};
				for entry in entries {
					let Ok(entry) = entry else { return true };
					let Ok(kind) = entry.file_type() else {
						return true;
					};
					if kind.is_dir() && !kind.is_symlink() {
						pending.push(entry.path());
					}
				}
			}
			false
		}
	}
}

/// Whether `dir`'s own modified time is at or after `since`, or unreadable.
fn modified_since(dir: &Path, since: std::time::SystemTime) -> bool {
	std::fs::symlink_metadata(dir)
		.and_then(|meta| meta.modified())
		.map_or(true, |at| at >= since)
}

/// What arrived under `root` since `since` and does not let `sid` in for
/// `access`, handed what its folder hands down, entry by entry; how many.
/// An entry made inside took that when it was made; only one moved in from
/// elsewhere keeps the permissions it came with. Granting `root` again
/// would rewrite every entry under it: ~2.5 s for a pool of 45 000 files,
/// ~22 s for the four large trees a BAR update changes. Here an entry is
/// only read, only in folders changed since, on every core. Links are left
/// alone: reading or writing one reaches its target, which is granted on
/// its own.
fn mend(
	root: &Path,
	sid: &sid::Sid,
	access: u32,
	since: std::time::SystemTime,
) -> Result<usize, String> {
	let failed = |dir: &Path, err: std::io::Error| format!("listing {}: {err}", dir.display());
	let mut arrived = Vec::new();
	let mut pending = vec![root.to_path_buf()];
	while let Some(dir) = pending.pop() {
		let changed = modified_since(&dir, since);
		for entry in std::fs::read_dir(&dir).map_err(|err| failed(&dir, err))? {
			let entry = entry.map_err(|err| failed(&dir, err))?;
			let kind = entry.file_type().map_err(|err| failed(&dir, err))?;
			if kind.is_symlink() {
				continue;
			}
			let path = entry.path();
			if kind.is_dir() {
				pending.push(path.clone());
			}
			if changed {
				arrived.push(path);
			}
		}
	}
	let psid = sid.as_psid();
	let mut mended = 0;
	for path in lacking(&arrived, sid, access) {
		// Read again: a folder mended before it handed it on to all it holds.
		if !acl::carries(&path, psid, access) {
			acl::reinherit(&path)?;
			mended += 1;
		}
	}
	Ok(mended)
}

/// Those of `paths` that do not let `sid` in for `access`, read on every
/// core, in their order.
fn lacking(paths: &[PathBuf], sid: &sid::Sid, access: u32) -> Vec<PathBuf> {
	let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
	let chunk = paths.len().div_ceil(threads).max(1);
	std::thread::scope(|scope| {
		let parts: Vec<_> = paths
			.chunks(chunk)
			.map(|part| {
				scope.spawn(move || {
					let sid = sid.as_psid();
					part.iter()
						.filter(|path| !acl::carries(path, sid, access))
						.cloned()
						.collect::<Vec<_>>()
				})
			})
			.collect();
		parts
			.into_iter()
			.flat_map(|part| part.join().expect("a permissions read panicked"))
			.collect()
	})
}

/// The directories directly in `dir`, links left out: a grant set through a
/// link lands on whatever it points at.
fn own_dirs(dir: &Path) -> Vec<PathBuf> {
	let Ok(entries) = std::fs::read_dir(dir) else {
		return Vec::new();
	};
	entries
		.filter_map(Result::ok)
		.filter(|entry| {
			entry
				.file_type()
				.is_ok_and(|kind| kind.is_dir() && !kind.is_symlink())
		})
		.map(|entry| entry.path())
		.collect()
}

/// The directories that links in `dir` lead to, and links one level into
/// an archive directory (`*.sdd`) under it: the BAR launcher's dev mode
/// links a game to a checkout, or makes one of links into a checkout, a
/// subdirectory each, and the engine walks into both. Nothing deeper is
/// followed, and no target that is a drive, the user's profile or above it,
/// or a `.git` directory is taken.
fn linked_dirs(dir: &Path) -> Vec<PathBuf> {
	let mut found: Vec<PathBuf> = Vec::new();
	let mut take = |path: &Path| {
		if let Some(target) = link_target(path).filter(|target| content_target(target))
			&& !found.contains(&target)
		{
			found.push(target);
		}
	};
	let Ok(entries) = std::fs::read_dir(dir) else {
		return found;
	};
	for entry in entries.filter_map(Result::ok) {
		let path = entry.path();
		let Ok(kind) = entry.file_type() else {
			continue;
		};
		if kind.is_symlink() {
			take(&path);
			continue;
		}
		let archive = kind.is_dir()
			&& path
				.extension()
				.is_some_and(|ext| ext.eq_ignore_ascii_case("sdd"));
		if !archive {
			continue;
		}
		let Ok(inside) = std::fs::read_dir(&path) else {
			continue;
		};
		for entry in inside.filter_map(Result::ok) {
			if entry.file_type().is_ok_and(|kind| kind.is_symlink()) {
				take(&entry.path());
			}
		}
	}
	found
}

/// Whether a link target may be granted: a directory that is not a drive
/// root, not the user's profile or any directory above it, and not `.git`.
fn content_target(target: &Path) -> bool {
	if !target.is_dir() || target.parent().is_none() {
		return false;
	}
	if target
		.file_name()
		.is_some_and(|name| name.eq_ignore_ascii_case(".git"))
	{
		return false;
	}
	let profile = std::env::var_os("USERPROFILE")
		.map(PathBuf::from)
		.and_then(|profile| std::fs::canonicalize(profile).ok())
		.map(plain);
	match profile {
		Some(profile) => !profile.starts_with(target),
		None => true,
	}
}

/// Where a link leads, canonical; `None` for anything that is not a link to
/// somewhere that exists.
fn link_target(path: &Path) -> Option<PathBuf> {
	let target = std::fs::read_link(path).ok()?;
	let target = if target.is_relative() {
		path.parent()?.join(target)
	} else {
		target
	};
	std::fs::canonicalize(&target).ok().map(plain)
}

/// A canonical path without the `\?\` prefix, which the ACL calls take
/// but the grants record need not carry.
fn plain(path: PathBuf) -> PathBuf {
	let text = path.to_string_lossy();
	match text.strip_prefix(r"\\?\") {
		Some(short) if !short.starts_with("UNC") => PathBuf::from(short),
		_ => path,
	}
}

/// The policy's environment with what the command itself set on top: the
/// launch names the read directories through `SPRING_DATADIR`.
fn environment(command: &std::process::Command, policy: &Policy) -> Vec<(OsString, OsString)> {
	let mut env = policy.env.clone();
	for (key, value) in command.get_envs() {
		let Some(value) = value else {
			continue;
		};
		env.retain(|(held, _)| !held.eq_ignore_ascii_case(key));
		env.push((key.to_owned(), value.to_owned()));
	}
	env
}

impl AppContainer {
	fn start(
		&self,
		command: &std::process::Command,
		policy: &Policy,
		unseen: bool,
		cpus: Option<u64>,
	) -> Result<Confined, String> {
		let env = environment(command, policy);
		process::check_env(&env)?;
		let profile = if policy.profile.name() == PROFILE {
			self.sid.clone()
		} else {
			sid::Sid::profile(policy.profile.name())?
		};
		self.grants(&profile, policy)?;
		let sid = profile.as_psid();
		let cursor = sid::cursor()?;
		let ours = crate::Profile::ALL
			.iter()
			.map(|each| sid::Sid::derived(each.name()))
			.collect::<Result<Vec<_>, _>>()?;
		let our_sids: Vec<PSID> = ours.iter().map(sid::Sid::as_psid).collect();

		// Held here until the process is made: the capability list points
		// into these buffers.
		let mut held: Vec<Vec<u8>> = match policy.network {
			Network::None => Vec::new(),
			Network::Outbound => vec![sid::internet_client()?],
			Network::Private => vec![sid::internet_client()?, sid::private_network()?],
		};
		held.push(cursor.clone());
		let mut capabilities: Vec<SID_AND_ATTRIBUTES> = held
			.iter_mut()
			.map(|sid| SID_AND_ATTRIBUTES {
				Sid: PSID(sid.as_mut_ptr() as _),
				Attributes: SE_GROUP_ENABLED,
			})
			.collect();
		let args: Vec<&OsStr> = command.get_args().collect();
		let mut line = env::command_line(command.get_program(), &args);
		let block = env::environment_block(&env);

		winsta::confine(sid, PSID(cursor.as_ptr() as _), &our_sids)?;
		let desktop = unseen.then(|| desktop::Desktop::new(sid)).transpose()?;
		let started = process::create(
			sid,
			&mut capabilities,
			&mut line,
			&block,
			command.get_current_dir(),
			desktop.as_ref(),
		)?;
		let assigned = job::Job::new().and_then(|job| {
			if unseen {
				job.subordinate(cpus)?;
			}
			job.assign(started.process).map(|()| job)
		});
		let job = match assigned {
			Ok(job) => job,
			Err(err) => {
				started.abandon();
				return Err(err);
			}
		};
		started.resume();
		Ok(Confined::new(
			started.pid,
			Box::new(Guarded {
				process: Process(started.process),
				job,
				_desktop: desktop,
			}),
		))
	}
}

impl Confinement for AppContainer {
	fn spawn(&self, command: &std::process::Command, policy: &Policy) -> Result<Confined, String> {
		self.start(command, policy, false, None)
	}

	fn spawn_unseen(
		&self,
		command: &std::process::Command,
		policy: &Policy,
		cpus: Option<u64>,
	) -> Result<Confined, String> {
		self.start(command, policy, true, cpus)
	}

	fn unavailable(&self) -> Option<String> {
		None
	}
}

struct Process(HANDLE);

// A process handle is a kernel object; the pointer is an opaque id.
unsafe impl Send for Process {}
unsafe impl Sync for Process {}

impl Drop for Process {
	fn drop(&mut self) {
		unsafe {
			let _ = CloseHandle(self.0);
		}
	}
}

/// Holds the engine: its process handle and its job.
struct Guarded {
	process: Process,
	job: job::Job,
	/// Its own, for one nobody is to see; gone when it is.
	_desktop: Option<desktop::Desktop>,
}

impl Guard for Guarded {
	fn kill(&self) -> bool {
		self.job.terminate()
	}

	fn wait(&self) -> Option<i32> {
		unsafe {
			WaitForSingleObject(self.process.0, INFINITE);
			let mut code = 0u32;
			GetExitCodeProcess(self.process.0, &mut code)
				.ok()
				.map(|()| code as i32)
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::Root;

	/// The BAR launcher's dev mode links `games/BYAR-Chobby.sdd` to a checkout
	/// elsewhere; the engine walks into it, so the target is content too.
	/// The container's access check ignores a deny for its own SID, so no
	/// write grant may reach a read-only place at all, by inheritance or by
	/// renaming it away from the write directory.
	#[test]
	fn a_read_only_place_gets_no_write_grant() {
		let dir = tempfile::tempdir().unwrap();
		let write = dir.path().join("data");
		let (games, engine) = (write.join("games"), write.join("engine"));
		std::fs::create_dir_all(&games).unwrap();
		std::fs::create_dir_all(&engine).unwrap();
		std::fs::write(write.join("springsettings.sandbox.cfg"), "").unwrap();
		let policy = Policy {
			exe_dirs: Vec::new(),
			roots: Vec::new(),
			write: write.clone(),
			read_only: vec![engine.clone()],
			network: Network::None,
			env: Vec::new(),
			grants_file: dir.path().join("grants.json"),
			profile: crate::Profile::Mods,
		};
		let planned = plan(&policy);
		let of = |path: &Path| {
			planned
				.iter()
				.find(|(held, _, _)| held == path)
				.map(|(_, access, inherit)| (*access, *inherit))
		};
		assert_eq!(
			of(&write),
			Some((acl::MODIFY & !acl::DELETE_CHILD, acl::Inherit::Files))
		);
		assert_eq!(of(&games), Some((acl::MODIFY, acl::Inherit::Tree)));
		// Never the right to change who may do what: an entry the game
		// added for itself would reach `engine/` at the next grant.
		const WRITE_DAC: u32 = 0x0004_0000;
		const WRITE_OWNER: u32 = 0x0008_0000;
		assert!(
			planned
				.iter()
				.all(|(_, access, _)| access & (WRITE_DAC | WRITE_OWNER) == 0),
			"{planned:?}"
		);
		assert_eq!(
			of(&engine),
			Some((acl::READ | acl::EXECUTE, acl::Inherit::Tree))
		);
	}

	/// `path`'s own modified time, through a handle with the right to set it,
	/// which a directory opens only with backup semantics.
	fn set_modified(path: &Path, at: std::time::SystemTime) {
		use std::os::windows::fs::OpenOptionsExt;
		const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
		const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
		std::fs::OpenOptions::new()
			.access_mode(FILE_WRITE_ATTRIBUTES)
			.custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
			.open(path)
			.unwrap()
			.set_modified(at)
			.unwrap();
	}

	/// Whatever arrives in a folder -- created, moved or renamed in --
	/// changes that folder's own modified time, however deep it is; when
	/// nothing has, the last grant still reaches everything under it.
	#[test]
	fn a_tree_has_changed_when_anything_arrived_anywhere_in_it() {
		use std::time::{Duration, SystemTime};
		let dir = tempfile::tempdir().unwrap();
		let top = dir.path().join("pool");
		let deep = top.join("ab").join("cd");
		std::fs::create_dir_all(&deep).unwrap();
		std::fs::write(deep.join("old.gz"), "").unwrap();
		let hour_ago = SystemTime::now() - Duration::from_secs(3600);
		for held in [&top, &top.join("ab"), &deep] {
			set_modified(held, hour_ago);
		}
		let since = SystemTime::now() - Duration::from_secs(60);
		assert!(
			!changed_since(&top, acl::Inherit::Tree, since),
			"nothing arrived"
		);

		let outside = dir.path().join("new.gz");
		std::fs::write(&outside, "").unwrap();
		std::fs::rename(&outside, deep.join("new.gz")).unwrap();
		assert!(
			changed_since(&top, acl::Inherit::Tree, since),
			"moved in two levels down"
		);
		assert!(
			!changed_since(&top, acl::Inherit::Files, since),
			"deeper than the files a Files grant reaches"
		);
		assert!(
			!changed_since(&top, acl::Inherit::This, since),
			"the folder alone"
		);
		std::fs::write(top.join("direct.gz"), "").unwrap();
		assert!(
			changed_since(&top, acl::Inherit::Files, since),
			"one of its own files"
		);
	}

	/// Made inside a granted folder, a file takes the grant as it is made;
	/// moved in from elsewhere, it keeps what it came with. Mending hands the
	/// grant to what came in that way, a folder with all it holds, and finds
	/// nothing more to do after.
	#[test]
	fn what_was_moved_in_is_mended_and_nothing_else() {
		let container = sid::Sid::profile(PROFILE).unwrap();
		let sid = container.as_psid();
		let dir = tempfile::tempdir().unwrap();
		let pool = dir.path().join("pool");
		let ab = pool.join("ab");
		std::fs::create_dir_all(&ab).unwrap();
		std::fs::write(ab.join("old.gz"), "").unwrap();
		acl::grant(&pool, sid, acl::READ, acl::Inherit::Tree).unwrap();
		let since = std::time::SystemTime::now() - crate::grants::MARGIN;

		let elsewhere = dir.path().join("downloads");
		std::fs::create_dir_all(elsewhere.join("map.sdd")).unwrap();
		std::fs::write(elsewhere.join("moved.gz"), "").unwrap();
		std::fs::write(elsewhere.join("map.sdd").join("mapinfo.lua"), "").unwrap();
		std::fs::rename(elsewhere.join("moved.gz"), ab.join("moved.gz")).unwrap();
		std::fs::rename(elsewhere.join("map.sdd"), pool.join("map.sdd")).unwrap();
		std::fs::write(ab.join("made.gz"), "").unwrap();
		assert!(
			!acl::carries(&ab.join("moved.gz"), sid, acl::READ),
			"moved in without the grant"
		);
		assert!(
			acl::carries(&ab.join("made.gz"), sid, acl::READ),
			"made with it"
		);

		assert_eq!(mend(&pool, &container, acl::READ, since).unwrap(), 2);
		for held in [
			ab.join("moved.gz"),
			pool.join("map.sdd").join("mapinfo.lua"),
			ab.join("made.gz"),
			ab.join("old.gz"),
		] {
			assert!(acl::carries(&held, sid, acl::READ), "{held:?}");
		}
		assert_eq!(mend(&pool, &container, acl::READ, since).unwrap(), 0);
	}

	/// An engine from before Recoil's `std::filesystem` checks a data
	/// directory with the C runtime's `stat`, which searches the directory
	/// above it. Without that listable, BAR's 2025.06 engines find no write
	/// directory and crash before they log, and drop the views as missing.
	#[test]
	fn the_directory_above_each_data_directory_is_listable_and_no_more() {
		let dir = tempfile::tempdir().unwrap();
		let write = dir.path().join("home").join("data");
		let root = dir.path().join("views").join("0");
		let engine = dir.path().join("bar").join("engine").join("recoil");
		for made in [&write, &write.join("engine"), &root, &engine] {
			std::fs::create_dir_all(made).unwrap();
		}
		for read_only in [Vec::new(), vec![write.join("engine")]] {
			let planned = plan(&Policy {
				exe_dirs: vec![engine.clone()],
				roots: vec![Root {
					dir: root.clone(),
					subdirs: Vec::new(),
				}],
				write: write.clone(),
				read_only,
				network: Network::None,
				env: Vec::new(),
				grants_file: dir.path().join("grants.json"),
				profile: crate::Profile::Bar,
			});
			for above in [&write, &root, &engine].map(|held| held.parent().unwrap()) {
				assert!(
					planned.contains(&(above.to_path_buf(), acl::LIST, acl::Inherit::This)),
					"{above:?} in {planned:?}"
				);
			}
		}
	}

	#[test]
	fn a_linked_archive_directory_is_granted_at_its_target() {
		let dir = tempfile::tempdir().unwrap();
		let root = dir.path().join("data");
		let games = root.join("games");
		std::fs::create_dir_all(&games).unwrap();
		let elsewhere = dir.path().join("checkout").join("BYAR-Chobby");
		std::fs::create_dir_all(&elsewhere).unwrap();
		let link = games.join("BYAR-Chobby.sdd");
		let made = std::process::Command::new("cmd")
			.args(["/c", "mklink", "/J"])
			.arg(&link)
			.arg(&elsewhere)
			.output()
			.unwrap();
		assert!(
			made.status.success(),
			"{}",
			String::from_utf8_lossy(&made.stderr)
		);
		let policy = Policy {
			exe_dirs: Vec::new(),
			roots: vec![Root {
				dir: root.clone(),
				subdirs: vec![games.clone()],
			}],
			write: dir.path().join("mods"),
			read_only: Vec::new(),
			network: Network::None,
			env: Vec::new(),
			grants_file: dir.path().join("grants.json"),
			profile: crate::Profile::Mods,
		};
		let planned: Vec<PathBuf> = plan(&policy).into_iter().map(|(path, _, _)| path).collect();
		let target = std::fs::canonicalize(&elsewhere).unwrap();
		assert!(
			planned
				.iter()
				.any(|path| std::fs::canonicalize(path).ok() == Some(target.clone())),
			"{planned:?}"
		);
	}

	/// The launcher's dev-mode game is a directory of junctions, one per
	/// subdirectory, into a checkout: a link deep inside an archive directory
	/// is content the engine walks into just the same.
	#[test]
	fn a_link_deep_inside_an_archive_directory_is_granted_too() {
		let dir = tempfile::tempdir().unwrap();
		let root = dir.path().join("data");
		let archive = root.join("games").join("Game.sdd");
		std::fs::create_dir_all(&archive).unwrap();
		let checkout = dir.path().join("checkout").join("anims");
		std::fs::create_dir_all(&checkout).unwrap();
		let made = std::process::Command::new("cmd")
			.args(["/c", "mklink", "/J"])
			.arg(archive.join("anims"))
			.arg(&checkout)
			.output()
			.unwrap();
		assert!(
			made.status.success(),
			"{}",
			String::from_utf8_lossy(&made.stderr)
		);
		let policy = Policy {
			exe_dirs: Vec::new(),
			roots: vec![Root {
				dir: root.clone(),
				subdirs: vec![root.join("games")],
			}],
			write: dir.path().join("mods"),
			read_only: Vec::new(),
			network: Network::None,
			env: Vec::new(),
			grants_file: dir.path().join("grants.json"),
			profile: crate::Profile::Mods,
		};
		let planned: Vec<PathBuf> = plan(&policy).into_iter().map(|(path, _, _)| path).collect();
		let target = std::fs::canonicalize(&checkout).unwrap();
		assert!(
			planned
				.iter()
				.any(|path| std::fs::canonicalize(path).ok() == Some(target.clone())),
			"{planned:?}"
		);
	}

	fn junction(at: &Path, to: &Path) {
		let made = std::process::Command::new("cmd")
			.args(["/c", "mklink", "/J"])
			.arg(at)
			.arg(to)
			.output()
			.unwrap();
		assert!(
			made.status.success(),
			"{}",
			String::from_utf8_lossy(&made.stderr)
		);
	}

	/// The engine walks into a folder linked into the write directory's own
	/// `games/`, whole or a link per folder, and dies on one it cannot read.
	/// Followed only from a place the game cannot write: anywhere else it
	/// could have made the link itself.
	#[test]
	fn a_link_in_the_write_directory_is_followed_from_a_read_only_place_alone() {
		let dir = tempfile::tempdir().unwrap();
		let write = dir.path().join("data");
		let games = write.join("games");
		let by_folder = games.join("ByFolder.sdd");
		let writable = write.join("LuaUI");
		let to = |name: &str| dir.path().join(name);
		for made in [&by_folder, &writable] {
			std::fs::create_dir_all(made).unwrap();
		}
		for made in ["checkout", "anims", "private"] {
			std::fs::create_dir_all(to(made)).unwrap();
		}
		junction(&games.join("Whole.sdd"), &to("checkout"));
		junction(&by_folder.join("anims"), &to("anims"));
		junction(&writable.join("Planted"), &to("private"));

		let planned = plan(&Policy {
			exe_dirs: Vec::new(),
			roots: Vec::new(),
			write,
			read_only: vec![games, PathBuf::from("C:\\")],
			network: Network::None,
			env: Vec::new(),
			grants_file: dir.path().join("grants.json"),
			profile: crate::Profile::Bar,
		});
		let of = |path: &Path| {
			let path = plain(std::fs::canonicalize(path).unwrap());
			planned
				.iter()
				.find(|(held, _, _)| *held == path)
				.map(|(_, access, _)| *access)
		};
		assert_eq!(of(&to("checkout")), Some(acl::READ), "{planned:?}");
		assert_eq!(of(&to("anims")), Some(acl::READ), "{planned:?}");
		assert_eq!(of(&to("private")), None, "{planned:?}");
		assert!(
			!planned.iter().any(|(held, _, _)| held == Path::new("C:\\")),
			"a whole drive: {planned:?}"
		);
	}

	/// Links are followed in a content directory and one level into an
	/// archive directory, never further, and never to anything that holds
	/// the user's profile, a data root or a drive.
	#[test]
	fn link_following_is_bounded() {
		let dir = tempfile::tempdir().unwrap();
		let root = dir.path().join("data");
		let games = root.join("games");
		let archive = games.join("Game.sdd");
		std::fs::create_dir_all(&archive).unwrap();
		let checkout = dir.path().join("checkout");
		std::fs::create_dir_all(checkout.join("anims")).unwrap();
		std::fs::create_dir_all(checkout.join("deeper").join("more")).unwrap();
		// one level inside an archive: followed
		junction(&archive.join("anims"), &checkout.join("anims"));
		// a link inside a link target: not followed
		junction(
			&checkout.join("anims").join("more"),
			&checkout.join("deeper").join("more"),
		);
		// a link to a drive root: refused
		junction(&games.join("Drive.sdd"), Path::new("C:\\"));
		// a link to the profile: refused
		let profile = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap();
		junction(&games.join("Home.sdd"), &profile);
		let policy = Policy {
			exe_dirs: Vec::new(),
			roots: vec![Root {
				dir: root.clone(),
				subdirs: vec![games.clone()],
			}],
			write: dir.path().join("mods"),
			read_only: Vec::new(),
			network: Network::None,
			env: Vec::new(),
			grants_file: dir.path().join("grants.json"),
			profile: crate::Profile::Mods,
		};
		let planned: Vec<PathBuf> = plan(&policy)
			.into_iter()
			.filter_map(|(path, _, _)| std::fs::canonicalize(path).ok())
			.collect();
		let has = |p: &Path| planned.contains(&std::fs::canonicalize(p).unwrap());
		assert!(has(&checkout.join("anims")), "{planned:?}");
		assert!(
			!has(&checkout.join("deeper").join("more")),
			"a link in a target: {planned:?}"
		);
		assert!(!has(Path::new("C:\\")), "a drive root: {planned:?}");
		assert!(!has(&profile), "the profile: {planned:?}");
	}
}
