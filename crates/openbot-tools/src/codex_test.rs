use openbot_model::ToolDefinition;

use super::*;

#[test]
fn default_registry_exposes_every_codex_tool() {
    let registry = codex_default_registry().expect("registry");
    for name in CODEX_DEFAULT_TOOLS {
        assert!(registry.contains(name), "missing {name}");
    }
}

#[test]
fn apply_patch_is_freeform_with_codex_description() {
    let registry = codex_default_registry().expect("registry");
    let tool = registry.get("apply_patch").expect("apply_patch");
    match tool.definition() {
        ToolDefinition::Freeform {
            name,
            description,
            format,
        } => {
            assert_eq!(name, "apply_patch");
            assert!(description.unwrap().contains("FREEFORM"));
            assert!(format.contains("*** Begin Patch"));
        }
        other => panic!("unexpected definition: {other:?}"),
    }
}

#[test]
fn exec_command_schema_matches_codex_required_field() {
    let registry = codex_default_registry().expect("registry");
    let tool = registry.get("exec_command").expect("exec_command");
    let parameters = tool.parameters();
    assert_eq!(parameters["required"], serde_json::json!(["cmd"]));
    assert_eq!(parameters["properties"]["cmd"]["type"], "string");
    assert!(parameters["properties"]["yield_time_ms"].is_object());
    assert_eq!(
        parameters["properties"]["sandbox_permissions"]["enum"],
        serde_json::json!([
            "use_default",
            "with_additional_permissions",
            "require_escalated"
        ])
    );
    assert!(parameters["properties"]["additional_permissions"].is_object());
}

#[test]
fn definitions_are_sorted_and_deterministic() {
    let registry = codex_default_registry().expect("registry");
    let policy = openbot_core::ToolPolicy {
        allow: CODEX_DEFAULT_TOOLS
            .iter()
            .map(|name| (*name).to_owned())
            .collect(),
        deny: Vec::new(),
        approval: openbot_core::ApprovalPolicy::OnRisk,
    };
    let names = registry
        .definitions(&policy)
        .iter()
        .map(|definition| match definition {
            ToolDefinition::Function { name, .. }
            | ToolDefinition::Freeform { name, .. }
            | ToolDefinition::Namespace { name, .. } => name.clone(),
        })
        .collect::<Vec<_>>();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);
}
