//! A2A HTTP 边缘：Agent Card 发现 + JSON-RPC POST + Bearer 鉴权/限流。
//! 只做协议映射与前置策略；任务/幂等/状态由 A2aService 与 TaskStore 负责。

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use a2a::jsonrpc::{JsonRpcError, JsonRpcId, JsonRpcRequest, JsonRpcResponse};
use axum::Json;
use axum::Router;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::header::{CONTENT_TYPE, RETRY_AFTER, WWW_AUTHENTICATE};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use futures_util::StreamExt;

use crate::edge::{A2aEdgeConfig, RateLimiter, bearer_token, token_matches};
use crate::service::A2aService;
use crate::service::stream::{is_streaming_method, to_sse};
use a2a::agent_card::AgentCard;

/// 部署层鉴权/限流的 JSON-RPC 错误码；A2A 规范只定义 HTTP 状态，错误体沿用 JSON-RPC。
const AUTH_REQUIRED: i32 = -32010;
const RATE_LIMITED: i32 = -32011;

#[derive(Clone)]
struct A2aState {
    service: A2aService,
    bearer_token: Option<String>,
    limiter: Option<Arc<RateLimiter>>,
}

/// 组装 A2A 路由；默认不鉴权、不限流。
pub fn router(service: A2aService) -> Router {
    router_with_config(service, A2aEdgeConfig::default())
}

/// 带边缘策略的 A2A 路由；Agent Card 始终公开。
pub fn router_with_config(service: A2aService, config: A2aEdgeConfig) -> Router {
    let state = A2aState {
        service,
        bearer_token: config.bearer_token.filter(|token| !token.trim().is_empty()),
        limiter: config
            .rate_limit
            .map(|config| Arc::new(RateLimiter::new(config))),
    };
    Router::new()
        .route("/.well-known/agent-card.json", get(agent_card))
        .route("/a2a", post(json_rpc))
        // A2A 消息可以携带较大的 parts；显式限制，避免 axum 默认 2MB 静默拒绝。
        .layer(DefaultBodyLimit::max(10 * 1024 * 1024))
        .with_state(state)
}

async fn agent_card(State(state): State<A2aState>) -> Json<AgentCard> {
    Json(state.service.card().clone())
}

async fn json_rpc(State(state): State<A2aState>, headers: HeaderMap, body: String) -> Response {
    if let Some(expected) = &state.bearer_token {
        let Some(provided) = bearer_token(&headers) else {
            return edge_error(
                StatusCode::UNAUTHORIZED,
                AUTH_REQUIRED,
                "missing bearer token",
                Some((
                    WWW_AUTHENTICATE.as_str(),
                    "Bearer realm=\"openbot-a2a\"".to_owned(),
                )),
            );
        };
        if !token_matches(expected, provided) {
            return edge_error(
                StatusCode::UNAUTHORIZED,
                AUTH_REQUIRED,
                "invalid bearer token",
                Some((
                    WWW_AUTHENTICATE.as_str(),
                    "Bearer realm=\"openbot-a2a\"".to_owned(),
                )),
            );
        }
    }
    if let Some(limiter) = &state.limiter {
        let key = if state.bearer_token.is_some() {
            bearer_token(&headers).unwrap_or("anonymous")
        } else {
            "anonymous"
        };
        if let Err(retry_after) = limiter.check(key) {
            return edge_error(
                StatusCode::TOO_MANY_REQUESTS,
                RATE_LIMITED,
                "rate limit exceeded",
                Some((RETRY_AFTER.as_str(), retry_after_seconds(retry_after))),
            );
        }
    }

    if let Ok(request) = serde_json::from_str::<JsonRpcRequest>(&body)
        && is_streaming_method(&request.method)
    {
        let from_seq = last_event_id(&headers);
        let rpc_id = request.id.clone();
        return match state
            .service
            .open_stream(&request.method, request.params, rpc_id.clone(), from_seq)
            .await
        {
            Ok(frames) => {
                let stream = frames.map(|frame| Ok::<_, Infallible>(to_sse(frame)));
                Sse::new(stream)
                    .keep_alive(
                        KeepAlive::new()
                            .interval(Duration::from_secs(15))
                            .text("keep-alive"),
                    )
                    .into_response()
            }
            Err(error) => {
                let response = JsonRpcResponse::error(rpc_id, error.into());
                let body = serde_json::to_string(&response).unwrap_or_else(|_| "{}".to_owned());
                ([(CONTENT_TYPE, "application/json")], body).into_response()
            }
        };
    }
    let response = state.service.handle_jsonrpc(&body).await;
    ([(CONTENT_TYPE, "application/json")], response).into_response()
}

fn edge_error(
    status: StatusCode,
    code: i32,
    message: &str,
    header: Option<(&str, String)>,
) -> Response {
    let response = JsonRpcResponse::error(
        JsonRpcId::Null,
        JsonRpcError {
            code,
            message: message.to_owned(),
            data: None,
        },
    );
    let body = serde_json::to_string(&response).unwrap_or_else(|_| "{}".to_owned());
    let mut response = ([(CONTENT_TYPE, "application/json")], body).into_response();
    *response.status_mut() = status;
    if let Some((name, value)) = header
        && let Ok(name) = name.parse::<axum::http::HeaderName>()
        && let Ok(value) = value.parse::<axum::http::HeaderValue>()
    {
        response.headers_mut().insert(name, value);
    }
    response
}

fn retry_after_seconds(duration: Duration) -> String {
    let seconds = duration.as_secs() + u64::from(duration.subsec_nanos() > 0);
    seconds.max(1).to_string()
}

fn last_event_id(headers: &HeaderMap) -> u64 {
    headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(0)
}

#[cfg(test)]
#[path = "routes_test.rs"]
mod tests;
