//! Windows elevated 后备：每命令创建 AppContainer、授予最小 ACL、受限 token 启动。
//! 负责：profile/token、读写 ACL、deny ACE、作业对象、等待退出码。
//! 不负责：MXC 容器、网络 allowlist、PTY（stdio 由父进程管道/PTY 继承）。
//! ACL 修改在命令结束后恢复；助手被强杀时可能留下 ACE，只影响同一 AppContainer SID。

// Win32 绑定全部是 unsafe extern；集中在一个模块里逐条注释比嵌套 unsafe 块更易审计。
#![allow(unsafe_op_in_unsafe_fn)]

use std::ffi::c_void;
use std::path::Path;
use std::ptr::{null, null_mut};

use openbot_core::SandboxError;
use windows_sys::Win32::Foundation::DuplicateHandle;
use windows_sys::Win32::Foundation::{
    CloseHandle, DUPLICATE_SAME_ACCESS, HANDLE, INVALID_HANDLE_VALUE, LocalFree, WAIT_FAILED,
    WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeleteAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows_sys::Win32::Security::{
    DeriveCapabilitySidsFromName, PSID, SECURITY_CAPABILITIES, SID_AND_ATTRIBUTES,
};
use windows_sys::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetExitCodeProcess,
    InitializeProcThreadAttributeList, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
    PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW, UpdateProcThreadAttribute,
    WaitForSingleObject,
};

use crate::{WindowsSandboxPolicy, quote_command_line};

#[path = "acl.rs"]
mod acl;

use acl::{AclGuards, apply_acl};

// userenv!CreateAppContainerToken 没有出现在 windows-sys 绑定里，这里按公开签名声明。
#[link(name = "userenv")]
unsafe extern "system" {
    fn CreateAppContainerToken(
        app_container_sid: PSID,
        security_capabilities: *const SECURITY_CAPABILITIES,
        token_handle: *mut HANDLE,
    ) -> i32;
}

const ERROR_ALREADY_EXISTS_HRESULT: i32 = 0x8007_00b7_u32 as i32;
const SE_GROUP_ENABLED: u32 = 4;
const INFINITE: u32 = 0xFFFF_FFFF;

pub(crate) fn spawn(policy: &WindowsSandboxPolicy, argv: &[String]) -> Result<i32, SandboxError> {
    policy.validate()?;
    if !argv.iter().any(|arg| !arg.is_empty()) {
        return Err(SandboxError::InvalidRequest(
            "command must be non-empty".into(),
        ));
    }
    // SAFETY: 所有 Win32 调用都在本函数内配对释放；任何失败路径都会 Drop 恢复 ACL。
    unsafe { spawn_inner(policy, argv) }
}

unsafe fn spawn_inner(policy: &WindowsSandboxPolicy, argv: &[String]) -> Result<i32, SandboxError> {
    let (profile_name, sid) = create_profile(policy.network)?;
    let mut capability_sids = CapabilitySids::new(policy.network)?;
    let mut capabilities = SECURITY_CAPABILITIES {
        AppContainerSid: sid,
        Capabilities: capability_sids.entries.as_mut_ptr(),
        CapabilityCount: capability_sids.entries.len() as u32,
        Reserved: 0,
    };
    let mut token: HANDLE = null_mut();
    let status = CreateAppContainerToken(sid, &capabilities, &mut token);
    if status < 0 || token.is_null() {
        delete_profile(&profile_name);
        return Err(SandboxError::Prepare(format!(
            "CreateAppContainerToken failed: HRESULT {status:#010x}"
        )));
    }
    let _token = OwnedHandle(token);
    let mut acl = AclGuards::default();
    apply_acl(&mut acl, policy, sid)?;

    let result = launch(&policy.cwd, argv, token, &mut capabilities);
    drop(acl);
    delete_profile(&profile_name);
    result
}

unsafe fn create_profile(network: bool) -> Result<(Vec<u16>, PSID), SandboxError> {
    let name = format!(
        "OpenBot.Sandbox.{}.{}",
        std::process::id(),
        monotonic_tick()
    );
    let mut name_w = wide(&name);
    let display = wide("OpenBot sandbox");
    let description = wide("OpenBot per-command sandbox container");
    let mut caps = if network {
        capability_entries()?
    } else {
        Vec::new()
    };
    let mut sid: PSID = null_mut();
    let hr = CreateAppContainerProfile(
        name_w.as_ptr(),
        display.as_ptr(),
        description.as_ptr(),
        caps.as_mut_ptr(),
        caps.len() as u32,
        &mut sid,
    );
    if hr == ERROR_ALREADY_EXISTS_HRESULT {
        let status = DeriveAppContainerSidFromAppContainerName(name_w.as_ptr(), &mut sid);
        if status < 0 {
            return Err(SandboxError::Prepare(format!(
                "derive AppContainer SID failed: HRESULT {status:#010x}"
            )));
        }
    } else if hr < 0 {
        return Err(SandboxError::Prepare(format!(
            "CreateAppContainerProfile failed: HRESULT {hr:#010x}"
        )));
    }
    if sid.is_null() {
        return Err(SandboxError::Prepare("AppContainer SID is null".into()));
    }
    Ok((std::mem::take(&mut name_w), sid))
}

unsafe fn delete_profile(name: &[u16]) {
    let _ = DeleteAppContainerProfile(name.as_ptr());
}

fn capability_entries() -> Result<Vec<SID_AND_ATTRIBUTES>, SandboxError> {
    // 网络能力使用 Windows 内置 capability 名；失败时 fail closed。
    let mut groups: *mut PSID = null_mut();
    let mut group_count = 0u32;
    let mut sids: *mut PSID = null_mut();
    let mut sid_count = 0u32;
    let name = wide("internetClient");
    // SAFETY: 输出指针由 API 分配，调用后用 LocalFree 释放。
    let ok = unsafe {
        DeriveCapabilitySidsFromName(
            name.as_ptr(),
            &mut groups,
            &mut group_count,
            &mut sids,
            &mut sid_count,
        )
    };
    if ok == 0 || sids.is_null() || sid_count == 0 {
        return Err(SandboxError::Prepare(
            "failed to derive internetClient capability SID".into(),
        ));
    }
    // SAFETY: sid_count 由 API 填写，数组至少有 sid_count 项。
    let entries = unsafe {
        let sid = *sids;
        let entries = vec![SID_AND_ATTRIBUTES {
            Sid: sid,
            Attributes: SE_GROUP_ENABLED,
        }];
        LocalFree(sids as *mut c_void);
        if !groups.is_null() {
            LocalFree(groups as *mut c_void);
        }
        entries
    };
    Ok(entries)
}

struct CapabilitySids {
    entries: Vec<SID_AND_ATTRIBUTES>,
}

impl Drop for CapabilitySids {
    fn drop(&mut self) {
        for entry in &self.entries {
            if !entry.Sid.is_null() {
                // SAFETY: DeriveCapabilitySidsFromName 的 SID 由 LocalAlloc 分配。
                unsafe { LocalFree(entry.Sid) };
            }
        }
    }
}

impl CapabilitySids {
    fn new(network: bool) -> Result<Self, SandboxError> {
        Ok(Self {
            entries: if network {
                capability_entries()?
            } else {
                Vec::new()
            },
        })
    }
}

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: handle 由 CreateAppContainerToken 返回，所有权在本结构。
            unsafe { CloseHandle(self.0) };
        }
    }
}

unsafe fn launch(
    cwd: &Path,
    argv: &[String],
    token: HANDLE,
    capabilities: &mut SECURITY_CAPABILITIES,
) -> Result<i32, SandboxError> {
    let command_line = quote_command_line(argv);
    let mut cmd_w = wide(&command_line);
    let cwd_w = wide(&cwd.to_string_lossy());

    let mut si: STARTUPINFOEXW = std::mem::zeroed();
    si.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
    si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    let stdin_handle = inheritable_std_handle(STD_INPUT_HANDLE)?;
    let stdout_handle = inheritable_std_handle(STD_OUTPUT_HANDLE)?;
    let stderr_handle = inheritable_std_handle(STD_ERROR_HANDLE)?;
    si.StartupInfo.hStdInput = stdin_handle.0;
    si.StartupInfo.hStdOutput = stdout_handle.0;
    si.StartupInfo.hStdError = stderr_handle.0;

    let mut size = 0usize;
    InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size);
    if size == 0 {
        return Err(SandboxError::Prepare(
            "InitializeProcThreadAttributeList returned zero size".into(),
        ));
    }
    let mut list = vec![0u8; size];
    let list_ptr = list.as_mut_ptr().cast();
    if InitializeProcThreadAttributeList(list_ptr, 1, 0, &mut size) == 0 {
        return Err(last_error("InitializeProcThreadAttributeList"));
    }
    if UpdateProcThreadAttribute(
        list_ptr,
        0,
        PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES as usize,
        capabilities as *mut SECURITY_CAPABILITIES as *const c_void,
        std::mem::size_of::<SECURITY_CAPABILITIES>(),
        null_mut(),
        null(),
    ) == 0
    {
        DeleteProcThreadAttributeList(list_ptr);
        return Err(last_error("UpdateProcThreadAttribute"));
    }
    si.lpAttributeList = list_ptr;

    let mut pi = PROCESS_INFORMATION::default();
    let ok = CreateProcessAsUserW(
        token,
        null(),
        cmd_w.as_mut_ptr(),
        null(),
        null(),
        1,
        EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
        null(),
        cwd_w.as_ptr(),
        &si.StartupInfo,
        &mut pi,
    );
    DeleteProcThreadAttributeList(list_ptr);
    if ok == 0 {
        return Err(last_error("CreateProcessAsUserW"));
    }
    let _process = OwnedHandle(pi.hProcess);
    let _thread = OwnedHandle(pi.hThread);
    let job = attach_job(pi.hProcess);
    let wait = WaitForSingleObject(pi.hProcess, INFINITE);
    if wait == WAIT_FAILED {
        return Err(last_error("WaitForSingleObject"));
    }
    if wait != WAIT_OBJECT_0 {
        return Err(SandboxError::Prepare(format!(
            "unexpected wait result {wait}"
        )));
    }
    let mut code = 0u32;
    if GetExitCodeProcess(pi.hProcess, &mut code) == 0 {
        return Err(last_error("GetExitCodeProcess"));
    }
    if let Some(job) = job {
        CloseHandle(job);
    }
    Ok(code as i32)
}

fn inheritable_std_handle(which: u32) -> Result<OwnedHandle, SandboxError> {
    unsafe {
        let source = GetStdHandle(which);
        if source.is_null() || source == INVALID_HANDLE_VALUE {
            return Err(last_error("GetStdHandle"));
        }
        let mut duplicate: HANDLE = null_mut();
        if DuplicateHandle(
            GetCurrentProcess(),
            source,
            GetCurrentProcess(),
            &mut duplicate,
            0,
            1,
            DUPLICATE_SAME_ACCESS,
        ) == 0
        {
            return Err(last_error("DuplicateHandle"));
        }
        Ok(OwnedHandle(duplicate))
    }
}

fn attach_job(process: HANDLE) -> Option<HANDLE> {
    unsafe {
        let job = CreateJobObjectW(null(), null());
        if job.is_null() {
            return None;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if ok == 0 || AssignProcessToJobObject(job, process) == 0 {
            CloseHandle(job);
            return None;
        }
        Some(job)
    }
}

pub(super) fn last_error(context: &str) -> SandboxError {
    SandboxError::Prepare(format!(
        "{context} failed: {}",
        std::io::Error::last_os_error()
    ))
}

pub(super) fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

fn monotonic_tick() -> u64 {
    // 与进程 id 组合已经足够区分并发命令；不用于安全随机。
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
#[path = "elevated_test.rs"]
mod tests;
