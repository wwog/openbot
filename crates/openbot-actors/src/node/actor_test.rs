use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use kameo::actor::{ActorRef, Spawn};
use openbot_core::{
    AgentId, AgentRef, Clock, CommandId, EventEnvelope, EventPayload, NodeId, SessionId,
    SessionSpec, TraceId, TurnId, TurnUsage,
};
use openbot_store::{MemorySessionLog, SessionLog};
use tokio::sync::Mutex;

use crate::bus::EventBus;
use crate::node::{
    EventAck, EventBatch, Heartbeat, HeartbeatAck, NodeActor, NodeConnectionState, NodeError,
    NodeInit, NodePeer, NodeStatus, RemoteCommand, RemoteCommandAck, RemoteCommandEnvelope,
    RemoteCommandResult, SessionEventSource, SubmitCommand, SubscribeToSession,
};

struct TestClock(AtomicU64);

impl TestClock {
    fn new(now: u64) -> Self {
        Self(AtomicU64::new(now))
    }

    fn advance(&self, delta: u64) {
        self.0.fetch_add(delta, Ordering::SeqCst);
    }
}

impl Clock for TestClock {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

struct FakePeer {
    heartbeat_fail: AtomicBool,
    deliver_failures: AtomicUsize,
    deliveries: Mutex<Vec<EventBatch>>,
    delivered: Mutex<HashSet<(SessionId, u64)>>,
    terminal_count: AtomicUsize,
    execute_cache: Mutex<HashMap<CommandId, RemoteCommandAck>>,
    execute_count: AtomicUsize,
    fail_ack_once: AtomicBool,
}

impl FakePeer {
    fn new() -> Self {
        Self {
            heartbeat_fail: AtomicBool::new(false),
            deliver_failures: AtomicUsize::new(0),
            deliveries: Mutex::new(Vec::new()),
            delivered: Mutex::new(HashSet::new()),
            terminal_count: AtomicUsize::new(0),
            execute_cache: Mutex::new(HashMap::new()),
            execute_count: AtomicUsize::new(0),
            fail_ack_once: AtomicBool::new(false),
        }
    }

    fn fail_heartbeat(&self) {
        self.heartbeat_fail.store(true, Ordering::SeqCst);
    }

    fn fail_deliveries(&self, count: usize) {
        self.deliver_failures.store(count, Ordering::SeqCst);
    }

    fn allow_deliveries(&self) {
        self.deliver_failures.store(0, Ordering::SeqCst);
    }

    async fn accepted_batches(&self) -> Vec<EventBatch> {
        self.deliveries.lock().await.clone()
    }
}

#[async_trait]
impl NodePeer for FakePeer {
    async fn heartbeat(&self, _node_id: &NodeId, at_ms: u64) -> Result<HeartbeatAck, NodeError> {
        if self.heartbeat_fail.load(Ordering::SeqCst) {
            return Err(NodeError::Unreachable("partition".to_owned()));
        }
        Ok(HeartbeatAck {
            accepted: true,
            lease_until_ms: at_ms + 5_000,
        })
    }

    async fn execute(
        &self,
        envelope: RemoteCommandEnvelope,
    ) -> Result<RemoteCommandAck, NodeError> {
        let mut cache = self.execute_cache.lock().await;
        if let Some(cached) = cache.get(&envelope.command_id) {
            if self.fail_ack_once.swap(false, Ordering::SeqCst) {
                return Err(NodeError::Unreachable("ack lost".to_owned()));
            }
            return Ok(cached.clone());
        }
        let result = match envelope.command {
            RemoteCommand::SpawnSession { .. } => RemoteCommandResult::SessionCreated {
                session_id: SessionId::from_string("sess_remote"),
            },
            RemoteCommand::StopSession { session_id } => {
                RemoteCommandResult::SessionStopped { session_id }
            }
            _ => RemoteCommandResult::Ok,
        };
        let ack = RemoteCommandAck {
            command_id: envelope.command_id,
            result,
        };
        cache.insert(ack.command_id.clone(), ack.clone());
        self.execute_count.fetch_add(1, Ordering::SeqCst);
        if self.fail_ack_once.swap(false, Ordering::SeqCst) {
            return Err(NodeError::Unreachable("ack lost".to_owned()));
        }
        Ok(ack)
    }

    async fn deliver(&self, batch: EventBatch) -> Result<EventAck, NodeError> {
        if self.deliver_failures.load(Ordering::SeqCst) > 0 {
            self.deliver_failures.fetch_sub(1, Ordering::SeqCst);
            return Err(NodeError::Unreachable("partition".to_owned()));
        }
        {
            let mut delivered = self.delivered.lock().await;
            for event in &batch.events {
                if !delivered.insert((batch.session_id.clone(), event.seq)) {
                    // 重复批次已被 sink 去重，但仍 ack。
                }
            }
        }
        if batch.terminal {
            self.terminal_count.fetch_add(1, Ordering::SeqCst);
        }
        self.deliveries.lock().await.push(batch.clone());
        Ok(EventAck {
            subscription_id: batch.subscription_id,
            from_seq: batch.from_seq,
            to_seq: batch.to_seq,
        })
    }
}

struct Harness {
    actor: ActorRef<NodeActor>,
    peer: Arc<FakePeer>,
    log: Arc<MemorySessionLog>,
    bus: EventBus,
    clock: Arc<TestClock>,
    session_id: SessionId,
}

async fn harness() -> Harness {
    let peer = Arc::new(FakePeer::new());
    let log = Arc::new(MemorySessionLog::new());
    let bus = EventBus::default();
    let clock = Arc::new(TestClock::new(1_000));
    let session_id = SessionId::from_string("sess_node");
    let source = Arc::new(SessionEventSource::new(log.clone(), bus.clone()));
    let actor = NodeActor::spawn(NodeInit {
        node_id: NodeId::from_string("node_b"),
        peer: peer.clone(),
        source,
        clock: clock.clone(),
        lease_ms: 5_000,
    });
    Harness {
        actor,
        peer,
        log,
        bus,
        clock,
        session_id,
    }
}

fn event(seq: u64, payload: EventPayload) -> EventEnvelope {
    EventEnvelope::new(
        SessionId::from_string("sess_node"),
        seq,
        TraceId::from_string("trace_node"),
        1_000 + seq,
        Some(TurnId::from_string("turn_node")),
        payload,
    )
}

async fn seed_terminal(harness: &Harness) {
    harness
        .log
        .append(
            &harness.session_id,
            &[
                event(
                    1,
                    EventPayload::TurnQueued {
                        kind: openbot_core::TurnKind::AgentRun,
                    },
                ),
                event(
                    2,
                    EventPayload::TurnStarted {
                        epoch: 1,
                        agent_version: 1,
                        model: "mock".to_owned(),
                        provider: Some("mock".to_owned()),
                    },
                ),
                event(
                    3,
                    EventPayload::TurnCompleted {
                        stop: openbot_model::StopReason::EndTurn,
                        usage: TurnUsage::default(),
                        final_text: "done".to_owned(),
                    },
                ),
            ],
        )
        .await
        .expect("seed");
}

#[tokio::test]
async fn heartbeat_sets_ready_and_lease_expiry_becomes_unreachable() {
    let harness = harness().await;
    let snapshot = harness.actor.ask(Heartbeat).await.expect("heartbeat");
    assert_eq!(snapshot.state, NodeConnectionState::Ready);
    harness.clock.advance(6_000);
    let snapshot = harness.actor.ask(NodeStatus).await.expect("status");
    assert_eq!(snapshot.state, NodeConnectionState::Unreachable);

    harness.peer.fail_heartbeat();
    assert!(harness.actor.ask(Heartbeat).await.is_err());
    let snapshot = harness.actor.ask(NodeStatus).await.expect("status");
    assert_eq!(snapshot.state, NodeConnectionState::Unreachable);
    harness.actor.stop_gracefully().await.expect("stop");
}

#[tokio::test]
async fn command_retry_is_idempotent_after_lost_ack() {
    let harness = harness().await;
    harness.actor.ask(Heartbeat).await.expect("heartbeat");
    let envelope = RemoteCommandEnvelope {
        command_id: CommandId::from_string("cmd_1"),
        command: RemoteCommand::SpawnSession {
            spec: SessionSpec::new(
                AgentRef::new(AgentId::from_string("coder"), 1),
                "/tmp".into(),
            ),
        },
    };
    harness.peer.fail_ack_once.store(true, Ordering::SeqCst);
    let first = harness.actor.ask(SubmitCommand(envelope.clone())).await;
    assert!(first.is_err());
    harness.actor.ask(Heartbeat).await.expect("heartbeat again");
    let second = harness
        .actor
        .ask(SubmitCommand(envelope.clone()))
        .await
        .expect("submit result");
    let third = harness
        .actor
        .ask(SubmitCommand(envelope))
        .await
        .expect("submit result");
    assert_eq!(second, third);
    assert_eq!(harness.peer.execute_count.load(Ordering::SeqCst), 1);
    harness.actor.stop_gracefully().await.expect("stop");
}

#[tokio::test]
async fn subscription_delivers_terminal_batch_with_retry() {
    let harness = harness().await;
    harness.actor.ask(Heartbeat).await.expect("heartbeat");
    seed_terminal(&harness).await;
    harness.peer.fail_deliveries(2);
    let ack = harness
        .actor
        .ask(SubscribeToSession {
            session_id: harness.session_id.clone(),
            from_seq: 0,
        })
        .await
        .expect("subscribe");
    assert_eq!(ack.subscription_id, 1);

    for _ in 0..500 {
        if harness.peer.terminal_count.load(Ordering::SeqCst) == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let batches = harness.peer.accepted_batches().await;
    assert_eq!(batches.len(), 1, "only the acked batch is recorded");
    assert_eq!(batches[0].events.len(), 3);
    assert!(batches[0].terminal);
    assert_eq!(
        batches[0]
            .events
            .iter()
            .map(|event| event.seq)
            .collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    assert_eq!(harness.peer.terminal_count.load(Ordering::SeqCst), 1);
    let snapshot = harness.actor.ask(NodeStatus).await.expect("status");
    assert_eq!(snapshot.state, NodeConnectionState::Ready);
    harness.actor.stop_gracefully().await.expect("stop");
}

#[tokio::test]
async fn partition_marks_unreachable_and_terminal_survives_recovery() {
    let harness = harness().await;
    harness.actor.ask(Heartbeat).await.expect("heartbeat");
    seed_terminal(&harness).await;
    harness.peer.fail_deliveries(1_000);
    harness
        .actor
        .ask(SubscribeToSession {
            session_id: harness.session_id.clone(),
            from_seq: 0,
        })
        .await
        .expect("subscribe");

    for _ in 0..500 {
        let snapshot = harness.actor.ask(NodeStatus).await.expect("status");
        if snapshot.state == NodeConnectionState::Unreachable {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let snapshot = harness.actor.ask(NodeStatus).await.expect("status");
    assert_eq!(snapshot.state, NodeConnectionState::Unreachable);

    harness.peer.allow_deliveries();
    for _ in 0..500 {
        if harness.peer.terminal_count.load(Ordering::SeqCst) == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(harness.peer.terminal_count.load(Ordering::SeqCst), 1);
    let batches = harness.peer.accepted_batches().await;
    assert!(batches.last().expect("terminal batch").terminal);
    let snapshot = harness.actor.ask(NodeStatus).await.expect("status");
    assert_eq!(snapshot.state, NodeConnectionState::Ready);
    harness.actor.stop_gracefully().await.expect("stop");
}

#[tokio::test]
async fn live_subscription_delivers_terminal_once() {
    let harness = harness().await;
    harness.actor.ask(Heartbeat).await.expect("heartbeat");
    harness
        .actor
        .ask(SubscribeToSession {
            session_id: harness.session_id.clone(),
            from_seq: 0,
        })
        .await
        .expect("subscribe");
    // 给 forwarder 一个读空 log 的机会，再发实时事件。
    tokio::time::sleep(Duration::from_millis(50)).await;
    harness.bus.publish_durable(event(
        1,
        EventPayload::TurnStarted {
            epoch: 1,
            agent_version: 1,
            model: "mock".to_owned(),
            provider: Some("mock".to_owned()),
        },
    ));
    harness.bus.publish_durable(event(
        2,
        EventPayload::TurnCompleted {
            stop: openbot_model::StopReason::EndTurn,
            usage: TurnUsage::default(),
            final_text: "live done".to_owned(),
        },
    ));
    for _ in 0..500 {
        if harness.peer.terminal_count.load(Ordering::SeqCst) == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(harness.peer.terminal_count.load(Ordering::SeqCst), 1);
    let batches = harness.peer.accepted_batches().await;
    assert!(batches.iter().any(|batch| batch.terminal));
    harness.actor.stop_gracefully().await.expect("stop");
}
