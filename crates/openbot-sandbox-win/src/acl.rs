//! AppContainer ACL 操作：为临时 SID 授予读写、添加 deny ACE，并在 Drop 时恢复。
//! 只处理文件对象 DACL；不创建 token、不启动进程。
//! 每个路径先备份原 DACL，命令结束后恢复；助手被强杀时可能残留 ACE。

use std::ffi::c_void;
use std::path::Path;
use std::ptr::null_mut;

use openbot_core::SandboxError;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::{
    DENY_ACCESS, EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW, SE_FILE_OBJECT,
    SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
};
use windows_sys::Win32::Security::{
    ACL, CONTAINER_INHERIT_ACE, DACL_SECURITY_INFORMATION, NO_INHERITANCE, OBJECT_INHERIT_ACE,
    PSECURITY_DESCRIPTOR, PSID,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_ALL_ACCESS, FILE_GENERIC_READ};

use super::wide;
use crate::WindowsSandboxPolicy;

#[derive(Default)]
pub(super) struct AclGuards {
    backups: Vec<AclBackup>,
}

struct AclBackup {
    path: Vec<u16>,
    sd: PSECURITY_DESCRIPTOR,
    dacl: *mut ACL,
}

impl Drop for AclBackup {
    fn drop(&mut self) {
        // SAFETY: path/sd 在备份生命周期内有效；恢复原始 DACL 后释放 SD。
        unsafe {
            SetNamedSecurityInfoW(
                self.path.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                self.dacl,
                std::ptr::null(),
            );
            if !self.sd.is_null() {
                LocalFree(self.sd);
            }
        }
    }
}

pub(super) unsafe fn apply_acl(
    guards: &mut AclGuards,
    policy: &WindowsSandboxPolicy,
    sid: PSID,
) -> Result<(), SandboxError> {
    // AppContainer 对 Windows/Program Files 的读依赖系统自带的 ALL APPLICATION PACKAGES ACE；
    // 不修改盘根 DACL（普通用户没有 WRITE_DAC），只授予 cwd/显式可读根。
    for root in &policy.readable_roots {
        add_ace(guards, root, sid, FILE_GENERIC_READ, true, GRANT_ACCESS)?;
    }
    for root in &policy.writable_roots {
        add_ace(guards, root, sid, FILE_ALL_ACCESS, true, GRANT_ACCESS)?;
    }
    // deny ACE 放在 allow 之后；Windows ACL 评估 deny 优先。
    for denied in &policy.deny_paths {
        add_ace(guards, denied, sid, FILE_ALL_ACCESS, false, DENY_ACCESS)?;
    }
    Ok(())
}

unsafe fn add_ace(
    guards: &mut AclGuards,
    path: &Path,
    sid: PSID,
    access: u32,
    inherit: bool,
    mode: i32,
) -> Result<(), SandboxError> {
    if !path.exists() {
        return Ok(());
    }
    let path_w = wide(&path.to_string_lossy());
    let mut sd: PSECURITY_DESCRIPTOR = null_mut();
    let mut old_dacl: *mut ACL = null_mut();
    let status = GetNamedSecurityInfoW(
        path_w.as_ptr(),
        SE_FILE_OBJECT,
        DACL_SECURITY_INFORMATION,
        null_mut(),
        null_mut(),
        &mut old_dacl,
        null_mut(),
        &mut sd,
    );
    if status != 0 {
        return Err(SandboxError::PathRejected(format!(
            "cannot read ACL for {}: error {status}",
            path.display()
        )));
    }
    guards.backups.push(AclBackup {
        path: path_w.clone(),
        sd,
        dacl: old_dacl,
    });

    let is_dir = path.is_dir();
    let inheritance = if inherit && is_dir {
        CONTAINER_INHERIT_ACE | OBJECT_INHERIT_ACE
    } else {
        NO_INHERITANCE
    };
    let entry = EXPLICIT_ACCESS_W {
        grfAccessPermissions: access,
        grfAccessMode: mode,
        grfInheritance: inheritance,
        Trustee: TRUSTEE_W {
            pMultipleTrustee: null_mut(),
            MultipleTrusteeOperation: 0,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_UNKNOWN,
            ptstrName: sid as *mut u16,
        },
    };
    let mut new_dacl: *mut ACL = null_mut();
    let status = SetEntriesInAclW(1, &entry, old_dacl, &mut new_dacl);
    if status != 0 {
        return Err(SandboxError::PathRejected(format!(
            "cannot build ACL for {}: error {status}",
            path.display()
        )));
    }
    let status = SetNamedSecurityInfoW(
        path_w.as_ptr(),
        SE_FILE_OBJECT,
        DACL_SECURITY_INFORMATION,
        null_mut(),
        null_mut(),
        new_dacl,
        std::ptr::null(),
    );
    if !new_dacl.is_null() {
        LocalFree(new_dacl as *mut c_void);
    }
    if status != 0 {
        return Err(SandboxError::PathRejected(format!(
            "cannot write ACL for {}: error {status}",
            path.display()
        )));
    }
    Ok(())
}
