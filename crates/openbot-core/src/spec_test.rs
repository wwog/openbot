use super::*;

fn spec() -> AgentSpec {
    AgentSpec::new(
        AgentId::from_string("coder"),
        1,
        ModelRef::new("deepseek", "deepseek-chat"),
        PromptPlan {
            system: vec!["be precise".to_owned()],
            project_instructions: None,
        },
    )
    .with_tools(ToolPolicy {
        allow: vec!["shell".to_owned()],
        deny: vec![],
        approval: ApprovalPolicy::OnRisk,
    })
}

#[test]
fn new_spec_has_matching_content_hash() {
    let spec = spec();
    assert_eq!(spec.content_hash.len(), 64);
    spec.validate().expect("fresh spec is valid");
}

#[test]
fn changing_prompt_changes_hash_and_old_hash_is_rejected() {
    let mut spec = spec();
    let old = spec.content_hash.clone();
    spec.prompt.system.push("think first".to_owned());
    assert_ne!(spec.compute_content_hash(), old);
    let err = spec.validate().expect_err("stale hash must fail");
    assert!(err.to_string().contains("content_hash mismatch"));
    spec.content_hash = spec.compute_content_hash();
    spec.validate().expect("recomputed hash is valid");
}

#[test]
fn hash_ignores_tool_list_order() {
    let a = spec();
    let mut b = a.clone();
    b.tools.allow = vec!["shell".to_owned(), "apply_patch".to_owned()];
    let mut c = a;
    c.tools.allow = vec!["apply_patch".to_owned(), "shell".to_owned()];
    assert_eq!(b.compute_content_hash(), c.compute_content_hash());
}

#[test]
fn deny_wins_over_allow() {
    let policy = ToolPolicy {
        allow: vec!["shell".to_owned()],
        deny: vec!["shell".to_owned()],
        approval: ApprovalPolicy::Never,
    };
    assert!(!policy.allows("shell"));
    assert!(!policy.allows("apply_patch"));
}

#[test]
fn empty_allow_list_hides_every_tool() {
    let policy = ToolPolicy::default();
    assert!(!policy.allows("shell"));
}

#[test]
fn invalid_specs_are_rejected() {
    let mut bad_version = spec();
    bad_version.version = 0;
    bad_version.content_hash = bad_version.compute_content_hash();
    bad_version.validate().expect_err("version 0");

    let mut bad_steps = spec();
    bad_steps.limits.max_steps = 0;
    bad_steps.content_hash = bad_steps.compute_content_hash();
    bad_steps.validate().expect_err("max_steps 0");

    let mut empty_model = spec();
    empty_model.model.model.clear();
    empty_model.content_hash = empty_model.compute_content_hash();
    empty_model.validate().expect_err("empty model");
}

#[test]
fn spec_content_hash_is_golden() {
    let spec = spec();
    assert_eq!(
        spec.content_hash,
        "7f27bd3e1daf5edf2c99ee622a3da607f4b4552389b198c82cc8df8ad3cee42c"
    );
}

#[test]
fn mcp_config_is_part_of_the_content_hash_in_name_order() {
    let base = spec();
    assert!(base.mcp.is_empty());
    let filesystem = McpServerRef {
        name: "filesystem".to_owned(),
        command: "npx".to_owned(),
        args: vec!["-y".to_owned(), "server-filesystem".to_owned()],
        ..McpServerRef::default()
    };
    let search = McpServerRef {
        name: "search".to_owned(),
        command: "search-mcp".to_owned(),
        env_from_parent: vec!["SEARCH_TOKEN".to_owned()],
        ..McpServerRef::default()
    };
    let with_mcp = base
        .clone()
        .with_mcp(vec![filesystem.clone(), search.clone()]);
    assert_ne!(with_mcp.content_hash, base.content_hash);
    with_mcp.validate().expect("valid mcp spec");

    let reordered = base.with_mcp(vec![search, filesystem]);
    assert_eq!(with_mcp.content_hash, reordered.content_hash);

    // 序列化回读后 mcp 必须保留，避免配置在存储/传输层静默丢失。
    let roundtrip: AgentSpec =
        serde_json::from_value(serde_json::to_value(&with_mcp).unwrap()).unwrap();
    assert_eq!(roundtrip.mcp, with_mcp.mcp);
    assert_eq!(roundtrip.content_hash, with_mcp.content_hash);
}

#[test]
fn invalid_mcp_server_configs_are_rejected() {
    let cases = [
        (
            McpServerRef {
                name: "bad name".to_owned(),
                command: "server".to_owned(),
                ..McpServerRef::default()
            },
            "must match [A-Za-z0-9_-]",
        ),
        (
            McpServerRef {
                name: "empty-command".to_owned(),
                command: "  ".to_owned(),
                ..McpServerRef::default()
            },
            "command must be non-empty",
        ),
        (
            McpServerRef {
                name: "dup-env".to_owned(),
                command: "server".to_owned(),
                env: BTreeMap::from([("TOKEN".to_owned(), "literal".to_owned())]),
                env_from_parent: vec!["TOKEN".to_owned()],
                ..McpServerRef::default()
            },
            "configures env `TOKEN` twice",
        ),
        (
            McpServerRef {
                name: "empty-env".to_owned(),
                command: "server".to_owned(),
                env_from_parent: vec!["  ".to_owned()],
                ..McpServerRef::default()
            },
            "empty env_from_parent name",
        ),
    ];

    for (server, expected) in cases {
        let mut candidate = spec().with_mcp(vec![server]);
        candidate.content_hash = candidate.compute_content_hash();
        let error = candidate.validate().expect_err("invalid mcp config");
        assert!(
            error.to_string().contains(expected),
            "unexpected error for {expected}: {error}"
        );
    }

    let duplicate = McpServerRef {
        name: "same".to_owned(),
        command: "server".to_owned(),
        ..McpServerRef::default()
    };
    let mut candidate = spec().with_mcp(vec![duplicate.clone(), duplicate]);
    candidate.content_hash = candidate.compute_content_hash();
    let error = candidate.validate().expect_err("duplicate server names");
    assert!(error.to_string().contains("duplicate mcp server name"));
}

#[test]
fn mcp_server_debug_redacts_literal_env_values() {
    let server = McpServerRef {
        name: "fs".to_owned(),
        command: "server".to_owned(),
        env: BTreeMap::from([("API_TOKEN".to_owned(), "super-secret".to_owned())]),
        ..McpServerRef::default()
    };
    let debug = format!("{server:?}");
    assert!(debug.contains("API_TOKEN"));
    assert!(!debug.contains("super-secret"));
}

#[test]
fn mutating_mcp_after_construction_rejects_a_stale_hash() {
    let mut spec = spec();
    let old = spec.content_hash.clone();
    spec.mcp.push(McpServerRef {
        name: "late".to_owned(),
        command: "late-server".to_owned(),
        ..McpServerRef::default()
    });
    assert_ne!(spec.compute_content_hash(), old);
    assert!(
        spec.validate()
            .unwrap_err()
            .to_string()
            .contains("content_hash")
    );
}
