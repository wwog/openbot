//! request_user_input：向用户提 1–3 个短问题并等待回答。
//! 只校验 codex 的 questions 结构；UI/审批往返由 ToolHost 实现。
//! 非交互部署必须返回 Unavailable，不能静默编造答案。

use async_trait::async_trait;
use openbot_core::RiskLevel;
use serde_json::{Value, json};

use crate::host::{UserInputRequest, host_unavailable};
use crate::tool::{Tool, ToolContext, ToolError, ToolOutput};

/// request_user_input 工具。
pub struct RequestUserInputTool;

#[async_trait]
impl Tool for RequestUserInputTool {
    fn name(&self) -> &str {
        "request_user_input"
    }

    fn description(&self) -> &str {
        "Request user input for one to three short questions and wait for the response."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "questions": {
                    "type": "array",
                    "description": "Questions to show the user. Prefer 1 and do not exceed 3",
                    "items": {
                        "type": "object",
                        "properties": {
                            "id": {
                                "type": "string",
                                "description": "Stable identifier for mapping answers (snake_case)."
                            },
                            "header": {
                                "type": "string",
                                "description": "Short header label shown in the UI (12 or fewer chars)."
                            },
                            "question": {
                                "type": "string",
                                "description": "Single-sentence prompt shown to the user."
                            },
                            "options": {
                                "type": "array",
                                "description": "Provide 2-3 mutually exclusive choices. Put the recommended option first and suffix its label with \"(Recommended)\". Do not include an \"Other\" option in this list; the client will add a free-form \"Other\" option automatically.",
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "label": {
                                            "type": "string",
                                            "description": "User-facing label (1-5 words)."
                                        },
                                        "description": {
                                            "type": "string",
                                            "description": "One short sentence explaining impact/tradeoff if selected."
                                        }
                                    },
                                    "required": ["label", "description"],
                                    "additionalProperties": false
                                }
                            }
                        },
                        "required": ["id", "header", "question", "options"],
                        "additionalProperties": false
                    }
                }
            },
            "required": ["questions"],
            "additionalProperties": false
        })
    }

    fn risk(&self, _args: &Value) -> RiskLevel {
        RiskLevel::Low
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let questions = args
            .get("questions")
            .and_then(Value::as_array)
            .ok_or_else(|| ToolError::InvalidArgs("questions must be an array".into()))?;
        if questions.is_empty() || questions.len() > 3 {
            return Err(ToolError::InvalidArgs(
                "questions must contain 1 to 3 items".into(),
            ));
        }
        for question in questions {
            if question.get("id").and_then(Value::as_str).is_none()
                || question.get("header").and_then(Value::as_str).is_none()
                || question.get("question").and_then(Value::as_str).is_none()
            {
                return Err(ToolError::InvalidArgs(
                    "each question requires id, header, and question".into(),
                ));
            }
            let options = question
                .get("options")
                .and_then(Value::as_array)
                .filter(|options| !options.is_empty())
                .ok_or_else(|| {
                    ToolError::InvalidArgs(
                        "request_user_input requires non-empty options for every question".into(),
                    )
                })?;
            if options.len() > 3 {
                return Err(ToolError::InvalidArgs(
                    "each question allows at most 3 options".into(),
                ));
            }
        }
        let Some(host) = &ctx.host else {
            return Err(host_unavailable("request_user_input"));
        };
        let response = host
            .request_user_input(UserInputRequest {
                questions: Value::Array(questions.clone()),
            })
            .await?;
        Ok(ToolOutput::text(response.answers.to_string()))
    }
}

#[cfg(test)]
#[path = "user_input_test.rs"]
mod tests;
