//! TurnWorker 的采样子模块：请求组装、流读取、重试和失败收敛。
//! 只处理单次/重试模型流；工具循环和审批在 worker.rs。
//! 不分配 seq、不写日志。

use std::time::Duration;

use futures_util::StreamExt;
use openbot_core::{TurnError, TurnErrorKind};
use openbot_model::{
    DeltaChannel, ModelError, ModelEvent, ModelRequest, ModelResponse, RequestMetadata,
    SamplingParams, ToolChoice,
};

use super::context::ContextBuilder;
use super::worker::TurnWorker;

impl TurnWorker {
    pub(crate) async fn sample(
        &mut self,
        step: u32,
        items: Vec<openbot_model::ModelItem>,
        tools: Vec<openbot_model::ToolDefinition>,
    ) -> Option<ModelResponse> {
        let mut attempt = 0_u32;
        loop {
            attempt += 1;
            let request = self.model_request(step, items.clone(), tools.clone());
            let stream = match self.provider.stream(request, self.cancel.clone()).await {
                Ok(stream) => stream,
                Err(error) => {
                    if self.should_retry(&error, false, attempt) {
                        if !self.retry_wait(attempt, &error).await {
                            return None;
                        }
                        continue;
                    }
                    self.finish_model_error(error).await;
                    return None;
                }
            };
            let mut stream = stream;
            let mut emitted = false;
            loop {
                let event = tokio::select! {
                    () = self.cancel.cancelled() => return None,
                    event = stream.next() => event,
                };
                match event {
                    None => {
                        self.finish_failed(TurnError::new(
                            TurnErrorKind::Model,
                            "model stream ended without a terminal event",
                        ))
                        .await;
                        return None;
                    }
                    Some(ModelEvent::Started { .. })
                    | Some(ModelEvent::ResponseStarted { .. })
                    | Some(ModelEvent::Diagnostic { .. }) => {}
                    Some(ModelEvent::Delta {
                        item_index,
                        part_index,
                        channel,
                        text,
                    }) => {
                        emitted = true;
                        match channel {
                            DeltaChannel::Text | DeltaChannel::Narration => {
                                self.bus.publish_ephemeral(
                                    openbot_core::EphemeralEvent::TextDelta {
                                        session_id: self.session_id.clone(),
                                        turn_id: self.turn.id().clone(),
                                        item_index,
                                        part_index,
                                        text,
                                    },
                                );
                            }
                            DeltaChannel::Reasoning => {
                                self.bus.publish_ephemeral(
                                    openbot_core::EphemeralEvent::ReasoningDelta {
                                        session_id: self.session_id.clone(),
                                        turn_id: self.turn.id().clone(),
                                        item_index,
                                        text,
                                    },
                                );
                            }
                        }
                    }
                    Some(ModelEvent::ToolCallDelta { .. }) => {
                        emitted = true;
                    }
                    Some(ModelEvent::BackendToolCallStarted { call_id, name }) => {
                        self.publish_tool_progress(&call_id, format!("provider 正在执行 {name}…"));
                    }
                    Some(ModelEvent::BackendToolCallCompleted { call_id, name, .. }) => {
                        self.publish_tool_progress(&call_id, format!("provider 已完成 {name}"));
                    }
                    Some(ModelEvent::Completed { response }) => return Some(*response),
                    Some(ModelEvent::Failed { error }) => {
                        if error.kind == openbot_model::ModelErrorKind::Cancelled {
                            if self.cancel.is_cancelled() {
                                return None;
                            }
                            self.finish_failed(TurnError::from(error)).await;
                            return None;
                        }
                        if self.should_retry(&error, emitted, attempt) {
                            if !self.retry_wait(attempt, &error).await {
                                return None;
                            }
                            break;
                        }
                        self.finish_model_error(error).await;
                        return None;
                    }
                }
            }
        }
    }

    fn model_request(
        &self,
        step: u32,
        items: Vec<openbot_model::ModelItem>,
        tools: Vec<openbot_model::ToolDefinition>,
    ) -> ModelRequest {
        let remaining = self.turn.deadline_ms().saturating_sub(self.now_ms()).max(1);
        let capabilities = self.provider.capabilities();
        let mut cache = openbot_model::CacheHints::default();
        if capabilities.prompt_cache.key {
            cache.prompt_cache_key = Some(self.session_id.to_string());
        }
        ModelRequest {
            items,
            tool_choice: if tools.is_empty() {
                None
            } else {
                Some(ToolChoice::Auto)
            },
            tools,
            params: SamplingParams {
                max_tokens: Some(if capabilities.max_output_tokens == 0 {
                    self.agent.spec.limits.max_output_tokens
                } else {
                    self.agent
                        .spec
                        .limits
                        .max_output_tokens
                        .min(capabilities.max_output_tokens)
                }),
                ..SamplingParams::default()
            },
            length_policy: openbot_model::LengthPolicy::CompleteToolCalls,
            response_format: None,
            hosted_tools: Vec::new(),
            cache,
            metadata: RequestMetadata {
                trace_id: Some(self.turn.trace_id().to_string()),
                conversation_id: Some(self.session_id.to_string()),
                request_id: Some(format!("{}:step{step}", self.turn.id())),
                deadline: Some(Duration::from_millis(remaining)),
            },
        }
    }

    pub(crate) fn build_context(&self, memory: Option<&str>) -> super::context::BuiltContext {
        let capabilities = self.provider.capabilities();
        ContextBuilder::new(
            capabilities.max_context_tokens,
            self.agent.spec.limits.max_output_tokens,
        )
        .build(&self.agent.spec, &self.agent.skills, &self.history, memory)
    }

    /// 记忆召回是 turn 启动时的一次 IO；失败降级为无记忆，不阻塞采样。
    pub(crate) async fn load_memory(&self) -> Option<String> {
        let memory = self.memory.as_ref()?;
        let query = super::memory::last_user_text(&self.history)?;
        memory.context(&query).await
    }

    fn should_retry(&self, error: &ModelError, emitted: bool, attempt: u32) -> bool {
        error.retryable && !emitted && !error.emitted_output && attempt <= self.config.max_retries
    }

    async fn retry_wait(&self, attempt: u32, error: &ModelError) -> bool {
        let delay = super::retry::retry_after_or_backoff(
            attempt,
            self.config.retry_base_ms,
            error.retry_after,
        );
        let delay_ms = u64::try_from(delay.as_millis()).unwrap_or(u64::MAX);
        self.bus
            .publish_ephemeral(openbot_core::EphemeralEvent::ModelRetrying {
                session_id: self.session_id.clone(),
                turn_id: self.turn.id().clone(),
                attempt,
                delay_ms,
                reason: error.message.clone(),
            });
        tokio::select! {
            () = self.cancel.cancelled() => false,
            () = tokio::time::sleep(delay) => true,
        }
    }

    async fn finish_model_error(&self, error: ModelError) {
        self.finish_failed(TurnError::from(error)).await;
    }
}
