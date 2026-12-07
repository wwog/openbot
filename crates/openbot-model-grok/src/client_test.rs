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
