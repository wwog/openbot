//! 远端 session 命令代理：把本地 gateway/A2A 的调用转成 NodePeer 命令。
//! 只代理入队/取消/审批/查询/事件；不搬运 token delta，不缓存会话状态。

use std::sync::Arc;

use openbot_core::{
    ApprovalDecision, ApprovalId, CancelReason, EventEnvelope, NodeId, SessionId, TurnId,
};

use super::peer::{NodeError, NodePeer, RemoteEnqueueOutcome};
use crate::session::{CancelAck, EnqueueTurn, ResolveAck, SessionSnapshot};

/// 指向某远端 session 的轻量客户端；克隆成本低。
#[derive(Clone)]
pub struct RemoteSessionClient {
    peer: Arc<dyn NodePeer>,
    node_id: NodeId,
    session_id: SessionId,
}

impl RemoteSessionClient {
    #[must_use]
    pub fn new(node_id: NodeId, session_id: SessionId, peer: Arc<dyn NodePeer>) -> Self {
        Self {
            peer,
            node_id,
            session_id,
        }
    }

    #[must_use]
    pub fn node_id(&self) -> &NodeId {
        &self.node_id
    }

    #[must_use]
    pub fn session_id(&self) -> &SessionId {
        &self.session_id
    }

    pub async fn enqueue(&self, turn: EnqueueTurn) -> Result<RemoteEnqueueOutcome, NodeError> {
        self.peer.enqueue(&self.session_id, turn).await
    }

    pub async fn cancel(
        &self,
        turn_id: Option<TurnId>,
        reason: Option<CancelReason>,
    ) -> Result<CancelAck, NodeError> {
        self.peer.cancel(&self.session_id, turn_id, reason).await
    }

    pub async fn resolve_approval(
        &self,
        approval_id: ApprovalId,
        decision: ApprovalDecision,
        reason: Option<String>,
    ) -> Result<ResolveAck, NodeError> {
        self.peer
            .resolve_approval(&self.session_id, approval_id, decision, reason)
            .await
    }

    pub async fn query(&self) -> Result<SessionSnapshot, NodeError> {
        self.peer.query(&self.session_id).await
    }

    pub async fn fetch_events(
        &self,
        from_seq: u64,
        limit: usize,
    ) -> Result<Vec<EventEnvelope>, NodeError> {
        self.peer
            .fetch_events(&self.session_id, from_seq, limit)
            .await
    }
}

impl std::fmt::Debug for RemoteSessionClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteSessionClient")
            .field("node_id", &self.node_id)
            .field("session_id", &self.session_id)
            .finish_non_exhaustive()
    }
}
