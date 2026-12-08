//! Session 内存状态：活动 turn、队列、历史、seq。
//! 只允许 SessionActor 修改；worker/writer 通过消息回报。
//! 不负责持久化；恢复时由 recovery.rs 重建。

use std::collections::VecDeque;

use openbot_core::{ModelRef, SessionStatus, Turn, TurnId};
use openbot_model::{ContentPart, ModelItem};
use tokio_util::sync::CancellationToken;

/// 已 Accepted、等待 commit/启动的 turn。
#[derive(Clone, Debug)]
pub struct QueuedTurn {
    pub turn: Turn,
    pub input: Vec<ContentPart>,
    /// 单 turn 模型覆盖；None 表示启动时按会话/Agent 默认解析。
    pub model: Option<ModelRef>,
}

/// 正在执行的 turn；cancel 由 actor 触发。
#[derive(Clone, Debug)]
pub struct ActiveTurn {
    pub turn: Turn,
    pub cancel: CancellationToken,
}

/// Session 的全部可变状态。
#[derive(Clone, Debug)]
pub struct SessionState {
    pub status: SessionStatus,
    /// 会话级模型；None 表示跟随 AgentSpec.model。
    pub model: Option<ModelRef>,
    pub history: Vec<ModelItem>,
    pub queue: VecDeque<QueuedTurn>,
    pub active: Option<ActiveTurn>,
    pub last_seq: u64,
    pub next_epoch: u64,
    /// drain 已 flush 完成；Supervisor 据此返回 DrainAck。
    pub drained: bool,
    pub drain_flush_started: bool,
}

impl SessionState {
    #[must_use]
    pub fn new(history: Vec<ModelItem>, last_seq: u64, status: SessionStatus) -> Self {
        Self {
            status,
            model: None,
            history,
            queue: VecDeque::new(),
            active: None,
            last_seq,
            next_epoch: 1,
            drained: false,
            drain_flush_started: false,
        }
    }

    #[must_use]
    pub fn is_accepting(&self) -> bool {
        matches!(self.status, SessionStatus::Active | SessionStatus::Idle)
    }

    /// 入队并返回位置（1-based，便于 UI 展示）。
    pub fn push_queue(&mut self, queued: QueuedTurn) -> usize {
        self.queue.push_back(queued);
        self.queue.len()
    }

    /// 当前 worker 回报是否仍属于活动 turn；epoch 用于取消后的迟到围栏。
    #[must_use]
    pub fn is_current(&self, turn_id: &TurnId, epoch: u64) -> bool {
        self.active
            .as_ref()
            .is_some_and(|active| active.turn.id() == turn_id && active.turn.epoch() == epoch)
    }

    /// 把已 Accepted 的 user input 放进历史；必须在 turn 真正启动时调用一次。
    pub fn append_user_input(&mut self, parts: &[ContentPart]) {
        if parts.is_empty() {
            return;
        }
        self.history.push(ModelItem::User {
            parts: parts.to_vec(),
        });
    }

    pub fn append_assistant_step(&mut self, response: &openbot_model::ModelResponse) {
        self.history.extend(response.items.iter().cloned());
    }

    pub fn append_tool_result(
        &mut self,
        tool_call_id: String,
        parts: Vec<ContentPart>,
        is_error: bool,
    ) {
        self.history.push(ModelItem::ToolResult {
            tool_call_id,
            parts,
            is_error,
        });
    }
}

#[cfg(test)]
#[path = "state_test.rs"]
mod tests;
