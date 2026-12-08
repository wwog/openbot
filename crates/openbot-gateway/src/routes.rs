//! HTTP 路由：session 创建/查询、消息、取消、审批、SSE。
//! 只做参数校验和错误映射；命令转发给 Supervisor/SessionActor。
//! 不提供页面：默认 UI 由 packages/app 独立提供，根路径不再返回 HTML。

use std::path::PathBuf;
use std::time::Instant;

use axum::extract::{Path, Query, State};
use axum::http::header::{self, HeaderValue};
use axum::http::{HeaderMap, Method, Request, StatusCode};
use axum::middleware::{self, Next};
use axum::response::sse::{KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use openbot_actors::bot::{BotRejected, Ingest};
use openbot_actors::session::{
    EnqueueMode, EnqueueRejected, EnqueueTurn, SessionCommandError, SessionHandle,
    SessionHandleError,
};
use openbot_actors::supervisor::{
    DetachProject, Drain, DrainAck, EnsureBot, EnsureSession, EnsureSessionOnNode, GetSession,
    GetSessionHandle, IsDraining, ListSessions, RenameSession, SessionInfo, SetSessionModel,
    SupervisorError,
};
use openbot_core::{
    AgentId, AgentRef, ApprovalDecision, CancelReason, ClientMsgId, ConversationId, ModelRef,
    ProjectId, ProjectRecord, SessionId, SessionOwner, SessionSpec, TraceId, TurnId,
};
use openbot_model::ContentPart;
use openbot_store::ConversationMessage;
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;

use crate::error::ApiError;
use crate::sse;
use crate::state::{GatewayState, ServerInfo};

#[path = "routes/projects.rs"]
mod projects;

#[path = "routes/bots.rs"]
mod bots_api;

#[path = "routes/bot_threads.rs"]
mod bot_threads;

#[path = "routes/settings.rs"]
mod settings_api;

use settings_api::{
    delete_provider, discover_models, get_config, get_model_defaults, list_models, list_providers,
    put_config, set_model_defaults, test_model, upsert_provider,
};

use bot_threads::{
    bot_thread_events, bot_thread_log, bot_thread_message, bot_thread_messages, bot_thread_stop,
    create_bot_thread, list_bot_threads,
};
use bots_api::{
    bot_memory, bot_sessions, create_bot, delete_bot, get_bot, get_bot_card, list_bots,
};
use projects::{create_project, delete_project, get_project, list_projects, set_project_memory};

const MAX_SESSION_NAME_CHARS: usize = 120;
const MAX_PROJECT_NAME_CHARS: usize = 80;

/// 组装网关 Router。
pub fn router(state: GatewayState) -> Router {
    Router::new()
        .route("/healthz", get(health))
        .route("/readyz", get(ready))
        .route("/api/server", get(server_info))
        .route("/api/providers", get(list_providers).post(upsert_provider))
        .route("/api/providers/discover", post(discover_models))
        .route("/api/providers/test", post(test_model))
        .route("/api/providers/{provider_id}", delete(delete_provider))
        .route(
            "/api/model-defaults",
            get(get_model_defaults).put(set_model_defaults),
        )
        .route("/api/models", get(list_models))
        .route("/api/config", get(get_config).put(put_config))
        .route("/api/sessions", get(list_sessions).post(create_session))
        .route("/api/projects", get(list_projects).post(create_project))
        .route(
            "/api/projects/{project_id}",
            get(get_project).delete(delete_project),
        )
        .route(
            "/api/projects/{project_id}/memory",
            axum::routing::patch(set_project_memory),
        )
        .route("/api/bots", get(list_bots).post(create_bot))
        .route("/api/bots/{bot_id}", get(get_bot).delete(delete_bot))
        .route("/api/bots/{bot_id}/card", get(get_bot_card))
        .route("/api/bots/{bot_id}/memory", get(bot_memory))
        .route("/api/bots/{bot_id}/sessions", get(bot_sessions))
        .route(
            "/api/bots/{bot_id}/threads",
            get(list_bot_threads).post(create_bot_thread),
        )
        .route(
            "/api/bots/{bot_id}/threads/{thread_id}/messages",
            get(bot_thread_messages).post(bot_thread_message),
        )
        .route(
            "/api/bots/{bot_id}/threads/{thread_id}/events",
            get(bot_thread_events),
        )
        .route(
            "/api/bots/{bot_id}/threads/{thread_id}/log",
            get(bot_thread_log),
        )
        .route(
            "/api/bots/{bot_id}/threads/{thread_id}/stop",
            post(bot_thread_stop),
        )
        .route(
            "/api/sessions/{session_id}",
            get(get_session).patch(rename_session),
        )
        .route("/api/sessions/{session_id}/messages", post(send_message))
        .route("/api/sessions/{session_id}/model", put(set_session_model))
        .route("/api/sessions/{session_id}/cancel", post(cancel))
        .route(
            "/api/sessions/{session_id}/approvals/{approval_id}",
            post(resolve_approval),
        )
        .route("/api/sessions/{session_id}/events", get(events))
        .route(
            "/api/bots/{conversation}/messages",
            get(bot_messages).post(bot_message),
        )
        .route("/api/bots/{conversation}/events", get(bot_events))
        .route("/admin/drain", post(admin_drain))
        .route("/admin/status", get(admin_status))
        .layer(middleware::from_fn(log_requests))
        .layer(middleware::from_fn(cors))
        .with_state(state)
}

/// 请求日志：只记录方法、路径、状态与耗时，不记录 body，避免把消息内容写进日志。
/// 健康检查降到 debug，其余 4xx 记 warn、5xx 记 error，便于直接过滤失败请求。
async fn log_requests(request: Request<axum::body::Body>, next: Next) -> Response {
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let started = Instant::now();
    let response = next.run(request).await;
    let status = response.status();
    let elapsed_ms = started.elapsed().as_millis() as u64;
    if path == "/healthz" || path == "/readyz" {
        tracing::debug!(%method, %path, %status, elapsed_ms, "http request");
    } else if status.is_server_error() {
        tracing::error!(%method, %path, %status, elapsed_ms, "http request failed");
    } else if status.is_client_error() {
        tracing::warn!(%method, %path, %status, elapsed_ms, "http request rejected");
    } else {
        tracing::info!(%method, %path, %status, elapsed_ms, "http request");
    }
    response
}

/// 本地渲染层跨源访问：Electron 的 file:// 发送 `Origin: null`，Vite 开发页
/// 来自 localhost。只放行本机来源，避免任意网页调用本地网关。
async fn cors(request: Request<axum::body::Body>, next: Next) -> Response {
    let origin = request
        .headers()
        .get(header::ORIGIN)
        .filter(|value| is_local_origin(value))
        .cloned();
    // 预检必须在路由前短路：OPTIONS 没有对应 handler，继续走会得到 405。
    if request.method() == Method::OPTIONS {
        let mut response = StatusCode::NO_CONTENT.into_response();
        apply_cors_headers(&mut response, origin);
        return response;
    }
    let mut response = next.run(request).await;
    apply_cors_headers(&mut response, origin);
    response
}

fn is_local_origin(value: &HeaderValue) -> bool {
    let Ok(origin) = value.to_str() else {
        return false;
    };
    // `null` 是 file:// 与沙箱页面的来源；其余只接受本机回环地址。
    origin == "null"
        || origin == "http://127.0.0.1"
        || origin == "http://localhost"
        || origin.starts_with("http://127.0.0.1:")
        || origin.starts_with("http://localhost:")
}

fn apply_cors_headers(response: &mut Response, origin: Option<HeaderValue>) {
    let headers = response.headers_mut();
    if let Some(origin) = origin {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
        headers.insert(header::VARY, HeaderValue::from_static("Origin"));
    }
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, PATCH, DELETE, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("content-type, last-event-id"),
    );
    headers.insert(
        header::ACCESS_CONTROL_MAX_AGE,
        HeaderValue::from_static("600"),
    );
}

/// 会话创建参数；只允许选择已注册的 Agent 版本。
#[derive(Clone, Debug, Deserialize)]
pub struct CreateSessionRequest {
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub agent_version: Option<u32>,
    #[serde(default)]
    pub cwd: Option<PathBuf>,
    #[serde(default)]
    pub client_key: Option<String>,
    /// 显式远端 placement；None/空串表示本地。
    #[serde(default)]
    pub node: Option<String>,
    /// 用户可读会话名。
    #[serde(default)]
    pub name: Option<String>,
    /// 归属项目；None 表示自由会话。
    #[serde(default)]
    pub project_id: Option<String>,
}

/// 创建项目请求。
#[derive(Clone, Debug, Deserialize)]
pub struct CreateProjectRequest {
    pub name: String,
    /// 项目默认工作目录；缺省使用 server workspace。
    #[serde(default)]
    pub root_path: Option<PathBuf>,
    /// 项目可选开启记忆；默认关闭。
    #[serde(default)]
    pub memory_enabled: bool,
}

/// 修改项目记忆开关。
#[derive(Clone, Debug, Deserialize)]
pub struct ProjectMemoryRequest {
    pub enabled: bool,
}

/// session 列表过滤；Bot 拥有的 Session 默认不混入 Sessions tab。
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ListSessionsQuery {
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub include_bot: Option<bool>,
}

/// 发消息请求。
#[derive(Clone, Debug, Deserialize)]
pub struct SendMessageRequest {
    pub text: String,
    #[serde(default)]
    pub client_msg_id: Option<String>,
    #[serde(default)]
    pub mode: EnqueueMode,
    /// 单 turn 模型覆盖；只影响这一条消息启动的 turn。
    #[serde(default)]
    pub model: Option<ModelRef>,
}

/// 设置会话级模型；只影响之后启动的 turn。
#[derive(Clone, Debug, Deserialize)]
pub struct SessionModelBody {
    pub provider: String,
    pub model: String,
}

/// 重命名请求体；空字符串表示清除名称。
#[derive(Clone, Debug, Deserialize)]
pub struct RenameSessionBody {
    pub name: String,
}

/// 取消请求体。
#[derive(Clone, Debug, Default, Deserialize)]
pub struct CancelBody {
    #[serde(default)]
    pub turn_id: Option<String>,
    #[serde(default)]
    pub reason: Option<CancelReason>,
}

/// 审批请求体。
#[derive(Clone, Debug, Deserialize)]
pub struct ApprovalBody {
    pub decision: ApprovalDecision,
    #[serde(default)]
    pub reason: Option<String>,
}

/// admin drain 请求。
#[derive(Clone, Debug, Default, Deserialize)]
pub struct AdminDrainBody {
    #[serde(default)]
    pub deadline_ms: Option<u64>,
}

/// Bot 发消息请求。
#[derive(Clone, Debug, Deserialize)]
pub struct BotMessageRequest {
    pub text: String,
    #[serde(default)]
    pub client_msg_id: Option<String>,
    /// 显式目标 session：走 Bot 快路径。
    #[serde(default)]
    pub session_id: Option<String>,
}

/// Bot 历史查询。
#[derive(Clone, Debug, Default, Deserialize)]
pub struct BotMessagesQuery {
    #[serde(default)]
    pub limit: Option<usize>,
}

/// SSE 查询参数。
#[derive(Clone, Debug, Default, Deserialize)]
pub struct EventsQuery {
    #[serde(default)]
    pub from_seq: Option<u64>,
}

/// 创建 session 的结果；gateway 只透传摘要。
#[derive(Clone, Debug, Serialize)]
pub struct CreateSessionResponse {
    #[serde(flatten)]
    pub session: SessionInfo,
}

async fn health() -> &'static str {
    "ok"
}

/// 当前启动配置摘要；设置页据此展示供应商，不包含任何密钥值。
async fn server_info(State(state): State<GatewayState>) -> Result<Json<ServerInfo>, ApiError> {
    state
        .current_server_info()
        .map(Json)
        .ok_or_else(|| ApiError::unavailable("服务器信息未配置"))
}

async fn ready(State(state): State<GatewayState>) -> Result<&'static str, ApiError> {
    if !state.supervisor.is_alive() {
        return Err(ApiError::unavailable("supervisor 未运行"));
    }
    let draining = state
        .supervisor
        .ask(IsDraining)
        .await
        .map_err(|error| ApiError::unavailable(format!("supervisor 不可用: {error}")))?;
    if draining {
        Err(ApiError::unavailable("服务正在排空，暂不接受新请求"))
    } else {
        Ok("ready")
    }
}

async fn create_session(
    State(state): State<GatewayState>,
    Json(request): Json<CreateSessionRequest>,
) -> Result<Json<CreateSessionResponse>, ApiError> {
    let agent_id = request
        .agent_id
        .filter(|id| !id.trim().is_empty())
        .map(AgentId::from_string)
        .unwrap_or_else(|| state.default_agent.id.clone());
    let agent = AgentRef::new(
        agent_id,
        request.agent_version.unwrap_or(state.default_agent.version),
    );
    let project = match request.project_id.filter(|id| !id.trim().is_empty()) {
        Some(project_id) => {
            let project_id = ProjectId::from_string(project_id);
            Some(
                state
                    .projects()?
                    .get_project(&project_id)
                    .await
                    .map_err(map_record)?
                    .ok_or_else(|| ApiError::bad_request("项目不存在", "刷新项目列表后重试"))?,
            )
        }
        None => None,
    };
    let cwd = request
        .cwd
        .or_else(|| project.as_ref().map(|project| project.root_path.clone()))
        .unwrap_or_else(|| state.default_cwd.clone());
    let cwd = tokio::fs::canonicalize(&cwd)
        .await
        .map_err(|_| ApiError::bad_request("工作目录不存在或不可访问", "传入一个已存在的目录"))?;
    if !tokio::fs::metadata(&cwd)
        .await
        .map(|metadata| metadata.is_dir())
        .unwrap_or(false)
    {
        return Err(ApiError::bad_request(
            "工作目录不是文件夹",
            "传入一个已存在的目录",
        ));
    }
    let mut spec = SessionSpec::new(agent, cwd);
    if let Some(key) = request.client_key.filter(|key| !key.trim().is_empty()) {
        spec = spec.with_client_key(key);
    }
    if let Some(name) = request
        .name
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
    {
        if name.chars().count() > MAX_SESSION_NAME_CHARS {
            return Err(ApiError::bad_request(
                format!("会话名过长（上限 {MAX_SESSION_NAME_CHARS} 字符）"),
                "缩短会话名后重试",
            ));
        }
        spec = spec.with_name(name);
    }
    if let Some(project) = project {
        spec = spec
            .with_project(project.id.clone())
            .with_owner(SessionOwner::Project {
                project_id: project.id,
            });
    }
    let reply = if let Some(node) = request.node.filter(|node| !node.trim().is_empty()) {
        state
            .supervisor
            .ask(EnsureSessionOnNode {
                spec,
                node: openbot_core::NodeId::from_string(node),
            })
            .await
            .map_err(|error| ApiError::unavailable(format!("supervisor 不可用: {error}")))?
    } else {
        state
            .supervisor
            .ask(EnsureSession { spec })
            .await
            .map_err(|error| ApiError::unavailable(format!("supervisor 不可用: {error}")))?
    };
    let session = reply.result.map_err(map_supervisor)?;
    Ok(Json(CreateSessionResponse { session }))
}

async fn list_sessions(
    State(state): State<GatewayState>,
    Query(query): Query<ListSessionsQuery>,
) -> Result<Json<Vec<SessionInfo>>, ApiError> {
    let mut sessions = state
        .supervisor
        .ask(ListSessions)
        .await
        .map_err(|error| ApiError::unavailable(format!("supervisor 不可用: {error}")))?;
    if let Some(project_id) = query.project_id.filter(|id| !id.trim().is_empty()) {
        let project_id = ProjectId::from_string(project_id);
        sessions.retain(|session| session.project_id.as_ref() == Some(&project_id));
    }
    if !query.include_bot.unwrap_or(false) {
        sessions.retain(|session| !matches!(session.owner, SessionOwner::Bot { .. }));
    }
    Ok(Json(sessions))
}

async fn get_session(
    State(state): State<GatewayState>,
    Path(session_id): Path<String>,
) -> Result<Json<SessionInfo>, ApiError> {
    let session_id = parse_session_id(&session_id)?;
    let info = state
        .supervisor
        .ask(GetSession {
            session_id: session_id.clone(),
        })
        .await
        .map_err(|error| ApiError::unavailable(format!("supervisor 不可用: {error}")))?
        .ok_or_else(|| ApiError::not_found(format!("会话 {session_id} 不存在")))?;
    Ok(Json(info))
}

async fn rename_session(
    State(state): State<GatewayState>,
    Path(session_id): Path<String>,
    Json(body): Json<RenameSessionBody>,
) -> Result<Json<SessionInfo>, ApiError> {
    let session_id = parse_session_id(&session_id)?;
    let name = body.name.trim().to_owned();
    if name.chars().count() > MAX_SESSION_NAME_CHARS {
        return Err(ApiError::bad_request(
            format!("会话名过长（上限 {MAX_SESSION_NAME_CHARS} 字符）"),
            "缩短会话名后重试",
        ));
    }
    let info = state
        .supervisor
        .ask(RenameSession {
            session_id,
            name: (!name.is_empty()).then_some(name),
        })
        .await
        .map_err(|error| ApiError::unavailable(format!("supervisor 不可用: {error}")))?;
    let info = info.result.map_err(map_supervisor)?;
    Ok(Json(info))
}

async fn send_message(
    State(state): State<GatewayState>,
    Path(session_id): Path<String>,
    Json(request): Json<SendMessageRequest>,
) -> Result<(StatusCode, Json<openbot_actors::session::Accepted>), ApiError> {
    let session_id = parse_session_id(&session_id)?;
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
    let actor = session_handle(&state, &session_id).await?;
    let client_msg_id = request
        .client_msg_id
        .filter(|id| !id.trim().is_empty())
        .map(ClientMsgId::from_string)
        .unwrap_or_else(ClientMsgId::generate);
    let turn = EnqueueTurn {
        input: vec![ContentPart::Text(text.to_owned())],
        client_msg_id,
        trace_id: TraceId::generate(),
        mode: request.mode,
        model: request.model,
    };
    let accepted = actor.enqueue(turn).await.map_err(map_enqueue_handle)?;
    Ok((StatusCode::ACCEPTED, Json(accepted)))
}

async fn set_session_model(
    State(state): State<GatewayState>,
    Path(session_id): Path<String>,
    Json(body): Json<SessionModelBody>,
) -> Result<Json<ModelRef>, ApiError> {
    let session_id = parse_session_id(&session_id)?;
    if body.provider.trim().is_empty() || body.model.trim().is_empty() {
        return Err(ApiError::bad_request(
            "provider 与 model 不能为空",
            "从模型列表重新选择",
        ));
    }
    let model = ModelRef::new(body.provider, body.model);
    if let Some(models) = &state.models
        && !models.has_model(&model)
    {
        return Err(ApiError::bad_request(
            "模型不在已启用的供应商中",
            "刷新模型列表后重新选择",
        ));
    }
    let reply = state
        .supervisor
        .ask(SetSessionModel { session_id, model })
        .await
        .map_err(|error| ApiError::unavailable(format!("supervisor 不可用: {error}")))?;
    reply.result.map(Json).map_err(map_supervisor)
}

async fn cancel(
    State(state): State<GatewayState>,
    Path(session_id): Path<String>,
    Json(body): Json<CancelBody>,
) -> Result<Json<openbot_actors::session::CancelAck>, ApiError> {
    let session_id = parse_session_id(&session_id)?;
    let actor = session_handle(&state, &session_id).await?;
    let turn_id = body
        .turn_id
        .filter(|id| !id.trim().is_empty())
        .map(TurnId::from_string);
    let ack = actor
        .cancel(turn_id, body.reason.or(Some(CancelReason::User)))
        .await
        .map_err(map_handle_unavailable)?;
    Ok(Json(ack))
}

async fn resolve_approval(
    State(state): State<GatewayState>,
    Path((session_id, approval_id)): Path<(String, String)>,
    Json(body): Json<ApprovalBody>,
) -> Result<Json<openbot_actors::session::ResolveAck>, ApiError> {
    let session_id = parse_session_id(&session_id)?;
    if approval_id.trim().is_empty() {
        return Err(ApiError::bad_request("审批 id 不能为空", "刷新会话后重试"));
    }
    let actor = session_handle(&state, &session_id).await?;
    let ack = actor
        .resolve_approval(
            openbot_core::ApprovalId::from_string(approval_id),
            body.decision,
            body.reason,
        )
        .await
        .map_err(map_resolve_handle)?;
    Ok(Json(ack))
}

async fn events(
    State(state): State<GatewayState>,
    Path(session_id): Path<String>,
    Query(query): Query<EventsQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let session_id = parse_session_id(&session_id)?;
    let _ = state
        .supervisor
        .ask(GetSession {
            session_id: session_id.clone(),
        })
        .await
        .map_err(|error| ApiError::unavailable(format!("supervisor 不可用: {error}")))?
        .ok_or_else(|| ApiError::not_found(format!("会话 {session_id} 不存在")))?;
    let from_header = headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok());
    let from_seq = from_header.or(query.from_seq).unwrap_or(0);
    let stream =
        sse::session_stream(state.log.clone(), state.bus.clone(), session_id, from_seq).await?;
    Ok(Sse::new(stream)
        .keep_alive(
            KeepAlive::new()
                .interval(std::time::Duration::from_secs(15))
                .text("keep-alive"),
        )
        .into_response())
}

async fn bot_message(
    State(state): State<GatewayState>,
    Path(conversation): Path<String>,
    Json(request): Json<BotMessageRequest>,
) -> Result<(StatusCode, Json<openbot_actors::bot::BotAccepted>), ApiError> {
    let conversation = parse_conversation(&conversation)?;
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
    let actor = bot_handle(&state, &conversation).await?;
    let mut ingest = Ingest::text(text.to_owned());
    if let Some(id) = request.client_msg_id.filter(|id| !id.trim().is_empty()) {
        ingest = ingest.with_client_msg_id(ClientMsgId::from_string(id));
    }
    if let Some(session_id) = request.session_id.filter(|id| !id.trim().is_empty()) {
        ingest = ingest.with_target_session(SessionId::from_string(session_id));
    }
    let reply = actor
        .ask(ingest)
        .await
        .map_err(|error| ApiError::unavailable(format!("bot actor 不可用: {error}")))?;
    let accepted = reply.result.map_err(map_bot_rejected)?;
    Ok((StatusCode::ACCEPTED, Json(accepted)))
}

async fn bot_messages(
    State(state): State<GatewayState>,
    Path(conversation): Path<String>,
    Query(query): Query<BotMessagesQuery>,
) -> Result<Json<Vec<ConversationMessage>>, ApiError> {
    let conversation = parse_conversation(&conversation)?;
    let bot = state.bot()?;
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let messages = bot
        .conversations
        .recent(&conversation, limit)
        .await
        .map_err(|error| ApiError::internal(format!("读取 Bot 消息失败: {error}")))?;
    Ok(Json(messages))
}

async fn bot_events(
    State(state): State<GatewayState>,
    Path(conversation): Path<String>,
) -> Result<Response, ApiError> {
    let conversation = parse_conversation(&conversation)?;
    let bot = state.bot()?;
    let stream = sse::bot_stream(bot.bus.clone(), conversation);
    Ok(Sse::new(stream)
        .keep_alive(
            KeepAlive::new()
                .interval(std::time::Duration::from_secs(15))
                .text("keep-alive"),
        )
        .into_response())
}

async fn bot_handle(
    state: &GatewayState,
    conversation: &ConversationId,
) -> Result<kameo::actor::ActorRef<openbot_actors::bot::BotActor>, ApiError> {
    let bot = state.bot()?;
    let reply = state
        .supervisor
        .ask(EnsureBot {
            bot_id: bot.default_bot_id.clone(),
            conversation: conversation.clone(),
        })
        .await
        .map_err(|error| ApiError::unavailable(format!("bot router 不可用: {error}")))?;
    reply.result.map_err(|error| match error {
        SupervisorError::BotNotRegistered(bot) => ApiError::not_found(format!("Bot {bot} 未注册")),
        SupervisorError::Draining => ApiError::unavailable("服务正在排空，暂不接受 Bot 消息"),
        other => ApiError::internal(other.to_string()),
    })
}

fn parse_conversation(raw: &str) -> Result<ConversationId, ApiError> {
    let safe = !raw.is_empty()
        && raw
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-');
    if !safe {
        return Err(ApiError::bad_request(
            "conversation id 只能包含字母、数字、_、-",
            "使用稳定的 ASCII conversation id",
        ));
    }
    Ok(ConversationId::from_string(raw))
}

fn map_bot_rejected(error: BotRejected) -> ApiError {
    match error {
        BotRejected::EmptyInput => ApiError::bad_request("消息不能为空", "输入内容后重试"),
        BotRejected::QueueFull { limit } => ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "bot_queue_full",
            format!("Bot 队列已满（上限 {limit}）"),
            true,
            "等待当前消息路由完成后再发送",
        ),
        BotRejected::NotRunning => ApiError::unavailable("Bot actor 未运行"),
    }
}

async fn admin_drain(
    State(state): State<GatewayState>,
    headers: HeaderMap,
    Json(body): Json<AdminDrainBody>,
) -> Result<Json<DrainAck>, ApiError> {
    authorize_admin(&state, &headers)?;
    let ack = state
        .supervisor
        .ask(Drain {
            deadline_ms: body.deadline_ms.unwrap_or(5_000),
        })
        .await
        .map_err(|error| ApiError::unavailable(format!("supervisor 不可用: {error}")))?;
    Ok(Json(ack))
}

async fn admin_status(
    State(state): State<GatewayState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    authorize_admin(&state, &headers)?;
    let draining = state
        .supervisor
        .ask(IsDraining)
        .await
        .map_err(|error| ApiError::unavailable(format!("supervisor 不可用: {error}")))?;
    Ok(Json(serde_json::json!({
        "draining": draining,
        "version": env!("CARGO_PKG_VERSION"),
    })))
}

fn authorize_admin(state: &GatewayState, headers: &HeaderMap) -> Result<(), ApiError> {
    let Some(token) = &state.admin_token else {
        return Ok(());
    };
    let expected = format!("Bearer {token}");
    let supplied = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    if bool::from(supplied.as_bytes().ct_eq(expected.as_bytes())) {
        Ok(())
    } else {
        Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "admin token 缺失或无效",
            false,
            "设置 Authorization: Bearer <OPENBOT_ADMIN_TOKEN>",
        ))
    }
}

async fn session_handle(
    state: &GatewayState,
    session_id: &SessionId,
) -> Result<SessionHandle, ApiError> {
    state
        .supervisor
        .ask(GetSessionHandle {
            session_id: session_id.clone(),
        })
        .await
        .map_err(|error| ApiError::unavailable(format!("supervisor 不可用: {error}")))?
        .ok_or_else(|| ApiError::not_found(format!("会话 {session_id} 不存在或已归档")))
}

fn parse_session_id(raw: &str) -> Result<SessionId, ApiError> {
    if raw.trim().is_empty() {
        return Err(ApiError::bad_request(
            "session id 不能为空",
            "从会话列表重新选择",
        ));
    }
    Ok(SessionId::from_string(raw))
}

fn map_handle_unavailable(error: SessionHandleError) -> ApiError {
    ApiError::unavailable(error.to_string())
}

fn map_enqueue_handle(error: SessionHandleError) -> ApiError {
    match error {
        SessionHandleError::EnqueueRejected(error) => map_enqueue(error),
        other => map_handle_unavailable(other),
    }
}

fn map_resolve_handle(error: SessionHandleError) -> ApiError {
    match error {
        SessionHandleError::Command(error) => map_session_error(error),
        other => map_handle_unavailable(other),
    }
}

fn map_enqueue(error: EnqueueRejected) -> ApiError {
    match error {
        EnqueueRejected::QueueFull { limit } => ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "queue_full",
            format!("会话队列已满（上限 {limit}）"),
            true,
            "等待当前 turn 完成，或取消后再发送",
        ),
        EnqueueRejected::NotAccepting { status } => ApiError::conflict(
            "session_not_accepting",
            format!("会话当前状态不接收输入: {status:?}"),
            "新建会话或刷新会话状态后重试",
        ),
        EnqueueRejected::EmptyInput => ApiError::bad_request("消息不能为空", "输入内容后重试"),
        EnqueueRejected::ModelUnavailable(model) => {
            ApiError::bad_request(format!("模型 {model} 不可用"), "刷新模型列表后重新选择")
        }
        EnqueueRejected::WriterClosed => ApiError::unavailable("会话存储已停止，无法写入新消息"),
    }
}

fn map_session_error(error: SessionCommandError) -> ApiError {
    match error {
        SessionCommandError::NotActive => ApiError::conflict(
            "session_not_active",
            "会话没有活动 turn",
            "刷新会话状态后重试",
        ),
        SessionCommandError::UnknownTurn => ApiError::conflict(
            "unknown_turn",
            "审批对应的 turn 已结束",
            "刷新会话，忽略已过期的审批",
        ),
        SessionCommandError::Internal(message) => ApiError::internal(message),
    }
}

fn map_record(error: openbot_store::RecordError) -> ApiError {
    match error {
        openbot_store::RecordError::Invalid(message) => {
            ApiError::bad_request(message, "修正输入后重试")
        }
        openbot_store::RecordError::UnsafeSessionId(id) => {
            ApiError::bad_request(format!("非法 session id: {id}"), "从会话列表重新选择")
        }
        openbot_store::RecordError::Io(message) | openbot_store::RecordError::Db(message) => {
            ApiError::internal(message)
        }
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

fn map_supervisor(error: SupervisorError) -> ApiError {
    match error {
        SupervisorError::Agent(openbot_actors::agent::AgentError::NotFound(reference)) => {
            ApiError::not_found(format!("Agent {reference} 未注册"))
        }
        SupervisorError::Agent(openbot_actors::agent::AgentError::InvalidSpec(message)) => {
            ApiError::bad_request(format!("Agent 定义无效: {message}"), "修正后重新注册")
        }
        SupervisorError::Agent(openbot_actors::agent::AgentError::VersionConflict(reference)) => {
            ApiError::conflict(
                "agent_version_conflict",
                format!("Agent {reference} 已存在且内容不同"),
                "提升版本号后重新注册",
            )
        }
        SupervisorError::Agent(openbot_actors::agent::AgentError::ProviderUnavailable(
            provider,
        )) => ApiError::unavailable(format!("模型 provider {provider} 未配置")),
        SupervisorError::Bot(message) => {
            ApiError::bad_request(format!("Bot 定义无效: {message}"), "修正后重新注册")
        }
        SupervisorError::BotNotRegistered(bot) => ApiError::not_found(format!("Bot {bot} 未注册")),
        SupervisorError::Draining => ApiError::unavailable("服务正在排空，暂不接受新会话"),
        SupervisorError::SessionNotFound(session) => {
            ApiError::not_found(format!("会话 {session} 不存在"))
        }
        SupervisorError::Record(message) | SupervisorError::Log(message) => {
            ApiError::internal(message)
        }
        SupervisorError::NodeNotConfigured(node) => ApiError::bad_request(
            format!("节点 {node} 未注册"),
            "检查 OPENBOT_REMOTE_NODES / RegisterNode 配置后重试",
        ),
        SupervisorError::Node(message) => ApiError::unavailable(message),
        SupervisorError::Internal(message) => ApiError::internal(message),
    }
}

/// 查询 session 状态（UI 刷新用）。
pub async fn session_snapshot(
    state: &GatewayState,
    session_id: &SessionId,
) -> Result<openbot_actors::session::SessionSnapshot, ApiError> {
    session_handle(state, session_id)
        .await?
        .query()
        .await
        .map_err(map_handle_unavailable)
}

#[cfg(test)]
#[path = "routes_test.rs"]
mod tests;
