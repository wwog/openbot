//! Profile Bot 运行时：只读认知 turn、发现/记忆/委派工具、per-turn stop。
//! 每个 `(bot_id, thread_id)` 一个 actor；消息历史走 ConversationStore。
//! 不替换旧路由 BotActor；新 API 使用本模块，M10.5 后再收敛。

mod actor;
mod bus;
pub mod chain;
mod context;
mod messages;
pub mod tools;
mod worker;

pub use actor::{ProfileBotActor, ProfileBotInit};
pub use bus::{ProfileBotBus, ProfileBotEvent};
pub use chain::{BotIntent, ChainEnvelope, ChainLedger, ChainLimitError};
pub use messages::Stop as ProfileBotStop;
pub use messages::{
    Accepted, ActorConfig, Derived, DerivedBotTurn, Ingest, IngestReply, ParentStopped, Rejected,
    Stop, StopReply, WorkerDone,
};
pub use worker::{ProfileBotRuntime, run_turn};
