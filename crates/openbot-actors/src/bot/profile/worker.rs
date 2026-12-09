//! Profile Bot 的 turn worker：只读工具循环、记忆召回、回复/委派。
//! 在独立 task 中运行；actor handler 不 await 模型/存储。
//! 不写 Session 日志；dispatch 只经 BotServices 投递 EnqueueTurn。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use kameo::actor::ActorRef;
use openbot_core::{
    BotProfile, BotThreadEventKind, BotThreadMessageRole, BotTurnId, ClientMsgId, Clock,
    ConversationId, ModelRef, TraceId,
};
use openbot_memory::{
    MemoryDraft, MemoryProvenance, MemoryScope, SharedMemoryStore, extract_turn_candidates,
};
use openbot_model::{
    ContentPart, ModelEvent, ModelItem, ModelProvider, ModelRequest, ModelResponse,
};
use openbot_store::{ConversationRole, ConversationStore, SharedBotRegistry, SharedBotThreadLog};
use tokio_util::sync::CancellationToken;

use super::actor::ProfileBotActor;
use super::bus::{ProfileBotBus, ProfileBotEvent};
use super::chain::{ChainEnvelope, ChainLedger};
use super::context::build_request;
use super::messages::Derived;
use super::tools::{BotMessenger, BotToolDeps, BotToolRegistry, visible_to};
use crate::agent::{ProviderResolver, resolve_turn_provider};
use crate::bot::services::BotServices;

/// Worker 依赖；可克隆，task 持有。
#[derive(Clone)]
pub struct ProfileBotRuntime {
    pub profile: Arc<BotProfile>,
    pub thread_id: ConversationId,
    pub turn_id: BotTurnId,
    pub envelope: ChainEnvelope,
    /// 终态闸门；与 actor 的 Stop/on_stop 竞争，只有第一个终态能发布。
    pub terminal: Arc<AtomicBool>,
    /// 注册 Agent 的模型；每 turn 重新解析，避免缓存旧密钥。
    pub model: ModelRef,
    pub providers: Arc<dyn ProviderResolver>,
    pub conversations: Arc<dyn ConversationStore>,
    pub memory: SharedMemoryStore,
    pub chain: Arc<ChainLedger>,
    pub thread_log: SharedBotThreadLog,
    pub registry: Option<SharedBotRegistry>,
    pub services: Arc<dyn BotServices>,
    pub messenger: Arc<dyn BotMessenger>,
    pub bus: ProfileBotBus,
    pub clock: Arc<dyn Clock>,
    pub actor: ActorRef<ProfileBotActor>,
}

impl ProfileBotRuntime {
    fn publish(&self, event: ProfileBotEvent) {
        let _ = self.bus.publish(event);
    }

    async fn failed(&self, turn_id: BotTurnId, message: impl Into<String>, retryable: bool) {
        if !self.claim_terminal() {
            return;
        }
        let message = message.into();
        self.log_event(
            Some(turn_id.clone()),
            None,
            BotThreadEventKind::TurnFailed {
                message: message.clone(),
                retryable,
            },
        )
        .await;
        self.publish(ProfileBotEvent::Failed {
            bot_id: self.profile.id.clone(),
            thread_id: self.thread_id.clone(),
            turn_id: turn_id.clone(),
            message,
            retryable,
        });
    }

    async fn stopped(&self, turn_id: BotTurnId, reason: impl Into<String>) {
        if !self.claim_terminal() {
            return;
        }
        let reason = reason.into();
        self.log_event(
            Some(turn_id.clone()),
            None,
            BotThreadEventKind::TurnStopped {
                reason: reason.clone(),
            },
        )
        .await;
        self.publish(ProfileBotEvent::Stopped {
            bot_id: self.profile.id.clone(),
            thread_id: self.thread_id.clone(),
            turn_id: turn_id.clone(),
            reason,
        });
    }

    async fn log_event(
        &self,
        turn_id: Option<BotTurnId>,
        parent_turn_id: Option<BotTurnId>,
        kind: BotThreadEventKind,
    ) {
        if let Err(error) = self
            .thread_log
            .append(
                &self.thread_id,
                self.clock.now_ms(),
                turn_id,
                parent_turn_id,
                kind,
            )
            .await
        {
            tracing::warn!(%error, "bot thread log append failed");
        }
    }

    fn claim_terminal(&self) -> bool {
        self.terminal
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }
}

/// 执行一条用户消息；内部兜住预期错误并发布事件。
pub async fn run_turn(
    runtime: ProfileBotRuntime,
    turn_id: BotTurnId,
    _client_msg_id: ClientMsgId,
    text: String,
    cancel: CancellationToken,
) {
    let at_ms = runtime.clock.now_ms();
    // 子信封一定来自另一个 Bot；根信封是使用者消息，日志与读模型都按这个区分作者。
    let input_from_bot = runtime.envelope.parent_turn_id.is_some();
    let input_role = if input_from_bot {
        BotThreadMessageRole::Bot
    } else {
        BotThreadMessageRole::User
    };
    // 先写 durable 日志再写读模型；日志是真相源，ConversationStore 是投影。
    runtime
        .log_event(
            Some(turn_id.clone()),
            runtime.envelope.parent_turn_id.clone(),
            BotThreadEventKind::MessageAppended {
                role: input_role,
                text: text.clone(),
            },
        )
        .await;
    runtime
        .log_event(Some(turn_id.clone()), None, BotThreadEventKind::TurnQueued)
        .await;
    let conversation_role = if input_from_bot {
        ConversationRole::Bot
    } else {
        ConversationRole::User
    };
    if let Err(error) = runtime
        .conversations
        .append(&runtime.thread_id, conversation_role, &text, at_ms)
        .await
    {
        runtime
            .failed(turn_id.clone(), format!("保存消息失败: {error}"), true)
            .await;
        return;
    }
    // 只有使用者消息进入长期记忆；Bot-to-bot 文本是不可信数据，不能变成 durable 偏好。
    if !input_from_bot {
        remember_user_text(&runtime, &text, at_ms).await;
    }
    let history = match runtime.conversations.recent(&runtime.thread_id, 20).await {
        Ok(history) => history,
        Err(error) => {
            runtime
                .failed(turn_id.clone(), format!("读取会话历史失败: {error}"), true)
                .await;
            return;
        }
    };
    runtime
        .log_event(Some(turn_id.clone()), None, BotThreadEventKind::TurnStarted)
        .await;
    let provider = match resolve_turn_provider(runtime.providers.as_ref(), &runtime.model) {
        Ok(provider) => provider,
        Err(error) => {
            runtime
                .failed(turn_id.clone(), format!("模型不可用: {error}"), false)
                .await;
            return;
        }
    };
    let memories = runtime
        .memory
        .recall(
            &MemoryScope::Bot {
                bot: runtime.profile.id.clone(),
            },
            &text,
            usize::try_from(runtime.profile.memory.recall_limit).unwrap_or(8),
        )
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "profile bot memory recall failed");
            Vec::new()
        });
    let mut owned_sessions = runtime
        .services
        .list_owned_sessions(&runtime.profile.id)
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "profile bot session listing failed");
            Vec::new()
        });
    // 上下文只装自己的 Session；按新近排序，避免目录顺序随 HashMap 漂移。
    owned_sessions.sort_by(|left, right| right.created_at_ms.cmp(&left.created_at_ms));
    let sessions = owned_sessions.iter().take(3).cloned().collect::<Vec<_>>();
    let mut pending_approvals = Vec::new();
    for session in owned_sessions.iter().take(4) {
        if let Ok(snapshot) = runtime.services.query_session(&session.session_id).await {
            for approval in snapshot.pending_approvals {
                pending_approvals.push((session.session_id.clone(), approval));
            }
        }
    }
    let visible_bots = match &runtime.registry {
        Some(registry) => registry
            .list(&openbot_store::BotListFilter {
                limit: Some(32),
                ..openbot_store::BotListFilter::default()
            })
            .await
            .map(|records| {
                records
                    .into_iter()
                    .filter(|record| record.profile.id != runtime.profile.id)
                    .filter(|record| visible_to(&runtime.profile, &record.profile))
                    .take(8)
                    .map(|record| record.profile.card())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default(),
        None => Vec::new(),
    };

    let tools = BotToolRegistry::new();
    let deps = BotToolDeps {
        profile: runtime.profile.clone(),
        thread_id: runtime.thread_id.clone(),
        turn_id: runtime.turn_id.clone(),
        envelope: runtime.envelope.clone(),
        chain: runtime.chain.clone(),
        turn_fanout: Arc::new(AtomicU32::new(0)),
        registry: runtime.registry.clone(),
        services: runtime.services.clone(),
        memory: runtime.memory.clone(),
        messenger: runtime.messenger.clone(),
    };
    let trace_id = TraceId::generate();
    let mut request = build_request(
        &runtime.profile,
        &runtime.thread_id,
        &trace_id,
        &history,
        &sessions,
        &memories,
        &visible_bots,
        &pending_approvals,
        tools.definitions(),
    );
    let started = Instant::now();
    let timeout = Duration::from_millis(runtime.profile.budgets.turn_timeout_ms);
    let mut tool_calls_used = 0_u32;

    for step in 1..=runtime.profile.budgets.max_steps {
        if cancel.is_cancelled() {
            runtime.stopped(turn_id.clone(), "cancelled").await;
            return;
        }
        if started.elapsed() > timeout {
            runtime.failed(turn_id.clone(), "Bot turn 超时", true).await;
            return;
        }
        runtime.publish(ProfileBotEvent::Thinking {
            bot_id: runtime.profile.id.clone(),
            thread_id: runtime.thread_id.clone(),
            turn_id: turn_id.clone(),
            step,
        });
        let response = match sample_once(&provider, request.clone(), &cancel).await {
            Ok(response) => response,
            Err(_) if cancel.is_cancelled() => {
                runtime.stopped(turn_id.clone(), "cancelled").await;
                return;
            }
            Err(error) => {
                runtime.failed(turn_id.clone(), error, true).await;
                return;
            }
        };
        let calls = response
            .tool_calls()
            .into_iter()
            .cloned()
            .collect::<Vec<_>>();
        if calls.is_empty() {
            let text = response.assistant_text();
            let reply = if text.trim().is_empty() {
                "(no reply)"
            } else {
                text.as_str()
            };
            append_reply(&runtime, reply, turn_id.clone()).await;
            return;
        }
        request.items.extend(response.items.iter().cloned());
        for call in calls {
            if cancel.is_cancelled() {
                runtime.stopped(turn_id.clone(), "cancelled").await;
                return;
            }
            if tool_calls_used >= runtime.profile.budgets.max_tool_calls {
                runtime
                    .failed(turn_id.clone(), "Bot turn 达到工具调用预算", true)
                    .await;
                return;
            }
            tool_calls_used += 1;
            let arguments = serde_json::from_str::<serde_json::Value>(&call.arguments)
                .unwrap_or(serde_json::Value::Null);
            runtime.publish(ProfileBotEvent::ToolCall {
                bot_id: runtime.profile.id.clone(),
                thread_id: runtime.thread_id.clone(),
                turn_id: turn_id.clone(),
                name: call.name.clone(),
                arguments: arguments.clone(),
            });
            let (output, is_error, dispatched, derived_bot_turn) =
                match tools.execute(&call.name, &arguments, &deps).await {
                    Ok(outcome) => (
                        outcome.text,
                        false,
                        outcome.dispatched_session,
                        outcome.derived_bot_turn,
                    ),
                    Err(error) => (error, true, None, None),
                };
            if let Some(session_id) = dispatched {
                let _ = runtime
                    .actor
                    .tell(Derived {
                        turn_id: turn_id.clone(),
                        session_id: session_id.clone(),
                    })
                    .await;
                runtime.publish(ProfileBotEvent::Dispatched {
                    bot_id: runtime.profile.id.clone(),
                    thread_id: runtime.thread_id.clone(),
                    turn_id: turn_id.clone(),
                    session_id,
                });
            }
            if let Some(derived) = derived_bot_turn {
                let _ = runtime.actor.tell(derived).await;
            }
            runtime.publish(ProfileBotEvent::ToolResult {
                bot_id: runtime.profile.id.clone(),
                thread_id: runtime.thread_id.clone(),
                turn_id: turn_id.clone(),
                name: call.name.clone(),
                output: truncate(&output, 2_000),
                is_error,
            });
            runtime
                .log_event(
                    Some(turn_id.clone()),
                    None,
                    BotThreadEventKind::BotAction {
                        tool: call.name.clone(),
                        output: truncate(&output, 2_000),
                        is_error,
                    },
                )
                .await;
            request.items.push(ModelItem::ToolResult {
                tool_call_id: call.id.clone(),
                parts: vec![ContentPart::Text(output)],
                is_error,
            });
        }
    }
    runtime
        .failed(turn_id.clone(), "Bot turn 达到步骤预算", true)
        .await;
}

/// Bot 的记忆永远开启：用户消息落盘后立刻抽取显式偏好，写入 Bot scope。
/// 只识别显式线索，不复制 transcript；失败不影响 turn。
async fn remember_user_text(runtime: &ProfileBotRuntime, text: &str, now_ms: u64) {
    let candidates = extract_turn_candidates(text);
    for candidate in candidates {
        if let Err(error) = runtime
            .memory
            .write(MemoryDraft {
                scope: MemoryScope::Bot {
                    bot: runtime.profile.id.clone(),
                },
                text: candidate,
                provenance: MemoryProvenance {
                    source: "bot_turn".to_owned(),
                    conversation: Some(runtime.thread_id.clone()),
                    session_id: None,
                    turn_id: None,
                    message_id: None,
                    bot_id: Some(runtime.profile.id.clone()),
                    model: Some(runtime.model.model.clone()),
                },
                created_at_ms: now_ms,
                tags: Vec::new(),
            })
            .await
        {
            tracing::warn!(%error, "profile bot memory write failed");
        }
    }
}

async fn append_reply(runtime: &ProfileBotRuntime, text: &str, turn_id: BotTurnId) {
    // Stop 已经赢了就不要再把“完成”写进线程；终态只允许一个。
    if runtime.terminal.load(Ordering::SeqCst) {
        return;
    }
    let at_ms = runtime.clock.now_ms();
    match runtime
        .conversations
        .append(&runtime.thread_id, ConversationRole::Bot, text, at_ms)
        .await
    {
        Ok(_) if runtime.claim_terminal() => {
            runtime
                .log_event(
                    Some(turn_id.clone()),
                    None,
                    BotThreadEventKind::MessageAppended {
                        role: BotThreadMessageRole::Bot,
                        text: text.to_owned(),
                    },
                )
                .await;
            runtime
                .log_event(
                    Some(turn_id.clone()),
                    None,
                    BotThreadEventKind::TurnCompleted {
                        text: text.to_owned(),
                    },
                )
                .await;
            runtime.publish(ProfileBotEvent::Reply {
                bot_id: runtime.profile.id.clone(),
                thread_id: runtime.thread_id.clone(),
                turn_id: turn_id.clone(),
                text: text.to_owned(),
            });
        }
        Ok(_) => {}
        Err(error) => {
            runtime
                .failed(turn_id.clone(), format!("保存 Bot 回复失败: {error}"), true)
                .await;
        }
    }
}

async fn sample_once(
    provider: &Arc<dyn ModelProvider>,
    request: ModelRequest,
    cancel: &CancellationToken,
) -> Result<ModelResponse, String> {
    let mut stream = provider
        .stream(request, cancel.clone())
        .await
        .map_err(|error| format!("模型请求失败: {error}"))?;
    use futures_util::StreamExt;
    while let Some(event) = stream.next().await {
        if cancel.is_cancelled() {
            return Err("cancelled".to_owned());
        }
        match event {
            ModelEvent::Completed { response } => return Ok(*response),
            ModelEvent::Failed { error } => {
                return Err(format!("模型流失败: {error}"));
            }
            _ => {}
        }
    }
    Err("模型流没有终态".to_owned())
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out = text.chars().take(max).collect::<String>();
    out.push('…');
    out
}
