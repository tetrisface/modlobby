//! The real container on the machine running the tests.
#![cfg(windows)]

use std::path::PathBuf;

use sandbox::{Network, Policy};

/// One real container at a time: they share the profile and the window
/// station, and two at once fail to start.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tokio::test]
async fn the_real_container_holds_on_this_machine() {
	let _turn = ONE_AT_A_TIME.lock().await;
	let container: std::sync::Arc<dyn sandbox::Confinement> =
		std::sync::Arc::new(sandbox::windows::AppContainer::new().unwrap());
	let dir = tempfile::tempdir().unwrap();
	// Its own copy of the helper, so the grant covers one small directory
	// rather than the whole target tree.
	let bin = dir.path().join("bin");
	std::fs::create_dir(&bin).unwrap();
	let helper = bin.join("probe-helper.exe");
	std::fs::copy(env!("CARGO_BIN_EXE_probe-helper"), &helper).unwrap();
	let write = dir.path().join("mods");
	std::fs::create_dir(&write).unwrap();
	let policy = Policy {
		exe_dirs: vec![bin],
		roots: Vec::new(),
		write,
		read_only: Vec::new(),
		network: Network::None,
		env: sandbox::scrubbed_env(std::env::vars_os()),
		grants_file: dir.path().join("grants.json"),
		profile: sandbox::Profile::Mods,
	};
	let cache = dir.path().join("probe.json");

	sandbox::probe::ensure(&container, &policy, &helper, &cache, "test", "0.0.0")
		.await
		.unwrap();

	assert!(cache.exists(), "a verdict that holds is cached");
	let _ = PathBuf::new();
}

/// A place under the write directory kept read-only -- BAR's `engine/`,
/// whose engines and pr-downloader run outside the sandbox later -- is
/// refused to the real container, and the probe's verdict says so, while
/// the rest of the write directory stays writable.
#[tokio::test]
async fn the_real_container_cannot_write_a_read_only_place() {
	let _turn = ONE_AT_A_TIME.lock().await;
	let container: std::sync::Arc<dyn sandbox::Confinement> =
		std::sync::Arc::new(sandbox::windows::AppContainer::new().unwrap());
	let dir = tempfile::tempdir().unwrap();
	let bin = dir.path().join("bin");
	std::fs::create_dir(&bin).unwrap();
	let helper = bin.join("probe-helper.exe");
	std::fs::copy(env!("CARGO_BIN_EXE_probe-helper"), &helper).unwrap();
	let write = dir.path().join("data");
	let engine = write.join("engine");
	std::fs::create_dir_all(&engine).unwrap();
	std::fs::create_dir_all(write.join("games")).unwrap();
	let policy = Policy {
		exe_dirs: vec![bin],
		roots: Vec::new(),
		write,
		read_only: vec![engine.clone()],
		network: Network::None,
		env: sandbox::scrubbed_env(std::env::vars_os()),
		grants_file: dir.path().join("grants.json"),
		profile: sandbox::Profile::Bar,
	};
	let cache = dir.path().join("probe.json");

	sandbox::probe::ensure(&container, &policy, &helper, &cache, "test", "0.0.0")
		.await
		.unwrap();
	assert!(!engine.join("sandbox-probe.txt").exists());
}

/// While a game runs, the window station names its container only to deny
/// it things: an allow for any container keeps every new sandboxed Chromium
/// GPU process from starting, the lobby's own WebView2 among them, which
/// then opens blank. The cursor right reaches the container through a
/// capability instead, and the probe shows it still clips the cursor.
#[tokio::test]
async fn a_running_container_is_allowed_nothing_on_the_window_station_and_still_clips_the_cursor() {
	let _turn = ONE_AT_A_TIME.lock().await;
	let container: std::sync::Arc<dyn sandbox::Confinement> =
		std::sync::Arc::new(sandbox::windows::AppContainer::new().unwrap());
	let dir = tempfile::tempdir().unwrap();
	let bin = dir.path().join("bin");
	std::fs::create_dir(&bin).unwrap();
	let helper = bin.join("probe-helper.exe");
	std::fs::copy(env!("CARGO_BIN_EXE_probe-helper"), &helper).unwrap();
	let write = dir.path().join("data");
	std::fs::create_dir(&write).unwrap();
	let policy = Policy {
		exe_dirs: vec![bin],
		roots: Vec::new(),
		write: write.clone(),
		read_only: Vec::new(),
		network: Network::None,
		env: sandbox::scrubbed_env(std::env::vars_os()),
		grants_file: dir.path().join("grants.json"),
		profile: sandbox::Profile::Bar,
	};
	let cache = dir.path().join("probe.json");
	sandbox::probe::ensure(&container, &policy, &helper, &cache, "test", "0.0.0")
		.await
		.unwrap();
	let report = std::fs::read_to_string(write.join("probe-report.txt")).unwrap();
	assert!(
		report
			.lines()
			.any(|line| line.starts_with("cursor_clip\ttrue\t")),
		"{report}"
	);

	let before = containers_allowed_on_the_station();
	let mut command = std::process::Command::new("cmd");
	command.args(["/c", "exit", "0"]).current_dir(&write);
	let (spawner, held) = (std::sync::Arc::clone(&container), policy.clone());
	let confined = tokio::task::spawn_blocking(move || spawner.spawn(&command, &held))
		.await
		.unwrap()
		.unwrap();
	let during = containers_allowed_on_the_station();
	std::sync::Arc::new(confined).wait().await;
	let added: Vec<&String> = during.iter().filter(|ace| !before.contains(ace)).collect();
	assert!(added.is_empty(), "{added:?}");
}

/// The session window station's allow entries that name a container: a
/// package SID, `S-1-15-2-` and seven parts more, unlike the well-known
/// "all application packages" ones.
fn containers_allowed_on_the_station() -> Vec<String> {
	use windows::Win32::Foundation::{HANDLE, HLOCAL, LocalFree};
	use windows::Win32::Security::Authorization::{
		ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
		SE_WINDOW_OBJECT,
	};
	use windows::Win32::Security::{DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};
	use windows::Win32::System::StationsAndDesktops::GetProcessWindowStation;
	let sddl = unsafe {
		let station = HANDLE(GetProcessWindowStation().unwrap().0);
		let mut descriptor = PSECURITY_DESCRIPTOR::default();
		GetSecurityInfo(
			station,
			SE_WINDOW_OBJECT,
			DACL_SECURITY_INFORMATION,
			None,
			None,
			None,
			None,
			Some(&mut descriptor),
		)
		.ok()
		.unwrap();
		let mut text = windows::core::PWSTR::null();
		ConvertSecurityDescriptorToStringSecurityDescriptorW(
			descriptor,
			SDDL_REVISION_1,
			DACL_SECURITY_INFORMATION,
			&mut text,
			None,
		)
		.unwrap();
		let sddl = text.to_string().unwrap();
		LocalFree(Some(HLOCAL(text.0 as _)));
		LocalFree(Some(HLOCAL(descriptor.0)));
		sddl
	};
	sddl.split('(')
		.filter(|ace| ace.starts_with("A;"))
		.filter(|ace| {
			let sid = ace.trim_end_matches(')').rsplit(';').next().unwrap_or("");
			sid.starts_with("S-1-15-2-") && sid.split('-').count() == 11
		})
		.map(|ace| format!("({ace}"))
		.collect()
}

/// `path`'s own modified time, through a handle with the right to set it,
/// which a directory opens only with backup semantics.
fn set_modified(path: &std::path::Path, at: std::time::SystemTime) {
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

/// What `cmd /c type <file>` inside the real container exits with: 0 when
/// the file could be read.
async fn read_inside(
	container: &std::sync::Arc<dyn sandbox::Confinement>,
	policy: &Policy,
	file: &std::path::Path,
) -> Option<i32> {
	let mut command = std::process::Command::new("cmd");
	command
		.arg("/c")
		.arg("type")
		.arg(file)
		.current_dir(&policy.write);
	let container = std::sync::Arc::clone(container);
	let policy = policy.clone();
	let confined = tokio::task::spawn_blocking(move || container.spawn(&command, &policy))
		.await
		.unwrap()
		.unwrap();
	std::sync::Arc::new(confined).wait().await
}

/// A grant reaches the files that are there when it is made; one moved in
/// later from elsewhere on the drive keeps the permissions it came with.
/// The next start has to see that and grant again, or the game cannot
/// read what was just put in its content.
#[tokio::test]
async fn a_file_moved_into_granted_content_is_readable_at_the_next_start() {
	let _turn = ONE_AT_A_TIME.lock().await;
	let container: std::sync::Arc<dyn sandbox::Confinement> =
		std::sync::Arc::new(sandbox::windows::AppContainer::new().unwrap());
	let dir = tempfile::tempdir().unwrap();
	let content = dir.path().join("content");
	let deep = content.join("pool").join("ab");
	std::fs::create_dir_all(&deep).unwrap();
	std::fs::write(deep.join("there.txt"), "there").unwrap();
	let write = dir.path().join("write");
	std::fs::create_dir(&write).unwrap();
	// Content that was there well before the first start, as content is.
	let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
	for held in [&content, &content.join("pool"), &deep, &write] {
		set_modified(held, hour_ago);
	}
	let policy = Policy {
		exe_dirs: Vec::new(),
		roots: vec![sandbox::Root {
			dir: content.clone(),
			subdirs: Vec::new(),
		}],
		write,
		read_only: Vec::new(),
		network: Network::None,
		env: sandbox::scrubbed_env(std::env::vars_os()),
		grants_file: dir.path().join("grants.json"),
		profile: sandbox::Profile::Mods,
	};
	assert_eq!(
		read_inside(&container, &policy, &deep.join("there.txt")).await,
		Some(0)
	);
	// Nothing arrived: the next start grants nothing again, so the record
	// of when each grant was made stays as it was.
	let record = std::fs::read_to_string(&policy.grants_file).unwrap();
	assert_eq!(
		read_inside(&container, &policy, &deep.join("there.txt")).await,
		Some(0)
	);
	assert_eq!(
		std::fs::read_to_string(&policy.grants_file).unwrap(),
		record
	);

	let elsewhere = dir.path().join("downloads");
	std::fs::create_dir(&elsewhere).unwrap();
	std::fs::write(elsewhere.join("moved.txt"), "moved").unwrap();
	std::fs::rename(elsewhere.join("moved.txt"), deep.join("moved.txt")).unwrap();

	assert_eq!(
		read_inside(&container, &policy, &deep.join("moved.txt")).await,
		Some(0),
		"the file moved in is reachable at the next start"
	);
}

/// Where the write directory holds a read-only place, it is granted for its
/// files only, written to the folder alone with each file there handed the
/// grant after: a file that was there before the first start is reachable.
#[tokio::test]
async fn a_file_already_in_a_write_directory_granted_for_its_files_is_reachable() {
	let _turn = ONE_AT_A_TIME.lock().await;
	let container: std::sync::Arc<dyn sandbox::Confinement> =
		std::sync::Arc::new(sandbox::windows::AppContainer::new().unwrap());
	let dir = tempfile::tempdir().unwrap();
	let write = dir.path().join("data");
	let engine = write.join("engine");
	std::fs::create_dir_all(&engine).unwrap();
	std::fs::write(write.join("springsettings.cfg"), "already").unwrap();
	let policy = Policy {
		exe_dirs: Vec::new(),
		roots: Vec::new(),
		write: write.clone(),
		read_only: vec![engine],
		network: Network::None,
		env: sandbox::scrubbed_env(std::env::vars_os()),
		grants_file: dir.path().join("grants.json"),
		profile: sandbox::Profile::Bar,
	};
	assert_eq!(
		read_inside(&container, &policy, &write.join("springsettings.cfg")).await,
		Some(0)
	);
}

/// An engine that works for modlobby must not outlive it: letting go of it is
/// what a modlobby that ends does, however it ends.
#[tokio::test]
async fn an_unseen_process_runs_and_ends_with_whoever_started_it() {
	use sandbox::Confinement;
	let _turn = ONE_AT_A_TIME.lock().await;
	let container = sandbox::windows::AppContainer::new().unwrap();
	let dir = tempfile::tempdir().unwrap();
	let write = dir.path().join("write");
	std::fs::create_dir(&write).unwrap();
	let policy = Policy {
		exe_dirs: Vec::new(),
		roots: Vec::new(),
		write: write.clone(),
		read_only: Vec::new(),
		network: Network::None,
		env: sandbox::scrubbed_env(std::env::vars_os()),
		grants_file: dir.path().join("grants.json"),
		profile: sandbox::Profile::Mods,
	};
	// It counts for as long as it is let, and says how far it came.
	let mut counts = std::process::Command::new("cmd");
	counts
		.args(["/c", "for /l %i in (1,0,2) do @echo %i>>count.txt"])
		.current_dir(&write);
	let size = || std::fs::metadata(write.join("count.txt")).map_or(0, |file| file.len());
	let running = container.spawn_unseen(&counts, &policy, None).unwrap();
	std::thread::sleep(std::time::Duration::from_millis(700));
	assert!(size() > 0, "it runs");
	drop(running);
	std::thread::sleep(std::time::Duration::from_millis(300));
	let held = size();
	std::thread::sleep(std::time::Duration::from_millis(300));
	assert_eq!(size(), held, "it went with its owner");
}
