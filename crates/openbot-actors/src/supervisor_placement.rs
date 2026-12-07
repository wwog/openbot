//! Supervisor 的跨进程 placement：显式注册节点并把 SpawnSession 委派给远端。
//! 负责 command_id 幂等、client_key 幂等与远端 session 摘要缓存；不代理 turn/审批。
//! 远端 session 目前只做控制面可见；事件/命令通道仍由该节点自己的入口处理。

use std::sync::Arc;

use kameo::message::{Context, Message};
use kameo::reply::DelegatedReply;
use openbot_core::{CommandId, NodeId, SessionId, SessionSpec, SessionStatus};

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
        if let Some(client_key) = &msg.spec.client_key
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

        let key = match &msg.spec.client_key {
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
        let spec = msg.spec;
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
                        status: SessionStatus::Active,
                        cwd: spec.cwd.clone(),
                        created_at_ms: clock.now_ms(),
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
        let waiters = self.pending_remote.remove(&msg.key).unwrap_or_default();
        match msg.result {
            Ok(mut info) => {
                info.node = Some(msg.node);
                if let Some(client_key) = msg.client_key {
                    self.client_keys.insert(client_key, info.session_id.clone());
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
