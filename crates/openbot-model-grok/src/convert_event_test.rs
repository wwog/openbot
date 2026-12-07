use super::*;
use openbot_model::ModelProtocol;
use xai_grok_sampler::{
    RequestId, SamplingChannel, SamplingErrorInfo, SamplingErrorKind, SamplingEvent,
};
use xai_grok_sampling_types::ApiErrorCode;

fn mapper(protocol: ModelProtocol) -> EventMapper {
    EventMapper::new(protocol, "m")
}

fn channel_token(channel: SamplingChannel, text: &str) -> SamplingEvent {
    SamplingEvent::ChannelToken {
        request_id: RequestId::from("r"),
        channel,
        text: text.to_string(),
        chunk_index: 1,
    }
}

fn reasoning_completed(signature: &str) -> SamplingEvent {
    SamplingEvent::ReasoningCompleted {
        request_id: RequestId::from("r"),
        signature: signature.to_string(),
    }
}

fn delta_index(event: Option<ModelEvent>) -> u32 {
    match event {
        Some(ModelEvent::Delta { item_index, .. }) => item_index,
        other => panic!("expected delta, got {other:?}"),
    }
}

#[test]
fn text_channel_maps_to_delta() {
    let mapped = mapper(ModelProtocol::ChatCompletions)
        .map(channel_token(SamplingChannel::Text, "hello"), false)
        .unwrap();
    assert!(matches!(
        mapped,
        ModelEvent::Delta {
            item_index: 0,
            part_index: 0,
            channel: DeltaChannel::Text,
            ref text,
        } if text == "hello"
    ));
}

#[test]
fn reasoning_then_text_aligns_with_final_items() {
    let mut mapper = mapper(ModelProtocol::ChatCompletions);
    assert_eq!(
        delta_index(mapper.map(channel_token(SamplingChannel::Reasoning, "think"), false)),
        0
    );
    assert_eq!(
        delta_index(mapper.map(channel_token(SamplingChannel::Text, "answer"), false)),
        1
    );
}

#[test]
fn messages_reasoning_blocks_get_separate_indices() {
    let mut mapper = mapper(ModelProtocol::Messages);
    assert_eq!(
        delta_index(mapper.map(channel_token(SamplingChannel::Reasoning, "first"), false)),
        0
    );
    assert!(matches!(
        mapper.map(reasoning_completed("sig-1"), false),
        Some(ModelEvent::Diagnostic {
            kind: DiagnosticKind::ReasoningSignature,
            ..
        })
    ));
    // 第二个 thinking block 必须拿到新的 reasoning 序号。
    assert_eq!(
        delta_index(mapper.map(channel_token(SamplingChannel::Reasoning, "second"), false)),
        1
    );
    mapper.map(reasoning_completed("sig-2"), false);
    // narration 是刚结束块的展示副本，与它共用序号。
    assert_eq!(
        delta_index(mapper.map(channel_token(SamplingChannel::Narration, "progress"), false)),
        1
    );
    // 所有 reasoning 项都在 assistant 之前。
    assert_eq!(
        delta_index(mapper.map(channel_token(SamplingChannel::Text, "answer"), false)),
        2
    );
}

#[test]
fn reasoning_without_delta_still_occupies_final_item() {
    let mut mapper = mapper(ModelProtocol::Messages);
    // ContentBlockStart 自带的 thinking 文本不会发 delta；signature 证明终态仍有该项。
    mapper.map(reasoning_completed("sig"), false);
    assert_eq!(
        delta_index(mapper.map(channel_token(SamplingChannel::Text, "answer"), false)),
        1
    );
}

#[test]
fn backend_tool_before_text_shifts_assistant_index() {
    let mut mapper = mapper(ModelProtocol::Responses);
    let started = SamplingEvent::BackendToolCallStarted {
        request_id: RequestId::from("r"),
        call_id: "call_1".to_string(),
        name: "web_search".to_string(),
    };
    mapper.map(started.clone(), false);
    // 同一个 call 的重复 started 不能重复占位。
    mapper.map(started, false);
    assert_eq!(
        delta_index(mapper.map(channel_token(SamplingChannel::Text, "answer"), false)),
        1
    );
}

#[test]
fn reasoning_signature_maps_to_diagnostic() {
    let mapped = mapper(ModelProtocol::Messages)
        .map(reasoning_completed("sig"), false)
        .unwrap();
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
    let mut mapper = mapper(ModelProtocol::Responses);
    let started = SamplingEvent::BackendToolCallStarted {
        request_id: RequestId::from("r"),
        call_id: "call_1".to_string(),
        name: "web_search".to_string(),
    };
    let mapped = mapper.map(started, false).unwrap();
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
    let mapped = mapper.map(completed, false).unwrap();
    assert!(matches!(
        mapped,
        ModelEvent::BackendToolCallCompleted { ref name, .. } if name == "web_search"
    ));
}

fn rate_limited_info() -> SamplingErrorInfo {
    SamplingErrorInfo {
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
    }
}

#[test]
fn rate_limit_failure_keeps_retry_metadata_and_emitted_flag() {
    let event = SamplingEvent::Failed {
        request_id: RequestId::from("r"),
        error: rate_limited_info(),
    };
    let mapped = mapper(ModelProtocol::ChatCompletions)
        .map(event, true)
        .unwrap();
    let ModelEvent::Failed { error } = mapped else {
        panic!("expected failed");
    };
    assert_eq!(error.kind, ModelErrorKind::RateLimit);
    assert_eq!(error.retry_after.unwrap().as_secs(), 2);
    assert!(error.emitted_output);
}

#[test]
fn server_errors_are_retryable_unavailable_at_connect() {
    let info = SamplingErrorInfo {
        kind: SamplingErrorKind::Api,
        status_code: Some(503),
        message: "upstream unavailable".to_string(),
        is_retryable: true,
        retry_after_secs: None,
        should_retry: None,
        error_code: Some(ApiErrorCode::Other("upstream_unavailable".to_string())),
        model_metadata: None,
        empty_response_context: None,
        doom_loop_triggers: None,
        doom_loop_aborted_at_chunk: None,
        credential: Default::default(),
    };
    let error = map_error(info, ErrorPhase::Headers, false);
    assert_eq!(error.kind, ModelErrorKind::Unavailable);
    assert!(error.retryable);
    assert_eq!(error.provider_status, Some(503));
    assert_eq!(error.provider_code.as_deref(), Some("upstream_unavailable"));
}

#[test]
fn should_retry_false_vetoes_retry_even_for_5xx() {
    let mut info = rate_limited_info();
    info.kind = SamplingErrorKind::Api;
    info.status_code = Some(500);
    info.should_retry = Some(false);
    let error = map_error(info, ErrorPhase::Headers, false);
    assert_eq!(error.kind, ModelErrorKind::Unavailable);
    assert!(!error.retryable);
}

#[test]
fn context_overflow_maps_to_context_length() {
    let info = SamplingErrorInfo {
        kind: SamplingErrorKind::Api,
        status_code: Some(400),
        message: "maximum context length exceeded".to_string(),
        is_retryable: false,
        retry_after_secs: None,
        should_retry: Some(false),
        error_code: Some(ApiErrorCode::ContextOverflow(
            "context_length_exceeded".to_string(),
        )),
        model_metadata: None,
        empty_response_context: None,
        doom_loop_triggers: None,
        doom_loop_aborted_at_chunk: None,
        credential: Default::default(),
    };
    let error = map_error(info, ErrorPhase::Headers, false);
    assert_eq!(error.kind, ModelErrorKind::ContextLength);
    assert!(!error.retryable);
}

#[test]
fn auth_status_is_not_retryable() {
    let info = SamplingErrorInfo {
        kind: SamplingErrorKind::Api,
        status_code: Some(403),
        message: "forbidden".to_string(),
        is_retryable: false,
        retry_after_secs: None,
        should_retry: None,
        error_code: None,
        model_metadata: None,
        empty_response_context: None,
        doom_loop_triggers: None,
        doom_loop_aborted_at_chunk: None,
        credential: Default::default(),
    };
    let error = map_error(info, ErrorPhase::Headers, false);
    assert_eq!(error.kind, ModelErrorKind::Auth);
    assert!(!error.retryable);
}
