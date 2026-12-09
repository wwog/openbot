//! Agent 版本目录与 provider 解析。
//! 旧版本永久可解析；同版本不同 content_hash 必须拒绝。
//! 不持有 session；ResolvedAgent 是不可变快照。

use std::collections::HashMap;
use std::sync::Arc;

use openbot_core::{AgentRef, AgentSpec, CodeModePolicy, ModelRef};
use openbot_model::ModelProvider;
use openbot_skills::SkillIndex;
use openbot_tools::ToolRegistry;

use super::mcp::McpConfig;

/// provider 解析错误。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AgentError {
    #[error("invalid agent spec: {0}")]
    InvalidSpec(String),
    #[error("agent version {0} already exists with a different content hash")]
    VersionConflict(AgentRef),
    #[error("agent {0} is not registered")]
    NotFound(AgentRef),
    #[error("provider {0} is not configured")]
    ProviderUnavailable(String),
}

/// 按 `ModelRef` 返回具体 provider。
pub trait ProviderResolver: Send + Sync {
    fn resolve(&self, model: &ModelRef) -> Result<Arc<dyn ModelProvider>, AgentError>;

    /// 当前默认模型；会话模型失效时回退到它。
    /// 默认实现返回 None，静态 resolver（测试）不需要额外语义。
    fn default_model(&self) -> Option<ModelRef> {
        None
    }
}

/// 静态 provider 表；组合根在启动时一次性注册。
#[derive(Default)]
pub struct StaticProviderResolver {
    providers: HashMap<(String, String), Arc<dyn ModelProvider>>,
}

impl StaticProviderResolver {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 注册 `(provider_id, model)`；重复注册直接覆盖，方便测试重建。
    pub fn register(
        &mut self,
        provider_id: impl Into<String>,
        model: impl Into<String>,
        provider: Arc<dyn ModelProvider>,
    ) {
        self.providers
            .insert((provider_id.into(), model.into()), provider);
    }
}

impl ProviderResolver for StaticProviderResolver {
    fn resolve(&self, model: &ModelRef) -> Result<Arc<dyn ModelProvider>, AgentError> {
        self.providers
            .get(&(model.provider.clone(), model.model.clone()))
            .cloned()
            .ok_or_else(|| {
                AgentError::ProviderUnavailable(format!("{}/{}", model.provider, model.model))
            })
    }
}

/// turn 级 provider 解析：请求模型失效时回退当前默认模型。
/// Bot actor 不缓存 provider，设置页保存的密钥/模型下一条消息即可生效。
pub fn resolve_turn_provider(
    providers: &dyn ProviderResolver,
    requested: &ModelRef,
) -> Result<Arc<dyn ModelProvider>, AgentError> {
    match providers.resolve(requested) {
        Ok(provider) => Ok(provider),
        Err(original) => match providers.default_model() {
            Some(fallback) => providers.resolve(&fallback).map_err(|_| original),
            None => Err(original),
        },
    }
}

/// 不可变能力快照；session 激活时拿一次，之后直接调用。
#[derive(Clone)]
pub struct ResolvedAgent {
    pub spec: Arc<AgentSpec>,
    pub provider: Arc<dyn ModelProvider>,
    pub tools: Arc<ToolRegistry>,
    /// AgentSpec.mcp 的不可变快照；连接由组合根建立。
    pub mcp: Arc<McpConfig>,
    /// AgentSpec.skills 的解析结果；只含元数据，正文按需加载。
    pub skills: Arc<SkillIndex>,
    /// AgentSpec.code_mode 的不可变策略快照。
    pub code_mode: Arc<CodeModePolicy>,
    pub resolved_at_ms: u64,
}

impl std::fmt::Debug for ResolvedAgent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResolvedAgent")
            .field("agent", &self.spec.agent_ref())
            .field("model", &self.spec.model)
            .field("tools", &self.spec.tools)
            .field("mcp_servers", &self.mcp.server_names())
            .field("skills", &self.skills.names())
            .finish()
    }
}

impl ResolvedAgent {
    #[must_use]
    pub fn agent_ref(&self) -> AgentRef {
        self.spec.agent_ref()
    }
}

/// 版本化 Agent 目录；由 Supervisor 独占。
#[derive(Default)]
pub struct AgentCatalog {
    specs: HashMap<AgentRef, Arc<AgentSpec>>,
}

impl AgentCatalog {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 注册；同版本同 hash 幂等，同版本不同 hash 返回冲突。
    pub fn register(&mut self, spec: AgentSpec) -> Result<AgentRef, AgentError> {
        spec.validate()
            .map_err(|error| AgentError::InvalidSpec(error.to_string()))?;
        let reference = spec.agent_ref();
        if let Some(existing) = self.specs.get(&reference) {
            if existing.content_hash == spec.content_hash {
                return Ok(reference);
            }
            return Err(AgentError::VersionConflict(reference));
        }
        self.specs.insert(reference.clone(), Arc::new(spec));
        Ok(reference)
    }

    #[must_use]
    pub fn get(&self, reference: &AgentRef) -> Option<Arc<AgentSpec>> {
        self.specs.get(reference).cloned()
    }

    #[must_use]
    pub fn latest(&self, id: &openbot_core::AgentId) -> Option<Arc<AgentSpec>> {
        self.specs
            .iter()
            .filter(|(reference, _)| &reference.id == id)
            .max_by_key(|(reference, _)| reference.version)
            .map(|(_, spec)| spec.clone())
    }

    /// 解析为可运行快照；provider 或工具缺失都显式失败。
    pub fn resolve(
        &self,
        reference: &AgentRef,
        providers: &dyn ProviderResolver,
        tools: Arc<ToolRegistry>,
        now_ms: u64,
    ) -> Result<Arc<ResolvedAgent>, AgentError> {
        let spec = self
            .get(reference)
            .ok_or_else(|| AgentError::NotFound(reference.clone()))?;
        let provider = providers.resolve(&spec.model)?;
        let mcp = Arc::new(McpConfig::new(spec.mcp.clone()));
        let skills =
            Arc::new(SkillIndex::load_roots(&spec.skills.roots).with_allowlist(&spec.skills.allow));
        let code_mode = Arc::new(spec.code_mode.clone());
        Ok(Arc::new(ResolvedAgent {
            spec,
            provider,
            tools,
            mcp,
            skills,
            code_mode,
            resolved_at_ms: now_ms,
        }))
    }
}

#[cfg(test)]
#[path = "catalog_test.rs"]
mod tests;
