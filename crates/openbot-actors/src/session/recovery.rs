//! Session 恢复：读完整日志，重建 history、last_seq 和未完成 turn。
//! 未完成 turn（Queued/Started 无终态）统一标记 Interrupted；不自动重放副作用。
//! 不负责写恢复事件；SessionActor 启动时负责落 SessionRecovered/TurnInterrupted。

use openbot_core::{EventPayload, ModelRef, SessionId, SessionStatus, TurnId};
use openbot_model::ModelItem;
use openbot_store::{LogError, SessionLog};

use super::state::SessionState;

/// 恢复结果；由 SessionActor 接管并补写恢复事件。
#[derive(Clone, Debug)]
pub struct RecoveredSession {
    pub state: SessionState,
    pub interrupted: Vec<TurnId>,
}

/// 读取日志并重建状态；日志损坏必须失败，不能带病激活。
pub async fn recover(
    log: &dyn SessionLog,
    session: &SessionId,
) -> Result<RecoveredSession, LogError> {
    let events = log.read_all(session).await?;
    let mut history = Vec::new();
    let mut open: Vec<TurnId> = Vec::new();
    let mut archived = false;
    let mut last_seq = 0;
    let mut model: Option<ModelRef> = None;

    for envelope in events {
        last_seq = envelope.seq;
        if let Some(turn_id) = &envelope.turn_id {
            match &envelope.payload {
                EventPayload::TurnQueued { .. } | EventPayload::TurnStarted { .. } => {
                    if !open.contains(turn_id) {
                        open.push(turn_id.clone());
                    }
                }
                payload if payload.is_terminal() => {
                    open.retain(|id| id != turn_id);
                }
                _ => {}
            }
        }
        match envelope.payload {
            EventPayload::UserInput { parts, .. } => {
                if !parts.is_empty() {
                    history.push(ModelItem::User { parts });
                }
            }
            EventPayload::AssistantStep { response, .. } => {
                history.extend(response.items);
            }
            EventPayload::ToolResult {
                call_id,
                parts,
                is_error,
                ..
            } => {
                history.push(ModelItem::ToolResult {
                    tool_call_id: call_id,
                    parts,
                    is_error,
                });
            }
            EventPayload::SessionModelChanged { model: changed } => model = Some(changed),
            EventPayload::SessionArchived => archived = true,
            _ => {}
        }
    }

    let status = if archived {
        SessionStatus::Archived
    } else {
        SessionStatus::Idle
    };
    let mut state = SessionState::new(history, last_seq, status);
    state.model = model;
    Ok(RecoveredSession {
        state,
        interrupted: open,
    })
}

#[cfg(test)]
#[path = "recovery_test.rs"]
mod tests;
