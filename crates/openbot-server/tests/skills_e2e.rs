//! 组合根 skills 契约：启动期扫描进入 ServerApp，缺少 load_skill 权限时 fail fast。

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};

use openbot_core::ApprovalPolicy;
use openbot_server::compose;
use openbot_server::config::ServerConfig;
use openbot_server::providers::ProviderError;

fn write_skill(root: &Path, name: &str, body: &str) {
    let directory = root.join(name);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: {name} skill\n---\n{body}\n"),
    )
    .unwrap();
}

/// 集成测试统一用 mock 默认模型；models.json 是模型唯一来源。
fn write_mock_models(data_dir: &std::path::Path) {
    std::fs::create_dir_all(data_dir).unwrap();
    std::fs::write(
        data_dir.join("models.json"),
        r#"{"version":1,"providers":[{"id":"mock","name":"Mock","api":"chat","baseUrl":"http://127.0.0.1:1","apiKey":"","enabled":true,"models":[{"id":"mock-model","contextWindow":128000,"maxOutputTokens":128,"enabled":true}]}],"defaults":{"defaultModel":{"provider":"mock","model":"mock-model"},"fastModel":null}}"#,
    )
    .unwrap();
}

fn config(data_dir: PathBuf, workspace: PathBuf, skills: PathBuf) -> ServerConfig {
    write_mock_models(&data_dir);
    ServerConfig {
        bind: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        data_dir: data_dir.clone(),
        workspace,
        config_path: data_dir.join("config.json"),
        models_path: data_dir.join("models.json"),
        agent_id: "coder".to_owned(),
        agent_version: 1,
        system_prompt: "be precise".to_owned(),
        allowed_tools: vec!["shell".to_owned(), "load_skill".to_owned()],
        mcp_servers: Vec::new(),
        mcp_timeout_ms: 500,
        skill_roots: vec![skills],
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
async fn compose_scans_skills_into_the_app() {
    let temp = tempfile::tempdir().unwrap();
    let skills_root = temp.path().join("skills");
    write_skill(&skills_root, "writer", "write body");
    write_skill(&skills_root, "reviewer", "review body");

    let startup = config(
        temp.path().join("data"),
        temp.path().to_path_buf(),
        skills_root,
    );
    let app = compose(&startup).await.expect("server with skills");

    assert_eq!(app.skills.names(), ["reviewer", "writer"]);
    assert!(app.skills.issues().is_empty());
    assert_eq!(app.skills.load_body("writer").unwrap().body, "write body");
}

#[tokio::test]
async fn compose_rejects_skills_when_load_skill_is_not_allowed() {
    let temp = tempfile::tempdir().unwrap();
    let skills_root = temp.path().join("skills");
    write_skill(&skills_root, "writer", "write body");

    let mut startup = config(
        temp.path().join("data"),
        temp.path().to_path_buf(),
        skills_root,
    );
    startup.allowed_tools = vec!["shell".to_owned()];

    let error = compose(&startup)
        .await
        .err()
        .expect("skills without load_skill must fail");
    assert!(matches!(
        error,
        openbot_server::ServerError::Provider(ProviderError::SkillToolNotAllowed)
    ));
}
