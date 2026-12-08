//! Bot 控制面：每 conversation 一个 BotActor，结构化路由 + 持久绑定。
//! 不执行 Session 的模型/工具循环；派发只投递 EnqueueTurn。
//! 不拥有 Session transcript；recent messages 是 Bot 路由读模型。

mod actor;
pub mod bus;
pub mod context;
mod messages;
pub mod profile;
pub mod services;
mod worker;

pub use actor::{BotActor, BotInit, BotTurnDone};
pub use bus::{BotBus, BotEvent};
pub use messages::{BindSession, BotAccepted, BotActorConfig, BotRejected, Ingest, Unbind};
pub use profile::{
    Accepted as ProfileBotAccepted, ActorConfig as ProfileBotActorConfig,
    Ingest as ProfileBotIngest, ProfileBotActor, ProfileBotBus, ProfileBotEvent, ProfileBotInit,
    Stop as ProfileBotStop,
};
pub use services::{BotServiceError, BotServices, BotSession};
pub use worker::{BotRuntime, run_turn};
