//! Unix PTY 分配：exec_command 的 tty=true 使用真实伪终端。
//! 只负责 openpty/窗口大小/stdio dup；不负责进程启动或沙箱。
//! 失败时返回 io::Error，由调用方降级为工具错误。

use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::process::Stdio;
use std::sync::Mutex;

/// 分配一对 master/slave；master 交给 tokio，slave 的 dup 作为子进程 stdio。
pub(crate) fn open() -> io::Result<(File, File)> {
    // SAFETY: posix_openpt 返回新 fd；后续 grantpt/unlockpt 在失败时关闭。
    let master_fd = unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY) };
    if master_fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: master_fd 是刚创建的有效 fd。
    if unsafe { libc::grantpt(master_fd) } != 0 || unsafe { libc::unlockpt(master_fd) } != 0 {
        let error = io::Error::last_os_error();
        // SAFETY: 所有权尚未转移。
        unsafe { libc::close(master_fd) };
        return Err(error);
    }
    // ptsname 不是线程安全的；用全局锁串行化并立即复制字符串。
    let name = {
        static LOCK: Mutex<()> = Mutex::new(());
        let _guard = LOCK.lock().expect("ptsname lock poisoned");
        // SAFETY: master_fd 有效；返回指针在下次调用前有效，这里立即复制。
        let pointer = unsafe { libc::ptsname(master_fd) };
        if pointer.is_null() {
            let error = io::Error::last_os_error();
            unsafe { libc::close(master_fd) };
            return Err(error);
        }
        // SAFETY: ptsname 返回 NUL 结尾字符串。
        unsafe { std::ffi::CStr::from_ptr(pointer) }
            .to_string_lossy()
            .into_owned()
    };
    let slave_path = std::ffi::CString::new(name)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid pty path"))?;
    // SAFETY: slave_path 是合法 C 字符串；O_NOCTTY 防止抢控制终端，后面由子进程显式 TIOCSCTTY。
    let slave_fd = unsafe { libc::open(slave_path.as_ptr(), libc::O_RDWR | libc::O_NOCTTY) };
    if slave_fd < 0 {
        let error = io::Error::last_os_error();
        unsafe { libc::close(master_fd) };
        return Err(error);
    }
    // 120x40 是保守默认；模型需要更精确尺寸时可以后续扩展参数。
    let winsize = libc::winsize {
        ws_row: 40,
        ws_col: 120,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: ioctl 参数是有效 fd 与栈上 winsize。
    unsafe {
        libc::ioctl(master_fd, libc::TIOCSWINSZ, &winsize);
    }
    // SAFETY: 两个 fd 都由本函数独占，转成 File 后由 Rust 管理生命周期。
    let master = unsafe { File::from_raw_fd(master_fd) };
    let slave = unsafe { File::from_raw_fd(slave_fd) };
    Ok((master, slave))
}

/// 复制 slave fd 给 stdin/stdout/stderr；Stdio 会接管 dup 后的 fd。
pub(crate) fn dup_stdio(fd: RawFd) -> io::Result<Stdio> {
    // SAFETY: dup 只复制 fd；失败返回 -1。
    let duplicated = unsafe { libc::dup(fd) };
    if duplicated < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: duplicated 是新 fd，所有权交给 Stdio。
    Ok(unsafe { Stdio::from_raw_fd(duplicated) })
}

/// 让调用方方便拿到 RawFd；避免把 AsRawFd 泄漏到 exec_command。
pub(crate) fn raw_fd(file: &File) -> RawFd {
    file.as_raw_fd()
}

#[cfg(test)]
#[path = "pty_test.rs"]
mod tests;
