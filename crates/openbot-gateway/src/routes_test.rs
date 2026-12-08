use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use kameo::actor::Spawn;
use openbot_actors::bot::{BotActorConfig, BotBus, BotEvent};
use openbot_actors::bus::EventBus;
use openbot_actors::node::remote::RemoteNodeService;
use openbot_actors::node::{
    EventAck, EventBatch, HeartbeatAck, MemoryEventSink, NodeError, NodePeer, RemoteCommandAck,
    RemoteCommandEnvelope, SupervisorNodeService,
};
use openbot_actors::session::SessionConfig;
use openbot_actors::supervisor::{EnsureSession, SupervisorActor, SupervisorBots, SupervisorInit};
use openbot_core::{
    AgentId, AgentRef, ApprovalPolicy, BotId, BotScope, BotSpec, BotThread, ModelRef, PromptPlan,
    SessionId, SessionOwner, SessionSpec, ToolPolicy,
};
use openbot_memory::MemoryStoreMemory;
use openbot_store::{
    BotThreadStore, InMemoryBotRegistry, InMemoryBotThreadStore, MemoryBindingStore,
    MemoryConversationStore, MemoryProjectStore, MemorySessionLog, MemorySessionRecordStore,
    SessionLog,
};
use openbot_testkit::fake_model::{
    FakeExchange, FakeModelProvider, fake_capabilities, response_with_text,
    response_with_tool_calls,
};
use openbot_tools::ToolRegistry;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::*;
use crate::models_config::ModelRegistry;
use crate::state::{BotGateway, GatewayState};

struct App {
    _dir: tempfile::TempDir,
    router: Router,
    bus: EventBus,
    log: Arc<MemorySessionLog>,
    supervisor: kameo::actor::ActorRef<SupervisorActor>,
    model: Arc<FakeModelProvider>,
    bot_bus: BotBus,
    bot_threads: Arc<InMemoryBotThreadStore>,
}

async fn app(exchanges: Vec<FakeExchange>, approval: ApprovalPolicy) -> App {
    app_with_token(exchanges, approval, None).await
}

async fn app_with_token(
    exchanges: Vec<FakeExchange>,
    approval: ApprovalPolicy,
    admin_token: Option<String>,
) -> App {
    let dir = tempfile::tempdir().expect("tempdir");
    let model = Arc::new(FakeModelProvider::new(fake_capabilities(), exchanges));
    let mut providers = openbot_actors::agent::StaticProviderResolver::new();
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
        allow: vec!["shell".to_owned()],
        deny: vec![],
        approval,
    });
    let agent = spec.agent_ref();
    let bot_bus = BotBus::default();
    let bot_conversations = Arc::new(MemoryConversationStore::new());
    let bot_memory = Arc::new(MemoryStoreMemory::new());
    let bot_threads = Arc::new(InMemoryBotThreadStore::new());
    let bot_thread_log = Arc::new(openbot_store::MemoryBotThreadLog::new());
    let bots = SupervisorBots {
        bus: bot_bus.clone(),
        bindings: Arc::new(MemoryBindingStore::new()),
        conversations: bot_conversations.clone(),
        threads: bot_threads.clone(),
        thread_log: bot_thread_log.clone(),
        chain: Arc::new(openbot_actors::bot::profile::ChainLedger::new()),
        memory: bot_memory.clone(),
        config: BotActorConfig::default(),
        specs: vec![BotSpec::new(
            BotId::from_string("router"),
            1,
            ModelRef::new("fake", "fake-model"),
            PromptPlan {
                system: vec!["route".to_owned()],
                project_instructions: None,
            },
            agent.clone(),
            dir.path().to_path_buf(),
        )],
    };
    let log = Arc::new(MemorySessionLog::new());
    let bus = EventBus::default();
    let bot_registry = Arc::new(InMemoryBotRegistry::new());
    let supervisor = SupervisorActor::spawn(SupervisorInit {
        log: log.clone(),
        records: Arc::new(MemorySessionRecordStore::new()),
        bus: bus.clone(),
        clock: Arc::new(openbot_core::SystemClock),
        providers: Arc::new(providers),
        tools: Arc::new(ToolRegistry::new()),
        config: SessionConfig {
            approval_timeout_ms: 5_000,
            ..SessionConfig::default()
        },
        initial_agents: vec![spec],
        initial_records: Vec::new(),
        bots,
        projects: None,
    });
    let state = GatewayState::new(
        supervisor.clone(),
        log.clone(),
        bus.clone(),
        agent,
        dir.path().to_path_buf(),
    )
    .with_bot(BotGateway {
        bus: bot_bus.clone(),
        default_bot_id: BotId::from_string("router"),
        conversations: bot_conversations,
    })
    .with_projects(Arc::new(MemoryProjectStore::new()))
    .with_bot_registry(Some(bot_registry.clone()))
    .with_bot_memory(Some(bot_memory))
    .with_bot_threads(Some(bot_threads.clone()))
    .with_bot_thread_log(Some(bot_thread_log))
    .with_server_info(ServerInfo {
        provider: "fake".to_owned(),
        model: "fake-model".to_owned(),
        protocol: "chat_completions".to_owned(),
        base_url: "http://127.0.0.1:1".to_owned(),
        api_key_configured: true,
        workspace: dir.path().display().to_string(),
        agent: "coder/v1".to_owned(),
    })
    .with_models(Some(Arc::new(
        ModelRegistry::load(dir.path().join("models.json")).expect("models registry"),
    )))
    .with_admin_token(admin_token);
    App {
        _dir: dir,
        router: router(state),
        bus,
        log,
        supervisor,
        model,
        bot_bus,
        bot_threads,
    }
}

async fn call(app: &App, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(body.map_or_else(Body::empty, |value| {
            Body::from(serde_json::to_vec(&value).expect("json"))
        }))
        .expect("request");
    let response = app.router.clone().oneshot(request).await.expect("response");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

async fn create_session(app: &App) -> SessionId {
    let (status, body) = call(app, Method::POST, "/api/sessions", Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK, "create: {body}");
    SessionId::from_string(body["session_id"].as_str().expect("session_id").to_owned())
}

async fn wait_terminal(
    rx: &mut tokio::sync::broadcast::Receiver<openbot_core::SessionStreamEvent>,
    session_id: &SessionId,
) -> openbot_core::EventEnvelope {
    let future = async {
        loop {
            match rx.recv().await {
                Ok(openbot_core::SessionStreamEvent::Durable { event })
                    if &event.session_id == session_id && event.payload.is_terminal() =>
                {
                    return *event;
                }
                Ok(_) => continue,
                Err(error) => panic!("bus closed: {error}"),
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(5), future)
        .await
        .expect("terminal timeout")
}

#[tokio::test]
async fn health_and_readiness_are_exposed() {
    let app = app(Vec::new(), ApprovalPolicy::Never).await;
    let (status, _) = call(&app, Method::GET, "/healthz", None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&app, Method::GET, "/readyz", None).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn provider_settings_round_trip_with_plaintext_key() {
    let app = app(Vec::new(), ApprovalPolicy::Never).await;

    let (status, body) = call(&app, Method::GET, "/api/providers", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body[0]["id"], "deepseek");
    assert_eq!(body[0]["apiKey"], "");

    let (status, body) = call(
        &app,
        Method::POST,
        "/api/providers",
        Some(serde_json::json!({
            "id": "deepseek",
            "name": "Renamed",
            "api": "chat",
            "baseUrl": "http://127.0.0.1:1",
            "apiKey": "sk-test",
            "enabled": true,
            "models": [{
                "id": "deepseek-chat",
                "contextWindow": 128000,
                "maxOutputTokens": 8192,
                "enabled": true
            }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["name"], "Renamed");
    assert_eq!(body["apiKey"], "sk-test");

    let (status, body) = call(
        &app,
        Method::PUT,
        "/api/model-defaults",
        Some(serde_json::json!({
            "defaultModel": { "provider": "deepseek", "model": "deepseek-chat" },
            "fastModel": null
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["defaultModel"]["model"], "deepseek-chat");

    let (status, _) = call(&app, Method::GET, "/api/models", None).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn server_info_reports_provider_without_secret() {
    let app = app(Vec::new(), ApprovalPolicy::Never).await;
    let (status, body) = call(&app, Method::GET, "/api/server", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["provider"], "deepseek");
    assert_eq!(body["model"], "deepseek-chat");
    assert_eq!(body["api_key_configured"], false);
    assert!(body.get("api_key").is_none());
}

#[tokio::test]
async fn create_list_get_and_message_roundtrip() {
    let app = app(
        vec![FakeExchange::completed(response_with_text("gateway ok"))],
        ApprovalPolicy::Never,
    )
    .await;
    let session_id = create_session(&app).await;
    let (status, sessions) = call(&app, Method::GET, "/api/sessions", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(sessions.as_array().expect("array").len(), 1);
    let (status, info) = call(
        &app,
        Method::GET,
        &format!("/api/sessions/{session_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(info["status"], "idle");

    let mut rx = app.bus.subscribe();
    let (status, accepted) = call(
        &app,
        Method::POST,
        &format!("/api/sessions/{session_id}/messages"),
        Some(json!({ "text": "hello" })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "send: {accepted}");
    assert_eq!(accepted["queue_position"], 1);
    let terminal = wait_terminal(&mut rx, &session_id).await;
    assert!(matches!(
        terminal.payload,
        openbot_core::EventPayload::TurnCompleted { .. }
    ));
    assert_eq!(app.model.requests().len(), 1);
}

#[tokio::test]
async fn bot_owned_sessions_are_hidden_from_the_sessions_tab() {
    let app = app(Vec::new(), ApprovalPolicy::Never).await;
    let bot_id = create_profile_bot(&app).await;
    let spec = SessionSpec::new(
        AgentRef::new(AgentId::from_string("coder"), 1),
        app._dir.path().to_path_buf(),
    )
    .with_owner(SessionOwner::Bot {
        bot_id: BotId::from_string(bot_id.clone()),
    });
    let session = app
        .supervisor
        .ask(EnsureSession { spec })
        .await
        .expect("ensure")
        .result
        .expect("session");
    let session_id = session.session_id.as_str().to_owned();

    let (status, sessions) = call(&app, Method::GET, "/api/sessions", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        sessions
            .as_array()
            .expect("array")
            .iter()
            .all(|row| row["session_id"] != session_id),
        "bot session leaked into Sessions tab: {sessions}"
    );

    let (status, sessions) = call(&app, Method::GET, "/api/sessions?include_bot=true", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        sessions
            .as_array()
            .expect("array")
            .iter()
            .any(|row| row["session_id"] == session_id)
    );

    let (status, owned) = call(
        &app,
        Method::GET,
        &format!("/api/bots/{bot_id}/sessions"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{owned}");
    assert!(
        owned
            .as_array()
            .expect("array")
            .iter()
            .any(|row| row["session_id"] == session_id)
    );
}

#[tokio::test]
async fn empty_message_is_rejected_with_actionable_error() {
    let app = app(Vec::new(), ApprovalPolicy::Never).await;
    let session_id = create_session(&app).await;
    let (status, body) = call(
        &app,
        Method::POST,
        &format!("/api/sessions/{session_id}/messages"),
        Some(json!({ "text": "   " })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    assert!(body["error"]["next"].as_str().is_some());
}

#[tokio::test]
async fn unknown_session_is_404() {
    let app = app(Vec::new(), ApprovalPolicy::Never).await;
    let (status, body) = call(&app, Method::GET, "/api/sessions/sess_missing", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "not_found");
}

#[tokio::test]
async fn approval_can_be_resolved_over_http() {
    let call_tool = openbot_model::ModelToolCall {
        id: "call_1".to_owned(),
        name: "shell".to_owned(),
        arguments: r#"{"command":"printf approved"}"#.to_owned(),
    };
    let app = app(
        vec![
            FakeExchange::completed(response_with_tool_calls(vec![call_tool])),
            FakeExchange::completed(response_with_text("done")),
        ],
        ApprovalPolicy::Always,
    )
    .await;
    let session_id = create_session(&app).await;
    let mut rx = app.bus.subscribe();
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("/api/sessions/{session_id}/messages"),
        Some(json!({ "text": "approve" })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let approval_id = loop {
        match rx.recv().await.expect("event") {
            openbot_core::SessionStreamEvent::Durable { event }
                if event.session_id == session_id =>
            {
                if let openbot_core::EventPayload::ApprovalRequested { approval_id, .. } =
                    event.payload
                {
                    break approval_id;
                }
            }
            _ => {}
        }
    };
    let (status, resolved) = call(
        &app,
        Method::POST,
        &format!("/api/sessions/{session_id}/approvals/{approval_id}"),
        Some(json!({ "decision": "approve" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "resolve: {resolved}");
    assert_eq!(resolved["resolved"], true);
    let terminal = wait_terminal(&mut rx, &session_id).await;
    assert!(matches!(
        terminal.payload,
        openbot_core::EventPayload::TurnCompleted { .. }
    ));
}

#[tokio::test]
async fn events_endpoint_replays_durable_frames() {
    let app = app(
        vec![FakeExchange::completed(response_with_text("replay"))],
        ApprovalPolicy::Never,
    )
    .await;
    let session_id = create_session(&app).await;
    let mut rx = app.bus.subscribe();
    call(
        &app,
        Method::POST,
        &format!("/api/sessions/{session_id}/messages"),
        Some(json!({ "text": "hello" })),
    )
    .await;
    let _ = wait_terminal(&mut rx, &session_id).await;

    let request = Request::builder()
        .method(Method::GET)
        .uri(format!("/api/sessions/{session_id}/events?from_seq=0"))
        .body(Body::empty())
        .expect("request");
    let response = app.router.clone().oneshot(request).await.expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    let mut body = response.into_body();
    let frame = tokio::time::timeout(Duration::from_secs(2), body.frame())
        .await
        .expect("frame timeout")
        .expect("frame")
        .expect("data frame");
    let data = frame.into_data().expect("data");
    let text = String::from_utf8_lossy(&data);
    assert!(text.contains("id: 1"), "frame: {text}");
    assert!(text.contains("event: durable"), "frame: {text}");
    assert!(
        text.contains("\"event\":\"session_created\""),
        "frame: {text}"
    );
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
async fn bot_http_ingests_and_streams_bot_events() {
    let app = app(
        vec![
            bot_emit(json!({
                "action": "ensure_session",
                "text": "inspect the repo",
                "remember": "用户正在检查仓库"
            })),
            FakeExchange::completed(response_with_text("session answer")),
        ],
        ApprovalPolicy::Never,
    )
    .await;
    let mut rx = app.bot_bus.subscribe();
    let sse_request = Request::builder()
        .method(Method::GET)
        .uri("/api/bots/conv_http/events")
        .body(Body::empty())
        .expect("request");
    let sse_response = app.router.clone().oneshot(sse_request).await.expect("sse");
    assert_eq!(sse_response.status(), StatusCode::OK);

    let (status, accepted) = call(
        &app,
        Method::POST,
        "/api/bots/conv_http/messages",
        Some(json!({ "text": "please inspect the repo" })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "accepted: {accepted}");
    assert_eq!(accepted["queue_position"], 1);

    let dispatched = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let BotEvent::Dispatched { session_id, .. } = rx.recv().await.expect("event") {
                return session_id;
            }
        }
    })
    .await
    .expect("dispatch timeout");
    assert!(dispatched.as_str().starts_with("sess_"));

    let mut body = sse_response.into_body();
    let mut raw = String::new();
    let frame = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let frame = body.frame().await.expect("frame").expect("data frame");
            if let Ok(data) = frame.into_data() {
                raw.push_str(&String::from_utf8_lossy(&data));
                if raw.contains("\"type\":\"dispatched\"") {
                    return raw;
                }
            }
        }
    })
    .await
    .expect("sse frame timeout");
    assert!(frame.contains("event: bot"), "frame: {frame}");

    let (status, messages) = call(
        &app,
        Method::GET,
        "/api/bots/conv_http/messages?limit=10",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let messages = messages.as_array().expect("messages");
    assert!(
        messages
            .iter()
            .any(|message| message["text"] == "please inspect the repo")
    );
    assert!(messages.iter().any(|message| {
        message["role"] == "bot"
            && message["text"]
                .as_str()
                .is_some_and(|text| text.contains("已交给会话"))
    }));
}

#[tokio::test]
async fn bot_http_rejects_empty_message() {
    let app = app(Vec::new(), ApprovalPolicy::Never).await;
    let (status, body) = call(
        &app,
        Method::POST,
        "/api/bots/conv_http/messages",
        Some(json!({ "text": "   " })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
}

#[tokio::test]
async fn admin_drain_requires_token_and_flips_readyz() {
    let app = app_with_token(
        Vec::new(),
        ApprovalPolicy::Never,
        Some("secret-token".to_owned()),
    )
    .await;
    let (status, _) = call(&app, Method::GET, "/admin/status", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let request = Request::builder()
        .method(Method::GET)
        .uri("/admin/status")
        .header("authorization", "Bearer secret-token")
        .body(Body::empty())
        .expect("request");
    let response = app.router.clone().oneshot(request).await.expect("status");
    assert_eq!(response.status(), StatusCode::OK);
    let request = Request::builder()
        .method(Method::POST)
        .uri("/admin/drain")
        .header("content-type", "application/json")
        .header("authorization", "Bearer secret-token")
        .body(Body::from(r#"{"deadline_ms":0}"#))
        .expect("request");
    let response = app.router.clone().oneshot(request).await.expect("drain");
    assert_eq!(response.status(), StatusCode::OK);
    let (status, body) = call(&app, Method::GET, "/readyz", None).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["error"]["code"], "unavailable");
}

struct InProcessPeer {
    service: Arc<SupervisorNodeService>,
}

#[async_trait::async_trait]
impl NodePeer for InProcessPeer {
    async fn heartbeat(
        &self,
        _node_id: &openbot_core::NodeId,
        at_ms: u64,
    ) -> Result<HeartbeatAck, NodeError> {
        self.service
            .heartbeat(&openbot_core::NodeId::from_string("peer"), at_ms)
            .await
    }

    async fn execute(
        &self,
        envelope: RemoteCommandEnvelope,
    ) -> Result<RemoteCommandAck, NodeError> {
        self.service.execute(&envelope).await
    }

    async fn deliver(&self, batch: EventBatch) -> Result<EventAck, NodeError> {
        self.service.deliver(&batch).await
    }
}

#[tokio::test]
async fn session_placed_on_remote_node_is_usable_through_local_gateway() {
    let app = app(
        vec![FakeExchange::completed(response_with_text("remote ok"))],
        ApprovalPolicy::Never,
    )
    .await;

    let remote_model = Arc::new(FakeModelProvider::new(
        fake_capabilities(),
        vec![FakeExchange::completed(response_with_text(
            "remote node ok",
        ))],
    ));
    let mut providers = openbot_actors::agent::StaticProviderResolver::new();
    providers.register("fake", "fake-model", remote_model.clone());
    let remote_log = Arc::new(MemorySessionLog::new());
    let remote_supervisor = SupervisorActor::spawn(SupervisorInit {
        log: remote_log.clone(),
        records: Arc::new(MemorySessionRecordStore::new()),
        bus: EventBus::default(),
        clock: Arc::new(openbot_core::SystemClock),
        providers: Arc::new(providers),
        tools: Arc::new(ToolRegistry::new()),
        config: SessionConfig::default(),
        initial_agents: vec![
            openbot_core::AgentSpec::new(
                AgentId::from_string("coder"),
                1,
                ModelRef::new("fake", "fake-model"),
                PromptPlan {
                    system: vec!["remote".to_owned()],
                    project_instructions: None,
                },
            )
            .with_tools(ToolPolicy {
                allow: vec![],
                deny: vec![],
                approval: ApprovalPolicy::Never,
            }),
        ],
        initial_records: Vec::new(),
        bots: SupervisorBots::default(),
        projects: None,
    });
    let node_id = openbot_core::NodeId::from_string("worker-1");
    app.supervisor
        .ask(openbot_actors::supervisor::RegisterNode {
            node_id: node_id.clone(),
            peer: Arc::new(InProcessPeer {
                service: Arc::new(SupervisorNodeService::new(
                    remote_supervisor,
                    Arc::new(openbot_core::SystemClock),
                    15_000,
                    Arc::new(MemoryEventSink::new()),
                    remote_log.clone(),
                )),
            }),
        })
        .await
        .expect("register node");

    let (status, created) = call(
        &app,
        Method::POST,
        "/api/sessions",
        Some(json!({ "node": "worker-1" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create remote: {created}");
    assert_eq!(created["node"], "worker-1");
    let session_id = SessionId::from_string(
        created["session_id"]
            .as_str()
            .expect("session_id")
            .to_owned(),
    );

    let (status, info) = call(
        &app,
        Method::GET,
        &format!("/api/sessions/{session_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(info["node"], "worker-1");

    let mut rx = app.bus.subscribe();
    let (status, accepted) = call(
        &app,
        Method::POST,
        &format!("/api/sessions/{session_id}/messages"),
        Some(json!({ "text": "proxied hello" })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "send: {accepted}");
    let terminal = wait_terminal(&mut rx, &session_id).await;
    assert!(matches!(
        terminal.payload,
        openbot_core::EventPayload::TurnCompleted { .. }
    ));
    assert_eq!(remote_model.requests().len(), 1);
    assert_eq!(app.model.requests().len(), 0);
    assert!(
        app.log
            .read_all(&session_id)
            .await
            .expect("mirror")
            .iter()
            .any(|event| matches!(
                event.payload,
                openbot_core::EventPayload::TurnCompleted { .. }
            ))
    );
}

#[tokio::test]
async fn projects_can_be_created_listed_and_filter_sessions() {
    let app = app(Vec::new(), ApprovalPolicy::Never).await;
    let root = app._dir.path().to_string_lossy().to_string();
    let (status, project) = call(
        &app,
        Method::POST,
        "/api/projects",
        Some(json!({ "name": "openbot", "root_path": root, "memory_enabled": true })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{project}");
    assert_eq!(project["memory_enabled"], true);
    let project_id = project["id"].as_str().expect("project id").to_owned();

    let (status, updated) = call(
        &app,
        Method::PATCH,
        &format!("/api/projects/{project_id}/memory"),
        Some(json!({ "enabled": false })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["memory_enabled"], false);

    let (status, projects) = call(&app, Method::GET, "/api/projects", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(projects.as_array().unwrap().len(), 1);

    let (status, session) = call(
        &app,
        Method::POST,
        "/api/sessions",
        Some(json!({
            "agent_id": "coder",
            "name": "Fix login",
            "project_id": project_id,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{session}");
    assert_eq!(session["name"], "Fix login");
    assert_eq!(session["project_id"], project_id);

    let (status, sessions) = call(
        &app,
        Method::GET,
        &format!("/api/sessions?project_id={project_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(sessions.as_array().unwrap().len(), 1);

    let (status, _) = call(
        &app,
        Method::GET,
        "/api/sessions?project_id=proj-missing",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn session_with_unknown_project_is_rejected() {
    let app = app(Vec::new(), ApprovalPolicy::Never).await;
    let (status, body) = call(
        &app,
        Method::POST,
        "/api/sessions",
        Some(json!({ "agent_id": "coder", "project_id": "proj-missing" })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

#[tokio::test]
async fn session_can_be_renamed_and_project_delete_detaches_session() {
    let app = app(Vec::new(), ApprovalPolicy::Never).await;
    let root = app._dir.path().to_string_lossy().to_string();
    let (_, project) = call(
        &app,
        Method::POST,
        "/api/projects",
        Some(json!({ "name": "temp", "root_path": root })),
    )
    .await;
    let project_id = project["id"].as_str().unwrap().to_owned();
    let (_, session) = call(
        &app,
        Method::POST,
        "/api/sessions",
        Some(json!({ "agent_id": "coder", "project_id": project_id })),
    )
    .await;
    let session_id = session["session_id"].as_str().unwrap().to_owned();

    let (status, renamed) = call(
        &app,
        Method::PATCH,
        &format!("/api/sessions/{session_id}"),
        Some(json!({ "name": "Renamed" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{renamed}");
    assert_eq!(renamed["name"], "Renamed");

    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/api/projects/{project_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, session) = call(
        &app,
        Method::GET,
        &format!("/api/sessions/{session_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        session.get("project_id").is_none(),
        "session must be free: {session}"
    );
}

#[tokio::test]
async fn bot_profiles_can_be_created_listed_read_and_deleted() {
    let app = app(Vec::new(), ApprovalPolicy::Never).await;

    let (status, created) = call(
        &app,
        Method::POST,
        "/api/bots",
        Some(json!({
            "name": "Researcher",
            "soul": "You read before answering.",
            "description": "A careful researcher.",
            "tags": ["research"],
            "level": 3
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["profile"]["visibility"], "public");
    assert_eq!(created["profile"]["scope"], "default");
    let bot_id = created["profile"]["id"]
        .as_str()
        .expect("bot id")
        .to_owned();

    let (status, listed) = call(&app, Method::GET, "/api/bots", None).await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert_eq!(listed.as_array().expect("array").len(), 1);
    assert_eq!(listed[0]["profile"]["id"], bot_id);

    let (status, fetched) = call(&app, Method::GET, &format!("/api/bots/{bot_id}"), None).await;
    assert_eq!(status, StatusCode::OK, "{fetched}");
    assert_eq!(fetched["profile"]["name"], "Researcher");

    let (status, card) = call(&app, Method::GET, &format!("/api/bots/{bot_id}/card"), None).await;
    assert_eq!(status, StatusCode::OK, "{card}");
    assert_eq!(card["description"], "A careful researcher.");
    assert_eq!(card["level"], 3);
    assert_eq!(card["visibility"], "public");
    assert_eq!(card["scope"], "default");

    let (status, _) = call(&app, Method::DELETE, &format!("/api/bots/{bot_id}"), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, Method::GET, &format!("/api/bots/{bot_id}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn bot_list_filters_by_visibility_scope_and_level() {
    let app = app(Vec::new(), ApprovalPolicy::Never).await;
    for body in [
        json!({
            "name": "Public",
            "soul": "public soul",
            "description": "public bot",
            "level": 2
        }),
        json!({
            "name": "Team",
            "soul": "team soul",
            "description": "team bot",
            "level": 1,
            "scope": "team",
            "visibility": "scope"
        }),
    ] {
        let (status, created) = call(&app, Method::POST, "/api/bots", Some(body)).await;
        assert_eq!(status, StatusCode::CREATED, "{created}");
    }

    let (status, public) = call(&app, Method::GET, "/api/bots?visibility=public", None).await;
    assert_eq!(status, StatusCode::OK, "{public}");
    assert_eq!(public.as_array().expect("array").len(), 1);
    assert_eq!(public[0]["profile"]["name"], "Public");

    let (status, team) = call(&app, Method::GET, "/api/bots?scope=team", None).await;
    assert_eq!(status, StatusCode::OK, "{team}");
    assert_eq!(team.as_array().expect("array").len(), 1);
    assert_eq!(team[0]["profile"]["name"], "Team");

    let (status, low) = call(&app, Method::GET, "/api/bots?max_level=1", None).await;
    assert_eq!(status, StatusCode::OK, "{low}");
    assert_eq!(low.as_array().expect("array").len(), 1);
    assert_eq!(low[0]["profile"]["name"], "Team");
}

#[tokio::test]
async fn bot_create_rejects_invalid_discovery_and_visibility_without_scope() {
    let app = app(Vec::new(), ApprovalPolicy::Never).await;
    let long = "x".repeat(201);
    let (status, body) = call(
        &app,
        Method::POST,
        "/api/bots",
        Some(json!({
            "name": "Bad",
            "soul": "soul",
            "description": long
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    let (status, body) = call(
        &app,
        Method::POST,
        "/api/bots",
        Some(json!({
            "name": "Bad",
            "soul": "soul",
            "description": "ok",
            "visibility": "scope"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

async fn create_profile_bot(app: &App) -> String {
    let (status, created) = call(
        app,
        Method::POST,
        "/api/bots",
        Some(json!({
            "name": "Thread Bot",
            "soul": "You are a careful bot.",
            "description": "A bot used by the thread test.",
            "level": 1
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    created["profile"]["id"]
        .as_str()
        .expect("bot id")
        .to_owned()
}

async fn open_profile_thread(app: &App, bot_id: &str) -> String {
    let (status, thread) = call(
        app,
        Method::POST,
        &format!("/api/bots/{bot_id}/threads"),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{thread}");
    thread["id"].as_str().expect("thread id").to_owned()
}

async fn wait_thread_messages(app: &App, bot_id: &str, thread_id: &str, min: usize) -> Value {
    for _ in 0..100 {
        let (status, body) = call(
            app,
            Method::GET,
            &format!("/api/bots/{bot_id}/threads/{thread_id}/messages"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        if body.as_array().map_or(0, Vec::len) >= min {
            return body;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("bot messages did not arrive");
}

#[tokio::test]
async fn profile_bot_thread_runs_read_only_turn_and_replies() {
    let app = app(
        vec![FakeExchange::completed(response_with_text(
            "hello from bot",
        ))],
        ApprovalPolicy::Never,
    )
    .await;
    let bot_id = create_profile_bot(&app).await;
    let thread_id = open_profile_thread(&app, &bot_id).await;
    let (status, accepted) = call(
        &app,
        Method::POST,
        &format!("/api/bots/{bot_id}/threads/{thread_id}/messages"),
        Some(json!({ "text": "hi" })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{accepted}");
    assert!(accepted["turn_id"].as_str().is_some());

    let messages = wait_thread_messages(&app, &bot_id, &thread_id, 2).await;
    let rows = messages.as_array().expect("array");
    assert!(
        rows.iter()
            .any(|row| row["role"] == "user" && row["text"] == "hi")
    );
    assert!(
        rows.iter()
            .any(|row| row["role"] == "bot" && row["text"] == "hello from bot")
    );
}

#[tokio::test]
async fn profile_bot_turn_writes_durable_thread_log() {
    let app = app(
        vec![FakeExchange::completed(response_with_text("logged reply"))],
        ApprovalPolicy::Never,
    )
    .await;
    let bot_id = create_profile_bot(&app).await;
    let thread_id = open_profile_thread(&app, &bot_id).await;
    let (status, accepted) = call(
        &app,
        Method::POST,
        &format!("/api/bots/{bot_id}/threads/{thread_id}/messages"),
        Some(json!({ "text": "log me" })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{accepted}");
    let _ = wait_thread_messages(&app, &bot_id, &thread_id, 2).await;

    let (status, events) = call(
        &app,
        Method::GET,
        &format!("/api/bots/{bot_id}/threads/{thread_id}/log"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{events}");
    let events = events.as_array().expect("events array");
    let kinds = events
        .iter()
        .filter_map(|event| event["kind"].as_str())
        .collect::<Vec<_>>();
    assert_eq!(kinds.first(), Some(&"thread_started"), "{kinds:?}");
    assert!(kinds.contains(&"message_appended"), "{kinds:?}");
    assert!(kinds.contains(&"turn_started"), "{kinds:?}");
    assert!(kinds.contains(&"turn_completed"), "{kinds:?}");
    let seqs = events
        .iter()
        .filter_map(|event| event["seq"].as_u64())
        .collect::<Vec<_>>();
    assert!(
        seqs.windows(2).all(|pair| pair[0] < pair[1]),
        "seq must be monotonic: {seqs:?}"
    );

    let (status, replay) = call(
        &app,
        Method::GET,
        &format!("/api/bots/{bot_id}/threads/{thread_id}/log?after=2"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{replay}");
    assert!(
        replay
            .as_array()
            .expect("replay")
            .iter()
            .all(|event| event["seq"].as_u64().is_some_and(|seq| seq > 2))
    );
}

#[tokio::test]
async fn profile_bot_thread_can_be_stopped() {
    let app = app(vec![FakeExchange::Hang], ApprovalPolicy::Never).await;
    let bot_id = create_profile_bot(&app).await;
    let thread_id = open_profile_thread(&app, &bot_id).await;
    let (status, accepted) = call(
        &app,
        Method::POST,
        &format!("/api/bots/{bot_id}/threads/{thread_id}/messages"),
        Some(json!({ "text": "hang" })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{accepted}");
    tokio::time::sleep(Duration::from_millis(50)).await;
    let (status, stopped) = call(
        &app,
        Method::POST,
        &format!("/api/bots/{bot_id}/threads/{thread_id}/stop"),
        Some(json!({ "stop_derived_sessions": true })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{stopped}");
    assert!(stopped["stopped"].as_str().is_some());
}

#[tokio::test]
async fn profile_bot_thread_is_bound_to_one_bot() {
    let app = app(Vec::new(), ApprovalPolicy::Never).await;
    let owner = create_profile_bot(&app).await;
    let other = create_profile_bot(&app).await;
    let thread_id = open_profile_thread(&app, &owner).await;

    let (status, body) = call(
        &app,
        Method::GET,
        &format!("/api/bots/{other}/threads/{thread_id}/messages"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    let (status, body) = call(
        &app,
        Method::POST,
        &format!("/api/bots/{other}/threads/{thread_id}/messages"),
        Some(json!({ "text": "hijack" })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
}

#[tokio::test]
async fn user_cannot_post_into_a_bot_dm_thread() {
    let app = app(Vec::new(), ApprovalPolicy::Never).await;
    let first = create_profile_bot(&app).await;
    let second = create_profile_bot(&app).await;
    let (left, right) = if first <= second {
        (first.clone(), second.clone())
    } else {
        (second.clone(), first.clone())
    };
    let thread_id = openbot_core::ConversationId::from_string(format!("conv_dm_{left}__{right}"));
    let thread = BotThread::bot_dm(
        thread_id.clone(),
        BotId::from_string(first.clone()),
        BotId::from_string(second.clone()),
        BotScope::default_scope(),
        1,
    );
    app.bot_threads.ensure(&thread).await.expect("dm thread");

    let (status, body) = call(
        &app,
        Method::POST,
        &format!("/api/bots/{first}/threads/{thread_id}/messages"),
        Some(json!({ "text": "inject" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "thread_not_user");

    let (status, body) = call(
        &app,
        Method::GET,
        &format!("/api/bots/{first}/threads/{thread_id}/messages"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn profile_bot_thread_must_be_registered_before_use() {
    let app = app(Vec::new(), ApprovalPolicy::Never).await;
    let bot_id = create_profile_bot(&app).await;
    let (status, body) = call(
        &app,
        Method::GET,
        &format!("/api/bots/{bot_id}/threads/conv_unregistered/messages"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
}

#[tokio::test]
async fn open_profile_thread_is_idempotent_and_listed() {
    let app = app(Vec::new(), ApprovalPolicy::Never).await;
    let bot_id = create_profile_bot(&app).await;
    let first = open_profile_thread(&app, &bot_id).await;
    let second = open_profile_thread(&app, &bot_id).await;
    assert_eq!(first, second);

    let (status, threads) = call(
        &app,
        Method::GET,
        &format!("/api/bots/{bot_id}/threads"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{threads}");
    let ids = threads
        .as_array()
        .expect("array")
        .iter()
        .filter_map(|thread| thread["id"].as_str())
        .collect::<Vec<_>>();
    assert_eq!(ids, vec![first.as_str()]);
}

#[tokio::test]
async fn profile_bot_memory_is_readable_and_written_by_remember_tool() {
    let tool_call = openbot_model::ModelToolCall {
        id: "call_1".to_owned(),
        name: "remember".to_owned(),
        arguments: json!({ "text": "prefers dark mode" }).to_string(),
    };
    let app = app(
        vec![
            FakeExchange::completed(response_with_tool_calls(vec![tool_call])),
            FakeExchange::completed(response_with_text("remembered")),
        ],
        ApprovalPolicy::Never,
    )
    .await;
    let bot_id = create_profile_bot(&app).await;
    let thread_id = open_profile_thread(&app, &bot_id).await;
    let (status, accepted) = call(
        &app,
        Method::POST,
        &format!("/api/bots/{bot_id}/threads/{thread_id}/messages"),
        Some(json!({ "text": "remember my preference" })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{accepted}");
    let _ = wait_thread_messages(&app, &bot_id, &thread_id, 2).await;

    let (status, facts) = call(
        &app,
        Method::GET,
        &format!("/api/bots/{bot_id}/memory"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{facts}");
    let facts = facts.as_array().expect("array");
    assert!(facts.iter().any(|fact| fact["text"] == "prefers dark mode"));
}

/// 渲染进程来自 file:// 或 Vite localhost，跨源预检必须放行，否则 UI 无法
/// 读取数据；非本机来源不得拿到允许头。
#[tokio::test]
async fn cors_preflight_allows_local_renderers_only() {
    let app = app(vec![], ApprovalPolicy::Never).await;

    let request = Request::builder()
        .method(Method::OPTIONS)
        .uri("/api/sessions")
        .header("origin", "http://127.0.0.1:3000")
        .header("access-control-request-method", "POST")
        .body(Body::empty())
        .expect("request");
    let response = app.router.clone().oneshot(request).await.expect("response");
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        response
            .headers()
            .get("access-control-allow-origin")
            .and_then(|value| value.to_str().ok()),
        Some("http://127.0.0.1:3000")
    );

    let request = Request::builder()
        .method(Method::OPTIONS)
        .uri("/api/sessions")
        .header("origin", "https://example.com")
        .body(Body::empty())
        .expect("request");
    let response = app.router.clone().oneshot(request).await.expect("response");
    assert!(
        response
            .headers()
            .get("access-control-allow-origin")
            .is_none(),
        "foreign origins must not be allowed"
    );
}
