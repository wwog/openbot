//! 命令沙箱集成测试：workdir 边界、seatbelt 包装、danger_full_access 直通。
//! 策略文本/glob 细节由 openbot-sandbox-* 自己的测试覆盖。

use std::path::Path;

use openbot_core::{SandboxMode, SandboxNetwork, SecurityProfile};

use super::*;

#[test]
fn workdir_must_stay_relative() {
    let cwd = Path::new("/tmp/ws");
    assert_eq!(
        resolve_workdir(cwd, Some("src")).unwrap(),
        Path::new("/tmp/ws/src")
    );
    assert!(resolve_workdir(cwd, Some("/etc")).is_err());
    assert!(resolve_workdir(cwd, Some("../x")).is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_workspace_write_wraps_with_seatbelt() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ctx = ToolContext::new(dir.path()).with_security(SecurityProfile {
        sandbox: SandboxMode::WorkspaceWrite,
        network: false,
        writable_roots: Vec::new(),
        readable_roots: Vec::new(),
        ..SecurityProfile::default()
    });
    let command = sandboxed_command(
        &ctx,
        &["/bin/sh".into(), "-c".into(), "true".into()],
        dir.path(),
        SandboxNetwork::Disabled,
        false,
    )
    .expect("wrap");
    assert_eq!(
        command.command.as_std().get_program(),
        "/usr/bin/sandbox-exec"
    );
}

#[test]
fn danger_full_access_does_not_wrap() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ctx = ToolContext::new(dir.path()).with_security(SecurityProfile {
        sandbox: SandboxMode::DangerFullAccess,
        ..SecurityProfile::default()
    });
    let command = sandboxed_command(
        &ctx,
        &["/bin/echo".into(), "hi".into()],
        dir.path(),
        SandboxNetwork::Disabled,
        false,
    )
    .expect("wrap");
    assert_eq!(command.command.as_std().get_program(), "/bin/echo");
}
