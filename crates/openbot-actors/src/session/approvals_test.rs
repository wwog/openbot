use super::*;

fn info(id: &str, deadline_ms: u64) -> ApprovalInfo {
    ApprovalInfo {
        approval_id: ApprovalId::from_string(id),
        call_id: "call_1".to_owned(),
        tool_name: "shell".to_owned(),
        summary: "printf hi".to_owned(),
        risk: RiskLevel::Medium,
        deadline_ms,
    }
}

#[tokio::test]
async fn first_resolve_wins_and_late_resolve_is_noop() {
    let mut registry = ApprovalRegistry::new();
    let receiver = registry.insert(info("appr_1", 100));
    assert!(registry.resolve(
        &ApprovalId::from_string("appr_1"),
        ApprovalDecision::Approve,
        Some("answer".to_owned())
    ));
    assert_eq!(
        receiver.await.expect("decision"),
        ApprovalOutcome {
            decision: ApprovalDecision::Approve,
            reason: Some("answer".to_owned())
        }
    );
    assert!(!registry.resolve(
        &ApprovalId::from_string("appr_1"),
        ApprovalDecision::Deny,
        None
    ));
    assert!(registry.is_empty());
}

#[test]
fn pending_is_sorted_by_deadline() {
    let mut registry = ApprovalRegistry::new();
    let _late = registry.insert(info("appr_late", 200));
    let _early = registry.insert(info("appr_early", 100));
    let pending = registry.pending();
    assert_eq!(pending[0].approval_id.as_str(), "appr_early");
    assert_eq!(pending[1].approval_id.as_str(), "appr_late");
}

#[test]
fn clear_drops_all_resolvers() {
    let mut registry = ApprovalRegistry::new();
    let _receiver = registry.insert(info("appr_1", 100));
    registry.clear();
    assert!(registry.is_empty());
}
