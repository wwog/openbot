//! RemoteNodeService 的 Supervisor 实现：远端 Spawn/Stop 命令与 EventSink 交付。
//! 负责 command_id 幂等缓存、把 session 生命周期委托给 Supervisor。
//! 不执行模型/工具；事件落点由注入的 EventSink 决定。

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use openbot_core::{Clock, CommandId, EventEnvelope, NodeId, SessionId};
use tokio::sync::Mutex;

use crate::supervisor::{ArchiveSession, EnsureSession, SupervisorActor, SupervisorError};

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
    commands: Mutex<HashMap<CommandId, RemoteCommandAck>>,
}

impl SupervisorNodeService {
    #[must_use]
    pub fn new(
        supervisor: kameo::actor::ActorRef<SupervisorActor>,
        clock: Arc<dyn Clock>,
        lease_ms: u64,
        sink: Arc<dyn EventSink>,
    ) -> Self {
        Self {
            supervisor,
            clock,
            lease_ms,
            sink,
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
}

#[async_trait]
impl RemoteNodeService for SupervisorNodeService {
    async fn execute(
        &self,
        envelope: &RemoteCommandEnvelope,
    ) -> Result<RemoteCommandAck, NodeError> {
        if let Some(cached) = self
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
        };
        let ack = RemoteCommandAck {
            command_id: envelope.command_id.clone(),
            result,
        };
        self.commands
            .lock()
            .await
            .insert(ack.command_id.clone(), ack.clone());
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
