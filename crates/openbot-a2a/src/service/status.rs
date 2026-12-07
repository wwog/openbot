//! A2A 状态投影：SessionLog → TaskState/artifacts；不改日志。
//! 与 service.rs 同属 A2aService；单独拆文件控制模块大小。
//! wire 类型全部来自 `a2a-lf`；这里只决定字段内容。

use a2a::types::{Artifact, Message, Part, Role, Task, TaskState, TaskStatus};
use chrono::{DateTime, Utc};
use openbot_core::EventPayload;
use serde::Serialize;
use serde_json::{Value, json};

use crate::store::TaskRecord;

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

    pub(super) fn build_task(&self, record: &TaskRecord, derived: &DerivedTask) -> Task {
        let status_message = derived.status_text.as_ref().map(|text| Message {
            message_id: format!("{}:status", record.task_id),
            context_id: Some(record.context_id.to_string()),
            task_id: Some(record.task_id.to_string()),
            role: Role::Agent,
            parts: vec![Part::text(text.clone())],
            metadata: None,
            extensions: None,
            reference_task_ids: None,
        });
        let artifacts = match (&derived.state, &derived.final_text) {
            (TaskState::Completed, Some(text)) if !text.is_empty() => vec![Artifact {
                artifact_id: format!("{}:final", record.task_id),
                name: Some("final".to_owned()),
                description: None,
                parts: vec![Part::text(text.clone())],
                metadata: None,
                extensions: None,
            }],
            _ => Vec::new(),
        };
        let history = vec![Message {
            message_id: record.message_id.to_string(),
            context_id: Some(record.context_id.to_string()),
            task_id: Some(record.task_id.to_string()),
            role: Role::User,
            parts: vec![Part::text(record.input_text.clone())],
            metadata: None,
            extensions: None,
            reference_task_ids: None,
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
        Task {
            id: record.task_id.to_string(),
            context_id: record.context_id.to_string(),
            status: TaskStatus {
                state: derived.state.clone(),
                timestamp: timestamp_ms(derived.updated_at_ms),
                message: status_message,
            },
            artifacts: (!artifacts.is_empty()).then_some(artifacts),
            history: Some(history),
            metadata: value_to_map(metadata),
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

/// INPUT_REQUIRED 时暴露的待决审批；客户端用它构造续接消息。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingApproval {
    pub approval_id: openbot_core::ApprovalId,
    pub tool_name: String,
    pub summary: String,
    pub risk: openbot_core::RiskLevel,
    pub deadline_ms: u64,
}

pub(super) fn timestamp_ms(ms: u64) -> Option<DateTime<Utc>> {
    i64::try_from(ms)
        .ok()
        .and_then(DateTime::from_timestamp_millis)
}
fn value_to_map(value: Value) -> Option<std::collections::HashMap<String, Value>> {
    match value {
        Value::Object(map) => Some(map.into_iter().collect()),
        _ => None,
    }
}
