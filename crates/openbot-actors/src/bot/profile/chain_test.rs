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
fn ledger_counts_siblings_in_the_chain_total() {
    let now = 1_000;
    let mut limits = budgets();
    limits.max_chain_turns = 3;
    limits.max_chain_fanout = 2;
    let ledger = ChainLedger::new();
    let root = ChainEnvelope::root(turn(), now, &limits);

    let first = ledger
        .reserve_child(&root, turn(), now + 1, &limits, BotIntent::Consult)
        .expect("first child");
    assert_eq!(first.turns, 2);
    assert_eq!(first.fanout, 1);

    let second = ledger
        .reserve_child(&root, turn(), now + 2, &limits, BotIntent::Chat)
        .expect("second sibling");
    assert_eq!(second.turns, 3, "sibling must see the first child's turn");
    assert_eq!(second.fanout, 2);

    let error = ledger
        .reserve_child(&root, turn(), now + 3, &limits, BotIntent::Chat)
        .expect_err("chain turn total exhausted");
    assert!(matches!(error, ChainLimitError::Turns { limit: 3 }));
}

#[test]
fn ledger_checks_hop_limit_across_descendants() {
    let now = 1_000;
    let mut limits = budgets();
    limits.max_chain_hops = 1;
    let ledger = ChainLedger::new();
    let root = ChainEnvelope::root(turn(), now, &limits);
    let child = ledger
        .reserve_child(&root, turn(), now + 1, &limits, BotIntent::Consult)
        .expect("first hop");
    assert_eq!(child.hop, 1);
    let error = ledger
        .reserve_child(&child, turn(), now + 2, &limits, BotIntent::Chat)
        .expect_err("hop limit");
    assert!(matches!(error, ChainLimitError::Hops { limit: 1 }));
}

#[test]
fn ledger_checks_fanout_and_cost_limits() {
    let now = 1_000;
    let mut limits = budgets();
    limits.max_chain_fanout = 1;
    let ledger = ChainLedger::new();
    let root = ChainEnvelope::root(turn(), now, &limits);
    ledger
        .reserve_child(&root, turn(), now + 1, &limits, BotIntent::Chat)
        .expect("first fanout");
    assert!(matches!(
        ledger.reserve_child(&root, turn(), now + 2, &limits, BotIntent::Chat),
        Err(ChainLimitError::Fanout { limit: 1 })
    ));

    let mut limits = budgets();
    limits.max_chain_cost = 1;
    let ledger = ChainLedger::new();
    let root = ChainEnvelope::root(turn(), now, &limits);
    assert!(matches!(
        ledger.reserve_child(&root, turn(), now + 1, &limits, BotIntent::Chat),
        Err(ChainLimitError::Cost { limit: 1 })
    ));
}

#[test]
fn ledger_keeps_first_budget_snapshot() {
    let now = 1_000;
    let mut tight = budgets();
    tight.max_chain_turns = 2;
    let loose = budgets();
    let ledger = ChainLedger::new();
    let root = ChainEnvelope::root(turn(), now, &tight);
    ledger
        .reserve_child(&root, turn(), now + 1, &tight, BotIntent::Chat)
        .expect("first child");
    // 后续 hop 即使带更宽的预算，也不能放宽 root 的链上限。
    assert!(matches!(
        ledger.reserve_child(&root, turn(), now + 2, &loose, BotIntent::Chat),
        Err(ChainLimitError::Turns { limit: 2 })
    ));
}

#[test]
fn deadline_is_checked_on_reserve_and_validate() {
    let now = 1_000;
    let mut limits = budgets();
    limits.chain_deadline_ms = 10;
    let ledger = ChainLedger::new();
    let root = ChainEnvelope::root(turn(), now, &limits);
    assert!(matches!(
        ledger.reserve_child(&root, turn(), now + 10, &limits, BotIntent::Chat),
        Err(ChainLimitError::Deadline)
    ));
    assert!(matches!(
        root.validate(now + 10, &limits),
        Err(ChainLimitError::Deadline)
    ));
}

#[test]
fn expired_chains_are_pruned_on_the_next_reservation() {
    let now = 1_000;
    let mut limits = budgets();
    limits.chain_deadline_ms = 10;
    let ledger = ChainLedger::new();
    let first = ChainEnvelope::root(turn(), now, &limits);
    ledger
        .reserve_child(&first, turn(), now + 1, &limits, BotIntent::Chat)
        .expect("first chain");
    assert_eq!(ledger.chains.lock().expect("chains").len(), 1);

    let second = ChainEnvelope::root(turn(), now + 20, &limits);
    ledger
        .reserve_child(&second, turn(), now + 21, &limits, BotIntent::Chat)
        .expect("second chain");
    let chains = ledger.chains.lock().expect("chains");
    assert_eq!(chains.len(), 1, "expired root must be evicted");
    assert!(!chains.contains_key(&first.root_turn_id));
}

#[test]
fn intent_parses_stable_wire_names() {
    assert_eq!(BotIntent::parse("chat"), Some(BotIntent::Chat));
    assert_eq!(BotIntent::parse("consult"), Some(BotIntent::Consult));
    assert_eq!(BotIntent::parse("delegate"), Some(BotIntent::Delegate));
    assert_eq!(BotIntent::parse("unknown"), None);
}
