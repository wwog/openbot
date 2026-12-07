//! Node 传输端口与 wire DTO：命令、心跳、事件批量。
//! 负责定义幂等 command_id 与 batch seq 契约；不实现网络。
//! kameo remote 实现见 remote.rs，本地契约测试使用 fake peer。

use async_trait::async_trait;
use openbot_core::{CommandId, EventEnvelope, NodeId, SessionId, SessionSpec};
use serde::{Deserialize, Serialize};

/// 远端节点连接状态；分区是 Unreachable，不是 Dead。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeConnectionState {
    Connecting,
    Ready,
    Unreachable,
    Draining,
    Stopped,
}

/// 发往远端节点的命令。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RemoteCommand {
    SpawnSession { spec: SessionSpec },
    StopSession { session_id: SessionId },
}

/// 命令信封；command_id 是幂等键。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteCommandEnvelope {
    pub command_id: CommandId,
    pub command: RemoteCommand,
}

/// 命令结果。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RemoteCommandResult {
    SessionCreated { session_id: SessionId },
    SessionStopped { session_id: SessionId },
    Ok,
}

/// 命令确认；重复 command_id 必须返回同一结果。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, kameo::Reply)]
pub struct RemoteCommandAck {
    pub command_id: CommandId,
    pub result: RemoteCommandResult,
}

/// 心跳确认；lease_until_ms 由远端给出。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartbeatAck {
    pub accepted: bool,
    pub lease_until_ms: u64,
}

/// durable 事件批次；from_seq/to_seq 用于断线回放与去重。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventBatch {
    pub subscription_id: u64,
    pub session_id: SessionId,
    pub from_seq: u64,
    pub to_seq: u64,
    pub events: Vec<EventEnvelope>,
    /// 批次内含终态；消费方必须先落 durable 再 ack。
    pub terminal: bool,
}

/// 批次确认；from_seq/to_seq 与请求一致。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventAck {
    pub subscription_id: u64,
    pub from_seq: u64,
    pub to_seq: u64,
}

/// Node 错误；Unreachable 触发分区状态，Rejected 是远端拒绝。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NodeError {
    #[error("node unreachable: {0}")]
    Unreachable(String),
    #[error("node rejected: {0}")]
    Rejected(String),
    #[error("node internal error: {0}")]
    Internal(String),
}

impl NodeError {
    #[must_use]
    pub fn is_unreachable(&self) -> bool {
        matches!(self, Self::Unreachable(_))
    }
}

/// 远端节点端口；生产用 kameo remote，测试用进程内 fake。
#[async_trait]
pub trait NodePeer: Send + Sync {
    async fn heartbeat(&self, node_id: &NodeId, at_ms: u64) -> Result<HeartbeatAck, NodeError>;
    async fn execute(&self, envelope: RemoteCommandEnvelope)
    -> Result<RemoteCommandAck, NodeError>;
    async fn deliver(&self, batch: EventBatch) -> Result<EventAck, NodeError>;
}

/// NodeActor 状态快照。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, kameo::Reply)]
pub struct NodeSnapshot {
    pub node_id: NodeId,
    pub state: NodeConnectionState,
    pub lease_until_ms: u64,
    pub cached_commands: usize,
    pub active_subscriptions: usize,
}

/// Subscribe 结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, kameo::Reply)]
pub struct SubscribeAck {
    pub subscription_id: u64,
}
