//! How many processes run the Claude binary: what piled up when login probes were orphaned. Read from the process
//! table directly (libproc on macOS, /proc on Linux), never by spawning `ps`.
//!
//! Matched by executable path, not process name: Claude installs as `.../claude/versions/<version>` behind a
//! `claude` symlink, so the kernel's name for the process is the version number. Claude re-execs itself as helpers
//! (ugrep and the like) from the same binary; those count too, an overcount that is not worth excluding.

/// Whether an executable path is Claude's: the versioned install (`claude/versions/<v>`) or a binary called `claude`.
fn is_claude(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    parts.last() == Some(&"claude") || parts.windows(2).any(|w| w == ["claude", "versions"])
}

#[cfg(target_os = "macos")]
pub fn claude_count() -> Option<u64> {
    // SAFETY: a null buffer asks only for the size in bytes.
    let bytes = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    let n = usize::try_from(bytes).ok().filter(|n| *n > 0)? / size_of::<libc::c_int>();
    // Room for processes started since the count.
    let mut pids: Vec<libc::c_int> = vec![0; n + n / 8 + 16];
    let size = libc::c_int::try_from(pids.len() * size_of::<libc::c_int>()).ok()?;
    // SAFETY: the buffer holds `size` writable bytes; the call fills the front of it and returns the bytes used.
    let used = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), size) };
    let got = usize::try_from(used).ok()? / size_of::<libc::c_int>();
    let mut count = 0;
    let mut path = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    for &pid in pids.iter().take(got).filter(|p| **p > 0) {
        // SAFETY: a writable buffer of the length passed.
        let len = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), u32::try_from(path.len()).ok()?) };
        if let Ok(len) = usize::try_from(len)
            && len > 0
            && path.get(..len).is_some_and(|p| is_claude(&String::from_utf8_lossy(p)))
        {
            count += 1;
        }
    }
    Some(count)
}

#[cfg(target_os = "linux")]
pub fn claude_count() -> Option<u64> {
    let mut count = 0;
    for e in std::fs::read_dir("/proc").ok()?.flatten() {
        if !e.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let by_exe = std::fs::read_link(e.path().join("exe")).is_ok_and(|p| is_claude(&p.to_string_lossy()));
        if by_exe || std::fs::read_to_string(e.path().join("comm")).is_ok_and(|c| c.trim_end() == "claude") {
            count += 1;
        }
    }
    Some(count)
}

/// Neither macOS nor Linux: not read.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn claude_count() -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::is_claude;

    #[test]
    fn claude_is_the_versioned_install_or_a_binary_named_claude() {
        assert!(is_claude("/Users/x/.local/share/claude/versions/2.1.337"));
        assert!(is_claude("/opt/homebrew/bin/claude"));
        assert!(!is_claude("/usr/bin/ugrep"));
        assert!(!is_claude("/Users/x/claude-notes/foo"));
        assert!(!is_claude("/Users/x/claude/other"));
    }
}
