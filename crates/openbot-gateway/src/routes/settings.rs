//! 模型供应商、默认模型与应用配置 API。
//! 读写 `ModelRegistry`（models.json）与 `ConfigStore`（config.json）；
//! discover/test 直接访问上游，错误只回摘要，不记录密钥。

use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use openbot_core::ModelRef;
use serde::{Deserialize, Serialize};

use crate::config_store::AppConfig;
use crate::error::ApiError;
use crate::models_config::{
    ModelDefaults, ProviderDraft, ProviderModel, ProviderView, bad_request,
};
use crate::state::GatewayState;

fn models(state: &GatewayState) -> Result<Arc<crate::models_config::ModelRegistry>, ApiError> {
    state
        .models
        .clone()
        .ok_or_else(|| ApiError::unavailable("模型配置未初始化"))
}

fn config_store(state: &GatewayState) -> Result<Arc<crate::config_store::ConfigStore>, ApiError> {
    state
        .config
        .clone()
        .ok_or_else(|| ApiError::unavailable("应用配置未初始化"))
}

pub async fn list_providers(
    State(state): State<GatewayState>,
) -> Result<Json<Vec<ProviderView>>, ApiError> {
    Ok(Json(models(&state)?.providers()))
}

pub async fn upsert_provider(
    State(state): State<GatewayState>,
    Json(draft): Json<ProviderDraft>,
) -> Result<Json<ProviderView>, ApiError> {
    models(&state)?.upsert(draft).map(Json).map_err(bad_request)
}

pub async fn delete_provider(
    State(state): State<GatewayState>,
    Path(provider_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    match models(&state)?.delete(&provider_id) {
        Ok(true) => Ok(StatusCode::NO_CONTENT),
        Ok(false) => Err(ApiError::not_found("供应商不存在")),
        Err(error) => Err(bad_request(error)),
    }
}

pub async fn get_model_defaults(
    State(state): State<GatewayState>,
) -> Result<Json<ModelDefaults>, ApiError> {
    Ok(Json(models(&state)?.defaults()))
}

pub async fn set_model_defaults(
    State(state): State<GatewayState>,
    Json(defaults): Json<ModelDefaults>,
) -> Result<Json<ModelDefaults>, ApiError> {
    models(&state)?
        .set_defaults(defaults)
        .map(Json)
        .map_err(bad_request)
}

pub async fn list_models(
    State(state): State<GatewayState>,
) -> Result<Json<Vec<ModelRef>>, ApiError> {
    Ok(Json(models(&state)?.catalog()))
}

pub async fn get_config(State(state): State<GatewayState>) -> Result<Json<AppConfig>, ApiError> {
    Ok(Json(config_store(&state)?.get()))
}

/// 保存配置。bind/dataDir/workspace 的变更需要重启才生效；这里只保证落盘结果一致。
pub async fn put_config(
    State(state): State<GatewayState>,
    Json(config): Json<AppConfig>,
) -> Result<Json<AppConfig>, ApiError> {
    config_store(&state)?
        .put(config)
        .map(Json)
        .map_err(bad_request)
}

/// 可编辑草稿 + 单个模型；用于「测试」按钮。
#[derive(Clone, Debug, Deserialize)]
pub struct TestRequest {
    #[serde(flatten)]
    pub draft: ProviderDraft,
    pub model: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct DiscoverResponse {
    pub models: Vec<ProviderModel>,
}

#[derive(Clone, Debug, Serialize)]
pub struct TestResponse {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub async fn discover_models(
    State(state): State<GatewayState>,
    Json(draft): Json<ProviderDraft>,
) -> Result<Json<DiscoverResponse>, ApiError> {
    let registry = models(&state)?;
    let key = registry
        .key_for(draft.id.as_deref(), draft.api_key.as_deref())
        .ok_or_else(|| ApiError::bad_request("缺少 API Key", "填写 API Key 后重试"))?;
    let client = http_client()?;
    let urls = discovery_urls(&draft.api, &draft.base_url);
    let mut last_error = "上游未返回模型列表".to_owned();
    for url in urls {
        match fetch_models(&client, &draft.api, &url, &key).await {
            Ok(ids) if !ids.is_empty() => {
                return Ok(Json(DiscoverResponse {
                    models: ids.into_iter().map(ProviderModel::new).collect(),
                }));
            }
            Ok(_) => last_error = "上游返回空模型列表".to_owned(),
            Err(error) => last_error = error,
        }
    }
    Err(ApiError::bad_request(
        format!("拉取模型失败：{last_error}"),
        "检查 Base URL 与 API Key 后重试",
    ))
}

pub async fn test_model(
    State(state): State<GatewayState>,
    Json(request): Json<TestRequest>,
) -> Result<Json<TestResponse>, ApiError> {
    let registry = models(&state)?;
    let Some(key) = registry.key_for(
        request.draft.id.as_deref(),
        request.draft.api_key.as_deref(),
    ) else {
        return Ok(Json(TestResponse {
            ok: false,
            error: Some("缺少 API Key".to_owned()),
        }));
    };
    if request.model.trim().is_empty() {
        return Ok(Json(TestResponse {
            ok: false,
            error: Some("请选择模型".to_owned()),
        }));
    }
    let client = http_client()?;
    let result = probe_model(&client, &request.draft, &request.model, &key).await;
    Ok(Json(TestResponse {
        ok: result.is_ok(),
        error: result.err(),
    }))
}

/// 生成模型发现候选地址。
/// Base URL 常带 `/anthropic`、`/v1` 甚至完整端点（`/chat/completions`），
/// 直接拼 `/models` 会打到不存在的路径：DeepSeek 的模型列表在站点根，
/// 不在 `/anthropic` 下。因此先剥离端点后缀并派生父级根地址，再按协议
/// 依次尝试；最多 3 个 base，避免对不存在的路径发太多请求。
fn discovery_urls(api: &str, base_url: &str) -> Vec<String> {
    let trimmed = base_url.trim().trim_end_matches('/');
    let without_endpoint = trimmed
        .strip_suffix("/chat/completions")
        .or_else(|| trimmed.strip_suffix("/completions"))
        .or_else(|| trimmed.strip_suffix("/responses"))
        .or_else(|| trimmed.strip_suffix("/messages"))
        .unwrap_or(trimmed);
    let mut bases = Vec::new();
    push_unique(&mut bases, without_endpoint);
    let mut index = 0;
    while index < bases.len() {
        let base = bases[index].clone();
        if let Some(root) = base.strip_suffix("/anthropic") {
            push_unique(&mut bases, root);
        }
        if let Some(root) = base.strip_suffix("/v1") {
            push_unique(&mut bases, root);
        }
        index += 1;
    }

    let mut urls = Vec::new();
    for base in bases {
        // base 已带版本段时只补 `/models`，否则按协议优先尝试规范路径。
        if base.ends_with("/v1") {
            push_unique(&mut urls, &format!("{base}/models"));
            continue;
        }
        let paths: &[&str] = if api == "anthropic" {
            &["/v1/models", "/models"]
        } else {
            &["/models", "/v1/models"]
        };
        for path in paths {
            push_unique(&mut urls, &format!("{base}{path}"));
        }
    }
    urls
}

fn push_unique(list: &mut Vec<String>, value: &str) {
    if !value.is_empty() && !list.iter().any(|item| item == value) {
        list.push(value.to_owned());
    }
}

fn http_client() -> Result<reqwest::Client, ApiError> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|error| ApiError::internal(format!("HTTP 客户端初始化失败: {error}")))
}

async fn fetch_models(
    client: &reqwest::Client,
    api: &str,
    url: &str,
    key: &str,
) -> Result<Vec<String>, String> {
    let response = authorized(client.get(url), api, key)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    let status = response.status();
    let text = response.text().await.map_err(|error| error.to_string())?;
    if !status.is_success() {
        return Err(format!("HTTP {status}: {}", snippet(&text)));
    }
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| "响应不是 JSON".to_owned())?;
    let items = value
        .get("data")
        .or_else(|| value.get("models"))
        .and_then(|value| value.as_array())
        .ok_or_else(|| "响应缺少 data/models".to_owned())?;
    let mut ids: Vec<String> = Vec::new();
    for item in items {
        let id = item
            .get("id")
            .or_else(|| item.get("name"))
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .trim();
        if !id.is_empty() && !ids.iter().any(|existing| existing == id) {
            ids.push(id.to_owned());
        }
    }
    Ok(ids)
}

async fn probe_model(
    client: &reqwest::Client,
    draft: &ProviderDraft,
    model: &str,
    key: &str,
) -> Result<(), String> {
    let base = draft.base_url.trim().trim_end_matches('/');
    let (urls, body) = match draft.api.as_str() {
        "anthropic" => (
            vec![format!("{base}/v1/messages"), format!("{base}/messages")],
            serde_json::json!({
                "model": model,
                "max_tokens": 1,
                "messages": [{ "role": "user", "content": "ping" }],
            }),
        ),
        "responses" => (
            vec![format!("{base}/responses")],
            serde_json::json!({ "model": model, "input": "ping", "max_output_tokens": 1 }),
        ),
        _ => (
            vec![format!("{base}/chat/completions")],
            serde_json::json!({
                "model": model,
                "messages": [{ "role": "user", "content": "ping" }],
                "max_tokens": 1,
                "stream": false,
            }),
        ),
    };
    let mut last_error = String::from("没有可用的测试端点");
    for url in urls {
        let response = authorized(client.post(&url), &draft.api, key)
            .json(&body)
            .send()
            .await
            .map_err(|error| error.to_string())?;
        let status = response.status();
        if status.is_success() {
            return Ok(());
        }
        let text = response.text().await.unwrap_or_default();
        last_error = format!("HTTP {status}: {}", snippet(&text));
    }
    Err(last_error)
}

fn authorized(request: reqwest::RequestBuilder, api: &str, key: &str) -> reqwest::RequestBuilder {
    if api == "anthropic" {
        request
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01")
            .bearer_auth(key)
    } else {
        request.bearer_auth(key)
    }
}

/// 上游错误只取前 200 字符，避免把整页 HTML 写进响应。
fn snippet(text: &str) -> String {
    let trimmed = text.trim();
    let mut value: String = trimmed.chars().take(200).collect();
    if trimmed.chars().count() > 200 {
        value.push('…');
    }
    value
}

#[cfg(test)]
#[path = "settings_test.rs"]
mod tests;
