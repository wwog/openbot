//! 本地/远端统一的 session 命令句柄。
//! 网关/A2A 只依赖此枚举；本地走 ActorRef，远端走 NodePeer 代理。
//! 不改变 SessionActor 的单一写入点语义；远端写入由远端 SessionActor 负责。

use kameo::actor::ActorRef;
use openbot_core::{ApprovalDecision, ApprovalId, CancelReason, ModelRef, TurnId};

use crate::node::RemoteSessionClient;
use crate::session::{
    Accepted, CancelAck, EnqueueRejected, EnqueueReply, EnqueueTurn, QueryRequest, ResolveAck,
    ResolveRequest, SessionActor, SessionCommandError, SessionSnapshot,
};

/// session 命令错误；网关/A2A 映射到协议错误。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SessionHandleError {
    #[error(transparent)]
    EnqueueRejected(#[from] EnqueueRejected),
    #[error(transparent)]
    Command(#[from] SessionCommandError),
    #[error("remote session error: {0}")]
    Remote(String),
    #[error("session unavailable: {0}")]
    Unavailable(String),
}

/// 本地或远端 session 的命令句柄。
#[derive(Clone)]
pub enum SessionHandle {
    Local(ActorRef<SessionActor>),
    Remote(RemoteSessionClient),
}

impl SessionHandle {
    #[must_use]
    pub fn is_remote(&self) -> bool {
        matches!(self, Self::Remote(_))
    }

    pub async fn enqueue(&self, turn: EnqueueTurn) -> Result<Accepted, SessionHandleError> {
        match self {
            Self::Local(actor) => {
                let reply: EnqueueReply = actor
                    .ask(turn)
                    .await
                    .map_err(|error| SessionHandleError::Unavailable(error.to_string()))?;
                reply.result.map_err(SessionHandleError::EnqueueRejected)
            }
            Self::Remote(client) => match client.enqueue(turn).await {
                Ok(crate::node::RemoteEnqueueOutcome::Accepted { accepted }) => Ok(accepted),
                Ok(crate::node::RemoteEnqueueOutcome::Rejected { rejected }) => {
                    Err(SessionHandleError::EnqueueRejected(rejected))
                }
                Err(error) => Err(SessionHandleError::Remote(error.to_string())),
            },
        }
    }

    pub async fn cancel(
        &self,
        turn_id: Option<TurnId>,
        reason: Option<CancelReason>,
    ) -> Result<CancelAck, SessionHandleError> {
        match self {
            Self::Local(actor) => actor
                .ask(crate::session::CancelRequest { turn_id, reason })
                .await
                .map_err(|error| SessionHandleError::Unavailable(error.to_string())),
            Self::Remote(client) => client
                .cancel(turn_id, reason)
                .await
                .map_err(|error| SessionHandleError::Remote(error.to_string())),
        }
    }

    pub async fn resolve_approval(
        &self,
        approval_id: ApprovalId,
        decision: ApprovalDecision,
        reason: Option<String>,
    ) -> Result<ResolveAck, SessionHandleError> {
        match self {
            Self::Local(actor) => {
                let reply = actor
                    .ask(ResolveRequest {
                        approval_id,
                        decision,
                        reason,
                    })
                    .await
                    .map_err(|error| SessionHandleError::Unavailable(error.to_string()))?;
                reply.result.map_err(SessionHandleError::Command)
            }
            Self::Remote(client) => client
                .resolve_approval(approval_id, decision, reason)
                .await
                .map_err(|error| SessionHandleError::Remote(error.to_string())),
        }
    }

    pub async fn set_model(&self, model: ModelRef) -> Result<ModelRef, SessionHandleError> {
        match self {
            Self::Local(actor) => {
                let reply = actor
                    .ask(crate::session::SetSessionModel { model })
                    .await
                    .map_err(|error| SessionHandleError::Unavailable(error.to_string()))?;
                reply.result.map_err(SessionHandleError::Command)
            }
            Self::Remote(_) => Err(SessionHandleError::Remote(
                "remote sessions do not support model switching yet".to_owned(),
            )),
        }
    }

    pub async fn query(&self) -> Result<SessionSnapshot, SessionHandleError> {
        match self {
            Self::Local(actor) => actor
                .ask(QueryRequest)
                .await
                .map_err(|error| SessionHandleError::Unavailable(error.to_string())),
            Self::Remote(client) => client
                .query()
                .await
                .map_err(|error| SessionHandleError::Remote(error.to_string())),
        }
    }
}

impl std::fmt::Debug for SessionHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Local(actor) => f.debug_tuple("Local").field(actor).finish(),
            Self::Remote(client) => f.debug_tuple("Remote").field(client).finish(),
        }
    }
}
