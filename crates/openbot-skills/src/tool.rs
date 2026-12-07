//! `load_skill` 工具：模型按名称读取 skill 正文。
//! 负责参数校验、未知 skill 的模型可见错误与输出截断；不缓存正文。
//! 正文读取失败属于宿主故障，返回 Err；未知名称是模型可纠正的错误。

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use openbot_core::RiskLevel;
use openbot_model::ContentPart;
use openbot_tools::tool::truncate_utf8;
use openbot_tools::{Tool, ToolContext, ToolError, ToolOutput};
use serde_json::{Value, json};

use crate::index::{SkillIndex, SkillLoadError};

pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 64 * 1024;

/// 渐进加载工具；与 prompt index 共享同一个不可变索引。
pub struct LoadSkillTool {
    index: Arc<SkillIndex>,
    max_output_bytes: usize,
}

impl LoadSkillTool {
    #[must_use]
    pub fn new(index: Arc<SkillIndex>) -> Self {
        Self {
            index,
            max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES,
        }
    }

    #[must_use]
    pub fn with_max_output_bytes(mut self, max_output_bytes: usize) -> Self {
        self.max_output_bytes = max_output_bytes;
        self
    }
}

#[async_trait]
impl Tool for LoadSkillTool {
    fn name(&self) -> &str {
        crate::LOAD_SKILL_TOOL_NAME
    }

    fn description(&self) -> &str {
        "Load the full instructions for a skill listed in the skills index. Use only when the skill matches the current task."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "name": {
                    "type": "string",
                    "description": "Skill name exactly as it appears in the skills index"
                }
            },
            "required": ["name"],
            "additionalProperties": false
        })
    }

    fn risk(&self, _args: &Value) -> RiskLevel {
        RiskLevel::Low
    }

    fn timeout(&self) -> Duration {
        Duration::from_secs(10)
    }

    fn max_output_bytes(&self) -> usize {
        self.max_output_bytes
    }

    async fn execute(&self, _ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let name = args
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::InvalidArgs("missing string field `name`".to_owned()))?;

        let body = match self.index.load_body(name) {
            Ok(body) => body,
            Err(SkillLoadError::UnknownSkill { .. }) => {
                let available = self.index.names();
                let available = if available.is_empty() {
                    "(none)".to_owned()
                } else {
                    available.join(", ")
                };
                return Ok(ToolOutput::error(format!(
                    "unknown skill `{name}`; available skills: {available}"
                )));
            }
            Err(error) => return Err(map_error(error)),
        };

        let text = if body.body.trim().is_empty() {
            format!("(skill `{name}` has no body)")
        } else {
            body.body
        };
        let (text, truncated) = truncate_utf8(&text, self.max_output_bytes);
        Ok(ToolOutput {
            parts: vec![ContentPart::Text(text)],
            is_error: false,
            truncated,
        })
    }
}

/// 便捷构造函数；调用方把返回的 Arc 注册进 `ToolRegistry`。
#[must_use]
pub fn load_skill_tool(index: Arc<SkillIndex>) -> Arc<dyn Tool> {
    Arc::new(LoadSkillTool::new(index))
}

fn map_error(error: SkillLoadError) -> ToolError {
    match error {
        SkillLoadError::Read { .. } | SkillLoadError::TooLarge { .. } => {
            ToolError::Unavailable(error.to_string())
        }
        other => ToolError::Internal(other.to_string()),
    }
}

#[cfg(test)]
#[path = "tool_test.rs"]
mod tests;
