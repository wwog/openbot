//! code mode 沙箱预算与错误分类。
//! 预算覆盖：脚本大小、VM 指令、循环、递归、工具调用、输出和工具结果。
//! 每个超限都必须可分类，调用方不能把“脚本没返回”误判为成功。

/// 一次 code mode 执行的硬预算。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodeModeConfig {
    /// VM 指令预算；Boa 在每个字节码指令前扣减。
    pub max_instructions: usize,
    /// 单个循环的最大迭代次数。
    pub max_loop_iterations: u64,
    /// 函数递归上限。
    pub max_recursion: usize,
    /// VM 栈项上限。
    pub max_stack_size: usize,
    /// 单次执行允许的工具调用数；0 表示禁止工具。
    pub max_tool_calls: u32,
    /// 捕获输出与最终 JSON 的字节上限。
    pub max_output_bytes: usize,
    /// 单次工具结果的字节上限，防止宿主把巨量数据送进 VM。
    pub max_tool_result_bytes: usize,
    /// 脚本源码字节上限。
    pub max_script_bytes: usize,
}

impl Default for CodeModeConfig {
    fn default() -> Self {
        Self {
            max_instructions: 2_000_000,
            max_loop_iterations: 100_000,
            max_recursion: 256,
            max_stack_size: 10_000,
            max_tool_calls: 32,
            max_output_bytes: 64 * 1024,
            max_tool_result_bytes: 1024 * 1024,
            max_script_bytes: 256 * 1024,
        }
    }
}

impl CodeModeConfig {
    /// 预算为 0 的指令/循环/递归/栈/脚本长度没有合理语义，直接拒绝。
    pub fn validate(&self) -> Result<(), String> {
        if self.max_instructions == 0 {
            return Err("max_instructions must be greater than zero".to_owned());
        }
        if self.max_loop_iterations == 0 {
            return Err("max_loop_iterations must be greater than zero".to_owned());
        }
        if self.max_recursion == 0 {
            return Err("max_recursion must be greater than zero".to_owned());
        }
        if self.max_stack_size == 0 {
            return Err("max_stack_size must be greater than zero".to_owned());
        }
        if self.max_script_bytes == 0 {
            return Err("max_script_bytes must be greater than zero".to_owned());
        }
        Ok(())
    }
}
