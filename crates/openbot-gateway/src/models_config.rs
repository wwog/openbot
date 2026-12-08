//! 模型配置持久化与运行时注册表：`models.json` 是唯一来源。
//! 负责供应商/模型能力、默认模型、密钥明文存储（0600）、1s mtime 热更新；
//! 不负责 agent/session 生命周期，也不把密钥写进事件或日志。
//!
//! 写入顺序固定：先构建新 provider 快照并校验，再临时文件 + rename，
//! 最后原子换快照；任一步失败都保留旧快照，避免半套配置生效。

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime};

use async_trait::async_trait;
use openbot_core::ModelRef;
use openbot_model::{
    ErrorPhase, HostedToolMask, ModelCapabilities, ModelConfig, ModelError, ModelErrorKind,
    ModelEventStream, ModelProtocol, ModelProvider, ModelRequest, PromptCacheSupport,
    ReasoningSupport, StructuredOutputSupport, ToolChoiceModes,
};
use openbot_model_grok::GrokModel;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::error::ApiError;

const CONTEXT_WINDOW: u32 = 128_000;
const MAX_OUTPUT_TOKENS: u32 = 8_192;
const IDLE_TIMEOUT: Duration = Duration::from_secs(60);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const RELOAD_INTERVAL: Duration = Duration::from_secs(1);

/// 没有可用模型时 agent 仍需要非空 ModelRef；解析为固定占位 provider。
pub const PLACEHOLDER_PROVIDER: &str = "unconfigured";
pub const PLACEHOLDER_MODEL: &str = "unconfigured";

#[must_use]
pub fn placeholder_model() -> ModelRef {
    ModelRef::new(PLACEHOLDER_PROVIDER, PLACEHOLDER_MODEL)
}

/// 单个模型的持久化能力；字段名与前端一致（camelCase）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderModel {
    pub id: String,
    #[serde(default = "default_context_window")]
    pub context_window: u32,
    #[serde(default = "default_max_output_tokens")]
    pub max_output_tokens: u32,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_context_window() -> u32 {
    CONTEXT_WINDOW
}

fn default_max_output_tokens() -> u32 {
    MAX_OUTPUT_TOKENS
}

fn default_true() -> bool {
    true
}

fn default_api() -> String {
    "chat".to_owned()
}

impl ProviderModel {
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            context_window: CONTEXT_WINDOW,
            max_output_tokens: MAX_OUTPUT_TOKENS,
            enabled: true,
        }
    }
}

/// 持久化供应商记录；包含密钥，绝不直接序列化为日志。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderRecord {
    pub id: String,
    pub name: String,
    #[serde(default = "default_api")]
    pub api: String,
    pub base_url: String,
    /// 明文密钥；空字符串表示未配置，服务仍可启动但采样会返回可读错误。
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub models: Vec<ProviderModel>,
}

/// HTTP 视图；密钥按 1:1 设置页语义回传，不额外派生 `configured` 字段。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderView {
    pub id: String,
    pub name: String,
    pub api: String,
    pub base_url: String,
    pub api_key: String,
    pub enabled: bool,
    pub models: Vec<ProviderModel>,
}

impl ProviderRecord {
    fn view(&self) -> ProviderView {
        ProviderView {
            id: self.id.clone(),
            name: self.name.clone(),
            api: self.api.clone(),
            base_url: self.base_url.clone(),
            api_key: self.api_key.clone(),
            enabled: self.enabled,
            models: self.models.clone(),
        }
    }
}

/// 默认/快速模型。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDefaults {
    #[serde(default)]
    pub default_model: Option<ModelRef>,
    #[serde(default)]
    pub fast_model: Option<ModelRef>,
}

/// `models.json` 文档。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelsFile {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub providers: Vec<ProviderRecord>,
    #[serde(default)]
    pub defaults: ModelDefaults,
}

fn default_version() -> u32 {
    1
}

impl ModelsFile {
    /// 首次启动写入的骨架；无密钥也能启动，设置页负责后续填充。
    #[must_use]
    pub fn skeleton() -> Self {
        Self {
            version: 1,
            providers: vec![ProviderRecord {
                id: "deepseek".to_owned(),
                name: "DeepSeek".to_owned(),
                api: "chat".to_owned(),
                base_url: "https://api.deepseek.com".to_owned(),
                api_key: String::new(),
                enabled: true,
                models: vec![ProviderModel::new("deepseek-chat")],
            }],
            defaults: ModelDefaults {
                default_model: Some(ModelRef::new("deepseek", "deepseek-chat")),
                fast_model: None,
            },
        }
    }

    /// 默认模型；引用失效时回落到第一个启用模型。
    #[must_use]
    pub fn effective_default(&self) -> Option<ModelRef> {
        if let Some(reference) = &self.defaults.default_model
            && self.is_enabled_model(reference)
        {
            return Some(reference.clone());
        }
        self.providers
            .iter()
            .filter(|provider| provider.enabled)
            .find_map(|provider| {
                provider
                    .models
                    .iter()
                    .find(|model| model.enabled)
                    .map(|model| ModelRef::new(provider.id.clone(), model.id.clone()))
            })
    }

    fn is_enabled_model(&self, reference: &ModelRef) -> bool {
        self.providers.iter().any(|provider| {
            provider.enabled
                && provider.id == reference.provider
                && provider
                    .models
                    .iter()
                    .any(|model| model.enabled && model.id == reference.model)
        })
    }
}

/// 更新供应商的请求；`apiKey` 缺省表示沿用旧值，显式空串表示清空。
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderDraft {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    #[serde(default = "default_api")]
    pub api: String,
    pub base_url: String,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub models: Vec<ProviderModel>,
}

/// 已编译的 provider 快照；`(provider, model)` 精确匹配。
struct Snapshot {
    file: ModelsFile,
    providers: HashMap<(String, String), Arc<dyn ModelProvider>>,
}

impl Snapshot {
    fn build(file: ModelsFile) -> Result<Self, String> {
        validate_file(&file)?;
        let mut providers: HashMap<(String, String), Arc<dyn ModelProvider>> = HashMap::new();
        for provider in file.providers.iter().filter(|provider| provider.enabled) {
            for model in provider.models.iter().filter(|model| model.enabled) {
                let compiled = build_provider(provider, model)?;
                providers.insert((provider.id.clone(), model.id.clone()), compiled);
            }
        }
        Ok(Self { file, providers })
    }
}

struct ReloadState {
    last_check: Instant,
    mtime: Option<SystemTime>,
}

/// 文件型模型注册表；克隆/共享由 `Arc` 承担。
pub struct ModelRegistry {
    path: PathBuf,
    snapshot: RwLock<Arc<Snapshot>>,
    reload: Mutex<ReloadState>,
    write: Mutex<()>,
}

impl ModelRegistry {
    /// 读取 `path`；文件不存在时写入骨架并返回。
    pub fn load(path: impl Into<PathBuf>) -> io::Result<Self> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = match fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str::<ModelsFile>(&raw)
                .map_err(|error| io::Error::other(format!("models.json: {error}")))?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let skeleton = ModelsFile::skeleton();
                write_file(&path, &skeleton).map_err(io::Error::other)?;
                skeleton
            }
            Err(error) => return Err(error),
        };
        let snapshot = Snapshot::build(file).map_err(io::Error::other)?;
        let mtime = path_metadata_mtime(&path);
        Ok(Self {
            path,
            snapshot: RwLock::new(Arc::new(snapshot)),
            reload: Mutex::new(ReloadState {
                last_check: Instant::now(),
                mtime,
            }),
            write: Mutex::new(()),
        })
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn current(&self) -> Arc<Snapshot> {
        self.maybe_reload();
        self.snapshot
            .read()
            .map(|snapshot| snapshot.clone())
            .unwrap_or_else(|poisoned| poisoned.into_inner().clone())
    }

    /// 每秒最多检查一次 mtime；外部编辑损坏时保留旧快照。
    fn maybe_reload(&self) {
        let now = Instant::now();
        {
            let mut state = self
                .reload
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if now.duration_since(state.last_check) < RELOAD_INTERVAL {
                return;
            }
            state.last_check = now;
            let mtime = path_metadata_mtime(&self.path);
            if mtime == state.mtime {
                return;
            }
            state.mtime = mtime;
        }
        let file = match fs::read_to_string(&self.path)
            .map_err(|error| error.to_string())
            .and_then(|raw| {
                serde_json::from_str::<ModelsFile>(&raw).map_err(|error| error.to_string())
            })
            .and_then(Snapshot::build)
        {
            Ok(snapshot) => snapshot,
            Err(error) => {
                tracing::warn!(%error, path = %self.path.display(), "models.json reload failed; keeping previous snapshot");
                return;
            }
        };
        *self
            .snapshot
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Arc::new(file);
    }

    /// 文件快照；设置页读取用。
    pub fn file(&self) -> ModelsFile {
        self.current().file.clone()
    }

    pub fn providers(&self) -> Vec<ProviderView> {
        self.current()
            .file
            .providers
            .iter()
            .map(ProviderRecord::view)
            .collect()
    }

    pub fn defaults(&self) -> ModelDefaults {
        self.current().file.defaults.clone()
    }

    /// 启用供应商下的启用模型，供默认/快速模型下拉使用。
    pub fn catalog(&self) -> Vec<ModelRef> {
        self.current()
            .file
            .providers
            .iter()
            .filter(|provider| provider.enabled)
            .flat_map(|provider| {
                provider
                    .models
                    .iter()
                    .filter(|model| model.enabled)
                    .map(|model| ModelRef::new(provider.id.clone(), model.id.clone()))
            })
            .collect()
    }

    /// 有效默认模型（含失效回退）。
    #[must_use]
    pub fn effective_default(&self) -> Option<ModelRef> {
        self.current().file.effective_default()
    }

    /// 是否为当前已启用且可解析的模型；无密钥仍算可用（采样时给出错误）。
    #[must_use]
    pub fn has_model(&self, model: &ModelRef) -> bool {
        let snapshot = self.current();
        snapshot
            .providers
            .contains_key(&(model.provider.clone(), model.model.clone()))
            || (model.provider == PLACEHOLDER_PROVIDER && model.model == PLACEHOLDER_MODEL)
    }

    pub fn upsert(&self, draft: ProviderDraft) -> Result<ProviderView, String> {
        let _write = self.write.lock().map_err(|_| "模型配置不可用".to_owned())?;
        let mut file = self.file();
        let name = draft.name.trim();
        let base_url = draft.base_url.trim();
        if name.is_empty() {
            return Err("供应商名称不能为空".to_owned());
        }
        if base_url.is_empty() {
            return Err("Base URL 不能为空".to_owned());
        }
        if !matches!(draft.api.as_str(), "chat" | "responses" | "anthropic") {
            return Err("不支持的 API 类型".to_owned());
        }
        let id = match draft.id.filter(|id| !id.trim().is_empty()) {
            Some(id) => id,
            None => unique_id(&file.providers, name),
        };
        let existing = file
            .providers
            .iter()
            .find(|provider| provider.id == id)
            .cloned();
        let api_key = match draft.api_key {
            Some(key) => key.trim().to_owned(),
            None => existing
                .as_ref()
                .map(|provider| provider.api_key.clone())
                .unwrap_or_default(),
        };
        let mut models: Vec<ProviderModel> = Vec::new();
        for mut model in draft.models {
            model.id = model.id.trim().to_owned();
            if model.id.is_empty() || models.iter().any(|seen| seen.id == model.id) {
                continue;
            }
            if model.context_window == 0 {
                model.context_window = CONTEXT_WINDOW;
            }
            if model.max_output_tokens == 0 {
                model.max_output_tokens = MAX_OUTPUT_TOKENS;
            }
            models.push(model);
        }
        let record = ProviderRecord {
            id: id.clone(),
            name: name.to_owned(),
            api: draft.api,
            base_url: base_url.to_owned(),
            api_key,
            enabled: draft.enabled,
            models,
        };
        match file.providers.iter_mut().find(|provider| provider.id == id) {
            Some(slot) => *slot = record.clone(),
            None => file.providers.push(record.clone()),
        }
        self.commit(file)?;
        Ok(record.view())
    }

    pub fn delete(&self, id: &str) -> Result<bool, String> {
        let _write = self.write.lock().map_err(|_| "模型配置不可用".to_owned())?;
        let mut file = self.file();
        let before = file.providers.len();
        file.providers.retain(|provider| provider.id != id);
        if file.providers.len() == before {
            return Ok(false);
        }
        // 默认模型随供应商一起失效；不留下悬空引用阻塞保存。
        if file
            .defaults
            .default_model
            .as_ref()
            .is_some_and(|model| model.provider == id)
        {
            file.defaults.default_model = None;
        }
        if file
            .defaults
            .fast_model
            .as_ref()
            .is_some_and(|model| model.provider == id)
        {
            file.defaults.fast_model = None;
        }
        self.commit(file)?;
        Ok(true)
    }

    pub fn set_defaults(&self, defaults: ModelDefaults) -> Result<ModelDefaults, String> {
        let _write = self.write.lock().map_err(|_| "模型配置不可用".to_owned())?;
        let mut file = self.file();
        if let Some(reference) = &defaults.default_model
            && !file.is_enabled_model(reference)
        {
            return Err("默认模型不在已启用的供应商中".to_owned());
        }
        if let Some(reference) = &defaults.fast_model
            && !file.is_enabled_model(reference)
        {
            return Err("快速模型不在已启用的供应商中".to_owned());
        }
        file.defaults = defaults.clone();
        self.commit(file)?;
        Ok(defaults)
    }

    /// discover/test 使用的密钥：优先草稿，其次按 id 读取已保存值。
    pub fn key_for(&self, provider_id: Option<&str>, draft_key: Option<&str>) -> Option<String> {
        if let Some(key) = draft_key.map(str::trim).filter(|key| !key.is_empty()) {
            return Some(key.to_owned());
        }
        let id = provider_id?;
        let file = self.current();
        file.file
            .providers
            .iter()
            .find(|provider| provider.id == id)
            .map(|provider| provider.api_key.trim().to_owned())
            .filter(|key| !key.is_empty())
    }

    /// 候选文件先构建快照再落盘；失败时旧快照与旧文件都不变。
    fn commit(&self, file: ModelsFile) -> Result<(), String> {
        let snapshot = Snapshot::build(file.clone())?;
        write_file(&self.path, &file)?;
        *self
            .snapshot
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Arc::new(snapshot);
        if let Ok(mut state) = self.reload.lock() {
            state.mtime = path_metadata_mtime(&self.path);
            state.last_check = Instant::now();
        }
        Ok(())
    }
}

impl openbot_actors::agent::ProviderResolver for ModelRegistry {
    fn resolve(
        &self,
        model: &ModelRef,
    ) -> Result<Arc<dyn ModelProvider>, openbot_actors::agent::AgentError> {
        let snapshot = self.current();
        if model.provider == PLACEHOLDER_PROVIDER && model.model == PLACEHOLDER_MODEL {
            return Ok(Arc::new(UnconfiguredProvider::new(
                ModelProtocol::ChatCompletions,
                &ProviderModel::new(PLACEHOLDER_MODEL),
                PLACEHOLDER_PROVIDER.to_owned(),
            )));
        }
        snapshot
            .providers
            .get(&(model.provider.clone(), model.model.clone()))
            .cloned()
            .ok_or_else(|| {
                openbot_actors::agent::AgentError::ProviderUnavailable(format!(
                    "{}/{}",
                    model.provider, model.model
                ))
            })
    }

    fn default_model(&self) -> Option<ModelRef> {
        self.effective_default()
    }
}

fn build_provider(
    provider: &ProviderRecord,
    model: &ProviderModel,
) -> Result<Arc<dyn ModelProvider>, String> {
    let protocol = protocol_from_api(&provider.api)?;
    if provider.api_key.trim().is_empty() {
        // 允许无密钥启动；真正采样时给出稳定、可操作的错误。
        return Ok(Arc::new(UnconfiguredProvider::new(
            protocol,
            model,
            provider.id.clone(),
        )));
    }
    let mut config = ModelConfig::new(
        protocol,
        provider.base_url.trim().to_owned(),
        provider.api_key.clone(),
        model.id.clone(),
    );
    config.max_tokens = Some(model.max_output_tokens);
    config.context_window = u64::from(model.context_window);
    config.idle_timeout = IDLE_TIMEOUT;
    config.total_timeout = TOTAL_TIMEOUT;
    let provider = GrokModel::new(config)
        .map_err(|error| format!("provider {} model {}: {error}", provider.id, model.id))?;
    Ok(Arc::new(provider))
}

fn protocol_from_api(api: &str) -> Result<ModelProtocol, String> {
    match api {
        "chat" => Ok(ModelProtocol::ChatCompletions),
        "responses" => Ok(ModelProtocol::Responses),
        "anthropic" => Ok(ModelProtocol::Messages),
        other => Err(format!("unsupported api type `{other}`")),
    }
}

/// 无密钥占位 provider：能力声明可用，但每次采样返回 Auth 错误。
struct UnconfiguredProvider {
    capabilities: ModelCapabilities,
    provider: String,
}

impl UnconfiguredProvider {
    fn new(protocol: ModelProtocol, model: &ProviderModel, provider: String) -> Self {
        Self {
            provider,
            capabilities: ModelCapabilities {
                protocol,
                model: model.id.clone(),
                streaming: true,
                tool_calls: true,
                streaming_tool_calls: true,
                parallel_tool_calls: true,
                tool_choice_modes: ToolChoiceModes {
                    auto: true,
                    none: true,
                    required: true,
                    named: true,
                },
                freeform_tools: false,
                tool_namespaces: false,
                tool_search: false,
                reasoning: ReasoningSupport::default(),
                images: true,
                hosted_tools: HostedToolMask::default(),
                structured_output: StructuredOutputSupport::default(),
                prompt_cache: PromptCacheSupport::default(),
                multiple_system: true,
                max_context_tokens: u64::from(model.context_window),
                max_output_tokens: model.max_output_tokens,
            },
        }
    }
}

#[async_trait]
impl ModelProvider for UnconfiguredProvider {
    fn capabilities(&self) -> &ModelCapabilities {
        &self.capabilities
    }

    async fn stream(
        &self,
        _request: ModelRequest,
        _cancel: CancellationToken,
    ) -> Result<ModelEventStream, ModelError> {
        Err(ModelError::new(
            ModelErrorKind::Auth,
            ErrorPhase::Preflight,
            format!(
                "provider `{}` has no API key configured; add it in settings",
                self.provider
            ),
        ))
    }
}

fn validate_file(file: &ModelsFile) -> Result<(), String> {
    if file.version == 0 {
        return Err("models.json version must be >= 1".to_owned());
    }
    let mut ids = std::collections::HashSet::new();
    for provider in &file.providers {
        if provider.id.trim().is_empty() {
            return Err("provider id must be non-empty".to_owned());
        }
        if !ids.insert(provider.id.clone()) {
            return Err(format!("duplicate provider id `{}`", provider.id));
        }
        if provider.name.trim().is_empty() {
            return Err(format!("provider `{}` name must be non-empty", provider.id));
        }
        if provider.base_url.trim().is_empty() {
            return Err(format!(
                "provider `{}` baseUrl must be non-empty",
                provider.id
            ));
        }
        protocol_from_api(&provider.api)?;
        let mut model_ids = std::collections::HashSet::new();
        for model in &provider.models {
            if model.id.trim().is_empty() {
                return Err(format!(
                    "provider `{}` has a model with an empty id",
                    provider.id
                ));
            }
            if !model_ids.insert(model.id.clone()) {
                return Err(format!(
                    "provider `{}` has duplicate model `{}`",
                    provider.id, model.id
                ));
            }
            if model.context_window == 0 || model.max_output_tokens == 0 {
                return Err(format!(
                    "provider `{}` model `{}` limits must be > 0",
                    provider.id, model.id
                ));
            }
        }
    }
    for reference in [
        file.defaults.default_model.as_ref(),
        file.defaults.fast_model.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        if !file.is_enabled_model(reference) {
            return Err(format!(
                "default model {}/{} is not an enabled model",
                reference.provider, reference.model
            ));
        }
    }
    Ok(())
}

fn unique_id(providers: &[ProviderRecord], name: &str) -> String {
    let slug: String = name
        .to_lowercase()
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect();
    let base = slug.trim_matches('-').to_owned();
    let base = if base.is_empty() {
        "provider".to_owned()
    } else {
        base
    };
    if !providers.iter().any(|provider| provider.id == base) {
        return base;
    }
    for suffix in 2.. {
        let candidate = format!("{base}-{suffix}");
        if !providers.iter().any(|provider| provider.id == candidate) {
            return candidate;
        }
    }
    unreachable!("suffix loop is unbounded")
}

fn path_metadata_mtime(path: &Path) -> Option<SystemTime> {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
}

fn write_file(path: &Path, file: &ModelsFile) -> Result<(), String> {
    let json = serde_json::to_string_pretty(file).map_err(|error| error.to_string())?;
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, json).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(error) = fs::set_permissions(&temp, fs::Permissions::from_mode(0o600)) {
            tracing::warn!(%error, "failed to restrict models.json permissions");
        }
    }
    fs::rename(&temp, path).map_err(|error| error.to_string())
}

/// 设置路由的统一错误映射：配置内容问题一律 400，附带可操作提示。
pub fn bad_request(error: String) -> ApiError {
    ApiError::bad_request(error, "检查供应商、Base URL 与模型列表后重试")
}

#[cfg(test)]
#[path = "models_config_test.rs"]
mod tests;
