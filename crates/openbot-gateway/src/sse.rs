//! SSE 投影：先按 seq 回放 durable，再切实时总线；慢订阅者断开并回放。
//! durable 事件用 `id=seq`，ephemeral 不带 id；lagged 事件提示客户端重连。
//! 不持有业务状态；不把 token 落盘或写日志。

use std::convert::Infallible;
use std::pin::Pin;
use std::sync::Arc;

use axum::response::sse::Event;
use futures_util::{Stream, StreamExt, stream};
use openbot_actors::bot::profile::{ProfileBotBus, ProfileBotEvent};
use openbot_actors::bot::{BotBus, BotEvent};
use openbot_actors::bus::EventBus;
use openbot_core::{
    BotId, ConversationId, EventEnvelope, SessionId, SessionStreamEvent, TurnState,
};
use openbot_store::SessionLog;
use serde_json::json;
use tokio::sync::broadcast;

use crate::error::ApiError;

/// SSE 事件流；`Err` 只可能来自建流前（读日志失败）。
pub type EventStream = Pin<Box<dyn Stream<Item = Result<Event, Infallible>> + Send>>;

/// 构造某 session 的事件流；`from_seq` 是客户端最后确认的 seq。
pub async fn session_stream(
    log: Arc<dyn SessionLog>,
    bus: EventBus,
    session: SessionId,
    from_seq: u64,
) -> Result<EventStream, ApiError> {
    // 先订阅再读历史，避免 replay 与 live 之间漏事件。
    let rx = bus.subscribe();
    let replay = log
        .read_from(&session, from_seq.saturating_add(1))
        .await
        .map_err(|error| ApiError::internal(format!("读取会话事件失败: {error}")))?;
    let last_seq = replay.last().map_or(from_seq, |event| event.seq);
    let replay_stream = stream::iter(
        replay
            .into_iter()
            .map(|event| Ok::<Event, Infallible>(durable_event(event))),
    );
    let live = stream::unfold(
        LiveState {
            rx,
            session,
            last_seq,
            done: false,
        },
        next_live,
    );
    Ok(Box::pin(replay_stream.chain(live)))
}

/// Bot 事件流：只转发同一 conversation 的 BotEvent，无回放。
#[must_use]
pub fn bot_stream(bus: BotBus, conversation: ConversationId) -> EventStream {
    let live = stream::unfold(
        BotLive {
            rx: bus.subscribe(),
            conversation,
            done: false,
        },
        next_bot,
    );
    Box::pin(live)
}

/// Profile Bot 事件流：按 `(bot_id, thread_id)` 过滤，无回放。
#[must_use]
pub fn profile_bot_stream(
    bus: ProfileBotBus,
    bot_id: BotId,
    thread_id: ConversationId,
) -> EventStream {
    let live = stream::unfold(
        ProfileLive {
            rx: bus.subscribe(),
            bot_id,
            thread_id,
            done: false,
        },
        next_profile_bot,
    );
    Box::pin(live)
}

struct ProfileLive {
    rx: broadcast::Receiver<ProfileBotEvent>,
    bot_id: BotId,
    thread_id: ConversationId,
    done: bool,
}

async fn next_profile_bot(
    mut state: ProfileLive,
) -> Option<(Result<Event, Infallible>, ProfileLive)> {
    if state.done {
        return None;
    }
    loop {
        match state.rx.recv().await {
            Ok(event)
                if event.bot_id() == &state.bot_id && event.thread_id() == &state.thread_id =>
            {
                return Some((
                    Ok(Event::default().event("bot_profile").data(encode(&event))),
                    state,
                ));
            }
            Ok(_) => continue,
            Err(broadcast::error::RecvError::Lagged(skipped)) => {
                let event = Event::default()
                    .event("lagged")
                    .data(json!({ "skipped": skipped }).to_string());
                state.done = true;
                return Some((Ok(event), state));
            }
            Err(broadcast::error::RecvError::Closed) => return None,
        }
    }
}

struct BotLive {
    rx: broadcast::Receiver<BotEvent>,
    conversation: ConversationId,
    done: bool,
}

async fn next_bot(mut state: BotLive) -> Option<(Result<Event, Infallible>, BotLive)> {
    if state.done {
        return None;
    }
    loop {
        match state.rx.recv().await {
            Ok(event) if event.conversation() == &state.conversation => {
                return Some((
                    Ok(Event::default().event("bot").data(encode(&event))),
                    state,
                ));
            }
            Ok(_) => continue,
            Err(broadcast::error::RecvError::Lagged(skipped)) => {
                let event = Event::default()
                    .event("lagged")
                    .data(json!({ "skipped": skipped }).to_string());
                state.done = true;
                return Some((Ok(event), state));
            }
            Err(broadcast::error::RecvError::Closed) => return None,
        }
    }
}

struct LiveState {
    rx: broadcast::Receiver<SessionStreamEvent>,
    session: SessionId,
    last_seq: u64,
    done: bool,
}

async fn next_live(mut state: LiveState) -> Option<(Result<Event, Infallible>, LiveState)> {
    if state.done {
        return None;
    }
    loop {
        match state.rx.recv().await {
            Ok(SessionStreamEvent::Durable { event }) => {
                if event.session_id != state.session {
                    continue;
                }
                if event.seq <= state.last_seq {
                    continue;
                }
                if event.seq != state.last_seq.saturating_add(1) {
                    // seq 跳变说明中间有事件没送达；断开让客户端带 Last-Event-ID 重连。
                    state.done = true;
                    return Some((Ok(lagged_event(state.last_seq)), state));
                }
                state.last_seq = event.seq;
                return Some((Ok(durable_event(*event)), state));
            }
            Ok(SessionStreamEvent::Ephemeral { event }) => {
                if event.session_id() != &state.session {
                    continue;
                }
                return Some((Ok(ephemeral_event(&event)), state));
            }
            Err(broadcast::error::RecvError::Lagged(skipped)) => {
                let last = state.last_seq;
                let event = Event::default()
                    .event("lagged")
                    .data(json!({ "last_event_id": last, "skipped": skipped }).to_string());
                state.done = true;
                return Some((Ok(event), state));
            }
            Err(broadcast::error::RecvError::Closed) => return None,
        }
    }
}

fn durable_event(event: EventEnvelope) -> Event {
    Event::default()
        .id(event.seq.to_string())
        .event("durable")
        .data(encode(&event))
}

fn ephemeral_event(event: &openbot_core::EphemeralEvent) -> Event {
    Event::default().event("ephemeral").data(encode(event))
}

fn lagged_event(last_seq: u64) -> Event {
    Event::default()
        .event("lagged")
        .data(json!({ "last_event_id": last_seq }).to_string())
}

fn encode<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|error| {
        tracing::error!(%error, "failed to serialize SSE event");
        json!({ "type": "serialization_error" }).to_string()
    })
}

/// 判断是否是可取消状态；UI 用同一个判断。
#[must_use]
pub fn is_cancellable(state: TurnState) -> bool {
    !state.is_terminal()
}

#[cfg(test)]
#[path = "sse_test.rs"]
mod tests;
