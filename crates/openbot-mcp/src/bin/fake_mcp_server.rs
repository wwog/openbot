//! 测试用的最小 MCP stdio server；只实现 initialize 与 tools 能力。
//! 不属于生产路径；由 `tests/stdio_e2e.rs` 通过 `CARGO_BIN_EXE` 启动。
//! 行为刻意保持确定性：分页、内容块和崩溃路径都由 e2e 断言锁定。

use std::io::{BufRead, Write};

use serde_json::{Value, json};

fn main() {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();

    for line in stdin.lock().lines() {
        let Ok(line) = line else {
            return;
        };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(id) = message.get("id").cloned() else {
            // 通知不需要响应。
            continue;
        };
        let method = message.get("method").and_then(Value::as_str).unwrap_or("");

        let response = match method {
            "initialize" => success(
                id,
                json!({
                    "protocolVersion": "2025-06-18",
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": { "name": "fake-mcp", "version": "0.1.0" },
                    "instructions": "fake stdio server"
                }),
            ),
            "tools/list" => success(
                id,
                json!({
                    "tools": [
                        {
                            "name": "echo",
                            "description": "Echo text back",
                            "inputSchema": {
                                "type": "object",
                                "properties": { "text": { "type": "string" } },
                                "required": ["text"]
                            }
                        },
                        {
                            "name": "crash",
                            "description": "Terminate the server process",
                            "inputSchema": { "type": "object", "properties": {} }
                        },
                        {
                            "name": "env",
                            "description": "Report whether an environment variable is set",
                            "inputSchema": {
                                "type": "object",
                                "properties": { "name": { "type": "string" } },
                                "required": ["name"]
                            }
                        }
                    ]
                }),
            ),
            "tools/call" => match tool_call(&message) {
                Ok(result) => success(id, result),
                Err((code, message)) => failure(id, code, &message),
            },
            other => failure(id, -32601, &format!("unknown method `{other}`")),
        };
        let _ = writeln!(stdout, "{response}");
        let _ = stdout.flush();
    }
}

fn tool_call(message: &Value) -> Result<Value, (i64, String)> {
    let name = message["params"]["name"].as_str().unwrap_or("");
    match name {
        "echo" => {
            let text = message["params"]["arguments"]["text"]
                .as_str()
                .unwrap_or("");
            Ok(json!({
                "content": [{ "type": "text", "text": format!("echo: {text}") }],
                "isError": false
            }))
        }
        "crash" => std::process::exit(7),
        "env" => {
            let variable = message["params"]["arguments"]["name"]
                .as_str()
                .unwrap_or("");
            let text = if std::env::var_os(variable).is_some() {
                "set"
            } else {
                "unset"
            };
            Ok(json!({
                "content": [{ "type": "text", "text": text }],
                "isError": false
            }))
        }
        other => Err((-32602, format!("unknown tool `{other}`"))),
    }
}

fn success(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn failure(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message }
    })
}
