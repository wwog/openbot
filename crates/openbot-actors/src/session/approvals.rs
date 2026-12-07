//! 审批 resolver：oneshot + deadline，first wins。
//! 负责待决审批的内存表；超时/取消时移除会 drop sender，worker 收到 Err。
//! 不负责 UI/事件；actor 在插入/移除时写 durable 事件。

use std::collections::HashMap;

use openbot_core::{ApprovalDecision, ApprovalId, RiskLevel};
use tokio::sync::oneshot;

/// 待决审批的公开信息；Query/UI 使用。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ApprovalInfo {
    pub approval_id: ApprovalId,
    pub call_id: String,
    pub tool_name: String,
    pub summary: String,
    pub risk: RiskLevel,
    pub deadline_ms: u64,
}

/// 审批结果；`reason` 在 request_user_input 场景承载用户回答。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovalOutcome {
    pub decision: ApprovalDecision,
    pub reason: Option<String>,
}

struct PendingApproval {
    info: ApprovalInfo,
    sender: oneshot::Sender<ApprovalOutcome>,
}

/// 每个 session 一份；只在 actor 内使用。
#[derive(Default)]
pub struct ApprovalRegistry {
    entries: HashMap<ApprovalId, PendingApproval>,
}

impl ApprovalRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 注册一个审批并返回 worker 等待的 receiver。
    pub fn insert(&mut self, info: ApprovalInfo) -> oneshot::Receiver<ApprovalOutcome> {
        let (sender, receiver) = oneshot::channel();
        self.entries
            .insert(info.approval_id.clone(), PendingApproval { info, sender });
        receiver
    }

    /// first wins；返回 true 表示本次决定生效。send 失败（worker 已退出）仍视为已消费。
    pub fn resolve(
        &mut self,
        id: &ApprovalId,
        decision: ApprovalDecision,
        reason: Option<String>,
    ) -> bool {
        let Some(pending) = self.entries.remove(id) else {
            return false;
        };
        let _ = pending.sender.send(ApprovalOutcome { decision, reason });
        true
    }

    /// 取消/终态时清空，避免泄漏 resolver。
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    #[must_use]
    pub fn pending(&self) -> Vec<ApprovalInfo> {
        let mut infos = self
            .entries
            .values()
            .map(|pending| pending.info.clone())
            .collect::<Vec<_>>();
        infos.sort_by(|a, b| a.deadline_ms.cmp(&b.deadline_ms));
        infos
    }

    #[cfg(test)]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
#[path = "approvals_test.rs"]
mod tests;
