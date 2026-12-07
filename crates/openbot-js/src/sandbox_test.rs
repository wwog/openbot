use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;

struct NoopBridge;

impl CodeModeToolBridge for NoopBridge {
    fn call_tool(
        &self,
        _name: &str,
        _arguments: Value,
        _cwd: &std::path::Path,
    ) -> Result<Value, String> {
        Ok(json!(null))
    }
}

fn noop_bridge() -> Arc<dyn CodeModeToolBridge> {
    Arc::new(NoopBridge)
}

fn config() -> CodeModeConfig {
    CodeModeConfig {
        max_instructions: 1_000_000,
        ..CodeModeConfig::default()
    }
}

fn run(
    source: &str,
    config: CodeModeConfig,
    bridge: Arc<dyn CodeModeToolBridge>,
) -> Result<CodeModeOutcome, CodeModeError> {
    CodeMode::new(config).run(source, bridge, std::path::Path::new("."))
}

type RecordedCalls = Arc<Mutex<Vec<(String, Value)>>>;

fn echo_bridge() -> (Arc<dyn CodeModeToolBridge>, RecordedCalls) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let recorded = calls.clone();
    let bridge: Arc<dyn CodeModeToolBridge> =
        Arc::new(move |name: &str, args: Value, _: &std::path::Path| {
            recorded
                .lock()
                .unwrap()
                .push((name.to_owned(), args.clone()));
            Ok(json!({ "text": args["text"].clone() }))
        });
    (bridge, calls)
}

#[test]
fn evaluates_expressions_and_captures_print_output() {
    let outcome = run("print('hello', 1); 1 + 2", config(), noop_bridge()).expect("script");
    assert_eq!(outcome.value, json!(3));
    assert_eq!(outcome.output, "hello 1\n");
    assert!(!outcome.output_truncated);
    assert_eq!(outcome.tool_calls, 0);
}

#[test]
fn tool_calls_bridge_json_in_both_directions() {
    let (bridge, calls) = echo_bridge();
    let outcome = run(
        "const result = tools.call('echo', { text: 'hi' }); result.text",
        config(),
        bridge,
    )
    .expect("script");

    assert_eq!(outcome.value, json!("hi"));
    assert_eq!(outcome.tool_calls, 1);
    assert_eq!(
        *calls.lock().unwrap(),
        vec![("echo".to_owned(), json!({ "text": "hi" }))]
    );
}

#[test]
fn tool_arguments_must_be_an_object() {
    let error = run(
        "tools.call('echo', 1)",
        config(),
        Arc::new(|_: &str, _: Value, _: &std::path::Path| panic!("bridge must not be called")),
    )
    .expect_err("invalid args");
    assert!(
        matches!(error, CodeModeError::Js { message } if message.contains("must be an object"))
    );
}

#[test]
fn empty_tool_name_is_rejected() {
    let error = run(
        "tools.call('', {})",
        config(),
        Arc::new(|_: &str, _: Value, _: &std::path::Path| panic!("bridge must not be called")),
    )
    .expect_err("empty name");
    assert!(
        matches!(error, CodeModeError::Js { message } if message.contains("non-empty tool name"))
    );
}

#[test]
fn tool_errors_surface_as_javascript_errors() {
    let bridge: Arc<dyn CodeModeToolBridge> =
        Arc::new(|_: &str, _: Value, _: &std::path::Path| Err("boom".to_owned()));
    let error = run("tools.call('fail', {})", config(), bridge).expect_err("tool error");
    assert!(matches!(error, CodeModeError::Js { message } if message.contains("boom")));
}

#[test]
fn tool_budget_terminates_even_when_the_script_catches_the_error() {
    let mut config = config();
    config.max_tool_calls = 2;
    let (bridge, calls) = echo_bridge();
    let error = run(
        "for (let i = 0; i < 5; i++) { try { tools.call('echo', {}); } catch (e) {} }",
        config,
        bridge,
    )
    .expect_err("tool budget");

    assert_eq!(error, CodeModeError::ToolBudgetExceeded { limit: 2 });
    assert_eq!(calls.lock().unwrap().len(), 2);
}

#[test]
fn output_is_truncated_at_the_byte_budget() {
    let mut config = config();
    config.max_output_bytes = 10;
    let outcome = run("print('abcdefghijklmnop'); null", config, noop_bridge()).expect("script");
    assert_eq!(outcome.output, "abcdefghij");
    assert!(outcome.output_truncated);
}

#[test]
fn large_return_values_terminate_with_output_budget_error() {
    let mut config = config();
    config.max_output_bytes = 10;
    let error = run("'abcdefghijklmnop'", config, noop_bridge()).expect_err("output budget");
    assert_eq!(error, CodeModeError::OutputTooLarge { limit: 10 });
}

#[test]
fn large_tool_results_are_rejected_before_entering_the_vm() {
    let mut config = config();
    config.max_tool_result_bytes = 10;
    let bridge: Arc<dyn CodeModeToolBridge> =
        Arc::new(|_: &str, _: Value, _: &std::path::Path| Ok(json!("abcdefghijklmnop")));
    let error = run("tools.call('big', {})", config, bridge).expect_err("tool result");
    assert!(matches!(error, CodeModeError::Js { message } if message.contains("exceeds")));
}

#[test]
fn instruction_budget_stops_an_infinite_loop() {
    let mut config = config();
    config.max_instructions = 10_000;
    config.max_loop_iterations = u64::MAX;
    let error = run("while (true) {}", config, noop_bridge()).expect_err("instruction budget");
    assert_eq!(error, CodeModeError::InstructionBudgetExceeded);
}

#[test]
fn instruction_budget_cannot_be_caught_and_ignored() {
    let mut config = config();
    config.max_instructions = 10_000;
    config.max_loop_iterations = u64::MAX;
    let error = run(
        "try { while (true) {} } catch (e) { 'caught' }",
        config,
        noop_bridge(),
    )
    .expect_err("caught budget must still terminate");
    assert_eq!(error, CodeModeError::InstructionBudgetExceeded);
}

#[test]
fn loop_budget_stops_long_loops() {
    let mut config = config();
    config.max_loop_iterations = 10;
    let error =
        run("for (let i = 0; i < 1000; i++) {}", config, noop_bridge()).expect_err("loop budget");
    assert_eq!(error, CodeModeError::LoopBudgetExceeded);
}

#[test]
fn recursion_budget_stops_runaway_recursion() {
    let mut config = config();
    config.max_recursion = 16;
    let error =
        run("function f() { f(); } f();", config, noop_bridge()).expect_err("recursion budget");
    assert_eq!(error, CodeModeError::RecursionBudgetExceeded);
}

#[test]
fn sandbox_exposes_no_ambient_host_capabilities() {
    let outcome = run(
        r#"({
            require: typeof require,
            process: typeof process,
            fetch: typeof fetch,
            XMLHttpRequest: typeof XMLHttpRequest,
            Deno: typeof Deno,
            WebAssembly: typeof WebAssembly
        })"#,
        config(),
        noop_bridge(),
    )
    .expect("script");

    assert_eq!(
        outcome.value,
        json!({
            "require": "undefined",
            "process": "undefined",
            "fetch": "undefined",
            "XMLHttpRequest": "undefined",
            "Deno": "undefined",
            "WebAssembly": "undefined"
        })
    );
}

#[test]
fn script_size_empty_and_config_are_validated() {
    let mut config = CodeModeConfig {
        max_script_bytes: 8,
        ..CodeModeConfig::default()
    };
    let error = run("123456789", config, noop_bridge()).unwrap_err();
    assert_eq!(error, CodeModeError::ScriptTooLarge { limit: 8 });

    config.max_script_bytes = 100;
    let error = run("   ", config, noop_bridge()).unwrap_err();
    assert_eq!(error, CodeModeError::EmptyScript);

    let invalid = CodeModeConfig {
        max_instructions: 0,
        ..CodeModeConfig::default()
    };
    let error = run("1", invalid, noop_bridge()).unwrap_err();
    assert!(matches!(error, CodeModeError::InvalidConfig(_)));
}

#[tokio::test]
async fn async_execute_runs_on_a_blocking_thread() {
    let outcome = CodeMode::new(config())
        .execute("21 * 2", noop_bridge(), std::path::PathBuf::from("."))
        .await
        .expect("async script");
    assert_eq!(outcome.value, json!(42));
}

#[tokio::test]
async fn bridge_panics_are_isolated_by_async_execute() {
    struct PanicBridge;

    impl CodeModeToolBridge for PanicBridge {
        fn call_tool(
            &self,
            _name: &str,
            _arguments: Value,
            _cwd: &std::path::Path,
        ) -> Result<Value, String> {
            panic!("bridge panic");
        }
    }

    let error = CodeMode::new(config())
        .execute(
            "tools.call('panic', {})",
            Arc::new(PanicBridge),
            std::path::PathBuf::from("."),
        )
        .await
        .expect_err("panic must not escape the worker");
    assert!(matches!(error, CodeModeError::Panicked { .. }), "{error:?}");
}
