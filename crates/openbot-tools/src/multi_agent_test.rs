use std::sync::Mutex;

use async_trait::async_trait;
use serde_json::json;

use super::*;
use crate::host::{
    AgentStatusInfo, PermissionsGrant, PlanUpdate, SpawnedAgent, ToolHost, UserInputRequest,
    UserInputResponse, WaitAgentResult,
};
use crate::tool::Tool;

#[derive(Default)]
struct FakeHost {
    spawned: Mutex<Vec<String>>,
    wait_result: Mutex<Option<WaitAgentResult>>,
}

#[async_trait]
impl ToolHost for FakeHost {
    async fn spawn_agent(&self, request: SpawnAgentRequest) -> Result<SpawnedAgent, ToolError> {
        self.spawned.lock().unwrap().push(request.task_name.clone());
        Ok(SpawnedAgent {
            agent_id: format!("sess_{}", request.task_name),
            nickname: Some(request.task_name.clone()),
            task_name: request.task_name,
            depth: 1,
        })
    }

    async fn send_input(
        &self,
        _target: &str,
        _message: &str,
        _interrupt: bool,
    ) -> Result<(), ToolError> {
        Ok(())
    }

    async fn wait_agent(
        &self,
        _targets: &[String],
        _timeout_ms: u64,
    ) -> Result<WaitAgentResult, ToolError> {
        Ok(self.wait_result.lock().unwrap().clone().unwrap_or_default())
    }

    async fn close_agent(&self, _target: &str) -> Result<AgentStatusInfo, ToolError> {
        Ok(AgentStatusInfo {
            status: "running".to_owned(),
            final_message: None,
        })
    }

    async fn request_user_input(
        &self,
        _request: UserInputRequest,
    ) -> Result<UserInputResponse, ToolError> {
        Err(crate::host::host_unavailable("request_user_input"))
    }

    async fn request_permissions(
        &self,
        _request: serde_json::Value,
    ) -> Result<PermissionsGrant, ToolError> {
        Ok(PermissionsGrant::default())
    }

    async fn update_plan(&self, _update: PlanUpdate) -> Result<(), ToolError> {
        Ok(())
    }
}

#[tokio::test]
async fn spawn_agent_enforces_depth_limit_before_host() {
    let host = std::sync::Arc::new(FakeHost::default());
    let error = SpawnAgentTool
        .execute(
            ToolContext::new(".")
                .with_host(host.clone())
                .with_depth(1)
                .with_max_spawn_depth(1),
            json!({ "message": "do work" }),
        )
        .await
        .expect_err("depth limit");
    assert!(error.to_string().contains("depth limit"));
    assert!(host.spawned.lock().unwrap().is_empty());
}

#[tokio::test]
async fn spawn_agent_calls_host_and_returns_ids() {
    let host = std::sync::Arc::new(FakeHost::default());
    let output = SpawnAgentTool
        .execute(
            ToolContext::new(".")
                .with_host(host.clone())
                .with_depth(0)
                .with_max_spawn_depth(1),
            json!({ "task_name": "worker", "message": "do work", "fork_turns": "none" }),
        )
        .await
        .expect("spawn");
    let value: serde_json::Value = serde_json::from_str(&output.text_content()).unwrap();
    assert!(value["agent_id"].as_str().unwrap().starts_with("sess_"));
    assert_eq!(value["depth"], 1);
    assert_eq!(host.spawned.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn wait_agent_maps_completed_message() {
    let host = std::sync::Arc::new(FakeHost::default());
    let mut result = WaitAgentResult::default();
    result.statuses.insert(
        "agent_1".to_owned(),
        AgentStatusInfo {
            status: "completed".to_owned(),
            final_message: Some("done".to_owned()),
        },
    );
    *host.wait_result.lock().unwrap() = Some(result);
    let output = WaitAgentTool
        .execute(
            ToolContext::new(".").with_host(host),
            json!({ "targets": ["agent_1"], "timeout_ms": 1000 }),
        )
        .await
        .expect("wait");
    let value: serde_json::Value = serde_json::from_str(&output.text_content()).unwrap();
    assert_eq!(value["status"]["agent_1"]["completed"], "done");
    assert_eq!(value["timed_out"], false);
}

#[tokio::test]
async fn send_input_requires_message() {
    let error = SendInputTool
        .execute(
            ToolContext::new(".").with_host(std::sync::Arc::new(FakeHost::default())),
            json!({ "target": "agent_1" }),
        )
        .await
        .expect_err("message required");
    assert!(error.to_string().contains("message is required"));
}
