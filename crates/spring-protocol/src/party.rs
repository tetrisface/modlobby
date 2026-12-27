//! Parties: people teiserver's balance keeps on one team.
//!
//! teiserver's own (`spring_party_in.ex`), so no other server takes these.
//! Each is answered `OK cmd=<command>` or `NO cmd=<command>\tmsg=<why>`, and
//! what changed is then told to everyone in the party, and everyone asked
//! into it, as an `s.party.*` line.

use crate::policy::{Area, Envelope};

/// What the answer to each of these names. A start and a yes are on their
/// way until theirs comes; a leave is told by its answer alone, since the
/// leaver is off the party's topic before the party hears of it.
pub const CREATE: &str = "c.party.create_new_party";
pub const ACCEPT: &str = "c.party.accept_invite_to_party";
pub const LEAVE: &str = "c.party.leave_current_party";

fn command(line: String) -> Envelope {
	Envelope::queue(Area::Other, line)
}

/// Starts a party of one. Refused while we are in one.
pub fn create() -> Envelope {
	command(CREATE.into())
}

/// Asks someone into our party. Any member may; they have to be online.
pub fn invite(user: &str) -> Envelope {
	command(format!("c.party.invite_to_party {user}"))
}

/// Takes back an invitation into our party, ours or another member's.
pub fn cancel_invite(user: &str) -> Envelope {
	command(format!("c.party.cancel_invite_to_party {user}"))
}

pub fn accept(party: &str) -> Envelope {
	command(format!("{ACCEPT} {party}"))
}

pub fn decline(party: &str) -> Envelope {
	command(format!("c.party.decline_invite_to_party {party}"))
}

pub fn leave() -> Envelope {
	command(LEAVE.into())
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn every_command_is_the_line_teiserver_takes() {
		assert_eq!(create().line, "c.party.create_new_party");
		assert_eq!(invite("alice").line, "c.party.invite_to_party alice");
		assert_eq!(
			cancel_invite("alice").line,
			"c.party.cancel_invite_to_party alice"
		);
		assert_eq!(
			accept("01JG3ZK8Q0").line,
			"c.party.accept_invite_to_party 01JG3ZK8Q0"
		);
		assert_eq!(
			decline("01JG3ZK8Q0").line,
			"c.party.decline_invite_to_party 01JG3ZK8Q0"
		);
		assert_eq!(leave().line, LEAVE);
	}
}
