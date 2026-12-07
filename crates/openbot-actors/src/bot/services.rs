//! Bot 控制面端口：目录、创建 session、派发。
//! Bot 不直接持有 Supervisor/SessionActor；实现由组合根注入。
//! 错误只保留可展示信息，不包含密钥。

use async_trait::async_trait;
use openbot_core::{AgentRef, SessionId, SessionStatus};

use crate::session::EnqueueTurn;

/// Bot 视角的 session 摘要；避免依赖 Supervisor 内部类型。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BotSession {
    pub session_id: SessionId,
    pub agent: AgentRef,
    pub status: SessionStatus,
    pub cwd: std::path::PathBuf,
    pub created_at_ms: u64,
}

/// Bot 控制面错误。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BotServiceError {
    #[error("session not found: {0}")]
    NotFound(String),
    #[error("request rejected: {0}")]
    Rejected(String),
    #[error("service unavailable: {0}")]
    Unavailable(String),
}

/// Bot 执行分派所需的端口。
#[async_trait]
pub trait BotServices: Send + Sync {
    async fn list_sessions(&self) -> Result<Vec<BotSession>, BotServiceError>;
    async fn ensure_session(
        &self,
        spec: openbot_core::SessionSpec,
    ) -> Result<BotSession, BotServiceError>;
    async fn dispatch(
        &self,
        session_id: &SessionId,
        turn: EnqueueTurn,
    ) -> Result<crate::session::Accepted, BotServiceError>;
}
