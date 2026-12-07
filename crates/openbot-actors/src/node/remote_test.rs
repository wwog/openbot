use std::sync::Arc;

use async_trait::async_trait;
use openbot_core::{EventEnvelope, EventPayload, NodeId, SessionId, TraceId};

use crate::node::remote::{
    KameoNodePeer, RemoteNodeService, bootstrap_remote, register_remote_node,
};
use crate::node::{
    EventAck, EventBatch, HeartbeatAck, NodeError, NodePeer, RemoteCommandAck,
    RemoteCommandEnvelope,
};

struct EchoService;

#[async_trait]
impl RemoteNodeService for EchoService {
    async fn execute(
        &self,
        _envelope: &RemoteCommandEnvelope,
    ) -> Result<RemoteCommandAck, NodeError> {
        Err(NodeError::Rejected("execute not used".to_owned()))
    }

    async fn deliver(&self, batch: &EventBatch) -> Result<EventAck, NodeError> {
        Ok(EventAck {
            subscription_id: batch.subscription_id,
            from_seq: batch.from_seq,
            to_seq: batch.to_seq,
        })
    }

    async fn heartbeat(&self, _node_id: &NodeId, at_ms: u64) -> Result<HeartbeatAck, NodeError> {
        Ok(HeartbeatAck {
            accepted: true,
            lease_until_ms: at_ms + 1_000,
        })
    }
}

#[tokio::test]
async fn kameo_remote_self_lookup_roundtrip() {
    let node_id = NodeId::from_string("remote_self");
    bootstrap_remote("/ip4/127.0.0.1/tcp/0").expect("bootstrap");
    register_remote_node(&node_id, Arc::new(EchoService))
        .await
        .expect("register");
    let peer = KameoNodePeer::new(node_id.clone());
    let ack = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        peer.heartbeat(&node_id, 1),
    )
    .await
    .expect("lookup timeout")
    .expect("heartbeat");
    assert!(ack.accepted);

    let session_id = SessionId::from_string("sess_remote");
    let batch = EventBatch {
        subscription_id: 7,
        session_id: session_id.clone(),
        from_seq: 1,
        to_seq: 1,
        events: vec![EventEnvelope::new(
            session_id,
            1,
            TraceId::from_string("trace"),
            1,
            None,
            EventPayload::SessionArchived,
        )],
        terminal: true,
    };
    let ack = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        peer.deliver(batch.clone()),
    )
    .await
    .expect("deliver timeout")
    .expect("deliver");
    assert_eq!(ack.subscription_id, 7);
    assert_eq!(ack.to_seq, 1);
}
