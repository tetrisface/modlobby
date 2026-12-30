//! Where an update's restart left the player, for the start it ends in.
//!
//! Restarting into a new version takes the app away from under somebody who
//! means to stay, so the start after it puts them back: on the page they were
//! at, and in the lobby. Only that restart writes this. A quit is somebody
//! leaving, and after a crash [`crate::rejoin`] makes its offer.
//!
//! One version writes the file and another reads it, and in between it lies on
//! disk where anything can change it. So `shape` says which layout it is in,
//! and a file in another one, too old, or not plain text is no record at all.
//!
//! A lobby's password is never in it: a lobby that has one is gone back to by
//! hand.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::login_guard::unix;

const FILE_NAME: &str = "resume.json";

/// The layout of [`Left`]. A change that another version would misread takes
/// the next number.
const SHAPE: u32 = 1;

/// How long a record is worth following. An installer is done in seconds; one
/// that asks for a password, or that a virus scanner holds up, takes minutes.
/// Later than this the player has moved on.
pub const FRESH_FOR: Duration = Duration::from_secs(10 * 60);

/// The same for a lobby on the local network. Shorter, because a host there
/// proves itself with no certificate and hands its guests files: going back to
/// one unasked is for the moment of the restart, while its address can hardly
/// have become another machine's.
pub const LAN_FRESH_FOR: Duration = Duration::from_secs(60);

/// Longer than any title, name or address the app itself would write.
const LONGEST: usize = 512;

/// Where the player was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Left {
	shape: u32,
	/// When, as a unix timestamp.
	at: u64,
	/// The page on screen, by its address inside the app.
	pub view: String,
	pub lobby: Option<LeftLobby>,
	/// The Wrapped generation that was under way, or was to go on by itself.
	pub generation: Option<Generation>,
}

/// The lobby the player was in, and what they were there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftLobby {
	pub server: String,
	/// Who they were on that server. Nobody else is taken back.
	pub account: String,
	pub id: u32,
	/// Whose lobby it is: a server that restarts gives the number to another.
	pub host: String,
	pub title: String,
	/// The ally team they sat on. A place in the join queue is a seat asked
	/// for, so it counts as one; `None` is watching.
	pub seat: Option<u8>,
	/// Whether a game was already under way there.
	pub game_running: bool,
	/// Its host as the local network knows it. `None` for a lobby on a server,
	/// and where the host was reached without being heard.
	pub lan: Option<LanHost>,
}

/// A host on the local network, by what it is known again by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanHost {
	/// The number it announces, drawn anew for every lobby opened.
	pub id: u32,
	/// Where it was reached, and the only address it is gone back to on.
	pub addr: SocketAddr,
}

/// What a Wrapped generation films: an account's battles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct Generation {
	pub account: u32,
	pub battles: Vec<FootageBattle>,
}

/// One of the film's battles, in the film's order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FootageBattle {
	pub game_id: String,
	/// Its file in BAR's archive, where pve.bar knows it.
	pub recording: Option<String>,
	pub won: bool,
}

impl Left {
	pub fn now(view: String, lobby: Option<LeftLobby>, now: SystemTime) -> Self {
		Self {
			shape: SHAPE,
			at: unix(now),
			view,
			lobby,
			generation: None,
		}
	}

	/// How much is left at `now` of the time it is followed for on the local
	/// network ([`LAN_FRESH_FOR`]); `None` once that is over.
	pub fn left_on_lan(&self, now: SystemTime) -> Option<Duration> {
		LAN_FRESH_FOR.checked_sub(Duration::from_secs(unix(now).checked_sub(self.at)?))
	}

	/// Whether a record read back is one to follow. The clock may have been
	/// set back in between, and then nothing says how old it is.
	fn holds(&self, now: SystemTime) -> bool {
		let age = unix(now).checked_sub(self.at);
		self.shape == SHAPE
			&& age.is_some_and(|age| age <= FRESH_FOR.as_secs())
			&& self.texts().all(plain)
	}

	fn texts(&self) -> impl Iterator<Item = &str> {
		let lobby = self
			.lobby
			.iter()
			.flat_map(|lobby| [&lobby.server, &lobby.account, &lobby.host, &lobby.title]);
		let battles = self.generation.iter().flat_map(|of| &of.battles);
		let filmed = battles.flat_map(|battle| battle.recording.iter().chain([&battle.game_id]));
		std::iter::once(&self.view)
			.chain(lobby)
			.chain(filmed)
			.map(String::as_str)
	}
}

fn plain(text: &str) -> bool {
	text.len() <= LONGEST && !text.contains(char::is_control)
}

#[derive(Debug, Clone)]
pub struct ResumeMemory {
	path: PathBuf,
}

impl ResumeMemory {
	pub fn new(config_dir: impl AsRef<Path>) -> Self {
		Self {
			path: config_dir.as_ref().join(FILE_NAME),
		}
	}

	/// Losable: a restart whose record cannot be written opens like any other
	/// start.
	pub fn keep(&self, left: &Left) {
		let text = serde_json::to_string_pretty(left).expect("plain data serialises");
		if let Err(err) = std::fs::write(&self.path, text) {
			tracing::warn!(%err, path = %self.path.display(), "could not keep where we were");
		}
	}

	/// The record, once: the file goes before anything is done with it, so a
	/// start that ends badly over it is followed by an ordinary one. A file
	/// that will not go would be followed at every start, so it is not
	/// followed at all.
	pub fn take(&self, now: SystemTime) -> Option<Left> {
		let text = std::fs::read_to_string(&self.path);
		if !self.forget() {
			return None;
		}
		let left: Left = serde_json::from_str(&text.ok()?)
			.inspect_err(|err| tracing::info!(%err, "where we were is unreadable; ignored"))
			.ok()?;
		left.holds(now).then_some(left)
	}

	/// Removes the record; whether none is left.
	pub fn forget(&self) -> bool {
		match std::fs::remove_file(&self.path) {
			Ok(()) => true,
			Err(err) if err.kind() == std::io::ErrorKind::NotFound => true,
			Err(err) => {
				tracing::warn!(%err, path = %self.path.display(), "could not forget where we were");
				false
			}
		}
	}
}

#[cfg(test)]
mod tests {
	use std::time::UNIX_EPOCH;

	use super::*;

	fn at(secs: u64) -> SystemTime {
		UNIX_EPOCH + Duration::from_secs(secs)
	}

	fn left() -> Left {
		let lobby = LeftLobby {
			server: "server.example.com".into(),
			account: "me".into(),
			id: 4231,
			host: "Host[EU1]".into(),
			title: "Glitters, 8v8".into(),
			seat: Some(1),
			game_running: false,
			lan: None,
		};
		let battle = FootageBattle {
			game_id: "ab12".into(),
			recording: Some("2026-12-27_glitters.sdfz".into()),
			won: true,
		};
		Left {
			generation: Some(Generation {
				account: 7,
				battles: vec![battle],
			}),
			..Left::now("/room".into(), Some(lobby), at(1_000))
		}
	}

	/// What `take` makes of the file, a minute on, with `change` made to it.
	fn read_back(change: impl FnOnce(&mut serde_json::Value)) -> Option<Left> {
		let dir = tempfile::tempdir().unwrap();
		let memory = ResumeMemory::new(dir.path());
		let mut written = serde_json::to_value(left()).unwrap();
		change(&mut written);
		std::fs::write(&memory.path, written.to_string()).unwrap();
		let read = memory.take(at(1_060));
		assert!(!memory.path.exists(), "read once, whatever it said");
		read
	}

	#[test]
	fn a_record_is_followed_once() {
		let dir = tempfile::tempdir().unwrap();
		let memory = ResumeMemory::new(dir.path());
		assert_eq!(memory.take(at(1_000)), None);

		memory.keep(&left());
		assert_eq!(memory.take(at(1_060)), Some(left()));
		assert_eq!(memory.take(at(1_060)), None);
	}

	#[test]
	fn an_old_record_is_not_followed_nor_one_from_the_future() {
		let dir = tempfile::tempdir().unwrap();
		let memory = ResumeMemory::new(dir.path());
		let last = 1_000 + FRESH_FOR.as_secs();
		for (now, followed) in [(999, false), (1_000, true), (last, true), (last + 1, false)] {
			memory.keep(&left());
			assert_eq!(memory.take(at(now)).is_some(), followed, "at {now}");
		}
	}

	#[test]
	fn another_layout_or_a_file_somebody_changed_is_no_record() {
		assert_eq!(read_back(|_| {}), Some(left()));
		// Something a later build of the same layout added.
		assert_eq!(read_back(|json| json["more"] = 1.into()), Some(left()));
		// Something an earlier one did not have.
		let without = Left {
			generation: None,
			..left()
		};
		let earlier = |json: &mut serde_json::Value| {
			json.as_object_mut().unwrap().remove("generation");
		};
		assert_eq!(read_back(earlier), Some(without));

		assert_eq!(read_back(|json| json["shape"] = 2.into()), None);
		assert_eq!(read_back(|json| json["view"] = 7.into()), None);
		assert_eq!(read_back(|json| json["lobby"]["id"] = (-1).into()), None);
		assert_eq!(
			read_back(|json| json["lobby"]["title"] = "two\nlines".into()),
			None
		);
		assert_eq!(
			read_back(|json| json["view"] = "/".repeat(LONGEST + 1).into()),
			None
		);
		assert_eq!(
			read_back(|json| json["generation"]["battles"][0]["recording"] = "a\u{1b}".into()),
			None
		);
		assert_eq!(read_back(|json| *json = "not a record".into()), None);
	}
}
