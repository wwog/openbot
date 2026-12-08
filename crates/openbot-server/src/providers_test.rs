use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use openbot_actors::agent::ProviderResolver;
use openbot_core::ApprovalPolicy;
use openbot_model::{ModelProtocol, ToolDefinition};
use openbot_skills::SkillIndex;
use openbot_tools::{Tool, ToolContext, ToolError, ToolOutput};
use serde_json::{Value, json};

use super::*;
use crate::mcp_tools::{McpServerState, server_command};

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
        mcp_servers: Vec::new(),
        mcp_timeout_ms: 1_000,
        skill_roots: Vec::new(),
        code_mode: false,
        code_mode_tools: Vec::new(),
        approval: ApprovalPolicy::OnRisk,
        sandbox: openbot_core::SandboxMode::DangerFullAccess,
        network: true,
        network_allow: Vec::new(),
        unreadable_globs: Vec::new(),
        max_processes: 0,
        max_memory_mb: 0,
        cpu_seconds: 0,
        writable_roots: Vec::new(),
        max_spawn_depth: 1,
        max_steps: 3,
        max_tool_calls: 4,
        max_output_tokens: 128,
        turn_timeout_ms: 1_000,
        approval_timeout_ms: 500,
        drain_timeout_ms: 1_000,
        mock_mode: "echo".to_owned(),
        admin_token: None,
        a2a_token: None,
        a2a_rate_limit: 120,
        a2a_rate_window_ms: 60_000,
        node_id: "local".to_owned(),
        remote_listen: None,
        remote_lease_ms: 15_000,
    }
}

fn mcp_server(name: &str) -> McpServerRef {
    McpServerRef {
        name: name.to_owned(),
        command: "mcp-server".to_owned(),
        ..McpServerRef::default()
    }
}

struct FakeTool {
    name: String,
}

#[async_trait]
impl Tool for FakeTool {
    fn name(&self) -> &str {
        &self.name
    }

    fn description(&self) -> &str {
        "fake mcp tool"
    }

    fn parameters(&self) -> Value {
        json!({ "type": "object", "properties": {} })
    }

    async fn execute(&self, _ctx: ToolContext, _args: Value) -> Result<ToolOutput, ToolError> {
        Ok(ToolOutput::text("fake"))
    }
}

fn fake_tool(name: &str) -> Arc<dyn Tool> {
    Arc::new(FakeTool {
        name: name.to_owned(),
    })
}

#[derive(Default)]
struct FakeConnector {
    tools: HashMap<String, Result<Vec<Arc<dyn Tool>>, String>>,
}

impl FakeConnector {
    fn single(server: &str, result: Result<Vec<Arc<dyn Tool>>, String>) -> Self {
        Self {
            tools: HashMap::from([(server.to_owned(), result)]),
        }
    }
}

#[async_trait]
impl McpToolConnector for FakeConnector {
    async fn connect(&self, server: &McpServerRef) -> Result<Vec<Arc<dyn Tool>>, String> {
        self.tools
            .get(&server.name)
            .cloned()
            .unwrap_or_else(|| Err(format!("server `{}` is not scripted", server.name)))
    }
}

#[test]
fn agent_spec_carries_limits_tool_policy_mcp_and_skills() {
    let mut config = config();
    config.mcp_servers = vec![mcp_server("filesystem")];
    config.skill_roots = vec![PathBuf::from("skills")];
    let spec = agent_spec(&config, ModelRef::new("fake", "fake-model"));
    spec.validate().expect("valid spec");
    assert_eq!(spec.limits.max_steps, 3);
    assert_eq!(spec.limits.max_tool_calls, 4);
    assert!(spec.tools.allows("shell"));
    assert!(!spec.tools.allows("unknown"));
    assert_eq!(spec.prompt.system[0], "be precise");
    assert!(spec.prompt.system[1].contains("danger-full-access"));
    assert_eq!(spec.limits.max_spawn_depth, 1);
    assert_eq!(
        spec.security.sandbox,
        openbot_core::SandboxMode::DangerFullAccess
    );
    assert!(spec.security.network);
    assert_eq!(spec.mcp, config.mcp_servers);
    assert_eq!(spec.skills.roots, config.skill_roots);
    assert!(spec.skills.is_configured());
}

#[test]
fn build_agent_rejects_invalid_mcp_config() {
    let mut config = config();
    config.model_provider = "mock".to_owned();
    config.mcp_servers = vec![McpServerRef {
        name: "bad name".to_owned(),
        command: "server".to_owned(),
        ..McpServerRef::default()
    }];
    let error = match build_agent(&config) {
        Ok(_) => panic!("invalid mcp config must fail"),
        Err(error) => error,
    };
    assert!(
        matches!(&error, ProviderError::InvalidAgentSpec(message) if message.contains("must match")),
        "unexpected error: {error:?}"
    );
}

#[tokio::test]
async fn unknown_tool_fails_fast() {
    let mut config = config();
    config.allowed_tools.push("no_such_tool".to_owned());
    let err = build_tools(
        &config,
        &[],
        Arc::new(SkillIndex::default()),
        &CodeModePolicy::default(),
    )
    .await
    .expect_err("unknown tool");
    assert_eq!(err, ProviderError::UnknownTool("no_such_tool".to_owned()));
}

#[tokio::test]
async fn builtin_tools_are_registered() {
    let built = build_tools(
        &config(),
        &[],
        Arc::new(SkillIndex::default()),
        &CodeModePolicy::default(),
    )
    .await
    .expect("tools");
    assert!(built.registry.contains("shell"));
    assert!(built.registry.contains("apply_patch"));
    assert!(built.mcp.servers.is_empty());
}

#[tokio::test]
async fn mcp_tools_are_registered_and_reported() {
    let mut config = config();
    config.allowed_tools.push("mcp__fs__read".to_owned());
    let connector = FakeConnector::single("fs", Ok(vec![fake_tool("mcp__fs__read")]));

    let built = build_tools_with(
        &config,
        &[mcp_server("fs")],
        Arc::new(SkillIndex::default()),
        &CodeModePolicy::default(),
        &connector,
    )
    .await
    .expect("mcp tools");
    assert!(built.registry.contains("mcp__fs__read"));
    assert_eq!(built.mcp.tool_names(), vec!["mcp__fs__read"]);
    assert_eq!(built.mcp.servers.len(), 1);
    assert_eq!(built.mcp.servers[0].state, McpServerState::Connected);
    assert!(built.mcp.servers[0].error.is_none());

    let definitions = built.registry.definitions(&ToolPolicy {
        allow: vec!["mcp__fs__read".to_owned()],
        deny: Vec::new(),
        approval: ApprovalPolicy::Never,
    });
    assert_eq!(definitions.len(), 1);
    assert!(matches!(
        &definitions[0],
        ToolDefinition::Function { name, .. } if name == "mcp__fs__read"
    ));
}

#[tokio::test]
async fn degraded_mcp_server_does_not_block_startup_or_unknown_mcp_allowlist_entries() {
    let mut config = config();
    config.allowed_tools.push("mcp__fs__read".to_owned());
    let connector = FakeConnector::single("fs", Err("spawn failed".to_owned()));

    let built = build_tools_with(
        &config,
        &[mcp_server("fs")],
        Arc::new(SkillIndex::default()),
        &CodeModePolicy::default(),
        &connector,
    )
    .await
    .expect("degraded server must not abort startup");
    assert!(!built.registry.contains("mcp__fs__read"));
    assert!(built.mcp.is_degraded());
    let report = &built.mcp.servers[0];
    assert_eq!(report.state, McpServerState::Degraded);
    assert_eq!(report.error.as_deref(), Some("spawn failed"));
}

#[tokio::test]
async fn degraded_server_does_not_excuse_unknown_builtin_tools() {
    let mut config = config();
    config.allowed_tools.push("shell_typo".to_owned());
    let connector = FakeConnector::single("fs", Err("spawn failed".to_owned()));

    let error = build_tools_with(
        &config,
        &[mcp_server("fs")],
        Arc::new(SkillIndex::default()),
        &CodeModePolicy::default(),
        &connector,
    )
    .await
    .expect_err("builtin typos must still fail");
    assert_eq!(error, ProviderError::UnknownTool("shell_typo".to_owned()));
}

#[tokio::test]
async fn mcp_tool_name_conflict_degrades_that_server_without_overwriting_builtin() {
    let connector = FakeConnector::single("fs", Ok(vec![fake_tool("shell")]));
    let built = build_tools_with(
        &config(),
        &[mcp_server("fs")],
        Arc::new(SkillIndex::default()),
        &CodeModePolicy::default(),
        &connector,
    )
    .await
    .expect("conflict must degrade, not abort");

    assert!(built.registry.contains("shell"));
    let report = &built.mcp.servers[0];
    assert!(report.is_degraded());
    assert!(
        report
            .error
            .as_deref()
            .is_some_and(|error| error.contains("conflicts with an existing tool"))
    );
}

#[tokio::test]
async fn unknown_mcp_allowlist_entry_fails_when_all_servers_are_connected() {
    let mut config = config();
    config.allowed_tools.push("mcp__fs__missing".to_owned());
    let connector = FakeConnector::single("fs", Ok(vec![fake_tool("mcp__fs__read")]));

    let error = build_tools_with(
        &config,
        &[mcp_server("fs")],
        Arc::new(SkillIndex::default()),
        &CodeModePolicy::default(),
        &connector,
    )
    .await
    .expect_err("typo must fail when no server degraded");
    assert_eq!(
        error,
        ProviderError::UnknownTool("mcp__fs__missing".to_owned())
    );
}

#[test]
fn server_command_resolves_parent_env_literals_and_cwd() {
    let server = McpServerRef {
        name: "fs".to_owned(),
        command: "npx".to_owned(),
        args: vec!["-y".to_owned(), "server-filesystem".to_owned()],
        env: BTreeMap::from([("LOG_LEVEL".to_owned(), "debug".to_owned())]),
        env_from_parent: vec!["MCP_TOKEN".to_owned()],
        cwd: Some(PathBuf::from("/tmp")),
    };
    let command = server_command(&server, |name| {
        (name == "MCP_TOKEN").then(|| "secret-value".to_owned())
    })
    .expect("command");

    assert_eq!(command.program, PathBuf::from("npx"));
    assert_eq!(command.args, ["-y", "server-filesystem"]);
    assert_eq!(
        command.env.get("MCP_TOKEN").map(String::as_str),
        Some("secret-value")
    );
    assert_eq!(
        command.env.get("LOG_LEVEL").map(String::as_str),
        Some("debug")
    );
    assert_eq!(command.cwd, Some(PathBuf::from("/tmp")));
    assert!(!format!("{command:?}").contains("secret-value"));

    let error = server_command(&server, |_| None).expect_err("missing env");
    assert!(error.contains("MCP_TOKEN"), "{error}");
}

#[tokio::test]
async fn skills_loader_is_registered_when_enabled() {
    let temp = tempfile::tempdir().unwrap();
    let skill_dir = temp.path().join("alpha");
    std::fs::create_dir_all(&skill_dir).unwrap();
    std::fs::write(
        skill_dir.join("SKILL.md"),
        "---\nname: alpha\ndescription: Alpha skill\n---\nbody text\n",
    )
    .unwrap();
    let skills = Arc::new(SkillIndex::load(temp.path()));

    let mut config = config();
    config.allowed_tools.push("load_skill".to_owned());
    let built = build_tools_with(
        &config,
        &[],
        skills,
        &CodeModePolicy::default(),
        &FakeConnector::default(),
    )
    .await
    .expect("skills tools");
    assert!(built.registry.contains("load_skill"));

    let output = built
        .registry
        .execute(
            "load_skill",
            ToolContext::new("."),
            json!({ "name": "alpha" }),
        )
        .await
        .unwrap();
    assert_eq!(output.text_content(), "body text");
}

#[tokio::test]
async fn skills_without_load_skill_permission_fail_startup() {
    let temp = tempfile::tempdir().unwrap();
    let skill_dir = temp.path().join("alpha");
    std::fs::create_dir_all(&skill_dir).unwrap();
    std::fs::write(
        skill_dir.join("SKILL.md"),
        "---\nname: alpha\ndescription: Alpha skill\n---\nbody\n",
    )
    .unwrap();
    let skills = Arc::new(SkillIndex::load(temp.path()));

    let error = build_tools_with(
        &config(),
        &[],
        skills,
        &CodeModePolicy::default(),
        &FakeConnector::default(),
    )
    .await
    .expect_err("skills need load_skill in the allowlist");
    assert_eq!(error, ProviderError::SkillToolNotAllowed);
}

#[tokio::test]
async fn empty_skills_index_still_registers_the_loader_when_allowed() {
    let mut config = config();
    config.allowed_tools.push("load_skill".to_owned());
    let built = build_tools_with(
        &config,
        &[],
        Arc::new(SkillIndex::default()),
        &CodeModePolicy::default(),
        &FakeConnector::default(),
    )
    .await
    .expect("loader should be available for future skills");
    assert!(built.registry.contains("load_skill"));

    let output = built
        .registry
        .execute(
            "load_skill",
            ToolContext::new("."),
            json!({ "name": "missing" }),
        )
        .await
        .unwrap();
    assert!(output.is_error);
    assert!(output.text_content().contains("(none)"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn code_mode_registers_exec_with_only_allowlisted_nested_tools() {
    let mut config = config();
    config
        .allowed_tools
        .extend(["exec".to_owned(), "shell".to_owned()]);
    let policy = CodeModePolicy {
        enabled: true,
        tools: vec!["shell".to_owned()],
    };
    let built = build_tools_with(
        &config,
        &[],
        Arc::new(SkillIndex::default()),
        &policy,
        &FakeConnector::default(),
    )
    .await
    .expect("code mode tools");

    assert!(built.registry.contains("exec"));
    let output = built
        .registry
        .execute(
            "exec",
            ToolContext::new("."),
            json!({ "code": "tools.call('shell', { command: 'echo hi' }).text" }),
        )
        .await
        .unwrap();
    assert!(!output.is_error);
    assert!(output.text_content().contains("hi"), "{output:?}");

    let denied = built
        .registry
        .execute(
            "exec",
            ToolContext::new("."),
            json!({ "code": "tools.call('apply_patch', {})" }),
        )
        .await
        .unwrap();
    assert!(denied.is_error);
    assert!(denied.text_content().contains("unknown tool"));
}

#[tokio::test]
async fn code_mode_requires_exec_in_the_tool_allowlist() {
    let policy = CodeModePolicy {
        enabled: true,
        tools: Vec::new(),
    };
    let error = build_tools_with(
        &config(),
        &[],
        Arc::new(SkillIndex::default()),
        &policy,
        &FakeConnector::default(),
    )
    .await
    .expect_err("exec must be allowed");
    assert_eq!(error, ProviderError::CodeModeToolNotAllowed);
}

#[tokio::test]
async fn code_mode_unknown_nested_tool_fails_startup() {
    let mut config = config();
    config.allowed_tools.push("exec".to_owned());
    config.allowed_tools.push("not_registered".to_owned());
    let policy = CodeModePolicy {
        enabled: true,
        tools: vec!["not_registered".to_owned()],
    };
    let error = build_tools_with(
        &config,
        &[],
        Arc::new(SkillIndex::default()),
        &policy,
        &FakeConnector::default(),
    )
    .await
    .expect_err("nested tool must exist");
    assert_eq!(
        error,
        ProviderError::UnknownCodeModeTool("not_registered".to_owned())
    );
}

#[tokio::test]
async fn code_mode_nested_tool_must_stay_within_the_agent_tool_policy() {
    let mut config = config();
    config.allowed_tools = vec!["exec".to_owned()];
    let policy = CodeModePolicy {
        enabled: true,
        tools: vec!["shell".to_owned()],
    };
    let error = build_tools_with(
        &config,
        &[],
        Arc::new(SkillIndex::default()),
        &policy,
        &FakeConnector::default(),
    )
    .await
    .expect_err("shell is not enabled for the agent");
    assert_eq!(
        error,
        ProviderError::CodeModeNestedToolNotAllowed("shell".to_owned())
    );
}

#[tokio::test]
async fn exec_allowlisted_without_code_mode_is_unknown() {
    let mut config = config();
    config.allowed_tools.push("exec".to_owned());
    let error = build_tools_with(
        &config,
        &[],
        Arc::new(SkillIndex::default()),
        &CodeModePolicy::default(),
        &FakeConnector::default(),
    )
    .await
    .expect_err("exec is not registered when disabled");
    assert_eq!(error, ProviderError::UnknownTool("exec".to_owned()));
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

#[test]
fn default_bot_profile_is_valid_and_discoverable() {
    let profile =
        build_default_bot_profile(&config(), AgentRef::new(AgentId::from_string("coder"), 1));
    profile.validate().expect("default profile");
    assert_eq!(profile.level.get(), 0);
    assert_eq!(profile.visibility.as_str(), "public");
    assert_eq!(profile.scope.as_str(), "default");
    assert!(profile.discovery.description.chars().count() <= 200);
}
