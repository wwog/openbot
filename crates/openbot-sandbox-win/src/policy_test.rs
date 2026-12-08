//! Windows 策略测试：JSON 往返、路径展开、deny 列表、校验失败。

use super::*;
use openbot_core::{SandboxMode, SandboxNetwork, SandboxRequest, SandboxType, SecurityProfile};
use std::path::Path;

fn request<'a>(
    argv: &'a [String],
    cwd: &'a Path,
    profile: &'a SecurityProfile,
) -> SandboxRequest<'a> {
    SandboxRequest {
        argv,
        cwd,
        policy: profile,
        network: SandboxNetwork::Disabled,
        tty: false,
    }
}

#[test]
fn policy_round_trips_and_keeps_denies() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().to_path_buf();
    let secret = dir.path().join("secret.txt");
    std::fs::write(&secret, "x").unwrap();
    let argv = vec!["cmd.exe".to_owned()];
    let profile = SecurityProfile {
        sandbox: SandboxMode::WorkspaceWrite,
        unreadable_globs: vec![secret.to_string_lossy().into_owned()],
        ..SecurityProfile::default()
    };
    let policy = WindowsSandboxPolicy::from_request(
        &request(&argv, &cwd, &profile),
        SandboxType::WindowsElevated,
    );
    let encoded = policy.encode().unwrap();
    let decoded = WindowsSandboxPolicy::decode(&encoded).unwrap();
    assert_eq!(decoded, policy);
    assert!(decoded.writable_roots.contains(&cwd));
    assert!(decoded.deny_paths.contains(&secret));
    assert_eq!(decoded.backend, SandboxType::WindowsElevated);
}

#[test]
fn validation_rejects_relative_cwd_and_none_backend() {
    let dir = tempfile::tempdir().unwrap();
    let mut policy = WindowsSandboxPolicy {
        backend: SandboxType::WindowsElevated,
        cwd: dir.path().to_path_buf(),
        writable_roots: vec![dir.path().to_path_buf()],
        readable_roots: Vec::new(),
        deny_paths: Vec::new(),
        network: false,
        max_processes: 0,
        max_memory_mb: 0,
        cpu_seconds: 0,
    };
    assert!(policy.validate().is_ok());
    policy.cwd = PathBuf::from("relative");
    assert!(policy.validate().is_err());
    policy.cwd = dir.path().to_path_buf();
    policy.backend = SandboxType::None;
    assert!(policy.validate().is_err());
}
