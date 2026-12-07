use super::*;
use serde_json::json;

#[test]
fn default_request_is_empty_and_safe() {
    let request = ModelRequest::default();
    assert!(request.items.is_empty());
    assert!(request.tools.is_empty());
    assert_eq!(request.length_policy, LengthPolicy::CompleteToolCalls);
}

#[test]
fn tool_definitions_cover_function_freeform_and_namespace() {
    let tools = [
        ToolDefinition::Function {
            name: "shell".to_string(),
            description: None,
            parameters: json!({"type": "object"}),
        },
        ToolDefinition::Freeform {
            name: "apply_patch".to_string(),
            description: None,
            format: "lark".to_string(),
        },
        ToolDefinition::Namespace {
            name: "mcp".to_string(),
            description: None,
            tools: Vec::new(),
        },
    ];
    assert_eq!(tools.len(), 3);
}

#[test]
fn tool_choice_is_explicit() {
    assert_eq!(
        ToolChoice::Function {
            name: "shell".to_string()
        },
        ToolChoice::Function {
            name: "shell".to_string()
        }
    );
}
