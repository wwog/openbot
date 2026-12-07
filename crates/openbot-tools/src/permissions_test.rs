use serde_json::json;

use super::*;
use crate::tool::Tool;

#[tokio::test]
async fn requires_permissions_object() {
    let error = RequestPermissionsTool
        .execute(ToolContext::new("."), json!({}))
        .await
        .expect_err("missing permissions");
    assert!(error.to_string().contains("permissions object"));
}

#[tokio::test]
async fn without_host_returns_unavailable() {
    let error = RequestPermissionsTool
        .execute(
            ToolContext::new("."),
            json!({ "permissions": { "network": { "enabled": true } } }),
        )
        .await
        .expect_err("host");
    assert!(matches!(error, ToolError::Unavailable(_)));
}

#[test]
fn risk_is_high_so_approval_cannot_be_skipped_by_on_risk() {
    assert_eq!(
        RequestPermissionsTool.risk(&json!({})),
        openbot_core::RiskLevel::High
    );
}
