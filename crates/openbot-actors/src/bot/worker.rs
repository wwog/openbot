//! Bot 路由 worker：持久化消息、组装上下文、最多两轮 emit_decision、执行分派。
//! 在独立 task 中运行，BotActor handler 不 await 模型/存储。
//! 不写 Session 日志；派发只投递 EnqueueTurn，终态由 SessionActor 负责。

use std::sync::Arc;

use openbot_core::{
    BotDecision, BotDecisionAction, BotSpec, ClientMsgId, Clock, ConversationId, SessionId,
    SessionSpec, TraceId,
};
use openbot_memory::{
    MemoryDraft, MemoryProvenance, MemoryScope, MemoryStore, extract_turn_candidates,
};
use openbot_model::{ContentPart, ModelItem, ModelProvider, ModelRequest};
use openbot_store::{Binding, BindingStore, BotStoreError, ConversationRole, ConversationStore};
use tokio_util::sync::CancellationToken;

use crate::session::{EnqueueMode, EnqueueTurn};

use super::bus::{BotBus, BotEvent};
use super::context::{
    BotContextInput, build_request, fallback_decision, history_items, parse_decision,
};
use super::services::BotServices;
use crate::agent::{ProviderResolver, resolve_turn_provider};

/// Bot 一次路由的依赖；可克隆，task 持有。
#[derive(Clone)]
pub struct BotRuntime {
    pub spec: Arc<BotSpec>,
    /// 每 turn 解析一次，不缓存 provider：设置页保存后下一条消息即可生效。
    pub providers: Arc<dyn ProviderResolver>,
    pub conversation: ConversationId,
    pub services: Arc<dyn BotServices>,
    pub bindings: Arc<dyn BindingStore>,
    pub conversations: Arc<dyn ConversationStore>,
    pub memory: Arc<dyn MemoryStore>,
    pub bus: BotBus,
    pub clock: Arc<dyn Clock>,
}

impl BotRuntime {
    fn now_ms(&self) -> u64 {
        self.clock.now_ms()
    }

    fn publish(&self, event: BotEvent) {
        let _ = self.bus.publish(event);
    }

    fn publish_failed(&self, message: impl Into<String>, retryable: bool) {
        self.publish(BotEvent::Failed {
            conversation: self.conversation.clone(),
            message: message.into(),
            retryable,
        });
    }
}

/// 执行一条消息的路由；内部兜住所有预期错误并发布 Failed。
pub async fn run_turn(
    runtime: BotRuntime,
    client_msg_id: ClientMsgId,
    text: String,
    target_session: Option<SessionId>,
) {
    let at_ms = runtime.now_ms();
    let user_message = match runtime
        .conversations
        .append(&runtime.conversation, ConversationRole::User, &text, at_ms)
        .await
    {
        Ok(message) => message,
        Err(error) => {
            runtime.publish_failed(format!("保存消息失败: {error}"), error_is_retryable(&error));
            return;
        }
    };
    runtime.publish(BotEvent::Message {
        conversation: runtime.conversation.clone(),
        message: user_message.clone(),
    });
    remember_user_text(&runtime, &text, at_ms).await;

    if let Some(session_id) = target_session {
        runtime.publish(BotEvent::Decision {
            conversation: runtime.conversation.clone(),
            action: BotDecisionAction::Dispatch,
            session_id: Some(session_id.clone()),
            reason: Some("explicit_session".to_owned()),
        });
        dispatch_to(&runtime, session_id, text).await;
        return;
    }

    let binding = load_binding(&runtime).await;
    let memories = runtime
        .memory
        .recall(
            &MemoryScope::Conversation {
                conversation: runtime.conversation.clone(),
            },
            &text,
            5,
        )
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "bot memory recall failed; continuing without memory");
            Vec::new()
        });
    let sessions = match runtime.services.list_sessions().await {
        Ok(sessions) => sessions,
        Err(error) => {
            runtime.publish_failed(format!("读取会话目录失败: {error}"), false);
            return;
        }
    };
    let history = match runtime
        .conversations
        .recent(&runtime.conversation, 20)
        .await
    {
        Ok(history) => history,
        Err(error) => {
            runtime.publish_failed(
                format!("读取会话上下文失败: {error}"),
                error_is_retryable(&error),
            );
            return;
        }
    };
    let mut items = history_items(&history);
    if items.is_empty() {
        items.push(ModelItem::user(text.clone()));
    }

    let rounds = runtime.spec.effective_rounds();
    let trace_id = TraceId::generate();
    let mut last_reason = None;
    let provider = match resolve_turn_provider(runtime.providers.as_ref(), &runtime.spec.model) {
        Ok(provider) => provider,
        Err(error) => {
            runtime.publish_failed(format!("模型不可用: {error}"), false);
            return;
        }
    };
    for round in 1..=rounds {
        runtime.publish(BotEvent::Thinking {
            conversation: runtime.conversation.clone(),
            round,
        });
        let force = round == rounds;
        let request = build_request(
            &runtime.spec,
            &runtime.conversation,
            &trace_id,
            BotContextInput {
                history: &items,
                binding: binding.as_ref(),
                sessions: &sessions,
                memories: &memories,
                force,
            },
        );
        let response = match sample_once(&provider, request).await {
            Ok(response) => response,
            Err(error) => {
                runtime.publish_failed(error, true);
                return;
            }
        };
        if let Some(decision) = parse_decision(&response) {
            match decision.validate() {
                Ok(()) => {
                    execute_decision(&runtime, decision, &sessions, &text, &client_msg_id).await;
                    return;
                }
                Err(error) => {
                    last_reason = Some(format!("invalid decision: {error}"));
                }
            }
        } else {
            last_reason = Some("model did not call emit_decision".to_owned());
        }
        items.extend(response.items.iter().cloned());
    }

    let reason = last_reason.unwrap_or_else(|| "no decision".to_owned());
    let fallback = fallback_decision(&format!("round limit {rounds} reached: {reason}"));
    execute_decision(&runtime, fallback, &sessions, &text, &client_msg_id).await;
}

async fn sample_once(
    provider: &Arc<dyn ModelProvider>,
    request: ModelRequest,
) -> Result<openbot_model::ModelResponse, String> {
    let mut stream = provider
        .stream(request, CancellationToken::new())
        .await
        .map_err(|error| format!("模型请求失败: {error}"))?;
    use futures_util::StreamExt;
    while let Some(event) = stream.next().await {
        match event {
            openbot_model::ModelEvent::Completed { response } => return Ok(*response),
            openbot_model::ModelEvent::Failed { error } => {
                return Err(format!("模型流失败: {error}"));
            }
            _ => {}
        }
    }
    Err("模型流没有终态".to_owned())
}

async fn load_binding(runtime: &BotRuntime) -> Option<Binding> {
    let binding = match runtime.bindings.get(&runtime.conversation).await {
        Ok(binding) => binding,
        Err(error) => {
            runtime.publish_failed(format!("读取绑定失败: {error}"), true);
            return None;
        }
    };
    let binding = binding?;
    if binding.expires_at_ms <= runtime.now_ms() {
        let _ = runtime.bindings.remove(&runtime.conversation).await;
        return None;
    }
    Some(binding)
}

async fn execute_decision(
    runtime: &BotRuntime,
    decision: BotDecision,
    sessions: &[super::services::BotSession],
    last_user_text: &str,
    client_msg_id: &ClientMsgId,
) {
    if let Some(text) = decision
        .remember
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        let draft = MemoryDraft {
            scope: MemoryScope::Conversation {
                conversation: runtime.conversation.clone(),
            },
            text: text.to_owned(),
            provenance: MemoryProvenance {
                source: "bot_decision".to_owned(),
                conversation: Some(runtime.conversation.clone()),
                session_id: None,
                turn_id: None,
                message_id: Some(client_msg_id.clone()),
                bot_id: Some(runtime.spec.id.clone()),
                model: Some(runtime.spec.model.model.clone()),
            },
            created_at_ms: runtime.now_ms(),
            tags: Vec::new(),
        };
        match runtime.memory.write(draft).await {
            Ok(fact) => runtime.publish(BotEvent::MemoryWritten {
                conversation: runtime.conversation.clone(),
                fact_id: fact.id,
                text: fact.text,
            }),
            Err(error) => runtime.publish_failed(format!("记忆写入失败: {error}"), false),
        }
    }
    runtime.publish(BotEvent::Decision {
        conversation: runtime.conversation.clone(),
        action: decision.action,
        session_id: decision.session_id.clone(),
        reason: decision.reason.clone(),
    });
    match decision.action {
        BotDecisionAction::Reply | BotDecisionAction::Ask => {
            let text = decision.text.unwrap_or_default();
            append_bot_reply(runtime, &text).await;
        }
        BotDecisionAction::Ignore => {
            runtime.publish(BotEvent::Ignored {
                conversation: runtime.conversation.clone(),
            });
        }
        BotDecisionAction::Dispatch => {
            let Some(session_id) = decision.session_id else {
                append_bot_reply(runtime, "目标会话缺失，请重新选择。").await;
                return;
            };
            if !sessions
                .iter()
                .any(|session| session.session_id == session_id)
            {
                append_bot_reply(
                    runtime,
                    &format!("目标会话 {session_id} 不存在，请重新选择。"),
                )
                .await;
                return;
            }
            let text = decision.text.unwrap_or_else(|| last_user_text.to_owned());
            dispatch_to(runtime, session_id, text).await;
        }
        BotDecisionAction::EnsureSession => {
            let text = decision.text.unwrap_or_else(|| last_user_text.to_owned());
            let spec =
                SessionSpec::new(runtime.spec.agent.clone(), runtime.spec.session_cwd.clone());
            let session = match runtime.services.ensure_session(spec).await {
                Ok(session) => session,
                Err(error) => {
                    runtime.publish_failed(format!("创建会话失败: {error}"), false);
                    return;
                }
            };
            dispatch_to(runtime, session.session_id, text).await;
        }
    }
}

/// 旧 BotActor 以 conversation 为记忆边界；写入时机与 Profile Bot 一致：用户消息落盘后抽取。
async fn remember_user_text(runtime: &BotRuntime, text: &str, now_ms: u64) {
    for candidate in extract_turn_candidates(text) {
        if let Err(error) = runtime
            .memory
            .write(MemoryDraft {
                scope: MemoryScope::Conversation {
                    conversation: runtime.conversation.clone(),
                },
                text: candidate,
                provenance: MemoryProvenance {
                    source: "bot_turn".to_owned(),
                    conversation: Some(runtime.conversation.clone()),
                    session_id: None,
                    turn_id: None,
                    message_id: None,
                    bot_id: Some(runtime.spec.id.clone()),
                    model: Some(runtime.spec.model.model.clone()),
                },
                created_at_ms: now_ms,
                tags: Vec::new(),
            })
            .await
        {
            tracing::warn!(%error, "bot memory write failed");
        }
    }
}

async fn dispatch_to(runtime: &BotRuntime, session_id: SessionId, text: String) {
    let turn = EnqueueTurn {
        input: vec![ContentPart::Text(text.clone())],
        client_msg_id: ClientMsgId::generate(),
        trace_id: TraceId::generate(),
        mode: EnqueueMode::Queue,
        model: None,
    };
    if let Err(error) = runtime.services.dispatch(&session_id, turn).await {
        runtime.publish_failed(format!("派发失败: {error}"), false);
        return;
    }
    let now = runtime.now_ms();
    let binding = Binding {
        conversation: runtime.conversation.clone(),
        session_id: session_id.clone(),
        updated_at_ms: now,
        expires_at_ms: now.saturating_add(runtime.spec.binding_ttl_ms),
    };
    let binding_saved = match runtime.bindings.put(&binding).await {
        Ok(()) => true,
        Err(error) => {
            runtime.publish_failed(
                format!("已派发但绑定持久化失败，下一条消息可能重新路由: {error}"),
                false,
            );
            false
        }
    };
    let reply = format!("已交给会话 {session_id}。");
    append_bot_reply(runtime, &reply).await;
    runtime.publish(BotEvent::Dispatched {
        conversation: runtime.conversation.clone(),
        session_id,
        text,
        binding_saved,
    });
}

async fn append_bot_reply(runtime: &BotRuntime, text: &str) {
    let message = match runtime
        .conversations
        .append(
            &runtime.conversation,
            ConversationRole::Bot,
            text,
            runtime.now_ms(),
        )
        .await
    {
        Ok(message) => message,
        Err(error) => {
            runtime.publish_failed(format!("保存 Bot 回复失败: {error}"), true);
            return;
        }
    };
    runtime.publish(BotEvent::Message {
        conversation: runtime.conversation.clone(),
        message,
    });
    runtime.publish(BotEvent::Reply {
        conversation: runtime.conversation.clone(),
        text: text.to_owned(),
    });
}

fn error_is_retryable(error: &BotStoreError) -> bool {
    matches!(error, BotStoreError::Io(_))
}
