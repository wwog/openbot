//! kameo remote 适配：远端 NodeActor 的 wire actor 与 `NodePeer` 实现。
//! 消息带稳定 remote id；命令仍以 command_id 幂等，事件批次以 seq 去重。
//! 不包含 peer allowlist/加密策略；部署层负责传输安全。

use std::sync::Arc;

use async_trait::async_trait;
use kameo::actor::{Actor, ActorRef, RemoteActorRef, Spawn};
use kameo::message::{Context, Message};
use kameo::remote::RemoteActor;
use openbot_core::NodeId;
use serde::{Deserialize, Serialize};

use super::peer::{
    EventAck, EventBatch, HeartbeatAck, NodeError, NodePeer, RemoteCommandAck,
    RemoteCommandEnvelope,
};

/// 远端 Node 的服务端口；由部署层实现（通常包 Supervisor/Session）。
#[async_trait]
pub trait RemoteNodeService: Send + Sync {
    async fn execute(
        &self,
        envelope: &RemoteCommandEnvelope,
    ) -> Result<RemoteCommandAck, NodeError>;
    async fn deliver(&self, batch: &EventBatch) -> Result<EventAck, NodeError>;
    async fn heartbeat(&self, node_id: &NodeId, at_ms: u64) -> Result<HeartbeatAck, NodeError>;
}

/// 远端 wire 错误；保留分类供调用方映射。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RemoteWireError {
    #[error("node unreachable: {0}")]
    Unreachable(String),
    #[error("node rejected: {0}")]
    Rejected(String),
    #[error("node internal error: {0}")]
    Internal(String),
}

impl From<NodeError> for RemoteWireError {
    fn from(error: NodeError) -> Self {
        match error {
            NodeError::Unreachable(message) => Self::Unreachable(message),
            NodeError::Rejected(message) => Self::Rejected(message),
            NodeError::Internal(message) => Self::Internal(message),
        }
    }
}

/// 执行命令请求。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteExecuteRequest {
    pub envelope: RemoteCommandEnvelope,
}

/// 事件批次请求。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteDeliverRequest {
    pub batch: EventBatch,
}

/// 心跳请求。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct RemoteHeartbeatRequest {
    pub at_ms: u64,
}

/// 远端 NodeActor；每个节点注册名 `node/{node_id}`。
pub struct RemoteNodeActor {
    service: Arc<dyn RemoteNodeService>,
}

impl Actor for RemoteNodeActor {
    type Args = Arc<dyn RemoteNodeService>;
    type Error = std::convert::Infallible;

    async fn on_start(
        service: Self::Args,
        _actor_ref: ActorRef<Self>,
    ) -> Result<Self, Self::Error> {
        Ok(Self { service })
    }
}

impl RemoteActor for RemoteNodeActor {
    const REMOTE_ID: &'static str = "openbot.node";
}

#[kameo::remote_message("openbot.node.execute")]
impl Message<RemoteExecuteRequest> for RemoteNodeActor {
    type Reply = Result<RemoteCommandAck, RemoteWireError>;

    async fn handle(
        &mut self,
        msg: RemoteExecuteRequest,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.service
            .execute(&msg.envelope)
            .await
            .map_err(RemoteWireError::from)
    }
}

#[kameo::remote_message("openbot.node.deliver")]
impl Message<RemoteDeliverRequest> for RemoteNodeActor {
    type Reply = Result<EventAck, RemoteWireError>;

    async fn handle(
        &mut self,
        msg: RemoteDeliverRequest,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.service
            .deliver(&msg.batch)
            .await
            .map_err(RemoteWireError::from)
    }
}

#[kameo::remote_message("openbot.node.heartbeat")]
impl Message<RemoteHeartbeatRequest> for RemoteNodeActor {
    type Reply = Result<HeartbeatAck, RemoteWireError>;

    async fn handle(
        &mut self,
        msg: RemoteHeartbeatRequest,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        // wire 请求不携带 node id；service 可只校验租约。
        self.service
            .heartbeat(&NodeId::from_string("peer"), msg.at_ms)
            .await
            .map_err(RemoteWireError::from)
    }
}

/// 启动 kameo remote swarm；返回本节点 PeerId 字符串。
pub fn bootstrap_remote(addr: &str) -> Result<String, String> {
    kameo::remote::bootstrap_on(addr)
        .map(|peer| peer.to_string())
        .map_err(|error| error.to_string())
}

/// 注册远端 NodeActor；启动前必须已 bootstrap_remote。
pub async fn register_remote_node(
    node_id: &NodeId,
    service: Arc<dyn RemoteNodeService>,
) -> Result<ActorRef<RemoteNodeActor>, String> {
    let actor = RemoteNodeActor::spawn(service);
    actor
        .register(format!("node/{node_id}"))
        .await
        .map_err(|error| error.to_string())?;
    Ok(actor)
}

/// 通过 lookup 访问远端 NodeActor 的 `NodePeer`。
#[derive(Clone, Debug)]
pub struct KameoNodePeer {
    pub node_id: NodeId,
}

impl KameoNodePeer {
    #[must_use]
    pub fn new(node_id: NodeId) -> Self {
        Self { node_id }
    }

    async fn remote(&self) -> Result<RemoteActorRef<RemoteNodeActor>, NodeError> {
        RemoteActorRef::<RemoteNodeActor>::lookup(format!("node/{}", self.node_id))
            .await
            .map_err(|error| NodeError::Unreachable(error.to_string()))?
            .ok_or_else(|| NodeError::Unreachable(format!("node {} not found", self.node_id)))
    }
}

#[async_trait]
impl NodePeer for KameoNodePeer {
    async fn heartbeat(&self, _node_id: &NodeId, at_ms: u64) -> Result<HeartbeatAck, NodeError> {
        let remote = self.remote().await?;
        remote
            .ask(&RemoteHeartbeatRequest { at_ms })
            .await
            .map_err(|error| NodeError::Unreachable(error.to_string()))
    }

    async fn execute(
        &self,
        envelope: RemoteCommandEnvelope,
    ) -> Result<RemoteCommandAck, NodeError> {
        let remote = self.remote().await?;
        remote
            .ask(&RemoteExecuteRequest { envelope })
            .await
            .map_err(|error| NodeError::Unreachable(error.to_string()))
    }

    async fn deliver(&self, batch: EventBatch) -> Result<EventAck, NodeError> {
        let remote = self.remote().await?;
        remote
            .ask(&RemoteDeliverRequest { batch })
            .await
            .map_err(|error| NodeError::Unreachable(error.to_string()))
    }
}

#[cfg(test)]
#[path = "remote_test.rs"]
mod tests;
