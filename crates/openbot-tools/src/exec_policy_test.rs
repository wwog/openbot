use super::*;

#[test]
fn read_only_and_destructive_commands_are_classified() {
    assert_eq!(classify("ls -la"), RiskLevel::Low);
    assert_eq!(classify("cargo test"), RiskLevel::Medium);
    assert_eq!(classify("rm -rf target"), RiskLevel::High);
    assert_eq!(classify(""), RiskLevel::High);
}

#[test]
fn login_and_non_login_argv_use_the_requested_shell() {
    assert_eq!(
        build_argv("/bin/zsh", true, "echo hi"),
        vec!["/bin/zsh", "-lc", "echo hi"]
    );
    assert_eq!(
        build_argv("/bin/sh", false, "echo hi"),
        vec!["/bin/sh", "-c", "echo hi"]
    );
}

#[test]
fn additional_permissions_merge_only_absolute_paths() {
    let mut security = openbot_core::SecurityProfile::default();
    apply_additional_permissions(
        &mut security,
        &serde_json::json!({
            "additional_permissions": {
                "network": { "enabled": true },
                "file_system": { "write": ["/tmp/x", "relative"] }
            }
        }),
    );
    assert!(security.network);
    assert_eq!(
        security.writable_roots,
        vec![std::path::PathBuf::from("/tmp/x")]
    );
}
