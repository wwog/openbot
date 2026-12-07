//! A2A 状态投影：SessionLog → TaskState/artifacts；不改日志。
//! 与 service.rs 同属 A2aService；单独拆文件控制模块大小。
//! 不负责 enqueue/cancel 或 TaskStore 写入。

use openbot_core::EventPayload;
use serde_json::json;

use crate::store::TaskRecord;
use crate::task::{A2aMessage, A2aPart, A2aTask, Artifact, PendingApproval, TaskState, TaskStatus};
use crate::util::rfc3339_from_ms;

use super::{A2aError, A2aService};

impl A2aService {
    pub(super) async fn derive(&self, record: &TaskRecord) -> Result<DerivedTask, A2aError> {
        let events = self
            .log
            .read_all(&record.context_id)
            .await
            .map_err(|error| A2aError::internal(format!("read session log: {error}")))?;
        let mut derived = DerivedTask::submitted(record.created_at_ms);
        for event in events {
            if event.turn_id.as_ref() != Some(&record.task_id) {
                continue;
            }
            derived.updated_at_ms = event.ts_ms;
            match event.payload {
                EventPayload::TurnQueued { .. } => derived.state = TaskState::Submitted,
                EventPayload::TurnStarted { .. } => derived.state = TaskState::Working,
                EventPayload::ApprovalRequested {
                    approval_id,
                    tool_name,
                    summary,
                    risk,
                    deadline_ms,
                    ..
                } => {
                    derived.pending_approvals.push(PendingApproval {
                        approval_id,
                        tool_name: tool_name.clone(),
                        summary: summary.clone(),
                        risk,
                        deadline_ms,
                    });
                    derived.status_text = Some(format!("等待审批：{tool_name} {summary}"));
                }
                EventPayload::ApprovalResolved { approval_id, .. } => {
                    derived
                        .pending_approvals
                        .retain(|pending| pending.approval_id != approval_id);
                }
                EventPayload::TurnCompleted { final_text, .. } => {
                    derived.state = TaskState::Completed;
                    derived.final_text = Some(final_text);
                    derived.status_text = None;
                }
                EventPayload::TurnIncomplete {
                    reason, final_text, ..
                } => {
                    derived.state = TaskState::Failed;
                    derived.final_text = Some(final_text);
                    derived.status_text = Some(format!("incomplete: {reason:?}"));
                    derived.retryable = true;
                }
                EventPayload::TurnCancelled { .. } => {
                    derived.state = TaskState::Canceled;
                    derived.status_text = Some("任务已取消".to_owned());
                }
                EventPayload::TurnInterrupted { .. } => {
                    derived.state = TaskState::Failed;
                    derived.status_text = Some("任务因进程中断而失败，可重试".to_owned());
                    derived.retryable = true;
                }
                EventPayload::TurnFailed { error, .. } => {
                    derived.state = TaskState::Failed;
                    derived.status_text = Some(error.message);
                    derived.retryable = error.retryable;
                }
                _ => {}
            }
            if derived.state.is_terminal() {
                break;
            }
        }
        if !derived.state.is_terminal() && !derived.pending_approvals.is_empty() {
            derived.state = TaskState::InputRequired;
        }
        Ok(derived)
    }

    pub(super) fn build_task(&self, record: &TaskRecord, derived: &DerivedTask) -> A2aTask {
        let status_message = derived.status_text.as_ref().map(|text| {
            let mut message = A2aMessage::user(format!("{}:status", record.task_id), text);
            message.role = "agent".to_owned();
            message.context_id = Some(record.context_id.clone());
            message.task_id = Some(record.task_id.clone());
            message
        });
        let artifacts = match (&derived.state, &derived.final_text) {
            (TaskState::Completed, Some(text)) if !text.is_empty() => vec![Artifact {
                artifact_id: format!("{}:final", record.task_id),
                name: "final".to_owned(),
                parts: vec![A2aPart::text(text)],
            }],
            _ => Vec::new(),
        };
        let history = vec![A2aMessage {
            role: "user".to_owned(),
            parts: vec![A2aPart::text(&record.input_text)],
            message_id: record.message_id.to_string(),
            context_id: Some(record.context_id.clone()),
            task_id: Some(record.task_id.clone()),
            metadata: None,
        }];
        let mut metadata = json!({
            "messageId": record.message_id,
            "turnId": record.task_id,
            "sessionId": record.context_id
        });
        if derived.retryable {
            metadata["retryable"] = json!(true);
        }
        if !derived.pending_approvals.is_empty() {
            metadata["pendingApprovals"] =
                serde_json::to_value(&derived.pending_approvals).unwrap_or_else(|_| json!([]));
        }
        A2aTask {
            kind: Some("task".to_owned()),
            id: record.task_id.clone(),
            context_id: record.context_id.clone(),
            status: TaskStatus {
                state: derived.state,
                timestamp: Some(rfc3339_from_ms(derived.updated_at_ms)),
                message: status_message,
            },
            artifacts,
            history,
            metadata: Some(metadata),
        }
    }
}

pub(super) struct DerivedTask {
    pub(super) state: TaskState,
    pub(super) status_text: Option<String>,
    pub(super) final_text: Option<String>,
    pub(super) retryable: bool,
    pub(super) updated_at_ms: u64,
    pub(super) pending_approvals: Vec<PendingApproval>,
}

impl DerivedTask {
    pub(super) fn submitted(at_ms: u64) -> Self {
        Self {
            state: TaskState::Submitted,
            status_text: None,
            final_text: None,
            retryable: false,
            updated_at_ms: at_ms,
            pending_approvals: Vec::new(),
        }
    }

    pub(super) fn terminal(
        state: TaskState,
        status_text: Option<String>,
        final_text: Option<String>,
        retryable: bool,
        updated_at_ms: u64,
    ) -> Self {
        Self {
            state,
            status_text,
            final_text,
            retryable,
            updated_at_ms,
            pending_approvals: Vec::new(),
        }
    }
}
