//! 组合根 code mode 契约：AgentSpec policy 驱动 exec 注册与嵌套工具 allowlist。

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

use openbot_core::ApprovalPolicy;
use openbot_model::ModelProtocol;
use openbot_server::compose;
use openbot_server::config::ServerConfig;
use openbot_tools::ToolContext;
use serde_json::json;

fn config(
    data_dir: PathBuf,
    workspace: PathBuf,
    tools: Vec<&str>,
    nested: Vec<&str>,
) -> ServerConfig {
    ServerConfig {
        bind: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        data_dir,
        workspace,
        agent_id: "coder".to_owned(),
        agent_version: 1,
        model_provider: "mock".to_owned(),
        model: "mock-model".to_owned(),
        protocol: ModelProtocol::ChatCompletions,
        base_url: "http://127.0.0.1:1".to_owned(),
        api_key_env: "OPENBOT_CODE_MODE_E2E_UNSET_KEY".to_owned(),
        system_prompt: "be precise".to_owned(),
        allowed_tools: tools.into_iter().map(str::to_owned).collect(),
        mcp_servers: Vec::new(),
        mcp_timeout_ms: 500,
        skill_roots: Vec::new(),
        code_mode: true,
        code_mode_tools: nested.into_iter().map(str::to_owned).collect(),
        approval: ApprovalPolicy::Never,
        sandbox: openbot_core::SandboxMode::DangerFullAccess,
        network: true,
        network_allow: Vec::new(),
        unreadable_globs: Vec::new(),
        max_processes: 0,
        max_memory_mb: 0,
        cpu_seconds: 0,
        writable_roots: Vec::new(),
        max_spawn_depth: 1,
        max_steps: 4,
        max_tool_calls: 4,
        max_output_tokens: 128,
        turn_timeout_ms: 2_000,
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn compose_registers_exec_and_executes_allowlisted_nested_tools() {
    let temp = tempfile::tempdir().unwrap();
    let startup = config(
        temp.path().join("data"),
        temp.path().to_path_buf(),
        vec!["shell", "exec"],
        vec!["shell"],
    );
    let app = compose(&startup).await.expect("code mode server");

    assert!(app.tools.contains("exec"));
    let output = app
        .tools
        .execute(
            "exec",
            ToolContext::new(temp.path()),
            json!({ "code": "print('script ran'); tools.call('shell', { command: 'printf nested' }).text" }),
        )
        .await
        .unwrap();
    assert!(!output.is_error);
    let text = output.text_content();
    assert!(text.contains("script ran"));
    assert!(text.contains("nested"));
}

#[tokio::test]
async fn compose_rejects_code_mode_without_exec_permission() {
    let temp = tempfile::tempdir().unwrap();
    let startup = config(
        temp.path().join("data"),
        temp.path().to_path_buf(),
        vec!["shell"],
        Vec::new(),
    );
    let error = compose(&startup).await.err().expect("exec must be allowed");
    assert!(matches!(
        error,
        openbot_server::ServerError::Provider(
            openbot_server::providers::ProviderError::CodeModeToolNotAllowed
        )
    ));
}
