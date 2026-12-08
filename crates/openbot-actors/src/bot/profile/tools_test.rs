use std::path::PathBuf;
use std::sync::atomic::AtomicU32;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use openbot_core::{
    AgentId, AgentRef, AgentSpec, ApprovalDecision, ApprovalId, BotId, BotLevel, BotProfile,
    BotScope, BotTurnId, BotVisibility, DiscoveryCard, ModelRef, PromptPlan, RiskLevel, SessionId,
    SessionOwner, SessionSpec, SessionStatus, SessionTemplate, ToolPolicy, TurnId,
};
use openbot_memory::MemoryStoreMemory;
use openbot_store::{BotRegistry, InMemoryBotRegistry};

use super::*;
use crate::bot::services::{BotServiceError, BotServices, BotSession};
use crate::session::{Accepted, ApprovalInfo, EnqueueTurn, SessionSnapshot};

fn profile(id: &str, scope: &str, visibility: BotVisibility) -> BotProfile {
    BotProfile::new(
        BotId::from_string(id),
        1,
        id,
        "soul",
        DiscoveryCard::new(format!("{id} description")).expect("card"),
        BotLevel::new(1),
        visibility,
        BotScope::new(scope).expect("scope"),
        AgentRef::new(AgentId::from_string("coder"), 1),
        SessionTemplate::new(PathBuf::from("/tmp/ws")),
    )
}

#[derive(Default)]
struct FakeServices {
    sessions: Mutex<Vec<BotSession>>,
    ensured: Mutex<Vec<SessionSpec>>,
    dispatched: Mutex<Vec<(SessionId, EnqueueTurn)>>,
    approvals: Mutex<Vec<(SessionId, ApprovalInfo)>>,
    resolved: Mutex<Vec<(SessionId, ApprovalId, ApprovalDecision)>>,
}

#[async_trait]
impl BotServices for FakeServices {
    async fn list_sessions(&self) -> Result<Vec<BotSession>, BotServiceError> {
        Ok(self.sessions.lock().expect("sessions").clone())
    }

    async fn ensure_session(&self, spec: SessionSpec) -> Result<BotSession, BotServiceError> {
        self.ensured.lock().expect("ensured").push(spec.clone());
        Ok(BotSession {
            session_id: SessionId::generate(),
            agent: spec.agent,
            status: SessionStatus::Active,
            cwd: spec.cwd,
            created_at_ms: 0,
        })
    }

    async fn dispatch(
        &self,
        session_id: &SessionId,
        turn: EnqueueTurn,
    ) -> Result<Accepted, BotServiceError> {
        self.dispatched
            .lock()
            .expect("dispatched")
            .push((session_id.clone(), turn.clone()));
        Ok(Accepted {
            turn_id: TurnId::generate(),
            client_msg_id: turn.client_msg_id,
            queue_position: 0,
        })
    }

    async fn query_session(
        &self,
        session_id: &SessionId,
    ) -> Result<SessionSnapshot, BotServiceError> {
        let session = self
            .sessions
            .lock()
            .expect("sessions")
            .iter()
            .find(|session| &session.session_id == session_id)
            .cloned()
            .ok_or_else(|| BotServiceError::NotFound(session_id.to_string()))?;
        let pending_approvals = self
            .approvals
            .lock()
            .expect("approvals")
            .iter()
            .filter(|(id, _)| id == session_id)
            .map(|(_, approval)| approval.clone())
            .collect();
        Ok(SessionSnapshot {
            session_id: session.session_id,
            status: session.status,
            agent: session.agent,
            queue_len: 0,
            active_turn: None,
            pending_approvals,
            last_seq: 0,
            drained: false,
        })
    }

    async fn resolve_approval(
        &self,
        session_id: &SessionId,
        approval_id: ApprovalId,
        decision: ApprovalDecision,
        _reason: Option<String>,
    ) -> Result<bool, BotServiceError> {
        self.resolved
            .lock()
            .expect("resolved")
            .push((session_id.clone(), approval_id, decision));
        Ok(true)
    }

    async fn resolve_agent_spec(&self, agent: &AgentRef) -> Result<AgentSpec, BotServiceError> {
        Ok(AgentSpec::new(
            agent.id.clone(),
            agent.version,
            ModelRef::new("fake", "fake-model"),
            PromptPlan {
                system: vec!["base".to_owned()],
                project_instructions: None,
            },
        )
        .with_tools(ToolPolicy {
            allow: vec!["exec_command".to_owned()],
            deny: Vec::new(),
            approval: openbot_core::ApprovalPolicy::default(),
        }))
    }

    async fn register_agent(&self, spec: AgentSpec) -> Result<AgentRef, BotServiceError> {
        Ok(spec.agent_ref())
    }
}

#[derive(Default)]
struct FakeMessenger {
    sent: Mutex<Vec<(BotId, String)>>,
}

#[async_trait]
impl BotMessenger for FakeMessenger {
    async fn send_message(
        &self,
        target: Arc<BotProfile>,
        _thread_id: openbot_core::ConversationId,
        text: String,
        _envelope: crate::bot::profile::chain::ChainEnvelope,
    ) -> Result<BotTurnId, String> {
        self.sent
            .lock()
            .expect("sent")
            .push((target.id.clone(), text));
        Ok(BotTurnId::generate())
    }

    async fn notify_parent_stopped(
        &self,
        _bot_id: BotId,
        _thread_id: openbot_core::ConversationId,
        _turn_id: BotTurnId,
        _parent_turn_id: BotTurnId,
    ) -> Result<(), String> {
        Ok(())
    }
}

async fn deps() -> (
    BotToolDeps,
    Arc<FakeServices>,
    Arc<InMemoryBotRegistry>,
    Arc<FakeMessenger>,
) {
    let viewer = profile("viewer", "team", BotVisibility::Public);
    let registry = Arc::new(InMemoryBotRegistry::new());
    registry.register(viewer.clone()).await.expect("viewer");
    registry
        .register(profile("public", "other", BotVisibility::Public))
        .await
        .expect("public");
    registry
        .register(profile("same-scope", "team", BotVisibility::Scope))
        .await
        .expect("same scope");
    registry
        .register(profile("private", "team", BotVisibility::Private))
        .await
        .expect("private");
    let mut lead = profile("lead", "other", BotVisibility::Public);
    lead.level = BotLevel::new(3);
    registry.register(lead).await.expect("lead");
    let services = Arc::new(FakeServices::default());
    let memory = Arc::new(MemoryStoreMemory::new());
    let messenger = Arc::new(FakeMessenger::default());
    let turn_id = BotTurnId::generate();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
        });
    let envelope =
        crate::bot::profile::chain::ChainEnvelope::root(turn_id.clone(), now, &viewer.budgets);
    (
        BotToolDeps {
            profile: Arc::new(viewer),
            thread_id: openbot_core::ConversationId::from_string("thread_1"),
            turn_id,
            envelope,
            turn_fanout: Arc::new(AtomicU32::new(0)),
            registry: Some(registry.clone()),
            services: services.clone(),
            memory,
            messenger: messenger.clone(),
        },
        services,
        registry,
        messenger,
    )
}

#[tokio::test]
async fn bot_search_returns_visible_cards_only() {
    let (deps, _services, _registry, _messenger) = deps().await;
    let tools = BotToolRegistry::new();
    let outcome = tools
        .execute("bot_search", &serde_json::json!({}), &deps)
        .await
        .expect("search");
    let cards: Vec<openbot_core::BotCard> = serde_json::from_str(&outcome.text).expect("cards");
    let ids = cards
        .iter()
        .map(|card| card.id.as_str().to_owned())
        .collect::<Vec<_>>();
    assert!(ids.contains(&"public".to_owned()));
    assert!(ids.contains(&"same-scope".to_owned()));
    assert!(!ids.contains(&"private".to_owned()));
    assert!(!ids.contains(&"viewer".to_owned()));
}

#[tokio::test]
async fn session_search_reads_directory_metadata() {
    let (deps, services, _registry, _messenger) = deps().await;
    services
        .sessions
        .lock()
        .expect("sessions")
        .push(BotSession {
            session_id: SessionId::from_string("sess_1"),
            agent: AgentRef::new(AgentId::from_string("coder"), 1),
            status: SessionStatus::Active,
            cwd: PathBuf::from("/tmp/ws"),
            created_at_ms: 0,
        });
    let tools = BotToolRegistry::new();
    let outcome = tools
        .execute(
            "session_search",
            &serde_json::json!({"query":"sess_1"}),
            &deps,
        )
        .await
        .expect("search");
    assert!(outcome.text.contains("sess_1"));
}

#[tokio::test]
async fn remember_writes_bot_scope() {
    let (deps, _services, _registry, _messenger) = deps().await;
    let tools = BotToolRegistry::new();
    tools
        .execute(
            "remember",
            &serde_json::json!({"text":"prefers concise answers"}),
            &deps,
        )
        .await
        .expect("remember");
    let facts = deps
        .memory
        .recall(
            &openbot_memory::MemoryScope::Bot {
                bot: deps.profile.id.clone(),
            },
            "concise",
            5,
        )
        .await
        .expect("recall");
    assert_eq!(facts.len(), 1);
    assert!(facts[0].text.contains("concise"));
}

#[tokio::test]
async fn dispatch_session_creates_and_dispatches_once() {
    let (deps, services, _registry, _messenger) = deps().await;
    let tools = BotToolRegistry::new();
    let outcome = tools
        .execute(
            "dispatch_session",
            &serde_json::json!({"text":"inspect repo"}),
            &deps,
        )
        .await
        .expect("dispatch");
    assert!(outcome.dispatched_session.is_some());
    assert_eq!(services.ensured.lock().expect("ensured").len(), 1);
    assert_eq!(services.dispatched.lock().expect("dispatched").len(), 1);
    let ensured = services.ensured.lock().expect("ensured");
    assert_eq!(
        ensured[0].owner,
        SessionOwner::Bot {
            bot_id: deps.profile.id.clone()
        }
    );
    assert!(ensured[0].agent.id.as_str().starts_with("bot_template_"));
    assert_eq!(
        ensured[0].metadata.get("launched_by").map(String::as_str),
        Some("bot")
    );
}

#[tokio::test]
async fn send_bot_message_enforces_visibility_and_level() {
    let (deps, _services, _registry, messenger) = deps().await;
    let tools = BotToolRegistry::new();

    tools
        .execute(
            "send_bot_message",
            &serde_json::json!({"target_bot_id":"public","text":"hello"}),
            &deps,
        )
        .await
        .expect("same level public target");
    assert_eq!(messenger.sent.lock().expect("sent").len(), 1);

    let invisible = tools
        .execute(
            "send_bot_message",
            &serde_json::json!({"target_bot_id":"private","text":"hello"}),
            &deps,
        )
        .await
        .expect_err("private target");
    assert!(invisible.contains("bot_not_visible"), "{invisible}");

    let higher = tools
        .execute(
            "send_bot_message",
            &serde_json::json!({"target_bot_id":"lead","text":"hello"}),
            &deps,
        )
        .await
        .expect_err("higher level target");
    assert!(higher.contains("bot_level_denied"), "{higher}");
}

#[tokio::test]
async fn send_bot_message_enforces_per_turn_fanout() {
    let (deps, _services, _registry, messenger) = deps().await;
    let tools = BotToolRegistry::new();
    for index in 0..deps.profile.budgets.max_fanout_per_turn {
        tools
            .execute(
                "send_bot_message",
                &serde_json::json!({
                    "target_bot_id": "public",
                    "text": format!("message {index}")
                }),
                &deps,
            )
            .await
            .expect("within fanout");
    }
    let error = tools
        .execute(
            "send_bot_message",
            &serde_json::json!({
                "target_bot_id": "public",
                "text": "too many"
            }),
            &deps,
        )
        .await
        .expect_err("fanout limit");
    assert!(error.contains("turn fanout limit"), "{error}");
    assert_eq!(
        messenger.sent.lock().expect("sent").len(),
        usize::try_from(deps.profile.budgets.max_fanout_per_turn).expect("usize")
    );
}

#[tokio::test]
async fn approval_tools_list_and_resolve_owned_session_approvals() {
    let (deps, services, _registry, _messenger) = deps().await;
    let session_id = SessionId::from_string("sess_approval");
    services
        .sessions
        .lock()
        .expect("sessions")
        .push(BotSession {
            session_id: session_id.clone(),
            agent: AgentRef::new(AgentId::from_string("coder"), 1),
            status: SessionStatus::Active,
            cwd: PathBuf::from("/tmp/ws"),
            created_at_ms: 0,
        });
    let low = ApprovalInfo {
        approval_id: ApprovalId::from_string("appr_low"),
        call_id: "call_low".to_owned(),
        tool_name: "exec_command".to_owned(),
        summary: "ls".to_owned(),
        risk: RiskLevel::Low,
        deadline_ms: 0,
    };
    services
        .approvals
        .lock()
        .expect("approvals")
        .push((session_id.clone(), low));
    let tools = BotToolRegistry::new();
    let listed = tools
        .execute("session_approvals", &serde_json::json!({}), &deps)
        .await
        .expect("list approvals");
    assert!(listed.text.contains("appr_low"), "{}", listed.text);

    let resolved = tools
        .execute(
            "resolve_session_approval",
            &serde_json::json!({
                "session_id": "sess_approval",
                "approval_id": "appr_low",
                "decision": "approve"
            }),
            &deps,
        )
        .await
        .expect("approve low risk");
    assert!(resolved.text.contains("\"resolved\":true"));
    assert_eq!(services.resolved.lock().expect("resolved").len(), 1);

    let high = ApprovalInfo {
        approval_id: ApprovalId::from_string("appr_high"),
        call_id: "call_high".to_owned(),
        tool_name: "exec_command".to_owned(),
        summary: "rm -rf /tmp/x".to_owned(),
        risk: RiskLevel::High,
        deadline_ms: 0,
    };
    services
        .approvals
        .lock()
        .expect("approvals")
        .push((session_id.clone(), high));
    let error = tools
        .execute(
            "resolve_session_approval",
            &serde_json::json!({
                "session_id": "sess_approval",
                "approval_id": "appr_high",
                "decision": "approve"
            }),
            &deps,
        )
        .await
        .expect_err("high risk needs user");
    assert!(error.contains("requires the user"), "{error}");

    tools
        .execute(
            "resolve_session_approval",
            &serde_json::json!({
                "session_id": "sess_approval",
                "approval_id": "appr_high",
                "decision": "deny"
            }),
            &deps,
        )
        .await
        .expect("deny high risk");
    assert_eq!(services.resolved.lock().expect("resolved").len(), 2);
}
