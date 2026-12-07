use serde_json::json;

use super::*;
use crate::tool::Tool;

#[tokio::test]
async fn rejects_empty_question_list() {
    let error = RequestUserInputTool
        .execute(ToolContext::new("."), json!({ "questions": [] }))
        .await
        .expect_err("empty");
    assert!(error.to_string().contains("1 to 3"));
}

#[tokio::test]
async fn rejects_question_without_options() {
    let error = RequestUserInputTool
        .execute(
            ToolContext::new("."),
            json!({
                "questions": [{
                    "id": "q1",
                    "header": "Pick",
                    "question": "Which one?",
                    "options": []
                }]
            }),
        )
        .await
        .expect_err("options");
    assert!(error.to_string().contains("non-empty options"));
}

#[tokio::test]
async fn without_host_returns_unavailable() {
    let error = RequestUserInputTool
        .execute(
            ToolContext::new("."),
            json!({
                "questions": [{
                    "id": "q1",
                    "header": "Pick",
                    "question": "Which one?",
                    "options": [
                        { "label": "A", "description": "first" },
                        { "label": "B", "description": "second" }
                    ]
                }]
            }),
        )
        .await
        .expect_err("host");
    assert!(matches!(error, ToolError::Unavailable(_)));
}
