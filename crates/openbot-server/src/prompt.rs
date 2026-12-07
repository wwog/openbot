//! 系统提示词：逐字复用 codex 的 default instructions，并追加当前权限画像。
//! 只做静态文本组合；不在这里做模型族分支或动态工具目录渲染。
//! 权限文本与 codex prompts/templates/permissions 保持同一措辞。

use openbot_core::{ApprovalPolicy, SandboxMode, SecurityProfile};

/// codex 默认 base instructions；资产来源 codex-rs/protocol/src/prompts/base_instructions/default.md。
pub const CODEX_DEFAULT_PROMPT: &str = include_str!("prompts/codex_default.md");

const SANDBOX_READ_ONLY: &str = "Filesystem sandboxing defines which files can be read or written. `sandbox_mode` is `read-only`: The sandbox only permits reading files. Network access is {{ network_access }}.";
const SANDBOX_WORKSPACE_WRITE: &str = "Filesystem sandboxing defines which files can be read or written. `sandbox_mode` is `workspace-write`: The sandbox permits reading files, and editing files in `cwd` and `writable_roots`. Editing files in other directories requires approval. Network access is {{ network_access }}.";
const SANDBOX_DANGER_FULL_ACCESS: &str = "Filesystem sandboxing defines which files can be read or written. `sandbox_mode` is `danger-full-access`: No filesystem sandboxing - all commands are permitted. Network access is {{ network_access }}.";

const APPROVAL_ON_REQUEST: &str = include_str!("prompts/approval_on_request.md");
const APPROVAL_NEVER: &str = "Approval policy is currently never. Do not provide the `sandbox_permissions` for any reason, commands will be rejected.";
const REQUEST_PERMISSIONS_TOOL: &str = "# request_permissions Tool\n\nThe built-in `request_permissions` tool is available in this session. Invoke it when you need to request additional `network` or `file_system` permissions before later shell-like commands need them. Request only the specific permissions required for the task.";

/// 组合 sandbox + approval 说明；放在 base instructions 之后作为第二个 system 段。
#[must_use]
pub fn permissions_instructions(security: &SecurityProfile, approval: &ApprovalPolicy) -> String {
    let network_access = if !security.network {
        "restricted".to_owned()
    } else if security.network_allow.is_empty() {
        "enabled".to_owned()
    } else {
        format!(
            "enabled only for: {} (all traffic goes through the harness proxy)",
            security.network_allow.join(", ")
        )
    };
    let sandbox = match security.sandbox {
        SandboxMode::ReadOnly => SANDBOX_READ_ONLY,
        SandboxMode::WorkspaceWrite => SANDBOX_WORKSPACE_WRITE,
        SandboxMode::DangerFullAccess => SANDBOX_DANGER_FULL_ACCESS,
    }
    .replace("{{ network_access }}", &network_access);
    let mut sections = vec![format!("# Sandbox and approvals\n\n{sandbox}")];
    match approval {
        ApprovalPolicy::Never => sections.push(APPROVAL_NEVER.to_owned()),
        _ => {
            sections.push(APPROVAL_ON_REQUEST.to_owned());
            sections.push(REQUEST_PERMISSIONS_TOOL.to_owned());
        }
    }
    sections.join("\n\n")
}

/// 默认 system 段：base instructions + 权限说明；调用方仍可在 config 覆盖 base。
#[must_use]
pub fn default_system_prompt(security: &SecurityProfile, approval: &ApprovalPolicy) -> Vec<String> {
    vec![
        CODEX_DEFAULT_PROMPT.to_owned(),
        permissions_instructions(security, approval),
    ]
}

#[cfg(test)]
#[path = "prompt_test.rs"]
mod tests;
