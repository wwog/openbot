//! A2A Task/Message/Status 类型；taskId=TurnId，contextId=SessionId。
//! 字段名按 A2A wire 形式（camelCase），状态用 kebab-case。
//! 不包含 OpenBot 内部 turn 状态机；映射在 service.rs。

use openbot_core::{ApprovalId, RiskLevel, SessionId, TurnId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A2A 任务状态；与内部 TurnOutcome 的映射是单向、显式的。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TaskState {
    Submitted,
    Working,
    InputRequired,
    Completed,
    Canceled,
    Failed,
    Rejected,
    Unknown,
}

impl TaskState {
    #[must_use]
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Canceled | Self::Failed | Self::Rejected
        )
    }
}

/// 消息 part；M3 只消费 text，data/file 原样透传。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum A2aPart {
    Text { text: String },
    Data { data: Value },
    File { file: Value },
}

impl A2aPart {
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text { text: text.into() }
    }
}

/// A2A 消息。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct A2aMessage {
    pub role: String,
    pub parts: Vec<A2aPart>,
    #[serde(rename = "messageId")]
    pub message_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "contextId")]
    pub context_id: Option<SessionId>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "taskId")]
    pub task_id: Option<TurnId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Value>,
}

impl A2aMessage {
    #[must_use]
    pub fn user(message_id: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            role: "user".to_owned(),
            parts: vec![A2aPart::text(text)],
            message_id: message_id.into(),
            context_id: None,
            task_id: None,
            metadata: None,
        }
    }

    #[must_use]
    pub fn text_content(&self) -> Option<String> {
        let parts = self
            .parts
            .iter()
            .filter_map(|part| match part {
                A2aPart::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>();
        if parts.is_empty() {
            None
        } else {
            Some(parts.join("\n"))
        }
    }
}

/// 任务状态块。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TaskStatus {
    pub state: TaskState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<A2aMessage>,
}

/// 最终产出。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Artifact {
    #[serde(rename = "artifactId")]
    pub artifact_id: String,
    pub name: String,
    pub parts: Vec<A2aPart>,
}

/// A2A 任务。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct A2aTask {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub id: TurnId,
    #[serde(rename = "contextId")]
    pub context_id: SessionId,
    pub status: TaskStatus,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artifacts: Vec<Artifact>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<A2aMessage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Value>,
}

/// 流式状态更新；`kind` 固定为 status-update。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TaskStatusUpdateEvent {
    pub kind: String,
    #[serde(rename = "taskId")]
    pub task_id: TurnId,
    #[serde(rename = "contextId")]
    pub context_id: SessionId,
    pub status: TaskStatus,
    #[serde(rename = "final")]
    pub final_update: bool,
}

impl TaskStatusUpdateEvent {
    #[must_use]
    pub fn new(
        task_id: TurnId,
        context_id: SessionId,
        status: TaskStatus,
        final_update: bool,
    ) -> Self {
        Self {
            kind: "status-update".to_owned(),
            task_id,
            context_id,
            status,
            final_update,
        }
    }
}

/// INPUT_REQUIRED 时暴露的待决审批；客户端用它构造续接消息。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingApproval {
    pub approval_id: ApprovalId,
    pub tool_name: String,
    pub summary: String,
    pub risk: RiskLevel,
    pub deadline_ms: u64,
}

/// 流式 union：中间态是 status-update，终态直接返回完整 Task（含 artifacts）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum A2aStreamResult {
    Task(A2aTask),
    Status(TaskStatusUpdateEvent),
}
