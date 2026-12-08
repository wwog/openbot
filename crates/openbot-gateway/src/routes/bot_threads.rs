//! Profile Bot 线程 HTTP：发消息、读历史、SSE、停止当前 turn。
//! 只做参数校验/错误映射；调度在 ProfileBotActor，历史在 ConversationStore。
//! 不替换旧 `/api/bots/{conversation}` 路由；新路由按 bot_id/thread_id 寻址。

use std::sync::Arc;

use axum::response::sse::{KeepAlive, Sse};
use openbot_actors::bot::profile::{Accepted, Ingest, Rejected, Stop, StopReply};
use openbot_actors::supervisor::EnsureProfileBot;
use openbot_core::{BotId, BotTurnId, ClientMsgId, ConversationId};
use serde::Deserialize;

use super::bots_api::map_bot_registry;
use super::*;

/// 发消息；立即返回 Accepted。
#[derive(Clone, Debug, Deserialize)]
pub struct ThreadMessageRequest {
    pub text: String,
    #[serde(default)]
    pub client_msg_id: Option<String>,
}

/// 停止当前/指定 turn。
#[derive(Clone, Debug, Default, Deserialize)]
pub struct StopThreadRequest {
    #[serde(default)]
    pub turn_id: Option<String>,
    #[serde(default)]
    pub stop_derived_sessions: Option<bool>,
}

pub(super) async fn bot_thread_message(
    State(state): State<GatewayState>,
    Path((bot_id, thread_id)): Path<(String, String)>,
    Json(request): Json<ThreadMessageRequest>,
) -> Result<(StatusCode, Json<Accepted>), ApiError> {
    let text = request.text.trim();
    if text.is_empty() {
        return Err(ApiError::bad_request("消息不能为空", "输入内容后重试"));
    }
    if request.text.chars().count() > state.max_message_chars {
        return Err(ApiError::bad_request(
            format!("消息过长（上限 {} 字符）", state.max_message_chars),
            "缩短消息或拆成多条发送",
        ));
    }
    let record = get_profile(&state, &bot_id).await?;
    let thread_id = parse_conversation(&thread_id)?;
    let actor = ensure_profile_actor(&state, record.profile, thread_id.clone()).await?;
    let mut ingest = Ingest::text(text.to_owned());
    if let Some(id) = request.client_msg_id.filter(|id| !id.trim().is_empty()) {
        ingest = ingest.with_client_msg_id(ClientMsgId::from_string(id));
    }
    let reply = actor
        .ask(ingest)
        .await
        .map_err(|error| ApiError::unavailable(format!("bot actor 不可用: {error}")))?;
    let accepted = reply.result.map_err(map_profile_rejected)?;
    Ok((StatusCode::ACCEPTED, Json(accepted)))
}

pub(super) async fn bot_thread_messages(
    State(state): State<GatewayState>,
    Path((bot_id, thread_id)): Path<(String, String)>,
    Query(query): Query<BotMessagesQuery>,
) -> Result<Json<Vec<openbot_store::ConversationMessage>>, ApiError> {
    let _record = get_profile(&state, &bot_id).await?;
    let thread_id = parse_conversation(&thread_id)?;
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let messages = state
        .bot()?
        .conversations
        .recent(&thread_id, limit)
        .await
        .map_err(|error| ApiError::internal(format!("读取 Bot 消息失败: {error}")))?;
    Ok(Json(messages))
}

pub(super) async fn bot_thread_events(
    State(state): State<GatewayState>,
    Path((bot_id, thread_id)): Path<(String, String)>,
) -> Result<
    Sse<
        impl futures_util::Stream<Item = Result<axum::response::sse::Event, std::convert::Infallible>>,
    >,
    ApiError,
> {
    let _record = get_profile(&state, &bot_id).await?;
    let bot_id = BotId::from_string(bot_id);
    let thread_id = parse_conversation(&thread_id)?;
    let stream = sse::profile_bot_stream(state.profile_bus.clone(), bot_id, thread_id);
    Ok(Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(std::time::Duration::from_secs(15))
            .text("keep-alive"),
    ))
}

pub(super) async fn bot_thread_stop(
    State(state): State<GatewayState>,
    Path((bot_id, thread_id)): Path<(String, String)>,
    Json(request): Json<StopThreadRequest>,
) -> Result<Json<StopReply>, ApiError> {
    let record = get_profile(&state, &bot_id).await?;
    let thread_id = parse_conversation(&thread_id)?;
    let actor = ensure_profile_actor(&state, record.profile, thread_id).await?;
    let stop = Stop {
        turn_id: request
            .turn_id
            .filter(|id| !id.trim().is_empty())
            .map(BotTurnId::from_string),
        stop_derived_sessions: request.stop_derived_sessions.unwrap_or(true),
    };
    let reply = actor
        .ask(stop)
        .await
        .map_err(|error| ApiError::unavailable(format!("bot actor 不可用: {error}")))?;
    Ok(Json(reply))
}

async fn get_profile(
    state: &GatewayState,
    bot_id: &str,
) -> Result<openbot_core::BotRecord, ApiError> {
    let registry = state.bot_registry()?;
    let bot_id = BotId::from_string(bot_id);
    registry
        .get(&bot_id)
        .await
        .map_err(map_bot_registry)?
        .ok_or_else(|| ApiError::not_found(format!("Bot {bot_id} 不存在")))
}

async fn ensure_profile_actor(
    state: &GatewayState,
    profile: openbot_core::BotProfile,
    thread_id: ConversationId,
) -> Result<kameo::actor::ActorRef<openbot_actors::bot::profile::ProfileBotActor>, ApiError> {
    let reply = state
        .supervisor
        .ask(EnsureProfileBot {
            profile: Arc::new(profile),
            thread_id,
            registry: state.bot_registry.clone(),
            bus: state.profile_bus.clone(),
        })
        .await
        .map_err(|error| ApiError::unavailable(format!("supervisor 不可用: {error}")))?;
    reply.result.map_err(map_supervisor)
}

fn map_profile_rejected(error: Rejected) -> ApiError {
    match error {
        Rejected::EmptyInput => ApiError::bad_request("消息不能为空", "输入内容后重试"),
        Rejected::QueueFull { limit } => ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "bot_queue_full",
            format!("Bot 队列已满（上限 {limit}）"),
            true,
            "等待当前 turn 完成或停止后重试",
        ),
        Rejected::ChainLimit(message) => ApiError::bad_request(
            format!("Bot 链级限制: {message}"),
            "缩小任务范围或从新的用户消息开始一条新链",
        ),
        Rejected::NotRunning => ApiError::unavailable("Bot actor 未运行"),
    }
}
