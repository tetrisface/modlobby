//! Drives `lobby-core` against a live server and reports through a
//! [`UiTransport`](lobby_ui::UiTransport). The CLI and the Tauri app are both
//! thin callers of [`Client`].

pub mod client;
pub mod games;
pub mod idle;
mod json_file;
pub mod latency;
pub mod launch;
mod misses;
pub mod mods;
pub mod modsettings;
pub mod orphan;
pub mod platform;
pub mod player_files;
pub mod reconnect;
pub mod trust;
mod ways;

pub use client::{
	Ask, BarContent, Client, ClientError, Connector, END_GRACE, FromHost, GameAsk, GameSources,
	MapAsk, MapSearch, RapidRun, TheirAsk, TheirRapid, TrackCheck,
};
/// Re-exported so callers do not need `content` just to confine a runtime.
pub use content::DataDirs;
pub use latency::{IcmpEcho, Latency, Unmeasured};
/// Re-exported so callers do not need `lobby-core` just to name an action
/// or read a pin.
pub use lobby_core::{FriendAction, GitPin, PartyAction, UnknownFriendAction, UnknownPartyAction};
pub use platform::Hardware;
