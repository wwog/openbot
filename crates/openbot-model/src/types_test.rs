use super::*;

#[test]
fn protocol_names_are_stable() {
    assert_eq!(ModelProtocol::ChatCompletions.as_str(), "chat_completions");
    assert_eq!(ModelProtocol::Responses.as_str(), "responses");
    assert_eq!(ModelProtocol::Messages.as_str(), "messages");
}

#[test]
fn config_debug_redacts_api_key() {
    let config = ModelConfig::new(
        ModelProtocol::Messages,
        "https://api.deepseek.com/anthropic",
        "sk-secret-value",
        "deepseek-flash",
    );
    let debug = format!("{config:?}");
    assert!(debug.contains("<redacted>"));
    assert!(!debug.contains("sk-secret-value"));
}

#[test]
fn config_has_cancellable_defaults() {
    let config = ModelConfig::new(ModelProtocol::ChatCompletions, "http://x", "k", "m");
    assert_eq!(config.idle_timeout, std::time::Duration::from_secs(60));
    assert_eq!(config.total_timeout, std::time::Duration::from_secs(1800));
}
