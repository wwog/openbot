use std::collections::HashSet;

use super::*;

#[test]
fn generated_ids_are_unique_and_prefixed() {
    let mut seen = HashSet::new();
    for _ in 0..10_000 {
        let id = SessionId::generate();
        assert!(id.as_str().starts_with("sess_"));
        assert!(seen.insert(id), "generated duplicate id");
    }
}

#[test]
fn ids_roundtrip_serde_and_preserve_order() {
    let a = TurnId::from_string("turn_a");
    let b = TurnId::from_string("turn_b");
    assert!(a < b);
    let json = serde_json::to_string(&a).expect("serialize id");
    assert_eq!(json, "\"turn_a\"");
    let back: TurnId = serde_json::from_str(&json).expect("deserialize id");
    assert_eq!(back, a);
}

#[test]
fn agent_ref_displays_and_orders_by_version() {
    let agent = AgentId::from_string("coder");
    assert_eq!(AgentRef::new(agent.clone(), 2).to_string(), "coder/v2");
    assert!(AgentRef::new(agent.clone(), 2) < AgentRef::new(agent, 10));
}

#[test]
fn empty_external_id_is_not_rejected_here() {
    // 格式校验属于网关；core 不在每次构造时 panic。
    assert!(SessionId::from_string("").is_empty());
}
