//! AgentActor：某 `(agent_id, version)` 的能力宿主。
//! 只返回 `Arc<ResolvedAgent>` 和健康状态；不代理工具、不碰会话历史。
//! 懒启动、可重启；已激活 session 持有快照，不受 actor 重启影响。

use std::sync::Arc;

use kameo::actor::{Actor, ActorRef, Spawn};
use kameo::message::Message;
use openbot_core::AgentRef;

use super::catalog::ResolvedAgent;

/// 请求能力快照。
#[derive(Clone, Copy, Debug)]
pub struct ResolveAgent;

/// 请求健康状态。
#[derive(Clone, Copy, Debug)]
pub struct AgentHealth;

/// 健康信息；不包含密钥。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, kameo::Reply)]
pub struct AgentHealthInfo {
    pub agent: AgentRef,
    pub model: String,
    pub provider: String,
    pub tool_count: usize,
    /// AgentSpec 中配置的 MCP server 数；不代表当前已连接。
    pub mcp_server_count: usize,
    /// 已索引的 skill 数；issues 单独计数。
    pub skill_count: usize,
    pub skill_issue_count: usize,
    pub code_mode_enabled: bool,
    pub content_hash: String,
}

/// Agent 能力宿主。
pub struct AgentActor {
    resolved: Arc<ResolvedAgent>,
}

impl Actor for AgentActor {
    type Args = Arc<ResolvedAgent>;
    type Error = std::convert::Infallible;

    async fn on_start(
        resolved: Self::Args,
        _actor_ref: ActorRef<Self>,
    ) -> Result<Self, Self::Error> {
        Ok(Self { resolved })
    }
}

impl Message<ResolveAgent> for AgentActor {
    type Reply = Arc<ResolvedAgent>;

    async fn handle(
        &mut self,
        _msg: ResolveAgent,
        _ctx: &mut kameo::message::Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.resolved.clone()
    }
}

impl Message<AgentHealth> for AgentActor {
    type Reply = AgentHealthInfo;

    async fn handle(
        &mut self,
        _msg: AgentHealth,
        _ctx: &mut kameo::message::Context<Self, Self::Reply>,
    ) -> Self::Reply {
        AgentHealthInfo {
            agent: self.resolved.agent_ref(),
            model: self.resolved.spec.model.model.clone(),
            provider: self.resolved.spec.model.provider.clone(),
            tool_count: self
                .resolved
                .tools
                .definitions(&self.resolved.spec.tools)
                .len(),
            mcp_server_count: self.resolved.mcp.len(),
            skill_count: self.resolved.skills.len(),
            skill_issue_count: self.resolved.skills.issues().len(),
            code_mode_enabled: self.resolved.code_mode.enabled,
            content_hash: self.resolved.spec.content_hash.clone(),
        }
    }
}

/// 便利构造函数；Supervisor 懒启动 AgentActor 时使用。
#[must_use]
pub fn spawn_agent_actor(resolved: Arc<ResolvedAgent>) -> ActorRef<AgentActor> {
    AgentActor::spawn(resolved)
}

#[cfg(test)]
#[path = "actor_test.rs"]
mod tests;
