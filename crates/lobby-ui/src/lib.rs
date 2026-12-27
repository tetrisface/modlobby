//! What a front end sees: one [`Snapshot`] when the lobby is ready, then
//! [`Delta`]s. Pure — no I/O, no Tauri — so the contract is testable and the
//! TypeScript side is generated from it (`ts-rs`, on `cargo test`).

pub mod batch;
pub mod mention;
pub mod model;
pub mod project;
pub mod transport;

pub use batch::Batcher;
pub use model::{
	AlertKind, BATTLE_ROOM, BattleStatusView, BattleView, BotView, ChannelSummaryView, ChannelView,
	ChatKind, ChatLine, CheckView, ContentCheckView, ContentView, Delta, DownloadStatus,
	EngineStatus, FoldKinds, FriendsView, GameRosterView, GameRunningView, GameSeatView,
	HostChoice, IntentView, KeyChange, LayoutView, ModSetView, MutatorView, MyBattleView,
	NoticeLevel, OptionChangeView, PartiesView, PartyView, PasteStatus, Phase, ProposalView,
	SERVER_ROOM, SKIRMISH_ROOM, ServerSnapshot, SettingChange, SkirmishView, Snapshot,
	StandingView, StartRectView, SyncView, TextChange, UiMessage, UserStatusView, UserView,
	VoteView, WhyView, WidgetChange, private_room,
};
pub use project::Projector;
pub use transport::{Collector, UiClosed, UiTransport};
