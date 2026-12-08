//! ActorToolHost：把工具侧的子代理/权限请求接到 Supervisor。
//! 子代理是真实 session：拥有独立日志、turn 队列和审批；深度由 SessionSpec metadata 传递。
//! 不在 actor handler 内 await 外部 IO；这里运行在 worker task 上，允许异步调用 Supervisor。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use openbot_core::{
    AgentRef, CancelReason, ClientMsgId, EventPayload, SecurityProfile, SessionId, SessionSpec,
    SessionStatus,
};
use openbot_model::ContentPart;
use openbot_store::SessionLog;
use openbot_tools::{
    AgentStatusInfo, ForkTurns, PermissionsGrant, PlanUpdate, SpawnAgentRequest, SpawnedAgent,
    ToolError, ToolHost, UserInputRequest, UserInputResponse, WaitAgentResult,
};

use crate::session::{EnqueueMode, EnqueueTurn, SessionHandle};
use crate::supervisor::{ArchiveSession, EnsureSession, GetSessionHandle, SupervisorActor};

pub const SPAWN_DEPTH_KEY: &str = "spawn_depth";
pub const PARENT_SESSION_KEY: &str = "parent_session_id";
pub const SUBAGENT_NAME_KEY: &str = "subagent_task_name";

struct ChildAgent {
    session_id: SessionId,
    handle: SessionHandle,
    task_name: String,
    started: bool,
    closed: bool,
}

#[derive(Default)]
struct GrantedPermissions {
    network: bool,
    readable: Vec<PathBuf>,
    writable: Vec<PathBuf>,
}

/// 每个 session 一个 host；子代理句柄只在该 session 生命周期内有效。
pub struct ActorToolHost {
    supervisor: kameo::actor::ActorRef<SupervisorActor>,
    parent: SessionId,
    agent: AgentRef,
    cwd: PathBuf,
    depth: u32,
    max_depth: u32,
    log: Arc<dyn SessionLog>,
    children: Mutex<HashMap<String, ChildAgent>>,
    grants: Mutex<GrantedPermissions>,
    /// 用户在当前 session 明确批准过的命令前缀；只做自动批准提示，不是安全边界。
    approved_commands: Mutex<Vec<Vec<String>>>,
}

impl ActorToolHost {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        supervisor: kameo::actor::ActorRef<SupervisorActor>,
        parent: SessionId,
        agent: AgentRef,
        cwd: PathBuf,
        depth: u32,
        max_depth: u32,
        log: Arc<dyn SessionLog>,
    ) -> Self {
        Self {
            supervisor,
            parent,
            agent,
            cwd,
            depth,
            max_depth,
            log,
            children: Mutex::new(HashMap::new()),
            grants: Mutex::new(GrantedPermissions::default()),
            approved_commands: Mutex::new(Vec::new()),
        }
    }

    fn resolve_child(&self, target: &str) -> Option<(String, ChildAgent)> {
        let children = self.children.lock().expect("children poisoned");
        children
            .iter()
            .find(|(name, child)| {
                name.as_str() == target
                    || child.task_name == target
                    || child.session_id.as_str() == target
            })
            .map(|(name, child)| {
                (
                    name.clone(),
                    ChildAgent {
                        session_id: child.session_id.clone(),
                        handle: child.handle.clone(),
                        task_name: child.task_name.clone(),
                        started: child.started,
                        closed: child.closed,
                    },
                )
            })
    }

    async fn child_status(&self, child: &ChildAgent) -> AgentStatusInfo {
        if child.closed {
            return AgentStatusInfo {
                status: "closed".to_owned(),
                final_message: None,
            };
        }
        let events = self
            .log
            .read_all(&child.session_id)
            .await
            .unwrap_or_default();
        let mut terminal = None;
        let mut saw_started = false;
        for event in events.iter().rev() {
            match &event.payload {
                EventPayload::TurnStarted { .. } => {
                    saw_started = true;
                    break;
                }
                EventPayload::TurnCompleted { final_text, .. }
                | EventPayload::TurnIncomplete { final_text, .. } => {
                    terminal = Some(AgentStatusInfo {
                        status: "completed".to_owned(),
                        final_message: Some(final_text.clone()),
                    });
                    break;
                }
                EventPayload::TurnFailed { error, .. } => {
                    terminal = Some(AgentStatusInfo {
                        status: "errored".to_owned(),
                        final_message: Some(error.to_string()),
                    });
                    break;
                }
                EventPayload::TurnCancelled { .. } => {
                    terminal = Some(AgentStatusInfo {
                        status: "interrupted".to_owned(),
                        final_message: None,
                    });
                    break;
                }
                _ => {}
            }
        }
        if let Some(status) = terminal {
            return status;
        }
        if !saw_started {
            return AgentStatusInfo {
                status: "pending_init".to_owned(),
                final_message: None,
            };
        }
        let snapshot = child.handle.query().await.ok();
        match snapshot.map(|snapshot| snapshot.status) {
            Some(SessionStatus::Archived) => AgentStatusInfo {
                status: "closed".to_owned(),
                final_message: None,
            },
            Some(SessionStatus::Failed) => AgentStatusInfo {
                status: "errored".to_owned(),
                final_message: None,
            },
            _ => AgentStatusInfo {
                status: "running".to_owned(),
                final_message: None,
            },
        }
    }

    async fn parent_context(&self) -> String {
        let events = self.log.read_all(&self.parent).await.unwrap_or_default();
        let mut lines = Vec::new();
        for event in events {
            match event.payload {
                EventPayload::UserInput { parts, .. } => {
                    let text = parts
                        .into_iter()
                        .filter_map(|part| match part {
                            ContentPart::Text(text) => Some(text),
                            ContentPart::Image(_) => None,
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    if !text.trim().is_empty() {
                        lines.push(format!("User: {text}"));
                    }
                }
                EventPayload::TurnCompleted { final_text, .. } if !final_text.is_empty() => {
                    lines.push(format!("Assistant: {final_text}"));
                }
                _ => {}
            }
        }
        let mut context = lines.join("\n");
        if context.len() > 16 * 1024 {
            let mut start = context.len() - 16 * 1024;
            while start < context.len() && !context.is_char_boundary(start) {
                start += 1;
            }
            context = context[start..].to_owned();
        }
        context
    }

    async fn ensure_child(&self, request: &SpawnAgentRequest) -> Result<ChildAgent, ToolError> {
        let mut spec = SessionSpec::new(self.agent.clone(), self.cwd.clone());
        spec.metadata.insert(
            PARENT_SESSION_KEY.to_owned(),
            self.parent.as_str().to_owned(),
        );
        spec.metadata
            .insert(SPAWN_DEPTH_KEY.to_owned(), (self.depth + 1).to_string());
        spec.metadata
            .insert(SUBAGENT_NAME_KEY.to_owned(), request.task_name.clone());
        spec.client_key = Some(format!(
            "subagent:{}:{}",
            self.parent.as_str(),
            request.task_name
        ));
        let info = self
            .supervisor
            .ask(EnsureSession { spec })
            .await
            .map_err(|error| ToolError::Internal(format!("spawn agent failed: {error}")))?
            .result
            .map_err(|error| ToolError::Internal(format!("spawn agent failed: {error}")))?;
        let handle = self
            .supervisor
            .ask(GetSessionHandle {
                session_id: info.session_id.clone(),
            })
            .await
            .map_err(|error| ToolError::Internal(error.to_string()))?
            .ok_or_else(|| ToolError::Internal("spawned session handle missing".into()))?;
        let mut message = request.message.clone();
        if request.fork_turns == ForkTurns::All {
            let context = self.parent_context().await;
            if !context.is_empty() {
                message = format!("<parent_context>\n{context}\n</parent_context>\n\n{message}");
            }
        }
        handle
            .enqueue(EnqueueTurn {
                input: vec![ContentPart::Text(message)],
                client_msg_id: ClientMsgId::generate(),
                trace_id: openbot_core::TraceId::generate(),
                mode: EnqueueMode::Queue,
                model: None,
            })
            .await
            .map_err(|error| ToolError::Internal(format!("spawn enqueue failed: {error}")))?;
        Ok(ChildAgent {
            session_id: info.session_id,
            handle,
            task_name: request.task_name.clone(),
            started: true,
            closed: false,
        })
    }
}

#[async_trait]
impl ToolHost for ActorToolHost {
    async fn spawn_agent(&self, request: SpawnAgentRequest) -> Result<SpawnedAgent, ToolError> {
        if self.depth >= self.max_depth {
            return Err(ToolError::InvalidArgs(format!(
                "sub-agent depth limit reached: current depth {} >= max {}",
                self.depth, self.max_depth
            )));
        }
        if let Some(existing) = self.resolve_child(&request.task_name) {
            return Err(ToolError::InvalidArgs(format!(
                "agent {} already exists (session {})",
                request.task_name, existing.1.session_id
            )));
        }
        let child = self.ensure_child(&request).await?;
        let agent_id = child.session_id.as_str().to_owned();
        let depth = self.depth + 1;
        {
            let mut children = self.children.lock().expect("children poisoned");
            children.insert(request.task_name.clone(), child);
        }
        Ok(SpawnedAgent {
            agent_id,
            nickname: Some(request.task_name.clone()),
            task_name: request.task_name,
            depth,
        })
    }

    async fn send_input(
        &self,
        target: &str,
        message: &str,
        interrupt: bool,
    ) -> Result<(), ToolError> {
        let (_, child) = self
            .resolve_child(target)
            .ok_or_else(|| ToolError::InvalidArgs(format!("unknown agent {target}")))?;
        if child.closed {
            return Err(ToolError::InvalidArgs(format!("agent {target} is closed")));
        }
        child
            .handle
            .enqueue(EnqueueTurn {
                input: vec![ContentPart::Text(message.to_owned())],
                client_msg_id: ClientMsgId::generate(),
                trace_id: openbot_core::TraceId::generate(),
                mode: if interrupt {
                    EnqueueMode::Interrupt
                } else {
                    EnqueueMode::Queue
                },
                model: None,
            })
            .await
            .map_err(|error| ToolError::Internal(format!("send_input failed: {error}")))?;
        Ok(())
    }

    async fn wait_agent(
        &self,
        targets: &[String],
        timeout_ms: u64,
    ) -> Result<WaitAgentResult, ToolError> {
        let resolved = targets
            .iter()
            .map(|target| {
                self.resolve_child(target)
                    .map(|(_, child)| (target.clone(), child))
                    .ok_or_else(|| ToolError::InvalidArgs(format!("unknown agent {target}")))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        loop {
            let mut statuses = std::collections::BTreeMap::new();
            let mut any_terminal = false;
            for (target, child) in &resolved {
                let status = self.child_status(child).await;
                if matches!(
                    status.status.as_str(),
                    "completed" | "errored" | "interrupted" | "closed"
                ) {
                    any_terminal = true;
                }
                statuses.insert(target.clone(), status);
            }
            if any_terminal || Instant::now() >= deadline {
                return Ok(WaitAgentResult {
                    statuses,
                    timed_out: !any_terminal,
                    message: if any_terminal {
                        "agent status updated".to_owned()
                    } else {
                        format!("wait timed out after {timeout_ms} ms")
                    },
                });
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn close_agent(&self, target: &str) -> Result<AgentStatusInfo, ToolError> {
        let (name, child) = self
            .resolve_child(target)
            .ok_or_else(|| ToolError::InvalidArgs(format!("unknown agent {target}")))?;
        let previous = self.child_status(&child).await;
        let _ = child.handle.cancel(None, Some(CancelReason::User)).await;
        let _ = self
            .supervisor
            .ask(ArchiveSession {
                session_id: child.session_id.clone(),
            })
            .await;
        if let Some(stored) = self
            .children
            .lock()
            .expect("children poisoned")
            .get_mut(&name)
        {
            stored.closed = true;
        }
        Ok(previous)
    }

    async fn request_user_input(
        &self,
        _request: UserInputRequest,
    ) -> Result<UserInputResponse, ToolError> {
        Err(openbot_tools::host::host_unavailable(
            "request_user_input (no interactive UI is attached)",
        ))
    }

    async fn request_permissions(
        &self,
        request: serde_json::Value,
    ) -> Result<PermissionsGrant, ToolError> {
        let mut grants = self.grants.lock().expect("grants poisoned");
        if request
            .pointer("/network/enabled")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
        {
            grants.network = true;
        }
        for field in ["read", "write"] {
            let paths = request
                .pointer(&format!("/file_system/{field}"))
                .and_then(serde_json::Value::as_array)
                .map(|paths| {
                    paths
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(PathBuf::from)
                        .filter(|path| path.is_absolute())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let target = if field == "read" {
                &mut grants.readable
            } else {
                &mut grants.writable
            };
            for path in paths {
                if !target.contains(&path) {
                    target.push(path);
                }
            }
        }
        Ok(PermissionsGrant { granted: request })
    }

    async fn update_plan(&self, _update: PlanUpdate) -> Result<(), ToolError> {
        Ok(())
    }

    fn effective_security(&self, base: &SecurityProfile) -> SecurityProfile {
        let grants = self.grants.lock().expect("grants poisoned");
        let mut security = base.clone();
        if grants.network {
            security.network = true;
        }
        if !grants.writable.is_empty() {
            security
                .writable_roots
                .extend(grants.writable.iter().cloned());
        }
        if !grants.readable.is_empty() {
            security
                .readable_roots
                .extend(grants.readable.iter().cloned());
        }
        security
    }

    fn command_approved(&self, argv: &[String]) -> bool {
        let approved = self
            .approved_commands
            .lock()
            .expect("approved commands poisoned");
        approved.iter().any(|prefix| {
            !prefix.is_empty()
                && prefix.len() <= argv.len()
                && prefix.iter().zip(argv.iter()).all(|(a, b)| a == b)
        })
    }

    fn approve_command(&self, prefix: &[String]) {
        if prefix.is_empty() {
            return;
        }
        let mut approved = self
            .approved_commands
            .lock()
            .expect("approved commands poisoned");
        if !approved.iter().any(|existing| existing == prefix) {
            approved.push(prefix.to_vec());
        }
    }

    fn permissions_satisfied(&self, permissions: &serde_json::Value) -> bool {
        let grants = self.grants.lock().expect("grants poisoned");
        if permissions
            .pointer("/network/enabled")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
            && !grants.network
        {
            return false;
        }
        for (field, granted) in [("read", &grants.readable), ("write", &grants.writable)] {
            let Some(paths) = permissions
                .pointer(&format!("/file_system/{field}"))
                .and_then(serde_json::Value::as_array)
            else {
                continue;
            };
            for path in paths.iter().filter_map(serde_json::Value::as_str) {
                let path = PathBuf::from(path);
                if !granted.iter().any(|root| path.starts_with(root)) {
                    return false;
                }
            }
        }
        true
    }
}
