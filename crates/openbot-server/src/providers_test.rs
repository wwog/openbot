use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

use openbot_actors::agent::ProviderResolver;
use openbot_core::ApprovalPolicy;
use openbot_model::ModelProtocol;

use super::*;

fn config() -> ServerConfig {
    ServerConfig {
        bind: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8787),
        data_dir: PathBuf::from("./data"),
        workspace: PathBuf::from("."),
        agent_id: "coder".to_owned(),
        agent_version: 1,
        model_provider: "fake".to_owned(),
        model: "fake-model".to_owned(),
        protocol: ModelProtocol::ChatCompletions,
        base_url: "http://127.0.0.1:1".to_owned(),
        api_key_env: "OPENBOT_TEST_MISSING_KEY_7C1".to_owned(),
        system_prompt: "be precise".to_owned(),
        allowed_tools: vec!["shell".to_owned(), "apply_patch".to_owned()],
        approval: ApprovalPolicy::OnRisk,
        max_steps: 3,
        max_tool_calls: 4,
        max_output_tokens: 128,
        turn_timeout_ms: 1_000,
        approval_timeout_ms: 500,
        drain_timeout_ms: 1_000,
        mock_mode: "echo".to_owned(),
        admin_token: None,
        node_id: "local".to_owned(),
        remote_listen: None,
        remote_lease_ms: 15_000,
    }
}

#[test]
fn agent_spec_carries_limits_and_tool_policy() {
    let config = config();
    let spec = agent_spec(&config, ModelRef::new("fake", "fake-model"));
    spec.validate().expect("valid spec");
    assert_eq!(spec.limits.max_steps, 3);
    assert_eq!(spec.limits.max_tool_calls, 4);
    assert!(spec.tools.allows("shell"));
    assert!(!spec.tools.allows("unknown"));
    assert_eq!(spec.prompt.system, vec!["be precise".to_owned()]);
}

#[test]
fn unknown_tool_fails_fast() {
    let mut config = config();
    config.allowed_tools.push("no_such_tool".to_owned());
    let err = build_tools(&config).expect_err("unknown tool");
    assert_eq!(err, ProviderError::UnknownTool("no_such_tool".to_owned()));
}

#[test]
fn builtin_tools_are_registered() {
    let registry = build_tools(&config()).expect("tools");
    assert!(registry.contains("shell"));
    assert!(registry.contains("apply_patch"));
}

#[test]
fn missing_api_key_names_the_env_var_without_leaking_value() {
    let err = match build_provider(&config()) {
        Ok(_) => panic!("missing key must fail"),
        Err(error) => error,
    };
    match err {
        ProviderError::MissingKey(name) => assert_eq!(name, "OPENBOT_TEST_MISSING_KEY_7C1"),
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn mock_provider_builds_without_api_key() {
    let mut config = config();
    config.model_provider = "mock".to_owned();
    config.mock_mode = "hang".to_owned();
    let (spec, resolver) = build_agent(&config).expect("mock agent");
    spec.validate().expect("valid");
    assert_eq!(spec.model.provider, "mock");
    assert_eq!(spec.model.model, "mock-model");
    assert!(resolver.resolve(&spec.model).is_ok());
}
