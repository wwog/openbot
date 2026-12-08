//! A2A 服务：SendMessage/GetTask/CancelTask 与 task↔turn 状态投影。
//! wire 类型、错误码、方法名来自官方 `a2a-lf`；这里只做 OpenBot 的 session/turn 映射。
//! 不执行模型/工具；幂等与状态最终以 SessionLog 为准。

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use a2a::agent_card::AgentCard;
use a2a::errors::error_code;
use a2a::jsonrpc::{JsonRpcError, JsonRpcId, JsonRpcRequest, JsonRpcResponse};
use a2a::types::{Role, SendMessageRequest, SendMessageResponse, Task, TaskState};
use kameo::actor::ActorRef;
use openbot_actors::bus::EventBus;
use openbot_actors::session::{EnqueueMode, EnqueueTurn};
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

use crate::store::{SharedTaskStore, TaskRecord};

mod status;
pub(crate) mod stream;

use self::status::DerivedTask;
pub use self::status::PendingApproval;

/// SendMessage 参数；官方 v1 形状（message/configuration/metadata）。
pub type SendMessageParams = SendMessageRequest;

/// GetTask/CancelTask 参数；`id` 是 v1 字段，`taskId` 仅兼容 v0.3 客户端。
#[derive(Clone, Debug, Deserialize)]
pub struct GetTaskParams {
    #[serde(alias = "taskId")]
    pub id: String,
}

impl GetTaskParams {
    pub(crate) fn task_id_value(&self) -> Result<TurnId, A2aError> {
        let id = self.id.trim();
        if id.is_empty() {
            return Err(A2aError::invalid_params("id is required"));
        }
        Ok(TurnId::from_string(id))
    }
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

/// A2A 错误；携带 JSON-RPC code。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct A2aError {
    pub code: i32,
    pub message: String,
    pub data: Option<Value>,
}

impl A2aError {
    #[must_use]
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    #[must_use]
    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(error_code::INVALID_PARAMS, message)
    }

    #[must_use]
    pub fn task_not_found(task_id: &TurnId) -> Self {
        Self::new(
            error_code::TASK_NOT_FOUND,
            format!("task {task_id} not found"),
        )
    }

    /// v1 没有 session-not-found 错误码；按参数错误返回，避免占用标准码。
    #[must_use]
    pub fn session_not_found(session_id: &SessionId) -> Self {
        Self::new(
            error_code::INVALID_PARAMS,
            format!("session {session_id} not found"),
        )
    }

    /// 任务存在但不能续接；v1 用 TaskNotCancelable 以外的 INVALID_REQUEST。
    #[must_use]
    pub fn rejected(message: impl Into<String>) -> Self {
        Self::new(error_code::INVALID_REQUEST, message)
    }

    #[must_use]
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(error_code::INTERNAL_ERROR, message)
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
    pub async fn send_message(&self, params: SendMessageParams) -> Result<Task, A2aError> {
        if params.message.role != Role::User {
            return Err(A2aError::invalid_params("message.role must be ROLE_USER"));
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
            return self
                .continue_task(params, TurnId::from_string(task_id), message_id)
                .await;
        }
        let text = params
            .message
            .text()
            .filter(|text| !text.trim().is_empty())
            .ok_or_else(|| A2aError::invalid_params("message must contain at least one text part"))?
            .to_owned();

        let (session_id, handle) = if let Some(context_id) = &params.message.context_id {
            let session_id = SessionId::from_string(context_id.clone());
            let handle = self
                .supervisor
                .ask(GetSessionHandle {
                    session_id: session_id.clone(),
                })
                .await
                .map_err(|error| A2aError::internal(error.to_string()))?
                .ok_or_else(|| A2aError::session_not_found(&session_id))?;
            (session_id, handle)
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
            model: None,
        };
        let accepted = handle.enqueue(turn).await.map_err(map_handle_error)?;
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
    ) -> Result<Task, A2aError> {
        let record = self
            .tasks
            .get(&task_id)
            .await
            .map_err(|error| A2aError::internal(error.to_string()))?
            .ok_or_else(|| A2aError::task_not_found(&task_id))?;
        if let Some(context_id) = &params.message.context_id
            && context_id != &record.context_id.to_string()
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
            handle
                .resolve_approval(
                    ApprovalId::from_string(resolution.approval_id.trim()),
                    resolution.decision,
                    resolution.reason,
                )
                .await
                .map_err(map_handle_error)?;
        }

        self.tasks
            .link_message(&task_id, &message_id)
            .await
            .map_err(|error| A2aError::internal(error.to_string()))?;
        let derived = self.derive(&record).await?;
        let _ = self
            .tasks
            .update_state(&task_id, derived.state.clone(), derived.updated_at_ms)
            .await;
        Ok(self.build_task(&record, &derived))
    }

    /// GetTask：从 SessionLog 投影当前状态，并更新 TaskStore 缓存。
    pub async fn get_task(&self, task_id: &TurnId) -> Result<Task, A2aError> {
        let record = self
            .tasks
            .get(task_id)
            .await
            .map_err(|error| A2aError::internal(error.to_string()))?
            .ok_or_else(|| A2aError::task_not_found(task_id))?;
        let derived = self.derive(&record).await?;
        let _ = self
            .tasks
            .update_state(task_id, derived.state.clone(), derived.updated_at_ms)
            .await;
        Ok(self.build_task(&record, &derived))
    }

    /// CancelTask：取消对应 turn，再读取最终状态。
    pub async fn cancel_task(&self, task_id: &TurnId) -> Result<Task, A2aError> {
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
                .cancel(Some(task_id.clone()), Some(CancelReason::User))
                .await
                .map_err(map_handle_error)?;
        }
        self.get_task(task_id).await
    }

    /// JSON-RPC 入口；始终返回一条 JSON-RPC 响应。
    /// JSON 语法错误 → PARSE_ERROR；合法 JSON 但 shape 不对 → INVALID_REQUEST，并尽量回显 id。
    pub async fn handle_jsonrpc(&self, body: &str) -> String {
        let value: Value = match serde_json::from_str(body) {
            Ok(value) => value,
            Err(error) => {
                return self.encode_response(JsonRpcResponse::error(
                    JsonRpcId::Null,
                    JsonRpcError {
                        code: error_code::PARSE_ERROR,
                        message: error.to_string(),
                        data: None,
                    },
                ));
            }
        };
        let request = match serde_json::from_value::<JsonRpcRequest>(value.clone()) {
            Ok(request) => request,
            Err(error) => {
                let id = value
                    .get("id")
                    .cloned()
                    .and_then(|id| serde_json::from_value(id).ok())
                    .unwrap_or(JsonRpcId::Null);
                return self.encode_response(JsonRpcResponse::error(
                    id,
                    JsonRpcError {
                        code: error_code::INVALID_REQUEST,
                        message: error.to_string(),
                        data: None,
                    },
                ));
            }
        };
        let id = request.id.clone();
        if request.jsonrpc != "2.0" {
            return self.encode_response(JsonRpcResponse::error(
                id,
                JsonRpcError {
                    code: error_code::INVALID_REQUEST,
                    message: "jsonrpc must be 2.0".to_owned(),
                    data: None,
                },
            ));
        }
        match self.dispatch(&request.method, request.params).await {
            Ok(value) => self.encode_response(JsonRpcResponse::success(id, value)),
            Err(error) => self.encode_response(JsonRpcResponse::error(id, error.into())),
        }
    }

    async fn dispatch(&self, method: &str, params: Option<Value>) -> Result<Value, A2aError> {
        let params = || {
            params
                .clone()
                .ok_or_else(|| A2aError::invalid_params("params are required"))
        };
        match method {
            "SendMessage" | "message/send" => {
                let params: SendMessageParams = serde_json::from_value(params()?)
                    .map_err(|error| A2aError::invalid_params(error.to_string()))?;
                let task = self.send_message(params).await?;
                to_value(SendMessageResponse::Task(task))
            }
            "GetTask" | "tasks/get" => {
                let params: GetTaskParams = serde_json::from_value(params()?)
                    .map_err(|error| A2aError::invalid_params(error.to_string()))?;
                to_value(self.get_task(&params.task_id_value()?).await?)
            }
            "CancelTask" | "tasks/cancel" => {
                // v1 CancelTask 只要求 id；用 GetTaskParams 兼容 taskId 别名。
                let params: GetTaskParams = serde_json::from_value(params()?)
                    .map_err(|error| A2aError::invalid_params(error.to_string()))?;
                to_value(self.cancel_task(&params.task_id_value()?).await?)
            }
            _ => Err(A2aError::new(
                error_code::METHOD_NOT_FOUND,
                format!("method {method} not found"),
            )),
        }
    }

    fn encode_response(&self, response: JsonRpcResponse) -> String {
        serde_json::to_string(&response).unwrap_or_else(|error| {
            format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":null,\"error\":{{\"code\":{},\"message\":\"serialize: {}\"}}}}",
                error_code::INTERNAL_ERROR, error
            )
        })
    }

    fn now_ms(&self) -> u64 {
        self.clock.now_ms()
    }
}

fn to_value(value: impl serde::Serialize) -> Result<Value, A2aError> {
    serde_json::to_value(value).map_err(|error| A2aError::internal(error.to_string()))
}

fn map_handle_error(error: openbot_actors::session::SessionHandleError) -> A2aError {
    use openbot_actors::session::SessionHandleError;
    match error {
        SessionHandleError::EnqueueRejected(error) => A2aError::rejected(error.to_string()),
        SessionHandleError::Command(error) => A2aError::internal(error.to_string()),
        SessionHandleError::Remote(error) | SessionHandleError::Unavailable(error) => {
            A2aError::internal(error)
        }
    }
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
            let value = Value::Object(metadata.clone().into_iter().collect());
            return serde_json::from_value::<ApprovalResolution>(value)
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
