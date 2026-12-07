use openbot_core::{ClientMsgId, EventPayload, SessionId, SessionStreamEvent, TraceId};

use super::*;

fn durable(seq: u64) -> EventEnvelope {
    EventEnvelope::new(
        SessionId::from_string("sess_1"),
        seq,
        TraceId::from_string("trace_1"),
        1,
        None,
        EventPayload::UserInput {
            client_msg_id: ClientMsgId::from_string("cmsg_1"),
            parts: vec![],
        },
    )
}

#[tokio::test]
async fn durable_and_ephemeral_share_one_stream() {
    let bus = EventBus::new(16);
    let mut rx = bus.subscribe();
    assert!(bus.publish_durable(durable(1)));
    assert!(bus.publish_ephemeral(EphemeralEvent::Status {
        session_id: SessionId::from_string("sess_1"),
        turn_id: openbot_core::TurnId::from_string("turn_1"),
        state: openbot_core::TurnState::Sampling,
        message: "thinking".to_owned(),
        can_cancel: true,
    }));
    assert!(matches!(
        rx.recv().await.expect("durable"),
        SessionStreamEvent::Durable { .. }
    ));
    assert!(matches!(
        rx.recv().await.expect("ephemeral"),
        SessionStreamEvent::Ephemeral { .. }
    ));
}

#[tokio::test]
async fn no_subscribers_is_not_an_error() {
    let bus = EventBus::default();
    assert!(!bus.publish_durable(durable(1)));
}

#[tokio::test]
async fn slow_subscriber_lags_without_blocking_publisher() {
    let bus = EventBus::new(16);
    let mut rx = bus.subscribe();
    for seq in 1..=100 {
        assert!(bus.publish_durable(durable(seq)));
    }
    let mut lagged = false;
    loop {
        match rx.try_recv() {
            Ok(_) => continue,
            Err(broadcast::error::TryRecvError::Lagged(skipped)) => {
                assert!(skipped > 0);
                lagged = true;
                break;
            }
            Err(broadcast::error::TryRecvError::Empty) => break,
            Err(broadcast::error::TryRecvError::Closed) => break,
        }
    }
    assert!(
        lagged,
        "publisher must outrun a subscriber that is not reading"
    );
}
