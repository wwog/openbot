use super::*;
use openbot_model::{ModelConfig, ModelProtocol};

#[test]
fn construction_exposes_protocol_and_model_without_network() {
    let config = ModelConfig::new(
        ModelProtocol::Messages,
        "https://api.deepseek.com/anthropic",
        "test-key",
        "deepseek-flash",
    );
    let model = GrokModel::new(config).unwrap();
    assert_eq!(model.protocol(), ModelProtocol::Messages);
    assert_eq!(model.model(), "deepseek-flash");
}

#[test]
fn empty_key_fails_before_any_request() {
    let config = ModelConfig::new(
        ModelProtocol::ChatCompletions,
        "https://api.deepseek.com",
        "",
        "deepseek-flash",
    );
    let error = GrokModel::new(config).unwrap_err();
    assert!(error.to_string().contains("api_key is empty"));
    assert!(!error.to_string().contains("test-key"));
}
