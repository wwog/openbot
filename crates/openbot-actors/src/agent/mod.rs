//! Agent 定义与能力快照。
//! 负责版本注册、provider 解析、ResolvedAgent 缓存；不负责 session/turn。
//! AgentActor 只是能力宿主，不代理每次工具调用。

mod actor;
mod catalog;
mod mcp;

pub use actor::{AgentActor, AgentHealth, AgentHealthInfo, ResolveAgent, spawn_agent_actor};
pub use catalog::{
    AgentCatalog, AgentError, ProviderResolver, ResolvedAgent, StaticProviderResolver,
    resolve_turn_provider,
};
pub use mcp::McpConfig;
