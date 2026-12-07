//! apply_patch 的文件 IO：用 openat + O_NOFOLLOW 逐级打开目录，避免 check-then-write 的 symlink 竞态。
//! 只接受已经过 safe_path 规范化、位于允许根内的绝对路径。
//! 非 Unix 平台退回 tokio fs；Windows 仍未实现沙箱。

#[cfg(not(unix))]
use std::path::Path;

#[cfg(unix)]
mod unix {
    use std::ffi::CString;
    use std::fs::File;
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Component, Path};

    fn cstring(value: &std::ffi::OsStr) -> io::Result<CString> {
        CString::new(value.as_bytes())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "NUL in path"))
    }

    fn openat_dir(dir: &File, name: &std::ffi::OsStr) -> io::Result<File> {
        let name = cstring(name)?;
        // SAFETY: name 是合法 C 字符串；dir fd 有效。
        let fd = unsafe {
            libc::openat(
                dir.as_raw_fd(),
                name.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: fd 由 openat 新建，所有权转给 File。
        Ok(unsafe { File::from_raw_fd(fd) })
    }

    fn open_parent(path: &Path, create: bool) -> io::Result<(File, CString)> {
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no parent"))?;
        let name = path
            .file_name()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
        // SAFETY: 根目录是固定系统路径。
        let mut dir = File::open("/")?;
        for component in parent.components() {
            let Component::Normal(part) = component else {
                continue;
            };
            match openat_dir(&dir, part) {
                Ok(next) => dir = next,
                Err(error) if create && error.kind() == io::ErrorKind::NotFound => {
                    let part_c = cstring(part)?;
                    // SAFETY: dir fd 有效；part_c 是合法 C 字符串。
                    let created = unsafe { libc::mkdirat(dir.as_raw_fd(), part_c.as_ptr(), 0o755) };
                    if created != 0 {
                        return Err(io::Error::last_os_error());
                    }
                    dir = openat_dir(&dir, part)?;
                }
                Err(error) => return Err(error),
            }
        }
        Ok((dir, cstring(name)?))
    }

    fn open_file(path: &Path, flags: libc::c_int) -> io::Result<File> {
        let (dir, name) = open_parent(path, false)?;
        // SAFETY: dir fd 与 name 有效；O_NOFOLLOW 阻止最终分量是 symlink。
        let fd = unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags | libc::O_NOFOLLOW) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: fd 由 openat 新建。
        Ok(unsafe { File::from_raw_fd(fd) })
    }

    pub(crate) fn read_to_string(path: &Path) -> io::Result<String> {
        use std::io::Read;
        let mut file = open_file(path, libc::O_RDONLY | libc::O_CLOEXEC)?;
        let mut text = String::new();
        file.read_to_string(&mut text)?;
        Ok(text)
    }

    pub(crate) fn write(path: &Path, contents: &[u8], create_parents: bool) -> io::Result<()> {
        use std::io::Write;
        let (dir, name) = open_parent(path, create_parents)?;
        // SAFETY: dir fd 与 name 有效；O_NOFOLLOW 阻止最终分量是 symlink。
        let fd = unsafe {
            libc::openat(
                dir.as_raw_fd(),
                name.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                0o644,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: fd 由 openat 新建。
        let mut file = unsafe { File::from_raw_fd(fd) };
        file.write_all(contents)
    }

    pub(crate) fn remove_file(path: &Path) -> io::Result<()> {
        let (dir, name) = open_parent(path, false)?;
        // SAFETY: dir fd 与 name 有效；unlinkat 不跟随最终 symlink。
        let result = unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), 0) };
        if result != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

#[cfg(unix)]
pub(crate) use unix::{read_to_string, remove_file, write};

#[cfg(not(unix))]
pub(crate) fn read_to_string(path: &Path) -> std::io::Result<String> {
    std::fs::read_to_string(path)
}

#[cfg(not(unix))]
pub(crate) fn write(path: &Path, contents: &[u8], create_parents: bool) -> std::io::Result<()> {
    if create_parents {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(path, contents)
}

#[cfg(not(unix))]
pub(crate) fn remove_file(path: &Path) -> std::io::Result<()> {
    std::fs::remove_file(path)
}

#[cfg(test)]
#[path = "patch_io_test.rs"]
mod tests;
