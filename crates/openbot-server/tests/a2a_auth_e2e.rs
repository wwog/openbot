//! A2A 边缘 e2e：Agent Card 声明 Bearer，/a2a 鉴权与 429 限流在真实组合根生效。

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

use openbot_core::ApprovalPolicy;
use openbot_server::compose;
use openbot_server::config::ServerConfig;
use serde_json::{Value, json};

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
        mcp_servers: Vec::new(),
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
        a2a_token: Some("e2e-secret".to_owned()),
        a2a_rate_limit: 2,
        a2a_rate_window_ms: 60_000,
        node_id: "local".to_owned(),
        remote_listen: None,
        remote_lease_ms: 15_000,
    }
}

fn rpc_body() -> String {
    json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "GetTask",
        "params": { "id": "turn_missing" }
    })
    .to_string()
}

#[tokio::test]
async fn a2a_bearer_auth_and_rate_limit_are_enforced_end_to_end() {
    let temp = tempfile::tempdir().expect("tempdir");
    let startup = config(temp.path().join("data"), temp.path().to_path_buf());
    let bind = startup.bind;
    let app = compose(&startup).await.expect("compose");
    let listener = tokio::net::TcpListener::bind(bind).await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app.router).await;
    });
    let base = format!("http://{addr}");
    let client = reqwest::Client::new();

    let card: Value = client
        .get(format!("{base}/.well-known/agent-card.json"))
        .send()
        .await
        .expect("card")
        .json()
        .await
        .expect("card json");
    assert_eq!(
        card["securitySchemes"]["bearerAuth"]["httpAuthSecurityScheme"]["scheme"],
        "bearer"
    );
    assert_eq!(
        card["securityRequirements"],
        json!([{ "schemes": { "bearerAuth": {} } }])
    );

    let missing = client
        .post(format!("{base}/a2a"))
        .json(&json!({}))
        .send()
        .await
        .expect("missing auth");
    assert_eq!(missing.status(), reqwest::StatusCode::UNAUTHORIZED);
    assert_eq!(
        missing
            .headers()
            .get("www-authenticate")
            .and_then(|value| value.to_str().ok()),
        Some("Bearer realm=\"openbot-a2a\"")
    );

    let wrong = client
        .post(format!("{base}/a2a"))
        .header("authorization", "Bearer wrong")
        .json(&json!({}))
        .send()
        .await
        .expect("wrong auth");
    assert_eq!(wrong.status(), reqwest::StatusCode::UNAUTHORIZED);

    for _ in 0..2 {
        let response = client
            .post(format!("{base}/a2a"))
            .header("authorization", "Bearer e2e-secret")
            .body(rpc_body())
            .send()
            .await
            .expect("authorized");
        assert_eq!(response.status(), reqwest::StatusCode::OK);
    }
    let limited = client
        .post(format!("{base}/a2a"))
        .header("authorization", "Bearer e2e-secret")
        .body(rpc_body())
        .send()
        .await
        .expect("limited");
    assert_eq!(limited.status(), reqwest::StatusCode::TOO_MANY_REQUESTS);
    assert!(limited.headers().get("retry-after").is_some());
    let body: Value = limited.json().await.expect("limited json");
    assert_eq!(body["error"]["code"], -32011);

    // Card 是公开发现入口，不受限流影响。
    let card_again = client
        .get(format!("{base}/.well-known/agent-card.json"))
        .send()
        .await
        .expect("card again");
    assert_eq!(card_again.status(), reqwest::StatusCode::OK);

    server.abort();
}
