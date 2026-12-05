//! Which game a launch runs: BAR, or another game, which is code from
//! someone else and runs in the sandbox like a set of mods.

use std::future::Future;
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

/// BAR only when the check says so; a game it cannot vouch for is another
/// game, so a check that fails keeps the game in the sandbox.
pub async fn game_is(check: &BarCheck, name: &str, dirs: &content::DataDirs) -> GameIs {
	if check(name.to_owned(), dirs.clone()).await == Some(true) {
		return GameIs::Bar;
	}
	GameIs::Other {
		key: name.to_lowercase(),
		label: name.to_owned(),
	}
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
