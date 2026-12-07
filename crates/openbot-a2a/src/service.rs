//! A2A 服务：SendMessage/GetTask/CancelTask 与 task↔turn 状态投影。
//! contextId=SessionId，taskId=TurnId；messageId 通过 TaskStore 幂等。
//! 不执行模型/工具；幂等与状态最终以 SessionLog 为准。

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use kameo::actor::ActorRef;
use openbot_actors::bus::EventBus;
use openbot_actors::session::{
    CancelRequest, EnqueueMode, EnqueueRejected, EnqueueTurn, ResolveRequest,
};
use openbot_actors::supervisor::{
    EnsureSession, GetSessionHandle, SupervisorActor, SupervisorError,
};
use openbot_core::{
    AgentRef, ApprovalDecision, ApprovalId, CancelReason, ClientMsgId, Clock, SessionId,
    SessionSpec, TraceId, TurnId,
};
use openbot_model::ContentPart;
use openbot_store::SessionLog;
use serde::Deserialize;
use serde_json::Value;

use crate::card::AgentCard;
use crate::jsonrpc::{JsonRpcError, JsonRpcRequest, JsonRpcResponse, codes};
use crate::store::{SharedTaskStore, TaskRecord};
use crate::task::{A2aMessage, A2aTask, TaskState};

mod status;
pub(crate) mod stream;

use self::status::DerivedTask;

/// SendMessage 参数。
#[derive(Clone, Debug, Deserialize)]
pub struct SendMessageParams {
    pub message: A2aMessage,
    #[serde(default)]
    pub configuration: Option<Value>,
    #[serde(default)]
    pub metadata: Option<Value>,
}

/// INPUT_REQUIRED 续接消息里的审批决定。
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApprovalResolution {
    approval_id: String,
    decision: ApprovalDecision,
    #[serde(default)]
    reason: Option<String>,
}

/// GetTask/CancelTask 参数；同时接受 id 与 taskId。
#[derive(Clone, Debug, Deserialize)]
pub struct GetTaskParams {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default, rename = "taskId")]
    pub task_id: Option<String>,
}

impl GetTaskParams {
    pub(crate) fn task_id_value(&self) -> Result<TurnId, A2aError> {
        self.id
            .as_deref()
            .or(self.task_id.as_deref())
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(TurnId::from_string)
            .ok_or_else(|| A2aError::invalid_params("id or taskId is required"))
    }
}

/// A2A 错误；携带 JSON-RPC code。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct A2aError {
    pub code: i64,
    pub message: String,
    pub data: Option<Value>,
}

impl A2aError {
    #[must_use]
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    #[must_use]
    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(codes::INVALID_PARAMS, message)
    }

    #[must_use]
    pub fn task_not_found(task_id: &TurnId) -> Self {
        Self::new(codes::TASK_NOT_FOUND, format!("task {task_id} not found"))
    }

    #[must_use]
    pub fn session_not_found(session_id: &SessionId) -> Self {
        Self::new(
            codes::SESSION_NOT_FOUND,
            format!("session {session_id} not found"),
        )
    }

    #[must_use]
    pub fn rejected(message: impl Into<String>) -> Self {
        Self::new(codes::TASK_REJECTED, message)
    }

    #[must_use]
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(codes::INTERNAL_ERROR, message)
    }

    #[must_use]
    pub fn with_data(mut self, data: Value) -> Self {
        self.data = Some(data);
        self
    }
}

impl From<A2aError> for JsonRpcError {
    fn from(error: A2aError) -> Self {
        Self {
            code: error.code,
            message: error.message,
            data: error.data,
        }
    }
}

/// A2A 服务；克隆成本低。
#[derive(Clone)]
pub struct A2aService {
    supervisor: ActorRef<SupervisorActor>,
    log: Arc<dyn SessionLog>,
    bus: EventBus,
    tasks: SharedTaskStore,
    clock: Arc<dyn Clock>,
    default_agent: AgentRef,
    default_cwd: PathBuf,
    card: AgentCard,
}

impl A2aService {
    /// 构造服务；依赖都是组合根注入的固定端口，拆 builder 反而更长。
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        supervisor: ActorRef<SupervisorActor>,
        log: Arc<dyn SessionLog>,
        bus: EventBus,
        tasks: SharedTaskStore,
        clock: Arc<dyn Clock>,
        default_agent: AgentRef,
        default_cwd: PathBuf,
        card: AgentCard,
    ) -> Self {
        Self {
            supervisor,
            log,
            bus,
            tasks,
            clock,
            default_agent,
            default_cwd,
            card,
        }
    }

    #[must_use]
    pub fn card(&self) -> &AgentCard {
        &self.card
    }

    #[must_use]
    pub fn tasks(&self) -> &SharedTaskStore {
        &self.tasks
    }

    /// SendMessage：幂等创建 task/turn；带 taskId 时续接 INPUT_REQUIRED 任务。
    pub async fn send_message(&self, params: SendMessageParams) -> Result<A2aTask, A2aError> {
        if params.message.role != "user" {
            return Err(A2aError::invalid_params("message.role must be user"));
        }
        let message_id = params.message.message_id.trim();
        if message_id.is_empty() {
            return Err(A2aError::invalid_params("message.messageId is required"));
        }
        let message_id = ClientMsgId::from_string(message_id);
        if let Some(existing) = self
            .tasks
            .get_by_message(&message_id)
            .await
            .map_err(|error| A2aError::internal(error.to_string()))?
        {
            return self.get_task(&existing.task_id).await;
        }
        if let Some(task_id) = params.message.task_id.clone() {
            return self.continue_task(params, task_id, message_id).await;
        }
        let text = params
            .message
            .text_content()
            .filter(|text| !text.trim().is_empty())
            .ok_or_else(|| {
                A2aError::invalid_params("message must contain at least one text part")
            })?;

        let (session_id, handle) = if let Some(context_id) = &params.message.context_id {
            let handle = self
                .supervisor
                .ask(GetSessionHandle {
                    session_id: context_id.clone(),
                })
                .await
                .map_err(|error| A2aError::internal(error.to_string()))?
                .ok_or_else(|| A2aError::session_not_found(context_id))?;
            (context_id.clone(), handle)
        } else {
            let spec = SessionSpec::new(self.default_agent.clone(), self.default_cwd.clone())
                .with_client_key(format!("a2a:{message_id}"));
            let reply = self
                .supervisor
                .ask(EnsureSession { spec })
                .await
                .map_err(|error| A2aError::internal(error.to_string()))?;
            let session = reply.result.map_err(map_supervisor_error)?;
            let handle = self
                .supervisor
                .ask(GetSessionHandle {
                    session_id: session.session_id.clone(),
                })
                .await
                .map_err(|error| A2aError::internal(error.to_string()))?
                .ok_or_else(|| A2aError::session_not_found(&session.session_id))?;
            (session.session_id, handle)
        };

        let turn = EnqueueTurn {
            input: vec![ContentPart::Text(text.clone())],
            client_msg_id: message_id.clone(),
            trace_id: TraceId::generate(),
            mode: EnqueueMode::Queue,
        };
        let reply = handle
            .ask(turn)
            .await
            .map_err(|error| A2aError::internal(error.to_string()))?;
        let accepted = reply.result.map_err(map_enqueue_error)?;
        let now = self.now_ms();
        let record = TaskRecord {
            task_id: accepted.turn_id.clone(),
            context_id: session_id,
            message_id,
            created_at_ms: now,
            input_text: text,
            last_state: TaskState::Submitted,
            updated_at_ms: now,
        };
        let (record, inserted) = self
            .tasks
            .insert(record)
            .await
            .map_err(|error| A2aError::internal(error.to_string()))?;
        if !inserted {
            return self.get_task(&record.task_id).await;
        }
        Ok(self.build_task(&record, &DerivedTask::submitted(now)))
    }

    /// INPUT_REQUIRED 续接：只解析同一 task 的待决审批，不新建 turn。
    async fn continue_task(
        &self,
        params: SendMessageParams,
        task_id: TurnId,
        message_id: ClientMsgId,
    ) -> Result<A2aTask, A2aError> {
        let record = self
            .tasks
            .get(&task_id)
            .await
            .map_err(|error| A2aError::internal(error.to_string()))?
            .ok_or_else(|| A2aError::task_not_found(&task_id))?;
        if let Some(context_id) = &params.message.context_id
            && context_id != &record.context_id
        {
            return Err(A2aError::invalid_params(format!(
                "message.contextId {context_id} does not match task context {}",
                record.context_id
            )));
        }

        let derived = self.derive(&record).await?;
        if derived.state != TaskState::InputRequired {
            return Err(A2aError::rejected(format!(
                "task {task_id} is not awaiting approval (state {:?})",
                derived.state
            )));
        }
        let decisions = approval_resolutions(&params)?;
        if decisions.is_empty() {
            return Err(A2aError::invalid_params(
                "task continuation requires `approvals` metadata",
            ));
        }

        let pending = derived
            .pending_approvals
            .iter()
            .map(|approval| approval.approval_id.to_string())
            .collect::<HashSet<_>>();
        let mut seen = HashSet::new();
        for resolution in &decisions {
            let approval_id = resolution.approval_id.trim();
            if approval_id.is_empty() {
                return Err(A2aError::invalid_params("approvalId must be non-empty"));
            }
            if !seen.insert(approval_id.to_owned()) {
                return Err(A2aError::invalid_params(format!(
                    "approval {approval_id} is repeated"
                )));
            }
            if !pending.contains(approval_id) {
                return Err(A2aError::invalid_params(format!(
                    "approval {approval_id} is not pending for task {task_id}"
                )));
            }
        }

        let handle = self
            .supervisor
            .ask(GetSessionHandle {
                session_id: record.context_id.clone(),
            })
            .await
            .map_err(|error| A2aError::internal(error.to_string()))?
            .ok_or_else(|| A2aError::session_not_found(&record.context_id))?;
        for resolution in decisions {
            let reply = handle
                .ask(ResolveRequest {
                    approval_id: ApprovalId::from_string(resolution.approval_id.trim()),
                    decision: resolution.decision,
                    reason: resolution.reason,
                })
                .await
                .map_err(|error| A2aError::internal(error.to_string()))?;
            reply
                .result
                .map_err(|error| A2aError::internal(error.to_string()))?;
        }

        self.tasks
            .link_message(&task_id, &message_id)
            .await
            .map_err(|error| A2aError::internal(error.to_string()))?;
        let derived = self.derive(&record).await?;
        let _ = self
            .tasks
            .update_state(&task_id, derived.state, derived.updated_at_ms)
            .await;
        Ok(self.build_task(&record, &derived))
    }

    /// GetTask：从 SessionLog 投影当前状态，并更新 TaskStore 缓存。
    pub async fn get_task(&self, task_id: &TurnId) -> Result<A2aTask, A2aError> {
        let record = self
            .tasks
            .get(task_id)
            .await
            .map_err(|error| A2aError::internal(error.to_string()))?
            .ok_or_else(|| A2aError::task_not_found(task_id))?;
        let derived = self.derive(&record).await?;
        let _ = self
            .tasks
            .update_state(task_id, derived.state, derived.updated_at_ms)
            .await;
        Ok(self.build_task(&record, &derived))
    }

    /// CancelTask：取消对应 turn，再读取最终状态。
    pub async fn cancel_task(&self, task_id: &TurnId) -> Result<A2aTask, A2aError> {
        let record = self
            .tasks
            .get(task_id)
            .await
            .map_err(|error| A2aError::internal(error.to_string()))?
            .ok_or_else(|| A2aError::task_not_found(task_id))?;
        let handle = self
            .supervisor
            .ask(GetSessionHandle {
                session_id: record.context_id.clone(),
            })
            .await
            .map_err(|error| A2aError::internal(error.to_string()))?;
        if let Some(handle) = handle {
            let _ = handle
                .ask(CancelRequest {
                    turn_id: Some(task_id.clone()),
                    reason: Some(CancelReason::User),
                })
                .await
                .map_err(|error| A2aError::internal(error.to_string()))?;
        }
        self.get_task(task_id).await
    }

    /// JSON-RPC 入口；始终返回一条 JSON-RPC 响应。
    pub async fn handle_jsonrpc(&self, body: &str) -> String {
        let request = match serde_json::from_str::<JsonRpcRequest>(body) {
            Ok(request) => request,
            Err(error) => {
                return self.encode_response(JsonRpcResponse::err(
                    Value::Null,
                    JsonRpcError::new(codes::PARSE_ERROR, error.to_string()),
                ));
            }
        };
        let id = request.id.clone();
        if request.jsonrpc != "2.0" {
            return self.encode_response(JsonRpcResponse::err(
                id,
                JsonRpcError::new(codes::INVALID_REQUEST, "jsonrpc must be 2.0"),
            ));
        }
        let result = self.dispatch(&request.method, request.params).await;
        match result {
            Ok(task) => match serde_json::to_value(task) {
                Ok(value) => self.encode_response(JsonRpcResponse::ok(id, value)),
                Err(error) => self.encode_response(JsonRpcResponse::err(
                    id,
                    JsonRpcError::new(codes::INTERNAL_ERROR, error.to_string()),
                )),
            },
            Err(error) => self.encode_response(JsonRpcResponse::err(id, error.into())),
        }
    }

    async fn dispatch(&self, method: &str, params: Option<Value>) -> Result<A2aTask, A2aError> {
        match method {
            "SendMessage" | "message/send" => {
                let params: SendMessageParams = serde_json::from_value(
                    params.ok_or_else(|| A2aError::invalid_params("params are required"))?,
                )
                .map_err(|error| A2aError::invalid_params(error.to_string()))?;
                self.send_message(params).await
            }
            "GetTask" | "tasks/get" => {
                let params: GetTaskParams = serde_json::from_value(
                    params.ok_or_else(|| A2aError::invalid_params("params are required"))?,
                )
                .map_err(|error| A2aError::invalid_params(error.to_string()))?;
                self.get_task(&params.task_id_value()?).await
            }
            "CancelTask" | "tasks/cancel" => {
                let params: GetTaskParams = serde_json::from_value(
                    params.ok_or_else(|| A2aError::invalid_params("params are required"))?,
                )
                .map_err(|error| A2aError::invalid_params(error.to_string()))?;
                self.cancel_task(&params.task_id_value()?).await
            }
            _ => Err(A2aError::new(
                codes::METHOD_NOT_FOUND,
                format!("method {method} not found"),
            )),
        }
    }

    fn encode_response(&self, response: JsonRpcResponse) -> String {
        serde_json::to_string(&response).unwrap_or_else(|error| {
            format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":null,\"error\":{{\"code\":{},\"message\":\"serialize: {}\"}}}}",
                codes::INTERNAL_ERROR, error
            )
        })
    }

    fn now_ms(&self) -> u64 {
        self.clock.now_ms()
    }
}

fn map_enqueue_error(error: EnqueueRejected) -> A2aError {
    A2aError::rejected(error.to_string())
}

fn approval_resolutions(params: &SendMessageParams) -> Result<Vec<ApprovalResolution>, A2aError> {
    for metadata in [params.metadata.as_ref(), params.message.metadata.as_ref()] {
        let Some(metadata) = metadata else {
            continue;
        };
        let invalid = |error: serde_json::Error| {
            A2aError::invalid_params(format!("invalid approval metadata: {error}"))
        };
        if let Some(approvals) = metadata.get("approvals") {
            return serde_json::from_value::<Vec<ApprovalResolution>>(approvals.clone())
                .map_err(invalid);
        }
        if let Some(approval) = metadata.get("approval") {
            return serde_json::from_value::<ApprovalResolution>(approval.clone())
                .map(|approval| vec![approval])
                .map_err(invalid);
        }
        if metadata.get("approvalId").is_some() {
            return serde_json::from_value::<ApprovalResolution>(metadata.clone())
                .map(|approval| vec![approval])
                .map_err(invalid);
        }
    }
    Ok(Vec::new())
}

fn map_supervisor_error(error: SupervisorError) -> A2aError {
    match error {
        SupervisorError::Draining => A2aError::rejected("server is draining"),
        SupervisorError::Agent(openbot_actors::agent::AgentError::NotFound(reference)) => {
            A2aError::rejected(format!("agent {reference} not registered"))
        }
        other => A2aError::internal(other.to_string()),
    }
}

#[cfg(test)]
#[path = "service_test.rs"]
mod tests;
