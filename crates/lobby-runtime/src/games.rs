//! Which game a launch runs: BAR, or another game, which is code from
//! someone else and runs in the sandbox like a set of mods.

use std::future::Future;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::Arc;

/// Whether a game name, as the engine will find it in these directories,
/// is BAR: `Some(true)` when BAR's rapid publishes the package the engine
/// would load, `Some(false)` when it does not, `None` when nobody can say.
/// Handed in by the app, which holds BAR's index.
pub type BarCheck = Arc<
	dyn Fn(String, content::DataDirs) -> Pin<Box<dyn Future<Output = Option<bool>> + Send>>
		+ Send
		+ Sync,
>;

/// Nobody to ask, until a check is handed in: every game is another game.
pub fn no_bar_check() -> BarCheck {
	Arc::new(|_, _| Box::pin(async { None }))
}

/// Which game a launch runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameIs {
	Bar,
	/// Any other game: its settings are kept under `key`, shown as `label`.
	Other {
		key: String,
		label: String,
	},
}

/// What another game's settings are kept under, and the name shown for
/// it: its `modinfo.lua` `name` without the version, so its settings
/// survive an update; the full name when the archive cannot say.
pub fn game_key(base_name: Option<String>, full_name: &str) -> (String, String) {
	let label = base_name.unwrap_or_else(|| full_name.to_owned());
	(label.to_lowercase(), label)
}

/// The `name` in the `modinfo.lua` of the game the engine finds by
/// `full_name`: read out of its rapid package or unpacked checkout, else out
/// of its archive under `games/`.
fn base_name(dirs: &content::DataDirs, full_name: &str) -> Option<String> {
	let library = content::Library::new(dirs.clone());
	if let Some(bytes) = library.game_file(full_name, "modinfo.lua") {
		return content::map_name::game_base_name_in(&String::from_utf8_lossy(&bytes));
	}
	content::map_name::game_base_name(&library.game_archive(full_name)?)
}

/// Where a lobby's game server is, as the sandbox's network sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Addr {
	Public,
	/// A private range: the local network, which a sandboxed game reaches
	/// only with the private-network permission.
	Private,
	/// This machine: a server the player runs, which a sandboxed game cannot
	/// reach at all.
	Loopback,
}

/// The class of `ip`; a host name is public, since it is resolved outside.
pub fn addr_of(ip: &str) -> Addr {
	match ip.trim().parse::<IpAddr>() {
		Ok(ip) if ip.is_loopback() => Addr::Loopback,
		Ok(IpAddr::V4(v4)) if v4.is_private() || v4.is_link_local() => Addr::Private,
		Ok(IpAddr::V6(v6)) if v6.is_unique_local() || v6.is_unicast_link_local() => Addr::Private,
		_ => Addr::Public,
	}
}

/// Whether a game is BAR, from BAR's index as fetched this run (`None`
/// when it could not be) and whether the copy of BAR's index on disk lists
/// it. The fetched index is kept for the run, so a version BAR published
/// since is known only on disk, where pr-downloader put it when it fetched
/// that version: either listing it makes it BAR. Unlisted by a fetched
/// index and not on disk, it is not; unknown and not on disk, nobody can say.
pub fn bar_from(fetched: Option<bool>, on_disk: bool) -> Option<bool> {
	if fetched == Some(true) || on_disk {
		return Some(true);
	}
	fetched
}

/// BAR only when the check says so; a game it cannot vouch for is another
/// game, so a check that fails keeps the game in the sandbox.
pub async fn game_is(check: &BarCheck, name: &str, dirs: &content::DataDirs) -> GameIs {
	if check(name.to_owned(), dirs.clone()).await == Some(true) {
		return GameIs::Bar;
	}
	let (key, label) = game_key(base_name(dirs, name), name);
	GameIs::Other { key, label }
}

#[cfg(test)]
mod tests {
	use super::*;

	fn answering(answer: Option<bool>) -> BarCheck {
		Arc::new(move |_, _| Box::pin(async move { answer }))
	}

	fn dirs() -> content::DataDirs {
		content::DataDirs::only(std::path::PathBuf::from("data"))
	}

	const NAME: &str = "Beyond All Reason test-31115-21dbf79";

	#[test]
	fn a_game_without_modinfo_keys_on_its_full_name() {
		assert_eq!(
			game_key(None, "MechCommander: Legacy test-3916-d2ca10c"),
			(
				"mechcommander: legacy test-3916-d2ca10c".to_owned(),
				"MechCommander: Legacy test-3916-d2ca10c".to_owned()
			)
		);
	}

	#[test]
	fn a_game_keys_on_its_name_without_the_version() {
		let modinfo = "local modinfo = {
	name = \"MechCommander: Legacy\",
	version = \"test-3916-d2ca10c\",
}
return modinfo
";
		assert_eq!(
			game_key(
				content::map_name::game_base_name_in(modinfo),
				"MechCommander: Legacy test-3916-d2ca10c"
			),
			(
				"mechcommander: legacy".to_owned(),
				"MechCommander: Legacy".to_owned()
			)
		);
	}

	#[test]
	fn addr_of_classifies() {
		assert_eq!(addr_of("192.168.1.4"), Addr::Private);
		assert_eq!(addr_of("10.0.0.1"), Addr::Private);
		assert_eq!(addr_of("172.20.0.9"), Addr::Private);
		assert_eq!(addr_of("169.254.3.3"), Addr::Private);
		assert_eq!(addr_of("fd00::1"), Addr::Private);
		assert_eq!(addr_of("fe80::1"), Addr::Private);
		assert_eq!(addr_of("127.0.0.1"), Addr::Loopback);
		assert_eq!(addr_of("::1"), Addr::Loopback);
		assert_eq!(addr_of("8.8.8.8"), Addr::Public);
		assert_eq!(addr_of("server.pve.bar"), Addr::Public);
	}

	#[test]
	fn a_version_the_index_in_memory_misses_is_bar_when_the_disk_lists_it() {
		// BAR's index is read once per run; a release after that is only
		// in the copy pr-downloader keeps on disk.
		assert_eq!(bar_from(Some(false), true), Some(true));
		assert_eq!(bar_from(Some(false), false), Some(false));
		assert_eq!(bar_from(Some(true), false), Some(true));
		assert_eq!(bar_from(None, true), Some(true));
		assert_eq!(bar_from(None, false), None);
	}

	#[tokio::test]
	async fn listed_is_bar() {
		assert_eq!(
			game_is(&answering(Some(true)), NAME, &dirs()).await,
			GameIs::Bar
		);
	}

	#[tokio::test]
	async fn unlisted_is_another_game() {
		assert!(matches!(
			game_is(&answering(Some(false)), NAME, &dirs()).await,
			GameIs::Other { .. }
		));
	}

	#[tokio::test]
	async fn unknown_is_another_game() {
		assert!(matches!(
			game_is(&answering(None), NAME, &dirs()).await,
			GameIs::Other { .. }
		));
		assert!(matches!(
			game_is(&no_bar_check(), NAME, &dirs()).await,
			GameIs::Other { .. }
		));
	}
}
