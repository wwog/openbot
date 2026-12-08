use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use openbot_a2a::MemoryTaskStore;
use openbot_actors::agent::StaticProviderResolver;
use openbot_actors::bot::{BotActorConfig, BotBus};
use openbot_actors::bus::EventBus;
use openbot_actors::session::{SessionConfig, WorkerConfig};
use openbot_actors::supervisor::SupervisorBots;
use openbot_core::{
    AgentId, ApprovalPolicy, BotId, BotSpec, ModelRef, PromptPlan, SessionId, ToolPolicy,
};
use openbot_memory::MemoryStoreMemory;
use openbot_server::A2aConfig;
use openbot_server::compose_with;
use openbot_store::{
    InMemoryBotRegistry, MemoryBindingStore, MemoryConversationStore, MemorySessionLog,
    MemorySessionRecordStore, SessionLog, SessionRecordStore,
};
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
    bot_bus: BotBus,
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
    let bot_bus = BotBus::default();
    let agent_ref = spec.agent_ref();
    let bots = SupervisorBots {
        bus: bot_bus.clone(),
        bindings: Arc::new(MemoryBindingStore::new()),
        conversations: Arc::new(MemoryConversationStore::new()),
        threads: Arc::new(openbot_store::InMemoryBotThreadStore::new()),
        thread_log: Arc::new(openbot_store::MemoryBotThreadLog::new()),
        chain: Arc::new(openbot_actors::bot::profile::ChainLedger::new()),
        memory: Arc::new(MemoryStoreMemory::new()),
        config: BotActorConfig::default(),
        specs: vec![BotSpec::new(
            BotId::from_string("router"),
            1,
            ModelRef::new("fake", "fake-model"),
            PromptPlan {
                system: vec!["route".to_owned()],
                project_instructions: None,
            },
            agent_ref,
            cwd.clone(),
        )],
    };
    let bus = EventBus::default();
    let bot_registry: openbot_store::SharedBotRegistry = Arc::new(InMemoryBotRegistry::new());
    let app = compose_with(
        spec,
        Arc::new(providers),
        Arc::new(tools),
        log,
        records,
        Arc::new(openbot_store::MemoryProjectStore::new()),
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
        bots,
        None,
        A2aConfig {
            edge: openbot_a2a::A2aEdgeConfig::default(),
            tasks: Arc::new(MemoryTaskStore::new()),
            card: openbot_a2a::agent_card(
                "OpenBot",
                "OpenBot coding agent",
                "http://127.0.0.1/a2a",
                "0.1.0",
            ),
        },
        Some(bot_registry),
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
        bot_bus,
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
async fn ui_page_and_session_api_expose_the_browser_contract() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server = start(
        Arc::new(MemorySessionLog::new()),
        Arc::new(MemorySessionRecordStore::new()),
        Vec::new(),
        ApprovalPolicy::Never,
        dir.path().to_path_buf(),
    )
    .await;
    let client = reqwest::Client::new();

    let html = client
        .get(url(&server, "/"))
        .send()
        .await
        .expect("ui page")
        .text()
        .await
        .expect("html");
    for needle in [
        "data-testid=\"session-list\"",
        "data-testid=\"message-input\"",
        "data-testid=\"send-button\"",
        "approve-button",
        "data-testid=\"session-details\"",
        "id=\"details-dialog\"",
        "id=\"messages\"",
    ] {
        assert!(html.contains(needle), "UI contract missing {needle}");
    }

    let session = create_session(&client, &server).await;
    let sessions: Value = client
        .get(url(&server, "/api/sessions"))
        .send()
        .await
        .expect("sessions")
        .json()
        .await
        .expect("sessions json");
    let listed = sessions
        .as_array()
        .expect("array")
        .iter()
        .find(|item| item["session_id"] == session.to_string())
        .expect("created session listed");
    assert!(listed["agent"]["id"].is_string());
    assert!(listed["status"].is_string());

    let detail: Value = client
        .get(url(&server, &format!("/api/sessions/{session}")))
        .send()
        .await
        .expect("detail")
        .json()
        .await
        .expect("detail json");
    assert_eq!(detail["session_id"], session.to_string());
    assert!(detail["cwd"].is_string());
    assert!(detail["created_at_ms"].is_number());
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

fn bot_emit(decision: Value) -> FakeExchange {
    FakeExchange::completed(response_with_tool_calls(vec![
        openbot_model::ModelToolCall {
            id: "call_bot".to_owned(),
            name: openbot_actors::bot::context::DECISION_TOOL.to_owned(),
            arguments: decision.to_string(),
        },
    ]))
}

#[tokio::test]
async fn bot_http_entry_routes_through_server_composition() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server = start(
        Arc::new(MemorySessionLog::new()),
        Arc::new(MemorySessionRecordStore::new()),
        vec![
            bot_emit(json!({"action":"ensure_session","text":"server bot task"})),
            FakeExchange::completed(response_with_text("server session answer")),
        ],
        ApprovalPolicy::Never,
        dir.path().to_path_buf(),
    )
    .await;
    let client = reqwest::Client::new();
    let mut bot_rx = server.bot_bus.subscribe();
    let response = client
        .post(url(&server, "/api/bots/conv_server/messages"))
        .json(&json!({ "text": "please inspect the repo" }))
        .send()
        .await
        .expect("bot message");
    assert_eq!(response.status(), reqwest::StatusCode::ACCEPTED);
    let dispatched = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let openbot_actors::bot::BotEvent::Dispatched { session_id, .. } =
                bot_rx.recv().await.expect("bot event")
            {
                return session_id;
            }
        }
    })
    .await
    .expect("bot dispatch timeout");
    let response = client
        .get(url(&server, "/api/bots/conv_server/messages?limit=10"))
        .send()
        .await
        .expect("messages");
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let messages: Vec<Value> = response.json().await.expect("json");
    assert!(
        messages
            .iter()
            .any(|message| message["text"] == "please inspect the repo")
    );
    assert!(messages.iter().any(|message| {
        message["role"] == "bot"
            && message["text"]
                .as_str()
                .is_some_and(|text| text.contains(&dispatched.to_string()))
    }));
}

#[tokio::test]
async fn a2a_http_card_send_get_and_idempotency() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server = start(
        Arc::new(MemorySessionLog::new()),
        Arc::new(MemorySessionRecordStore::new()),
        vec![FakeExchange::completed(response_with_text(
            "a2a server answer",
        ))],
        ApprovalPolicy::Never,
        dir.path().to_path_buf(),
    )
    .await;
    let client = reqwest::Client::new();
    let card: Value = client
        .get(url(&server, "/.well-known/agent-card.json"))
        .send()
        .await
        .expect("card")
        .json()
        .await
        .expect("card json");
    assert_eq!(card["name"], "OpenBot");
    assert_eq!(card["supportedInterfaces"][0]["protocolVersion"], "1.0");

    let send = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "SendMessage",
        "params": {
            "message": {
                "role": "ROLE_USER",
                "parts": [{"text": "hello a2a server"}],
                "messageId": "msg_a2a_server"
            }
        }
    });
    let first: Value = client
        .post(url(&server, "/a2a"))
        .json(&send)
        .send()
        .await
        .expect("send")
        .json()
        .await
        .expect("send json");
    let task_id = first["result"]["task"]["id"]
        .as_str()
        .expect("task id")
        .to_owned();
    let second: Value = client
        .post(url(&server, "/a2a"))
        .json(&send)
        .send()
        .await
        .expect("send again")
        .json()
        .await
        .expect("send json");
    assert_eq!(second["result"]["task"]["id"], task_id);

    let mut completed = None;
    for _ in 0..500 {
        let get = json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "GetTask",
            "params": {"id": task_id}
        });
        let response: Value = client
            .post(url(&server, "/a2a"))
            .json(&get)
            .send()
            .await
            .expect("get")
            .json()
            .await
            .expect("get json");
        if response["result"]["status"]["state"] == "TASK_STATE_COMPLETED" {
            completed = Some(response);
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let completed = completed.expect("task must complete");
    assert_eq!(
        completed["result"]["artifacts"][0]["parts"][0]["text"],
        "a2a server answer"
    );
}

#[tokio::test]
async fn a2a_streaming_over_http_and_last_event_id_reconnect() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server = start(
        Arc::new(MemorySessionLog::new()),
        Arc::new(MemorySessionRecordStore::new()),
        vec![FakeExchange::completed(response_with_text(
            "a2a streamed answer",
        ))],
        ApprovalPolicy::Never,
        dir.path().to_path_buf(),
    )
    .await;
    let client = reqwest::Client::new();
    let response = client
        .post(url(&server, "/a2a"))
        .json(&json!({
            "jsonrpc": "2.0",
            "id": "stream",
            "method": "SendStreamingMessage",
            "params": {
                "message": {
                    "role": "ROLE_USER",
                    "parts": [{"text": "stream it"}],
                    "messageId": "msg_a2a_stream"
                }
            }
        }))
        .send()
        .await
        .expect("stream");
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    assert!(content_type.contains("text/event-stream"), "{content_type}");
    let raw = read_sse_until(response, "\"state\":\"TASK_STATE_COMPLETED\"").await;
    assert!(raw.contains("\"artifacts\""), "{raw}");
    let task_id = find_between(&raw, "\"taskId\":\"", "\"").expect("task id");
    let last_id = raw
        .lines()
        .filter_map(|line| line.strip_prefix("id: "))
        .filter_map(|value| value.trim().parse::<u64>().ok())
        .next_back()
        .expect("last event id");
    let response = client
        .post(url(&server, "/a2a"))
        .header("last-event-id", last_id.to_string())
        .json(&json!({
            "jsonrpc": "2.0",
            "id": "resume",
            "method": "SubscribeToTask",
            "params": {"id": task_id}
        }))
        .send()
        .await
        .expect("resume");
    let resumed = read_sse_until(response, "\"state\":\"TASK_STATE_COMPLETED\"").await;
    assert!(resumed.contains("a2a streamed answer"), "{resumed}");
}

#[tokio::test]
async fn bot_profiles_crud_through_server_composition() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server = start(
        Arc::new(MemorySessionLog::new()),
        Arc::new(MemorySessionRecordStore::new()),
        Vec::new(),
        ApprovalPolicy::Never,
        dir.path().to_path_buf(),
    )
    .await;
    let client = reqwest::Client::new();

    let response = client
        .post(url(&server, "/api/bots"))
        .json(&json!({
            "name": "Server Bot",
            "soul": "You are reachable over HTTP.",
            "description": "A bot created through the server composition.",
            "level": 2
        }))
        .send()
        .await
        .expect("create");
    assert_eq!(response.status(), reqwest::StatusCode::CREATED);
    let created: Value = response.json().await.expect("created json");
    let bot_id = created["profile"]["id"]
        .as_str()
        .expect("bot id")
        .to_owned();

    let response = client
        .get(url(&server, &format!("/api/bots/{bot_id}")))
        .send()
        .await
        .expect("get");
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let fetched: Value = response.json().await.expect("fetched json");
    assert_eq!(fetched["profile"]["name"], "Server Bot");

    let response = client
        .get(url(&server, "/api/bots"))
        .send()
        .await
        .expect("list");
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let listed: Value = response.json().await.expect("listed json");
    assert_eq!(listed.as_array().expect("array").len(), 1);

    let response = client
        .delete(url(&server, &format!("/api/bots/{bot_id}")))
        .send()
        .await
        .expect("delete");
    assert_eq!(response.status(), reqwest::StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn profile_bot_thread_runs_through_server_composition() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server = start(
        Arc::new(MemorySessionLog::new()),
        Arc::new(MemorySessionRecordStore::new()),
        vec![FakeExchange::completed(response_with_text(
            "hello over http",
        ))],
        ApprovalPolicy::Never,
        dir.path().to_path_buf(),
    )
    .await;
    let client = reqwest::Client::new();

    let response = client
        .post(url(&server, "/api/bots"))
        .json(&json!({
            "name": "HTTP Thread Bot",
            "soul": "You answer over HTTP.",
            "description": "A bot used by the thread e2e.",
            "level": 1
        }))
        .send()
        .await
        .expect("create");
    assert_eq!(response.status(), reqwest::StatusCode::CREATED);
    let created: Value = response.json().await.expect("created json");
    let bot_id = created["profile"]["id"]
        .as_str()
        .expect("bot id")
        .to_owned();

    let response = client
        .post(url(&server, &format!("/api/bots/{bot_id}/threads")))
        .json(&json!({}))
        .send()
        .await
        .expect("open thread");
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let thread: Value = response.json().await.expect("thread json");
    let thread_id = thread["id"].as_str().expect("thread id").to_owned();

    let response = client
        .post(url(
            &server,
            &format!("/api/bots/{bot_id}/threads/{thread_id}/messages"),
        ))
        .json(&json!({ "text": "hi" }))
        .send()
        .await
        .expect("message");
    assert_eq!(response.status(), reqwest::StatusCode::ACCEPTED);
    let accepted: Value = response.json().await.expect("accepted json");
    assert!(accepted["turn_id"].as_str().is_some());

    let mut messages = Value::Null;
    for _ in 0..100 {
        let response = client
            .get(url(
                &server,
                &format!("/api/bots/{bot_id}/threads/{thread_id}/messages"),
            ))
            .send()
            .await
            .expect("messages");
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        messages = response.json().await.expect("messages json");
        if messages.as_array().map_or(0, |values| values.len()) >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let rows = messages.as_array().expect("array");
    assert!(
        rows.iter()
            .any(|row| row["role"] == "user" && row["text"] == "hi")
    );
    assert!(
        rows.iter()
            .any(|row| row["role"] == "bot" && row["text"] == "hello over http")
    );
}

async fn read_sse_until(response: reqwest::Response, needle: &str) -> String {
    let mut stream = response.bytes_stream();
    let mut raw = String::new();
    let future = async {
        while let Some(chunk) = stream.next().await {
            raw.push_str(&String::from_utf8_lossy(&chunk.expect("chunk")));
            if raw.contains(needle) {
                return;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(5), future)
        .await
        .expect("sse timeout");
    raw
}

fn find_between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let start = text.find(start)? + start.len();
    let rest = &text[start..];
    let end = rest.find(end)?;
    Some(&rest[..end])
}
