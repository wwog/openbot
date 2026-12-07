//! OpenBot 内核：纯数据与 turn 状态机。
//! 负责 id、AgentSpec、durable 事件、Turn 迁移、终态与错误分类。
//! 不负责 IO、actor、模型调用、存储；这里不依赖 tokio。
//!
//! 依赖 `openbot-model` 是为了在事件里保存权威 `ModelResponse`，
//! 该 crate 同样只含数据类型，不引入 HTTP/IO。

pub mod approval;
pub mod bot;
pub mod clock;
pub mod event;
pub mod ids;
pub mod outcome;
pub mod spec;
pub mod turn;

pub use approval::{ApprovalDecision, ApprovalPolicy, RiskLevel};
pub use bot::{BotDecision, BotDecisionAction, BotSpec, BotSpecError};
pub use clock::{Clock, SystemClock};
pub use event::{
    EVENT_SCHEMA_VERSION, EphemeralEvent, EventEnvelope, EventKind, EventPayload, EventSchemaError,
    SessionStreamEvent,
};
pub use ids::{
    AgentId, AgentRef, ApprovalId, ArtifactId, BotId, ClientMsgId, CommandId, ConversationId,
    MemoryId, NodeId, SessionId, TraceId, TurnId,
};
pub use outcome::{
    CancelReason, IncompleteReason, TurnError, TurnErrorKind, TurnOutcome, TurnUsage,
};
pub use spec::{
    AgentLimits, AgentSpec, CodeModePolicy, McpServerRef, ModelRef, PromptPlan, SandboxMode,
    SecurityProfile, SessionRecord, SessionSpec, SessionStatus, SkillPolicy, SpecError, ToolPolicy,
};
pub use turn::{TransitionError, Turn, TurnBudget, TurnEvent, TurnKind, TurnState};
