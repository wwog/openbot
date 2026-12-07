//! 会话事件总线：durable 事件由 writer 发布，ephemeral delta 由 worker 发布。
//! 有界 broadcast；慢订阅者收到 Lagged，由 SSE 端断开并按 seq 回放。
//! 不负责持久化、seq 分配或过滤；订阅者自己按 session_id 过滤。

use openbot_core::{EphemeralEvent, EventEnvelope, SessionStreamEvent};
use tokio::sync::broadcast;

/// 默认容量；只缓冲实时事件，终态不会依赖这里不丢。
pub const DEFAULT_BUS_CAPACITY: usize = 1024;

/// 广播总线；克隆成本低。
#[derive(Clone, Debug)]
pub struct EventBus {
    tx: broadcast::Sender<SessionStreamEvent>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new(DEFAULT_BUS_CAPACITY)
    }
}

impl EventBus {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        let (tx, _) = broadcast::channel(capacity.max(16));
        Self { tx }
    }

    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<SessionStreamEvent> {
        self.tx.subscribe()
    }

    /// 发布 durable 事件；没有订阅者时返回 false，不影响落盘。
    pub fn publish_durable(&self, envelope: EventEnvelope) -> bool {
        self.tx
            .send(SessionStreamEvent::Durable {
                event: Box::new(envelope),
            })
            .is_ok()
    }

    /// 发布 ephemeral 事件；允许丢弃（慢订阅者）。
    pub fn publish_ephemeral(&self, event: EphemeralEvent) -> bool {
        self.tx
            .send(SessionStreamEvent::Ephemeral { event })
            .is_ok()
    }

    #[must_use]
    pub fn subscriber_count(&self) -> usize {
        self.tx.receiver_count()
    }
}

#[cfg(test)]
#[path = "bus_test.rs"]
mod tests;
