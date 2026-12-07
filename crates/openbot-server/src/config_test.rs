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

#[test]
fn mcp_servers_parse_from_json_with_defaults() {
    assert!(parse_mcp_servers("  ").unwrap().is_empty());

    let servers = parse_mcp_servers(
        r#"[
            {
                "name": "filesystem",
                "command": "npx",
                "args": ["-y", "server-filesystem", "/tmp"],
                "env_from_parent": ["MCP_TOKEN"],
                "cwd": "/tmp"
            },
            { "name": "search", "command": "search-mcp" }
        ]"#,
    )
    .unwrap();
    assert_eq!(servers.len(), 2);
    assert_eq!(servers[0].name, "filesystem");
    assert_eq!(servers[0].args[2], "/tmp");
    assert_eq!(servers[0].env_from_parent, ["MCP_TOKEN"]);
    assert_eq!(
        servers[0].cwd.as_deref(),
        Some(std::path::Path::new("/tmp"))
    );
    assert!(servers[1].args.is_empty());
    assert!(servers[1].env.is_empty());
}

#[test]
fn malformed_mcp_server_json_is_rejected() {
    let error = parse_mcp_servers("[{\"name\":").expect_err("malformed json");
    assert!(!error.is_empty());
    let error = parse_mcp_servers(r#"[{"name":"x"}]"#).expect_err("missing command");
    assert!(error.contains("missing field `command`"), "{error}");
}
