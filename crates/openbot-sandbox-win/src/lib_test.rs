//! Windows 后端公共测试：级别映射、非 Windows 快速失败、命令行引用。
//! 真实 AppContainer/MXC 执行只能在 Windows 上跑；这里锁定跨平台契约。

use super::*;
use openbot_core::{SandboxMode, SandboxNetwork, SecurityProfile};

#[test]
fn level_parsing_and_backend_mapping() {
    assert_eq!(
        WindowsSandboxLevel::parse("mxc"),
        Some(WindowsSandboxLevel::Mxc)
    );
    assert_eq!(
        WindowsSandboxLevel::parse("elevated"),
        Some(WindowsSandboxLevel::Elevated)
    );
    assert_eq!(
        WindowsSandboxLevel::parse("disabled"),
        Some(WindowsSandboxLevel::Disabled)
    );
    assert_eq!(WindowsSandboxLevel::parse("nope"), None);
    assert_eq!(WindowsSandboxLevel::Mxc.backend(), SandboxType::WindowsMxc);
    assert_eq!(
        WindowsSandboxLevel::Elevated.backend(),
        SandboxType::WindowsElevated
    );
    assert_eq!(WindowsSandboxLevel::Disabled.backend(), SandboxType::None);
}

#[test]
fn disabled_level_is_passthrough_on_every_platform() {
    let argv = vec!["cmd.exe".to_owned(), "/c".to_owned(), "echo hi".to_owned()];
    let cwd = std::env::temp_dir();
    let policy = SecurityProfile {
        sandbox: SandboxMode::WorkspaceWrite,
        ..SecurityProfile::default()
    };
    let request = SandboxRequest {
        argv: &argv,
        cwd: &cwd,
        policy: &policy,
        network: SandboxNetwork::Disabled,
        tty: false,
    };
    let command = prepare(&request, WindowsSandboxLevel::Disabled).unwrap();
    assert_eq!(command.backend, SandboxType::None);
    assert_eq!(command.program, "cmd.exe");
}

#[cfg(not(target_os = "windows"))]
#[test]
fn sandboxed_request_fails_closed_off_windows() {
    let argv = vec!["cmd.exe".to_owned()];
    let cwd = std::env::temp_dir();
    let policy = SecurityProfile::default();
    let request = SandboxRequest {
        argv: &argv,
        cwd: &cwd,
        policy: &policy,
        network: SandboxNetwork::Disabled,
        tty: false,
    };
    let error = prepare(&request, WindowsSandboxLevel::Mxc).unwrap_err();
    assert!(matches!(error, SandboxError::Unavailable(_)));
}

#[test]
fn command_line_quoting_handles_spaces_and_quotes() {
    assert_eq!(quote_arg("cmd.exe"), "cmd.exe");
    assert_eq!(quote_arg("echo hi"), "\"echo hi\"");
    assert_eq!(quote_arg("a\"b"), "\"a\\\"b\"");
    assert_eq!(quote_arg(""), "\"\"");
    assert_eq!(
        quote_command_line(&["cmd.exe".into(), "echo hi".into()]),
        "cmd.exe \"echo hi\""
    );
}

#[test]
fn helper_arg_is_recognized_only_in_position_one() {
    let args = vec![
        std::ffi::OsString::from("openbot-server"),
        std::ffi::OsString::from(WINDOWS_SANDBOX_ARG),
    ];
    // 非 Windows 上 run_helper 返回 126；这里只验证识别逻辑。
    assert!(maybe_run_helper(&args).is_some());
    let args = vec![
        std::ffi::OsString::from("openbot-server"),
        std::ffi::OsString::from("--other"),
    ];
    assert!(maybe_run_helper(&args).is_none());
}
