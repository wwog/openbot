//! MCP server 启动与工具注册：AgentSpec 配置 → MCP catalog → ToolRegistry。
//! 负责逐 server 连接、失败隔离、名称冲突与降级报告；不负责 turn/审批。
//! 单个 server 失败不阻止启动，但必须进入 `McpStartupReport`，不允许静默丢能力。

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::join_all;
use openbot_core::McpServerRef;
use openbot_mcp::{McpClientConfig, McpServerCommand, McpToolCatalog};
use openbot_tools::{Tool, ToolRegistry};
use serde::{Deserialize, Serialize};

/// 一个 MCP server 的启动结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpServerState {
    Connected,
    Degraded,
}

/// 单个 server 的报告；`tools` 是模型可见名称。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerReport {
    pub name: String,
    pub state: McpServerState,
    pub tools: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl McpServerReport {
    #[must_use]
    pub fn is_degraded(&self) -> bool {
        self.state == McpServerState::Degraded
    }
}

/// 启动期 MCP 汇总；按 AgentSpec 中的 server 顺序排列。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpStartupReport {
    pub servers: Vec<McpServerReport>,
}

impl McpStartupReport {
    #[must_use]
    pub fn is_degraded(&self) -> bool {
        self.servers.iter().any(McpServerReport::is_degraded)
    }

    #[must_use]
    pub fn tool_names(&self) -> Vec<&str> {
        self.servers
            .iter()
            .flat_map(|server| server.tools.iter().map(String::as_str))
            .collect()
    }
}

/// 连接一个 MCP server 并返回适配后的工具；错误信息只用于降级报告。
#[async_trait]
pub trait McpToolConnector: Send + Sync {
    async fn connect(&self, server: &McpServerRef) -> Result<Vec<Arc<dyn Tool>>, String>;
}

/// 生产实现：spawn stdio 子进程、initialize、拉取目录并适配为 Tool。
pub struct StdioMcpConnector {
    client_config: McpClientConfig,
}

impl StdioMcpConnector {
    #[must_use]
    pub fn new(request_timeout: Duration) -> Self {
        Self {
            client_config: McpClientConfig {
                request_timeout,
                ..McpClientConfig::default()
            },
        }
    }
}

impl Default for StdioMcpConnector {
    fn default() -> Self {
        Self::new(Duration::from_secs(10))
    }
}

#[async_trait]
impl McpToolConnector for StdioMcpConnector {
    async fn connect(&self, server: &McpServerRef) -> Result<Vec<Arc<dyn Tool>>, String> {
        let command = server_command(server, |name| std::env::var(name).ok())?;
        let catalog = McpToolCatalog::connect_stdio(
            server.name.clone(),
            &command,
            self.client_config.clone(),
        )
        .await
        .map_err(|error| error.to_string())?;
        for issue in catalog.issues() {
            tracing::warn!(
                server = %server.name,
                tool = %issue.tool,
                reason = %issue.reason,
                "mcp tool skipped during catalog load"
            );
        }
        Ok(catalog.tools())
    }
}

/// 解析 server 配置；只从父进程读取 `env_from_parent` 指定的变量。
pub(crate) fn server_command(
    server: &McpServerRef,
    lookup: impl Fn(&str) -> Option<String>,
) -> Result<McpServerCommand, String> {
    let mut command = McpServerCommand::new(&server.command).with_args(server.args.clone());
    for name in &server.env_from_parent {
        let value = lookup(name).ok_or_else(|| {
            format!(
                "mcp server `{}` requires environment variable `{name}`",
                server.name
            )
        })?;
        command = command.with_env(name.clone(), value);
    }
    for (name, value) in &server.env {
        command = command.with_env(name.clone(), value.clone());
    }
    if let Some(cwd) = &server.cwd {
        command = command.with_cwd(cwd.clone());
    }
    Ok(command)
}

/// 并行连接全部 server，再按配置顺序注册；同名冲突让该 server 整体降级。
pub async fn register_mcp_tools(
    registry: &mut ToolRegistry,
    servers: &[McpServerRef],
    connector: &dyn McpToolConnector,
) -> McpStartupReport {
    let results = join_all(servers.iter().map(|server| connector.connect(server))).await;
    let mut report = McpStartupReport::default();

    for (server, result) in servers.iter().zip(results) {
        match result {
            Ok(tools) => match register_server_tools(registry, &server.name, tools) {
                Ok(tools) => report.servers.push(McpServerReport {
                    name: server.name.clone(),
                    state: McpServerState::Connected,
                    tools,
                    error: None,
                }),
                Err(error) => {
                    tracing::warn!(server = %server.name, %error, "mcp server degraded");
                    report.servers.push(McpServerReport {
                        name: server.name.clone(),
                        state: McpServerState::Degraded,
                        tools: Vec::new(),
                        error: Some(error),
                    });
                }
            },
            Err(error) => {
                tracing::warn!(server = %server.name, %error, "mcp server unavailable");
                report.servers.push(McpServerReport {
                    name: server.name.clone(),
                    state: McpServerState::Degraded,
                    tools: Vec::new(),
                    error: Some(error),
                });
            }
        }
    }
    report
}

fn register_server_tools(
    registry: &mut ToolRegistry,
    server: &str,
    tools: Vec<Arc<dyn Tool>>,
) -> Result<Vec<String>, String> {
    // 先做全量检查，避免注册到一半才发现冲突，留下半个 server 的能力。
    let mut seen = HashSet::new();
    for tool in &tools {
        let name = tool.name();
        if name.trim().is_empty() {
            return Err(format!(
                "mcp server `{server}` returned a tool with an empty name"
            ));
        }
        if registry.contains(name) {
            return Err(format!(
                "mcp server `{server}` tool `{name}` conflicts with an existing tool"
            ));
        }
        if !seen.insert(name.to_owned()) {
            return Err(format!(
                "mcp server `{server}` returned duplicate tool `{name}`"
            ));
        }
    }

    let mut names = Vec::with_capacity(tools.len());
    for tool in tools {
        let name = tool.name().to_owned();
        registry.register(tool).map_err(|error| {
            format!("mcp server `{server}` failed to register `{name}`: {error}")
        })?;
        names.push(name);
    }
    Ok(names)
}
