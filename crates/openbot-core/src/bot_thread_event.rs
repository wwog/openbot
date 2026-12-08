//! BotThread durable 事件：线程日志的唯一 schema。
//! 事件 append-only、按 `(thread_id, seq)` 唯一；payload 类型固定，新增变体必须带版本。
//! 不负责 seq 分配、文件写入或 SSE 映射；这些在 actors/store。

use serde::{Deserialize, Serialize};

use crate::bot::{BotScope, BotThreadParticipant};
use crate::ids::{BotTurnId, ConversationId};

/// 事件 schema 版本；不兼容变更必须升版本并提供 upcaster。
pub const BOT_THREAD_EVENT_VERSION: u32 = 1;

/// 线程消息来源；与 Session transcript 的 role 分离，避免跨层依赖。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BotThreadMessageRole {
    User,
    Bot,
}

/// BotThread 事件种类；`kind` 字段是判别式。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BotThreadEventKind {
    ThreadStarted {
        participants: Vec<BotThreadParticipant>,
        scope: BotScope,
    },
    MessageAppended {
        role: BotThreadMessageRole,
        text: String,
    },
    TurnQueued,
    TurnStarted,
    /// 只读/控制面动作；`output` 截断后入日志，避免把大文件写进事件。
    BotAction {
        tool: String,
        output: String,
        is_error: bool,
    },
    TurnCompleted {
        text: String,
    },
    TurnFailed {
        message: String,
        retryable: bool,
    },
    TurnStopped {
        reason: String,
    },
    ParentStopped,
    ChainLimitReached {
        message: String,
    },
}

/// 一条 durable BotThread 事件；`seq` 在 thread 内单调。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotThreadEvent {
    pub v: u32,
    pub thread_id: ConversationId,
    pub seq: u64,
    pub ts: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<BotTurnId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_turn_id: Option<BotTurnId>,
    #[serde(flatten)]
    pub kind: BotThreadEventKind,
}

impl BotThreadEvent {
    #[must_use]
    pub fn new(
        thread_id: ConversationId,
        seq: u64,
        ts: u64,
        turn_id: Option<BotTurnId>,
        parent_turn_id: Option<BotTurnId>,
        kind: BotThreadEventKind,
    ) -> Self {
        Self {
            v: BOT_THREAD_EVENT_VERSION,
            thread_id,
            seq,
            ts,
            turn_id,
            parent_turn_id,
            kind,
        }
    }
}

#[cfg(test)]
#[path = "bot_thread_event_test.rs"]
mod tests;
