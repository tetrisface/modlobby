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
