//! 会话事件：durable 事件带单调 seq，ephemeral 事件只用于实时 UI。
//! Envelope 的 kind 必须与 payload 一致；replay 时用 validate 拒绝漂移。
//! 不负责分配 seq、落盘或广播；这些分别是 writer/store/bus 的职责。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use openbot_model::{ContentPart, ModelResponse, StopReason};

use crate::approval::{ApprovalDecision, RiskLevel};
use crate::ids::{AgentId, ApprovalId, ClientMsgId, SessionId, TraceId, TurnId};
use crate::outcome::{CancelReason, IncompleteReason, TurnError, TurnUsage};
use crate::turn::TurnState;

/// 事件 schema 版本；只做加法，破坏性变更必须升版本。
/// v3 增加 `SessionModelChanged` 与 `TurnStarted.provider`（可选字段）；
/// v1/v2 日志在读取时按 identity upcast 到 v3。
pub const EVENT_SCHEMA_VERSION: u16 = 3;

/// replay 仍接受的最老 schema；低于它必须拒绝，不能猜测。
pub const MIN_SUPPORTED_EVENT_SCHEMA_VERSION: u16 = 1;

/// 事件类型；与 payload 的 `event` tag 一一对应。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    SessionCreated,
    AgentBound,
    SessionRecovered,
    SessionModelChanged,
    SessionArchived,
    UserInput,
    TurnQueued,
    TurnStarted,
    ModelRequested,
    ContextAssembled,
    AssistantStep,
    ToolCallRequested,
    ApprovalRequested,
    ApprovalResolved,
    ToolResult,
    ToolPanicked,
    TurnCompleted,
    TurnIncomplete,
    TurnCancelled,
    TurnInterrupted,
    TurnFailed,
    CompactionCompleted,
    Diagnostic,
}

/// Durable 事件 payload；顺序与调用方看到的一致。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", content = "data", rename_all = "snake_case")]
pub enum EventPayload {
    SessionCreated {
        agent_id: AgentId,
        agent_version: u32,
        cwd: PathBuf,
    },
    AgentBound {
        agent_id: AgentId,
        agent_version: u32,
        content_hash: String,
    },
    SessionRecovered {
        last_seq: u64,
        interrupted_turns: Vec<TurnId>,
    },
    /// 会话级模型切换；只影响之后启动的 turn，活动 turn 继续用已解析的 provider。
    SessionModelChanged {
        model: crate::spec::ModelRef,
    },
    SessionArchived,
    UserInput {
        client_msg_id: ClientMsgId,
        parts: Vec<ContentPart>,
    },
    TurnQueued {
        kind: crate::turn::TurnKind,
    },
    TurnStarted {
        epoch: u64,
        agent_version: u32,
        model: String,
        /// 解析后的 provider id；v2 事件没有该字段，读取时为 None。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        provider: Option<String>,
    },
    ModelRequested {
        step: u32,
        item_count: u32,
        tool_count: u32,
    },
    ContextAssembled {
        token_count: u64,
        prompt_hash: String,
        item_count: u32,
    },
    AssistantStep {
        step: u32,
        response: Box<ModelResponse>,
    },
    ToolCallRequested {
        call_id: String,
        name: String,
        arguments: String,
        risk: RiskLevel,
        requires_approval: bool,
    },
    ApprovalRequested {
        approval_id: ApprovalId,
        call_id: String,
        tool_name: String,
        summary: String,
        risk: RiskLevel,
        deadline_ms: u64,
    },
    ApprovalResolved {
        approval_id: ApprovalId,
        decision: ApprovalDecision,
        reason: Option<String>,
    },
    ToolResult {
        call_id: String,
        name: String,
        parts: Vec<ContentPart>,
        is_error: bool,
        duration_ms: u64,
        truncated: bool,
    },
    ToolPanicked {
        call_id: String,
        message: String,
    },
    TurnCompleted {
        stop: StopReason,
        usage: TurnUsage,
        final_text: String,
    },
    TurnIncomplete {
        reason: IncompleteReason,
        usage: TurnUsage,
        final_text: String,
    },
    TurnCancelled {
        reason: CancelReason,
        usage: TurnUsage,
    },
    TurnInterrupted {
        usage: TurnUsage,
    },
    TurnFailed {
        error: TurnError,
        usage: TurnUsage,
    },
    CompactionCompleted {
        summary: String,
        replaced_items: u32,
    },
    Diagnostic {
        kind: String,
        payload: Value,
    },
}

impl EventPayload {
    #[must_use]
    pub fn kind(&self) -> EventKind {
        match self {
            Self::SessionCreated { .. } => EventKind::SessionCreated,
            Self::AgentBound { .. } => EventKind::AgentBound,
            Self::SessionRecovered { .. } => EventKind::SessionRecovered,
            Self::SessionModelChanged { .. } => EventKind::SessionModelChanged,
            Self::SessionArchived => EventKind::SessionArchived,
            Self::UserInput { .. } => EventKind::UserInput,
            Self::TurnQueued { .. } => EventKind::TurnQueued,
            Self::TurnStarted { .. } => EventKind::TurnStarted,
            Self::ModelRequested { .. } => EventKind::ModelRequested,
            Self::ContextAssembled { .. } => EventKind::ContextAssembled,
            Self::AssistantStep { .. } => EventKind::AssistantStep,
            Self::ToolCallRequested { .. } => EventKind::ToolCallRequested,
            Self::ApprovalRequested { .. } => EventKind::ApprovalRequested,
            Self::ApprovalResolved { .. } => EventKind::ApprovalResolved,
            Self::ToolResult { .. } => EventKind::ToolResult,
            Self::ToolPanicked { .. } => EventKind::ToolPanicked,
            Self::TurnCompleted { .. } => EventKind::TurnCompleted,
            Self::TurnIncomplete { .. } => EventKind::TurnIncomplete,
            Self::TurnCancelled { .. } => EventKind::TurnCancelled,
            Self::TurnInterrupted { .. } => EventKind::TurnInterrupted,
            Self::TurnFailed { .. } => EventKind::TurnFailed,
            Self::CompactionCompleted { .. } => EventKind::CompactionCompleted,
            Self::Diagnostic { .. } => EventKind::Diagnostic,
        }
    }

    /// 终态事件；每个 turn 必须恰好有一个。
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            Self::TurnCompleted { .. }
                | Self::TurnIncomplete { .. }
                | Self::TurnCancelled { .. }
                | Self::TurnInterrupted { .. }
                | Self::TurnFailed { .. }
        )
    }
}

/// Durable 事件信封；`(session_id, seq)` 唯一。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventEnvelope {
    pub v: u16,
    pub session_id: SessionId,
    pub seq: u64,
    pub turn_id: Option<TurnId>,
    pub parent_turn_id: Option<TurnId>,
    pub trace_id: TraceId,
    pub ts_ms: u64,
    pub kind: EventKind,
    pub payload: EventPayload,
}

impl EventEnvelope {
    #[must_use]
    pub fn new(
        session_id: SessionId,
        seq: u64,
        trace_id: TraceId,
        ts_ms: u64,
        turn_id: Option<TurnId>,
        payload: EventPayload,
    ) -> Self {
        Self {
            v: EVENT_SCHEMA_VERSION,
            session_id,
            seq,
            turn_id,
            parent_turn_id: None,
            trace_id,
            ts_ms,
            kind: payload.kind(),
            payload,
        }
    }

    #[must_use]
    pub fn with_parent_turn(mut self, parent: Option<TurnId>) -> Self {
        self.parent_turn_id = parent;
        self
    }

    /// 写入入口校验：新事件必须是当前 schema。
    pub fn validate(&self) -> Result<(), EventSchemaError> {
        if self.v != EVENT_SCHEMA_VERSION {
            return Err(EventSchemaError::new(format!(
                "write requires schema version {}, got {}",
                EVENT_SCHEMA_VERSION, self.v
            )));
        }
        self.validate_common()
    }

    /// replay 入口：接受 [MIN_SUPPORTED, CURRENT]，旧版本在这里显式 upcast。
    /// v1→v2 是 identity（字段未变）；无法识别的版本必须失败，不能静默放行。
    pub fn upcast_for_replay(mut self) -> Result<Self, EventSchemaError> {
        if self.v < MIN_SUPPORTED_EVENT_SCHEMA_VERSION || self.v > EVENT_SCHEMA_VERSION {
            return Err(EventSchemaError::new(format!(
                "unsupported replay schema version {} (supported {}..={})",
                self.v, MIN_SUPPORTED_EVENT_SCHEMA_VERSION, EVENT_SCHEMA_VERSION
            )));
        }
        if self.v < EVENT_SCHEMA_VERSION {
            // v1/v2 → v3：只新增可选字段与新事件类型，旧事件无需字段转换。
            // 未来字段变化必须在这里做真实转换。
            self.v = EVENT_SCHEMA_VERSION;
        }
        self.validate_common()?;
        Ok(self)
    }

    fn validate_common(&self) -> Result<(), EventSchemaError> {
        if self.seq == 0 {
            return Err(EventSchemaError::new("seq must start at 1"));
        }
        if self.kind != self.payload.kind() {
            return Err(EventSchemaError::new(format!(
                "kind {:?} does not match payload {:?}",
                self.kind,
                self.payload.kind()
            )));
        }
        Ok(())
    }
}

/// 事件 schema 错误。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct EventSchemaError {
    message: String,
}

impl EventSchemaError {
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

/// 实时事件；不落盘、不占 seq。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EphemeralEvent {
    TextDelta {
        session_id: SessionId,
        turn_id: TurnId,
        item_index: u32,
        part_index: u32,
        text: String,
    },
    ReasoningDelta {
        session_id: SessionId,
        turn_id: TurnId,
        item_index: u32,
        text: String,
    },
    Status {
        session_id: SessionId,
        turn_id: TurnId,
        state: TurnState,
        message: String,
        can_cancel: bool,
    },
    ToolProgress {
        session_id: SessionId,
        turn_id: TurnId,
        call_id: String,
        message: String,
    },
    ModelRetrying {
        session_id: SessionId,
        turn_id: TurnId,
        attempt: u32,
        delay_ms: u64,
        reason: String,
    },
}

impl EphemeralEvent {
    #[must_use]
    pub fn session_id(&self) -> &SessionId {
        match self {
            Self::TextDelta { session_id, .. }
            | Self::ReasoningDelta { session_id, .. }
            | Self::Status { session_id, .. }
            | Self::ToolProgress { session_id, .. }
            | Self::ModelRetrying { session_id, .. } => session_id,
        }
    }
}

/// 总线/SSE 的统一事件；durable 带 seq，ephemeral 不带。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SessionStreamEvent {
    Durable { event: Box<EventEnvelope> },
    Ephemeral { event: EphemeralEvent },
}

impl SessionStreamEvent {
    #[must_use]
    pub fn session_id(&self) -> &SessionId {
        match self {
            Self::Durable { event } => &event.session_id,
            Self::Ephemeral { event } => event.session_id(),
        }
    }

    #[must_use]
    pub fn durable_seq(&self) -> Option<u64> {
        match self {
            Self::Durable { event } => Some(event.seq),
            Self::Ephemeral { .. } => None,
        }
    }
}

#[cfg(test)]
#[path = "event_test.rs"]
mod tests;
