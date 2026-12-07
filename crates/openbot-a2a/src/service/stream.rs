//! A2A 流式：durable Event → TaskStatusUpdateEvent/Task，SSE id=seq。
//! wire 类型来自官方 `a2a-lf`；这里只做事件投影。
//! 先按 from_seq 回放 SessionLog，再切 EventBus；lagged 时断开由 Last-Event-ID 重连。
//! 不转发 token delta；artifact 只在终态 Task 中给出。

use std::collections::HashMap;
use std::pin::Pin;

use a2a::errors::error_code;
use a2a::event::{StreamResponse, TaskStatusUpdateEvent};
use a2a::jsonrpc::{JsonRpcError, JsonRpcId, JsonRpcResponse};
use a2a::types::{Message, Part, Role, TaskState, TaskStatus};
use axum::response::sse::Event;
use futures_util::{Stream, StreamExt, stream};
use openbot_core::{ApprovalDecision, EventEnvelope, EventPayload, SessionStreamEvent, TurnId};
use serde_json::Value;

use crate::store::TaskRecord;

use super::status::DerivedTask;
use super::{A2aError, A2aService, GetTaskParams, SendMessageParams};

/// 一帧 SSE；`seq` 是 durable Event seq，作为 Last-Event-ID。
#[derive(Clone, Debug)]
pub struct TaskStreamFrame {
    pub seq: u64,
    pub event: &'static str,
    pub response: JsonRpcResponse,
}

/// 帧流；正常终态后结束。
pub type TaskFrameStream = Pin<Box<dyn Stream<Item = TaskStreamFrame> + Send>>;

impl A2aService {
    /// SendStreamingMessage：先幂等 SendMessage，再从 from_seq 订阅。
    pub async fn send_streaming_frames(
        &self,
        params: SendMessageParams,
        from_seq: u64,
        rpc_id: JsonRpcId,
    ) -> Result<TaskFrameStream, A2aError> {
        let task = self.send_message(params).await?;
        self.subscribe_frames(&TurnId::from_string(task.id), from_seq, rpc_id)
            .await
    }

    /// SubscribeToTask：按 from_seq 回放 durable 事件，再核实况。
    pub async fn subscribe_frames(
        &self,
        task_id: &TurnId,
        from_seq: u64,
        rpc_id: JsonRpcId,
    ) -> Result<TaskFrameStream, A2aError> {
        let record = self
            .tasks
            .get(task_id)
            .await
            .map_err(|error| A2aError::internal(error.to_string()))?
            .ok_or_else(|| A2aError::task_not_found(task_id))?;
        let rx = self.bus.subscribe();
        let events = self
            .log
            .read_all(&record.context_id)
            .await
            .map_err(|error| A2aError::internal(format!("read session log: {error}")))?;
        let mut highwater = from_seq;
        let mut replay = Vec::new();
        let mut terminal: Option<EventEnvelope> = None;
        for event in events {
            highwater = highwater.max(event.seq);
            if event.turn_id.as_ref() != Some(task_id) {
                continue;
            }
            let is_terminal = event.payload.is_terminal();
            if is_terminal {
                terminal = Some(event.clone());
            }
            if event.seq <= from_seq {
                continue;
            }
            if let Some((frame, _)) = self.map_stream_event(&record, &event, &rpc_id) {
                replay.push(frame);
            }
        }

        if let Some(terminal) = terminal {
            if terminal.seq <= from_seq {
                let (frame, _) = self
                    .map_stream_event(&record, &terminal, &rpc_id)
                    .ok_or_else(|| A2aError::internal("terminal event is not streamable"))?;
                replay.push(frame);
            }
            return Ok(Box::pin(stream::iter(replay)));
        }

        let live = LiveState {
            rx,
            record,
            rpc_id,
            last_seq: highwater,
            done: false,
        };
        let service = self.clone();
        let live_stream = stream::unfold(live, move |mut state| {
            let service = service.clone();
            async move {
                if state.done {
                    return None;
                }
                loop {
                    match state.rx.recv().await {
                        Ok(SessionStreamEvent::Durable { event }) => {
                            if event.session_id != state.record.context_id {
                                continue;
                            }
                            if event.seq <= state.last_seq {
                                continue;
                            }
                            state.last_seq = event.seq;
                            if event.turn_id.as_ref() != Some(&state.record.task_id) {
                                continue;
                            }
                            return match service.map_stream_event(
                                &state.record,
                                &event,
                                &state.rpc_id,
                            ) {
                                Some((frame, terminal)) => {
                                    if terminal {
                                        state.done = true;
                                    }
                                    Some((frame, state))
                                }
                                None => continue,
                            };
                        }
                        Ok(SessionStreamEvent::Ephemeral { .. }) => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                            state.done = true;
                            return Some((lagged_frame(&state), state));
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
                    }
                }
            }
        });
        Ok(Box::pin(stream::iter(replay).chain(live_stream)))
    }

    /// 路由入口：解析 streaming 方法并返回帧流。
    pub async fn open_stream(
        &self,
        method: &str,
        params: Option<Value>,
        rpc_id: JsonRpcId,
        from_seq: u64,
    ) -> Result<TaskFrameStream, A2aError> {
        match method {
            "SendStreamingMessage" | "message/stream" => {
                let params: SendMessageParams = serde_json::from_value(
                    params.ok_or_else(|| A2aError::invalid_params("params are required"))?,
                )
                .map_err(|error| A2aError::invalid_params(error.to_string()))?;
                self.send_streaming_frames(params, from_seq, rpc_id).await
            }
            "SubscribeToTask" | "tasks/resubscribe" => {
                let params: GetTaskParams = serde_json::from_value(
                    params.ok_or_else(|| A2aError::invalid_params("params are required"))?,
                )
                .map_err(|error| A2aError::invalid_params(error.to_string()))?;
                self.subscribe_frames(&params.task_id_value()?, from_seq, rpc_id)
                    .await
            }
            _ => Err(A2aError::new(
                error_code::METHOD_NOT_FOUND,
                format!("method {method} is not a streaming method"),
            )),
        }
    }

    fn map_stream_event(
        &self,
        record: &TaskRecord,
        event: &EventEnvelope,
        rpc_id: &JsonRpcId,
    ) -> Option<(TaskStreamFrame, bool)> {
        let terminal = event.payload.is_terminal();
        let (derived, status_text) = match &event.payload {
            EventPayload::TurnQueued { .. } => (
                DerivedTask::terminal(TaskState::Submitted, None, None, false, event.ts_ms),
                None,
            ),
            EventPayload::TurnStarted { .. } => (
                DerivedTask::terminal(TaskState::Working, None, None, false, event.ts_ms),
                None,
            ),
            EventPayload::ApprovalRequested {
                approval_id,
                tool_name,
                summary,
                risk,
                deadline_ms,
                ..
            } => {
                let mut derived =
                    DerivedTask::terminal(TaskState::InputRequired, None, None, false, event.ts_ms);
                derived
                    .pending_approvals
                    .push(super::status::PendingApproval {
                        approval_id: approval_id.clone(),
                        tool_name: tool_name.clone(),
                        summary: summary.clone(),
                        risk: *risk,
                        deadline_ms: *deadline_ms,
                    });
                (derived, Some(format!("等待审批：{tool_name} {summary}")))
            }
            EventPayload::ApprovalResolved { decision, .. } => (
                DerivedTask::terminal(TaskState::Working, None, None, false, event.ts_ms),
                Some(match decision {
                    ApprovalDecision::Approve => "审批已允许".to_owned(),
                    ApprovalDecision::Deny => "审批已拒绝".to_owned(),
                }),
            ),
            EventPayload::TurnCompleted { final_text, .. } => (
                DerivedTask::terminal(
                    TaskState::Completed,
                    None,
                    Some(final_text.clone()),
                    false,
                    event.ts_ms,
                ),
                None,
            ),
            EventPayload::TurnIncomplete {
                reason, final_text, ..
            } => (
                DerivedTask::terminal(
                    TaskState::Failed,
                    Some(format!("incomplete: {reason:?}")),
                    Some(final_text.clone()),
                    true,
                    event.ts_ms,
                ),
                None,
            ),
            EventPayload::TurnCancelled { .. } => (
                DerivedTask::terminal(
                    TaskState::Canceled,
                    Some("任务已取消".to_owned()),
                    None,
                    false,
                    event.ts_ms,
                ),
                None,
            ),
            EventPayload::TurnInterrupted { .. } => (
                DerivedTask::terminal(
                    TaskState::Failed,
                    Some("任务因进程中断而失败，可重试".to_owned()),
                    None,
                    true,
                    event.ts_ms,
                ),
                None,
            ),
            EventPayload::TurnFailed { error, .. } => (
                DerivedTask::terminal(
                    TaskState::Failed,
                    Some(error.message.clone()),
                    None,
                    error.retryable,
                    event.ts_ms,
                ),
                None,
            ),
            _ => return None,
        };

        let result = if terminal {
            let task = self.build_task(record, &derived);
            serde_json::to_value(StreamResponse::Task(task)).ok()?
        } else {
            let status = TaskStatus {
                state: derived.state,
                timestamp: super::status::timestamp_ms(derived.updated_at_ms),
                message: status_text.map(|text| {
                    let pending = (!derived.pending_approvals.is_empty())
                        .then(|| serde_json::to_value(&derived.pending_approvals).ok())
                        .flatten();
                    status_message(record, text, event.seq, pending)
                }),
            };
            let update = TaskStatusUpdateEvent {
                task_id: record.task_id.to_string(),
                context_id: record.context_id.to_string(),
                status,
                metadata: None,
            };
            serde_json::to_value(StreamResponse::StatusUpdate(update)).ok()?
        };
        Some((
            TaskStreamFrame {
                seq: event.seq,
                event: "a2a",
                response: JsonRpcResponse::success(rpc_id.clone(), result),
            },
            terminal,
        ))
    }
}

/// 是否为 A2A streaming 方法。
#[must_use]
pub fn is_streaming_method(method: &str) -> bool {
    matches!(
        method,
        "SendStreamingMessage" | "message/stream" | "SubscribeToTask" | "tasks/resubscribe"
    )
}

/// 帧 → axum SSE Event；`id=seq` 支持 Last-Event-ID。
pub fn to_sse(frame: TaskStreamFrame) -> Event {
    let data = serde_json::to_string(&frame.response).unwrap_or_else(|_| "{}".to_owned());
    let event = Event::default().id(frame.seq.to_string()).data(data);
    // A2A 默认 SSE message 不带 event 名；只有自定义 lagged 控制帧带 event。
    if frame.event == "a2a" {
        event
    } else {
        event.event(frame.event)
    }
}

struct LiveState {
    rx: tokio::sync::broadcast::Receiver<SessionStreamEvent>,
    record: TaskRecord,
    rpc_id: JsonRpcId,
    last_seq: u64,
    done: bool,
}

fn lagged_frame(state: &LiveState) -> TaskStreamFrame {
    TaskStreamFrame {
        seq: state.last_seq,
        event: "lagged",
        response: JsonRpcResponse::error(
            state.rpc_id.clone(),
            JsonRpcError {
                code: error_code::INTERNAL_ERROR,
                message: "stream lagged; reconnect with Last-Event-ID".to_owned(),
                data: None,
            },
        ),
    }
}

fn status_message(record: &TaskRecord, text: String, seq: u64, metadata: Option<Value>) -> Message {
    let metadata = match metadata {
        Some(Value::Object(map)) => Some(map.into_iter().collect::<HashMap<_, _>>()),
        Some(other) => Some(HashMap::from([("pendingApprovals".to_owned(), other)])),
        None => None,
    };
    Message {
        message_id: format!("{}:status:{seq}", record.task_id),
        context_id: Some(record.context_id.to_string()),
        task_id: Some(record.task_id.to_string()),
        role: Role::Agent,
        parts: vec![Part::text(text)],
        metadata,
        extensions: None,
        reference_task_ids: None,
    }
}
