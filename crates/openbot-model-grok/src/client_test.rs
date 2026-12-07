use super::*;
use openbot_model::{
    HostedTool, ModelConfig, ModelErrorKind, ModelProtocol, ModelProvider, ModelRequest,
};
use tokio_util::sync::CancellationToken;
fn config(protocol: ModelProtocol) -> ModelConfig {
    ModelConfig::new(
        protocol,
        "https://example.invalid",
        "test-key",
        "test-model",
    )
}

#[test]
fn construction_exposes_capabilities_without_network() {
    let model = GrokModel::new(config(ModelProtocol::Messages)).unwrap();
    assert_eq!(model.protocol(), ModelProtocol::Messages);
    assert_eq!(model.model(), "test-model");
    assert_eq!(model.capabilities().protocol, ModelProtocol::Messages);
    assert!(model.capabilities().tool_calls);
    assert!(model.capabilities().reasoning.signature);
}

#[test]
fn empty_key_fails_before_any_request() {
    let mut source = config(ModelProtocol::ChatCompletions);
    source.api_key.clear();
    let error = GrokModel::new(source).unwrap_err();
    assert!(error.to_string().contains("api_key is empty"));
}

#[tokio::test]
async fn unsupported_hosted_tool_is_rejected_in_preflight() {
    let model = GrokModel::new(config(ModelProtocol::ChatCompletions)).unwrap();
    let request = ModelRequest {
        hosted_tools: vec![HostedTool::WebSearch { filters: None }],
        ..ModelRequest::default()
    };
    let error = model
        .stream(request, CancellationToken::new())
        .await
        .err()
        .expect("preflight must fail");
    assert_eq!(error.kind, ModelErrorKind::UnsupportedCapability);
}

#[tokio::test]
async fn responses_rejects_hosted_tools_without_mapping() {
    let model = GrokModel::new(config(ModelProtocol::Responses)).unwrap();
    let request = ModelRequest {
        hosted_tools: vec![HostedTool::CodeInterpreter],
        ..ModelRequest::default()
    };
    let error = model
        .stream(request, CancellationToken::new())
        .await
        .err()
        .expect("preflight must fail");
    assert_eq!(error.kind, ModelErrorKind::UnsupportedCapability);
}

#[tokio::test]
async fn pre_cancelled_request_fails_without_connecting() {
    let model = GrokModel::new(config(ModelProtocol::ChatCompletions)).unwrap();
    let cancel = CancellationToken::new();
    cancel.cancel();
    let mut stream = model.stream(ModelRequest::default(), cancel).await.unwrap();
    let first = stream.next().await.expect("terminal event");
    let ModelEvent::Failed { error } = first else {
        panic!("expected failed, got {first:?}");
    };
    assert_eq!(error.kind, ModelErrorKind::Cancelled);
    assert!(!error.emitted_output);
    assert!(stream.next().await.is_none());
}

#[tokio::test]
async fn source_without_terminal_event_gets_protocol_failure() {
    let source = stream::iter([ModelEvent::Diagnostic {
        kind: openbot_model::DiagnosticKind::Metadata,
        payload: serde_json::json!({}),
    }]);
    let mut stream = guarded_stream(
        Box::pin(source),
        tokio::time::Instant::now() + Duration::from_secs(60),
        CancellationToken::new(),
        Duration::from_secs(60),
        Arc::new(AtomicBool::new(false)),
    );

    assert!(matches!(
        stream.next().await,
        Some(ModelEvent::Diagnostic { .. })
    ));
    let terminal = stream.next().await.expect("synthesized terminal");
    let ModelEvent::Failed { error } = terminal else {
        panic!("expected failed, got {terminal:?}");
    };
    assert_eq!(error.kind, ModelErrorKind::Protocol);
    assert_eq!(error.phase, ErrorPhase::Finalize);
    assert!(stream.next().await.is_none());
}

#[test]
fn invalid_configuration_is_preflight_invalid_request() {
    let error = sampler_error(SamplingError::InvalidConfiguration("bad url"));
    assert_eq!(error.kind, ModelErrorKind::InvalidRequest);
    assert_eq!(error.phase, ErrorPhase::Preflight);
    assert!(!error.retryable);
}
