//! Boa code mode 沙箱：VM 预算、同步工具桥与输出捕获。
//! 不注册文件/网络/进程/宿主模块；唯一宿主能力是 `tools.call`。
//! 执行不可抢占：依赖指令/循环/递归预算终止；异步入口放到阻塞线程。

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use boa_engine::error::{EngineError, RuntimeLimitError};
use boa_engine::object::ObjectInitializer;
use boa_engine::{
    Context, JsError, JsNativeError, JsResult, JsValue, NativeFunction, Source, js_string,
};
use serde_json::{Value, json};

use crate::bridge::CodeModeToolBridge;
use crate::config::CodeModeConfig;
use crate::error::CodeModeError;

/// code mode 执行结果。
#[derive(Clone, Debug, PartialEq)]
pub struct CodeModeOutcome {
    /// 脚本最后一个表达式的 JSON 值；`undefined` 归一为 `null`。
    pub value: Value,
    /// `print`/`console.log` 捕获的文本；超过预算时截断。
    pub output: String,
    pub output_truncated: bool,
    /// 实际发起的工具调用次数（成功或失败都计数）。
    pub tool_calls: u32,
}

/// 一次 code mode 执行器；配置不可变，可跨任务共享。
#[derive(Clone, Debug, Default)]
pub struct CodeMode {
    config: CodeModeConfig,
}

impl CodeMode {
    #[must_use]
    pub fn new(config: CodeModeConfig) -> Self {
        Self { config }
    }

    #[must_use]
    pub fn config(&self) -> &CodeModeConfig {
        &self.config
    }

    /// 在当前线程同步执行；调用方负责专用线程/阻塞任务。
    pub fn run(
        &self,
        source: &str,
        bridge: Arc<dyn CodeModeToolBridge>,
        cwd: &Path,
    ) -> Result<CodeModeOutcome, CodeModeError> {
        self.config
            .validate()
            .map_err(CodeModeError::InvalidConfig)?;
        if source.trim().is_empty() {
            return Err(CodeModeError::EmptyScript);
        }
        if source.len() > self.config.max_script_bytes {
            return Err(CodeModeError::ScriptTooLarge {
                limit: self.config.max_script_bytes,
            });
        }

        let mut context = Context::builder()
            .instructions_remaining(self.config.max_instructions)
            .build()
            .map_err(|error| CodeModeError::Js {
                message: error.to_string(),
            })?;
        let limits = context.runtime_limits_mut();
        limits.set_loop_iteration_limit(self.config.max_loop_iterations);
        limits.set_recursion_limit(self.config.max_recursion);
        limits.set_stack_size_limit(self.config.max_stack_size);

        install_globals(&mut context).map_err(|error| CodeModeError::Js {
            message: error.to_string(),
        })?;

        let host = Rc::new(HostState {
            bridge,
            config: self.config,
            cwd: cwd.to_owned(),
            tool_calls: Cell::new(0),
            tool_budget_exceeded: Cell::new(false),
            output: RefCell::new(String::new()),
            output_truncated: Cell::new(false),
        });
        let _scope = HostScope::install(host.clone());

        let evaluated = context.eval(Source::from_bytes(source));
        let tool_calls = host.tool_calls.get();
        let output = host.output.borrow().clone();
        let output_truncated = host.output_truncated.get();

        if host.tool_budget_exceeded.get() {
            return Err(CodeModeError::ToolBudgetExceeded {
                limit: self.config.max_tool_calls,
            });
        }
        if context.instructions_remaining() == 0 {
            return Err(CodeModeError::InstructionBudgetExceeded);
        }

        let value = match evaluated {
            Ok(value) => value,
            Err(error) => return Err(classify_js_error(error)),
        };
        let value = value
            .to_json(&mut context)
            .map_err(classify_js_error)?
            .unwrap_or(Value::Null);
        let serialized = serde_json::to_vec(&value).map_err(|error| CodeModeError::Js {
            message: error.to_string(),
        })?;
        if serialized.len() > self.config.max_output_bytes {
            return Err(CodeModeError::OutputTooLarge {
                limit: self.config.max_output_bytes,
            });
        }

        Ok(CodeModeOutcome {
            value,
            output,
            output_truncated,
            tool_calls,
        })
    }

    /// 在 tokio 阻塞线程池执行；Boa 的 panic 被隔离为错误。
    pub async fn execute(
        &self,
        source: impl Into<String>,
        bridge: Arc<dyn CodeModeToolBridge>,
        cwd: PathBuf,
    ) -> Result<CodeModeOutcome, CodeModeError> {
        let source = source.into();
        let code_mode = self.clone();
        tokio::task::spawn_blocking(move || code_mode.run(&source, bridge, &cwd))
            .await
            .map_err(|error| CodeModeError::Panicked {
                message: error.to_string(),
            })?
    }
}

struct HostState {
    bridge: Arc<dyn CodeModeToolBridge>,
    config: CodeModeConfig,
    cwd: PathBuf,
    tool_calls: Cell<u32>,
    tool_budget_exceeded: Cell<bool>,
    output: RefCell<String>,
    output_truncated: Cell<bool>,
}

thread_local! {
    static HOST: RefCell<Option<Rc<HostState>>> = const { RefCell::new(None) };
}

/// 保存/恢复上一个 host，支持桥内部再入而不串状态。
struct HostScope {
    previous: Option<Rc<HostState>>,
}

impl HostScope {
    fn install(host: Rc<HostState>) -> Self {
        let previous = HOST.with(|slot| slot.borrow_mut().replace(host));
        Self { previous }
    }
}

impl Drop for HostScope {
    fn drop(&mut self) {
        HOST.with(|slot| {
            *slot.borrow_mut() = self.previous.take();
        });
    }
}

fn install_globals(context: &mut Context) -> JsResult<()> {
    let tools = {
        let mut initializer = ObjectInitializer::new(context);
        initializer.function(
            NativeFunction::from_fn_ptr(call_tool_native),
            js_string!("call"),
            2,
        );
        initializer.build()
    };
    let global = context.global_object();
    global.set(js_string!("tools"), tools, false, context)?;

    let console = {
        let mut initializer = ObjectInitializer::new(context);
        initializer.function(
            NativeFunction::from_fn_ptr(print_native),
            js_string!("log"),
            1,
        );
        initializer.function(
            NativeFunction::from_fn_ptr(print_native),
            js_string!("error"),
            1,
        );
        initializer.build()
    };
    global.set(js_string!("console"), console, false, context)?;
    context.register_global_builtin_callable(
        js_string!("print"),
        1,
        NativeFunction::from_fn_ptr(print_native),
    )?;
    Ok(())
}

fn call_tool_native(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let host = current_host()?;
    let name = args
        .first()
        .and_then(JsValue::as_string)
        .map(|name| name.to_std_string_escaped())
        .unwrap_or_default();
    if name.trim().is_empty() {
        return Err(JsNativeError::typ()
            .with_message("tools.call requires a non-empty tool name")
            .into());
    }
    let arguments = match args.get(1) {
        None => json!({}),
        Some(value) if value.is_undefined() => json!({}),
        Some(value) => value.to_json(context)?.unwrap_or(Value::Null),
    };
    if !arguments.is_object() {
        return Err(JsNativeError::typ()
            .with_message("tools.call arguments must be an object")
            .into());
    }

    let calls = host.tool_calls.get().saturating_add(1);
    host.tool_calls.set(calls);
    if calls > host.config.max_tool_calls {
        host.tool_budget_exceeded.set(true);
        return Err(JsNativeError::error()
            .with_message(format!(
                "tool call budget exhausted (limit {})",
                host.config.max_tool_calls
            ))
            .into());
    }

    let result = host
        .bridge
        .call_tool(&name, arguments, &host.cwd)
        .map_err(|message| {
            JsNativeError::error().with_message(format!("tool `{name}` failed: {message}"))
        })?;
    let serialized = serde_json::to_vec(&result).map_err(|error| {
        JsNativeError::error().with_message(format!("tool `{name}` result is not JSON: {error}"))
    })?;
    if serialized.len() > host.config.max_tool_result_bytes {
        return Err(JsNativeError::error()
            .with_message(format!(
                "tool `{name}` result exceeds {} bytes",
                host.config.max_tool_result_bytes
            ))
            .into());
    }
    JsValue::from_json(&result, context)
}

fn print_native(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let host = current_host()?;
    let mut text = String::new();
    for (index, argument) in args.iter().enumerate() {
        if index > 0 {
            text.push(' ');
        }
        text.push_str(&argument.to_string(context)?.to_std_string_escaped());
    }
    text.push('\n');

    let mut output = host.output.borrow_mut();
    let limit = host.config.max_output_bytes;
    if output.len() + text.len() > limit {
        let remaining = limit.saturating_sub(output.len());
        if remaining > 0 {
            output.push_str(&truncate_utf8(&text, remaining));
        }
        host.output_truncated.set(true);
    } else {
        output.push_str(&text);
    }
    Ok(JsValue::undefined())
}

fn current_host() -> JsResult<Rc<HostState>> {
    HOST.with(|slot| slot.borrow().clone()).ok_or_else(|| {
        JsNativeError::error()
            .with_message("code mode host is not installed")
            .into()
    })
}

fn classify_js_error(error: JsError) -> CodeModeError {
    let budget = match error.as_engine() {
        Some(EngineError::NoInstructionsRemain) => Some(CodeModeError::InstructionBudgetExceeded),
        Some(EngineError::RuntimeLimit(RuntimeLimitError::LoopIteration)) => {
            Some(CodeModeError::LoopBudgetExceeded)
        }
        Some(EngineError::RuntimeLimit(RuntimeLimitError::Recursion)) => {
            Some(CodeModeError::RecursionBudgetExceeded)
        }
        Some(EngineError::RuntimeLimit(RuntimeLimitError::StackSize)) => {
            Some(CodeModeError::StackBudgetExceeded)
        }
        _ => None,
    };
    budget.unwrap_or_else(|| CodeModeError::Js {
        message: error.to_string(),
    })
}

fn truncate_utf8(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

#[cfg(test)]
#[path = "sandbox_test.rs"]
mod tests;
