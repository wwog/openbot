//! 命令安全测试：白名单、危险命令包装、shell -lc 解析、审批策略映射。

use super::*;
use openbot_core::ApprovalPolicy;

fn argv(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

#[test]
fn read_only_commands_are_known_safe() {
    for command in [
        argv(&["ls"]),
        argv(&["ls", "-la"]),
        argv(&["cat", "foo.txt"]),
        argv(&["sed", "-n", "1,5p", "file"]),
        argv(&["/usr/bin/head", "-n", "5", "file"]),
    ] {
        assert!(is_known_safe_command(&command), "{command:?}");
    }
}

#[test]
fn unsafe_options_and_mutating_commands_are_not_safe() {
    for command in [
        argv(&["git", "status"]),
        argv(&["find", ".", "-delete"]),
        argv(&["find", ".", "-exec", "rm", "{}", ";"]),
        argv(&["rg", "--pre", "evil"]),
        argv(&["base64", "-o", "out"]),
        argv(&["sed", "-i", "s/a/b/", "file"]),
        argv(&["rm", "-rf", "x"]),
    ] {
        assert!(!is_known_safe_command(&command), "{command:?}");
    }
}

#[test]
fn shell_lc_is_safe_only_for_plain_safe_commands() {
    assert!(is_known_safe_command(&argv(&["bash", "-lc", "ls && pwd"])));
    assert!(is_known_safe_command(&argv(&[
        "zsh",
        "-lc",
        "cat foo | wc -l"
    ])));
    assert!(!is_known_safe_command(&argv(&[
        "bash",
        "-lc",
        "ls > /tmp/x"
    ])));
    assert!(!is_known_safe_command(&argv(&[
        "bash",
        "-lc",
        "ls; rm -rf /"
    ])));
    assert!(!is_known_safe_command(&argv(&[
        "bash",
        "-lc",
        "echo $HOME"
    ])));
}

#[test]
fn dangerous_commands_are_detected_through_wrappers() {
    for command in [
        argv(&["rm", "-rf", "/"]),
        argv(&["/bin/rm", "-f", "x"]),
        argv(&["sudo", "rm", "-rf", "x"]),
        argv(&["env", "A=1", "rm", "-rf", "x"]),
        argv(&["bash", "-lc", "printf x | rm -rf x"]),
        argv(&["trap", "rm -rf x", "EXIT"]),
    ] {
        assert!(
            is_dangerous_command(&command).is_some(),
            "{command:?} must be dangerous"
        );
    }
    for command in [
        argv(&["rm", "-r", "x"]),
        argv(&["bash", "-lc", "echo 'rm -rf x'"]),
    ] {
        assert!(is_dangerous_command(&command).is_none(), "{command:?}");
    }
}

#[test]
fn deeply_nested_wrappers_fail_closed() {
    let mut command = std::iter::repeat_n("env".to_owned(), MAX_WRAPPER_DEPTH).collect::<Vec<_>>();
    command.extend(argv(&["rm", "-rf", "x"]));
    assert!(is_dangerous_command(&command).is_some());
    command.insert(0, "env".to_owned());
    assert_eq!(
        is_dangerous_command(&command),
        Some(DangerousCommand::Other)
    );
}

#[test]
fn policy_maps_to_auto_ask_or_reject() {
    let safe = argv(&["ls"]);
    let dangerous = argv(&["rm", "-rf", "x"]);
    assert_eq!(
        assess_command_safety(&safe, &ApprovalPolicy::OnRisk, false),
        CommandSafety::AutoApprove
    );
    assert_eq!(
        assess_command_safety(&safe, &ApprovalPolicy::Always, false),
        CommandSafety::AskUser
    );
    assert_eq!(
        assess_command_safety(&dangerous, &ApprovalPolicy::OnRisk, true),
        CommandSafety::AskUser
    );
    assert!(matches!(
        assess_command_safety(&dangerous, &ApprovalPolicy::Never, false),
        CommandSafety::Reject { .. }
    ));
    assert_eq!(
        assess_command_safety(&argv(&["cargo", "check"]), &ApprovalPolicy::OnRisk, false),
        CommandSafety::AskUser
    );
    assert_eq!(
        assess_command_safety(&argv(&["cargo", "check"]), &ApprovalPolicy::OnRisk, true),
        CommandSafety::AutoApprove
    );
}

#[test]
fn exec_command_argv_matches_execution_arguments() {
    let args = serde_json::json!({ "cmd": "ls", "shell": "/bin/zsh", "login": false });
    assert_eq!(
        exec_command_argv(&args).unwrap(),
        vec!["/bin/zsh", "-c", "ls"]
    );
    let safety = assess_exec_command(&args, &ApprovalPolicy::OnRisk, false);
    assert_eq!(safety, CommandSafety::AutoApprove);
}
