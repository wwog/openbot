use super::*;

fn spec() -> AgentSpec {
    AgentSpec::new(
        AgentId::from_string("coder"),
        1,
        ModelRef::new("deepseek", "deepseek-chat"),
        PromptPlan {
            system: vec!["be precise".to_owned()],
            project_instructions: None,
        },
    )
    .with_tools(ToolPolicy {
        allow: vec!["shell".to_owned()],
        deny: vec![],
        approval: ApprovalPolicy::OnRisk,
    })
}

#[test]
fn new_spec_has_matching_content_hash() {
    let spec = spec();
    assert_eq!(spec.content_hash.len(), 64);
    spec.validate().expect("fresh spec is valid");
}

#[test]
fn changing_prompt_changes_hash_and_old_hash_is_rejected() {
    let mut spec = spec();
    let old = spec.content_hash.clone();
    spec.prompt.system.push("think first".to_owned());
    assert_ne!(spec.compute_content_hash(), old);
    let err = spec.validate().expect_err("stale hash must fail");
    assert!(err.to_string().contains("content_hash mismatch"));
    spec.content_hash = spec.compute_content_hash();
    spec.validate().expect("recomputed hash is valid");
}

#[test]
fn hash_ignores_tool_list_order() {
    let a = spec();
    let mut b = a.clone();
    b.tools.allow = vec!["shell".to_owned(), "apply_patch".to_owned()];
    let mut c = a;
    c.tools.allow = vec!["apply_patch".to_owned(), "shell".to_owned()];
    assert_eq!(b.compute_content_hash(), c.compute_content_hash());
}

#[test]
fn deny_wins_over_allow() {
    let policy = ToolPolicy {
        allow: vec!["shell".to_owned()],
        deny: vec!["shell".to_owned()],
        approval: ApprovalPolicy::Never,
    };
    assert!(!policy.allows("shell"));
    assert!(!policy.allows("apply_patch"));
}

#[test]
fn empty_allow_list_hides_every_tool() {
    let policy = ToolPolicy::default();
    assert!(!policy.allows("shell"));
}

#[test]
fn invalid_specs_are_rejected() {
    let mut bad_version = spec();
    bad_version.version = 0;
    bad_version.content_hash = bad_version.compute_content_hash();
    bad_version.validate().expect_err("version 0");

    let mut bad_steps = spec();
    bad_steps.limits.max_steps = 0;
    bad_steps.content_hash = bad_steps.compute_content_hash();
    bad_steps.validate().expect_err("max_steps 0");

    let mut empty_model = spec();
    empty_model.model.model.clear();
    empty_model.content_hash = empty_model.compute_content_hash();
    empty_model.validate().expect_err("empty model");
}

#[test]
fn spec_content_hash_is_golden() {
    let spec = spec();
    assert_eq!(
        spec.content_hash,
        "ee56c4350f844a33941aa6d93b3d977784ef7c08d9db77409fc67d029a58f40c"
    );
}
