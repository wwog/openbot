//! Turn 状态机：Queued → Assembling → Sampling ↔ ExecutingTools → Finalizing → 终态。
//! 非法迁移和第二个终态都由纯函数拒绝；actor/worker 只负责调用。
//! 不负责模型调用、工具执行、持久化；这些在 worker/writer。

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::ids::{SessionId, TraceId, TurnId};
use crate::outcome::{IncompleteReason, TurnOutcome, TurnUsage};

/// Turn 用途；共享 runtime，不共享 actor 身份。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnKind {
    AgentRun,
    BotRoute,
    Compact,
    Review,
    CodeMode,
}

/// 预算在创建 Turn 时固定；只允许收紧，不允许运行中放宽。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnBudget {
    pub max_steps: u32,
    pub max_tool_calls: u32,
    pub turn_timeout_ms: u64,
}

impl Default for TurnBudget {
    fn default() -> Self {
        Self {
            max_steps: 50,
            max_tool_calls: 100,
            turn_timeout_ms: 30 * 60 * 1000,
        }
    }
}

/// 状态机状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnState {
    Queued,
    Assembling,
    Sampling,
    ExecutingTools,
    WaitingApproval,
    Finalizing,
    Completed,
    Incomplete,
    Cancelled,
    Interrupted,
    Failed,
}

impl TurnState {
    #[must_use]
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Incomplete | Self::Cancelled | Self::Interrupted | Self::Failed
        )
    }

    #[must_use]
    pub fn is_active(self) -> bool {
        !self.is_terminal()
    }
}

/// 状态机事件；终止事件携带完整 outcome。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnEvent {
    Start,
    ContextReady,
    Step { has_tool_calls: bool },
    ApprovalRequired,
    Approved,
    Denied,
    ApprovalTimedOut,
    ToolResult,
    ToolsFinished,
    Finish { outcome: TurnOutcome },
}

impl TurnEvent {
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::ContextReady => "context_ready",
            Self::Step { .. } => "step",
            Self::ApprovalRequired => "approval_required",
            Self::Approved => "approved",
            Self::Denied => "denied",
            Self::ApprovalTimedOut => "approval_timed_out",
            Self::ToolResult => "tool_result",
            Self::ToolsFinished => "tools_finished",
            Self::Finish { .. } => "finish",
        }
    }
}

/// 非法迁移；调用方必须把它当作不变量故障，不能忽略。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TransitionError {
    #[error("illegal turn transition: {from:?} + {event}")]
    InvalidTransition {
        from: TurnState,
        event: &'static str,
    },
    #[error("turn already terminal: {state:?}")]
    AlreadyTerminal { state: TurnState },
    #[error("completed outcome requires Finalizing, got {from:?}")]
    CompletedBeforeFinalizing { from: TurnState },
}

/// 一次有界执行的运行时状态。
#[derive(Clone, Debug)]
pub struct Turn {
    id: TurnId,
    session_id: SessionId,
    parent_turn_id: Option<TurnId>,
    trace_id: TraceId,
    kind: TurnKind,
    epoch: u64,
    state: TurnState,
    budget: TurnBudget,
    usage: TurnUsage,
    outcome: Option<TurnOutcome>,
    created_at_ms: u64,
}

impl Turn {
    /// 构造 turn；参数是状态机最小字段集，拆 params 结构反而让调用点更绕。
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: TurnId,
        session_id: SessionId,
        parent_turn_id: Option<TurnId>,
        trace_id: TraceId,
        kind: TurnKind,
        epoch: u64,
        budget: TurnBudget,
        created_at_ms: u64,
    ) -> Self {
        Self {
            id,
            session_id,
            parent_turn_id,
            trace_id,
            kind,
            epoch,
            state: TurnState::Queued,
            budget,
            usage: TurnUsage::default(),
            outcome: None,
            created_at_ms,
        }
    }

    #[must_use]
    pub fn id(&self) -> &TurnId {
        &self.id
    }

    #[must_use]
    pub fn session_id(&self) -> &SessionId {
        &self.session_id
    }

    #[must_use]
    pub fn parent_turn_id(&self) -> Option<&TurnId> {
        self.parent_turn_id.as_ref()
    }

    #[must_use]
    pub fn trace_id(&self) -> &TraceId {
        &self.trace_id
    }

    #[must_use]
    pub fn kind(&self) -> TurnKind {
        self.kind
    }

    #[must_use]
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    #[must_use]
    pub fn state(&self) -> TurnState {
        self.state
    }

    #[must_use]
    pub fn budget(&self) -> TurnBudget {
        self.budget
    }

    #[must_use]
    pub fn usage(&self) -> &TurnUsage {
        &self.usage
    }

    #[must_use]
    pub fn outcome(&self) -> Option<&TurnOutcome> {
        self.outcome.as_ref()
    }

    #[must_use]
    pub fn created_at_ms(&self) -> u64 {
        self.created_at_ms
    }

    #[must_use]
    pub fn deadline_ms(&self) -> u64 {
        self.created_at_ms
            .saturating_add(self.budget.turn_timeout_ms)
    }

    /// 应用一个状态机事件；成功返回 `Ok`，非法迁移返回 `Err`。
    pub fn apply(&mut self, event: TurnEvent) -> Result<(), TransitionError> {
        if self.state.is_terminal() {
            return Err(TransitionError::AlreadyTerminal { state: self.state });
        }

        let next = match (&event, self.state) {
            (TurnEvent::Start, TurnState::Queued) => TurnState::Assembling,
            (TurnEvent::ContextReady, TurnState::Assembling) => TurnState::Sampling,
            (TurnEvent::Step { has_tool_calls }, TurnState::Sampling) => {
                if *has_tool_calls {
                    TurnState::ExecutingTools
                } else {
                    TurnState::Finalizing
                }
            }
            (TurnEvent::ApprovalRequired, TurnState::Sampling | TurnState::ExecutingTools) => {
                TurnState::WaitingApproval
            }
            (TurnEvent::Approved, TurnState::WaitingApproval)
            | (TurnEvent::Denied, TurnState::WaitingApproval)
            | (TurnEvent::ApprovalTimedOut, TurnState::WaitingApproval) => {
                TurnState::ExecutingTools
            }
            (TurnEvent::ToolResult, TurnState::ExecutingTools) => TurnState::ExecutingTools,
            (TurnEvent::ToolsFinished, TurnState::ExecutingTools) => TurnState::Sampling,
            (TurnEvent::Finish { outcome }, state) => {
                if matches!(outcome, TurnOutcome::Completed { .. })
                    && state != TurnState::Finalizing
                {
                    return Err(TransitionError::CompletedBeforeFinalizing { from: state });
                }
                terminal_state(outcome)
            }
            _ => {
                return Err(TransitionError::InvalidTransition {
                    from: self.state,
                    event: event.name(),
                });
            }
        };

        self.state = next;
        if let TurnEvent::Finish { outcome } = event {
            self.outcome = Some(outcome);
        }
        Ok(())
    }

    /// 记录一次已完成的模型步；调用方应在发起请求前用 `budget_violation` 检查。
    pub fn record_step(&mut self, usage: Option<&openbot_model::ModelUsage>) {
        self.usage.steps = self.usage.steps.saturating_add(1);
        self.usage.record_model_usage(usage);
    }

    /// 记录一次工具调用。
    pub fn record_tool_call(&mut self) {
        self.usage.tool_calls = self.usage.tool_calls.saturating_add(1);
    }

    /// 在发起下一步/工具前检查预算；返回原因表示必须终止为 Incomplete。
    #[must_use]
    pub fn budget_violation(&self, now_ms: u64) -> Option<IncompleteReason> {
        if now_ms >= self.deadline_ms() {
            return Some(IncompleteReason::Timeout);
        }
        if self.usage.steps >= self.budget.max_steps {
            return Some(IncompleteReason::MaxSteps);
        }
        if self.usage.tool_calls >= self.budget.max_tool_calls {
            return Some(IncompleteReason::MaxToolCalls);
        }
        None
    }
}

impl fmt::Display for TurnState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Queued => "queued",
            Self::Assembling => "assembling",
            Self::Sampling => "sampling",
            Self::ExecutingTools => "executing_tools",
            Self::WaitingApproval => "waiting_approval",
            Self::Finalizing => "finalizing",
            Self::Completed => "completed",
            Self::Incomplete => "incomplete",
            Self::Cancelled => "cancelled",
            Self::Interrupted => "interrupted",
            Self::Failed => "failed",
        };
        f.write_str(name)
    }
}

fn terminal_state(outcome: &TurnOutcome) -> TurnState {
    match outcome {
        TurnOutcome::Completed { .. } => TurnState::Completed,
        TurnOutcome::Incomplete { .. } => TurnState::Incomplete,
        TurnOutcome::Cancelled { .. } => TurnState::Cancelled,
        TurnOutcome::Interrupted { .. } => TurnState::Interrupted,
        TurnOutcome::Failed { .. } => TurnState::Failed,
    }
}

#[cfg(test)]
#[path = "turn_test.rs"]
mod tests;
