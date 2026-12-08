//! Profile Bot 的只读/控制面工具：发现、Session 搜索、记忆、委派。
//! 工具不写工作区、不执行命令；dispatch 只经 BotServices 投递 Session。
//! 工具 schema 是模型契约，改动需要 golden 测试。

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use async_trait::async_trait;
use openbot_core::{
    AgentId, AgentSpec, ApprovalDecision, ApprovalId, BotProfile, BotTurnId, BotVisibility,
    ClientMsgId, ConversationId, RiskLevel, SessionId, SessionOwner, SessionSpec, TraceId,
};
use openbot_memory::{MemoryDraft, MemoryProvenance, MemoryScope, SharedMemoryStore};
use openbot_model::ToolDefinition;
use openbot_store::{BotListFilter, SharedBotRegistry};
use serde_json::{Value, json};

use super::chain::{BotIntent, ChainEnvelope, ChainLedger};
use super::messages::DerivedBotTurn;
use crate::bot::services::BotServices;
use crate::session::{EnqueueMode, EnqueueTurn};

/// 一条 Bot-to-bot 消息的落点；thread 可能因参与者边界从当前 thread 改成 DM thread。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BotMessageReceipt {
    pub thread_id: ConversationId,
    pub turn_id: BotTurnId,
}

/// 把一条消息投递给另一个 Bot；生产实现由 Supervisor 提供。
#[async_trait]
pub trait BotMessenger: Send + Sync {
    async fn send_message(
        &self,
        sender: Arc<BotProfile>,
        target: Arc<BotProfile>,
        thread_id: ConversationId,
        text: String,
        envelope: ChainEnvelope,
    ) -> Result<BotMessageReceipt, String>;

    /// 通知子 turn 的上游已停止；只通知，不取消。
    async fn notify_parent_stopped(
        &self,
        bot_id: openbot_core::BotId,
        thread_id: ConversationId,
        turn_id: BotTurnId,
        parent_turn_id: BotTurnId,
    ) -> Result<(), String>;
}

/// 工具执行依赖；由 actor 注入。
#[derive(Clone)]
pub struct BotToolDeps {
    pub profile: Arc<BotProfile>,
    pub thread_id: ConversationId,
    pub turn_id: BotTurnId,
    pub envelope: ChainEnvelope,
    pub chain: Arc<ChainLedger>,
    pub turn_fanout: Arc<AtomicU32>,
    pub registry: Option<SharedBotRegistry>,
    pub services: Arc<dyn BotServices>,
    pub memory: SharedMemoryStore,
    pub messenger: Arc<dyn BotMessenger>,
}

/// 工具结果；`dispatched_session`/`derived_bot_turn` 让 worker 记录 stop/通知目标。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BotToolOutcome {
    pub text: String,
    pub dispatched_session: Option<SessionId>,
    pub derived_bot_turn: Option<DerivedBotTurn>,
}

impl BotToolOutcome {
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            dispatched_session: None,
            derived_bot_turn: None,
        }
    }
}

/// Profile Bot 工具契约。
#[async_trait]
pub trait BotTool: Send + Sync {
    fn name(&self) -> &'static str;
    fn definition(&self) -> ToolDefinition;
    async fn execute(&self, args: &Value, deps: &BotToolDeps) -> Result<BotToolOutcome, String>;
}

/// 小而固定的工具目录；不暴露 exec/apply_patch。
pub struct BotToolRegistry {
    tools: Vec<Arc<dyn BotTool>>,
}

impl BotToolRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self {
            tools: vec![
                Arc::new(BotSearchTool),
                Arc::new(SessionSearchTool),
                Arc::new(RememberTool),
                Arc::new(DispatchSessionTool),
                Arc::new(SendBotMessageTool),
                Arc::new(SessionApprovalsTool),
                Arc::new(ResolveSessionApprovalTool),
            ],
        }
    }

    #[must_use]
    pub fn definitions(&self) -> Vec<ToolDefinition> {
        self.tools.iter().map(|tool| tool.definition()).collect()
    }

    pub async fn execute(
        &self,
        name: &str,
        args: &Value,
        deps: &BotToolDeps,
    ) -> Result<BotToolOutcome, String> {
        let tool = self
            .tools
            .iter()
            .find(|tool| tool.name() == name)
            .ok_or_else(|| format!("unknown bot tool: {name}"))?;
        tool.execute(args, deps).await
    }
}

impl Default for BotToolRegistry {
    fn default() -> Self {
        Self::new()
    }
}

struct BotSearchTool;

#[async_trait]
impl BotTool for BotSearchTool {
    fn name(&self) -> &'static str {
        "bot_search"
    }

    fn definition(&self) -> ToolDefinition {
        ToolDefinition::Function {
            name: self.name().to_owned(),
            description: Some(
                "Search visible bots by name/description. Returns discovery cards, not full souls."
                    .to_owned(),
            ),
            parameters: json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Optional text filter" },
                    "limit": { "type": "integer", "description": "1..=20" }
                },
                "additionalProperties": false
            }),
        }
    }

    async fn execute(&self, args: &Value, deps: &BotToolDeps) -> Result<BotToolOutcome, String> {
        let Some(registry) = &deps.registry else {
            return Ok(BotToolOutcome::text("bot registry is unavailable"));
        };
        let query = args
            .get("query")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_lowercase();
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .and_then(|value| usize::try_from(value).ok())
            .unwrap_or(8)
            .clamp(1, 20);
        let records = registry
            .list(&BotListFilter {
                limit: Some(64),
                ..BotListFilter::default()
            })
            .await
            .map_err(|error| format!("bot search failed: {error}"))?;
        let cards = records
            .into_iter()
            .filter(|record| record.profile.id != deps.profile.id)
            .filter(|record| visible_to(&deps.profile, &record.profile))
            .filter(|record| {
                query.is_empty()
                    || record.profile.name.to_lowercase().contains(&query)
                    || record
                        .profile
                        .discovery
                        .description
                        .to_lowercase()
                        .contains(&query)
                    || record
                        .profile
                        .discovery
                        .tags
                        .iter()
                        .any(|tag| tag.to_lowercase().contains(&query))
            })
            .take(limit)
            .map(|record| record.profile.card())
            .collect::<Vec<_>>();
        let text = serde_json::to_string(&cards).unwrap_or_else(|_| "[]".to_owned());
        Ok(BotToolOutcome::text(text))
    }
}

struct SessionSearchTool;

#[async_trait]
impl BotTool for SessionSearchTool {
    fn name(&self) -> &'static str {
        "session_search"
    }

    fn definition(&self) -> ToolDefinition {
        ToolDefinition::Function {
            name: self.name().to_owned(),
            description: Some(
                "Search session directory metadata; does not read transcripts.".to_owned(),
            ),
            parameters: json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Optional text filter" },
                    "limit": { "type": "integer", "description": "1..=20" }
                },
                "additionalProperties": false
            }),
        }
    }

    async fn execute(&self, args: &Value, deps: &BotToolDeps) -> Result<BotToolOutcome, String> {
        let query = args
            .get("query")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_lowercase();
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .and_then(|value| usize::try_from(value).ok())
            .unwrap_or(8)
            .clamp(1, 20);
        let mut sessions = deps
            .services
            .list_owned_sessions(&deps.profile.id)
            .await
            .map_err(|error| format!("session search failed: {error}"))?;
        sessions.sort_by(|left, right| right.created_at_ms.cmp(&left.created_at_ms));
        let rows = sessions
            .into_iter()
            .filter(|session| {
                query.is_empty()
                    || session.session_id.as_str().to_lowercase().contains(&query)
                    || session.agent.id.as_str().to_lowercase().contains(&query)
                    || session
                        .cwd
                        .to_string_lossy()
                        .to_lowercase()
                        .contains(&query)
            })
            .take(limit)
            .map(|session| {
                json!({
                    "session_id": session.session_id,
                    "agent": session.agent,
                    "status": session.status,
                    "cwd": session.cwd,
                    "created_at_ms": session.created_at_ms,
                })
            })
            .collect::<Vec<_>>();
        Ok(BotToolOutcome::text(
            serde_json::to_string(&rows).unwrap_or_else(|_| "[]".to_owned()),
        ))
    }
}

struct RememberTool;

#[async_trait]
impl BotTool for RememberTool {
    fn name(&self) -> &'static str {
        "remember"
    }

    fn definition(&self) -> ToolDefinition {
        ToolDefinition::Function {
            name: self.name().to_owned(),
            description: Some("Write one durable fact to this bot's own memory scope.".to_owned()),
            parameters: json!({
                "type": "object",
                "properties": {
                    "text": { "type": "string", "description": "Fact/preference to remember" }
                },
                "required": ["text"],
                "additionalProperties": false
            }),
        }
    }

    async fn execute(&self, args: &Value, deps: &BotToolDeps) -> Result<BotToolOutcome, String> {
        let text = args
            .get("text")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .ok_or_else(|| "remember requires non-empty text".to_owned())?;
        let draft = MemoryDraft {
            scope: MemoryScope::Bot {
                bot: deps.profile.id.clone(),
            },
            text: text.to_owned(),
            provenance: MemoryProvenance {
                source: "profile_bot".to_owned(),
                conversation: Some(deps.thread_id.clone()),
                session_id: None,
                turn_id: None,
                message_id: None,
                bot_id: Some(deps.profile.id.clone()),
                model: None,
            },
            created_at_ms: now_ms(),
            tags: Vec::new(),
        };
        let fact = deps
            .memory
            .write(draft)
            .await
            .map_err(|error| format!("remember failed: {error}"))?;
        Ok(BotToolOutcome::text(format!("remembered {}", fact.id)))
    }
}

struct DispatchSessionTool;

#[async_trait]
impl BotTool for DispatchSessionTool {
    fn name(&self) -> &'static str {
        "dispatch_session"
    }

    fn definition(&self) -> ToolDefinition {
        ToolDefinition::Function {
            name: self.name().to_owned(),
            description: Some(
                "Dispatch text to an existing session, or create/reuse this bot's session and dispatch."
                    .to_owned(),
            ),
            parameters: json!({
                "type": "object",
                "properties": {
                    "text": { "type": "string", "description": "Instruction for the session" },
                    "session_id": { "type": "string", "description": "Optional existing session" }
                },
                "required": ["text"],
                "additionalProperties": false
            }),
        }
    }

    async fn execute(&self, args: &Value, deps: &BotToolDeps) -> Result<BotToolOutcome, String> {
        let text = args
            .get("text")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .ok_or_else(|| "dispatch_session requires non-empty text".to_owned())?;
        let session_id = if let Some(session_id) = args
            .get("session_id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
        {
            SessionId::from_string(session_id)
        } else {
            let base = deps
                .services
                .resolve_agent_spec(&deps.profile.agent)
                .await
                .map_err(|error| format!("resolve agent failed: {error}"))?;
            let mut tools = base.tools.clone();
            tools.approval = deps.profile.session_template.approval.clone();
            for plugin in &deps.profile.session_template.plugins {
                if !base.tools.allows(plugin) {
                    return Err(format!(
                        "session template plugin {plugin} is not allowed by agent {}",
                        deps.profile.agent
                    ));
                }
                if !tools.allow.iter().any(|name| name == plugin) {
                    tools.allow.push(plugin.clone());
                }
            }
            let derived_id =
                AgentId::from_string(format!("bot_template_{}", deps.profile.id.as_str()));
            let derived = AgentSpec::new(
                derived_id,
                deps.profile.version,
                base.model.clone(),
                base.prompt.clone(),
            )
            .with_tools(tools)
            .with_mcp(base.mcp.clone())
            .with_skills(base.skills.clone())
            .with_code_mode(base.code_mode.clone())
            .with_limits(deps.profile.session_template.limits.clone())
            .with_security(deps.profile.session_template.sandbox.clone())
            .with_metadata(BTreeMap::from([(
                "bot_id".to_owned(),
                deps.profile.id.as_str().to_owned(),
            )]));
            let agent_ref = deps
                .services
                .register_agent(derived)
                .await
                .map_err(|error| format!("register template agent failed: {error}"))?;
            let mut spec =
                SessionSpec::new(agent_ref, deps.profile.session_template.workspace.clone())
                    .with_client_key(format!(
                        "bot:{}:thread:{}",
                        deps.profile.id.as_str(),
                        deps.thread_id.as_str()
                    ))
                    .with_owner(SessionOwner::Bot {
                        bot_id: deps.profile.id.clone(),
                    });
            spec.metadata
                .insert("bot_id".to_owned(), deps.profile.id.as_str().to_owned());
            spec.metadata.insert(
                "bot_thread_id".to_owned(),
                deps.thread_id.as_str().to_owned(),
            );
            spec.metadata
                .insert("launched_by".to_owned(), "bot".to_owned());
            deps.services
                .ensure_session(spec)
                .await
                .map_err(|error| format!("ensure_session failed: {error}"))?
                .session_id
        };
        let turn = EnqueueTurn {
            input: vec![openbot_model::ContentPart::Text(text.to_owned())],
            client_msg_id: ClientMsgId::generate(),
            trace_id: TraceId::generate(),
            mode: EnqueueMode::Queue,
            model: None,
        };
        deps.services
            .dispatch_owned(&deps.profile.id, &session_id, turn)
            .await
            .map_err(|error| format!("dispatch failed: {error}"))?;
        Ok(BotToolOutcome {
            text: format!("dispatched to session {session_id}"),
            dispatched_session: Some(session_id),
            derived_bot_turn: None,
        })
    }
}

struct SendBotMessageTool;

#[async_trait]
impl BotTool for SendBotMessageTool {
    fn name(&self) -> &'static str {
        "send_bot_message"
    }

    fn definition(&self) -> ToolDefinition {
        ToolDefinition::Function {
            name: self.name().to_owned(),
            description: Some(
                "Send a message to another visible bot at the same or lower level. \
                 The target gets a new turn; this bot does not wait."
                    .to_owned(),
            ),
            parameters: json!({
                "type": "object",
                "properties": {
                    "target_bot_id": { "type": "string", "description": "Target bot id" },
                    "text": { "type": "string", "description": "Message text" },
                    "intent": {
                        "type": "string",
                        "enum": ["chat", "consult", "delegate"],
                        "description": "Message intent"
                    }
                },
                "required": ["target_bot_id", "text"],
                "additionalProperties": false
            }),
        }
    }

    async fn execute(&self, args: &Value, deps: &BotToolDeps) -> Result<BotToolOutcome, String> {
        let target_id = args
            .get("target_bot_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .ok_or_else(|| "send_bot_message requires target_bot_id".to_owned())?;
        let text = args
            .get("text")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .ok_or_else(|| "send_bot_message requires non-empty text".to_owned())?;
        if target_id == deps.profile.id.as_str() {
            return Err("send_bot_message cannot target self".to_owned());
        }
        let Some(registry) = &deps.registry else {
            return Err("bot registry is unavailable".to_owned());
        };
        let target = registry
            .get(&openbot_core::BotId::from_string(target_id))
            .await
            .map_err(|error| format!("bot lookup failed: {error}"))?
            .ok_or_else(|| format!("bot {target_id} not found"))?;
        if !visible_to(&deps.profile, &target.profile) {
            return Err(format!("bot_not_visible: {target_id}"));
        }
        if deps.profile.level < target.profile.level {
            return Err(format!("bot_level_denied: {target_id}"));
        }
        let intent = args
            .get("intent")
            .and_then(Value::as_str)
            .map(|value| BotIntent::parse(value).ok_or_else(|| format!("unknown intent: {value}")))
            .transpose()?
            .unwrap_or_default();
        let used = deps.turn_fanout.fetch_add(1, Ordering::Relaxed) + 1;
        if used > deps.profile.budgets.max_fanout_per_turn {
            deps.turn_fanout.fetch_sub(1, Ordering::Relaxed);
            return Err(format!(
                "turn fanout limit reached (limit {})",
                deps.profile.budgets.max_fanout_per_turn
            ));
        }
        let child_envelope = match deps.chain.reserve_child(
            &deps.envelope,
            deps.turn_id.clone(),
            now_ms(),
            &deps.profile.budgets,
            intent,
        ) {
            Ok(envelope) => envelope,
            Err(error) => {
                deps.turn_fanout.fetch_sub(1, Ordering::Relaxed);
                return Err(error.to_string());
            }
        };
        let target_bot_id = target.profile.id.clone();
        let receipt = deps
            .messenger
            .send_message(
                deps.profile.clone(),
                Arc::new(target.profile),
                deps.thread_id.clone(),
                text.to_owned(),
                child_envelope,
            )
            .await?;
        Ok(BotToolOutcome {
            text: format!("message sent to {target_id}, turn {}", receipt.turn_id),
            dispatched_session: None,
            derived_bot_turn: Some(DerivedBotTurn {
                parent_turn_id: deps.turn_id.clone(),
                bot_id: target_bot_id,
                thread_id: receipt.thread_id,
                turn_id: receipt.turn_id,
            }),
        })
    }
}

struct SessionApprovalsTool;

#[async_trait]
impl BotTool for SessionApprovalsTool {
    fn name(&self) -> &'static str {
        "session_approvals"
    }

    fn definition(&self) -> ToolDefinition {
        ToolDefinition::Function {
            name: self.name().to_owned(),
            description: Some(
                "List pending approvals for this bot's owned sessions. Optional session_id narrows."
                    .to_owned(),
            ),
            parameters: json!({
                "type": "object",
                "properties": {
                    "session_id": { "type": "string", "description": "Optional owned session" }
                },
                "additionalProperties": false
            }),
        }
    }

    async fn execute(&self, args: &Value, deps: &BotToolDeps) -> Result<BotToolOutcome, String> {
        let owned = deps
            .services
            .list_owned_sessions(&deps.profile.id)
            .await
            .map_err(|error| format!("list owned sessions failed: {error}"))?;
        let selected = match args
            .get("session_id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
        {
            Some(id) => {
                let id = SessionId::from_string(id);
                let session = owned
                    .into_iter()
                    .find(|session| session.session_id == id)
                    .ok_or_else(|| format!("session {id} is not owned by this bot"))?;
                vec![session]
            }
            None => owned.into_iter().take(8).collect(),
        };
        let mut rows = Vec::new();
        for session in selected {
            let Ok(snapshot) = deps.services.query_session(&session.session_id).await else {
                continue;
            };
            for approval in snapshot.pending_approvals {
                rows.push(json!({
                    "session_id": session.session_id,
                    "approval_id": approval.approval_id,
                    "call_id": approval.call_id,
                    "tool_name": approval.tool_name,
                    "summary": approval.summary,
                    "risk": approval.risk,
                    "deadline_ms": approval.deadline_ms,
                }));
            }
        }
        Ok(BotToolOutcome::text(
            serde_json::to_string(&rows).unwrap_or_else(|_| "[]".to_owned()),
        ))
    }
}

struct ResolveSessionApprovalTool;

#[async_trait]
impl BotTool for ResolveSessionApprovalTool {
    fn name(&self) -> &'static str {
        "resolve_session_approval"
    }

    fn definition(&self) -> ToolDefinition {
        ToolDefinition::Function {
            name: self.name().to_owned(),
            description: Some(
                "Approve/deny a pending approval for an owned session. Approve is allowed only for low-risk approvals; higher risk requires the user."
                    .to_owned(),
            ),
            parameters: json!({
                "type": "object",
                "properties": {
                    "session_id": { "type": "string" },
                    "approval_id": { "type": "string" },
                    "decision": { "type": "string", "enum": ["approve", "deny"] },
                    "reason": { "type": "string" }
                },
                "required": ["session_id", "approval_id", "decision"],
                "additionalProperties": false
            }),
        }
    }

    async fn execute(&self, args: &Value, deps: &BotToolDeps) -> Result<BotToolOutcome, String> {
        let session_id = args
            .get("session_id")
            .and_then(Value::as_str)
            .map(SessionId::from_string)
            .ok_or_else(|| "resolve_session_approval requires session_id".to_owned())?;
        let approval_id = args
            .get("approval_id")
            .and_then(Value::as_str)
            .map(ApprovalId::from_string)
            .ok_or_else(|| "resolve_session_approval requires approval_id".to_owned())?;
        let decision = match args.get("decision").and_then(Value::as_str) {
            Some("approve") => ApprovalDecision::Approve,
            Some("deny") => ApprovalDecision::Deny,
            other => {
                return Err(format!("decision must be approve/deny, got {other:?}"));
            }
        };
        let reason = args
            .get("reason")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let owned = deps
            .services
            .list_owned_sessions(&deps.profile.id)
            .await
            .map_err(|error| format!("list owned sessions failed: {error}"))?;
        if !owned.iter().any(|session| session.session_id == session_id) {
            return Err(format!("session {session_id} is not owned by this bot"));
        }
        if decision == ApprovalDecision::Approve {
            let snapshot = deps
                .services
                .query_session(&session_id)
                .await
                .map_err(|error| format!("query session failed: {error}"))?;
            let Some(approval) = snapshot
                .pending_approvals
                .iter()
                .find(|approval| approval.approval_id == approval_id)
            else {
                return Err(format!("approval {approval_id} is not pending"));
            };
            if approval.risk != RiskLevel::Low {
                return Err(format!(
                    "approval risk {:?} requires the user",
                    approval.risk
                ));
            }
            // SessionTemplate policy 是 Bot 的授权边界：Never 只允许回答用户问题；
            // PerTool 只允许清单内工具；其余策略仍受上面的 Low risk 闸门约束。
            if !approval_within_template(
                &deps.profile.session_template.approval,
                &approval.tool_name,
            ) {
                return Err(format!(
                    "approval for {} is outside the session template policy; ask the user",
                    approval.tool_name
                ));
            }
            if approval.tool_name == "request_user_input"
                && reason
                    .as_deref()
                    .is_none_or(|reason| reason.trim().is_empty())
            {
                return Err(
                    "request_user_input approval requires the user's answer in reason".to_owned(),
                );
            }
        }
        let resolved = deps
            .services
            .resolve_approval(&session_id, approval_id, decision, reason)
            .await
            .map_err(|error| format!("resolve approval failed: {error}"))?;
        Ok(BotToolOutcome::text(
            json!({ "resolved": resolved }).to_string(),
        ))
    }
}

/// Bot 审批的 policy 边界；`request_user_input` 是沟通通道，不是权限授予。
fn approval_within_template(policy: &openbot_core::ApprovalPolicy, tool: &str) -> bool {
    use openbot_core::ApprovalPolicy;
    if tool == "request_user_input" {
        return true;
    }
    match policy {
        ApprovalPolicy::Never => false,
        ApprovalPolicy::OnRisk | ApprovalPolicy::Always => true,
        ApprovalPolicy::PerTool { tools } => tools.iter().any(|name| name == tool),
    }
}

pub(crate) fn visible_to(viewer: &BotProfile, target: &BotProfile) -> bool {
    match target.visibility {
        BotVisibility::Public => true,
        BotVisibility::Scope => target.scope == viewer.scope,
        BotVisibility::Private => target.id == viewer.id,
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
        })
}

/// 工具 schema golden；契约测试用。
#[must_use]
pub fn tool_definitions_value() -> Value {
    serde_json::to_value(BotToolRegistry::new().definitions()).unwrap_or(Value::Null)
}

#[cfg(test)]
#[path = "tools_test.rs"]
mod tests;
