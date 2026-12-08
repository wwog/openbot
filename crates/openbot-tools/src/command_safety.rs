//! 命令安全评估：危险命令识别 + codex 同款只读命令白名单。
//! 负责把 argv 判成 AutoApprove/AskUser/Reject；不负责审批等待、沙箱执行。
//! `bash -lc` 只接受“纯词命令 + 安全操作符”的脚本，动态词/重定向/控制流一律拒绝。

use std::path::PathBuf;

use openbot_core::ApprovalPolicy;
use serde_json::Value;
use tree_sitter::{Node, Parser, Tree};
use tree_sitter_bash::LANGUAGE as BASH;

/// 安全评估结果；worker 据此跳过/发起审批或直接拒绝。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandSafety {
    /// 已知只读命令，且策略允许自动执行。
    AutoApprove,
    /// 需要用户审批；审批文案由 worker 生成。
    AskUser,
    /// 策略禁止（例如危险命令 + approval=never）。
    Reject { reason: String },
}

/// 危险命令类别；用于日志与审批文案。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DangerousCommand {
    /// `rm -f` 及其包装（sudo/env/trap/shell -c）。
    ForcedRm,
    Other,
}

const MAX_WRAPPER_DEPTH: usize = 8;

/// 判断命令是否明显危险；包装器会递归检查。
#[must_use]
pub fn is_dangerous_command(command: &[String]) -> Option<DangerousCommand> {
    dangerous_with_depth(command, 0)
}

fn dangerous_with_depth(command: &[String], depth: usize) -> Option<DangerousCommand> {
    if depth > MAX_WRAPPER_DEPTH {
        return Some(DangerousCommand::Other);
    }
    if let Some(found) = dangerous_direct(command, depth) {
        return Some(found);
    }
    // shell -lc 里嵌套的字面命令也要检查；动态词被整段忽略。
    parse_shell_lc_literal_commands(command).and_then(|commands| {
        commands
            .iter()
            .find_map(|command| dangerous_with_depth(command, depth + 1))
    })
}

fn dangerous_direct(command: &[String], depth: usize) -> Option<DangerousCommand> {
    let cmd0 = command
        .first()
        .and_then(|command| executable_name_lookup_key(command));
    match cmd0.as_deref() {
        Some("rm") if rm_args_include_force(&command[1..]) => Some(DangerousCommand::ForcedRm),
        Some("sudo") => dangerous_with_depth(&command[1..], depth + 1),
        Some("env") => dangerous_env(command, depth),
        Some("trap") => dangerous_trap(command, depth),
        _ => None,
    }
}

fn dangerous_env(command: &[String], depth: usize) -> Option<DangerousCommand> {
    let mut index = 1;
    while let Some(argument) = command.get(index) {
        if argument == "--" {
            index += 1;
            break;
        }
        if matches!(argument.as_str(), "-i" | "--ignore-environment")
            || argument
                .split_once('=')
                .is_some_and(|(name, _)| !name.is_empty() && !name.starts_with('-'))
        {
            index += 1;
            continue;
        }
        break;
    }
    dangerous_with_depth(&command[index..], depth + 1)
}

fn dangerous_trap(command: &[String], depth: usize) -> Option<DangerousCommand> {
    let mut index = 1;
    if command.get(index).is_some_and(|arg| arg == "--") {
        index += 1;
    }
    let action = command
        .get(index)
        .filter(|action| !action.starts_with('-'))?;
    dangerous_with_depth(
        &["sh".to_owned(), "-c".to_owned(), action.clone()],
        depth + 1,
    )
}

fn rm_args_include_force(args: &[String]) -> bool {
    args.iter()
        .take_while(|arg| arg.as_str() != "--")
        .any(|arg| {
            arg == "--force"
                || arg
                    .strip_prefix('-')
                    .is_some_and(|flags| !flags.starts_with('-') && flags.contains('f'))
        })
}

/// codex 的只读命令白名单；`git` 永远不自动批准（仓库配置可执行 helper）。
#[must_use]
pub fn is_known_safe_command(command: &[String]) -> bool {
    let command = command
        .iter()
        .map(|arg| {
            if arg == "zsh" {
                "bash".to_owned()
            } else {
                arg.clone()
            }
        })
        .collect::<Vec<_>>();
    if is_safe_to_call_with_exec(&command) {
        return true;
    }
    // `bash -lc "ls && pwd"`：每个纯词命令都必须安全。
    if let Some(commands) = parse_shell_lc_plain_commands(&command)
        && !commands.is_empty()
        && commands
            .iter()
            .all(|command| is_safe_to_call_with_exec(command))
    {
        return true;
    }
    false
}

fn is_safe_to_call_with_exec(command: &[String]) -> bool {
    let Some(cmd0) = command
        .first()
        .and_then(|arg| executable_name_lookup_key(arg))
    else {
        return false;
    };
    match cmd0.as_str() {
        "cat" | "cd" | "cut" | "echo" | "expr" | "false" | "grep" | "head" | "id" | "ls" | "nl"
        | "paste" | "pwd" | "rev" | "seq" | "stat" | "tail" | "tr" | "true" | "uname" | "uniq"
        | "wc" | "which" | "whoami" => true,
        "base64" => !command.iter().skip(1).any(|arg| {
            matches!(arg.as_str(), "-o" | "--output")
                || arg.starts_with("--output=")
                || (arg.starts_with("-o") && arg != "-o")
        }),
        "find" => {
            const UNSAFE: &[&str] = &[
                "-exec", "-execdir", "-ok", "-okdir", "-delete", "-fls", "-fprint", "-fprint0",
                "-fprintf",
            ];
            !command.iter().any(|arg| UNSAFE.contains(&arg.as_str()))
        }
        "rg" => {
            const UNSAFE_WITH_ARGS: &[&str] = &["--pre", "--hostname-bin"];
            const UNSAFE: &[&str] = &["--search-zip", "-z"];
            !command.iter().any(|arg| {
                UNSAFE.contains(&arg.as_str())
                    || UNSAFE_WITH_ARGS
                        .iter()
                        .any(|option| arg == option || arg.starts_with(&format!("{option}=")))
            })
        }
        "sed" => {
            command.len() <= 4
                && command.get(1).map(String::as_str) == Some("-n")
                && is_valid_sed_n_arg(command.get(2).map(String::as_str))
        }
        _ => false,
    }
}

fn is_valid_sed_n_arg(arg: Option<&str>) -> bool {
    let Some(arg) = arg else {
        return false;
    };
    let Some(number) = arg.strip_suffix('p') else {
        return false;
    };
    match number.split_once(',') {
        Some((start, end)) => {
            !start.is_empty()
                && start.chars().all(|ch| ch.is_ascii_digit())
                && !end.is_empty()
                && end.chars().all(|ch| ch.is_ascii_digit())
        }
        None => !number.is_empty() && number.chars().all(|ch| ch.is_ascii_digit()),
    }
}

fn executable_name_lookup_key(raw: &str) -> Option<String> {
    raw.rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}

/// 从 exec_command 参数构造真实 argv；与执行路径共用同一规则。
#[must_use]
pub fn exec_command_argv(args: &Value) -> Option<Vec<String>> {
    let cmd = args
        .get("cmd")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|cmd| !cmd.is_empty())?;
    let shell = args
        .get("shell")
        .and_then(Value::as_str)
        .filter(|shell| !shell.trim().is_empty())
        .unwrap_or("/bin/sh");
    let login = args.get("login").and_then(Value::as_bool).unwrap_or(true);
    let flag = if login { "-lc" } else { "-c" };
    Some(vec![shell.to_owned(), flag.to_owned(), cmd.to_owned()])
}

/// 对一次 exec_command 做安全评估；`session_approved` 来自 session 级命令缓存。
#[must_use]
pub fn assess_exec_command(
    args: &Value,
    approval: &ApprovalPolicy,
    session_approved: bool,
) -> CommandSafety {
    let Some(argv) = exec_command_argv(args) else {
        return CommandSafety::Reject {
            reason: "empty command".into(),
        };
    };
    assess_command_safety(&argv, approval, session_approved)
}

/// codex 语义：危险命令永远不自动执行；已知安全命令可跳过审批。
#[must_use]
pub fn assess_command_safety(
    argv: &[String],
    approval: &ApprovalPolicy,
    session_approved: bool,
) -> CommandSafety {
    let dangerous = is_dangerous_command(argv);
    if dangerous.is_some() {
        return match approval {
            ApprovalPolicy::Never => CommandSafety::Reject {
                reason: "dangerous command is forbidden by approval policy `never`".into(),
            },
            _ => CommandSafety::AskUser,
        };
    }
    if matches!(approval, ApprovalPolicy::Always) {
        return CommandSafety::AskUser;
    }
    if matches!(approval, ApprovalPolicy::PerTool { tools } if tools.iter().any(|tool| tool == "exec_command"))
    {
        return CommandSafety::AskUser;
    }
    if session_approved || is_known_safe_command(argv) {
        return CommandSafety::AutoApprove;
    }
    if matches!(approval, ApprovalPolicy::Never) {
        CommandSafety::AutoApprove
    } else {
        CommandSafety::AskUser
    }
}

fn parse_shell_lc_plain_commands(command: &[String]) -> Option<Vec<Vec<String>>> {
    let (_, script) = extract_shell_command(command)?;
    let tree = try_parse_shell(script)?;
    // 只接受纯词命令 + &&/||/;/|，拒绝重定向、替换、控制流。
    if tree.root_node().has_error() {
        return None;
    }
    const ALLOWED_KINDS: &[&str] = &[
        "program",
        "list",
        "pipeline",
        "command",
        "command_name",
        "word",
        "string",
        "string_content",
        "raw_string",
        "number",
        "concatenation",
    ];
    const ALLOWED_PUNCT: &[&str] = &["&&", "||", ";", "|", "\"", "'"];
    let root = tree.root_node();
    let mut stack = vec![root];
    let mut commands = Vec::new();
    while let Some(node) = stack.pop() {
        if node.is_named() {
            if !ALLOWED_KINDS.contains(&node.kind()) {
                return None;
            }
            if matches!(node.kind(), "word" | "number") && !is_literal_word(node, script) {
                return None;
            }
            if node.kind() == "command" {
                commands.push(node);
            }
        } else {
            if node.kind().chars().any(|ch| "&;|".contains(ch))
                && !ALLOWED_PUNCT.contains(&node.kind())
            {
                return None;
            }
            if !(ALLOWED_PUNCT.contains(&node.kind()) || node.kind().trim().is_empty()) {
                return None;
            }
        }
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            stack.push(child);
        }
    }
    commands.sort_by_key(Node::start_byte);
    commands
        .into_iter()
        .map(|node| parse_plain_command(node, script))
        .collect()
}

fn parse_shell_lc_literal_commands(command: &[String]) -> Option<Vec<Vec<String>>> {
    let (_, script) = extract_shell_command(command)?;
    let tree = try_parse_shell(script)?;
    let root = tree.root_node();
    if root.has_error() {
        return None;
    }
    let mut commands = Vec::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if node.kind() == "command"
            && let Some(command) = parse_literal_command(node, script)
        {
            commands.push(command);
        }
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            stack.push(child);
        }
    }
    Some(commands)
}

/// 只把 `"..."`/`'...'`/裸词当成字面量；`$VAR`、`$(...)` 等动态词不进入结果。
fn parse_plain_command(command: Node<'_>, src: &str) -> Option<Vec<String>> {
    if command.kind() != "command" {
        return None;
    }
    let mut words = Vec::new();
    let mut cursor = command.walk();
    for child in command.named_children(&mut cursor) {
        match child.kind() {
            "command_name" => {
                let word = child.named_child(0)?;
                if word.kind() != "word" {
                    return None;
                }
                words.push(word.utf8_text(src.as_bytes()).ok()?.to_owned());
            }
            "word" | "number" => {
                if !is_literal_word(child, src) {
                    return None;
                }
                words.push(child.utf8_text(src.as_bytes()).ok()?.to_owned());
            }
            "string" => words.push(parse_double_quoted(child, src)?),
            "raw_string" => words.push(parse_raw_string(child, src)?),
            "concatenation" => words.push(parse_concatenation(child, src)?),
            _ => return None,
        }
    }
    Some(words)
}

fn parse_literal_command(command: Node<'_>, src: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut cursor = command.walk();
    for child in command.named_children(&mut cursor) {
        match child.kind() {
            "command_name" => {
                if let Some(word) = child.named_child(0)
                    && word.kind() == "word"
                {
                    words.push(word.utf8_text(src.as_bytes()).ok()?.to_owned());
                }
            }
            "word" if is_literal_word(child, src) => {
                words.push(child.utf8_text(src.as_bytes()).ok()?.to_owned());
            }
            "string" => {
                if let Some(word) = parse_double_quoted(child, src) {
                    words.push(word);
                }
            }
            "raw_string" => {
                if let Some(word) = parse_raw_string(child, src) {
                    words.push(word);
                }
            }
            _ => {}
        }
    }
    (!words.is_empty()).then_some(words)
}

fn parse_double_quoted(node: Node<'_>, src: &str) -> Option<String> {
    // 含变量/替换的双引号不是字面量；解析失败返回 None。
    let mut value = String::new();
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "string_content" => value.push_str(child.utf8_text(src.as_bytes()).ok()?),
            "escape_sequence" => {
                let text = child.utf8_text(src.as_bytes()).ok()?;
                value.push_str(match text {
                    "\\\"" => "\"",
                    "\\\\" => "\\",
                    "\\$" => "$",
                    "\\`" => "`",
                    _ => return None,
                });
            }
            _ => return None,
        }
    }
    Some(value)
}

fn parse_raw_string(node: Node<'_>, src: &str) -> Option<String> {
    let text = node.utf8_text(src.as_bytes()).ok()?;
    text.strip_prefix('\'')
        .and_then(|text| text.strip_suffix('\''))
        .map(str::to_owned)
}

fn parse_concatenation(node: Node<'_>, src: &str) -> Option<String> {
    let mut value = String::new();
    let mut cursor = node.walk();
    for part in node.named_children(&mut cursor) {
        match part.kind() {
            "word" | "number" if is_literal_word(part, src) => {
                value.push_str(part.utf8_text(src.as_bytes()).ok()?);
            }
            "string" => value.push_str(&parse_double_quoted(part, src)?),
            "raw_string" => value.push_str(&parse_raw_string(part, src)?),
            _ => return None,
        }
    }
    (!value.is_empty()).then_some(value)
}

fn is_literal_word(node: Node<'_>, src: &str) -> bool {
    node.utf8_text(src.as_bytes())
        .is_ok_and(|text| !text.contains(['$', '`', '*', '?', '[', ']', '{', '}', '\\']))
}

fn extract_shell_command(command: &[String]) -> Option<(&str, &str)> {
    let [shell, flag, script] = command else {
        return None;
    };
    if !matches!(flag.as_str(), "-lc" | "-c") {
        return None;
    }
    if !is_posix_shell(shell) {
        return None;
    }
    Some((shell, script))
}

fn is_posix_shell(shell: &str) -> bool {
    matches!(
        PathBuf::from(shell)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(shell),
        "bash" | "zsh" | "sh" | "dash" | "ksh"
    )
}

fn try_parse_shell(script: &str) -> Option<Tree> {
    let mut parser = Parser::new();
    parser.set_language(&BASH.into()).ok()?;
    parser.parse(script, None)
}

#[cfg(test)]
#[path = "command_safety_test.rs"]
mod tests;
