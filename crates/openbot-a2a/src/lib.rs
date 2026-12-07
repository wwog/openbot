//! A2A v1 边界：Agent Card、JSON-RPC、TaskStore 与 session/turn 映射。
//! wire 类型/错误码来自官方 `a2a-lf`；本 crate 只负责协议映射、messageId 幂等与状态投影。
//! 不执行模型/工具；内部一致性仍由 Supervisor/SessionActor/SessionLog 决定。

mod card;
mod edge;
mod routes;
mod service;
mod store;

#[cfg(test)]
mod test_support;

pub use a2a::agent_card::{AgentCapabilities, AgentCard, AgentInterface, AgentSkill};
pub use a2a::event::TaskStatusUpdateEvent;
pub use a2a::jsonrpc::{JsonRpcError, JsonRpcId, JsonRpcRequest, JsonRpcResponse};
pub use a2a::types::{
    Artifact, Message as A2aMessage, Part as A2aPart, Task as A2aTask, TaskState, TaskStatus,
};
pub use card::{BEARER_SCHEME, agent_card, with_bearer_auth};
pub use edge::{A2aEdgeConfig, RateLimitConfig};
pub use routes::{router, router_with_config};
pub use service::{A2aError, A2aService, GetTaskParams, PendingApproval, SendMessageParams};
pub use store::{
    FileTaskStore, MemoryTaskStore, SharedTaskStore, TaskRecord, TaskStore, TaskStoreError,
};

/// 流式响应 union；字段存在性由 SDK 决定。
pub type A2aStreamResult = a2a::event::StreamResponse;
