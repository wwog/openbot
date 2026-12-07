//! SamplingClient 的生命周期与协议选择。
//! 只负责建立流并映射事件；不重试、不执行工具、不持有会话状态。
//! 所有错误都转成稳定文本，绝不包含 api_key。

use std::fmt;
use std::pin::Pin;
use std::time::Duration;

use futures_util::{Stream, StreamExt};
use openbot_model::{ModelConfig, ModelEvent, ModelProtocol, ModelRequest};
use xai_grok_sampler::{
    RequestId, SamplingClient, SamplingEvent, stream_chat_completions, stream_messages,
    stream_responses,
};

use crate::config;
use crate::convert;

/// 归一化后的模型流。
pub type ModelStream = Pin<Box<dyn Stream<Item = ModelEvent> + Send>>;

/// 适配层错误。`String` 只保存可展示信息，不保存密钥。
#[derive(Debug, thiserror::Error)]
pub enum GrokModelError {
    #[error("config: {0}")]
    Config(String),
    #[error("sampler: {0}")]
    Sampler(String),
    #[error("request: {0}")]
    Request(String),
}

/// 一个模型端点。内部 `SamplingClient` 可 Clone，连接池由 reqwest 共享。
pub struct GrokModel {
    client: SamplingClient,
    protocol: ModelProtocol,
    model: String,
    max_tokens: Option<u32>,
    temperature: Option<f32>,
}

impl fmt::Debug for GrokModel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GrokModel")
            .field("protocol", &self.protocol)
            .field("model", &self.model)
            .field("max_tokens", &self.max_tokens)
            .field("temperature", &self.temperature)
            .finish_non_exhaustive()
    }
}

impl GrokModel {
    pub fn new(config: ModelConfig) -> Result<Self, GrokModelError> {
        let protocol = config.protocol;
        let model = config.model.clone();
        let max_tokens = config.max_tokens;
        let temperature = config.temperature;
        let sampler = config::sampler_config(&config)
            .map_err(|error| GrokModelError::Config(error.to_string()))?;
        let client = SamplingClient::new(sampler)
            .map_err(|error| GrokModelError::Sampler(error.to_string()))?;
        Ok(Self {
            client,
            protocol,
            model,
            max_tokens,
            temperature,
        })
    }

    #[must_use]
    pub fn protocol(&self) -> ModelProtocol {
        self.protocol
    }

    #[must_use]
    pub fn model(&self) -> &str {
        &self.model
    }

    pub async fn stream(&self, request: ModelRequest) -> Result<ModelStream, GrokModelError> {
        let conversation =
            convert::build_request(&self.model, self.max_tokens, self.temperature, request)
                .map_err(|error| GrokModelError::Request(error.to_string()))?;

        let request_id = RequestId::random();
        let idle_timeout = Duration::from_secs(60);
        let events: Pin<Box<dyn Stream<Item = SamplingEvent> + Send>> = match self.protocol {
            ModelProtocol::ChatCompletions => {
                let (raw, metadata) = self
                    .client
                    .conversation_stream(conversation)
                    .await
                    .map_err(|error| GrokModelError::Sampler(error.to_string()))?;
                Box::pin(stream_chat_completions(
                    raw,
                    metadata,
                    request_id,
                    idle_timeout,
                ))
            }
            ModelProtocol::Messages => {
                let (raw, metadata) = self
                    .client
                    .conversation_stream_messages(conversation)
                    .await
                    .map_err(|error| GrokModelError::Sampler(error.to_string()))?;
                Box::pin(stream_messages(raw, metadata, request_id, idle_timeout))
            }
            ModelProtocol::Responses => {
                let (raw, metadata, doom_loop) = self
                    .client
                    .conversation_stream_responses(conversation)
                    .await
                    .map_err(|error| GrokModelError::Sampler(error.to_string()))?;
                Box::pin(stream_responses(
                    raw,
                    metadata,
                    request_id,
                    idle_timeout,
                    doom_loop,
                ))
            }
        };

        Ok(Box::pin(events.filter_map(|event| async move {
            convert::map_event(event)
        })))
    }
}

#[cfg(test)]
#[path = "client_test.rs"]
mod tests;
