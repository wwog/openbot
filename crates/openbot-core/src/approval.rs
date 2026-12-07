//! 审批策略与风险分级：策略判断是纯函数，UI/A2A 只消费结果。
//! 不负责审批等待、超时和 resolver；这些在 session actor。
//! `PerTool` 按工具名匹配；`OnRisk` 只看风险等级。

use serde::{Deserialize, Serialize};

/// 工具风险等级；来自路径、命令、网络、写操作。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    Low,
    Medium,
    High,
}

/// 审批策略。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ApprovalPolicy {
    /// 从不询问；只用于低风险/只读工具。
    Never,
    /// 默认策略：中高风险才询问。
    #[default]
    OnRisk,
    /// 每次都询问。
    Always,
    /// 仅列出的工具需要询问。
    PerTool { tools: Vec<String> },
}

impl ApprovalPolicy {
    /// 一次工具调用是否需要审批。
    #[must_use]
    pub fn requires(&self, tool: &str, risk: RiskLevel) -> bool {
        match self {
            Self::Never => false,
            Self::OnRisk => risk >= RiskLevel::Medium,
            Self::Always => true,
            Self::PerTool { tools } => tools.iter().any(|name| name == tool),
        }
    }
}

/// 审批人的决定；first wins，超时由 actor 转成 Deny。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecision {
    Approve,
    Deny,
}

#[cfg(test)]
#[path = "approval_test.rs"]
mod tests;
