//! exec_command 的策略辅助：argv 构造、单命令额外权限、风险分级。
//! 只做纯函数判断；不执行进程、不访问文件系统。
//! 风险分级只用于审批提示，不是安全边界。

use openbot_core::RiskLevel;
use serde_json::Value;

/// 把 `shell/login/cmd` 转成实际 argv；PTY 由 exec_command 的 stdio 提供，不再包 `script`。
pub(crate) fn build_argv(shell: &str, login: bool, cmd: &str) -> Vec<String> {
    let shell_args = if login {
        vec!["-lc".to_owned(), cmd.to_owned()]
    } else {
        vec!["-c".to_owned(), cmd.to_owned()]
    };
    std::iter::once(shell.to_owned())
        .chain(shell_args)
        .collect()
}

/// 单命令额外权限：只在这一条命令的沙箱画像里生效，不写回 session。
pub(crate) fn apply_additional_permissions(
    security: &mut openbot_core::SecurityProfile,
    args: &Value,
) {
    let Some(permissions) = args.get("additional_permissions") else {
        return;
    };
    if permissions
        .pointer("/network/enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        security.network = true;
    }
    for field in ["read", "write"] {
        let paths = permissions
            .pointer(&format!("/file_system/{field}"))
            .and_then(Value::as_array)
            .map(|paths| {
                paths
                    .iter()
                    .filter_map(Value::as_str)
                    .map(std::path::PathBuf::from)
                    .filter(|path| path.is_absolute())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let target = if field == "read" {
            &mut security.readable_roots
        } else {
            &mut security.writable_roots
        };
        for path in paths {
            if !target.contains(&path) {
                target.push(path);
            }
        }
    }
}

const READ_ONLY_COMMANDS: &[&str] = &[
    "ls", "pwd", "cat", "head", "tail", "wc", "rg", "grep", "find", "which", "echo", "printf",
    "du", "df", "stat", "file", "sed",
];

const HIGH_RISK_MARKERS: &[&str] = &[
    "rm ",
    "rmdir",
    "mv ",
    "dd ",
    "mkfs",
    "sudo",
    "chmod",
    "chown",
    "kill",
    "pkill",
    "git push",
    "git reset",
    "git checkout",
    "git clean",
    "npm install",
    "pnpm install",
    "yarn add",
    "cargo install",
    "curl",
    "wget",
    "tee ",
    ">",
    ">>",
];

pub(crate) fn classify(command: &str) -> RiskLevel {
    let lower = command.to_ascii_lowercase();
    if lower.trim().is_empty() {
        return RiskLevel::High;
    }
    if HIGH_RISK_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
    {
        return RiskLevel::High;
    }
    let all_read_only = lower
        .split(['|', ';', '&'])
        .filter(|segment| !segment.trim().is_empty())
        .all(|segment| {
            segment
                .split_whitespace()
                .next()
                .is_some_and(|word| READ_ONLY_COMMANDS.contains(&word))
        });
    if all_read_only {
        RiskLevel::Low
    } else {
        RiskLevel::Medium
    }
}

#[cfg(test)]
#[path = "exec_policy_test.rs"]
mod tests;
