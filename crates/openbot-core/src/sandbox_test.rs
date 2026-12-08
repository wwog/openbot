//! 沙箱契约测试：后端命名、network 映射、workdir 边界、拒绝识别。
//! 这些用例能在实现把绝对路径/`..` 放行、或把 None 当成拒绝时失败。

use super::*;
use crate::SandboxMode;

fn profile(network: bool) -> SecurityProfile {
    SecurityProfile {
        sandbox: SandboxMode::WorkspaceWrite,
        network,
        ..SecurityProfile::default()
    }
}

#[test]
fn sandbox_type_names_are_stable() {
    assert_eq!(SandboxType::None.as_str(), "none");
    assert_eq!(SandboxType::MacosSeatbelt.as_str(), "macos_seatbelt");
    assert_eq!(SandboxType::LinuxBwrap.as_str(), "linux_bwrap");
    assert_eq!(SandboxType::WindowsMxc.as_str(), "windows_mxc");
    assert_eq!(SandboxType::WindowsElevated.as_str(), "windows_elevated");
    assert!(!SandboxType::None.is_sandboxed());
    assert!(SandboxType::LinuxBwrap.is_sandboxed());
}

#[test]
fn workdir_rejects_escape_and_absolute_paths() {
    let cwd = Path::new("/workspace");
    assert_eq!(
        resolve_workdir(cwd, Some("sub/dir")).unwrap(),
        PathBuf::from("/workspace/sub/dir")
    );
    for escape in ["../outside", "/etc", "a/../../b"] {
        assert!(
            resolve_workdir(cwd, Some(escape)).is_err(),
            "{escape} must be rejected"
        );
    }
}

#[test]
fn network_variants_map_to_proxy_addr() {
    let addr: std::net::SocketAddr = "127.0.0.1:9999".parse().unwrap();
    assert_eq!(SandboxNetwork::Proxy(addr).proxy_addr(), Some(addr));
    assert!(SandboxNetwork::Disabled.is_disabled());
    assert!(SandboxNetwork::Full.is_full());
}

#[test]
fn request_requires_non_empty_program() {
    let argv = Vec::new();
    let request = SandboxRequest {
        argv: &argv,
        cwd: Path::new("/tmp"),
        policy: &profile(false),
        network: SandboxNetwork::Disabled,
        tty: false,
    };
    assert!(request.program().is_err());

    let argv = vec!["/bin/echo".to_owned()];
    let request = SandboxRequest {
        argv: &argv,
        ..request
    };
    assert_eq!(request.program().unwrap(), "/bin/echo");
}

#[test]
fn passthrough_preserves_argv_without_sandbox() {
    let argv = vec!["/bin/echo".to_owned(), "hi".to_owned()];
    let command = SandboxCommand::passthrough(&argv);
    assert_eq!(command.backend, SandboxType::None);
    assert_eq!(command.program, "/bin/echo");
    assert_eq!(command.args, vec!["hi"]);
}

#[test]
fn denial_detection_ignores_unsandboxed_commands() {
    assert_eq!(
        detect_denial(SandboxType::None, "Operation not permitted", Some(65)),
        None
    );
    assert_eq!(
        detect_denial(
            SandboxType::MacosSeatbelt,
            "sandbox-exec: deny file-write*",
            Some(1)
        ),
        Some(SandboxDenial::FileWrite)
    );
    assert_eq!(
        detect_denial(
            SandboxType::MacosSeatbelt,
            "/bin/sh: /Users/user/.openbot-test: Permission denied",
            Some(1)
        ),
        Some(SandboxDenial::FileWrite)
    );
    assert_eq!(
        detect_denial(
            SandboxType::LinuxBwrap,
            "bwrap: read-only file system",
            Some(1)
        ),
        Some(SandboxDenial::FileWrite)
    );
    assert_eq!(
        detect_denial(SandboxType::LinuxBwrap, "hello", Some(0)),
        None
    );
}
