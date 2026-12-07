//! EventSink：接收远端批量事件，按 session/seq 去重，终态只记一次。
//! 负责 ack 契约；不负责网络、重试或持久化后端。
//! 生产可替换为落盘/转发实现，保持同一 trait。

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use openbot_core::{EventEnvelope, SessionId};
use tokio::sync::Mutex;

use super::peer::{EventAck, EventBatch, NodeError};

/// 远端事件接收端口。
#[async_trait]
pub trait EventSink: Send + Sync {
    async fn deliver(&self, batch: &EventBatch) -> Result<EventAck, NodeError>;
    async fn last_seq(&self, session_id: &SessionId) -> u64;
    async fn events(&self, session_id: &SessionId) -> Vec<EventEnvelope>;
    async fn terminal_seen(&self, session_id: &SessionId) -> bool;
}

#[derive(Default)]
struct SinkState {
    last_seq: u64,
    events: Vec<EventEnvelope>,
    terminal: bool,
}

/// 进程内 EventSink；测试/单节点远端接收用。
#[derive(Default)]
pub struct MemoryEventSink {
    sessions: Mutex<HashMap<SessionId, SinkState>>,
}

impl MemoryEventSink {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn shared(self) -> Arc<dyn EventSink> {
        Arc::new(self)
    }
}

#[async_trait]
impl EventSink for MemoryEventSink {
    async fn deliver(&self, batch: &EventBatch) -> Result<EventAck, NodeError> {
        let mut sessions = self.sessions.lock().await;
        let state = sessions.entry(batch.session_id.clone()).or_default();
        for event in &batch.events {
            if event.seq <= state.last_seq {
                continue;
            }
            state.last_seq = event.seq;
            if event.payload.is_terminal() {
                state.terminal = true;
            }
            state.events.push(event.clone());
        }
        Ok(EventAck {
            subscription_id: batch.subscription_id,
            from_seq: batch.from_seq,
            to_seq: batch.to_seq,
        })
    }

    async fn last_seq(&self, session_id: &SessionId) -> u64 {
        self.sessions
            .lock()
            .await
            .get(session_id)
            .map_or(0, |state| state.last_seq)
    }

    async fn events(&self, session_id: &SessionId) -> Vec<EventEnvelope> {
        self.sessions
            .lock()
            .await
            .get(session_id)
            .map_or_else(Vec::new, |state| state.events.clone())
    }

    async fn terminal_seen(&self, session_id: &SessionId) -> bool {
        self.sessions
            .lock()
            .await
            .get(session_id)
            .is_some_and(|state| state.terminal)
    }
}

#[cfg(test)]
#[path = "sink_test.rs"]
mod tests;
