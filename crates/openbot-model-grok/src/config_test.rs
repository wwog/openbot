use super::*;

fn base_config(protocol: ModelProtocol) -> ModelConfig {
    ModelConfig::new(
        protocol,
        "https://api.deepseek.com",
        "test-key",
        "deepseek-flash",
    )
}

#[test]
fn chat_completions_uses_bearer() {
    let config = sampler_config(&base_config(ModelProtocol::ChatCompletions)).unwrap();
    assert_eq!(config.api_backend, ApiBackend::ChatCompletions);
    assert_eq!(config.auth_scheme, AuthScheme::Bearer);
    assert!(!config.extra_headers.contains_key("anthropic-version"));
}

#[test]
fn messages_uses_x_api_key_and_version_header() {
    let config = sampler_config(&base_config(ModelProtocol::Messages)).unwrap();
    assert_eq!(config.api_backend, ApiBackend::Messages);
    assert_eq!(config.auth_scheme, AuthScheme::XApiKey);
    assert_eq!(
        config
            .extra_headers
            .get("anthropic-version")
            .map(String::as_str),
        Some("2023-06-01")
    );
}

#[test]
fn explicit_anthropic_version_wins() {
    let mut source = base_config(ModelProtocol::Messages);
    source
        .extra_headers
        .push(("anthropic-version".to_string(), "2099-01-01".to_string()));
    let config = sampler_config(&source).unwrap();
    assert_eq!(
        config
            .extra_headers
            .get("anthropic-version")
            .map(String::as_str),
        Some("2099-01-01")
    );
}

#[test]
fn empty_api_key_is_rejected_without_leaking_it() {
    let mut source = base_config(ModelProtocol::Messages);
    source.api_key.clear();
    let error = sampler_config(&source).unwrap_err();
    assert_eq!(error, ConfigError::ApiKey);
    assert!(!error.to_string().contains("test-key"));
}
