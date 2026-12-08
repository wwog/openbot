//! macOS Seatbelt 沙箱后端：把 SecurityProfile 编译成 sandbox-exec profile。
//! 负责：策略文本、可写根参数、网络/文件拒绝规则、拒绝信号识别。
//! 不负责：路径是否在 workspace 内（exec_command 负责）、进程 rlimit/env。
//! 策略骨架与 `policies/*.sbpl` 来自 codex-rs（Apache-2.0），按 OpenBot 类型重构。
//! 非 macOS 构建只保留策略编译函数供单测/诊断，运行时一律返回 Unavailable。

// 策略编译在非 macOS 上不被运行时调用，但测试仍要覆盖 glob/策略文本。
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::path::{Path, PathBuf};

use openbot_core::{
    SandboxAvailability, SandboxCommand, SandboxError, SandboxMode, SandboxNetwork, SandboxRequest,
    SandboxType, SecurityProfile,
};

const MACOS_SEATBELT_BASE_POLICY: &str = include_str!("policies/seatbelt_base_policy.sbpl");
const MACOS_SEATBELT_NETWORK_POLICY: &str = include_str!("policies/seatbelt_network_policy.sbpl");
const MACOS_SEATBELT_PREFERENCES_POLICY: &str =
    include_str!("policies/seatbelt_preferences_policy.sbpl");
const MACOS_RESTRICTED_READ_ONLY_PLATFORM_DEFAULTS: &str =
    include_str!("policies/seatbelt_read_only_platform_defaults.sbpl");

/// 只认 `/usr/bin/sandbox-exec`；PATH 上的同名程序可被注入。
pub const SEATBELT_EXECUTABLE: &str = "/usr/bin/sandbox-exec";

/// 这些目录默认不可读：凭据泄露比“全盘可读”的风险更高。
const SENSITIVE_HOME_DIRS: &[&str] = &[".ssh", ".aws", ".gnupg", ".config/gh", ".netrc"];

/// 平台后端标识。
#[must_use]
pub fn backend() -> SandboxType {
    SandboxType::MacosSeatbelt
}

/// 探测结果按进程缓存；每次 availability() 都启动 sandbox-exec 会拖慢组合根启动。
#[cfg(target_os = "macos")]
struct ApplyProbe {
    ok: bool,
    reason: Option<String>,
}

#[cfg(target_os = "macos")]
static APPLY_PROBE: std::sync::OnceLock<ApplyProbe> = std::sync::OnceLock::new();

/// 只探测「能否 apply」，不探测策略语义：进程缺少 entitlement 时，
/// `/usr/bin/sandbox-exec` 存在也会以 `sandbox_apply: Operation not permitted` 退出。
/// 若只看文件存在，组合根会误以为沙箱可用，直到真正执行命令才失败。
#[cfg(target_os = "macos")]
fn apply_probe() -> &'static ApplyProbe {
    APPLY_PROBE.get_or_init(|| {
        if !Path::new(SEATBELT_EXECUTABLE).is_file() {
            return ApplyProbe {
                ok: false,
                reason: Some(format!("{SEATBELT_EXECUTABLE} is missing")),
            };
        }
        match std::process::Command::new(SEATBELT_EXECUTABLE)
            .args(["-p", "(version 1)(allow default)", "--", "/usr/bin/true"])
            .output()
        {
            Ok(output) if output.status.success() => ApplyProbe {
                ok: true,
                reason: None,
            },
            Ok(output) => ApplyProbe {
                ok: false,
                reason: Some(format!(
                    "{SEATBELT_EXECUTABLE} cannot apply a seatbelt profile: {}",
                    probe_diagnostic(&output.stderr)
                )),
            },
            Err(error) => ApplyProbe {
                ok: false,
                reason: Some(format!("{SEATBELT_EXECUTABLE} probe failed: {error}")),
            },
        }
    })
}

/// stderr 只取首行并截断，避免把平台诊断原文带进对外错误与指标标签。
#[cfg(target_os = "macos")]
fn probe_diagnostic(stderr: &[u8]) -> String {
    let line = String::from_utf8_lossy(stderr)
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_owned();
    if line.is_empty() {
        "no diagnostic".to_owned()
    } else {
        line.chars().take(160).collect()
    }
}

/// `sandbox-exec` 是否存在且当前进程能否真正 apply 策略。
#[must_use]
pub fn availability() -> SandboxAvailability {
    #[cfg(target_os = "macos")]
    {
        let probe = apply_probe();
        SandboxAvailability {
            backend: backend(),
            available: probe.ok,
            reason: probe.reason.clone(),
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        SandboxAvailability {
            backend: backend(),
            available: false,
            reason: Some("seatbelt is only available on macOS".into()),
        }
    }
}

/// 包装命令；`DangerFullAccess` 原样返回，其他模式生成 seatbelt argv。
pub fn prepare(request: &SandboxRequest<'_>) -> Result<SandboxCommand, SandboxError> {
    let program = request.program()?;
    if request.policy.sandbox == SandboxMode::DangerFullAccess {
        return Ok(SandboxCommand {
            backend: SandboxType::None,
            program: program.to_owned(),
            args: request.argv[1..].to_vec(),
            env: Vec::new(),
        });
    }
    #[cfg(not(target_os = "macos"))]
    {
        return Err(SandboxError::Unavailable(
            "seatbelt is only available on macOS".into(),
        ));
    }
    #[cfg(target_os = "macos")]
    {
        let profile = build_profile(request)?;
        let mut args = vec!["-p".to_owned(), profile.policy];
        args.extend(
            profile
                .params
                .iter()
                .map(|(key, path)| format!("-D{key}={}", path.to_string_lossy())),
        );
        args.push("--".to_owned());
        args.extend(request.argv.iter().cloned());
        Ok(SandboxCommand {
            backend: backend(),
            program: SEATBELT_EXECUTABLE.to_owned(),
            args,
            env: Vec::new(),
        })
    }
}

struct Profile {
    policy: String,
    params: Vec<(String, PathBuf)>,
}

#[cfg(target_os = "macos")]
fn build_profile(request: &SandboxRequest<'_>) -> Result<Profile, SandboxError> {
    let policy = request.policy;
    let cwd = normalized(request.cwd);
    let mut sections = vec![MACOS_SEATBELT_BASE_POLICY.to_owned()];
    sections.push("; allow read-only file operations\n(allow file-read*)".to_owned());

    let mut params = Vec::new();
    let writable = if policy.sandbox == SandboxMode::ReadOnly {
        Vec::new()
    } else {
        writable_roots(&cwd, policy)
    };
    if !writable.is_empty() {
        let rules = writable
            .iter()
            .enumerate()
            .map(|(index, _)| format!("(subpath (param \"WRITABLE_ROOT_{index}\"))"))
            .collect::<Vec<_>>()
            .join(" ");
        sections.push(format!(
            "; writable roots from workspace and session grants\n(allow file-write* {rules})"
        ));
        // 可写根本身不能被沙箱进程替换/删除，否则下一次策略生成的边界会漂移。
        sections.extend(writable.iter().enumerate().map(|(index, _)| {
            format!(
                "(deny file-write-unlink (require-all (literal (param \"WRITABLE_ROOT_{index}\")) (vnode-type DIRECTORY)))"
            )
        }));
        for (index, root) in writable.iter().enumerate() {
            params.push((format!("WRITABLE_ROOT_{index}"), root.clone()));
        }
    }

    sections.push(network_policy(request.network));
    sections.push(MACOS_SEATBELT_PREFERENCES_POLICY.to_owned());
    sections.push(MACOS_RESTRICTED_READ_ONLY_PLATFORM_DEFAULTS.to_owned());
    sections.push("(allow file-read* (subpath \"/Applications\"))".to_owned());

    // 凭据目录：即使全盘可读也显式拒绝；deny 优先于 allow。
    if let Ok(home) = std::env::var("HOME") {
        for relative in SENSITIVE_HOME_DIRS {
            let path = Path::new(&home).join(relative);
            if path.exists() {
                sections.push(format!(
                    "(deny file-read* file-write* (subpath \"{}\"))",
                    sbpl_escape(&normalized(&path).to_string_lossy())
                ));
            }
        }
    }

    // cwd 由全盘读覆盖；不要再加更具体的 allow，否则会盖过 unreadable glob 的 deny。
    let unreadable = build_unreadable_glob_policy(&policy.unreadable_globs);
    if !unreadable.is_empty() {
        sections.push(unreadable);
    }

    // 关闭 XPC 服务发现，避免平台服务绕过文件策略。
    sections.push("(deny mach-lookup (xpc-service-name-prefix \"\"))".to_owned());

    if policy.sandbox != SandboxMode::DangerFullAccess {
        // F_MAKECOMPRESSED/F_TRANSFEREXTENTS 能通过只读 fd 改文件。
        sections.push("(deny system-fcntl (fcntl-command 80 110))".to_owned());
    }
    if request.tty {
        // 防止向 resume 的父 shell 注入输入。
        sections.push(format!(
            "(deny file-ioctl (ioctl-command {}))",
            libc::TIOCSTI
        ));
    }

    Ok(Profile {
        policy: sections.join("\n"),
        params,
    })
}

fn network_policy(network: SandboxNetwork) -> String {
    match network {
        SandboxNetwork::Disabled => String::new(),
        SandboxNetwork::Full => format!(
            "(allow network-outbound)\n(allow network-inbound)\n\
             (allow mach-lookup (global-name \"com.apple.TrustEvaluationAgent\"))\n\
             {MACOS_SEATBELT_NETWORK_POLICY}"
        ),
        SandboxNetwork::Proxy(addr) => format!(
            "(allow network-outbound (remote ip \"localhost:{}\"))\n\
             (allow mach-lookup (global-name \"com.apple.TrustEvaluationAgent\"))\n\
             {MACOS_SEATBELT_NETWORK_POLICY}",
            addr.port()
        ),
    }
}

fn writable_roots(cwd: &Path, policy: &SecurityProfile) -> Vec<PathBuf> {
    let mut roots = vec![cwd.to_path_buf()];
    roots.extend(
        policy
            .explicit_writable_roots()
            .iter()
            .map(|root| normalized(root)),
    );
    // 编译/测试工具普遍需要临时目录；只在真实存在时加入。
    for candidate in [
        "/tmp",
        "/private/tmp",
        "/var/folders",
        "/private/var/folders",
    ] {
        let path = PathBuf::from(candidate);
        if path.exists() {
            roots.push(normalized(&path));
        }
    }
    roots.sort();
    roots.dedup();
    roots
}

/// 解析顶层系统别名（/tmp -> /private/tmp），但保留不可控的嵌套符号链接原样。
fn normalized(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn sbpl_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

/// 把 unreadable glob 编译成读/写 deny；字面目录同时保护其子树与祖先 rename。
fn build_unreadable_glob_policy(globs: &[String]) -> String {
    let mut rules = Vec::new();
    for glob in globs {
        let Some(pattern) = normalize_glob(glob) else {
            continue;
        };
        let Some(mut regex) = glob_to_regex(&pattern) else {
            continue;
        };
        let global_literal_basename = pattern.strip_prefix("/**/").is_some_and(|name| {
            !matches!(name, "" | "." | "..")
                && !name.contains(['/', '*', '?', '[', ']', '{', '}', '\\'])
        });
        if global_literal_basename {
            regex.pop();
            regex.push_str("(/.*)?$");
        }
        let regex = regex.replace('"', "\\\"");
        rules.push(format!("(deny file-read* (regex #\"{regex}\"))"));
        rules.push(format!("(deny file-write* (regex #\"{regex}\"))"));
        if global_literal_basename {
            continue;
        }
        for ancestor in Path::new(&pattern).ancestors().skip(1) {
            let Some(regex) = ancestor.to_str().and_then(glob_to_regex) else {
                continue;
            };
            let regex = regex.replace('"', "\\\"");
            rules.push(format!(
                "(deny file-write-unlink (require-all (vnode-type DIRECTORY) (regex #\"{regex}\")))"
            ));
        }
    }
    rules.join("\n")
}

fn normalize_glob(glob: &str) -> Option<String> {
    let mut pattern = glob.trim().to_owned();
    if pattern.is_empty() {
        return None;
    }
    if let Some(rest) = pattern.strip_prefix("~/") {
        let home = std::env::var("HOME").ok()?;
        pattern = format!("{home}/{rest}");
    }
    if !pattern.starts_with('/') && !pattern.starts_with("**/") {
        pattern = format!("**/{pattern}");
    }
    Some(pattern)
}

/// 字面模式按子树匹配；含 glob 时把 `*`/`?`/字符类/brace 翻译成 seatbelt 正则。
fn glob_to_regex(pattern: &str) -> Option<String> {
    use std::collections::VecDeque;

    if pattern.is_empty() {
        return None;
    }
    let mut regex = String::from("^");
    let mut chars = pattern.chars().collect::<VecDeque<_>>();
    let mut saw_glob = false;
    let mut alternate_depth = 0;

    while let Some(ch) = chars.pop_front() {
        match ch {
            '*' => {
                saw_glob = true;
                if chars.front() == Some(&'*') {
                    chars.pop_front();
                    if chars.front() == Some(&'/') {
                        chars.pop_front();
                        regex.push_str("(.*/)?");
                    } else {
                        regex.push_str(".*");
                    }
                } else {
                    regex.push_str("[^/]*");
                }
            }
            '?' => {
                saw_glob = true;
                regex.push_str("[^/]");
            }
            '\\' => {
                if let Some(escaped) = chars.pop_front() {
                    regex.push_str(&regex_lite::escape(&escaped.to_string()));
                } else {
                    regex.push_str("\\\\");
                }
            }
            '{' => {
                saw_glob = true;
                alternate_depth += 1;
                regex.push('(');
            }
            '}' if alternate_depth > 0 => {
                alternate_depth -= 1;
                regex.push(')');
            }
            ',' if alternate_depth > 0 => regex.push('|'),
            '[' => {
                saw_glob = true;
                let mut class = Vec::new();
                let mut closed = false;
                while let Some(class_ch) = chars.pop_front() {
                    if class_ch == ']' {
                        closed = true;
                        break;
                    }
                    class.push(class_ch);
                }
                if !closed {
                    regex.push_str("\\[");
                    for class_ch in class.into_iter().rev() {
                        chars.push_front(class_ch);
                    }
                    continue;
                }
                regex.push('[');
                let mut class_chars = class.into_iter();
                if let Some(first) = class_chars.next() {
                    match first {
                        '!' => regex.push('^'),
                        '^' => regex.push_str("\\^"),
                        _ => regex.push(first),
                    }
                }
                for class_ch in class_chars {
                    match class_ch {
                        '\\' => regex.push_str("\\\\"),
                        _ => regex.push(class_ch),
                    }
                }
                regex.push(']');
            }
            ']' => {
                saw_glob = true;
                regex.push_str("\\]");
            }
            _ => regex.push_str(&regex_lite::escape(&ch.to_string())),
        }
    }

    for _ in 0..alternate_depth {
        regex.push(')');
    }
    if !saw_glob {
        regex.push_str("(/.*)?");
    }
    regex.push('$');
    Some(regex)
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
