//! ResolvedAgent 的 MCP 配置快照。
//! 负责把 AgentSpec 中的 server 引用固定到解析时刻；不持有连接或进程。
//! 连接与工具注册由组合根完成（server/providers），会话只看到不可变快照。

use openbot_core::McpServerRef;

/// 解析后的 MCP 配置；按 AgentSpec 中的顺序保存。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct McpConfig {
    pub servers: Vec<McpServerRef>,
}

impl McpConfig {
    #[must_use]
    pub fn new(servers: Vec<McpServerRef>) -> Self {
        Self { servers }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.servers.is_empty()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.servers.len()
    }

    #[must_use]
    pub fn server_names(&self) -> Vec<&str> {
        self.servers
            .iter()
            .map(|server| server.name.as_str())
            .collect()
    }
}
