use serde_json::json;

use super::*;
use crate::tool::Tool;

#[tokio::test]
async fn rejects_more_than_one_in_progress_before_host_lookup() {
    let error = UpdatePlanTool
        .execute(
            ToolContext::new("."),
            json!({
                "plan": [
                    { "step": "a", "status": "in_progress" },
                    { "step": "b", "status": "in_progress" }
                ]
            }),
        )
        .await
        .expect_err("must reject");
    assert!(error.to_string().contains("at most one"));
}

#[tokio::test]
async fn without_host_returns_unavailable() {
    let error = UpdatePlanTool
        .execute(
            ToolContext::new("."),
            json!({ "plan": [{ "step": "a", "status": "pending" }] }),
        )
        .await
        .expect_err("must be unavailable");
    assert!(matches!(error, ToolError::Unavailable(_)));
}

#[test]
fn description_matches_codex_wording() {
    assert!(UpdatePlanTool.description().contains("At most one step"));
}
