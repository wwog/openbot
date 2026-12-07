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
