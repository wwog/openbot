//! Bot Profile HTTP 处理器：创建/列表/查询/发现卡/删除/记忆读取/自有 Session。
//! 只做参数校验和错误映射；持久化走 BotRegistry/MemoryStore，不创建 BotActor。
//! BotThread/调度/停止在 routes/bot_threads.rs。

use std::path::PathBuf;

use openbot_actors::supervisor::{ListSessions, SessionInfo};
use openbot_core::{
    AgentId, AgentRef, BotId, BotLevel, BotProfile, BotScope, BotVisibility, DiscoveryCard,
    SessionOwner, SessionTemplate,
};
use openbot_memory::{MemoryFact, MemoryScope};
use openbot_store::{BotListFilter, BotRegistryError};
use serde::Deserialize;

use super::*;

/// 创建 Bot Profile；v1 只创建 version 1。
#[derive(Clone, Debug, Deserialize)]
pub struct CreateBotRequest {
    pub name: String,
    pub soul: String,
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub level: Option<u32>,
    #[serde(default)]
    pub visibility: Option<BotVisibility>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub agent_version: Option<u32>,
    #[serde(default)]
    pub workspace: Option<PathBuf>,
    #[serde(default)]
    pub plugins: Vec<String>,
}

/// 列表过滤；不含 level 语义的 viewer 计算，由调用方传范围。
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ListBotsQuery {
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub visibility: Option<String>,
    #[serde(default)]
    pub min_level: Option<u32>,
    #[serde(default)]
    pub max_level: Option<u32>,
    #[serde(default)]
    pub all_versions: Option<bool>,
    #[serde(default)]
    pub limit: Option<usize>,
}

/// Bot 记忆查询；query 为空时按新近列出。
#[derive(Clone, Debug, Default, Deserialize)]
pub struct BotMemoryQuery {
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

pub(super) async fn create_bot(
    State(state): State<GatewayState>,
    Json(request): Json<CreateBotRequest>,
) -> Result<(StatusCode, Json<openbot_core::BotRecord>), ApiError> {
    let registry = state.bot_registry()?;
    let name = request.name.trim();
    if name.is_empty() || name.chars().count() > 120 {
        return Err(ApiError::bad_request(
            "Bot 名称必须为 1–120 字符",
            "输入合法名称后重试",
        ));
    }
    if request.soul.trim().is_empty() {
        return Err(ApiError::bad_request(
            "Bot soul 不能为空",
            "补充 soul 后重试",
        ));
    }
    let description = request.description.trim();
    if description.is_empty() || description.chars().count() > DiscoveryCard::MAX_DESCRIPTION_CHARS
    {
        return Err(ApiError::bad_request(
            format!(
                "发现卡描述必须为 1–{} 字符",
                DiscoveryCard::MAX_DESCRIPTION_CHARS
            ),
            "缩短描述后重试",
        ));
    }
    if request.visibility.is_some() && request.scope.is_none() {
        return Err(ApiError::bad_request(
            "设置 visibility 时必须同时指定 scope",
            "补齐 scope 后重试",
        ));
    }

    let scope = match request.scope.as_deref() {
        Some(value) => BotScope::new(value).map_err(|error| {
            ApiError::bad_request(format!("Bot scope 无效: {error}"), "使用 [A-Za-z0-9_-]")
        })?,
        None => BotScope::default_scope(),
    };
    let visibility = request.visibility.unwrap_or_else(|| {
        if scope.as_str() == BotScope::DEFAULT {
            BotVisibility::Public
        } else {
            BotVisibility::Scope
        }
    });
    let level = BotLevel::new(request.level.unwrap_or(0));
    let agent = AgentRef::new(
        request
            .agent_id
            .as_deref()
            .map(AgentId::from_string)
            .unwrap_or_else(|| state.default_agent.id.clone()),
        request.agent_version.unwrap_or(state.default_agent.version),
    );
    let workspace = request
        .workspace
        .unwrap_or_else(|| state.default_cwd.clone());
    let mut session_template = SessionTemplate::new(workspace);
    session_template.plugins = request.plugins;
    let discovery = DiscoveryCard {
        description: description.to_owned(),
        tags: request.tags,
    };
    let profile = BotProfile::new(
        BotId::generate(),
        1,
        name,
        request.soul,
        discovery,
        level,
        visibility,
        scope,
        agent,
        session_template,
    );
    let record = registry.register(profile).await.map_err(map_bot_registry)?;
    Ok((StatusCode::CREATED, Json(record)))
}

pub(super) async fn list_bots(
    State(state): State<GatewayState>,
    Query(query): Query<ListBotsQuery>,
) -> Result<Json<Vec<openbot_core::BotRecord>>, ApiError> {
    let registry = state.bot_registry()?;
    let scope = match query.scope.as_deref() {
        Some(value) => Some(BotScope::new(value).map_err(|error| {
            ApiError::bad_request(format!("Bot scope 无效: {error}"), "使用 [A-Za-z0-9_-]")
        })?),
        None => None,
    };
    let visibilities = match query.visibility.as_deref() {
        Some(value) => vec![parse_visibility(value)?],
        None => Vec::new(),
    };
    let filter = BotListFilter {
        scope,
        visibilities,
        min_level: query.min_level.map(BotLevel::new),
        max_level: query.max_level.map(BotLevel::new),
        include_all_versions: query.all_versions.unwrap_or(false),
        limit: Some(query.limit.unwrap_or(100).clamp(1, 200)),
    };
    let records = registry.list(&filter).await.map_err(map_bot_registry)?;
    Ok(Json(records))
}

pub(super) async fn get_bot(
    State(state): State<GatewayState>,
    Path(bot_id): Path<String>,
) -> Result<Json<openbot_core::BotRecord>, ApiError> {
    let registry = state.bot_registry()?;
    let bot_id = BotId::from_string(bot_id);
    let record = registry
        .get(&bot_id)
        .await
        .map_err(map_bot_registry)?
        .ok_or_else(|| ApiError::not_found(format!("Bot {bot_id} 不存在")))?;
    Ok(Json(record))
}

pub(super) async fn get_bot_card(
    State(state): State<GatewayState>,
    Path(bot_id): Path<String>,
) -> Result<Json<openbot_core::BotCard>, ApiError> {
    let registry = state.bot_registry()?;
    let bot_id = BotId::from_string(bot_id);
    let record = registry
        .get(&bot_id)
        .await
        .map_err(map_bot_registry)?
        .ok_or_else(|| ApiError::not_found(format!("Bot {bot_id} 不存在")))?;
    Ok(Json(record.profile.card()))
}

pub(super) async fn delete_bot(
    State(state): State<GatewayState>,
    Path(bot_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let registry = state.bot_registry()?;
    let bot_id = BotId::from_string(bot_id);
    let deleted = registry.delete(&bot_id).await.map_err(map_bot_registry)?;
    if deleted {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found(format!("Bot {bot_id} 不存在")))
    }
}

pub(super) async fn bot_memory(
    State(state): State<GatewayState>,
    Path(bot_id): Path<String>,
    Query(query): Query<BotMemoryQuery>,
) -> Result<Json<Vec<MemoryFact>>, ApiError> {
    let registry = state.bot_registry()?;
    let bot_id = BotId::from_string(bot_id);
    registry
        .get(&bot_id)
        .await
        .map_err(map_bot_registry)?
        .ok_or_else(|| ApiError::not_found(format!("Bot {bot_id} 不存在")))?;
    let memory = state.bot_memory()?;
    let scope = MemoryScope::Bot { bot: bot_id };
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let facts: Vec<MemoryFact> = match query.query.as_deref().map(str::trim) {
        Some(query) if !query.is_empty() => memory.recall(&scope, query, limit).await,
        _ => memory.list(&scope, limit).await,
    }
    .map_err(|error| ApiError::internal(format!("读取 Bot 记忆失败: {error}")))?;
    Ok(Json(facts))
}

/// 该 Bot 拥有的 Session 活动；不混入 Sessions tab。
pub(super) async fn bot_sessions(
    State(state): State<GatewayState>,
    Path(bot_id): Path<String>,
) -> Result<Json<Vec<SessionInfo>>, ApiError> {
    let registry = state.bot_registry()?;
    let bot_id = BotId::from_string(bot_id);
    registry
        .get(&bot_id)
        .await
        .map_err(map_bot_registry)?
        .ok_or_else(|| ApiError::not_found(format!("Bot {bot_id} 不存在")))?;
    let sessions = state
        .supervisor
        .ask(ListSessions)
        .await
        .map_err(|error| ApiError::unavailable(format!("supervisor 不可用: {error}")))?;
    Ok(Json(
        sessions
            .into_iter()
            .filter(|session| {
                matches!(
                    &session.owner,
                    SessionOwner::Bot { bot_id: owner } if owner == &bot_id
                )
            })
            .collect(),
    ))
}

fn parse_visibility(value: &str) -> Result<BotVisibility, ApiError> {
    match value {
        "public" => Ok(BotVisibility::Public),
        "scope" => Ok(BotVisibility::Scope),
        "private" => Ok(BotVisibility::Private),
        other => Err(ApiError::bad_request(
            format!("未知 visibility: {other}"),
            "使用 public/scope/private",
        )),
    }
}

pub(super) fn map_bot_registry(error: BotRegistryError) -> ApiError {
    match error {
        BotRegistryError::Invalid(error) => {
            ApiError::bad_request(format!("Bot 定义无效: {error}"), "修正后重试")
        }
        BotRegistryError::VersionConflict { id, version } => ApiError::conflict(
            "bot_version_conflict",
            format!("Bot {id} 版本 {version} 已存在且内容不同"),
            "使用新版本号或保持原内容",
        ),
        BotRegistryError::Store(error) => ApiError::internal(format!("Bot 目录不可用: {error}")),
    }
}
