//! 把 OpenBot 的 ModelConfig 映射成 grok-build 的 SamplerConfig。
//! 只处理协议、鉴权、base_url、header 和超时；不做网络请求。
//! Anthropic Messages 默认补 `anthropic-version`，但调用方可以覆盖。

use indexmap::IndexMap;
use openbot_model::{ModelConfig, ModelProtocol};
use xai_grok_sampler::{ApiBackend, AuthScheme, SamplerConfig};

/// 配置层错误。不要把 api_key 放进错误信息。
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConfigError {
    #[error("base_url is empty")]
    BaseUrl,
    #[error("api_key is empty")]
    ApiKey,
    #[error("model is empty")]
    Model,
}

pub(crate) fn sampler_config(config: &ModelConfig) -> Result<SamplerConfig, ConfigError> {
    if config.base_url.trim().is_empty() {
        return Err(ConfigError::BaseUrl);
    }
    if config.api_key.trim().is_empty() {
        return Err(ConfigError::ApiKey);
    }
    if config.model.trim().is_empty() {
        return Err(ConfigError::Model);
    }

    let api_backend = match config.protocol {
        ModelProtocol::ChatCompletions => ApiBackend::ChatCompletions,
        ModelProtocol::Responses => ApiBackend::Responses,
        ModelProtocol::Messages => ApiBackend::Messages,
    };
    let auth_scheme = match config.protocol {
        ModelProtocol::Messages => AuthScheme::XApiKey,
        ModelProtocol::ChatCompletions | ModelProtocol::Responses => AuthScheme::Bearer,
    };

    let mut extra_headers = IndexMap::new();
    for (name, value) in &config.extra_headers {
        extra_headers.insert(name.clone(), value.clone());
    }
    if config.protocol == ModelProtocol::Messages
        && !extra_headers.contains_key("anthropic-version")
    {
        extra_headers.insert("anthropic-version".to_string(), "2023-06-01".to_string());
    }

    Ok(SamplerConfig {
        api_key: Some(config.api_key.clone()),
        base_url: config.base_url.clone(),
        model: config.model.clone(),
        max_completion_tokens: config.max_tokens,
        temperature: config.temperature,
        api_backend,
        auth_scheme,
        extra_headers,
        context_window: config.context_window,
        force_http1: config.force_http1,
        idle_timeout_secs: Some(config.idle_timeout.as_secs().max(1)),
        ..SamplerConfig::default()
    })
}

#[cfg(test)]
#[path = "config_test.rs"]
mod tests;
