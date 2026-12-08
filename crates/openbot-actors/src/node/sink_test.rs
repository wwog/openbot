use openbot_core::{SessionId, TraceId};

use super::*;
use crate::node::peer::EventBatch;
use openbot_core::{EventPayload, TurnId, TurnUsage};

fn batch(from: u64, to: u64, terminal: bool) -> EventBatch {
    let session = SessionId::from_string("sess_sink");
    let events = (from..=to)
        .map(|seq| {
            let payload = if seq == to && terminal {
                EventPayload::TurnCompleted {
                    stop: openbot_model::StopReason::EndTurn,
                    usage: TurnUsage::default(),
                    final_text: "done".to_owned(),
                }
            } else {
                EventPayload::TurnStarted {
                    epoch: 1,
                    agent_version: 1,
                    model: "mock".to_owned(),
                    provider: Some("mock".to_owned()),
                }
            };
            openbot_core::EventEnvelope::new(
                session.clone(),
                seq,
                TraceId::from_string("trace"),
                seq,
                Some(TurnId::from_string("turn")),
                payload,
            )
        })
        .collect();
    EventBatch {
        subscription_id: 1,
        session_id: session,
        from_seq: from,
        to_seq: to,
        events,
        terminal,
    }
}

#[tokio::test]
async fn duplicate_batches_are_deduped_and_terminal_seen_once() {
    let sink = MemoryEventSink::new();
    let session = SessionId::from_string("sess_sink");
    sink.deliver(&batch(1, 2, false)).await.expect("first");
    sink.deliver(&batch(1, 2, false)).await.expect("duplicate");
    assert_eq!(sink.last_seq(&session).await, 2);
    assert_eq!(sink.events(&session).await.len(), 2);
    sink.deliver(&batch(3, 3, true)).await.expect("terminal");
    assert!(sink.terminal_seen(&session).await);
    sink.deliver(&batch(3, 3, true))
        .await
        .expect("dup terminal");
    assert_eq!(sink.events(&session).await.len(), 3);
}
