use super::*;
use openbot_core::{BotBudgets, BotTurnId};

fn budgets() -> BotBudgets {
    BotBudgets::default()
}

fn turn() -> BotTurnId {
    BotTurnId::generate()
}

#[test]
fn root_starts_at_one_turn_and_zero_hop() {
    let now = 1_000;
    let root = ChainEnvelope::root(turn(), now, &budgets());
    assert_eq!(root.hop, 0);
    assert_eq!(root.turns, 1);
    assert_eq!(root.fanout, 0);
    assert_eq!(root.cost_units, 1);
    assert_eq!(root.deadline_ms, now + budgets().chain_deadline_ms);
    assert!(root.validate(now, &budgets()).is_ok());
}

#[test]
fn child_increments_and_checks_hop_limit() {
    let now = 1_000;
    let mut limits = budgets();
    limits.max_chain_hops = 1;
    let root = ChainEnvelope::root(turn(), now, &limits);
    let child = root
        .child(turn(), now + 1, &limits, BotIntent::Consult)
        .expect("first hop");
    assert_eq!(child.hop, 1);
    assert_eq!(child.turns, 2);
    assert_eq!(child.intent, BotIntent::Consult);
    let error = child
        .child(turn(), now + 2, &limits, BotIntent::Chat)
        .expect_err("hop limit");
    assert!(matches!(error, ChainLimitError::Hops { limit: 1 }));
}

#[test]
fn child_checks_turn_fanout_and_cost_limits() {
    let now = 1_000;
    let mut limits = budgets();
    limits.max_chain_turns = 1;
    let root = ChainEnvelope::root(turn(), now, &limits);
    assert!(matches!(
        root.child(turn(), now + 1, &limits, BotIntent::Chat),
        Err(ChainLimitError::Turns { limit: 1 })
    ));

    let mut limits = budgets();
    limits.max_chain_fanout = 1;
    let root = ChainEnvelope::root(turn(), now, &limits);
    let child = root
        .child(turn(), now + 1, &limits, BotIntent::Chat)
        .expect("first fanout");
    assert!(matches!(
        child.child(turn(), now + 2, &limits, BotIntent::Chat),
        Err(ChainLimitError::Fanout { limit: 1 })
    ));

    let mut limits = budgets();
    limits.max_chain_cost = 1;
    let root = ChainEnvelope::root(turn(), now, &limits);
    assert!(matches!(
        root.child(turn(), now + 1, &limits, BotIntent::Chat),
        Err(ChainLimitError::Cost { limit: 1 })
    ));
}

#[test]
fn deadline_is_checked_on_child_and_validate() {
    let now = 1_000;
    let mut limits = budgets();
    limits.chain_deadline_ms = 10;
    let root = ChainEnvelope::root(turn(), now, &limits);
    assert!(matches!(
        root.child(turn(), now + 10, &limits, BotIntent::Chat),
        Err(ChainLimitError::Deadline)
    ));
    assert!(matches!(
        root.validate(now + 10, &limits),
        Err(ChainLimitError::Deadline)
    ));
}

#[test]
fn intent_parses_stable_wire_names() {
    assert_eq!(BotIntent::parse("chat"), Some(BotIntent::Chat));
    assert_eq!(BotIntent::parse("consult"), Some(BotIntent::Consult));
    assert_eq!(BotIntent::parse("delegate"), Some(BotIntent::Delegate));
    assert_eq!(BotIntent::parse("unknown"), None);
}
