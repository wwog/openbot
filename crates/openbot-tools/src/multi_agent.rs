//! 子代理工具：spawn_agent / send_input / wait_agent / close_agent。
//! 只做参数校验、深度门禁和结果序列化；会话创建与生命周期由 ToolHost/actor 实现。
//! 深度语义对齐 codex：根 depth=0，默认 max_spawn_depth=1。

use async_trait::async_trait;
use openbot_core::RiskLevel;
use serde_json::{Value, json};

use crate::host::{ForkTurns, SpawnAgentRequest, host_unavailable};
use crate::tool::{Tool, ToolContext, ToolError, ToolOutput};

const DEFAULT_WAIT_TIMEOUT_MS: u64 = 30_000;
const MIN_WAIT_TIMEOUT_MS: u64 = 1_000;
const MAX_WAIT_TIMEOUT_MS: u64 = 3_600_000;

/// spawn_agent：创建子代理并投递首个任务。
pub struct SpawnAgentTool;

#[async_trait]
impl Tool for SpawnAgentTool {
    fn name(&self) -> &str {
        "spawn_agent"
    }

    fn description(&self) -> &str {
        r#"Spawns an agent to work on the specified task. The spawned agent inherits your current model and tools by default and can spawn its own subagents up to the configured depth limit.
It will be able to send you and other running agents messages, and its final answer will be provided to you when it finishes.
Do not spawn sub-agents unless the user or applicable AGENTS.md/skill instructions explicitly ask for sub-agents, delegation, or parallel agent work.
Use subagents for well-scoped, parallelizable sidecar tasks; keep blocking critical-path work local.
Passing `fork_turns="none"` starts the subagent without parent context; `fork_turns="all"` forwards the surrounding context."#
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "task_name": {
                    "type": "string",
                    "description": "Task name for the new agent. Use lowercase letters, digits, and underscores."
                },
                "message": {
                    "type": "string",
                    "description": "Initial plain-text task for the new agent."
                },
                "fork_turns": {
                    "type": "string",
                    "enum": ["none", "all"],
                    "description": "Parent history to inherit. Defaults to `all`; use `none` to start without parent history."
                },
                "agent_type": {
                    "type": "string",
                    "description": "Agent type override for the new agent. Omit to inherit the parent agent type."
                }
            },
            "required": ["task_name", "message"],
            "additionalProperties": false
        })
    }

    fn risk(&self, _args: &Value) -> RiskLevel {
        RiskLevel::Medium
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        if ctx.depth >= ctx.max_spawn_depth {
            return Err(ToolError::InvalidArgs(format!(
                "sub-agent depth limit reached: current depth {} >= max {}",
                ctx.depth, ctx.max_spawn_depth
            )));
        }
        let message = args
            .get("message")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|message| !message.is_empty())
            .ok_or_else(|| ToolError::InvalidArgs("message is required".into()))?;
        let fork_turns = match args.get("fork_turns").and_then(Value::as_str) {
            Some("none") => ForkTurns::None,
            Some("all") | None => ForkTurns::All,
            Some(other) => {
                return Err(ToolError::InvalidArgs(format!(
                    "fork_turns must be `none` or `all`, got `{other}`"
                )));
            }
        };
        let Some(host) = &ctx.host else {
            return Err(host_unavailable("spawn_agent"));
        };
        let task_name = args
            .get("task_name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| ToolError::InvalidArgs("task_name is required".into()))?;
        if !task_name.chars().all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_'
        }) {
            return Err(ToolError::InvalidArgs(
                "task_name must match [a-z0-9_]".into(),
            ));
        }
        let spawned = host
            .spawn_agent(SpawnAgentRequest {
                task_name: task_name.to_owned(),
                message: message.to_owned(),
                fork_turns,
            })
            .await?;
        Ok(ToolOutput::text(
            json!({
                "agent_id": spawned.agent_id,
                "task_name": spawned.task_name,
                "nickname": spawned.nickname,
                "depth": spawned.depth,
            })
            .to_string(),
        ))
    }
}

/// send_input：向现有子代理投递消息。
pub struct SendInputTool;

#[async_trait]
impl Tool for SendInputTool {
    fn name(&self) -> &str {
        "send_input"
    }

    fn description(&self) -> &str {
        "Send a message to an existing agent. Use interrupt=true to redirect work immediately. You should reuse the agent by send_input if you believe your assigned task is highly dependent on the context of a previous task."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "target": {
                    "type": "string",
                    "description": "Agent id to message (from spawn_agent)."
                },
                "message": {
                    "type": "string",
                    "description": "Legacy plain-text message to send to the agent."
                },
                "interrupt": {
                    "type": "boolean",
                    "description": "True interrupts the current task and handles this message immediately; false or omitted queues it."
                }
            },
            "required": ["target"],
            "additionalProperties": false
        })
    }

    fn risk(&self, _args: &Value) -> RiskLevel {
        RiskLevel::Low
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let target = required_str(&args, "target")?;
        let message = args
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        if message.trim().is_empty() {
            return Err(ToolError::InvalidArgs("message is required".into()));
        }
        let interrupt = args
            .get("interrupt")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let Some(host) = &ctx.host else {
            return Err(host_unavailable("send_input"));
        };
        host.send_input(target, &message, interrupt).await?;
        Ok(ToolOutput::text(
            json!({ "submission_id": format!("send_{}", now_nanos()) }).to_string(),
        ))
    }
}

/// wait_agent：等待任一目标进入终态。
pub struct WaitAgentTool;

#[async_trait]
impl Tool for WaitAgentTool {
    fn name(&self) -> &str {
        "wait_agent"
    }

    fn description(&self) -> &str {
        "Wait for agents to reach a final status. Completed statuses may include the agent's final message. Returns empty status when timed out. Once the agent reaches a final status, a notification message will be received containing the same completed status."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "targets": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Agent ids to wait on. Pass multiple ids to wait for whichever finishes first."
                },
                "timeout_ms": {
                    "type": "number",
                    "description": format!(
                        "Timeout in milliseconds. Defaults to {DEFAULT_WAIT_TIMEOUT_MS}, min {MIN_WAIT_TIMEOUT_MS}, max {MAX_WAIT_TIMEOUT_MS}. Prefer longer waits (minutes) to avoid busy polling."
                    )
                }
            },
            "required": ["targets"],
            "additionalProperties": false
        })
    }

    fn risk(&self, _args: &Value) -> RiskLevel {
        RiskLevel::Low
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let targets = args
            .get("targets")
            .and_then(Value::as_array)
            .ok_or_else(|| ToolError::InvalidArgs("targets must be an array".into()))?
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if targets.is_empty() {
            return Err(ToolError::InvalidArgs("targets must be non-empty".into()));
        }
        let timeout_ms = args
            .get("timeout_ms")
            .and_then(Value::as_u64)
            .unwrap_or(DEFAULT_WAIT_TIMEOUT_MS)
            .clamp(MIN_WAIT_TIMEOUT_MS, MAX_WAIT_TIMEOUT_MS);
        let Some(host) = &ctx.host else {
            return Err(host_unavailable("wait_agent"));
        };
        let result = host.wait_agent(&targets, timeout_ms).await?;
        let statuses = result
            .statuses
            .iter()
            .map(|(target, info)| {
                let value = match (&info.status[..], &info.final_message) {
                    ("completed", Some(message)) => json!({ "completed": message }),
                    ("errored", Some(message)) => json!({ "errored": message }),
                    (status, _) => json!(status),
                };
                (target.clone(), value)
            })
            .collect::<serde_json::Map<_, _>>();
        Ok(ToolOutput::text(
            json!({
                "status": statuses,
                "timed_out": result.timed_out,
                "message": result.message,
            })
            .to_string(),
        ))
    }
}

/// close_agent：关闭子代理及其后代。
pub struct CloseAgentTool;

#[async_trait]
impl Tool for CloseAgentTool {
    fn name(&self) -> &str {
        "close_agent"
    }

    fn description(&self) -> &str {
        "Close an agent and any open descendants when they are no longer needed, and return the target agent's previous status before shutdown was requested. Completed agents remain open and count toward the concurrency limit until closed. Don't keep agents open for too long if they are not needed anymore."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "target": {
                    "type": "string",
                    "description": "Agent id to close (from spawn_agent)."
                }
            },
            "required": ["target"],
            "additionalProperties": false
        })
    }

    fn risk(&self, _args: &Value) -> RiskLevel {
        RiskLevel::Low
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let target = required_str(&args, "target")?;
        let Some(host) = &ctx.host else {
            return Err(host_unavailable("close_agent"));
        };
        let previous = host.close_agent(target).await?;
        Ok(ToolOutput::text(
            json!({ "previous_status": previous.status }).to_string(),
        ))
    }
}

fn required_str<'a>(args: &'a Value, field: &str) -> Result<&'a str, ToolError> {
    args.get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ToolError::InvalidArgs(format!("{field} is required")))
}

fn now_nanos() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

#[cfg(test)]
#[path = "multi_agent_test.rs"]
mod tests;
