use std::fs;
use std::sync::Arc;

use openbot_tools::{Tool, ToolContext, ToolError};
use serde_json::json;
use tempfile::TempDir;

use super::*;
use crate::LOAD_SKILL_TOOL_NAME;

fn index_with(name: &str, body: &str) -> (TempDir, Arc<SkillIndex>) {
    let temp = TempDir::new().unwrap();
    let directory = temp.path().join(name);
    fs::create_dir_all(&directory).unwrap();
    fs::write(
        directory.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: {name} skill\n---\n{body}\n"),
    )
    .unwrap();
    let index = Arc::new(SkillIndex::load(temp.path()));
    (temp, index)
}

#[tokio::test]
async fn execute_returns_the_body_for_a_known_skill() {
    let (_temp, index) = index_with("alpha", "step one\nstep two");
    let tool = LoadSkillTool::new(index);

    let output = tool
        .execute(ToolContext::new("."), json!({ "name": "alpha" }))
        .await
        .unwrap();
    assert!(!output.is_error);
    assert_eq!(output.text_content(), "step one\nstep two");
    assert!(!output.truncated);
}

#[tokio::test]
async fn unknown_skill_is_a_model_visible_error_listing_available_names() {
    let (_temp, index) = index_with("alpha", "body");
    let tool = LoadSkillTool::new(index);

    let output = tool
        .execute(ToolContext::new("."), json!({ "name": "missing" }))
        .await
        .unwrap();
    assert!(output.is_error);
    let text = output.text_content();
    assert!(text.contains("unknown skill `missing`"));
    assert!(text.contains("alpha"));
}

#[tokio::test]
async fn missing_or_deleted_files_map_to_host_errors() {
    let (temp, index) = index_with("alpha", "body");
    let tool = LoadSkillTool::new(index);

    fs::remove_file(temp.path().join("alpha/SKILL.md")).unwrap();
    let error = tool
        .execute(ToolContext::new("."), json!({ "name": "alpha" }))
        .await
        .expect_err("deleted skill must not look like success");
    assert!(matches!(error, ToolError::Unavailable(_)));
}

#[tokio::test]
async fn body_output_is_truncated_at_the_configured_budget() {
    let (_temp, index) = index_with("alpha", "0123456789abcdef");
    let tool = LoadSkillTool::new(index).with_max_output_bytes(5);

    let output = tool
        .execute(ToolContext::new("."), json!({ "name": "alpha" }))
        .await
        .unwrap();
    assert!(output.truncated);
    assert_eq!(output.text_content(), "01234");
}

#[test]
fn definition_is_a_stable_json_function_and_low_risk() {
    let (_temp, index) = index_with("alpha", "body");
    let tool = LoadSkillTool::new(index);

    assert_eq!(tool.name(), LOAD_SKILL_TOOL_NAME);
    assert_eq!(tool.risk(&json!({})), openbot_core::RiskLevel::Low);
    let definition = tool.definition();
    match definition {
        openbot_model::ToolDefinition::Function {
            name,
            description,
            parameters,
        } => {
            assert_eq!(name, "load_skill");
            assert!(description.unwrap().contains("skills index"));
            assert_eq!(parameters["required"], json!(["name"]));
            assert_eq!(parameters["properties"]["name"]["type"], json!("string"));
        }
        other => panic!("unexpected definition: {other:?}"),
    }
}

#[tokio::test]
async fn missing_name_argument_is_invalid_args() {
    let (_temp, index) = index_with("alpha", "body");
    let tool = LoadSkillTool::new(index);

    let error = tool
        .execute(ToolContext::new("."), json!({}))
        .await
        .expect_err("missing name");
    assert!(matches!(error, ToolError::InvalidArgs(message) if message.contains("name")));
}
