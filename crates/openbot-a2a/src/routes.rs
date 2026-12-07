//! A2A HTTP 边缘：Agent Card 发现 + JSON-RPC POST。
//! 只做协议映射；任务/幂等/状态由 A2aService 与 TaskStore 负责。

use std::convert::Infallible;

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::http::header::CONTENT_TYPE;
use axum::response::sse::{KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use futures_util::StreamExt;

use crate::card::AgentCard;
use crate::jsonrpc::{JsonRpcRequest, JsonRpcResponse};
use crate::service::A2aService;
use crate::service::stream::{is_streaming_method, to_sse};

/// 组装 A2A 路由；可 merge 进主 Router。
pub fn router(service: A2aService) -> Router {
    Router::new()
        .route("/.well-known/agent-card.json", get(agent_card))
        .route("/a2a", post(json_rpc))
        .with_state(service)
}

async fn agent_card(State(service): State<A2aService>) -> Json<AgentCard> {
    Json(service.card().clone())
}

async fn json_rpc(State(service): State<A2aService>, headers: HeaderMap, body: String) -> Response {
    if let Ok(request) = serde_json::from_str::<JsonRpcRequest>(&body)
        && is_streaming_method(&request.method)
    {
        let from_seq = last_event_id(&headers);
        let rpc_id = request.id.clone();
        return match service
            .open_stream(&request.method, request.params, rpc_id.clone(), from_seq)
            .await
        {
            Ok(frames) => {
                let stream = frames.map(|frame| Ok::<_, Infallible>(to_sse(frame)));
                Sse::new(stream)
                    .keep_alive(
                        KeepAlive::new()
                            .interval(std::time::Duration::from_secs(15))
                            .text("keep-alive"),
                    )
                    .into_response()
            }
            Err(error) => {
                let response = JsonRpcResponse::err(rpc_id, error.into());
                let body = serde_json::to_string(&response).unwrap_or_else(|_| "{}".to_owned());
                ([(CONTENT_TYPE, "application/json")], body).into_response()
            }
        };
    }
    let response = service.handle_jsonrpc(&body).await;
    ([(CONTENT_TYPE, "application/json")], response).into_response()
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
