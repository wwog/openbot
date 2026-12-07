//! request_permissions：向用户申请额外文件系统/网络权限。
//! 只校验 codex 的 permission profile 形状；批准结果由 ToolHost 应用到后续命令。
//! 这是显式提权，永远走审批，不因风险等级被静默放过。

use async_trait::async_trait;
use openbot_core::RiskLevel;
use serde_json::{Value, json};

use crate::host::host_unavailable;
use crate::tool::{Tool, ToolContext, ToolError, ToolOutput};

/// request_permissions 工具。
pub struct RequestPermissionsTool;

#[async_trait]
impl Tool for RequestPermissionsTool {
    fn name(&self) -> &str {
        "request_permissions"
    }

    fn description(&self) -> &str {
        "Request additional filesystem or network permissions from the user and wait for the client to grant a subset of the requested permission profile. Relative filesystem paths resolve against the selected environment cwd. Granted permissions apply automatically to later shell-like commands in the current turn, or for the rest of the session if the client approves them at session scope."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "reason": {
                    "type": "string",
                    "description": "Optional short explanation for why additional permissions are needed."
                },
                "permissions": {
                    "type": "object",
                    "description": "Filesystem or network access request.",
                    "properties": {
                        "network": {
                            "type": "object",
                            "description": "Network access request.",
                            "properties": {
                                "enabled": {
                                    "type": "boolean",
                                    "description": "True requests network access; false or omitted requests none."
                                }
                            },
                            "additionalProperties": false
                        },
                        "file_system": {
                            "type": "object",
                            "description": "Filesystem access request.",
                            "properties": {
                                "read": {
                                    "type": "array",
                                    "items": { "type": "string" },
                                    "description": "Absolute paths to grant read access; omit when none are needed."
                                },
                                "write": {
                                    "type": "array",
                                    "items": { "type": "string" },
                                    "description": "Absolute paths to grant write access; omit when none are needed."
                                }
                            },
                            "additionalProperties": false
                        }
                    },
                    "additionalProperties": false
                }
            },
            "required": ["permissions"],
            "additionalProperties": false
        })
    }

    fn risk(&self, _args: &Value) -> RiskLevel {
        RiskLevel::High
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let permissions = args
            .get("permissions")
            .filter(|value| value.is_object())
            .ok_or_else(|| ToolError::InvalidArgs("permissions object is required".into()))?;
        let Some(host) = &ctx.host else {
            return Err(host_unavailable("request_permissions"));
        };
        let grant = host.request_permissions(permissions.clone()).await?;
        Ok(ToolOutput::text(grant.granted.to_string()))
    }
}

#[cfg(test)]
#[path = "permissions_test.rs"]
mod tests;
