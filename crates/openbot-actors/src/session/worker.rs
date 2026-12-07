//! TurnWorker：模型-工具循环、重试、预算、取消、审批等待。
//! 只把 durable 事件回报给 SessionActor；token delta 直接走 EventBus。
//! 不分配 seq、不写日志、不做 turn 状态迁移（actor 是唯一写入者）。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use kameo::actor::ActorRef;
use openbot_core::{
    ApprovalDecision, IncompleteReason, RiskLevel, SessionId, Turn, TurnError, TurnErrorKind,
    TurnOutcome, TurnState,
};
use openbot_model::{ModelResponse, ModelToolCall, StopReason};
use openbot_tools::{ToolContext, ToolOutput};

use crate::agent::ResolvedAgent;
use crate::bus::EventBus;

use super::actor::{SessionActor, WorkerEvent};
use super::messages::ApprovalRequest;

/// worker 重试配置；adapter 单次请求，重试只在这里发生。
#[derive(Clone, Copy, Debug)]
pub struct WorkerConfig {
    pub max_retries: u32,
    pub retry_base_ms: u64,
}

impl Default for WorkerConfig {
    fn default() -> Self {
        Self {
            max_retries: 3,
            retry_base_ms: 200,
        }
    }
}

/// worker 回报；actor 收到后写 durable 并推进状态机。
#[derive(Clone, Debug)]
pub enum WorkerReport {
    ContextAssembled {
        token_count: u64,
        prompt_hash: String,
        item_count: u32,
        trimmed: bool,
    },
    ModelRequested {
        step: u32,
        item_count: u32,
        tool_count: u32,
    },
    AssistantStep {
        step: u32,
        response: Box<ModelResponse>,
    },
    ToolCallRequested {
        call_id: String,
        name: String,
        arguments: String,
        risk: RiskLevel,
        requires_approval: bool,
    },
    ToolResult {
        call_id: String,
        name: String,
        parts: Vec<openbot_model::ContentPart>,
        is_error: bool,
        duration_ms: u64,
        truncated: bool,
    },
    ToolsFinished,
    Finish {
        outcome: TurnOutcome,
        final_text: String,
    },
}

/// 一次 turn 的执行体。
pub struct TurnWorker {
    pub(crate) session_id: SessionId,
    pub(crate) turn: Turn,
    pub(crate) agent: Arc<ResolvedAgent>,
    pub(crate) actor: ActorRef<SessionActor>,
    pub(crate) bus: EventBus,
    pub(crate) history: Vec<openbot_model::ModelItem>,
    pub(crate) cwd: PathBuf,
    pub(crate) cancel: tokio_util::sync::CancellationToken,
    pub(crate) config: WorkerConfig,
}

impl TurnWorker {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        session_id: SessionId,
        turn: Turn,
        agent: Arc<ResolvedAgent>,
        actor: ActorRef<SessionActor>,
        bus: EventBus,
        history: Vec<openbot_model::ModelItem>,
        cwd: PathBuf,
        cancel: tokio_util::sync::CancellationToken,
        config: WorkerConfig,
    ) -> Self {
        Self {
            session_id,
            turn,
            agent,
            actor,
            bus,
            history,
            cwd,
            cancel,
            config,
        }
    }

    /// 主循环；正常结束前一定回报 Finish，取消时直接返回（actor 已写终态）。
    pub async fn run(mut self) {
        self.publish_status(TurnState::Sampling, "正在准备模型请求…可取消");
        let mut step = 0_u32;
        let mut final_text = String::new();
        loop {
            if self.cancel.is_cancelled() {
                return;
            }
            if let Some(reason) = self.turn.budget_violation(self.now_ms()) {
                self.finish_incomplete(reason, &final_text).await;
                return;
            }
            step += 1;
            let context = self.build_context();
            self.report(WorkerReport::ContextAssembled {
                token_count: context.token_count,
                prompt_hash: context.prompt_hash.clone(),
                item_count: u32::try_from(context.items.len()).unwrap_or(u32::MAX),
                trimmed: context.trimmed,
            })
            .await;
            let tools = self.agent.tools.definitions(&self.agent.spec.tools);
            self.report(WorkerReport::ModelRequested {
                step,
                item_count: u32::try_from(context.items.len()).unwrap_or(u32::MAX),
                tool_count: u32::try_from(tools.len()).unwrap_or(u32::MAX),
            })
            .await;

            let Some(response) = self.sample(step, context.items, tools).await else {
                return;
            };
            self.turn.record_step(response.usage.as_ref());
            final_text.push_str(&response.assistant_text());
            let tool_calls = response
                .tool_calls()
                .into_iter()
                .cloned()
                .collect::<Vec<_>>();
            self.report(WorkerReport::AssistantStep {
                step,
                response: Box::new(response.clone()),
            })
            .await;
            self.history.extend(response.items.iter().cloned());

            if tool_calls.is_empty() {
                let outcome = if response.stop == StopReason::MaxTokens {
                    TurnOutcome::Incomplete {
                        reason: IncompleteReason::MaxTokens,
                        usage: self.turn.usage().clone(),
                    }
                } else {
                    TurnOutcome::Completed {
                        stop: response.stop,
                        usage: self.turn.usage().clone(),
                    }
                };
                self.report(WorkerReport::Finish {
                    outcome,
                    final_text,
                })
                .await;
                return;
            }

            if !self.execute_tools(tool_calls, &final_text).await {
                return;
            }
            self.report(WorkerReport::ToolsFinished).await;
            self.publish_status(TurnState::Sampling, "工具执行完成，继续思考…可取消");
        }
    }

    async fn execute_tools(&mut self, tool_calls: Vec<ModelToolCall>, final_text: &str) -> bool {
        for call in tool_calls {
            if self.cancel.is_cancelled() {
                return false;
            }
            if let Some(reason) = self.turn.budget_violation(self.now_ms()) {
                self.finish_incomplete(reason, final_text).await;
                return false;
            }
            self.turn.record_tool_call();

            let parsed = serde_json::from_str::<serde_json::Value>(&call.arguments);
            let args = match &parsed {
                Ok(value) => value.clone(),
                Err(_) => serde_json::Value::Null,
            };
            let tool = self.agent.tools.get(&call.name);
            let risk = tool
                .as_ref()
                .map_or(RiskLevel::High, |tool| tool.risk(&args));
            let requires_approval = self.agent.spec.tools.approval.requires(&call.name, risk);
            self.report(WorkerReport::ToolCallRequested {
                call_id: call.id.clone(),
                name: call.name.clone(),
                arguments: call.arguments.clone(),
                risk,
                requires_approval,
            })
            .await;

            // 耗时只统计工具执行本身；审批等待单独由 ApprovalRequested/Resolved 事件体现，
            // 否则 UI 会把用户思考时间误读成工具性能。
            let mut duration_ms = 0_u64;
            let output = if requires_approval {
                let summary = summarize_arguments(&call.arguments);
                match self.request_approval(&call, risk, summary).await {
                    Some(ApprovalDecision::Approve) => {
                        let started = Instant::now();
                        let output = self.execute_tool(&call, args, &parsed).await;
                        duration_ms =
                            u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                        output
                    }
                    Some(ApprovalDecision::Deny) => {
                        ToolOutput::error("tool call denied by approval policy")
                    }
                    None => return false,
                }
            } else {
                let started = Instant::now();
                let output = self.execute_tool(&call, args, &parsed).await;
                duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                output
            };
            self.report(WorkerReport::ToolResult {
                call_id: call.id.clone(),
                name: call.name.clone(),
                parts: output.parts.clone(),
                is_error: output.is_error,
                duration_ms,
                truncated: output.truncated,
            })
            .await;
            self.history.push(openbot_model::ModelItem::ToolResult {
                tool_call_id: call.id,
                parts: output.parts,
                is_error: output.is_error,
            });
        }
        true
    }

    async fn execute_tool(
        &self,
        call: &ModelToolCall,
        args: serde_json::Value,
        parsed: &Result<serde_json::Value, serde_json::Error>,
    ) -> ToolOutput {
        if let Err(error) = parsed {
            return ToolOutput::error(format!("invalid tool arguments: {error}"));
        }
        let ctx = ToolContext {
            cwd: self.cwd.clone(),
            cancel: self.cancel.child_token(),
        };
        self.publish_tool_progress(&call.id, format!("正在执行 {}…", call.name));
        match self.agent.tools.execute(&call.name, ctx, args).await {
            Ok(output) => output,
            Err(openbot_tools::ToolError::Cancelled) => ToolOutput::error("tool cancelled"),
            Err(error) => ToolOutput::error(error.to_string()),
        }
    }

    async fn request_approval(
        &mut self,
        call: &ModelToolCall,
        risk: RiskLevel,
        summary: String,
    ) -> Option<ApprovalDecision> {
        let request = ApprovalRequest {
            turn_id: self.turn.id().clone(),
            epoch: self.turn.epoch(),
            call_id: call.id.clone(),
            tool_name: call.name.clone(),
            summary,
            risk,
        };
        let ask = self.actor.ask(request);
        let response = tokio::select! {
            () = self.cancel.cancelled() => return None,
            result = tokio::time::timeout(Duration::from_secs(10), ask) => result,
        };
        let wait = match response {
            Err(_) => {
                self.finish_failed(TurnError::new(
                    TurnErrorKind::Internal,
                    "session actor did not answer approval request",
                ))
                .await;
                return None;
            }
            Ok(Err(error)) => {
                self.finish_failed(TurnError::new(
                    TurnErrorKind::Internal,
                    format!("approval request rejected: {error}"),
                ))
                .await;
                return None;
            }
            Ok(Ok(wait)) => wait,
        };
        let decision = tokio::select! {
            () = self.cancel.cancelled() => return None,
            decision = wait.decision => decision,
        };
        decision.ok()
    }

    async fn finish_incomplete(&self, reason: IncompleteReason, final_text: &str) {
        self.report(WorkerReport::Finish {
            outcome: TurnOutcome::Incomplete {
                reason,
                usage: self.turn.usage().clone(),
            },
            final_text: final_text.to_owned(),
        })
        .await;
    }

    pub(crate) async fn finish_failed(&self, error: TurnError) {
        self.report(WorkerReport::Finish {
            outcome: TurnOutcome::Failed {
                error,
                usage: self.turn.usage().clone(),
            },
            final_text: String::new(),
        })
        .await;
    }

    pub(crate) async fn report(&self, report: WorkerReport) {
        let _ = self
            .actor
            .tell(WorkerEvent {
                turn_id: self.turn.id().clone(),
                epoch: self.turn.epoch(),
                report,
            })
            .await;
    }

    fn publish_status(&self, state: TurnState, message: &str) {
        self.bus
            .publish_ephemeral(openbot_core::EphemeralEvent::Status {
                session_id: self.session_id.clone(),
                turn_id: self.turn.id().clone(),
                state,
                message: message.to_owned(),
                can_cancel: true,
            });
    }

    pub(crate) fn publish_tool_progress(&self, call_id: &str, message: String) {
        self.bus
            .publish_ephemeral(openbot_core::EphemeralEvent::ToolProgress {
                session_id: self.session_id.clone(),
                turn_id: self.turn.id().clone(),
                call_id: call_id.to_owned(),
                message,
            });
    }

    pub(crate) fn now_ms(&self) -> u64 {
        use std::time::{SystemTime, UNIX_EPOCH};
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
            .unwrap_or(0)
    }
}

fn summarize_arguments(arguments: &str) -> String {
    let (text, _) = openbot_tools::tool::truncate_utf8(arguments, 240);
    text
}
