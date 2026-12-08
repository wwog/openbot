//! macOS seatbelt 后端测试：策略文本、glob 编译、真实 sandbox-exec 边界。
//! 真实执行用例只在 macOS 跑；非 macOS 只验证纯函数。

use super::*;
use openbot_core::SandboxMode;

fn request<'a>(
    argv: &'a [String],
    cwd: &'a Path,
    policy: &'a SecurityProfile,
) -> SandboxRequest<'a> {
    SandboxRequest {
        argv,
        cwd,
        policy,
        network: SandboxNetwork::Disabled,
        tty: false,
    }
}

fn profile(mode: SandboxMode) -> SecurityProfile {
    SecurityProfile {
        sandbox: mode,
        ..SecurityProfile::default()
    }
}

/// 当前进程能否真的 apply seatbelt 策略；与 policy 内容无关，只测能力。
#[cfg(target_os = "macos")]
fn sandbox_apply_allowed() -> bool {
    std::process::Command::new(SEATBELT_EXECUTABLE)
        .args(["-p", "(version 1)(allow default)", "--", "/usr/bin/true"])
        .output()
        .is_ok_and(|output| output.status.success())
}

/// 真实边界用例只在能 apply 的环境运行；不可用时显式留证，不假装通过也不误报 bug。
#[cfg(target_os = "macos")]
fn require_seatbelt_apply(test: &str) -> bool {
    if sandbox_apply_allowed() {
        return true;
    }
    eprintln!("SKIP {test}: sandbox-exec apply is not permitted in this environment");
    false
}

#[cfg(target_os = "macos")]
#[test]
fn availability_never_claims_a_backend_that_cannot_apply() {
    let can_apply = sandbox_apply_allowed();
    let reported = availability();
    assert_eq!(
        reported.available, can_apply,
        "availability() must reflect real apply capability, not just file existence"
    );
    if !can_apply {
        assert!(
            reported.reason.is_some(),
            "an unavailable backend must carry a diagnostic reason"
        );
    }
}

#[test]
fn backend_name_is_stable() {
    assert_eq!(backend(), SandboxType::MacosSeatbelt);
}

#[test]
fn danger_full_access_is_passthrough() {
    let argv = vec!["/bin/echo".to_owned(), "hi".to_owned()];
    let dir = std::env::temp_dir();
    let policy = profile(SandboxMode::DangerFullAccess);
    let command = prepare(&request(&argv, &dir, &policy)).unwrap();
    assert_eq!(command.backend, SandboxType::None);
    assert_eq!(command.program, "/bin/echo");
    assert_eq!(command.args, vec!["hi"]);
}

#[cfg(target_os = "macos")]
#[test]
fn workspace_write_policy_has_root_and_network_denies() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().canonicalize().unwrap();
    let argv = vec!["/bin/sh".to_owned(), "-c".to_owned(), "true".to_owned()];
    let mut policy = profile(SandboxMode::WorkspaceWrite);
    policy.unreadable_globs = vec!["**/.env".into()];
    let request = SandboxRequest {
        argv: &argv,
        cwd: &cwd,
        policy: &policy,
        network: SandboxNetwork::Disabled,
        tty: true,
    };
    let command = prepare(&request).unwrap();
    assert_eq!(command.program, SEATBELT_EXECUTABLE);
    let profile_text = &command.args[1];
    assert!(profile_text.contains("(deny default)"));
    assert!(profile_text.contains("WRITABLE_ROOT_0"));
    assert!(profile_text.contains("\\.env"));
    assert!(profile_text.contains("(deny file-read* (regex"));
    assert!(profile_text.contains("(deny system-fcntl"));
    assert!(profile_text.contains("ioctl-command"));
    assert!(!profile_text.contains("(allow network-outbound)"));
    assert!(
        command
            .args
            .iter()
            .any(|arg| arg.starts_with("-DWRITABLE_ROOT_0="))
    );
}

#[cfg(target_os = "macos")]
#[test]
fn proxy_network_only_allows_loopback_port() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().canonicalize().unwrap();
    let argv = vec!["/bin/true".to_owned()];
    let policy = profile(SandboxMode::WorkspaceWrite);
    let request = SandboxRequest {
        argv: &argv,
        cwd: &cwd,
        policy: &policy,
        network: SandboxNetwork::Proxy("127.0.0.1:43210".parse().unwrap()),
        tty: false,
    };
    let command = prepare(&request).unwrap();
    let profile_text = &command.args[1];
    assert!(profile_text.contains("localhost:43210"));
    assert!(!profile_text.contains("(allow network-inbound)"));
}

#[test]
fn glob_regex_matches_subtrees_but_not_siblings() {
    let regex = glob_to_regex("/repo/**/.env").unwrap();
    assert_eq!(regex, "^/repo/(.*/)?\\.env$");
    let regex = glob_to_regex("/repo/secret").unwrap();
    assert_eq!(regex, "^/repo/secret(/.*)?$");
    let regex = glob_to_regex("/repo/{a,b}/*.txt").unwrap();
    assert_eq!(regex, "^/repo/(a|b)/[^/]*\\.txt$");
}

#[test]
fn relative_glob_is_anchored_to_any_depth() {
    assert_eq!(normalize_glob(".ssh").unwrap(), "**/.ssh");
    assert_eq!(normalize_glob("/etc/ssh").unwrap(), "/etc/ssh");
}

#[cfg(target_os = "macos")]
#[test]
fn seatbelt_blocks_writes_outside_workspace() {
    if !require_seatbelt_apply("seatbelt_blocks_writes_outside_workspace") {
        return;
    }
    let workspace = tempfile::tempdir().unwrap();
    let cwd = workspace.path().canonicalize().unwrap();
    let inside = cwd.join("inside.txt");
    // 不能用 tempdir 作为“外部”：/var/folders 是编译工具需要的默认可写根。
    let denied = std::path::PathBuf::from(std::env::var("HOME").unwrap())
        .join(format!("openbot-seatbelt-denied-{}", std::process::id()));
    let _ = std::fs::remove_file(&denied);
    let argv = vec![
        "/bin/sh".to_owned(),
        "-c".to_owned(),
        format!(
            "echo ok > {} && echo bad > {}",
            inside.display(),
            denied.display()
        ),
    ];
    let policy = profile(SandboxMode::WorkspaceWrite);
    let command = prepare(&request(&argv, &cwd, &policy)).unwrap();
    assert_eq!(command.program, SEATBELT_EXECUTABLE);
    let output = std::process::Command::new(&command.program)
        .args(&command.args)
        .current_dir(&cwd)
        .output()
        .expect("spawn sandbox-exec");
    assert!(inside.exists(), "write inside workspace must succeed");
    assert!(!denied.exists(), "write outside workspace must be denied");
    assert!(!output.status.success(), "sandboxed command must fail");
    let _ = std::fs::remove_file(&denied);
}

#[cfg(target_os = "macos")]
#[test]
fn seatbelt_allows_read_but_denies_unreadable_glob() {
    if !require_seatbelt_apply("seatbelt_allows_read_but_denies_unreadable_glob") {
        return;
    }
    let workspace = tempfile::tempdir().unwrap();
    let cwd = workspace.path().canonicalize().unwrap();
    let secret = cwd.join("secret.env");
    std::fs::write(&secret, "token=1").unwrap();
    let argv = vec![
        "/bin/sh".to_owned(),
        "-c".to_owned(),
        format!("cat {} >/dev/null", secret.display()),
    ];
    let mut policy = profile(SandboxMode::ReadOnly);
    policy.unreadable_globs = vec![format!("{}/**/*.env", cwd.display())];
    let command = prepare(&request(&argv, &cwd, &policy)).unwrap();
    let output = std::process::Command::new(&command.program)
        .args(&command.args)
        .current_dir(&cwd)
        .output()
        .expect("spawn sandbox-exec");
    assert!(!output.status.success(), "unreadable glob must deny read");
}
