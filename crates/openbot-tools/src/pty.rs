//! Unix PTY 分配：exec_command 的 tty=true 使用真实伪终端。
//! 只负责 openpty/窗口大小/stdio dup；不负责进程启动或沙箱。
//! 失败时返回 io::Error，由调用方降级为工具错误。

use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::process::Stdio;

use nix::pty::{Winsize, openpty};

/// 分配一对 master/slave；master 交给 tokio，slave 的 dup 作为子进程 stdio。
pub(crate) fn open() -> io::Result<(File, File)> {
    // 120x40 是保守默认；模型需要更精确尺寸时可以后续扩展参数。
    let winsize = Winsize {
        ws_row: 40,
        ws_col: 120,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // openpty 负责 posix_openpt/grantpt/unlockpt/ptsname 与窗口大小设置。
    let pair = openpty(Some(&winsize), None).map_err(io::Error::other)?;
    Ok((File::from(pair.master), File::from(pair.slave)))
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
