//! 组合根 MCP 契约：配置进入 AgentSpec，启动期连接失败只降级、不阻止服务器启动。
//! 真实 stdio MCP 子进程 round-trip 在 openbot-mcp 的 e2e 覆盖；这里验证装配与报告。

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

use openbot_core::{ApprovalPolicy, McpServerRef};
use openbot_server::compose;
use openbot_server::config::ServerConfig;

fn config(data_dir: PathBuf, workspace: PathBuf) -> ServerConfig {
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::write(
        data_dir.join("models.json"),
        r#"{"version":1,"providers":[{"id":"mock","name":"Mock","api":"chat","baseUrl":"http://127.0.0.1:1","apiKey":"","enabled":true,"models":[{"id":"mock-model","contextWindow":128000,"maxOutputTokens":128,"enabled":true}]}],"defaults":{"defaultModel":{"provider":"mock","model":"mock-model"},"fastModel":null}}"#,
    )
    .unwrap();
    ServerConfig {
        bind: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        data_dir: data_dir.clone(),
        workspace,
        config_path: data_dir.join("config.json"),
        models_path: data_dir.join("models.json"),
        agent_id: "coder".to_owned(),
        agent_version: 1,
        system_prompt: "be precise".to_owned(),
        allowed_tools: vec!["shell".to_owned()],
        mcp_servers: vec![McpServerRef {
            name: "broken".to_owned(),
            command: "/nonexistent/openbot-mcp-test-server".to_owned(),
            ..McpServerRef::default()
        }],
        mcp_timeout_ms: 500,
        skill_roots: Vec::new(),
        code_mode: false,
        code_mode_tools: Vec::new(),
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

#[tokio::test]
async fn compose_degrades_a_broken_mcp_server_instead_of_refusing_to_start() {
    let temp = tempfile::tempdir().expect("tempdir");
    let startup = config(temp.path().join("data"), temp.path().to_path_buf());

    let app = compose(&startup).await.expect("server must start degraded");
    assert_eq!(app.mcp.servers.len(), 1);
    let report = &app.mcp.servers[0];
    assert_eq!(report.name, "broken");
    assert!(report.is_degraded());
    assert!(
        report
            .error
            .as_deref()
            .is_some_and(|error| error.contains("failed to spawn")),
        "unexpected report: {report:?}"
    );
    assert!(app.mcp.tool_names().is_empty());
}
