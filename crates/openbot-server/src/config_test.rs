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

#[test]
fn skill_roots_are_comma_separated_and_empty_by_default() {
    assert!(parse_skill_roots("").is_empty());
    assert!(parse_skill_roots(" , ").is_empty());
    assert_eq!(
        parse_skill_roots("skills, ./team-skills"),
        vec![
            std::path::PathBuf::from("skills"),
            std::path::PathBuf::from("./team-skills")
        ]
    );
}

#[test]
fn code_mode_name_lists_and_unset_bool_are_parsed() {
    assert_eq!(
        parse_name_list("shell, load_skill, mcp__fs__read"),
        vec![
            "shell".to_owned(),
            "load_skill".to_owned(),
            "mcp__fs__read".to_owned()
        ]
    );
    assert!(parse_name_list(" , ").is_empty());
    assert!(!parse_bool("OPENBOT_TEST_UNSET_CODE_MODE_9F2", false).unwrap());
}

#[test]
fn sandbox_aliases_and_path_lists_are_parsed() {
    assert_eq!(parse_sandbox("read_only"), Some(SandboxMode::ReadOnly));
    assert_eq!(
        parse_sandbox("workspace-write"),
        Some(SandboxMode::WorkspaceWrite)
    );
    assert_eq!(
        parse_sandbox("danger-full-access"),
        Some(SandboxMode::DangerFullAccess)
    );
    assert_eq!(parse_sandbox("chroot"), None);
    assert!(parse_path_list("").is_empty());
    assert_eq!(
        parse_path_list("/tmp/a, ./b"),
        vec![PathBuf::from("/tmp/a"), PathBuf::from("./b")]
    );
}

#[test]
fn codex_approval_aliases_map_to_on_risk() {
    for raw in ["on_request", "on-request", "untrusted", "on_failure"] {
        assert_eq!(parse_approval(raw), Some(ApprovalPolicy::OnRisk), "{raw}");
    }
}
