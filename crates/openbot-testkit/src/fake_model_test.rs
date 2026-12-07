use openbot_model::{ModelEvent, ModelProvider, ModelRequest};
use tokio_util::sync::CancellationToken;

use super::*;

#[tokio::test]
async fn completed_exchange_yields_started_then_completed() {
    let provider = FakeModelProvider::single_text("hello");
    let cancel = CancellationToken::new();
    let events = collect_events(
        provider
            .stream(ModelRequest::default(), cancel)
            .await
            .expect("stream"),
    )
    .await;
    assert!(matches!(events.first(), Some(ModelEvent::Started { .. })));
    assert!(matches!(events.last(), Some(ModelEvent::Completed { .. })));
    assert_eq!(provider.requests().len(), 1);
}

#[tokio::test]
async fn preflight_error_is_returned_not_streamed() {
    let provider = FakeModelProvider::new(
        fake_capabilities(),
        vec![FakeExchange::PreflightError(ModelError::new(
            ModelErrorKind::Auth,
            ErrorPhase::Preflight,
            "no key",
        ))],
    );
    let cancel = CancellationToken::new();
    let error = match provider.stream(ModelRequest::default(), cancel).await {
        Ok(_) => panic!("must fail before stream"),
        Err(error) => error,
    };
    assert_eq!(error.kind, ModelErrorKind::Auth);
}

#[tokio::test]
async fn hang_waits_for_cancel_and_terminates_once() {
    let provider = FakeModelProvider::new(fake_capabilities(), vec![FakeExchange::Hang]);
    let cancel = CancellationToken::new();
    let stream = provider
        .stream(ModelRequest::default(), cancel.clone())
        .await
        .expect("stream");
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        cancel.cancel();
    });
    let events = tokio::time::timeout(std::time::Duration::from_secs(1), collect_events(stream))
        .await
        .expect("cancel must release the stream");
    assert_eq!(events.len(), 2);
    assert!(matches!(
        events[1],
        ModelEvent::Failed {
            error: ModelError {
                kind: ModelErrorKind::Cancelled,
                ..
            }
        }
    ));
}

#[tokio::test]
async fn stream_error_keeps_events_before_failure() {
    let provider = FakeModelProvider::new(
        fake_capabilities(),
        vec![FakeExchange::StreamError {
            before: vec![ModelEvent::Delta {
                item_index: 0,
                part_index: 0,
                channel: openbot_model::DeltaChannel::Text,
                text: "partial".to_owned(),
            }],
            error: ModelError::new(
                ModelErrorKind::Unavailable,
                ErrorPhase::Stream,
                "connection reset",
            ),
        }],
    );
    let events = collect_events(
        provider
            .stream(ModelRequest::default(), CancellationToken::new())
            .await
            .expect("stream"),
    )
    .await;
    assert_eq!(events.len(), 2);
    assert!(matches!(events[0], ModelEvent::Delta { .. }));
    assert!(matches!(events[1], ModelEvent::Failed { .. }));
}

#[tokio::test]
async fn requests_are_recorded_for_assertions() {
    let provider = FakeModelProvider::single_text("ok");
    let mut request = ModelRequest::default();
    request.items.push(openbot_model::ModelItem::user("ping"));
    let stream = provider
        .stream(request, CancellationToken::new())
        .await
        .expect("stream");
    collect_events(stream).await;
    let requests = provider.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].items.len(), 1);
}
