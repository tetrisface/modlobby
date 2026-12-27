//! Authoritative client-side lobby state.
//!
//! [`Session::handle`] is a pure reducer: `(state, event) -> effects`. It does
//! no I/O, so it is tested by replaying captured server output and asserting
//! the commands it wants sent.

pub mod hosting;
pub mod party;
pub mod session;
pub mod spads;
pub mod state;
pub mod welcome;

pub use hosting::{Rtts, SpareRoom};
pub use party::{Parties, Party};
pub use session::{
	Effect, FriendAction, PartyAction, PartyError, SeatError, Session, UnknownFriendAction,
	UnknownPartyAction,
};
pub use spads::{Announcement, Proposal, VoteState};
pub use state::{
	Battle, Bot, GameRoster, GameSeat, GitPin, Intent, LobbyState, MUTATORS_SUPPORTED,
	MUTATORS_SUPPORTED_V2, Mutator, MyBattle, OptionChange, Phase, SeatOnItsWay, StartRect, User,
};
