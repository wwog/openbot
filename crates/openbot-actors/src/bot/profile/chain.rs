//! Bot-to-bot 链信封与链级预算：hop/turn/fanout/cost/deadline。
//! 信封随消息传播；每个接收 actor 再校验一次，不依赖发送方可信。
//! 发送前的累计计数由 `ChainLedger` 按 root_turn 单点分配；不能从父信封自增，
//! 否则同一 turn 的多个子消息会各自只加 1，链级 total 被扇出绕过。

use std::collections::HashMap;
use std::sync::Mutex;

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

/// 链级累计账本：每个 root_turn 一条，串行分配 turns/fanout/cost。
///
/// 为什么需要它：兄弟消息都从同一个父信封派生，各自 `+1` 只能表达“这条路径”，
/// 无法表达整条链已经用掉多少；一个 turn 发出 N 条消息会让 `max_chain_turns`
/// 少算 N-1。账本把计数收回到单一写入点，信封只携带分配后的快照。
///
/// 锁只保护内存 map，不跨 await；过期 root 在下一次分配时按 deadline 清理，
/// 保证条目数不超过活跃链数。
#[derive(Debug, Default)]
pub struct ChainLedger {
    chains: Mutex<HashMap<BotTurnId, ChainState>>,
}

#[derive(Clone, Debug)]
struct ChainState {
    deadline_ms: u64,
    hop: u32,
    turns: u32,
    fanout: u32,
    cost_units: u32,
    budgets: BotBudgets,
}

impl ChainLedger {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 为一条 bot-to-bot 消息分配链级计数。
    ///
    /// 限制取第一次分配的预算快照：链的预算由发起方决定，后续 hop 不能放宽。
    /// 接收方仍按自己的 budgets 再校验一次，可能更严，但不会更松。
    pub fn reserve_child(
        &self,
        parent: &ChainEnvelope,
        parent_turn_id: BotTurnId,
        now_ms: u64,
        budgets: &BotBudgets,
        intent: BotIntent,
    ) -> Result<ChainEnvelope, ChainLimitError> {
        if now_ms >= parent.deadline_ms {
            return Err(ChainLimitError::Deadline);
        }
        let mut chains = self
            .chains
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        chains.retain(|_, state| now_ms < state.deadline_ms);
        let state = chains
            .entry(parent.root_turn_id.clone())
            .or_insert_with(|| ChainState {
                deadline_ms: parent.deadline_ms,
                hop: parent.hop,
                turns: parent.turns,
                fanout: parent.fanout,
                cost_units: parent.cost_units,
                budgets: *budgets,
            });
        let hop = parent.hop.saturating_add(1);
        if hop > state.budgets.max_chain_hops {
            return Err(ChainLimitError::Hops {
                limit: state.budgets.max_chain_hops,
            });
        }
        let turns = state.turns.saturating_add(1);
        let fanout = state.fanout.saturating_add(1);
        let cost_units = state.cost_units.saturating_add(1);
        if turns > state.budgets.max_chain_turns {
            return Err(ChainLimitError::Turns {
                limit: state.budgets.max_chain_turns,
            });
        }
        if fanout > state.budgets.max_chain_fanout {
            return Err(ChainLimitError::Fanout {
                limit: state.budgets.max_chain_fanout,
            });
        }
        if cost_units > state.budgets.max_chain_cost {
            return Err(ChainLimitError::Cost {
                limit: state.budgets.max_chain_cost,
            });
        }
        state.hop = state.hop.max(hop);
        state.turns = turns;
        state.fanout = fanout;
        state.cost_units = cost_units;
        Ok(ChainEnvelope {
            root_turn_id: parent.root_turn_id.clone(),
            parent_turn_id: Some(parent_turn_id),
            hop,
            turns,
            fanout,
            cost_units,
            deadline_ms: state.deadline_ms,
            intent,
        })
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
