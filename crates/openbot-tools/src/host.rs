//! 工具宿主端口：子代理、用户输入、权限申请与计划更新。
//! 工具本体只描述协议与参数校验；真正的会话/UI 交互由 actor 层实现。
//! 未接线时返回模型可见的 Unavailable，而不是 panic 或伪造结果。

use std::collections::BTreeMap;

use async_trait::async_trait;
use openbot_core::SecurityProfile;
use serde_json::Value;

use crate::tool::ToolError;

/// 子代理是否继承父会话历史。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ForkTurns {
    #[default]
    None,
    All,
}

/// spawn_agent 请求。
#[derive(Clone, Debug)]
pub struct SpawnAgentRequest {
    pub task_name: String,
    pub message: String,
    pub fork_turns: ForkTurns,
}

/// spawn_agent 结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpawnedAgent {
    pub agent_id: String,
    pub nickname: Option<String>,
    pub task_name: String,
    pub depth: u32,
}

/// 子代理状态；字符串语义对齐 codex：pending_init/running/completed/errored/interrupted/closed/not_found。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentStatusInfo {
    pub status: String,
    pub final_message: Option<String>,
}

/// wait_agent 结果。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WaitAgentResult {
    pub statuses: BTreeMap<String, AgentStatusInfo>,
    pub timed_out: bool,
    pub message: String,
}

/// 用户输入请求；保持 codex 的 questions 结构原样传给 UI。
#[derive(Clone, Debug, PartialEq)]
pub struct UserInputRequest {
    pub questions: Value,
}

/// 用户输入回答；按 question id 映射。
#[derive(Clone, Debug, PartialEq)]
pub struct UserInputResponse {
    pub answers: Value,
}

/// 权限申请结果；`granted` 只包含批准的子集。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PermissionsGrant {
    pub granted: Value,
}

/// 一次计划更新；UI 可选择展示。
#[derive(Clone, Debug, PartialEq)]
pub struct PlanUpdate {
    pub explanation: Option<String>,
    pub plan: Value,
}

/// 工具宿主；所有方法都必须有明确终止条件。
#[async_trait]
pub trait ToolHost: Send + Sync {
    /// 在当前进程/节点创建子代理会话；调用方负责深度上限。
    async fn spawn_agent(&self, request: SpawnAgentRequest) -> Result<SpawnedAgent, ToolError>;

    /// 向子代理投递消息；`interrupt=true` 时抢占当前 turn。
    async fn send_input(
        &self,
        target: &str,
        message: &str,
        interrupt: bool,
    ) -> Result<(), ToolError>;

    /// 等待任一目标进入终态；`timeout_ms` 是硬上限。
    async fn wait_agent(
        &self,
        targets: &[String],
        timeout_ms: u64,
    ) -> Result<WaitAgentResult, ToolError>;

    /// 关闭子代理并停止其 turn。
    async fn close_agent(&self, target: &str) -> Result<AgentStatusInfo, ToolError>;

    /// 向用户提问；未接 UI 时返回 Unavailable。
    async fn request_user_input(
        &self,
        request: UserInputRequest,
    ) -> Result<UserInputResponse, ToolError>;

    /// 请求追加权限；未接审批流时返回 Unavailable。
    async fn request_permissions(&self, request: Value) -> Result<PermissionsGrant, ToolError>;

    /// 记录计划；返回值只用于确认，不改变模型上下文。
    async fn update_plan(&self, update: PlanUpdate) -> Result<(), ToolError>;

    /// 当前 turn 已获批的额外权限；exec_command 在执行前合并。
    fn effective_security(&self, _base: &SecurityProfile) -> SecurityProfile {
        _base.clone()
    }

    /// 请求的权限是否已被 session 级授权覆盖；覆盖时不再重复审批。
    fn permissions_satisfied(&self, _permissions: &Value) -> bool {
        false
    }

    /// 该命令是否已被当前 session 明确批准过（按前缀匹配）。
    fn command_approved(&self, _argv: &[String]) -> bool {
        false
    }

    /// 记录一次用户批准；后续同前缀命令不再重复审批。
    fn approve_command(&self, _prefix: &[String]) {}
}

/// 无宿主时的统一错误；模型能看到“这个部署没接该能力”。
#[must_use]
pub fn host_unavailable(capability: &str) -> ToolError {
    ToolError::Unavailable(format!("{capability} is not available in this deployment"))
}
