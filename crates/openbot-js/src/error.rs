//! code mode 错误：预算终止与脚本错误必须可区分。
//! 不包含宿主密钥；工具错误只保留消息，不透传内部类型。

/// 一次 code mode 执行的错误。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CodeModeError {
    #[error("invalid code mode config: {0}")]
    InvalidConfig(String),
    #[error("script source is empty")]
    EmptyScript,
    #[error("script exceeds the {limit} byte limit")]
    ScriptTooLarge { limit: usize },
    #[error("instruction budget exhausted")]
    InstructionBudgetExceeded,
    #[error("loop iteration budget exhausted")]
    LoopBudgetExceeded,
    #[error("recursion budget exhausted")]
    RecursionBudgetExceeded,
    #[error("stack size budget exhausted")]
    StackBudgetExceeded,
    #[error("tool call budget exhausted (limit {limit})")]
    ToolBudgetExceeded { limit: u32 },
    #[error("output exceeds the {limit} byte limit")]
    OutputTooLarge { limit: usize },
    #[error("javascript error: {message}")]
    Js { message: String },
    #[error("code mode worker panicked: {message}")]
    Panicked { message: String },
}
