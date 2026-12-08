//! Supervisor 的对外 DTO 与错误：session 摘要、placement 节点、错误分类。
//! 网关/服务只依赖这些类型；actor 状态机在 supervisor.rs。
//! 不包含存储/事件/调用逻辑。

use openbot_core::{
    AgentRef, BotId, ModelRef, NodeId, ProjectId, SessionId, SessionOwner, SessionStatus,
};
use openbot_store::{LogError, RecordError};

use crate::agent::AgentError;
use openbot_core::BotSpecError;

/// 对外 session 摘要。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SessionInfo {
    pub session_id: SessionId,
    pub agent: AgentRef,
    pub status: SessionStatus,
    /// 会话级模型；None 表示旧会话，启动 turn 时回落到 Agent 默认。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelRef>,
    pub cwd: std::path::PathBuf,
    pub created_at_ms: u64,
    /// 用户可读会话名。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// 所属项目；None 表示自由会话。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<ProjectId>,
    /// 归属；旧数据默认 User。
    #[serde(default)]
    pub owner: SessionOwner,
    /// 远端 placement 的目标节点；本地 session 为 None。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
}

/// Supervisor 错误；网关映射 404/409/500。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SupervisorError {
    #[error(transparent)]
    Agent(#[from] AgentError),
    #[error("session record error: {0}")]
    Record(String),
    #[error("session log error: {0}")]
    Log(String),
    #[error("supervisor is draining")]
    Draining,
    #[error("session {0} not found")]
    SessionNotFound(SessionId),
    #[error("invalid bot spec: {0}")]
    Bot(BotSpecError),
    #[error("bot {0} is not registered")]
    BotNotRegistered(BotId),
    #[error("node {0} is not registered for placement")]
    NodeNotConfigured(NodeId),
    #[error("remote node error: {0}")]
    Node(String),
    #[error("internal supervisor error: {0}")]
    Internal(String),
}

impl From<RecordError> for SupervisorError {
    fn from(error: RecordError) -> Self {
        Self::Record(error.to_string())
    }
}

impl From<LogError> for SupervisorError {
    fn from(error: LogError) -> Self {
        Self::Log(error.to_string())
    }
}
