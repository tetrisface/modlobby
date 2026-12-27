//! Parties, as far as this session is told of them.
//!
//! A party is heard by its members and by everyone asked into it
//! (`spring_party_in.ex` subscribes both to its topic), so what is known here
//! is our own party and each one that asked us in. Nobody else's is visible.
//! The lines may repeat (Chobby's `parties.lua` says so of the live server),
//! so every change here is safe to take twice.

use std::collections::BTreeMap;

use spring_protocol::PartyChange;

/// The people teiserver's balance keeps on one team, and who is asked in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Party {
	/// In the order the server named them.
	pub members: Vec<String>,
	/// Asked in, and yet to answer.
	pub invited: Vec<String>,
}

/// Our own party and each one that asked us in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parties {
	/// The id of the one we are in.
	pub mine: Option<String>,
	/// By id: a ULID, so in the order the parties were made.
	pub known: BTreeMap<String, Party>,
}

impl Parties {
	/// Takes one `s.party.*` line. Answers whether anything changed.
	pub fn apply(&mut self, me: &str, change: PartyChange, id: &str, name: &str) -> bool {
		let ours = name == me;
		let mine = self.mine.as_deref() == Some(id);
		match change {
			// Asked in. Who is in it, and who else is asked, is on the lines
			// that follow.
			PartyChange::Invited if ours => {
				if self.known.contains_key(id) {
					return false;
				}
				let asked = Party {
					members: Vec::new(),
					invited: vec![me.to_owned()],
				};
				self.known.insert(id.to_owned(), asked);
				true
			}
			PartyChange::Invited => self.known.get_mut(id).is_some_and(|party| {
				!party.members.iter().any(|held| held == name) && add(&mut party.invited, name)
			}),
			PartyChange::Joined => {
				// One party at a time: whoever moved us, the last one is behind us.
				let moved = ours && !mine;
				if moved && let Some(last) = self.mine.replace(id.to_owned()) {
					self.known.remove(&last);
				}
				if ours {
					self.known.entry(id.to_owned()).or_default();
				}
				let Some(party) = self.known.get_mut(id) else {
					return false;
				};
				let answered = remove(&mut party.invited, name);
				add(&mut party.members, name) || answered || moved
			}
			// Our own invitation gone, declined or taken back: the party is
			// none of ours any more.
			PartyChange::InviteCancelled if ours && !mine => self.known.remove(id).is_some(),
			PartyChange::InviteCancelled => self
				.known
				.get_mut(id)
				.is_some_and(|party| remove(&mut party.invited, name)),
			PartyChange::Left if ours => {
				let known = self.known.remove(id).is_some();
				if mine {
					self.mine = None;
				}
				known || mine
			}
			PartyChange::Left => {
				let Some(party) = self.known.get_mut(id) else {
					return false;
				};
				let gone = remove(&mut party.members, name);
				// Nobody left in a party that asked us in: it is over.
				if gone && party.members.is_empty() {
					self.known.remove(id);
				}
				gone
			}
		}
	}

	/// Our own leaving, which only the answer to it tells: the leaver is off
	/// the party's topic before the party hears of it.
	pub fn left(&mut self) -> bool {
		let Some(id) = self.mine.take() else {
			return false;
		};
		self.known.remove(&id);
		true
	}

	/// Someone logged off, and an invitation cannot follow them: it is told
	/// only to the session that was asked. Dropped from the picture, as
	/// Chobby drops it (`lobby.lua` `_OnRemoveUser`); the server keeps it.
	pub fn logged_off(&mut self, name: &str) -> bool {
		self.known.values_mut().fold(false, |changed, party| {
			remove(&mut party.invited, name) || changed
		})
	}

	/// Whether the party `id` is asking us in: known here, and not ours.
	pub fn asks(&self, id: &str) -> bool {
		self.known.contains_key(id) && self.mine.as_deref() != Some(id)
	}
}

/// Adds `name` unless it is there. Answers whether it was added.
fn add(names: &mut Vec<String>, name: &str) -> bool {
	let new = !names.iter().any(|held| held == name);
	if new {
		names.push(name.to_owned());
	}
	new
}

/// Answers whether `name` was there to remove.
fn remove(names: &mut Vec<String>, name: &str) -> bool {
	let before = names.len();
	names.retain(|held| held != name);
	names.len() < before
}

#[cfg(test)]
mod tests {
	use PartyChange::{InviteCancelled, Invited, Joined, Left};

	use super::*;

	const P: &str = "01JG3ZK8Q0";

	/// Takes `lines` in turn as the session `me` would.
	fn told(parties: &mut Parties, lines: &[(PartyChange, &str, &str)]) -> Vec<bool> {
		lines
			.iter()
			.map(|(change, id, name)| parties.apply("me", *change, id, name))
			.collect()
	}

	fn party(members: &[&str], invited: &[&str]) -> Party {
		let owned = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
		Party {
			members: owned(members),
			invited: owned(invited),
		}
	}

	/// In a party of our own making, alone.
	fn hosting() -> Parties {
		let mut parties = Parties::default();
		told(&mut parties, &[(Joined, P, "me")]);
		parties
	}

	#[test]
	fn an_invitation_is_filled_in_by_the_lines_after_it() {
		let mut parties = Parties::default();
		// What `handle_event(:party_invite)` sends the one asked.
		told(
			&mut parties,
			&[
				(Invited, P, "me"),
				(Joined, P, "alice"),
				(Invited, P, "bob"),
			],
		);
		assert_eq!(parties.mine, None);
		assert_eq!(parties.known[P], party(&["alice"], &["me", "bob"]));
	}

	#[test]
	fn a_repeated_line_changes_nothing() {
		let mut parties = Parties::default();
		let lines = [
			(Invited, P, "me"),
			(Joined, P, "alice"),
			(Joined, P, "me"),
			(Invited, P, "bob"),
		];
		assert_eq!(told(&mut parties, &lines), vec![true; 4]);
		let once = parties.clone();
		assert_eq!(told(&mut parties, &lines), vec![false; 4]);
		assert_eq!(parties, once);
		assert_eq!(parties.known[P], party(&["alice", "me"], &["bob"]));
	}

	#[test]
	fn accepting_moves_us_from_asked_to_member() {
		let mut parties = Parties::default();
		told(
			&mut parties,
			&[(Invited, P, "me"), (Joined, P, "alice"), (Joined, P, "me")],
		);
		assert_eq!(parties.mine.as_deref(), Some(P));
		assert_eq!(parties.known[P], party(&["alice", "me"], &[]));
	}

	#[test]
	fn our_invitation_going_forgets_the_party() {
		let mut parties = Parties::default();
		told(&mut parties, &[(Invited, P, "me"), (Joined, P, "alice")]);
		assert_eq!(told(&mut parties, &[(InviteCancelled, P, "me")]), [true]);
		assert!(parties.known.is_empty());
	}

	#[test]
	fn the_last_member_leaving_ends_a_party_that_asked_us_in() {
		let mut parties = Parties::default();
		told(&mut parties, &[(Invited, P, "me"), (Joined, P, "alice")]);
		assert_eq!(told(&mut parties, &[(Left, P, "alice")]), [true]);
		assert!(parties.known.is_empty());
	}

	#[test]
	fn a_member_leaving_ours_keeps_it() {
		let mut parties = hosting();
		told(&mut parties, &[(Joined, P, "alice"), (Left, P, "alice")]);
		assert_eq!(parties.mine.as_deref(), Some(P));
		assert_eq!(parties.known[P], party(&["me"], &[]));
	}

	#[test]
	fn joining_another_party_leaves_the_last_one_behind() {
		// A moderator's `$modparty`, or a party made on the website: the
		// server moves us without our asking.
		let mut parties = hosting();
		told(&mut parties, &[(Joined, "01JG3ZK9ZZ", "me")]);
		assert_eq!(parties.mine.as_deref(), Some("01JG3ZK9ZZ"));
		assert_eq!(parties.known.len(), 1);
	}

	#[test]
	fn an_invitee_who_logs_off_is_dropped() {
		let mut parties = hosting();
		told(&mut parties, &[(Invited, P, "alice")]);
		assert!(parties.logged_off("alice"));
		assert_eq!(parties.known[P], party(&["me"], &[]));
		assert!(!parties.logged_off("bob"), "nobody we had asked");
	}

	#[test]
	fn only_a_party_asking_us_in_can_be_said_yes_to() {
		let mut parties = hosting();
		told(
			&mut parties,
			&[(Invited, "01JG3ZK9ZZ", "me"), (Joined, "01JG3ZK9ZZ", "bob")],
		);
		assert!(parties.asks("01JG3ZK9ZZ"));
		assert!(!parties.asks(P), "the one we are in");
		told(&mut parties, &[(InviteCancelled, "01JG3ZK9ZZ", "me")]);
		assert!(!parties.asks("01JG3ZK9ZZ"), "taken back");
	}

	#[test]
	fn leaving_ends_it_whichever_way_the_server_says_so() {
		// By the answer to our leaving, which is all the leaver usually hears.
		let mut parties = hosting();
		assert!(parties.left());
		assert_eq!(parties, Parties::default());
		assert!(!parties.left(), "in none");
		// By a line that names us: a party left on the website is told so.
		let mut parties = hosting();
		assert_eq!(told(&mut parties, &[(Left, P, "me")]), [true]);
		assert_eq!(parties, Parties::default());
	}
}
