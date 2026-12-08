//! 离线/进程测试用模型：echo 固定回复，hang 等待取消。
//! 只在 models.json 选择 provider id `mock` 时启用；不触网、不需要 key。
//! 不模拟工具调用或 reasoning。

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures_util::stream;
use openbot_model::{
    ContentPart, DeltaChannel, ErrorPhase, HostedToolMask, ModelCapabilities, ModelError,
    ModelErrorKind, ModelEvent, ModelEventStream, ModelItem, ModelMetrics, ModelProtocol,
    ModelProvider, ModelRequest, ModelResponse, ModelUsage, PromptCacheSupport, ReasoningSupport,
    StopReason, StructuredOutputSupport, ToolChoiceModes,
};
use tokio_util::sync::CancellationToken;

/// mock 行为。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MockMode {
    Echo,
    Hang,
}

impl MockMode {
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        match raw.to_ascii_lowercase().as_str() {
            "hang" => Self::Hang,
            _ => Self::Echo,
        }
    }
}

/// mock provider。
pub struct MockProvider {
    mode: MockMode,
    capabilities: ModelCapabilities,
}

impl MockProvider {
    #[must_use]
    pub fn new(mode: MockMode) -> Self {
        Self {
            mode,
            capabilities: ModelCapabilities {
                protocol: ModelProtocol::ChatCompletions,
                model: "mock-model".to_owned(),
                streaming: true,
                tool_calls: false,
                streaming_tool_calls: false,
                parallel_tool_calls: false,
                tool_choice_modes: ToolChoiceModes::default(),
                freeform_tools: false,
                tool_namespaces: false,
                tool_search: false,
                reasoning: ReasoningSupport::default(),
                images: true,
                hosted_tools: HostedToolMask::default(),
                structured_output: StructuredOutputSupport::default(),
                prompt_cache: PromptCacheSupport::default(),
                multiple_system: true,
                max_context_tokens: 32_000,
                max_output_tokens: 1_024,
            },
        }
    }
}

#[async_trait]
impl ModelProvider for MockProvider {
    fn capabilities(&self) -> &ModelCapabilities {
        &self.capabilities
    }

    async fn stream(
        &self,
        request: ModelRequest,
        cancel: CancellationToken,
    ) -> Result<ModelEventStream, ModelError> {
        match self.mode {
            MockMode::Echo => {
                let text = last_user_text(&request).unwrap_or_else(|| "mock".to_owned());
                let response = ModelResponse {
                    items: vec![ModelItem::assistant(
                        format!("mock reply: {text}"),
                        Vec::new(),
                    )],
                    stop: StopReason::EndTurn,
                    stop_message: None,
                    raw_stop_reason: Some("mock".to_owned()),
                    stop_sequence: None,
                    message_id: Some("mock-message".to_owned()),
                    usage: Some(ModelUsage::default()),
                    cost_usd_ticks: None,
                    metrics: ModelMetrics::default(),
                    provider_state: None,
                };
                let events = vec![
                    ModelEvent::Started {
                        request_id: "mock".to_owned(),
                        model: "mock-model".to_owned(),
                    },
                    ModelEvent::Delta {
                        item_index: 0,
                        part_index: 0,
                        channel: DeltaChannel::Text,
                        text: response.assistant_text(),
                    },
                    ModelEvent::Completed {
                        response: Box::new(response),
                    },
                ];
                Ok(Box::pin(stream::iter(events)))
            }
            MockMode::Hang => {
                let events = stream::unfold((0_u8, cancel), |(stage, cancel)| async move {
                    match stage {
                        0 => Some((
                            ModelEvent::Started {
                                request_id: "mock-hang".to_owned(),
                                model: "mock-model".to_owned(),
                            },
                            (1, cancel),
                        )),
                        1 => {
                            cancel.cancelled().await;
                            Some((
                                ModelEvent::Failed {
                                    error: ModelError::new(
                                        ModelErrorKind::Cancelled,
                                        ErrorPhase::Stream,
                                        "mock hang cancelled",
                                    ),
                                },
                                (2, cancel),
                            ))
                        }
                        _ => None,
                    }
                });
                Ok(Box::pin(events))
            }
        }
    }
}

fn last_user_text(request: &ModelRequest) -> Option<String> {
    request.items.iter().rev().find_map(|item| match item {
        ModelItem::User { parts } => {
            let text = parts
                .iter()
                .filter_map(|part| match part {
                    ContentPart::Text(text) => Some(text.as_str()),
                    ContentPart::Image(_) => None,
                })
                .collect::<Vec<_>>()
                .join("\n");
            if text.is_empty() { None } else { Some(text) }
        }
        _ => None,
    })
}

/// 给组合根用的共享 provider。
#[must_use]
pub fn mock_provider(mode: MockMode) -> Arc<MockProvider> {
    Arc::new(MockProvider::new(mode))
}

/// 短等待，避免 mock 过快导致测试观察不到中间态。
pub async fn pace() {
    tokio::time::sleep(Duration::from_millis(10)).await;
}
