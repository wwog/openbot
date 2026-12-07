use super::*;

#[test]
fn protocol_aliases_are_accepted() {
    assert_eq!(
        parse_protocol("chat_completions"),
        Some(ModelProtocol::ChatCompletions)
    );
    assert_eq!(parse_protocol("Chat"), Some(ModelProtocol::ChatCompletions));
    assert_eq!(parse_protocol("messages"), Some(ModelProtocol::Messages));
    assert_eq!(parse_protocol("anthropic"), Some(ModelProtocol::Messages));
    assert_eq!(parse_protocol("responses"), Some(ModelProtocol::Responses));
    assert_eq!(parse_protocol("grpc"), None);
}

#[test]
fn approval_aliases_are_accepted() {
    assert_eq!(parse_approval("never"), Some(ApprovalPolicy::Never));
    assert_eq!(parse_approval("on_risk"), Some(ApprovalPolicy::OnRisk));
    assert_eq!(parse_approval("always"), Some(ApprovalPolicy::Always));
    assert_eq!(parse_approval("sometimes"), None);
}

#[test]
fn missing_env_uses_default() {
    let value = env_u32("OPENBOT_TEST_UNSET_123456", 7).expect("default");
    assert_eq!(value, 7);
    assert_eq!(env_or("OPENBOT_TEST_UNSET_654321", "fallback"), "fallback");
}
