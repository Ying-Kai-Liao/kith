//! How many processes named `claude` are running: what piled up when login probes were orphaned. Read from the
//! process table directly (libproc on macOS, /proc on Linux), never by spawning `ps`.

/// The name Claude Code's process runs under.
const NAME: &str = "claude";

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
    for &pid in pids.iter().take(got).filter(|p| **p > 0) {
        let mut name = [0u8; 64];
        // SAFETY: a writable 64-byte buffer, and its length.
        let len = unsafe { libc::proc_name(pid, name.as_mut_ptr().cast(), 64) };
        if let Ok(len) = usize::try_from(len)
            && name.get(..len) == Some(NAME.as_bytes())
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
        if e.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit())
            && std::fs::read_to_string(e.path().join("comm")).is_ok_and(|c| c.trim_end() == NAME)
        {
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
