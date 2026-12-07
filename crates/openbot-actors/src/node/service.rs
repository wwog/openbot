//! RemoteNodeService 的 Supervisor 实现：远端 Spawn/Stop 命令与 EventSink 交付。
//! 负责 command_id 幂等缓存、把 session 生命周期委托给 Supervisor。
//! 不执行模型/工具；事件落点由注入的 EventSink 决定。

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use openbot_core::{Clock, CommandId, EventEnvelope, NodeId, SessionId};
use openbot_store::SessionLog;
use tokio::sync::Mutex;

use crate::session::{SessionHandle, SessionHandleError};
use crate::supervisor::{
    ArchiveSession, EnsureSession, GetSessionHandle, SupervisorActor, SupervisorError,
};

use super::peer::{
    EventAck, EventBatch, HeartbeatAck, NodeError, RemoteCommand, RemoteCommandAck,
    RemoteCommandEnvelope, RemoteCommandResult,
};
use super::remote::RemoteNodeService;
use super::sink::EventSink;

/// 远端 Node 服务；构造后交给 `RemoteNodeActor`。
pub struct SupervisorNodeService {
    supervisor: kameo::actor::ActorRef<SupervisorActor>,
    clock: Arc<dyn Clock>,
    lease_ms: u64,
    sink: Arc<dyn EventSink>,
    log: Arc<dyn SessionLog>,
    commands: Mutex<HashMap<CommandId, RemoteCommandAck>>,
}

impl SupervisorNodeService {
    #[must_use]
    pub fn new(
        supervisor: kameo::actor::ActorRef<SupervisorActor>,
        clock: Arc<dyn Clock>,
        lease_ms: u64,
        sink: Arc<dyn EventSink>,
        log: Arc<dyn SessionLog>,
    ) -> Self {
        Self {
            supervisor,
            clock,
            lease_ms,
            sink,
            log,
            commands: Mutex::new(HashMap::new()),
        }
    }

    /// 已接收的事件；嵌入方可读取投影。
    pub async fn events(&self, session_id: &SessionId) -> Vec<EventEnvelope> {
        self.sink.events(session_id).await
    }

    pub async fn terminal_seen(&self, session_id: &SessionId) -> bool {
        self.sink.terminal_seen(session_id).await
    }

    async fn handle(&self, session_id: &SessionId) -> Result<SessionHandle, NodeError> {
        self.supervisor
            .ask(GetSessionHandle {
                session_id: session_id.clone(),
            })
            .await
            .map_err(|error| NodeError::Unreachable(error.to_string()))?
            .ok_or_else(|| NodeError::Rejected(format!("session {session_id} not found")))
    }
}

#[async_trait]
impl RemoteNodeService for SupervisorNodeService {
    async fn execute(
        &self,
        envelope: &RemoteCommandEnvelope,
    ) -> Result<RemoteCommandAck, NodeError> {
        let cacheable = matches!(
            &envelope.command,
            RemoteCommand::SpawnSession { .. }
                | RemoteCommand::StopSession { .. }
                | RemoteCommand::EnqueueTurn { .. }
                | RemoteCommand::Cancel { .. }
                | RemoteCommand::ResolveApproval { .. }
        );
        if cacheable
            && let Some(cached) = self
                .commands
                .lock()
                .await
                .get(&envelope.command_id)
                .cloned()
        {
            return Ok(cached);
        }

        let result = match &envelope.command {
            RemoteCommand::SpawnSession { spec } => {
                let reply = self
                    .supervisor
                    .ask(EnsureSession { spec: spec.clone() })
                    .await
                    .map_err(|error| NodeError::Unreachable(error.to_string()))?;
                let info = reply.result.map_err(map_supervisor)?;
                RemoteCommandResult::SessionCreated {
                    session_id: info.session_id,
                }
            }
            RemoteCommand::StopSession { session_id } => {
                self.supervisor
                    .ask(ArchiveSession {
                        session_id: session_id.clone(),
                    })
                    .await
                    .map_err(|error| NodeError::Unreachable(error.to_string()))?;
                RemoteCommandResult::SessionStopped {
                    session_id: session_id.clone(),
                }
            }
            RemoteCommand::EnqueueTurn { session_id, turn } => {
                let handle = self.handle(session_id).await?;
                match handle.enqueue(turn.clone()).await {
                    Ok(accepted) => RemoteCommandResult::Enqueued { accepted },
                    Err(SessionHandleError::EnqueueRejected(rejected)) => {
                        RemoteCommandResult::EnqueueRejected { rejected }
                    }
                    Err(error) => return Err(NodeError::Rejected(error.to_string())),
                }
            }
            RemoteCommand::Cancel {
                session_id,
                turn_id,
                reason,
            } => {
                let handle = self.handle(session_id).await?;
                let ack = handle
                    .cancel(turn_id.clone(), *reason)
                    .await
                    .map_err(|error| NodeError::Rejected(error.to_string()))?;
                RemoteCommandResult::Cancelled { ack }
            }
            RemoteCommand::ResolveApproval {
                session_id,
                approval_id,
                decision,
                reason,
            } => {
                let handle = self.handle(session_id).await?;
                let ack = handle
                    .resolve_approval(approval_id.clone(), *decision, reason.clone())
                    .await
                    .map_err(|error| NodeError::Rejected(error.to_string()))?;
                RemoteCommandResult::ApprovalResolved { ack }
            }
            RemoteCommand::Query { session_id } => {
                let handle = self.handle(session_id).await?;
                let snapshot = handle
                    .query()
                    .await
                    .map_err(|error| NodeError::Rejected(error.to_string()))?;
                RemoteCommandResult::Snapshot { snapshot }
            }
            RemoteCommand::ReadEvents {
                session_id,
                from_seq,
                limit,
            } => {
                let limit = if *limit == 0 { 64 } else { (*limit).min(256) };
                let events = self
                    .log
                    .read_from(session_id, *from_seq)
                    .await
                    .map_err(|error| NodeError::Internal(error.to_string()))?
                    .into_iter()
                    .take(limit)
                    .collect();
                RemoteCommandResult::Events { events }
            }
        };
        let ack = RemoteCommandAck {
            command_id: envelope.command_id.clone(),
            result,
        };
        if cacheable {
            self.commands
                .lock()
                .await
                .insert(ack.command_id.clone(), ack.clone());
        }
        Ok(ack)
    }

    async fn deliver(&self, batch: &EventBatch) -> Result<EventAck, NodeError> {
        self.sink.deliver(batch).await
    }

    async fn heartbeat(&self, _node_id: &NodeId, at_ms: u64) -> Result<HeartbeatAck, NodeError> {
        // 远端时间不可信：以本地时钟为主，只允许 at_ms 更晚。
        let now = self.clock.now_ms().max(at_ms);
        Ok(HeartbeatAck {
            accepted: true,
            lease_until_ms: now.saturating_add(self.lease_ms),
        })
    }
}

fn map_supervisor(error: SupervisorError) -> NodeError {
    match error {
        SupervisorError::Draining => NodeError::Rejected("supervisor is draining".to_owned()),
        SupervisorError::Agent(error) => NodeError::Rejected(error.to_string()),
        SupervisorError::SessionNotFound(id) => {
            NodeError::Rejected(format!("session {id} missing"))
        }
        other => NodeError::Internal(other.to_string()),
    }
}

#[cfg(test)]
#[path = "service_test.rs"]
mod tests;
