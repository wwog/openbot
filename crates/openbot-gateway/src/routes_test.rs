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
use openbot_actors::supervisor::{SupervisorActor, SupervisorBots, SupervisorInit};
use openbot_core::{
    AgentId, ApprovalPolicy, BotId, BotSpec, ModelRef, PromptPlan, SessionId, ToolPolicy,
};
use openbot_memory::MemoryStoreMemory;
use openbot_store::{
    MemoryBindingStore, MemoryConversationStore, MemorySessionLog, MemorySessionRecordStore,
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
use crate::state::{BotGateway, GatewayState};

struct App {
    _dir: tempfile::TempDir,
    router: Router,
    bus: EventBus,
    log: Arc<MemorySessionLog>,
    supervisor: kameo::actor::ActorRef<SupervisorActor>,
    model: Arc<FakeModelProvider>,
    bot_bus: BotBus,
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
    let bots = SupervisorBots {
        bus: bot_bus.clone(),
        bindings: Arc::new(MemoryBindingStore::new()),
        conversations: bot_conversations.clone(),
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
            agent.clone(),
            dir.path().to_path_buf(),
        )],
    };
    let log = Arc::new(MemorySessionLog::new());
    let bus = EventBus::default();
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
    .with_admin_token(admin_token);
    App {
        _dir: dir,
        router: router(state),
        bus,
        log,
        supervisor,
        model,
        bot_bus,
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
