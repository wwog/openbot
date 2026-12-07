//! update_plan：codex 的计划工具协议。
//! 只校验结构与“最多一个 in_progress”，记录交给 ToolHost；不保存会话状态。

use async_trait::async_trait;
use openbot_core::RiskLevel;
use serde_json::{Value, json};

use crate::host::{PlanUpdate, host_unavailable};
use crate::tool::{Tool, ToolContext, ToolError, ToolOutput};

/// update_plan 工具。
pub struct UpdatePlanTool;

#[async_trait]
impl Tool for UpdatePlanTool {
    fn name(&self) -> &str {
        "update_plan"
    }

    fn description(&self) -> &str {
        r#"Updates the task plan.
Provide an optional explanation and a list of plan items, each with a step and status.
At most one step can be in_progress at a time.
"#
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "explanation": {
                    "type": "string",
                    "description": "Optional explanation for this plan update."
                },
                "plan": {
                    "type": "array",
                    "description": "The list of steps",
                    "items": {
                        "type": "object",
                        "properties": {
                            "step": { "type": "string", "description": "Task step text." },
                            "status": {
                                "type": "string",
                                "enum": ["pending", "in_progress", "completed"],
                                "description": "Step status."
                            }
                        },
                        "required": ["step", "status"],
                        "additionalProperties": false
                    }
                }
            },
            "required": ["plan"],
            "additionalProperties": false
        })
    }

    fn risk(&self, _args: &Value) -> RiskLevel {
        RiskLevel::Low
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let plan = args
            .get("plan")
            .and_then(Value::as_array)
            .ok_or_else(|| ToolError::InvalidArgs("plan must be an array".into()))?;
        if plan.len() > 50 {
            return Err(ToolError::InvalidArgs(
                "plan must contain at most 50 steps".into(),
            ));
        }
        let mut in_progress = 0;
        for item in plan {
            let step = item
                .get("step")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if step.is_empty() {
                return Err(ToolError::InvalidArgs("plan step must be non-empty".into()));
            }
            match item.get("status").and_then(Value::as_str) {
                Some("pending" | "completed") => {}
                Some("in_progress") => in_progress += 1,
                _ => {
                    return Err(ToolError::InvalidArgs(
                        "plan status must be pending, in_progress, or completed".into(),
                    ));
                }
            }
        }
        if in_progress > 1 {
            return Err(ToolError::InvalidArgs(
                "at most one plan step can be in_progress".into(),
            ));
        }
        let update = PlanUpdate {
            explanation: args
                .get("explanation")
                .and_then(Value::as_str)
                .map(str::to_owned),
            plan: Value::Array(plan.clone()),
        };
        match &ctx.host {
            Some(host) => host.update_plan(update).await?,
            None => return Err(host_unavailable("update_plan")),
        }
        Ok(ToolOutput::text(format!(
            "Plan updated: {} steps",
            plan.len()
        )))
    }
}

#[cfg(test)]
#[path = "plan_test.rs"]
mod tests;
