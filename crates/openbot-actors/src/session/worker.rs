//! TurnWorker：模型-工具循环、重试、预算、取消、审批等待。
//! 只把 durable 事件回报给 SessionActor；token delta 直接走 EventBus。
//! 不分配 seq、不写日志、不做 turn 状态迁移（actor 是唯一写入者）。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use kameo::actor::ActorRef;
use openbot_core::{
    ApprovalDecision, ApprovalPolicy, IncompleteReason, ModelRef, RiskLevel, SessionId, Turn,
    TurnError, TurnErrorKind, TurnOutcome, TurnState,
};
use openbot_model::{ModelProvider, ModelResponse, ModelToolCall, StopReason};
use openbot_tools::command_safety::{
    CommandSafety, assess_exec_command, exec_command_argv, is_dangerous_command,
};
use openbot_tools::{ToolContext, ToolOutput};

use crate::agent::ResolvedAgent;
use crate::bus::EventBus;

use super::actor::{SessionActor, WorkerEvent};
use super::memory::SessionMemory;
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
    /// turn 启动时解析的 provider；活动 turn 内不随设置变化。
    pub(crate) provider: Arc<dyn ModelProvider>,
    /// 与 provider 对应的模型引用；写入 TurnStarted 与请求元数据。
    pub(crate) model: ModelRef,
    pub(crate) actor: ActorRef<SessionActor>,
    pub(crate) bus: EventBus,
    pub(crate) history: Vec<openbot_model::ModelItem>,
    pub(crate) cwd: PathBuf,
    pub(crate) cancel: tokio_util::sync::CancellationToken,
    pub(crate) config: WorkerConfig,
    pub(crate) host: Option<Arc<dyn openbot_tools::ToolHost>>,
    pub(crate) depth: u32,
    pub(crate) memory: Option<SessionMemory>,
}

impl TurnWorker {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        session_id: SessionId,
        turn: Turn,
        agent: Arc<ResolvedAgent>,
        provider: Arc<dyn ModelProvider>,
        model: ModelRef,
        actor: ActorRef<SessionActor>,
        bus: EventBus,
        history: Vec<openbot_model::ModelItem>,
        cwd: PathBuf,
        cancel: tokio_util::sync::CancellationToken,
        config: WorkerConfig,
        host: Option<Arc<dyn openbot_tools::ToolHost>>,
        depth: u32,
        memory: Option<SessionMemory>,
    ) -> Self {
        Self {
            session_id,
            turn,
            agent,
            provider,
            model,
            actor,
            bus,
            history,
            cwd,
            cancel,
            config,
            host,
            depth,
            memory,
        }
    }

    /// 主循环；正常结束前一定回报 Finish，取消时直接返回（actor 已写终态）。
    pub async fn run(mut self) {
        tracing::debug!(
            provider = %self.model.provider,
            model = %self.model.model,
            "turn model resolved"
        );
        self.publish_status(TurnState::Sampling, "正在准备模型请求…可取消");
        // 记忆在每个 turn 启动时读取一次；同一 turn 内工具循环复用同一摘要，保持前缀稳定。
        let memory = self.load_memory().await;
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
            let context = self.build_context(memory.as_deref());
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

            let parsed = match serde_json::from_str::<serde_json::Value>(&call.arguments) {
                Ok(value) => Ok(value),
                // freeform 工具（apply_patch）的 arguments 就是原始文本，不是 JSON。
                Err(_) if call.name == "apply_patch" => {
                    Ok(serde_json::Value::String(call.arguments.clone()))
                }
                Err(error) => Err(error),
            };
            let args = match &parsed {
                Ok(value) => value.clone(),
                Err(_) => serde_json::Value::Null,
            };
            let tool = self.agent.tools.get(&call.name);
            let command_argv = (call.name == "exec_command")
                .then(|| exec_command_argv(&args))
                .flatten();
            let mut risk = tool
                .as_ref()
                .map_or(RiskLevel::High, |tool| tool.risk(&args));
            if command_argv
                .as_ref()
                .is_some_and(|argv| is_dangerous_command(argv).is_some())
            {
                risk = RiskLevel::High;
            }
            let sandbox_mode = args
                .get("sandbox_permissions")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("use_default");
            let escalated = call.name == "exec_command" && sandbox_mode == "require_escalated";
            let additional =
                call.name == "exec_command" && sandbox_mode == "with_additional_permissions";
            let additional_satisfied = additional
                && args
                    .get("additional_permissions")
                    .is_some_and(|permissions| {
                        self.host
                            .as_ref()
                            .is_some_and(|host| host.permissions_satisfied(permissions))
                    });
            let permissions_request = call.name == "request_permissions";
            let permissions_satisfied = permissions_request
                && args.get("permissions").is_some_and(|permissions| {
                    self.host
                        .as_ref()
                        .is_some_and(|host| host.permissions_satisfied(permissions))
                });
            // 已被 session 级授权覆盖的请求不再重复审批。
            let grant_satisfied = permissions_satisfied || additional_satisfied;
            let explicit_permission_request = escalated || (additional && !additional_satisfied);
            let command_approved = command_argv.as_ref().is_some_and(|argv| {
                self.host
                    .as_ref()
                    .is_some_and(|host| host.command_approved(argv))
            });
            let safety = (call.name == "exec_command").then(|| {
                assess_exec_command(&args, &self.agent.spec.tools.approval, command_approved)
            });
            // 危险命令在 approval=never 下直接拒绝；不进入审批，也不执行。
            if let Some(CommandSafety::Reject { reason }) = &safety {
                let output = ToolOutput::error(format!("command rejected: {reason}"));
                self.report(WorkerReport::ToolCallRequested {
                    call_id: call.id.clone(),
                    name: call.name.clone(),
                    arguments: call.arguments.clone(),
                    risk,
                    requires_approval: false,
                })
                .await;
                self.report(WorkerReport::ToolResult {
                    call_id: call.id.clone(),
                    name: call.name.clone(),
                    parts: output.parts.clone(),
                    is_error: true,
                    duration_ms: 0,
                    truncated: false,
                })
                .await;
                self.history.push(openbot_model::ModelItem::ToolResult {
                    tool_call_id: call.id,
                    parts: output.parts,
                    is_error: true,
                });
                continue;
            }
            let mut requires_approval = self.agent.spec.tools.approval.requires(&call.name, risk)
                || (permissions_request && !permissions_satisfied)
                || call.name == "request_user_input"
                || explicit_permission_request;
            if matches!(safety, Some(CommandSafety::AutoApprove)) && !explicit_permission_request {
                requires_approval = false;
            }
            if grant_satisfied && self.agent.spec.tools.approval != ApprovalPolicy::Always {
                requires_approval = false;
            }
            if self.agent.spec.tools.approval == ApprovalPolicy::Never
                && !grant_satisfied
                && (permissions_request || escalated || additional)
            {
                let output = ToolOutput::error(
                    "permission escalation is disabled by approval policy `never`",
                );
                self.report(WorkerReport::ToolResult {
                    call_id: call.id.clone(),
                    name: call.name.clone(),
                    parts: output.parts.clone(),
                    is_error: true,
                    duration_ms: 0,
                    truncated: false,
                })
                .await;
                self.history.push(openbot_model::ModelItem::ToolResult {
                    tool_call_id: call.id,
                    parts: output.parts,
                    is_error: true,
                });
                continue;
            }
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
            let output = if call.name == "request_user_input" {
                self.execute_user_input(&call, &args).await
            } else if requires_approval {
                let summary = summarize_arguments(&call.arguments);
                match self.request_approval(&call, risk, summary).await {
                    Some(outcome) if outcome.decision == ApprovalDecision::Approve => {
                        // 只缓存非危险命令；dangerous command 每次都重新询问。
                        if let Some(argv) = &command_argv
                            && is_dangerous_command(argv).is_none()
                        {
                            let prefix = args
                                .get("prefix_rule")
                                .and_then(serde_json::Value::as_array)
                                .map(|values| {
                                    values
                                        .iter()
                                        .filter_map(serde_json::Value::as_str)
                                        .map(str::to_owned)
                                        .collect::<Vec<_>>()
                                })
                                .filter(|prefix| !prefix.is_empty())
                                .unwrap_or_else(|| argv.clone());
                            if let Some(host) = &self.host {
                                host.approve_command(&prefix);
                            }
                        }
                        let started = Instant::now();
                        let output = self.execute_tool(&call, args, &parsed).await;
                        duration_ms =
                            u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                        output
                    }
                    Some(_) => ToolOutput::error("tool call denied by approval policy"),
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
        // request_permissions 的 session 级授权对所有工具生效，而不只是 exec_command。
        let security = self.host.as_ref().map_or_else(
            || self.agent.spec.security.clone(),
            |host| host.effective_security(&self.agent.spec.security),
        );
        let ctx = ToolContext {
            cwd: self.cwd.clone(),
            cancel: self.cancel.child_token(),
            security,
            host: self.host.clone(),
            depth: self.depth,
            max_spawn_depth: self.agent.spec.limits.max_spawn_depth,
            scope: self.session_id.as_str().to_owned(),
        };
        self.publish_tool_progress(&call.id, format!("正在执行 {}…", call.name));
        match self.agent.tools.execute(&call.name, ctx, args).await {
            Ok(output) => output,
            Err(openbot_tools::ToolError::Cancelled) => ToolOutput::error("tool cancelled"),
            Err(error) => ToolOutput::error(error.to_string()),
        }
    }

    /// request_user_input 复用审批通道：一次审批承载全部问题，reason 例外承载回答。
    /// 这样不新增 durable 事件和 schema 版本；UI 只需在审批卡里提供文本框。
    async fn execute_user_input(
        &mut self,
        call: &ModelToolCall,
        args: &serde_json::Value,
    ) -> ToolOutput {
        let Some(questions) = args.get("questions").and_then(serde_json::Value::as_array) else {
            return ToolOutput::error("questions must be an array");
        };
        if questions.is_empty() || questions.len() > 3 {
            return ToolOutput::error("questions must contain 1 to 3 items");
        }
        let mut summary =
            String::from("请回答以下问题；多题时在理由中填写 JSON，例如 {\"q1\":\"...\"}\n");
        for question in questions {
            let header = question
                .get("header")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            let text = question
                .get("question")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            summary.push_str(&format!("\n[{header}] {text}"));
            if let Some(options) = question
                .get("options")
                .and_then(serde_json::Value::as_array)
            {
                for (index, option) in options.iter().enumerate() {
                    let label = option
                        .get("label")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("");
                    summary.push_str(&format!("\n  {}. {label}", index + 1));
                }
            }
        }
        let Some(outcome) = self.request_approval(call, RiskLevel::Low, summary).await else {
            return ToolOutput::error("user input was cancelled");
        };
        if outcome.decision != ApprovalDecision::Approve {
            return ToolOutput::error("user declined to answer");
        }
        let answer = outcome.reason.unwrap_or_default();
        let parsed = serde_json::from_str::<serde_json::Value>(&answer)
            .ok()
            .filter(serde_json::Value::is_object);
        let answers = if let Some(parsed) = parsed {
            parsed
        } else {
            let mut map = serde_json::Map::new();
            for (index, question) in questions.iter().enumerate() {
                if let Some(id) = question.get("id").and_then(serde_json::Value::as_str) {
                    map.insert(
                        id.to_owned(),
                        serde_json::Value::String(if index == 0 {
                            answer.clone()
                        } else {
                            String::new()
                        }),
                    );
                }
            }
            serde_json::Value::Object(map)
        };
        ToolOutput::text(serde_json::json!({ "answers": answers }).to_string())
    }

    async fn request_approval(
        &mut self,
        call: &ModelToolCall,
        risk: RiskLevel,
        summary: String,
    ) -> Option<super::approvals::ApprovalOutcome> {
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
