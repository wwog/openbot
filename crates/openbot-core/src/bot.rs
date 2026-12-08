//! Bot 定义、BotThread 身份与路由决定。
//! BotSpec 是不可变前台定义；BotDecision 是模型一次结构化路由的输出；BotThread 是参与者身份。
//! 不负责执行分派、绑定存储或会话历史；这些在 actors/store。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::approval::ApprovalPolicy;
use crate::ids::{AgentRef, BotId, ConversationId, SessionId};
use crate::spec::{AgentLimits, ModelRef, PromptPlan, SecurityProfile};

/// 前台 Bot 的不可变定义。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotSpec {
    pub id: BotId,
    pub version: u32,
    pub model: ModelRef,
    pub prompt: PromptPlan,
    /// Bot 派发时使用的 Agent 版本。
    pub agent: AgentRef,
    /// Bot 创建 session 时的默认工作区。
    pub session_cwd: PathBuf,
    /// 路由模型轮数上限；架构约定最多 2 轮。
    pub max_model_rounds: u8,
    /// conversation→session 绑定的 TTL。
    pub binding_ttl_ms: u64,
}

impl BotSpec {
    #[must_use]
    pub fn new(
        id: BotId,
        version: u32,
        model: ModelRef,
        prompt: PromptPlan,
        agent: AgentRef,
        session_cwd: PathBuf,
    ) -> Self {
        Self {
            id,
            version,
            model,
            prompt,
            agent,
            session_cwd,
            max_model_rounds: 2,
            binding_ttl_ms: 24 * 60 * 60 * 1000,
        }
    }

    pub fn validate(&self) -> Result<(), BotSpecError> {
        if self.version == 0 {
            return Err(BotSpecError::new("bot version must be >= 1"));
        }
        if self.model.provider.trim().is_empty() || self.model.model.trim().is_empty() {
            return Err(BotSpecError::new(
                "bot model provider and name must be non-empty",
            ));
        }
        if !(1..=2).contains(&self.max_model_rounds) {
            return Err(BotSpecError::new("max_model_rounds must be 1 or 2"));
        }
        if self.binding_ttl_ms == 0 {
            return Err(BotSpecError::new("binding_ttl_ms must be > 0"));
        }
        if self.session_cwd.as_os_str().is_empty() {
            return Err(BotSpecError::new("session_cwd must be non-empty"));
        }
        Ok(())
    }

    /// 实际使用的轮数；即使 spec 被手工改大也只允许 2。
    #[must_use]
    pub fn effective_rounds(&self) -> u8 {
        self.max_model_rounds.clamp(1, 2)
    }
}

/// 路由动作。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BotDecisionAction {
    /// 直接回复用户，不进入 session。
    Reply,
    /// 询问澄清，相当于一次必须回应的 Reply。
    Ask,
    /// 静默忽略（例如重复消息/噪声）。
    Ignore,
    /// 派发到指定 session。
    Dispatch,
    /// 创建/复用一个 session 后派发。
    EnsureSession,
}

impl BotDecisionAction {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Reply => "reply",
            Self::Ask => "ask",
            Self::Ignore => "ignore",
            Self::Dispatch => "dispatch",
            Self::EnsureSession => "ensure_session",
        }
    }
}

/// 模型的一次结构化路由输出；不落盘，审计由 BotEvent/后续 store 负责。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotDecision {
    pub action: BotDecisionAction,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub session_id: Option<SessionId>,
    #[serde(default)]
    pub reason: Option<String>,
    /// 可选：本轮要写入 conversation memory 的事实。
    #[serde(default)]
    pub remember: Option<String>,
}

impl BotDecision {
    /// 校验动作所需字段；失败时 Bot 会走 fallback 而不是执行半套。
    pub fn validate(&self) -> Result<(), BotSpecError> {
        match self.action {
            BotDecisionAction::Reply | BotDecisionAction::Ask => {
                if self
                    .text
                    .as_deref()
                    .is_none_or(|text| text.trim().is_empty())
                {
                    return Err(BotSpecError::new("reply/ask requires non-empty text"));
                }
            }
            BotDecisionAction::Dispatch => {
                if self.session_id.is_none() {
                    return Err(BotSpecError::new("dispatch requires session_id"));
                }
                if self
                    .text
                    .as_deref()
                    .is_none_or(|text| text.trim().is_empty())
                {
                    return Err(BotSpecError::new("dispatch requires text for the session"));
                }
            }
            BotDecisionAction::EnsureSession => {
                if self
                    .text
                    .as_deref()
                    .is_none_or(|text| text.trim().is_empty())
                {
                    return Err(BotSpecError::new("ensure_session requires text"));
                }
            }
            BotDecisionAction::Ignore => {}
        }
        Ok(())
    }
}

/// BotSpec 校验错误。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct BotSpecError {
    message: String,
}

impl BotSpecError {
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

/// Bot 的权威等级；数值越大权威越高。
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct BotLevel(pub u32);

impl BotLevel {
    #[must_use]
    pub const fn new(value: u32) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// 谁能发现这个 Bot。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BotVisibility {
    /// 所有 scope 都能发现。
    Public,
    /// 同 scope 能发现。
    Scope,
    /// 只有自己；管理员可审计。
    Private,
}

impl BotVisibility {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Scope => "scope",
            Self::Private => "private",
        }
    }
}

/// Bot 所属域；只允许 `[A-Za-z0-9_-]`。
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BotScope(String);

impl BotScope {
    pub const DEFAULT: &'static str = "default";

    #[must_use]
    pub fn default_scope() -> Self {
        Self(Self::DEFAULT.to_owned())
    }

    pub fn new(value: impl Into<String>) -> Result<Self, BotProfileError> {
        let value = value.into();
        Self::validate_str(&value)?;
        Ok(Self(value))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn validate_str(value: &str) -> Result<(), BotProfileError> {
        if value.is_empty() || value.len() > 64 {
            return Err(BotProfileError::new("bot scope must be 1..=64 bytes"));
        }
        if !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
        {
            return Err(BotProfileError::new("bot scope allows only [A-Za-z0-9_-]"));
        }
        Ok(())
    }
}

impl Default for BotScope {
    fn default() -> Self {
        Self::default_scope()
    }
}

/// 从 soul/rules 生成的公开发现卡；不是行为提示词。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveryCard {
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

impl DiscoveryCard {
    pub const MAX_DESCRIPTION_CHARS: usize = 200;
    pub const MAX_TAGS: usize = 32;

    pub fn new(description: impl Into<String>) -> Result<Self, BotProfileError> {
        let card = Self {
            description: description.into(),
            tags: Vec::new(),
        };
        card.validate()?;
        Ok(card)
    }

    pub fn validate(&self) -> Result<(), BotProfileError> {
        let description = self.description.trim();
        if description.is_empty() {
            return Err(BotProfileError::new(
                "discovery description must be non-empty",
            ));
        }
        if description.chars().count() > Self::MAX_DESCRIPTION_CHARS {
            return Err(BotProfileError::new(format!(
                "discovery description exceeds {} characters",
                Self::MAX_DESCRIPTION_CHARS
            )));
        }
        if self.tags.len() > Self::MAX_TAGS {
            return Err(BotProfileError::new(format!(
                "discovery tags exceed {} entries",
                Self::MAX_TAGS
            )));
        }
        for tag in &self.tags {
            if tag.trim().is_empty() || tag.chars().count() > 40 {
                return Err(BotProfileError::new(
                    "discovery tags must be 1..=40 non-empty characters",
                ));
            }
        }
        Ok(())
    }
}

/// Bot 的记忆策略；Session turn 记忆默认关闭。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotMemoryPolicy {
    #[serde(default)]
    pub session_turn_enabled: bool,
    #[serde(default = "default_recall_limit")]
    pub recall_limit: u32,
}

fn default_recall_limit() -> u32 {
    8
}

impl Default for BotMemoryPolicy {
    fn default() -> Self {
        Self {
            session_turn_enabled: false,
            recall_limit: default_recall_limit(),
        }
    }
}

/// Bot turn 的预算；链级限制在运行时另算。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotBudgets {
    pub max_steps: u32,
    pub max_tool_calls: u32,
    pub turn_timeout_ms: u64,
    /// 一条 Bot-to-bot 链允许的最大 hop 数。
    #[serde(default = "default_max_chain_hops")]
    pub max_chain_hops: u32,
    /// 一条链允许的最大 turn 数（含根 turn）。
    #[serde(default = "default_max_chain_turns")]
    pub max_chain_turns: u32,
    /// 一条链允许的最大消息总数。
    #[serde(default = "default_max_chain_fanout")]
    pub max_chain_fanout: u32,
    /// 单个 turn 最多发出的 Bot 消息数。
    #[serde(default = "default_max_fanout_per_turn")]
    pub max_fanout_per_turn: u32,
    /// 一条链的成本单位上限；当前每 turn 记 1。
    #[serde(default = "default_max_chain_cost")]
    pub max_chain_cost: u32,
    /// 链级 deadline；从根 turn 开始计算。
    #[serde(default = "default_chain_deadline_ms")]
    pub chain_deadline_ms: u64,
}

fn default_max_chain_hops() -> u32 {
    4
}

fn default_max_chain_turns() -> u32 {
    8
}

fn default_max_chain_fanout() -> u32 {
    8
}

fn default_max_fanout_per_turn() -> u32 {
    4
}

fn default_max_chain_cost() -> u32 {
    8
}

fn default_chain_deadline_ms() -> u64 {
    60_000
}

impl Default for BotBudgets {
    fn default() -> Self {
        Self {
            max_steps: 8,
            max_tool_calls: 16,
            turn_timeout_ms: 60_000,
            max_chain_hops: default_max_chain_hops(),
            max_chain_turns: default_max_chain_turns(),
            max_chain_fanout: default_max_chain_fanout(),
            max_fanout_per_turn: default_max_fanout_per_turn(),
            max_chain_cost: default_max_chain_cost(),
            chain_deadline_ms: default_chain_deadline_ms(),
        }
    }
}

/// Bot 拉起 Session 时使用的执行模板；Agent 由 BotProfile.agent 提供。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionTemplate {
    pub workspace: PathBuf,
    pub approval: ApprovalPolicy,
    pub sandbox: SecurityProfile,
    pub limits: AgentLimits,
    #[serde(default)]
    pub plugins: Vec<String>,
}

impl SessionTemplate {
    #[must_use]
    pub fn new(workspace: PathBuf) -> Self {
        Self {
            workspace,
            approval: ApprovalPolicy::default(),
            sandbox: SecurityProfile::default(),
            limits: AgentLimits::default(),
            plugins: Vec::new(),
        }
    }

    fn validate(&self) -> Result<(), BotProfileError> {
        if self.workspace.as_os_str().is_empty() {
            return Err(BotProfileError::new(
                "session template workspace must be non-empty",
            ));
        }
        if self.limits.max_steps == 0
            || self.limits.max_tool_calls == 0
            || self.limits.turn_timeout_ms == 0
        {
            return Err(BotProfileError::new("session template limits must be > 0"));
        }
        for plugin in &self.plugins {
            if plugin.trim().is_empty() || plugin.len() > 64 {
                return Err(BotProfileError::new(
                    "session template plugin names must be 1..=64 bytes",
                ));
            }
        }
        Ok(())
    }
}

/// 持久化的 Bot 定义；不可变，更新 = 新 version。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotProfile {
    pub id: BotId,
    pub version: u32,
    pub name: String,
    pub soul: String,
    pub discovery: DiscoveryCard,
    pub level: BotLevel,
    pub visibility: BotVisibility,
    pub scope: BotScope,
    pub agent: AgentRef,
    pub session_template: SessionTemplate,
    pub memory: BotMemoryPolicy,
    pub budgets: BotBudgets,
}

impl BotProfile {
    /// 构造一个可直接注册的 profile；默认不再接受额外字段。
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn new(
        id: BotId,
        version: u32,
        name: impl Into<String>,
        soul: impl Into<String>,
        discovery: DiscoveryCard,
        level: BotLevel,
        visibility: BotVisibility,
        scope: BotScope,
        agent: AgentRef,
        session_template: SessionTemplate,
    ) -> Self {
        Self {
            id,
            version,
            name: name.into(),
            soul: soul.into(),
            discovery,
            level,
            visibility,
            scope,
            agent,
            session_template,
            memory: BotMemoryPolicy::default(),
            budgets: BotBudgets::default(),
        }
    }

    pub fn validate(&self) -> Result<(), BotProfileError> {
        if self.id.as_str().trim().is_empty() {
            return Err(BotProfileError::new("bot id must be non-empty"));
        }
        if self.version == 0 {
            return Err(BotProfileError::new("bot version must be >= 1"));
        }
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > 120 {
            return Err(BotProfileError::new(
                "bot name must be 1..=120 non-empty characters",
            ));
        }
        if self.soul.trim().is_empty() {
            return Err(BotProfileError::new("bot soul must be non-empty"));
        }
        self.discovery.validate()?;
        BotScope::validate_str(self.scope.as_str())?;
        if self.agent.version == 0 {
            return Err(BotProfileError::new("bot agent version must be >= 1"));
        }
        self.session_template.validate()?;
        if self.memory.recall_limit == 0 {
            return Err(BotProfileError::new("bot memory recall_limit must be > 0"));
        }
        if self.budgets.max_steps == 0
            || self.budgets.max_tool_calls == 0
            || self.budgets.turn_timeout_ms == 0
            || self.budgets.max_chain_hops == 0
            || self.budgets.max_chain_turns == 0
            || self.budgets.max_chain_fanout == 0
            || self.budgets.max_fanout_per_turn == 0
            || self.budgets.max_chain_cost == 0
            || self.budgets.chain_deadline_ms == 0
        {
            return Err(BotProfileError::new("bot budgets must be > 0"));
        }
        Ok(())
    }

    /// 内容哈希覆盖所有语义字段；同 id+version 不同 hash 视为版本冲突。
    #[must_use]
    pub fn compute_content_hash(&self) -> String {
        let bytes = serde_json::to_vec(self).unwrap_or_default();
        let digest = Sha256::digest(bytes);
        digest
            .iter()
            .fold(String::with_capacity(64), |mut out, byte| {
                use std::fmt::Write as _;
                let _ = write!(out, "{byte:02x}");
                out
            })
    }

    #[must_use]
    pub fn card(&self) -> BotCard {
        BotCard {
            id: self.id.clone(),
            version: self.version,
            name: self.name.clone(),
            description: self.discovery.description.clone(),
            tags: self.discovery.tags.clone(),
            level: self.level,
            visibility: self.visibility,
            scope: self.scope.clone(),
        }
    }
}

/// 发现卡的完整投影；其他 Bot 只拿这个，不拿 soul。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotCard {
    pub id: BotId,
    pub version: u32,
    pub name: String,
    pub description: String,
    pub tags: Vec<String>,
    pub level: BotLevel,
    pub visibility: BotVisibility,
    pub scope: BotScope,
}

/// BotThread 参与者；v1 只有使用者与 Bot 两种。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BotThreadParticipant {
    User,
    Bot { bot_id: BotId },
}

impl BotThreadParticipant {
    #[must_use]
    pub fn bot(bot_id: BotId) -> Self {
        Self::Bot { bot_id }
    }
}

/// BotThread 状态；关闭后只读，不再接受新消息。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BotThreadStatus {
    Active,
    Closed,
}

/// Bot 的对话线程身份；不是 Session，也不共享 transcript。
///
/// v1 只有两种参与者组合：`[User, Bot]` 与 `[Bot, Bot]`。参与者集合是在
/// 线程上做写入校验的唯一依据；thread id 本身不携带所有权。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotThread {
    pub id: ConversationId,
    pub participants: Vec<BotThreadParticipant>,
    pub scope: BotScope,
    pub status: BotThreadStatus,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    /// durable 事件日志的下一个 seq；P1-4 接入事件写入后使用。
    #[serde(default)]
    pub last_seq: u64,
}

impl BotThread {
    /// 构造用户↔Bot 线程；id 由服务端生成，不接受调用方任意替换参与者。
    #[must_use]
    pub fn user_bot(id: ConversationId, bot_id: BotId, scope: BotScope, now_ms: u64) -> Self {
        Self {
            id,
            participants: vec![
                BotThreadParticipant::User,
                BotThreadParticipant::bot(bot_id),
            ],
            scope,
            status: BotThreadStatus::Active,
            created_at_ms: now_ms,
            updated_at_ms: now_ms,
            last_seq: 0,
        }
    }

    /// 构造 Bot↔Bot 线程；参与者顺序在写入前规范化，避免同一对产生两个 id。
    #[must_use]
    pub fn bot_dm(
        id: ConversationId,
        first: BotId,
        second: BotId,
        scope: BotScope,
        now_ms: u64,
    ) -> Self {
        let mut participants = vec![
            BotThreadParticipant::bot(first),
            BotThreadParticipant::bot(second),
        ];
        participants.sort();
        Self {
            id,
            participants,
            scope,
            status: BotThreadStatus::Active,
            created_at_ms: now_ms,
            updated_at_ms: now_ms,
            last_seq: 0,
        }
    }

    /// 参与者校验：v1 固定两人且不重复，至少一个 Bot。
    pub fn validate(&self) -> Result<(), BotProfileError> {
        if self.id.is_empty() {
            return Err(BotProfileError::new("thread id is empty"));
        }
        if self.participants.len() != 2 {
            return Err(BotProfileError::new(
                "thread must have exactly two participants in v1",
            ));
        }
        let mut sorted = self.participants.clone();
        sorted.sort();
        sorted.dedup();
        if sorted.len() != 2 {
            return Err(BotProfileError::new("thread participants must be distinct"));
        }
        if sorted
            .iter()
            .all(|participant| matches!(participant, BotThreadParticipant::User))
        {
            return Err(BotProfileError::new("thread must include at least one bot"));
        }
        Ok(())
    }

    #[must_use]
    pub fn has_bot(&self, bot_id: &BotId) -> bool {
        self.participants.iter().any(
            |participant| matches!(participant, BotThreadParticipant::Bot { bot_id: id } if id == bot_id),
        )
    }

    #[must_use]
    pub fn has_user(&self) -> bool {
        self.participants
            .iter()
            .any(|participant| matches!(participant, BotThreadParticipant::User))
    }

    /// 同一参与者集合（顺序无关）；线程 id 冲突时用它判断能否复用。
    #[must_use]
    pub fn same_participants(&self, other: &[BotThreadParticipant]) -> bool {
        let mut left = self.participants.clone();
        let mut right = other.to_vec();
        left.sort();
        right.sort();
        left == right
    }
}

/// Store 返回的 Bot 记录；profile 不可变，时间戳由 store 维护。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotRecord {
    pub profile: BotProfile,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
}

/// BotProfile 校验错误。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct BotProfileError {
    message: String,
}

impl BotProfileError {
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

#[cfg(test)]
#[path = "bot_test.rs"]
mod tests;
