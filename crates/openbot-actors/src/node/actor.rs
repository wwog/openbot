//! NodeActor：远端节点连接状态、心跳租约、命令幂等缓存、事件批量回传。
//! 路由/网络 IO 在 task 中执行；actor handler 只做状态迁移与投递。
//! 分区是 Unreachable，不是 Dead；订阅重试直到终态被 ack 或显式取消。

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use kameo::actor::Actor;
use kameo::message::{Context, Message};
use kameo::reply::DelegatedReply;
use openbot_core::{Clock, CommandId, NodeId, SessionId, SessionStreamEvent};
use tokio::sync::{Mutex, broadcast};
use tokio_util::sync::CancellationToken;

use super::peer::{
    EventBatch, HeartbeatAck, NodeConnectionState, NodeError, NodePeer, NodeSnapshot,
    RemoteCommandAck, RemoteCommandEnvelope, SubscribeAck,
};
use super::source::EventSource;

/// 一个 NodeActor 的启动参数。
pub struct NodeInit {
    pub node_id: NodeId,
    pub peer: Arc<dyn NodePeer>,
    pub source: Arc<dyn EventSource>,
    pub clock: Arc<dyn Clock>,
    pub lease_ms: u64,
}

/// NodeActor；实际状态在共享 Runtime，handler 不做网络 await。
pub struct NodeActor {
    runtime: Arc<NodeRuntime>,
}

impl Actor for NodeActor {
    type Args = NodeInit;
    type Error = std::convert::Infallible;

    async fn on_start(
        init: Self::Args,
        _actor_ref: kameo::actor::ActorRef<Self>,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            runtime: Arc::new(NodeRuntime::new(init)),
        })
    }

    async fn on_stop(
        &mut self,
        _actor_ref: kameo::actor::WeakActorRef<Self>,
        _reason: kameo::error::ActorStopReason,
    ) -> Result<(), Self::Error> {
        self.runtime.cancel_all().await;
        Ok(())
    }
}

impl Message<Heartbeat> for NodeActor {
    type Reply = DelegatedReply<Result<NodeSnapshot, NodeError>>;

    async fn handle(
        &mut self,
        _msg: Heartbeat,
        ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let runtime = self.runtime.clone();
        let (delegated, sender) = ctx.reply_sender();
        tokio::spawn(async move {
            let result = runtime.heartbeat().await;
            if let Some(sender) = sender {
                sender.send(result);
            }
        });
        delegated
    }
}

impl Message<SubmitCommand> for NodeActor {
    type Reply = DelegatedReply<Result<RemoteCommandAck, NodeError>>;

    async fn handle(
        &mut self,
        msg: SubmitCommand,
        ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let runtime = self.runtime.clone();
        let (delegated, sender) = ctx.reply_sender();
        tokio::spawn(async move {
            let result = runtime.submit(msg.0).await;
            if let Some(sender) = sender {
                sender.send(result);
            }
        });
        delegated
    }
}

impl Message<SubscribeToSession> for NodeActor {
    type Reply = Result<SubscribeAck, NodeError>;

    async fn handle(
        &mut self,
        msg: SubscribeToSession,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.runtime.subscribe(msg.session_id, msg.from_seq).await
    }
}

impl Message<Unsubscribe> for NodeActor {
    type Reply = bool;

    async fn handle(
        &mut self,
        msg: Unsubscribe,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.runtime.unsubscribe(msg.subscription_id).await
    }
}

impl Message<NodeStatus> for NodeActor {
    type Reply = NodeSnapshot;

    async fn handle(
        &mut self,
        _msg: NodeStatus,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.runtime.snapshot().await
    }
}

/// 心跳；成功刷新 lease。
#[derive(Clone, Copy, Debug)]
pub struct Heartbeat;

/// 提交远端命令；command_id 幂等。
#[derive(Clone, Debug)]
pub struct SubmitCommand(pub RemoteCommandEnvelope);

/// 订阅本地 session 并回传给远端 sink。
#[derive(Clone, Debug)]
pub struct SubscribeToSession {
    pub session_id: SessionId,
    pub from_seq: u64,
}

/// 取消订阅。
#[derive(Clone, Copy, Debug)]
pub struct Unsubscribe {
    pub subscription_id: u64,
}

/// 查询状态。
#[derive(Clone, Copy, Debug)]
pub struct NodeStatus;

struct RuntimeState {
    connection: NodeConnectionState,
    lease_until_ms: u64,
    commands: HashMap<CommandId, RemoteCommandAck>,
    subscriptions: HashMap<u64, CancellationToken>,
    next_subscription: u64,
}

pub(crate) struct NodeRuntime {
    node_id: NodeId,
    peer: Arc<dyn NodePeer>,
    source: Arc<dyn EventSource>,
    clock: Arc<dyn Clock>,
    lease_ms: u64,
    state: Mutex<RuntimeState>,
}

impl NodeRuntime {
    fn new(init: NodeInit) -> Self {
        Self {
            node_id: init.node_id,
            peer: init.peer,
            source: init.source,
            clock: init.clock,
            lease_ms: init.lease_ms,
            state: Mutex::new(RuntimeState {
                connection: NodeConnectionState::Connecting,
                lease_until_ms: 0,
                commands: HashMap::new(),
                subscriptions: HashMap::new(),
                next_subscription: 1,
            }),
        }
    }

    async fn heartbeat(&self) -> Result<NodeSnapshot, NodeError> {
        let now = self.clock.now_ms();
        match self.peer.heartbeat(&self.node_id, now).await {
            Ok(HeartbeatAck {
                accepted,
                lease_until_ms,
            }) => {
                let mut state = self.state.lock().await;
                if accepted {
                    state.connection = NodeConnectionState::Ready;
                    state.lease_until_ms = lease_until_ms.max(now.saturating_add(self.lease_ms));
                } else {
                    state.connection = NodeConnectionState::Unreachable;
                    state.lease_until_ms = 0;
                }
                Ok(snapshot_locked(&self.node_id, &state, now))
            }
            Err(error) => {
                self.mark_unreachable().await;
                Err(error)
            }
        }
    }

    async fn submit(&self, envelope: RemoteCommandEnvelope) -> Result<RemoteCommandAck, NodeError> {
        {
            let state = self.state.lock().await;
            if let Some(cached) = state.commands.get(&envelope.command_id) {
                return Ok(cached.clone());
            }
            if !ready(&state, self.clock.now_ms()) {
                return Err(NodeError::Unreachable("node lease expired".to_owned()));
            }
        }
        match self.peer.execute(envelope.clone()).await {
            Ok(ack) => {
                let now = self.clock.now_ms();
                let mut state = self.state.lock().await;
                state.commands.insert(ack.command_id.clone(), ack.clone());
                state.connection = NodeConnectionState::Ready;
                state.lease_until_ms = now.saturating_add(self.lease_ms);
                Ok(ack)
            }
            Err(error) => {
                if error.is_unreachable() {
                    self.mark_unreachable().await;
                }
                Err(error)
            }
        }
    }

    async fn subscribe(
        self: &Arc<Self>,
        session_id: SessionId,
        from_seq: u64,
    ) -> Result<SubscribeAck, NodeError> {
        let receiver = self.source.subscribe(&session_id)?;
        let subscription_id = {
            let mut state = self.state.lock().await;
            let id = state.next_subscription;
            state.next_subscription = id.saturating_add(1);
            let cancel = CancellationToken::new();
            state.subscriptions.insert(id, cancel.clone());
            id
        };
        let cancel = {
            let state = self.state.lock().await;
            state
                .subscriptions
                .get(&subscription_id)
                .cloned()
                .ok_or_else(|| NodeError::Internal("subscription disappeared".to_owned()))?
        };
        let runtime = self.clone();
        tokio::spawn(async move {
            forward_events(
                runtime.clone(),
                session_id,
                subscription_id,
                from_seq,
                cancel,
                receiver,
            )
            .await;
            runtime.finish_subscription(subscription_id).await;
        });
        Ok(SubscribeAck { subscription_id })
    }

    async fn unsubscribe(&self, subscription_id: u64) -> bool {
        let mut state = self.state.lock().await;
        match state.subscriptions.remove(&subscription_id) {
            Some(cancel) => {
                cancel.cancel();
                true
            }
            None => false,
        }
    }

    async fn cancel_all(&self) {
        let mut state = self.state.lock().await;
        for (_, cancel) in state.subscriptions.drain() {
            cancel.cancel();
        }
    }

    async fn finish_subscription(&self, subscription_id: u64) {
        self.state
            .lock()
            .await
            .subscriptions
            .remove(&subscription_id);
    }

    async fn snapshot(&self) -> NodeSnapshot {
        let now = self.clock.now_ms();
        let state = self.state.lock().await;
        snapshot_locked(&self.node_id, &state, now)
    }

    async fn mark_unreachable(&self) {
        let mut state = self.state.lock().await;
        state.connection = NodeConnectionState::Unreachable;
        state.lease_until_ms = 0;
    }

    async fn mark_ready(&self) {
        let now = self.clock.now_ms();
        let mut state = self.state.lock().await;
        state.connection = NodeConnectionState::Ready;
        state.lease_until_ms = now.saturating_add(self.lease_ms);
    }

    async fn peer(&self) -> &Arc<dyn NodePeer> {
        &self.peer
    }

    async fn source(&self) -> &Arc<dyn EventSource> {
        &self.source
    }
}

fn ready(state: &RuntimeState, now: u64) -> bool {
    state.connection == NodeConnectionState::Ready && now < state.lease_until_ms
}

fn snapshot_locked(node_id: &NodeId, state: &RuntimeState, now: u64) -> NodeSnapshot {
    let effective = if state.connection == NodeConnectionState::Ready && now >= state.lease_until_ms
    {
        NodeConnectionState::Unreachable
    } else {
        state.connection
    };
    NodeSnapshot {
        node_id: node_id.clone(),
        state: effective,
        lease_until_ms: state.lease_until_ms,
        cached_commands: state.commands.len(),
        active_subscriptions: state.subscriptions.len(),
    }
}

async fn forward_events(
    runtime: Arc<NodeRuntime>,
    session_id: SessionId,
    subscription_id: u64,
    from_seq: u64,
    cancel: CancellationToken,
    mut receiver: broadcast::Receiver<SessionStreamEvent>,
) {
    let mut last_acked = from_seq.saturating_sub(1);
    loop {
        if cancel.is_cancelled() {
            return;
        }
        let events = match runtime
            .source()
            .await
            .read_from(&session_id, last_acked + 1)
            .await
        {
            Ok(events) => events,
            Err(error) => {
                tracing::warn!(%error, "node subscription log read failed");
                if wait_or_cancel(&cancel, Duration::from_millis(200)).await {
                    return;
                }
                continue;
            }
        };
        for chunk in events.chunks(64) {
            let Some(first) = chunk.first() else { continue };
            let Some(last) = chunk.last() else { continue };
            let terminal = chunk.iter().any(|event| event.payload.is_terminal());
            let session_archived = chunk
                .iter()
                .any(|event| matches!(event.payload, openbot_core::EventPayload::SessionArchived));
            let batch = EventBatch {
                subscription_id,
                session_id: session_id.clone(),
                from_seq: first.seq,
                to_seq: last.seq,
                events: chunk.to_vec(),
                terminal,
            };
            if !deliver_with_retry(&runtime, &batch, &cancel).await {
                return;
            }
            last_acked = batch.to_seq;
            if session_archived {
                return;
            }
        }
        loop {
            tokio::select! {
                () = cancel.cancelled() => return,
                received = receiver.recv() => match received {
                    Ok(SessionStreamEvent::Durable { event }) if event.session_id == session_id => {
                        if event.seq <= last_acked {
                            continue;
                        }
                        let terminal = event.payload.is_terminal();
                        let session_archived = matches!(
                            event.payload,
                            openbot_core::EventPayload::SessionArchived
                        );
                        let batch = EventBatch {
                            subscription_id,
                            session_id: session_id.clone(),
                            from_seq: event.seq,
                            to_seq: event.seq,
                            events: vec![*event],
                            terminal,
                        };
                        if !deliver_with_retry(&runtime, &batch, &cancel).await {
                            return;
                        }
                        last_acked = batch.to_seq;
                        if session_archived {
                            return;
                        }
                    }
                    Ok(_) => continue,
                    Err(broadcast::error::RecvError::Lagged(_)) => break,
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        }
    }
}

async fn deliver_with_retry(
    runtime: &Arc<NodeRuntime>,
    batch: &EventBatch,
    cancel: &CancellationToken,
) -> bool {
    let mut backoff = Duration::from_millis(100);
    loop {
        match runtime.peer().await.deliver(batch.clone()).await {
            Ok(_) => {
                runtime.mark_ready().await;
                return true;
            }
            Err(error) => {
                if error.is_unreachable() {
                    runtime.mark_unreachable().await;
                } else {
                    tracing::warn!(%error, "node event delivery rejected; retrying");
                }
                if wait_or_cancel(cancel, backoff).await {
                    return false;
                }
                backoff = (backoff * 2).min(Duration::from_secs(2));
            }
        }
    }
}

async fn wait_or_cancel(cancel: &CancellationToken, duration: Duration) -> bool {
    tokio::select! {
        () = cancel.cancelled() => true,
        () = tokio::time::sleep(duration) => false,
    }
}

#[cfg(test)]
#[path = "actor_test.rs"]
mod tests;
