//! A2A v1 边界：Agent Card、JSON-RPC、TaskStore 与 session/turn 映射。
//! 负责协议映射、messageId 幂等、任务状态投影；不执行模型/工具。
//! 内部一致性仍由 Supervisor/SessionActor/SessionLog 决定。

mod card;
mod edge;
mod jsonrpc;
mod routes;
mod service;
mod store;
mod task;
mod util;

#[cfg(test)]
mod test_support;

pub use card::{AgentCapabilities, AgentCard, AgentInterface, AgentSkill, BEARER_SCHEME};
pub use edge::{A2aEdgeConfig, RateLimitConfig};
pub use jsonrpc::{JsonRpcError, JsonRpcRequest, JsonRpcResponse, codes};
pub use routes::{router, router_with_config};
pub use service::{A2aError, A2aService, GetTaskParams, SendMessageParams};
pub use store::{
    FileTaskStore, MemoryTaskStore, SharedTaskStore, TaskRecord, TaskStore, TaskStoreError,
};
pub use task::{
    A2aMessage, A2aPart, A2aStreamResult, A2aTask, Artifact, PendingApproval, TaskState,
    TaskStatus, TaskStatusUpdateEvent,
};
