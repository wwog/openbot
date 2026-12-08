//! Linux 后端测试：bwrap argv、writable 根、glob mask、helper 策略编码。
//! 真实 bwrap 执行只在 Linux 上跑；非 Linux 只验证纯函数。

use super::*;
use openbot_core::{SandboxMode, SandboxNetwork};

fn profile(mode: SandboxMode, network: bool) -> SecurityProfile {
    SecurityProfile {
        sandbox: mode,
        network,
        ..SecurityProfile::default()
    }
}

fn request<'a>(
    argv: &'a [String],
    cwd: &'a Path,
    policy: &'a SecurityProfile,
) -> SandboxRequest<'a> {
    SandboxRequest {
        argv,
        cwd,
        policy,
        network: if policy.network {
            SandboxNetwork::Full
        } else {
            SandboxNetwork::Disabled
        },
        tty: false,
    }
}

#[test]
fn backend_name_is_stable() {
    assert_eq!(backend(), SandboxType::LinuxBwrap);
}

#[test]
fn danger_full_access_is_passthrough() {
    let argv = vec!["/bin/echo".to_owned()];
    let cwd = std::env::temp_dir();
    let policy = profile(SandboxMode::DangerFullAccess, false);
    let command = prepare(&request(&argv, &cwd, &policy)).unwrap();
    assert_eq!(command.backend, SandboxType::None);
    assert_eq!(command.program, "/bin/echo");
}

#[test]
fn bwrap_argv_binds_writable_roots_and_unshares_network() {
    let argv = vec!["/bin/sh".to_owned(), "-c".to_owned(), "true".to_owned()];
    let cwd = std::env::temp_dir();
    let policy = profile(SandboxMode::WorkspaceWrite, false);
    let mut sandbox = request(&argv, &cwd, &policy);
    sandbox.network = SandboxNetwork::Disabled;
    let args = build_bwrap_args(&sandbox, &cwd, std::slice::from_ref(&cwd));
    let joined = args.join(" ");
    assert!(joined.contains("--ro-bind / /"));
    assert!(joined.contains("--unshare-net"));
    assert!(joined.contains("--cap-drop ALL"));
    assert!(joined.contains("--die-with-parent"));
    assert!(joined.contains(&format!("--bind {} {}", cwd.display(), cwd.display())));
    assert!(
        args.windows(3)
            .any(|window| window == ["--chdir", cwd.to_str().unwrap(), "--dev"].as_slice())
            || joined.contains("--chdir")
    );
    assert_eq!(args.last().map(String::as_str), Some("true"));
}

#[test]
fn bwrap_argv_masks_unreadable_directory_with_tmpfs() {
    let dir = tempfile::tempdir().unwrap();
    let secret = dir.path().join("secret");
    std::fs::create_dir(&secret).unwrap();
    let pattern = format!("{}/**/secret", dir.path().display());
    let argv = vec!["/bin/true".to_owned()];
    let cwd = dir.path().to_path_buf();
    let mut policy = profile(SandboxMode::WorkspaceWrite, false);
    policy.unreadable_globs = vec![pattern];
    let sandbox = request(&argv, &cwd, &policy);
    let args = build_bwrap_args(&sandbox, &cwd, std::slice::from_ref(&cwd));
    let joined = args.join(" ");
    assert!(joined.contains("--tmpfs"), "{joined}");
    assert!(joined.contains(&secret.canonicalize().unwrap().display().to_string()));
}

#[test]
fn helper_policy_round_trips() {
    let argv = vec!["/bin/true".to_owned()];
    let cwd = std::env::temp_dir();
    let policy = profile(SandboxMode::ReadOnly, false);
    let writable = vec![cwd.clone()];
    let helper = HelperPolicy::from_request(&request(&argv, &cwd, &policy), &writable, true);
    let encoded = helper.encode().unwrap();
    let decoded: HelperPolicy = serde_json::from_str(&encoded).unwrap();
    assert!(decoded.seccomp_network);
    assert_eq!(decoded.writable_roots, writable);
}

#[cfg(target_os = "linux")]
#[test]
fn prepare_uses_bwrap_or_helper() {
    let argv = vec!["/bin/true".to_owned()];
    let cwd = std::env::temp_dir();
    let policy = profile(SandboxMode::WorkspaceWrite, false);
    let command = prepare(&request(&argv, &cwd, &policy)).unwrap();
    if let Some(path) = find_bwrap() {
        assert_eq!(command.program, path.to_string_lossy());
    } else {
        assert!(command.program.ends_with(LINUX_SANDBOX_HELPER));
    }
}
