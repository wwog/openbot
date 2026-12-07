use openbot_core::{ApprovalPolicy, SandboxMode, SecurityProfile};

use super::*;

#[test]
fn default_prompt_includes_codex_base_and_permissions() {
    let security = SecurityProfile::default();
    let prompt = default_system_prompt(&security, &ApprovalPolicy::OnRisk);
    assert!(prompt[0].contains("You are a coding agent running in the Codex CLI"));
    assert!(prompt[1].contains("`workspace-write`"));
    assert!(prompt[1].contains("Network access is restricted"));
    assert!(prompt[1].contains("request_permissions"));
}

#[test]
fn read_only_and_network_enabled_are_rendered() {
    let security = SecurityProfile {
        sandbox: SandboxMode::ReadOnly,
        network: true,
        ..SecurityProfile::default()
    };
    let text = permissions_instructions(&security, &ApprovalPolicy::OnRisk);
    assert!(text.contains("`read-only`"));
    assert!(text.contains("Network access is enabled"));
}

#[test]
fn never_policy_omits_escalation_instructions() {
    let text = permissions_instructions(&SecurityProfile::default(), &ApprovalPolicy::Never);
    assert!(text.contains("Approval policy is currently never"));
    assert!(!text.contains("require_escalated"));
    assert!(!text.contains("request_permissions"));
}

#[test]
fn allowlisted_network_is_explained_to_the_model() {
    let security = SecurityProfile {
        network: true,
        network_allow: vec!["api.example.com".to_owned(), "*.openai.org".to_owned()],
        ..SecurityProfile::default()
    };
    let text = permissions_instructions(&security, &ApprovalPolicy::OnRisk);
    assert!(text.contains("enabled only for: api.example.com, *.openai.org"));
    assert!(text.contains("harness proxy"));
}
