//! Bot-to-bot 链信封与链级预算：hop/turn/fanout/cost/deadline。
//! 信封随消息传播；每个接收 actor 再校验一次，不依赖发送方可信。
//! 不持有共享链状态；所有计数都在不可变信封里累积。

use openbot_core::{BotBudgets, BotTurnId};
use serde::{Deserialize, Serialize};

/// Bot-to-bot 消息意图。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BotIntent {
    #[default]
    Chat,
    Consult,
    Delegate,
}

impl BotIntent {
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "chat" => Some(Self::Chat),
            "consult" => Some(Self::Consult),
            "delegate" => Some(Self::Delegate),
            _ => None,
        }
    }
}

/// 一条 Bot-to-bot 消息携带的链信息。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChainEnvelope {
    pub root_turn_id: BotTurnId,
    pub parent_turn_id: Option<BotTurnId>,
    pub hop: u32,
    pub turns: u32,
    pub fanout: u32,
    pub cost_units: u32,
    pub deadline_ms: u64,
    pub intent: BotIntent,
}

impl ChainEnvelope {
    /// 用户消息的根信封；turns/cost 从 1 开始。
    #[must_use]
    pub fn root(turn_id: BotTurnId, now_ms: u64, budgets: &BotBudgets) -> Self {
        Self {
            root_turn_id: turn_id,
            parent_turn_id: None,
            hop: 0,
            turns: 1,
            fanout: 0,
            cost_units: 1,
            deadline_ms: now_ms.saturating_add(budgets.chain_deadline_ms),
            intent: BotIntent::Chat,
        }
    }

    /// 生成子消息信封；任何链级上限都会在这里拒绝。
    pub fn child(
        &self,
        parent_turn_id: BotTurnId,
        now_ms: u64,
        budgets: &BotBudgets,
        intent: BotIntent,
    ) -> Result<Self, ChainLimitError> {
        if now_ms >= self.deadline_ms {
            return Err(ChainLimitError::Deadline);
        }
        let hop = self.hop.saturating_add(1);
        if hop > budgets.max_chain_hops {
            return Err(ChainLimitError::Hops {
                limit: budgets.max_chain_hops,
            });
        }
        let turns = self.turns.saturating_add(1);
        if turns > budgets.max_chain_turns {
            return Err(ChainLimitError::Turns {
                limit: budgets.max_chain_turns,
            });
        }
        let fanout = self.fanout.saturating_add(1);
        if fanout > budgets.max_chain_fanout {
            return Err(ChainLimitError::Fanout {
                limit: budgets.max_chain_fanout,
            });
        }
        let cost_units = self.cost_units.saturating_add(1);
        if cost_units > budgets.max_chain_cost {
            return Err(ChainLimitError::Cost {
                limit: budgets.max_chain_cost,
            });
        }
        Ok(Self {
            root_turn_id: self.root_turn_id.clone(),
            parent_turn_id: Some(parent_turn_id),
            hop,
            turns,
            fanout,
            cost_units,
            deadline_ms: self.deadline_ms,
            intent,
        })
    }

    /// 接收方复核；防止发送方跳过限制或信封过期。
    pub fn validate(&self, now_ms: u64, budgets: &BotBudgets) -> Result<(), ChainLimitError> {
        if now_ms >= self.deadline_ms {
            return Err(ChainLimitError::Deadline);
        }
        if self.hop > budgets.max_chain_hops {
            return Err(ChainLimitError::Hops {
                limit: budgets.max_chain_hops,
            });
        }
        if self.turns > budgets.max_chain_turns {
            return Err(ChainLimitError::Turns {
                limit: budgets.max_chain_turns,
            });
        }
        if self.fanout > budgets.max_chain_fanout {
            return Err(ChainLimitError::Fanout {
                limit: budgets.max_chain_fanout,
            });
        }
        if self.cost_units > budgets.max_chain_cost {
            return Err(ChainLimitError::Cost {
                limit: budgets.max_chain_cost,
            });
        }
        Ok(())
    }
}

/// 链级限制错误；actor/tool 都转成稳定文本。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ChainLimitError {
    #[error("chain hop limit reached (limit {limit})")]
    Hops { limit: u32 },
    #[error("chain turn limit reached (limit {limit})")]
    Turns { limit: u32 },
    #[error("chain fanout limit reached (limit {limit})")]
    Fanout { limit: u32 },
    #[error("chain cost limit reached (limit {limit})")]
    Cost { limit: u32 },
    #[error("chain deadline exceeded")]
    Deadline,
}

#[cfg(test)]
#[path = "chain_test.rs"]
mod tests;
