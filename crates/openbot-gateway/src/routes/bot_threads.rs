//! Profile Bot 线程 HTTP：创建/列表、发消息、读历史、SSE、停止当前 turn。
//! 只做参数校验/错误映射；调度在 ProfileBotActor，历史在 ConversationStore。
//! 线程必须先登记参与者（`bot_threads`）才能读写；thread id 本身不携带所有权。

use std::sync::Arc;

use axum::response::sse::{KeepAlive, Sse};
use openbot_actors::bot::profile::{Accepted, Ingest, Rejected, Stop, StopReply};
use openbot_actors::supervisor::EnsureProfileBot;
use openbot_core::{
    BotId, BotThread, BotThreadEvent, BotThreadEventKind, BotThreadStatus, BotTurnId, ClientMsgId,
    ConversationId,
};
use openbot_store::BotThreadError;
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

/// 线程列表分页。
#[derive(Clone, Debug, Default, Deserialize)]
pub struct BotThreadsQuery {
    #[serde(default)]
    pub limit: Option<usize>,
}

/// durable 事件回放参数；`after` 与 SSE Last-Event-ID 同义。
#[derive(Clone, Debug, Default, Deserialize)]
pub struct BotThreadLogQuery {
    #[serde(default)]
    pub after: Option<u64>,
    #[serde(default)]
    pub limit: Option<usize>,
}

/// 打开使用者↔Bot 线程；同一 Bot 复用固定 id，旧 UI 的 `ui_{bot_id}` 历史不丢。
pub(super) async fn create_bot_thread(
    State(state): State<GatewayState>,
    Path(bot_id): Path<String>,
) -> Result<Json<BotThread>, ApiError> {
    let record = get_profile(&state, &bot_id).await?;
    let store = state.bot_threads()?;
    let thread = BotThread::user_bot(
        user_thread_id(&record.profile.id),
        record.profile.id.clone(),
        record.profile.scope.clone(),
        now_ms(),
    );
    let ensured = store.ensure(&thread).await.map_err(map_thread_error)?;
    if ensured.created
        && let Ok(log) = state.bot_thread_log()
        && let Err(error) = log
            .append(
                &ensured.thread.id,
                now_ms(),
                None,
                None,
                BotThreadEventKind::ThreadStarted {
                    participants: ensured.thread.participants.clone(),
                    scope: ensured.thread.scope.clone(),
                },
            )
            .await
    {
        tracing::warn!(%error, "failed to write thread_started");
    }
    Ok(Json(ensured.thread))
}

/// 列出该 Bot 参与的线程；参与者视图，不是所有权。
pub(super) async fn list_bot_threads(
    State(state): State<GatewayState>,
    Path(bot_id): Path<String>,
    Query(query): Query<BotThreadsQuery>,
) -> Result<Json<Vec<BotThread>>, ApiError> {
    let record = get_profile(&state, &bot_id).await?;
    let store = state.bot_threads()?;
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let threads = store
        .list_for_bot(&record.profile.id, limit)
        .await
        .map_err(map_thread_error)?;
    Ok(Json(threads))
}

/// 回放 durable 事件；`after` 是客户端最后看到的 seq。
pub(super) async fn bot_thread_log(
    State(state): State<GatewayState>,
    Path((bot_id, thread_id)): Path<(String, String)>,
    Query(query): Query<BotThreadLogQuery>,
) -> Result<Json<Vec<BotThreadEvent>>, ApiError> {
    let record = get_profile(&state, &bot_id).await?;
    let thread_id = parse_conversation(&thread_id)?;
    require_thread(&state, &record.profile.id, &thread_id, false).await?;
    let log = state.bot_thread_log()?;
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    let events = log
        .after(&thread_id, query.after.unwrap_or(0), limit)
        .await
        .map_err(|error| ApiError::internal(format!("读取 BotThread 日志失败: {error}")))?;
    Ok(Json(events))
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
    let thread = require_thread(&state, &record.profile.id, &thread_id, true).await?;
    if !thread.has_user() {
        // Bot↔Bot 线程只接受 Bot 消息；使用者可以观察，但不能以参与者身份注入。
        return Err(ApiError::conflict(
            "thread_not_user",
            format!("线程 {thread_id} 是 Bot 之间的对话"),
            "在 Bot 的用户线程中发言",
        ));
    }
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
    let record = get_profile(&state, &bot_id).await?;
    let thread_id = parse_conversation(&thread_id)?;
    require_thread(&state, &record.profile.id, &thread_id, false).await?;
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
    let record = get_profile(&state, &bot_id).await?;
    let thread_id = parse_conversation(&thread_id)?;
    require_thread(&state, &record.profile.id, &thread_id, false).await?;
    let bot_id = record.profile.id;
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
    require_thread(&state, &record.profile.id, &thread_id, false).await?;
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

/// 线程读写前的参与者校验；不存在与不参与都返回 404，避免泄漏 thread 存在性。
async fn require_thread(
    state: &GatewayState,
    bot_id: &BotId,
    thread_id: &ConversationId,
    require_active: bool,
) -> Result<BotThread, ApiError> {
    let store = state.bot_threads()?;
    let thread = store
        .get(thread_id)
        .await
        .map_err(map_thread_error)?
        .ok_or_else(|| ApiError::not_found(format!("线程 {thread_id} 不存在")))?;
    if !thread.has_bot(bot_id) {
        return Err(ApiError::not_found(format!("线程 {thread_id} 不存在")));
    }
    if require_active && thread.status != BotThreadStatus::Active {
        return Err(ApiError::conflict(
            "thread_closed",
            format!("线程 {thread_id} 已关闭"),
            "打开新的线程继续对话",
        ));
    }
    Ok(thread)
}

fn user_thread_id(bot_id: &BotId) -> ConversationId {
    ConversationId::from_string(format!("ui_{}", bot_id.as_str()))
}

fn map_thread_error(error: BotThreadError) -> ApiError {
    match error {
        BotThreadError::Invalid(message) => {
            ApiError::bad_request(format!("BotThread 无效: {message}"), "修正后重试")
        }
        BotThreadError::Closed(id) => ApiError::conflict(
            "thread_closed",
            format!("线程 {id} 已关闭"),
            "打开新的线程继续对话",
        ),
        BotThreadError::ParticipantMismatch(id) => ApiError::conflict(
            "thread_participant_mismatch",
            format!("线程 {id} 已属于其他参与者"),
            "使用该 Bot 自己的线程",
        ),
        BotThreadError::Store(error) => {
            ApiError::internal(format!("BotThread 目录不可用: {error}"))
        }
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
        })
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
