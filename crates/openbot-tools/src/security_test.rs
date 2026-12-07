use std::path::Path;

use openbot_core::{SandboxMode, SecurityProfile};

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
        NetworkMode::None,
        false,
    )
    .expect("wrap");
    assert_eq!(command.as_std().get_program(), "/usr/bin/sandbox-exec");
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
        NetworkMode::None,
        false,
    )
    .expect("wrap");
    assert_eq!(command.as_std().get_program(), "/bin/echo");
}

#[cfg(target_os = "macos")]
#[test]
fn glob_supports_braces_classes_and_subtree() {
    let regex = regex_lite::Regex::new(&glob_to_regex("~/.aws/{credentials,config}").unwrap())
        .expect("regex");
    let home = std::env::var("HOME").expect("HOME");
    assert!(regex.is_match(&format!("{home}/.aws/credentials")));
    assert!(regex.is_match(&format!("{home}/.aws/config")));
    assert!(!regex.is_match(&format!("{home}/.aws/other")));

    let regex =
        regex_lite::Regex::new(&glob_to_regex("/repo/**/.ssh/id_?*").unwrap()).expect("regex");
    assert!(regex.is_match("/repo/.ssh/id_rsa"));
    assert!(regex.is_match("/repo/a/b/.ssh/id_ed25519"));
    assert!(!regex.is_match("/repo/a/b/.ssh/known_hosts"));
}

#[cfg(target_os = "macos")]
#[test]
fn literal_glob_denies_the_whole_subtree() {
    let regex = regex_lite::Regex::new(&glob_to_regex("/secret").unwrap()).expect("regex");
    assert!(regex.is_match("/secret"));
    assert!(regex.is_match("/secret/a/b"));
    assert!(!regex.is_match("/secretary"));
}
