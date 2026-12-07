use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use openbot_actors::agent::StaticProviderResolver;
use openbot_actors::bus::EventBus;
use openbot_actors::session::{SessionConfig, WorkerConfig};
use openbot_core::{AgentId, ApprovalPolicy, ModelRef, PromptPlan, SessionId, ToolPolicy};
use openbot_server::compose_with;
use openbot_store::{MemorySessionLog, MemorySessionRecordStore, SessionLog, SessionRecordStore};
use openbot_testkit::fake_model::{
    FakeExchange, FakeModelProvider, fake_capabilities, response_with_text,
    response_with_tool_calls,
};
use openbot_tools::{ApplyPatchTool, ShellTool, ToolRegistry};
use serde_json::{Value, json};
use tokio::task::JoinHandle;

struct TestServer {
    addr: SocketAddr,
    bus: EventBus,
    model: Arc<FakeModelProvider>,
    handle: JoinHandle<()>,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

async fn start(
    log: Arc<dyn SessionLog>,
    records: Arc<dyn SessionRecordStore>,
    exchanges: Vec<FakeExchange>,
    approval: ApprovalPolicy,
    cwd: PathBuf,
) -> TestServer {
    let model = Arc::new(FakeModelProvider::new(fake_capabilities(), exchanges));
    let mut providers = StaticProviderResolver::new();
    providers.register("fake", "fake-model", model.clone());
    let spec = openbot_core::AgentSpec::new(
        AgentId::from_string("coder"),
        1,
        ModelRef::new("fake", "fake-model"),
        PromptPlan {
            system: vec!["be precise".to_owned()],
            project_instructions: None,
        },
    )
    .with_tools(ToolPolicy {
        allow: vec!["shell".to_owned(), "apply_patch".to_owned()],
        deny: vec![],
        approval,
    });
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(ShellTool::new())).expect("shell");
    tools
        .register(Arc::new(ApplyPatchTool::new()))
        .expect("patch");
    let bus = EventBus::default();
    let app = compose_with(
        spec,
        Arc::new(providers),
        Arc::new(tools),
        log,
        records,
        bus.clone(),
        cwd,
        SessionConfig {
            approval_timeout_ms: 1_000,
            worker: WorkerConfig {
                max_retries: 0,
                retry_base_ms: 1,
            },
            ..SessionConfig::default()
        },
    )
    .await
    .expect("compose");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app.router).await;
    });
    TestServer {
        addr,
        bus,
        model,
        handle,
    }
}

fn url(server: &TestServer, path: &str) -> String {
    format!("http://{}{}", server.addr, path)
}

async fn create_session(client: &reqwest::Client, server: &TestServer) -> SessionId {
    let response = client
        .post(url(server, "/api/sessions"))
        .json(&json!({}))
        .send()
        .await
        .expect("create");
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let body: Value = response.json().await.expect("json");
    SessionId::from_string(body["session_id"].as_str().expect("session id").to_owned())
}

async fn send_message(
    client: &reqwest::Client,
    server: &TestServer,
    session: &SessionId,
    text: &str,
) {
    let response = client
        .post(url(server, &format!("/api/sessions/{session}/messages")))
        .json(&json!({ "text": text }))
        .send()
        .await
        .expect("send");
    assert_eq!(response.status(), reqwest::StatusCode::ACCEPTED);
}

async fn wait_terminal(
    rx: &mut tokio::sync::broadcast::Receiver<openbot_core::SessionStreamEvent>,
    session: &SessionId,
) -> openbot_core::EventEnvelope {
    let future = async {
        loop {
            match rx.recv().await.expect("bus event") {
                openbot_core::SessionStreamEvent::Durable { event }
                    if &event.session_id == session && event.payload.is_terminal() =>
                {
                    return *event;
                }
                _ => continue,
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(5), future)
        .await
        .expect("terminal timeout")
}

#[tokio::test]
async fn http_session_message_and_sse_reconnect() {
    let dir = tempfile::tempdir().expect("tempdir");
    let log = Arc::new(MemorySessionLog::new());
    let records = Arc::new(MemorySessionRecordStore::new());
    let server = start(
        log,
        records,
        vec![FakeExchange::completed(response_with_text("first answer"))],
        ApprovalPolicy::Never,
        dir.path().to_path_buf(),
    )
    .await;
    let client = reqwest::Client::new();

    let ui = client
        .get(url(&server, "/"))
        .send()
        .await
        .expect("ui")
        .text()
        .await
        .expect("ui text");
    assert!(ui.contains("OpenBot"));

    let session = create_session(&client, &server).await;
    let mut rx = server.bus.subscribe();
    send_message(&client, &server, &session, "hello").await;
    let terminal = wait_terminal(&mut rx, &session).await;
    let openbot_core::EventPayload::TurnCompleted { final_text, .. } = terminal.payload else {
        panic!("expected completed");
    };
    assert_eq!(final_text, "first answer");

    let response = client
        .get(url(&server, &format!("/api/sessions/{session}/events")))
        .header("Last-Event-ID", "4")
        .send()
        .await
        .expect("sse");
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let mut stream = response.bytes_stream();
    let mut text = String::new();
    while let Some(chunk) = tokio::time::timeout(Duration::from_secs(3), stream.next())
        .await
        .expect("sse timeout")
    {
        let chunk = chunk.expect("chunk");
        text.push_str(&String::from_utf8_lossy(&chunk));
        if text.contains("\"event\":\"turn_completed\"") {
            break;
        }
    }
    assert!(text.contains("\"event\":\"turn_completed\""), "sse: {text}");
    assert!(
        !text.contains("\"seq\":1,"),
        "reconnect must not replay seq 1"
    );
}

#[tokio::test]
async fn cancel_over_http_stops_a_hanging_model() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server = start(
        Arc::new(MemorySessionLog::new()),
        Arc::new(MemorySessionRecordStore::new()),
        vec![FakeExchange::Hang],
        ApprovalPolicy::Never,
        dir.path().to_path_buf(),
    )
    .await;
    let client = reqwest::Client::new();
    let session = create_session(&client, &server).await;
    let mut rx = server.bus.subscribe();
    send_message(&client, &server, &session, "hang").await;
    // 等到模型已开始，再取消。
    loop {
        match rx.recv().await.expect("event") {
            openbot_core::SessionStreamEvent::Durable { event }
                if event.session_id == session
                    && event.kind == openbot_core::EventKind::TurnStarted =>
            {
                break;
            }
            _ => {}
        }
    }
    let response = client
        .post(url(&server, &format!("/api/sessions/{session}/cancel")))
        .json(&json!({}))
        .send()
        .await
        .expect("cancel");
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let terminal = wait_terminal(&mut rx, &session).await;
    assert!(matches!(
        terminal.payload,
        openbot_core::EventPayload::TurnCancelled { .. }
    ));
}

#[tokio::test]
async fn approval_over_http_resumes_the_turn() {
    let dir = tempfile::tempdir().expect("tempdir");
    let tool_call = openbot_model::ModelToolCall {
        id: "call_1".to_owned(),
        name: "shell".to_owned(),
        arguments: r#"{"command":"printf approved"}"#.to_owned(),
    };
    let server = start(
        Arc::new(MemorySessionLog::new()),
        Arc::new(MemorySessionRecordStore::new()),
        vec![
            FakeExchange::completed(response_with_tool_calls(vec![tool_call])),
            FakeExchange::completed(response_with_text("approved and done")),
        ],
        ApprovalPolicy::Always,
        dir.path().to_path_buf(),
    )
    .await;
    let client = reqwest::Client::new();
    let session = create_session(&client, &server).await;
    let mut rx = server.bus.subscribe();
    send_message(&client, &server, &session, "use shell").await;
    let approval_id = loop {
        match rx.recv().await.expect("event") {
            openbot_core::SessionStreamEvent::Durable { event } if event.session_id == session => {
                if let openbot_core::EventPayload::ApprovalRequested { approval_id, .. } =
                    event.payload
                {
                    break approval_id;
                }
            }
            _ => {}
        }
    };
    let response = client
        .post(url(
            &server,
            &format!("/api/sessions/{session}/approvals/{approval_id}"),
        ))
        .json(&json!({ "decision": "approve" }))
        .send()
        .await
        .expect("approve");
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let terminal = wait_terminal(&mut rx, &session).await;
    assert!(matches!(
        terminal.payload,
        openbot_core::EventPayload::TurnCompleted { .. }
    ));
    assert_eq!(server.model.requests().len(), 2);
}

#[tokio::test]
async fn file_store_restart_restores_history_for_the_next_turn() {
    let dir = tempfile::tempdir().expect("tempdir");
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).expect("data");
    let first_log: Arc<dyn SessionLog> = Arc::new(openbot_store::FileSessionLog::new(&data));
    let first_records: Arc<dyn SessionRecordStore> =
        Arc::new(openbot_store::FileSessionRecordStore::new(&data));
    let first = start(
        first_log,
        first_records,
        vec![FakeExchange::completed(response_with_text("first answer"))],
        ApprovalPolicy::Never,
        dir.path().to_path_buf(),
    )
    .await;
    let client = reqwest::Client::new();
    let session = create_session(&client, &first).await;
    let mut rx = first.bus.subscribe();
    send_message(&client, &first, &session, "first question").await;
    let _ = wait_terminal(&mut rx, &session).await;
    drop(first);

    let second_log: Arc<dyn SessionLog> = Arc::new(openbot_store::FileSessionLog::new(&data));
    let second_records: Arc<dyn SessionRecordStore> =
        Arc::new(openbot_store::FileSessionRecordStore::new(&data));
    let second = start(
        second_log,
        second_records,
        vec![FakeExchange::completed(response_with_text("second answer"))],
        ApprovalPolicy::Never,
        dir.path().to_path_buf(),
    )
    .await;
    let mut restored = false;
    for _ in 0..200 {
        let response = client
            .get(url(&second, &format!("/api/sessions/{session}")))
            .send()
            .await
            .expect("get");
        if response.status() == reqwest::StatusCode::OK {
            restored = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(restored, "session must be restored after restart");

    let mut rx = second.bus.subscribe();
    send_message(&client, &second, &session, "second question").await;
    let terminal = wait_terminal(&mut rx, &session).await;
    let openbot_core::EventPayload::TurnCompleted { final_text, .. } = terminal.payload else {
        panic!("expected completed");
    };
    assert_eq!(final_text, "second answer");
    let requests = second.model.requests();
    assert_eq!(requests.len(), 1);
    let items = &requests[0].items;
    assert!(items.iter().any(|item| matches!(
        item,
        openbot_model::ModelItem::User { parts }
            if parts.iter().any(|part| matches!(part, openbot_model::ContentPart::Text(text) if text == "first question"))
    )));
    assert!(items.iter().any(|item| matches!(
        item,
        openbot_model::ModelItem::Assistant { content, .. } if content == "first answer"
    )));
}
