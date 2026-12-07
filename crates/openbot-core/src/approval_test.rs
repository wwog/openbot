use super::*;

#[test]
fn never_policy_never_asks_even_for_high_risk() {
    assert!(!ApprovalPolicy::Never.requires("shell", RiskLevel::High));
}

#[test]
fn on_risk_asks_for_medium_and_high_only() {
    let policy = ApprovalPolicy::OnRisk;
    assert!(!policy.requires("read_file", RiskLevel::Low));
    assert!(policy.requires("shell", RiskLevel::Medium));
    assert!(policy.requires("shell", RiskLevel::High));
}

#[test]
fn always_and_per_tool_are_independent_of_risk() {
    assert!(ApprovalPolicy::Always.requires("read_file", RiskLevel::Low));
    let per_tool = ApprovalPolicy::PerTool {
        tools: vec!["shell".to_owned()],
    };
    assert!(per_tool.requires("shell", RiskLevel::Low));
    assert!(!per_tool.requires("apply_patch", RiskLevel::High));
}

#[test]
fn policy_roundtrips_tagged_json() {
    let policy = ApprovalPolicy::PerTool {
        tools: vec!["shell".to_owned()],
    };
    let json = serde_json::to_string(&policy).expect("serialize policy");
    assert!(json.contains("\"type\":\"per_tool\""));
    let back: ApprovalPolicy = serde_json::from_str(&json).expect("deserialize policy");
    assert_eq!(back, policy);
}
