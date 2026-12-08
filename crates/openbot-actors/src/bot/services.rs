//! Bot 控制面端口：目录、创建 session、派发。
//! Bot 不直接持有 Supervisor/SessionActor；实现由组合根注入。
//! 涉及既有 Session 的读取/派发都带 BotId，由实现侧校验 owner；调用方不得先读后信。
//! 错误只保留可展示信息，不包含密钥。

use async_trait::async_trait;
use openbot_core::{
    AgentRef, AgentSpec, ApprovalDecision, ApprovalId, BotId, CancelReason, SessionId,
    SessionOwner, SessionStatus,
};

use crate::session::{EnqueueTurn, SessionSnapshot};

/// Bot 视角的 session 摘要；避免依赖 Supervisor 内部类型。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BotSession {
    pub session_id: SessionId,
    pub agent: AgentRef,
    pub status: SessionStatus,
    pub cwd: std::path::PathBuf,
    pub created_at_ms: u64,
    pub owner: SessionOwner,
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

    /// 向 owner=bot 的 Session 派发；实现侧必须复核 owner，不能信任调用方先查过。
    async fn dispatch_owned(
        &self,
        bot_id: &BotId,
        session_id: &SessionId,
        turn: EnqueueTurn,
    ) -> Result<crate::session::Accepted, BotServiceError>;

    /// 停止派生 Session；默认 no-op 仅用于不涉及派生的测试实现。
    async fn cancel(
        &self,
        _session_id: &SessionId,
        _reason: CancelReason,
    ) -> Result<(), BotServiceError> {
        Ok(())
    }

    /// 读取 owner=bot 的 Session；Bot 的搜索/上下文/审批都只在这个集合里工作。
    async fn list_owned_sessions(&self, bot_id: &BotId)
    -> Result<Vec<BotSession>, BotServiceError>;

    /// 读取 Session 快照（含 pending approvals）。
    async fn query_session(
        &self,
        _session_id: &SessionId,
    ) -> Result<SessionSnapshot, BotServiceError> {
        Err(BotServiceError::Unavailable(
            "query_session is not supported".to_owned(),
        ))
    }

    /// 由 Bot 级中介解决 Session 审批；返回是否 first-wins 成功。
    async fn resolve_approval(
        &self,
        _session_id: &SessionId,
        _approval_id: ApprovalId,
        _decision: ApprovalDecision,
        _reason: Option<String>,
    ) -> Result<bool, BotServiceError> {
        Err(BotServiceError::Unavailable(
            "resolve_approval is not supported".to_owned(),
        ))
    }

    /// 读取 AgentSpec，用于构造 Bot 的 SessionTemplate 派生 Agent。
    async fn resolve_agent_spec(&self, _agent: &AgentRef) -> Result<AgentSpec, BotServiceError> {
        Err(BotServiceError::Unavailable(
            "resolve_agent_spec is not supported".to_owned(),
        ))
    }

    /// 注册/获取 SessionTemplate 派生 Agent；同内容幂等。
    async fn register_agent(&self, _spec: AgentSpec) -> Result<AgentRef, BotServiceError> {
        Err(BotServiceError::Unavailable(
            "register_agent is not supported".to_owned(),
        ))
    }
}
