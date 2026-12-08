//! Supervisor 的跨进程 placement：显式注册节点、委派 SpawnSession，并维护本地镜像。
//! 负责 command_id/client_key 幂等、远端事件轮询镜像与摘要状态同步；
//! 命令代理在 node/client.rs，session 句柄在 session/handle.rs。

use std::sync::Arc;
use std::time::Duration;

use kameo::actor::ActorRef;
use kameo::message::{Context, Message};
use kameo::reply::DelegatedReply;
use openbot_core::{CommandId, EventPayload, NodeId, SessionId, SessionSpec, SessionStatus};
use tokio_util::sync::CancellationToken;

use crate::node::{NodePeer, RemoteCommand, RemoteCommandEnvelope, RemoteCommandResult};

use super::{EnsureSessionReply, SessionInfo, SupervisorActor, SupervisorError};

/// 显式注册/替换一个远端 placement 节点。
#[derive(Clone)]
pub struct RegisterNode {
    pub node_id: NodeId,
    pub peer: Arc<dyn NodePeer>,
}

/// 只在指定远端节点创建/复用 session；本地 placement 使用 `EnsureSession`。
#[derive(Clone, Debug)]
pub struct EnsureSessionOnNode {
    pub spec: SessionSpec,
    pub node: NodeId,
}

struct RemoteEnsureDone {
    key: String,
    client_key: Option<String>,
    node: NodeId,
    result: Result<SessionInfo, SupervisorError>,
}

impl Message<RegisterNode> for SupervisorActor {
    type Reply = ();

    async fn handle(
        &mut self,
        msg: RegisterNode,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.nodes.insert(msg.node_id, msg.peer);
    }
}

impl Message<EnsureSessionOnNode> for SupervisorActor {
    type Reply = DelegatedReply<EnsureSessionReply>;

    async fn handle(
        &mut self,
        msg: EnsureSessionOnNode,
        ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if self.draining {
            return ctx.reply(EnsureSessionReply {
                result: Err(SupervisorError::Draining),
            });
        }
        let mut spec = msg.spec;
        if spec.model.is_none() {
            spec.model = self.deps.providers.default_model();
        }
        if let Some(client_key) = &spec.client_key
            && let Some(session_id) = self.client_keys.get(client_key).cloned()
        {
            return match self.infos.get(&session_id).cloned() {
                Some(info) => ctx.reply(EnsureSessionReply { result: Ok(info) }),
                None => ctx.reply(EnsureSessionReply {
                    result: Err(SupervisorError::Internal(
                        "client key points to a missing session".to_owned(),
                    )),
                }),
            };
        }
        let Some(peer) = self.nodes.get(&msg.node).cloned() else {
            return ctx.reply(EnsureSessionReply {
                result: Err(SupervisorError::NodeNotConfigured(msg.node.clone())),
            });
        };

        let key = match &spec.client_key {
            Some(client_key) => format!("remote:{}:{client_key}", msg.node),
            None => format!("remote:{}:{}", msg.node, SessionId::generate()),
        };
        if self.pending_remote.contains_key(&key) {
            let (delegated, sender) = ctx.reply_sender();
            if let Some(sender) = sender {
                self.pending_remote
                    .get_mut(&key)
                    .expect("pending remote key exists")
                    .push(sender);
            }
            return delegated;
        }
        self.pending_remote.insert(key.clone(), Vec::new());
        let (delegated, sender) = ctx.reply_sender();
        if let Some(sender) = sender {
            self.pending_remote
                .get_mut(&key)
                .expect("pending remote key exists")
                .push(sender);
        }

        let actor = ctx.actor_ref().clone();
        let node = msg.node;
        let clock = self.deps.clock.clone();
        let client_key = spec.client_key.clone();
        tokio::spawn(async move {
            let envelope = RemoteCommandEnvelope {
                command_id: CommandId::generate(),
                command: RemoteCommand::SpawnSession { spec: spec.clone() },
            };
            let result = match peer.execute(envelope).await {
                Ok(ack) => match ack.result {
                    RemoteCommandResult::SessionCreated { session_id } => Ok(SessionInfo {
                        session_id,
                        agent: spec.agent.clone(),
                        status: SessionStatus::Idle,
                        model: spec.model.clone(),
                        cwd: spec.cwd.clone(),
                        created_at_ms: clock.now_ms(),
                        name: spec.name.clone(),
                        project_id: spec.project_id.clone(),
                        owner: spec.owner.clone(),
                        node: Some(node.clone()),
                    }),
                    other => Err(SupervisorError::Node(format!(
                        "unexpected placement result: {other:?}"
                    ))),
                },
                Err(error) => Err(SupervisorError::Node(error.to_string())),
            };
            let _ = actor
                .tell(RemoteEnsureDone {
                    key,
                    client_key,
                    node,
                    result,
                })
                .await;
        });
        delegated
    }
}

impl Message<RemoteEnsureDone> for SupervisorActor {
    type Reply = ();

    async fn handle(
        &mut self,
        msg: RemoteEnsureDone,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let self_ref = _ctx.actor_ref().clone();
        let waiters = self.pending_remote.remove(&msg.key).unwrap_or_default();
        match msg.result {
            Ok(mut info) => {
                let node = msg.node.clone();
                info.node = Some(node.clone());
                if let Some(client_key) = msg.client_key {
                    self.client_keys.insert(client_key, info.session_id.clone());
                }
                if let Some(peer) = self.nodes.get(&node).cloned() {
                    let cancel = spawn_remote_mirror(
                        peer,
                        info.session_id.clone(),
                        self.deps.log.clone(),
                        self.deps.bus.clone(),
                        self_ref.clone(),
                    );
                    self.remote_mirrors.insert(info.session_id.clone(), cancel);
                }
                self.infos.insert(info.session_id.clone(), info.clone());
                for waiter in waiters {
                    waiter.send(EnsureSessionReply {
                        result: Ok(info.clone()),
                    });
                }
            }
            Err(error) => {
                for waiter in waiters {
                    waiter.send(EnsureSessionReply {
                        result: Err(error.clone()),
                    });
                }
            }
        }
    }
}

impl SupervisorActor {
    /// 远端 session 的归档：标记摘要并尽力发送 StopSession；本地 session 返回 false。
    pub(super) fn archive_remote_session(&mut self, session_id: &SessionId) -> bool {
        let Some(node) = self
            .infos
            .get(session_id)
            .and_then(|info| info.node.clone())
        else {
            return false;
        };
        if let Some(cancel) = self.remote_mirrors.remove(session_id) {
            cancel.cancel();
        }
        if let Some(info) = self.infos.get_mut(session_id) {
            info.status = SessionStatus::Archived;
        }
        self.client_keys.retain(|_, mapped| mapped != session_id);
        if let Some(peer) = self.nodes.get(&node).cloned() {
            let session_id = session_id.clone();
            tokio::spawn(async move {
                let envelope = RemoteCommandEnvelope {
                    command_id: CommandId::generate(),
                    command: RemoteCommand::StopSession { session_id },
                };
                if let Err(error) = peer.execute(envelope).await {
                    tracing::warn!(%error, "failed to stop remote session");
                }
            });
        }
        true
    }
}

/// 镜像批次触发的状态同步；只更新远端 session 的本地摘要。
struct RemoteStatusChanged {
    session_id: SessionId,
    status: SessionStatus,
}

impl Message<RemoteStatusChanged> for SupervisorActor {
    type Reply = ();

    async fn handle(
        &mut self,
        msg: RemoteStatusChanged,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let Some(info) = self.infos.get_mut(&msg.session_id) else {
            return;
        };
        if info.node.is_none() {
            return;
        }
        info.status = msg.status;
    }
}

/// 从按 seq 排序的事件推导 session 摘要状态；无状态事件返回 None。
fn mirrored_status(events: &[openbot_core::EventEnvelope]) -> Option<SessionStatus> {
    events.iter().fold(None, |status, event| {
        let next = match event.payload {
            EventPayload::TurnStarted { .. } => Some(SessionStatus::Active),
            EventPayload::TurnCompleted { .. }
            | EventPayload::TurnFailed { .. }
            | EventPayload::TurnCancelled { .. }
            | EventPayload::TurnInterrupted { .. } => Some(SessionStatus::Idle),
            EventPayload::SessionArchived => Some(SessionStatus::Archived),
            _ => None,
        };
        next.or(status)
    })
}

/// 轮询远端 durable 事件并镜像到本地 log/bus，使 gateway/A2A 的本地读取路径可用。
fn spawn_remote_mirror(
    peer: Arc<dyn NodePeer>,
    session_id: SessionId,
    log: Arc<dyn openbot_store::SessionLog>,
    bus: crate::bus::EventBus,
    supervisor: ActorRef<SupervisorActor>,
) -> CancellationToken {
    let cancel = CancellationToken::new();
    let token = cancel.clone();
    tokio::spawn(async move {
        let mut next = match log.read_from(&session_id, 1).await {
            Ok(events) => events.last().map_or(1, |event| event.seq.saturating_add(1)),
            Err(_) => 1,
        };
        loop {
            if token.is_cancelled() {
                return;
            }
            match peer.fetch_events(&session_id, next, 64).await {
                Ok(events) if events.is_empty() => {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                Ok(events) => {
                    let events = events
                        .into_iter()
                        .filter(|event| event.seq >= next)
                        .collect::<Vec<_>>();
                    if events.is_empty() {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        continue;
                    }
                    if let Err(error) = log.append(&session_id, &events).await {
                        tracing::warn!(%error, %session_id, "remote event mirror append failed");
                        // 重新对齐本地 seq，避免永久卡在 gap。
                        next = match log.read_from(&session_id, 1).await {
                            Ok(local) => {
                                local.last().map_or(1, |event| event.seq.saturating_add(1))
                            }
                            Err(_) => next,
                        };
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        continue;
                    }
                    let status = mirrored_status(&events);
                    let archived = events
                        .iter()
                        .any(|event| matches!(event.payload, EventPayload::SessionArchived));
                    if let Some(status) = status {
                        let _ = supervisor
                            .tell(RemoteStatusChanged {
                                session_id: session_id.clone(),
                                status,
                            })
                            .await;
                    }
                    for event in events {
                        next = event.seq.saturating_add(1);
                        let _ = bus.publish_durable(event);
                    }
                    if archived {
                        return;
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, %session_id, "remote event mirror fetch failed");
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            }
        }
    });
    cancel
}
