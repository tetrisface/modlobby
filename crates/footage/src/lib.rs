//! Combat footage: a battle's recording played again by the engine that
//! played it, once to find the moments worth filming and once to film them.
//!
//! The engine runs in modlobby's sandbox, where nobody sees it, and gives way
//! to a match: see [`studio`]. What it leaves is kept by [`shelf`].

pub mod reel;
pub mod shelf;
pub mod shots;
pub mod studio;
