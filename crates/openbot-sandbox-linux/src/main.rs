//! `openbot-linux-sandbox` helper：在 bwrap 内或 bwrap 缺失时收紧进程。
//! 负责：解析 JSON 策略、no_new_privs、Landlock 写限制、断网 seccomp、exec。
//! 不负责：文件系统 bind/namespace（bwrap 负责）、命令解析。
//! 任何策略应用失败都必须退出，不能降级为“无沙箱继续跑”。

#[cfg(target_os = "linux")]
use std::ffi::CString;
#[cfg(target_os = "linux")]
use std::os::unix::ffi::OsStrExt;

#[cfg(target_os = "linux")]
use openbot_sandbox_linux::HelperPolicy;

#[cfg(target_os = "linux")]
fn main() {
    let code = match run() {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("openbot-linux-sandbox: {error}");
            126
        }
    };
    std::process::exit(code);
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("openbot-linux-sandbox is only supported on Linux");
    std::process::exit(1);
}

#[cfg(target_os = "linux")]
fn run() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let mut policy = None;
    let mut command = Vec::new();
    while let Some(arg) = args.next() {
        if arg == "--policy" {
            let raw = args.next().ok_or("--policy requires a JSON value")?;
            let raw = raw.to_str().ok_or("policy must be valid UTF-8")?;
            policy = Some(
                serde_json::from_str::<HelperPolicy>(raw)
                    .map_err(|error| format!("invalid policy JSON: {error}"))?,
            );
        } else if arg == "--" {
            command.extend(args);
            break;
        } else {
            return Err(format!("unexpected argument: {}", arg.to_string_lossy()));
        }
    }
    let policy = policy.ok_or("missing --policy")?;
    if command.is_empty() {
        return Err("missing command after --".into());
    }
    apply_no_new_privs()?;
    if policy.landlock {
        apply_landlock(&policy.writable_roots)?;
    }
    if policy.seccomp_network {
        apply_network_seccomp()?;
    }
    exec(command)
}

#[cfg(target_os = "linux")]
fn apply_no_new_privs() -> Result<(), String> {
    // SAFETY: prctl 只设置当前线程 flag，无指针参数。
    let result = unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) };
    if result != 0 {
        return Err(format!(
            "failed to set no_new_privs: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn apply_landlock(writable_roots: &[std::path::PathBuf]) -> Result<(), String> {
    use landlock::{
        ABI, Access, AccessFs, CompatLevel, Compatible, Ruleset, RulesetAttr, RulesetCreatedAttr,
        path_beneath_rules,
    };

    let abi = ABI::V5;
    let access_rw = AccessFs::from_all(abi);
    let access_ro = AccessFs::from_read(abi);

    let mut ruleset = Ruleset::default()
        .set_compatibility(CompatLevel::BestEffort)
        .handle_access(access_rw)
        .map_err(|error| format!("landlock handle_access: {error}"))?
        .create()
        .map_err(|error| format!("landlock create: {error}"))?
        .add_rules(path_beneath_rules(&["/"], access_ro))
        .map_err(|error| format!("landlock read rules: {error}"))?
        .add_rules(path_beneath_rules(&["/dev/null"], access_rw))
        .map_err(|error| format!("landlock /dev/null rule: {error}"))?
        .no_new_privs(true);
    if !writable_roots.is_empty() {
        ruleset = ruleset
            .add_rules(path_beneath_rules(writable_roots, access_rw))
            .map_err(|error| format!("landlock write rules: {error}"))?;
    }
    let status = ruleset
        .restrict_self()
        .map_err(|error| format!("landlock restrict_self: {error}"))?;
    if status.ruleset == landlock::RulesetStatus::NotEnforced {
        return Err("Landlock is not enforced by this kernel".into());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn apply_network_seccomp() -> Result<(), String> {
    use std::collections::BTreeMap;

    use seccompiler::{
        BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter,
        SeccompRule, TargetArch, apply_filter,
    };

    fn deny(rules: &mut BTreeMap<i64, Vec<SeccompRule>>, nr: i64) {
        rules.insert(nr, Vec::new());
    }

    let mut rules: BTreeMap<i64, Vec<SeccompRule>> = BTreeMap::new();
    deny(&mut rules, libc::SYS_ptrace);
    deny(&mut rules, libc::SYS_process_vm_readv);
    deny(&mut rules, libc::SYS_process_vm_writev);
    deny(&mut rules, libc::SYS_request_key);
    deny(&mut rules, libc::SYS_io_uring_setup);
    deny(&mut rules, libc::SYS_io_uring_enter);
    deny(&mut rules, libc::SYS_io_uring_register);
    deny(&mut rules, libc::SYS_connect);
    deny(&mut rules, libc::SYS_accept);
    deny(&mut rules, libc::SYS_accept4);
    deny(&mut rules, libc::SYS_bind);
    deny(&mut rules, libc::SYS_listen);
    deny(&mut rules, libc::SYS_getpeername);
    deny(&mut rules, libc::SYS_getsockname);
    deny(&mut rules, libc::SYS_shutdown);
    deny(&mut rules, libc::SYS_sendto);
    deny(&mut rules, libc::SYS_sendmmsg);
    deny(&mut rules, libc::SYS_recvmmsg);
    deny(&mut rules, libc::SYS_getsockopt);
    deny(&mut rules, libc::SYS_setsockopt);

    // 只允许 AF_UNIX socket；其他 family 返回 EPERM。
    let non_unix = SeccompRule::new(vec![
        SeccompCondition::new(
            0,
            SeccompCmpArgLen::Dword,
            SeccompCmpOp::Ne,
            libc::AF_UNIX as u64,
        )
        .map_err(|error| format!("seccomp condition: {error}"))?,
    ])
    .map_err(|error| format!("seccomp rule: {error}"))?;
    rules.insert(libc::SYS_socket, vec![non_unix.clone()]);
    rules.insert(libc::SYS_socketpair, vec![non_unix]);

    let target_arch = if cfg!(target_arch = "x86_64") {
        TargetArch::x86_64
    } else if cfg!(target_arch = "aarch64") {
        TargetArch::aarch64
    } else {
        return Err("unsupported architecture for seccomp".into());
    };
    let filter = SeccompFilter::new(
        rules,
        SeccompAction::Allow,
        SeccompAction::Errno(libc::EPERM as u32),
        target_arch,
    )
    .map_err(|error| format!("seccomp filter: {error}"))?;
    let program: BpfProgram = filter
        .try_into()
        .map_err(|error| format!("seccomp program: {error}"))?;
    apply_filter(&program).map_err(|error| format!("seccomp apply: {error}"))?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn exec(command: Vec<std::ffi::OsString>) -> Result<(), String> {
    let program = command.first().ok_or("missing program")?;
    let c_program =
        CString::new(program.as_bytes()).map_err(|error| format!("invalid program: {error}"))?;
    let mut c_args = Vec::with_capacity(command.len());
    for arg in &command {
        c_args.push(
            CString::new(arg.as_bytes()).map_err(|error| format!("invalid argument: {error}"))?,
        );
    }
    let mut pointers = c_args
        .iter()
        .map(|arg| arg.as_ptr())
        .collect::<Vec<*const libc::c_char>>();
    pointers.push(std::ptr::null());
    // SAFETY: program/args 是有效的 NUL 结尾字符串，指针数组以 null 结尾。
    unsafe {
        libc::execvp(c_program.as_ptr(), pointers.as_ptr());
    }
    Err(format!(
        "failed to exec {}: {}",
        program.to_string_lossy(),
        std::io::Error::last_os_error()
    ))
}
