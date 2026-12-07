use std::sync::Arc;

use openbot_core::{AgentId, AgentSpec, ApprovalPolicy, ModelRef, PromptPlan, ToolPolicy};
use openbot_testkit::fake_model::FakeModelProvider;
use openbot_tools::ToolRegistry;

use super::*;
use crate::agent::{AgentCatalog, StaticProviderResolver};

fn resolved() -> Arc<ResolvedAgent> {
    let spec = AgentSpec::new(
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
        approval: ApprovalPolicy::Never,
    });
    let mut catalog = AgentCatalog::new();
    let reference = catalog.register(spec).expect("register");
    let mut providers = StaticProviderResolver::new();
    providers.register(
        "fake",
        "fake-model",
        Arc::new(FakeModelProvider::single_text("ok")),
    );
    catalog
        .resolve(&reference, &providers, Arc::new(ToolRegistry::new()), 1)
        .expect("resolve")
}

#[tokio::test]
async fn actor_returns_same_snapshot_and_health() {
    let snapshot = resolved();
    let actor = spawn_agent_actor(snapshot.clone());
    let returned = actor.ask(ResolveAgent).await.expect("resolve");
    assert!(Arc::ptr_eq(&snapshot, &returned));
    let health = actor.ask(AgentHealth).await.expect("health");
    assert_eq!(health.agent, snapshot.agent_ref());
    assert_eq!(health.model, "fake-model");
    assert_eq!(health.tool_count, 0);
    assert_eq!(health.mcp_server_count, 0);
    assert_eq!(health.skill_count, 0);
    assert_eq!(health.skill_issue_count, 0);
    assert!(!health.code_mode_enabled);
}
