use std::sync::Arc;

use futures_util::StreamExt;
use openbot_core::{EventPayload, TraceId};
use openbot_store::MemorySessionLog;

use super::*;

fn session() -> SessionId {
    SessionId::from_string("sess_sse")
}

fn envelope(seq: u64) -> EventEnvelope {
    EventEnvelope::new(
        session(),
        seq,
        TraceId::from_string("trace_1"),
        1_000 + seq,
        None,
        EventPayload::SessionArchived,
    )
}

async fn collect(stream: EventStream) -> Vec<Result<Event, Infallible>> {
    stream.collect().await
}

#[tokio::test]
async fn replay_is_sent_before_the_stream_closes() {
    let log = Arc::new(MemorySessionLog::new());
    log.append(&session(), &[envelope(1), envelope(2)])
        .await
        .expect("seed");
    let bus = EventBus::new(16);
    let stream = session_stream(log, bus.clone(), session(), 0)
        .await
        .expect("stream");
    drop(bus);
    let events = collect(stream).await;
    assert_eq!(events.len(), 2);
    assert!(events.iter().all(Result::is_ok));
}

#[tokio::test]
async fn from_seq_is_inclusive_of_the_next_event() {
    let log = Arc::new(MemorySessionLog::new());
    log.append(&session(), &[envelope(1), envelope(2), envelope(3)])
        .await
        .expect("seed");
    let bus = EventBus::new(16);
    let stream = session_stream(log, bus.clone(), session(), 2)
        .await
        .expect("stream");
    drop(bus);
    assert_eq!(collect(stream).await.len(), 1);
}

#[tokio::test]
async fn live_durable_event_is_forwarded_once() {
    let log = Arc::new(MemorySessionLog::new());
    let bus = EventBus::new(16);
    let stream = session_stream(log, bus.clone(), session(), 0)
        .await
        .expect("stream");
    assert!(bus.publish_durable(envelope(1)));
    drop(bus);
    let events = collect(stream).await;
    assert_eq!(events.len(), 1);
    assert!(events[0].is_ok());
}

#[tokio::test]
async fn lagged_subscriber_gets_a_lagged_frame_and_stops() {
    let log = Arc::new(MemorySessionLog::new());
    let bus = EventBus::new(16);
    let stream = session_stream(log, bus.clone(), session(), 0)
        .await
        .expect("stream");
    for seq in 1..=100 {
        bus.publish_durable(envelope(seq));
    }
    drop(bus);
    let events = collect(stream).await;
    assert_eq!(events.len(), 1, "lagged must close after one control frame");
}
