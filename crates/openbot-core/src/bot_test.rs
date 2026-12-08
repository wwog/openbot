use super::*;
use crate::ids::AgentId;

fn spec() -> BotSpec {
    BotSpec::new(
        BotId::from_string("router"),
        1,
        ModelRef::new("fake", "fake-model"),
        PromptPlan {
            system: vec!["route".to_owned()],
            project_instructions: None,
        },
        AgentRef::new(AgentId::from_string("coder"), 1),
        PathBuf::from("/tmp/ws"),
    )
}

#[test]
fn valid_spec_and_round_cap() {
    let mut spec = spec();
    spec.validate().expect("valid");
    assert_eq!(spec.effective_rounds(), 2);
    spec.max_model_rounds = 9;
    assert_eq!(spec.effective_rounds(), 2);
}

#[test]
fn invalid_rounds_and_ttl_are_rejected() {
    let mut spec = spec();
    spec.max_model_rounds = 0;
    spec.validate().expect_err("rounds 0");
    spec.max_model_rounds = 3;
    spec.validate().expect_err("rounds 3");
    spec.max_model_rounds = 2;
    spec.binding_ttl_ms = 0;
    spec.validate().expect_err("ttl");
}

#[test]
fn decision_requires_fields_per_action() {
    BotDecision {
        action: BotDecisionAction::Reply,
        text: Some("hi".to_owned()),
        session_id: None,
        reason: None,
        remember: None,
    }
    .validate()
    .expect("reply");

    BotDecision {
        action: BotDecisionAction::Dispatch,
        text: Some("do it".to_owned()),
        session_id: None,
        reason: None,
        remember: None,
    }
    .validate()
    .expect_err("dispatch needs session");

    BotDecision {
        action: BotDecisionAction::Dispatch,
        text: None,
        session_id: Some(SessionId::from_string("sess_1")),
        reason: None,
        remember: None,
    }
    .validate()
    .expect_err("dispatch needs text");

    BotDecision {
        action: BotDecisionAction::Ignore,
        text: None,
        session_id: None,
        reason: None,
        remember: None,
    }
    .validate()
    .expect("ignore");
}

#[test]
fn decision_roundtrips_with_snake_case_action() {
    let decision = BotDecision {
        action: BotDecisionAction::EnsureSession,
        text: Some("inspect repo".to_owned()),
        session_id: None,
        reason: Some("no binding".to_owned()),
        remember: None,
    };
    let json = serde_json::to_value(&decision).expect("json");
    assert_eq!(json["action"], "ensure_session");
    let back: BotDecision = serde_json::from_value(json).expect("back");
    assert_eq!(back, decision);
}

fn bot_profile() -> BotProfile {
    BotProfile::new(
        BotId::from_string("bot_1"),
        1,
        "Researcher",
        "You are a careful researcher.",
        DiscoveryCard::new("A researcher who reads before answering.").expect("card"),
        BotLevel::new(3),
        BotVisibility::Public,
        BotScope::default_scope(),
        AgentRef::new(AgentId::from_string("coder"), 1),
        SessionTemplate::new(PathBuf::from("/tmp/ws")),
    )
}

#[test]
fn valid_profile_and_card() {
    let profile = bot_profile();
    profile.validate().expect("valid");
    assert_eq!(profile.level.get(), 3);
    assert_eq!(profile.scope.as_str(), "default");
    assert!(!profile.memory.session_turn_enabled);
    let card = profile.card();
    assert_eq!(card.id, profile.id);
    assert_eq!(card.description, profile.discovery.description);
    assert_eq!(card.level, profile.level);
    assert_eq!(card.visibility, BotVisibility::Public);
}

#[test]
fn profile_rejects_invalid_fields() {
    let mut profile = bot_profile();
    profile.version = 0;
    profile.validate().expect_err("version");

    let mut profile = bot_profile();
    profile.name = "  ".to_owned();
    profile.validate().expect_err("name");

    let mut profile = bot_profile();
    profile.soul.clear();
    profile.validate().expect_err("soul");

    let mut profile = bot_profile();
    profile.discovery.description = "x".repeat(DiscoveryCard::MAX_DESCRIPTION_CHARS + 1);
    profile.validate().expect_err("discovery length");

    let mut profile = bot_profile();
    profile.budgets.max_steps = 0;
    profile.validate().expect_err("budgets");
}

#[test]
fn scope_validation_and_defaults() {
    assert_eq!(BotScope::default().as_str(), "default");
    assert!(BotScope::new("team-a_1").is_ok());
    assert!(BotScope::new("").is_err());
    assert!(BotScope::new("bad scope").is_err());
}

#[test]
fn content_hash_is_stable_and_sensitive() {
    let profile = bot_profile();
    let first = profile.compute_content_hash();
    assert_eq!(first, profile.compute_content_hash());
    let mut changed = profile.clone();
    changed.soul.push_str(" Be concise.");
    assert_ne!(first, changed.compute_content_hash());
}

#[test]
fn visibility_roundtrips_as_snake_case() {
    let json = serde_json::to_value(BotVisibility::Scope).expect("json");
    assert_eq!(json, serde_json::json!("scope"));
    let back: BotVisibility = serde_json::from_value(json).expect("back");
    assert_eq!(back, BotVisibility::Scope);
}
