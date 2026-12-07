//! The two descriptor and wait calls the runner needs that `std` has no safe spelling for.
#![allow(unsafe_code)]

use std::fs::File;
use std::os::unix::io::{FromRawFd as _, RawFd};

/// A file that owns `fd` (and closes it): the read end of the capture pipe.
pub fn own(fd: RawFd) -> File {
    // SAFETY: the caller made `fd` and gives it up.
    unsafe { File::from_raw_fd(fd) }
}

/// How a `waitpid` of our own child ended.
pub enum Waited {
    Running,
    /// Not our child (already reaped): nothing to wait for.
    Gone,
    /// The exit code; negative: the signal that ended it.
    Exited(i32),
}

pub fn try_wait(pid: i32) -> Waited {
    let mut status = 0;
    loop {
        // SAFETY: waitpid(2) on our own child, without blocking.
        let got = unsafe { libc::waitpid(pid, &raw mut status, libc::WNOHANG) };
        if got < 0 {
            if std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            return Waited::Gone;
        }
        if got == 0 {
            return Waited::Running;
        }
        return Waited::Exited(if libc::WIFEXITED(status) {
            libc::WEXITSTATUS(status)
        } else if libc::WIFSIGNALED(status) {
            -libc::WTERMSIG(status)
        } else {
            status
        });
    }
}
