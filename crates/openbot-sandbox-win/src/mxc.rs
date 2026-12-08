//! MXC v1 后端：把 OpenBot 策略映射成文件系统/网络策略并以内联 stdio 运行。
//! 只在 `windows` + feature `mxc` 下编译；失败一律返回错误，不静默降级。

use mxc_sdk::v1::policy::{Containment, FilesystemPolicy, NetworkAction};
use mxc_sdk::v1::{
    ContainerRequest, NetworkEgressPolicy, NetworkIngressPolicy, NetworkPolicy,
    SpawnExtendedOptions, SpawnStdio, WaitResult, spawn_with_extended_options,
};

use crate::{WindowsSandboxPolicy, quote_command_line};

pub(crate) fn spawn(
    policy: &WindowsSandboxPolicy,
    argv: &[String],
) -> Result<i32, openbot_core::SandboxError> {
    if policy.max_processes > 0 || policy.max_memory_mb > 0 || policy.cpu_seconds > 0 {
        return Err(openbot_core::SandboxError::Unavailable(
            "MXC backend does not support rlimit-style process/memory/CPU limits".into(),
        ));
    }
    let filesystem = FilesystemPolicy {
        readwrite_paths: policy
            .writable_roots
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect(),
        readonly_paths: policy
            .readable_roots
            .iter()
            .filter(|path| {
                // 同一路径同时出现在读写/只读列表会让策略冲突；读写优先。
                !policy
                    .writable_roots
                    .iter()
                    .any(|root| path.starts_with(root))
            })
            .map(|path| path.to_string_lossy().into_owned())
            .collect(),
        denied_paths: policy
            .deny_paths
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect(),
        clear_policy_on_exit: Some(true),
    };
    let network = NetworkPolicy {
        egress: Some(NetworkEgressPolicy {
            default: Some(if policy.network {
                NetworkAction::Allow
            } else {
                NetworkAction::Deny
            }),
            allow: None,
            deny: None,
        }),
        ingress: Some(NetworkIngressPolicy {
            default: Some(NetworkAction::Deny),
            host_loopback: Some(NetworkAction::Deny),
        }),
        runtime_config: None,
    };
    let mut request = ContainerRequest::new(quote_command_line(argv));
    request.filesystem = Some(filesystem);
    request.network = Some(network);
    request.containment = Containment::Process;
    request.working_directory = Some(policy.cwd.to_string_lossy().into_owned());
    // 只传助手当前的过滤环境；不继承用户默认环境，避免把未审计变量带进沙箱。
    let environment = std::env::vars_os()
        .filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?)))
        .collect::<Vec<_>>();
    request.environment = Some(environment);
    request.inherit_default_environment = Some(false);

    let mut options = SpawnExtendedOptions::default();
    options.stdio = SpawnStdio::Inherit;
    let mut child = spawn_with_extended_options(request, options)
        .map_err(|error| openbot_core::SandboxError::Prepare(format!("MXC spawn: {error}")))?;
    match child
        .wait()
        .map_err(|error| openbot_core::SandboxError::Prepare(format!("MXC wait: {error}")))?
    {
        WaitResult::Exited(code) => Ok(code),
        WaitResult::TimedOut => Err(openbot_core::SandboxError::Prepare(
            "MXC command timed out".into(),
        )),
    }
}
