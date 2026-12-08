//! Session 对外命令与快照 DTO。
//! 网关只依赖这些类型，不接触 actor 内部状态。
//! 内部 worker 回报类型在 worker.rs，不对外暴露。

use openbot_core::{
    AgentRef, ApprovalDecision, ApprovalId, CancelReason, ClientMsgId, ModelRef, RiskLevel,
    SessionId, SessionStatus, TraceId, TurnId, TurnState, TurnUsage,
};
use openbot_model::ContentPart;
use serde::{Deserialize, Serialize};

use super::approvals::ApprovalInfo;

/// 入队模式；M1 支持 Queue/Interrupt，Steer 后置。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnqueueMode {
    #[default]
    Queue,
    Interrupt,
}

/// 一条用户输入；`client_msg_id` 由网关生成用于对账。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EnqueueTurn {
    pub input: Vec<ContentPart>,
    pub client_msg_id: ClientMsgId,
    pub trace_id: TraceId,
    #[serde(default)]
    pub mode: EnqueueMode,
    /// 单 turn 模型覆盖；None 表示启动时按会话/Agent 默认解析。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelRef>,
}

impl EnqueueTurn {
    #[must_use]
    pub fn text(text: impl Into<String>, client_msg_id: ClientMsgId) -> Self {
        Self {
            input: vec![ContentPart::Text(text.into())],
            client_msg_id,
            trace_id: TraceId::generate(),
            mode: EnqueueMode::Queue,
            model: None,
        }
    }
}

/// 入队成功；Accepted 只表示入队，durable 由 Committed 确认。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Accepted {
    pub turn_id: TurnId,
    pub client_msg_id: ClientMsgId,
    pub queue_position: usize,
}

/// 入队拒绝；网关映射 429/409。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum EnqueueRejected {
    #[error("send queue is full (limit {limit})")]
    QueueFull { limit: usize },
    #[error("session is not accepting input: {status:?}")]
    NotAccepting { status: SessionStatus },
    #[error("input is empty")]
    EmptyInput,
    #[error("model {0} is not available")]
    ModelUnavailable(String),
    #[error("session writer is closed")]
    WriterClosed,
}

/// drain 请求：拒绝新输入、清空队列、active 到期取消、flush 后置 drained。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrainRequest {
    pub deadline_ms: u64,
}

/// 查询请求。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryRequest;

/// 归档请求。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveRequest;

/// 归档结果；重复归档是幂等的。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, kameo::Reply)]
pub struct ArchiveAck {
    pub archived: bool,
}

/// 取消请求；`turn_id` 为空表示取消当前 active turn。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CancelRequest {
    pub turn_id: Option<TurnId>,
    #[serde(default)]
    pub reason: Option<CancelReason>,
}

impl Default for CancelRequest {
    fn default() -> Self {
        Self {
            turn_id: None,
            reason: Some(CancelReason::User),
        }
    }
}

/// 取消结果；未找到 active turn 时 cancelled_turn 为 None（幂等）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, kameo::Reply)]
pub struct CancelAck {
    pub cancelled_turn: Option<TurnId>,
}

/// Enqueue 的 Reply 包装：保留 QueueFull/NotAccepting 等可回滚原因。
#[derive(Clone, Debug, kameo::Reply)]
pub struct EnqueueReply {
    pub result: Result<Accepted, EnqueueRejected>,
}

/// Resolve 的 Reply 包装：保留 CommandError 供网关映射。
#[derive(Clone, Debug, kameo::Reply)]
pub struct ResolveReply {
    pub result: Result<ResolveAck, SessionCommandError>,
}

/// 设置会话级模型；只影响之后启动的 turn。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetSessionModel {
    pub model: ModelRef,
}

/// 设置结果；未知模型返回错误，不写事件。
#[derive(Clone, Debug, kameo::Reply)]
pub struct SetSessionModelReply {
    pub result: Result<ModelRef, SessionCommandError>,
}

/// 审批决定请求。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolveRequest {
    pub approval_id: ApprovalId,
    pub decision: ApprovalDecision,
    #[serde(default)]
    pub reason: Option<String>,
}

/// 迟到/重复审批是 no-op；resolved=false 表示已处理过或已过期。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolveAck {
    pub resolved: bool,
}

/// active turn 摘要。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnInfo {
    pub turn_id: TurnId,
    pub state: TurnState,
    pub epoch: u64,
    pub usage: TurnUsage,
}

/// session 查询快照；只读。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, kameo::Reply)]
pub struct SessionSnapshot {
    pub session_id: SessionId,
    pub status: SessionStatus,
    pub agent: AgentRef,
    /// 当前会话级模型；None 表示跟随 Agent 默认。
    pub model: Option<ModelRef>,
    pub queue_len: usize,
    pub active_turn: Option<TurnInfo>,
    pub pending_approvals: Vec<ApprovalInfo>,
    pub last_seq: u64,
    /// drain flush 已完成；Supervisor drain 以此判断可退出。
    pub drained: bool,
}

/// worker 发起审批；actor 立即返回 id + 待决 receiver。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub turn_id: TurnId,
    pub epoch: u64,
    pub call_id: String,
    pub tool_name: String,
    pub summary: String,
    pub risk: RiskLevel,
}

/// 审批等待句柄；receiver 在 resolve/timeout/取消时结束。
pub struct ApprovalWait {
    pub approval_id: ApprovalId,
    pub decision: tokio::sync::oneshot::Receiver<super::approvals::ApprovalOutcome>,
}

/// Session 命令错误；网关映射 404/409/500。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SessionCommandError {
    #[error("session is not active")]
    NotActive,
    #[error("unknown active turn")]
    UnknownTurn,
    #[error("internal session error: {0}")]
    Internal(String),
}
