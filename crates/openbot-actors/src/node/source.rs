//! 远端订阅的事件源：SessionLog + EventBus。
//! 负责按 seq 读取 durable 事件并提供实时订阅；不负责批处理/重试。
//! token delta 不进入 Node 传输。

use std::sync::Arc;

use async_trait::async_trait;
use openbot_core::{EventEnvelope, SessionId, SessionStreamEvent};
use openbot_store::SessionLog;
use tokio::sync::broadcast;

use crate::bus::EventBus;

use super::peer::NodeError;

/// 事件源端口。
#[async_trait]
pub trait EventSource: Send + Sync {
    async fn read_from(
        &self,
        session: &SessionId,
        from_seq: u64,
    ) -> Result<Vec<EventEnvelope>, NodeError>;
    fn subscribe(
        &self,
        session: &SessionId,
    ) -> Result<broadcast::Receiver<SessionStreamEvent>, NodeError>;
}

/// 生产实现：SessionLog 回放 + EventBus 实况。
#[derive(Clone)]
pub struct SessionEventSource {
    log: Arc<dyn SessionLog>,
    bus: EventBus,
}

impl SessionEventSource {
    #[must_use]
    pub fn new(log: Arc<dyn SessionLog>, bus: EventBus) -> Self {
        Self { log, bus }
    }
}

#[async_trait]
impl EventSource for SessionEventSource {
    async fn read_from(
        &self,
        session: &SessionId,
        from_seq: u64,
    ) -> Result<Vec<EventEnvelope>, NodeError> {
        self.log
            .read_from(session, from_seq)
            .await
            .map_err(|error| NodeError::Internal(error.to_string()))
    }

    fn subscribe(
        &self,
        _session: &SessionId,
    ) -> Result<broadcast::Receiver<SessionStreamEvent>, NodeError> {
        Ok(self.bus.subscribe())
    }
}
