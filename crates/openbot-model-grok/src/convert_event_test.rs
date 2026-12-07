use super::*;
use xai_grok_sampler::{
    RequestId, SamplingChannel, SamplingErrorInfo, SamplingErrorKind, SamplingEvent,
};

#[test]
fn text_channel_maps_to_delta() {
    let event = SamplingEvent::ChannelToken {
        request_id: RequestId::from("r"),
        channel: SamplingChannel::Text,
        text: "hello".to_string(),
        chunk_index: 1,
    };
    let mapped = map_event(
        event,
        openbot_model::ModelProtocol::ChatCompletions,
        "m",
        false,
    )
    .unwrap();
    assert!(matches!(
        mapped,
        ModelEvent::Delta {
            channel: DeltaChannel::Text,
            ref text,
            ..
        } if text == "hello"
    ));
}

#[test]
fn reasoning_signature_maps_to_diagnostic() {
    let event = SamplingEvent::ReasoningCompleted {
        request_id: RequestId::from("r"),
        signature: "sig".to_string(),
    };
    let mapped = map_event(event, openbot_model::ModelProtocol::Messages, "m", false).unwrap();
    assert!(matches!(
        mapped,
        ModelEvent::Diagnostic {
            kind: DiagnosticKind::ReasoningSignature,
            ..
        }
    ));
}

#[test]
fn backend_tool_events_are_forwarded() {
    let started = SamplingEvent::BackendToolCallStarted {
        request_id: RequestId::from("r"),
        call_id: "call_1".to_string(),
        name: "web_search".to_string(),
    };
    let mapped = map_event(started, openbot_model::ModelProtocol::Responses, "m", false).unwrap();
    assert!(matches!(
        mapped,
        ModelEvent::BackendToolCallStarted { ref name, .. } if name == "web_search"
    ));

    let completed = SamplingEvent::BackendToolCallCompleted {
        request_id: RequestId::from("r"),
        call_id: "call_1".to_string(),
        name: "web_search".to_string(),
        result: Some(serde_json::json!({"sources": []})),
    };
    let mapped = map_event(
        completed,
        openbot_model::ModelProtocol::Responses,
        "m",
        false,
    )
    .unwrap();
    assert!(matches!(
        mapped,
        ModelEvent::BackendToolCallCompleted { ref name, .. } if name == "web_search"
    ));
}

#[test]
fn rate_limit_failure_keeps_retry_metadata_and_emitted_flag() {
    let event = SamplingEvent::Failed {
        request_id: RequestId::from("r"),
        error: SamplingErrorInfo {
            kind: SamplingErrorKind::RateLimited,
            status_code: Some(429),
            message: "rate limited".to_string(),
            is_retryable: true,
            retry_after_secs: Some(2),
            should_retry: None,
            error_code: None,
            model_metadata: None,
            empty_response_context: None,
            doom_loop_triggers: None,
            doom_loop_aborted_at_chunk: None,
            credential: Default::default(),
        },
    };
    let mapped = map_event(
        event,
        openbot_model::ModelProtocol::ChatCompletions,
        "m",
        true,
    )
    .unwrap();
    let ModelEvent::Failed { error } = mapped else {
        panic!("expected failed");
    };
    assert_eq!(error.kind, ModelErrorKind::RateLimit);
    assert_eq!(error.retry_after.unwrap().as_secs(), 2);
    assert!(error.emitted_output);
}
