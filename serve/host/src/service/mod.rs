//! Platform glue: data dir, background service install (launchd / systemd /
//! the Windows Run key, in `unix.rs` and `windows.rs`),
//! keeping the machine awake during turns, pairing addresses, and the Claude
//! Code status line we route through the host.
//!
//! Everything here is blocking (`std::fs`, `std::process`): async callers go
//! through `spawn_blocking`.

use anyhow::{Context, Result, bail};
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use kith_kernel::hostlocal::which::{Find, NOT_MINE, Use, find_own};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

mod jobrule;
pub(crate) use jobrule::{may_install_job, may_touch_job};
mod runvalue;
use runvalue::host_program;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::{guard, install, installed, require_executable, start, stop, uninstall};
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{guard, install, installed, require_executable, start, stop, uninstall};

static BINARY_IDENTITY: OnceLock<(String, String)> = OnceLock::new();

/// Snapshot before serving: reading the path again after an update would identify
/// the replacement on disk rather than this running process.
pub fn capture_binary_identity() -> Result<()> {
    use std::io::Read as _;
    let exe = current_exe()?;
    // In chunks: a debug build is over 500 MB, and the e2e tests start several hosts at once.
    let mut file = std::fs::File::open(&exe)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = match file.read(&mut buf) {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            read => read?,
        };
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let mut hash = String::with_capacity(64);
    for byte in hasher.finalize() {
        write!(hash, "{byte:02x}")?;
    }
    let _ = BINARY_IDENTITY.set((exe.to_string_lossy().into_owned(), hash));
    Ok(())
}

/// This binary's resolved path, in the form other programs print it: Windows'
/// `canonicalize` adds a `\\?\` prefix that the apps' paths and shells don't have.
pub fn current_exe() -> std::io::Result<PathBuf> {
    Ok(plain(std::env::current_exe()?.canonicalize()?))
}

/// A canonical path without Windows' `\\?\` prefix (see [`current_exe`]).
fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
        Some(plain) if cfg!(windows) => PathBuf::from(plain),
        _ => path,
    }
}

pub fn binary_identity() -> Option<&'static (String, String)> {
    BINARY_IDENTITY.get()
}

/// Do not claim a restart succeeded while an old daemon still holds the data.
fn wait_for_host_exit() -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        match lock_host() {
            Ok(lock) => {
                drop(lock);
                return Ok(());
            }
            Err(error) if Instant::now() >= deadline => {
                return Err(error.context("old host did not exit; stop any manually started host before reinstalling"));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

pub const DEFAULT_PORT: u16 = crate::environment::PORT;

/// The user's home. Kith can't do anything useful without one, so its absence is fatal.
pub(crate) fn home() -> PathBuf {
    kith_kernel::paths::known_home()
        .expect("HOME (USERPROFILE on Windows) must be set: Kith keeps its data and agent settings there")
}

pub fn data_dir() -> PathBuf {
    // Empty is unset, as the rule for the job takes it (`jobrule`): not a path relative to the current folder.
    std::env::var_os("KITH_SERVE_HOME").filter(|v| !v.is_empty()).map_or_else(default_data_dir, PathBuf::from)
}

/// The host a client command of this binary reaches: `(its data folder, the port to knock on)`, or why this run has none
/// (`kith_kernel::hostlocal::which::find_own`). A run from another Kith home must not read a token, open a socket or a
/// serve.db of the live host, so those commands ask here and never take [`data_dir`], which is the host's own folder.
pub(crate) fn reach(port: u16, used: Use) -> Result<(PathBuf, u16), &'static str> {
    let home = kith_kernel::paths::process_home();
    // With no kernel found, the one `folders` assumes: an empty path would make the current folder the default.
    let kernel = crate::kernel::current_kernel().unwrap_or_else(|| home.join("kith/kernel"));
    let env = &kith_kernel::paths::process_env;
    match find_own(&home, &kernel, env, port, used) {
        Find::Host { data, port, .. } => Ok((data, port.parse().unwrap_or(0))),
        Find::NotMine => Err(NOT_MINE),
    }
}

/// What a command of this binary says when [`reach`] or [`reach_own`] refuses.
pub(crate) fn no_host(why: &str) -> anyhow::Error {
    anyhow::anyhow!("No host for this run: {why}")
}

/// [`reach`] for a command that reads or writes [`data_dir`] by that name: refused too when this run's host keeps another
/// folder, so naming a sandbox never lets such a command act on the live one's.
pub(crate) fn reach_own(port: u16) -> Result<(PathBuf, u16), &'static str> {
    let (data, port) = reach(port, Use::Files)?;
    if !kith_kernel::hostlocal::which::same(&data, &data_dir()) {
        return Err(
            "KITH_SERVE_DIR names a folder that is not this program's own data folder: set KITH_SERVE_HOME to it \
                    too, or unset KITH_SERVE_DIR",
        );
    }
    Ok((data, port))
}

/// serve.db for a command that opens it by path: `KITH_SERVE_DB`, else the one in [`reach`]'s folder.
pub(crate) fn reach_db() -> Result<PathBuf, &'static str> {
    match std::env::var_os("KITH_SERVE_DB") {
        Some(db) => Ok(PathBuf::from(db)),
        None => Ok(reach(DEFAULT_PORT, Use::Files)?.0.join("serve.db")),
    }
}

/// `KITH_SERVE_DB` for a `kith recall` or index run this host process starts: its own store, unless one is named already.
/// The child's rule reads `KITH_SERVE_HOME` only for a sandbox and lets `KITH_SERVE_DIR` win, so the host names its store.
/// Only for the running host's children.
pub(crate) fn own_db_env() -> Option<(String, String)> {
    std::env::var_os("KITH_SERVE_DB")
        .is_none()
        .then(|| ("KITH_SERVE_DB".to_owned(), data_dir().join("serve.db").to_string_lossy().into_owned()))
}

#[cfg(not(test))]
pub(crate) fn default_data_dir() -> PathBuf {
    home().join(crate::environment::DATA_FOLDER)
}

/// Unit tests never see a real host's data: tests that start a hub run its start-up clean-up, which deletes files.
#[cfg(test)]
pub(crate) fn default_data_dir() -> PathBuf {
    std::env::temp_dir().join(format!("kith-unit-{}", std::process::id()))
}

/// Opt-in (M1): the service starts `kith-holder supervise` and the holder starts and restarts the host (and with it the
/// core daemon), instead of the service starting the host and the host starting a holder. Off unless
/// `KITH_SERVE_HOLDER=1` is set when `install` runs, or `"holder": true` is in `<data dir>/config.json`; an install
/// that finds neither writes the job exactly as before. On macOS it is refused while the holder's folder, its secret
/// or the data folder is on a disk other than the boot volume (see `off_boot_volume`); `KITH_SERVE_HOLDER=force`
/// installs it anyway. The job file records the choice, so `start`, `stop` and
/// `restart` follow what `install` wrote; switching needs a new `install`.
fn holder_wanted() -> bool {
    if let Some(v) = std::env::var_os("KITH_SERVE_HOLDER") {
        return matches!(v.to_string_lossy().trim(), "1" | "true" | "yes" | "on" | "force");
    }
    std::fs::read_to_string(data_dir().join("config.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .is_some_and(|v| v["holder"] == true)
}

/// The words in front of the host in a job that runs it under the holder: `kith-holder supervise ... --`. The holder
/// program is the one the job's core will look for (`kernel::find_holder`: beside this program, or in the Mac app's CLI
/// folder), and the folder and the secret file are the core's own, so the holder this starts is the one the daemon says
/// hello to. `None`: not opted in.
fn holder_words() -> Result<Option<Vec<String>>> {
    if !holder_wanted() {
        return Ok(None);
    }
    let name = if cfg!(windows) { "kith-holder.exe" } else { "kith-holder" };
    let host = current_exe().context("locating the kith-serve binary")?;
    let Some(exe) = crate::kernel::find_holder(&host).map(plain) else {
        bail!("the holder is switched on but there is no {name} beside {} (install it beside kith)", host.display());
    };
    // The job's environment does not carry KITH_HOLDER_BIN, so its core would look beside the host and never connect
    // to a holder named only here. Both sides resolved: the holder beside the host may itself be a link.
    if let Some(given) = std::env::var_os("KITH_HOLDER_BIN").filter(|v| !v.is_empty()) {
        let given = PathBuf::from(given);
        if given.canonicalize().ok().map(plain) != exe.canonicalize().ok().map(plain) {
            bail!(
                "KITH_HOLDER_BIN names {} but the service's core will use {}: unset it, or put that holder beside the host",
                given.display(),
                exe.display()
            );
        }
    }
    let folders = crate::kernel::folders(&kith_kernel::paths::process_home());
    let (dir, secret) = crate::core_front::holder_files(&folders).context("preparing the holder's folder")?;
    if cfg!(target_os = "macos") && !holder_forced() {
        let paths = [resolved(&dir), resolved(&secret), resolved(&data_dir())];
        if let Some((path, mount)) = off_boot_volume(&paths, mount_of) {
            bail!(
                "{} is on {}, not the boot disk. A launchd job's holder cannot open files there until it has Full Disk \
                 Access: add the kith-holder binary ({}) in System Settings > Privacy & Security > Full Disk Access \
                 (at a path that stays put; a rebuilt or moved binary needs it again), then install with \
                 KITH_SERVE_HOLDER=force. Without it the job hangs on its first open.",
                path.display(),
                mount.display(),
                exe.display()
            );
        }
    }
    let words = [exe, PathBuf::from("supervise"), PathBuf::from("--dir"), dir, PathBuf::from("--secret-file"), secret];
    Ok(Some(words.iter().map(|w| w.to_string_lossy().into_owned()).chain(["--".to_owned()]).collect()))
}

fn holder_forced() -> bool {
    std::env::var("KITH_SERVE_HOLDER").is_ok_and(|v| v.trim() == "force")
}

/// The mounts a macOS launchd job reaches without a grant: the boot volume, seen at `/` and as its data half.
const BOOT_MOUNTS: [&str; 2] = ["/", "/System/Volumes/Data"];

/// The first of `paths` (already resolved) that sits on a mount other than the boot volume, with that mount.
/// `mount_of` names the mount point holding a path (injectable for tests).
fn off_boot_volume(paths: &[PathBuf], mount_of: impl Fn(&Path) -> Option<PathBuf>) -> Option<(PathBuf, PathBuf)> {
    paths.iter().find_map(|path| {
        let mount = mount_of(path)?;
        (!BOOT_MOUNTS.iter().any(|boot| mount == Path::new(boot))).then(|| (path.clone(), mount))
    })
}

/// `path` with symlinks resolved; a folder not made yet is resolved through its nearest existing parent.
fn resolved(path: &Path) -> PathBuf {
    path.ancestors()
        .find_map(|a| a.canonicalize().ok().map(|real| real.join(path.strip_prefix(a).unwrap_or(path))))
        .unwrap_or_else(|| path.to_path_buf())
}

/// The mount point holding `path`, as the kernel reports it (`statfs`).
#[cfg(target_os = "macos")]
fn mount_of(path: &Path) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt as _;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: `statfs` is plain integers and byte arrays, for which all-zero is a valid value.
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a NUL-terminated path and `st` a live, writable `statfs`.
    if unsafe { libc::statfs(c.as_ptr(), &raw mut st) } != 0 {
        return None;
    }
    // SAFETY: on success the kernel filled `f_mntonname` with a NUL-terminated path inside the struct.
    let name = unsafe { std::ffi::CStr::from_ptr(st.f_mntonname.as_ptr()) };
    Some(PathBuf::from(std::ffi::OsStr::from_bytes(name.to_bytes())))
}

#[cfg(not(target_os = "macos"))]
fn mount_of(_: &Path) -> Option<PathBuf> {
    None
}

fn create_parent(file: &Path) -> Result<()> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    Ok(())
}

/// Held by the daemon for its entire lifetime. OS advisory locks are released
/// after a crash, so a stale lock file never prevents recovery.
pub fn lock_host() -> Result<std::fs::File> {
    let path = data_dir().join("host.lock");
    create_parent(&path)?;
    let file = std::fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(path)?;
    fs2::FileExt::try_lock_exclusive(&file).context("another kith-serve is already running for this data directory")?;
    Ok(file)
}

/// How long a starting host waits for an exiting predecessor to release `host.lock` (launchd restarts it at once).
pub const LOCK_WAIT: Duration = Duration::from_secs(10);

/// A marker older than this is not a host that is leaving now (it crashed or the exit stalled).
const EXITING_FRESH: Duration = Duration::from_secs(30);

/// Set by [`mark_exiting`]. Waits for another process (the core) end on it: a host that is leaving must not hold its
/// shutdown for a core that is leaving too (the runtime waits for blocking threads when it drops).
/// Never cleared: no test may call `mark_exiting`, or every later test in the same binary would skip the core waits.
static EXITING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether this host has begun to exit.
pub fn is_exiting() -> bool {
    EXITING.load(std::sync::atomic::Ordering::Acquire)
}

fn exiting_marker() -> PathBuf {
    data_dir().join("host.exiting")
}

/// Called by a host right before it exits (watchdog or shutdown): tells a starting host that the lock is about
/// to be freed, so it should wait instead of refusing. Best effort; the OS drops the lock with the process.
pub fn mark_exiting() {
    EXITING.store(true, std::sync::atomic::Ordering::Release);
    let _ = std::fs::write(exiting_marker(), std::process::id().to_string());
}

fn predecessor_is_exiting() -> bool {
    let marker = exiting_marker();
    let Ok(pid) = std::fs::read_to_string(&marker) else { return false };
    pid.trim().parse::<u32>().is_ok_and(|pid| pid != std::process::id())
        && std::fs::metadata(&marker)
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().is_ok_and(|age| age < EXITING_FRESH))
}

/// Like `lock_host`, but while the holder is marked as exiting (see `mark_exiting`) it retries every 100 ms for
/// up to `wait`. A live holder (no fresh marker, or a marker from an older build) fails at once, and no host
/// ever shares the lock. A stale marker is harmless: its process is gone so the lock is free, and taking the
/// lock clears it.
pub fn lock_host_within(wait: Duration) -> Result<std::fs::File> {
    let deadline = Instant::now() + wait;
    loop {
        match lock_host() {
            Ok(lock) => {
                let _ = std::fs::remove_file(exiting_marker());
                return Ok(lock);
            }
            Err(error) if Instant::now() >= deadline || !predecessor_is_exiting() => return Err(error),
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

fn run(cmd: &str, args: &[&str]) -> Result<()> {
    let ok = Command::new(cmd).args(args).status().with_context(|| format!("running {cmd}"))?.success();
    if !ok {
        bail!("{cmd} {} failed", args.join(" "));
    }
    Ok(())
}

/// Holds a sleep inhibitor while any bot is working.
#[derive(Default)]
pub struct KeepAwake(Option<Child>);

impl KeepAwake {
    pub fn set(&mut self, on: bool) {
        match (on, self.0.is_some()) {
            (true, false) => {
                let pid = std::process::id().to_string();
                let child = if cfg!(target_os = "macos") {
                    Command::new("caffeinate").args(["-i", "-w", &pid]).stdout(Stdio::null()).spawn()
                } else if cfg!(windows) {
                    // The request lasts as long as the PowerShell holding it.
                    let script = format!(
                        "$k = Add-Type -Name P -Namespace W -PassThru -MemberDefinition '[DllImport(\"kernel32.dll\")] public static extern uint SetThreadExecutionState(uint f);'; $null = $k::SetThreadExecutionState(0x80000001); Wait-Process -Id {pid}"
                    );
                    let utf16: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
                    Command::new("powershell")
                        .args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &B64.encode(utf16)])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                } else {
                    Command::new("systemd-inhibit")
                        .args([
                            "--what=sleep:idle",
                            "--who=Kith",
                            "--why=A bot is working or a routine is scheduled",
                            "--mode=block",
                            "sleep",
                            "infinity",
                        ])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                };
                self.0 = child.map_err(|error| tracing::warn!(%error, "can't keep the machine awake")).ok();
            }
            (false, true) => {
                if let Some(mut c) = self.0.take() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
            }
            _ => {}
        }
    }
}

/// Addresses the phone can try, best first: Tailscale, then LAN.
pub fn addresses(port: u16) -> Vec<String> {
    let mut tailscale = vec![];
    let mut lan = vec![];
    for iface in if_addrs::get_if_addrs().unwrap_or_default() {
        if iface.is_loopback() {
            continue;
        }
        if let std::net::IpAddr::V4(ip) = iface.ip() {
            let o = ip.octets();
            // 100.64.0.0/10 is Tailscale's CGNAT range.
            if o[0] == 100 && (64..128).contains(&o[1]) {
                tailscale.push(format!("http://{ip}:{port}"));
            } else if ip.is_private() {
                lan.push(format!("http://{ip}:{port}"));
            }
        }
    }
    if let Ok(out) = Command::new("tailscale").args(["status", "--json"]).output()
        && let Ok(v) = serde_json::from_slice::<Value>(&out.stdout)
        && let Some(dns) = v["Self"]["DNSName"].as_str()
    {
        let dns = dns.trim_end_matches('.');
        if !dns.is_empty() {
            tailscale.insert(0, format!("http://{dns}:{port}"));
        }
    }
    tailscale.sort();
    tailscale.dedup();
    lan.sort();
    lan.dedup();
    tailscale.into_iter().chain(lan).collect()
}

pub fn host_name() -> String {
    let n = gethostname::gethostname().to_string_lossy().into_owned();
    n.trim_end_matches(".local").to_owned()
}

/// What the computer is, so phones can draw the right icon (Linux gets its penguin;
/// Windows counts as a desktop).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Device {
    Laptop,
    MacMini,
    MacStudio,
    IMac,
    MacPro,
    Desktop,
    Linux,
}

/// Detected once; on macOS from `system_profiler`'s model name.
pub fn device() -> Device {
    static DEVICE: OnceLock<Device> = OnceLock::new();
    *DEVICE.get_or_init(|| {
        if cfg!(windows) {
            return Device::Desktop;
        }
        if !cfg!(target_os = "macos") {
            return Device::Linux;
        }
        let out = Command::new("system_profiler").args(["SPHardwareDataType", "-json"]).output();
        let json: Value = out.ok().and_then(|o| serde_json::from_slice(&o.stdout).ok()).unwrap_or_default();
        mac_device(json["SPHardwareDataType"][0]["machine_name"].as_str().unwrap_or_default())
    })
}

fn mac_device(machine_name: &str) -> Device {
    match machine_name {
        n if n.starts_with("MacBook") => Device::Laptop,
        "Mac mini" => Device::MacMini,
        "Mac Studio" => Device::MacStudio,
        "iMac" | "iMac Pro" => Device::IMac,
        "Mac Pro" => Device::MacPro,
        _ => Device::Desktop,
    }
}

/// RFC 3986 percent-encoding of everything but unreserved characters.
fn pct(s: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// What the pairing QR carries (spec §4.1): public keys and a one-time code, no secrets
/// that outlive the code.
pub struct PairingQr<'a> {
    pub name: &'a str,
    pub computer_id: &'a str,
    pub sign_key: &'a str,
    pub box_key: &'a str,
    pub code: &'a str,
    pub urls: &'a [String],
    pub cloud: Option<&'a str>,
}

pub fn pairing_url(q: &PairingQr) -> String {
    let mut url = format!(
        "{}://pair?v=3&name={}&id={}&sk={}&bk={}&code={}&urls={}",
        crate::environment::URL_SCHEME,
        pct(q.name),
        q.computer_id,
        q.sign_key,
        q.box_key,
        q.code,
        pct(&q.urls.join(","))
    );
    if let Some(cloud) = q.cloud {
        url.push_str("&cloud=");
        url.push_str(&pct(cloud));
    }
    url
}

fn read_settings(settings: &Path) -> Result<Option<Value>> {
    match std::fs::read_to_string(settings) {
        Ok(text) => Ok(Some(serde_json::from_str(&text).context("parsing Claude settings")?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("reading {}", settings.display())),
    }
}

fn write_settings(settings: &Path, v: &Value) -> Result<()> {
    create_parent(settings)?;
    std::fs::write(settings, serde_json::to_string_pretty(v)? + "\n")
        .with_context(|| format!("writing {}", settings.display()))
}

/// Routes Claude Code's status line through `kith-serve statusline` so usage
/// limits reach the host locally. An existing status line keeps working: it is
/// wrapped (`kith-serve statusline -- <original>`) and restored on uninstall.
///
/// `host` is the stable installed binary to wrap with; `None` (dev builds, app
/// bundle, Homebrew Cellar, cargo target) never wraps, it only repairs a
/// wrapper whose binary no longer exists, so the user's own line is never lost.
pub fn ensure_statusline(settings: &Path, host: Option<&Path>) -> Result<bool> {
    let mut v = read_settings(settings)?.unwrap_or_else(|| json!({}));
    let current = v["statusLine"]["command"].as_str().map(str::to_owned);
    if v.get("statusLine").is_some() && current.is_none() {
        return Ok(false); // not a command status line; leave it alone
    }
    let wrapper = current.as_deref().and_then(wrapper_parts);
    let new_command = match (host, wrapper) {
        // A wrapper whose binary is gone: back to the user's own line.
        // With a stable host the repaired line is wrapped again in the same step.
        (None, Some((bin, original))) if !Path::new(bin).exists() => original.to_owned(),
        (Some(host), Some((bin, original))) if !Path::new(bin).exists() => wrap(host, original),
        (None, _) => return Ok(false),
        (Some(host), Some((bin, original))) => {
            if Path::new(bin) == host {
                return Ok(false);
            }
            wrap(host, original)
        }
        (Some(host), None) => wrap(host, current.as_deref().unwrap_or("")),
    };
    if new_command.is_empty() {
        if let Some(root) = v.as_object_mut() {
            root.remove("statusLine");
        }
    } else {
        v["statusLine"] = json!({"type": "command", "command": new_command});
    }
    write_settings(settings, &v)?;
    Ok(true)
}

fn wrap(host: &Path, original: &str) -> String {
    let ours = format!("'{}' statusline", host.to_string_lossy());
    if original.is_empty() { ours } else { format!("{ours} -- {original}") }
}

/// Undoes [`ensure_statusline`].
pub fn restore_statusline(settings: &Path) -> Result<()> {
    let Some(mut v) = read_settings(settings)? else { return Ok(()) };
    let Some(cmd) = v["statusLine"]["command"].as_str().map(str::to_owned) else { return Ok(()) };
    match unwrap_statusline(&cmd) {
        None => return Ok(()),
        Some("") => {
            if let Some(root) = v.as_object_mut() {
                root.remove("statusLine");
            }
        }
        Some(original) => v["statusLine"]["command"] = original.into(),
    }
    write_settings(settings, &v)
}

/// The host binary path and the command a wrapper wraps (empty when it wraps
/// nothing), or `None` when `cmd` isn't a `'<host>' statusline [-- <cmd>]` wrapper.
fn wrapper_parts(cmd: &str) -> Option<(&str, &str)> {
    // Ours always starts with the quoted host path followed by ` statusline`.
    let rest = cmd.strip_prefix('\'')?;
    let (bin, after) = rest.split_once("' statusline")?;
    let original = if after.is_empty() { "" } else { after.strip_prefix(" --")?.trim() };
    Some((bin, original))
}

/// The command our wrapper wraps (empty when it wraps nothing), or `None`
/// when `cmd` isn't ours.
fn unwrap_statusline(cmd: &str) -> Option<&str> {
    wrapper_parts(cmd).map(|(_, original)| original)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_program_is_the_one_the_holder_runs_or_the_first_word() {
        let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(host_program(&words(&["/h/kith-serve", "serve", "--port", "1"])).unwrap(), "/h/kith-serve");
        let held = words(&["/h/kith-holder", "supervise", "--dir", "/d", "--", "/h/kith-serve", "serve"]);
        assert_eq!(host_program(&held).unwrap(), "/h/kith-serve");
        assert!(host_program(&[]).is_none());
    }

    #[test]
    fn a_path_on_another_mount_than_the_boot_volume_is_found() {
        let mounts = |p: &Path| {
            Some(PathBuf::from(if p.starts_with("/Volumes/Disk") {
                "/Volumes/Disk"
            } else if p.starts_with("/Users") {
                "/System/Volumes/Data"
            } else {
                "/"
            }))
        };
        let on = |paths: &[&str]| off_boot_volume(&paths.iter().map(PathBuf::from).collect::<Vec<_>>(), mounts);
        assert_eq!(on(&["/Users/me/.kith/core/holder", "/opt/kith/data"]), None);
        // Any one of the folders is enough; the result names that path and its mount.
        assert_eq!(
            on(&["/Users/me/h", "/Users/me/h.secret", "/Volumes/Disk/data"]),
            Some((PathBuf::from("/Volumes/Disk/data"), PathBuf::from("/Volumes/Disk")))
        );
        // A mount lookup that fails is no reason to refuse.
        assert_eq!(off_boot_volume(&[PathBuf::from("/x")], |_| None), None);
    }

    // One test: both cases use the process-wide host.lock, so they cannot run in parallel.
    #[test]
    fn a_live_holder_fails_a_start_at_once_but_an_exiting_one_is_waited_for() {
        let held = lock_host().unwrap();
        let started = Instant::now();
        assert!(lock_host_within(Duration::from_secs(5)).is_err());
        assert!(started.elapsed() < Duration::from_secs(1));
        // The marker names another process, as a real predecessor's would.
        std::fs::write(exiting_marker(), (std::process::id() + 1).to_string()).unwrap();
        let releaser = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            drop(held);
        });
        let started = Instant::now();
        let lock = lock_host_within(Duration::from_secs(5)).unwrap();
        assert!(started.elapsed() >= Duration::from_millis(300));
        assert!(!exiting_marker().exists());
        releaser.join().unwrap();
        drop(lock);
    }

    fn temp_settings(contents: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kith-settings-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("settings.json");
        std::fs::write(&f, contents).unwrap();
        f
    }

    fn read(f: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(f).unwrap()).unwrap()
    }

    #[test]
    fn unit_tests_keep_out_of_the_real_data_folder() {
        assert!(
            std::env::var_os("KITH_SERVE_HOME").is_some() || !data_dir().starts_with(home()),
            "{}",
            data_dir().display()
        );
    }

    #[test]
    fn mac_models_map_to_devices() {
        assert_eq!(mac_device("MacBook Pro"), Device::Laptop);
        assert_eq!(mac_device("MacBook Air"), Device::Laptop);
        assert_eq!(mac_device("Mac mini"), Device::MacMini);
        assert_eq!(mac_device("Mac Studio"), Device::MacStudio);
        assert_eq!(mac_device("iMac"), Device::IMac);
        assert_eq!(mac_device(""), Device::Desktop);
        assert_eq!(serde_json::to_value(Device::MacMini).unwrap(), "macmini");
    }

    #[test]
    fn pairing_url_is_escaped() {
        let urls = ["http://100.1.2.3:19222".to_owned(), "http://a:1".to_owned()];
        let mut q = PairingQr {
            name: "Kevin's Mac",
            computer_id: "cid",
            sign_key: "sk",
            box_key: "bk",
            code: "c0de",
            urls: &urls,
            cloud: None,
        };
        assert_eq!(
            pairing_url(&q),
            format!(
                "{}://pair?v=3&name=Kevin%27s%20Mac&id=cid&sk=sk&bk=bk&code=c0de&urls=http%3A%2F%2F100.1.2.3%3A19222%2Chttp%3A%2F%2Fa%3A1",
                crate::environment::URL_SCHEME
            )
        );
        q.cloud = Some("https://cloud.example");
        assert!(pairing_url(&q).ends_with("&cloud=https%3A%2F%2Fcloud.example"));
    }

    /// A real file standing in for an installed host binary.
    fn fake_bin(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kith-bin-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join(name);
        std::fs::write(&f, "").unwrap();
        f
    }

    fn command(f: &Path) -> String {
        read(f)["statusLine"]["command"].as_str().unwrap().to_owned()
    }

    #[test]
    fn statusline_wraps_and_restores() {
        let host = fake_bin("kith");
        let f = temp_settings(r#"{"statusLine":{"type":"command","command":"sh ~/mine.sh"}}"#);
        assert!(ensure_statusline(&f, Some(&host)).unwrap());
        assert!(!ensure_statusline(&f, Some(&host)).unwrap(), "idempotent: no double wrap");
        assert_eq!(command(&f), format!("'{}' statusline -- sh ~/mine.sh", host.display()));
        restore_statusline(&f).unwrap();
        assert_eq!(command(&f), "sh ~/mine.sh");
    }

    #[test]
    fn statusline_without_original_is_removed_on_restore() {
        let host = fake_bin("kith");
        let f = temp_settings("{}");
        assert!(ensure_statusline(&f, Some(&host)).unwrap());
        assert_eq!(command(&f), format!("'{}' statusline", host.display()));
        restore_statusline(&f).unwrap();
        assert!(read(&f).get("statusLine").is_none());
        // No settings file at all: wrapping creates it, restoring a missing one is a no-op.
        let missing = temp_settings("{}").with_file_name("none.json");
        assert!(ensure_statusline(&missing, Some(&host)).unwrap());
        restore_statusline(&temp_settings("{}").with_file_name("absent.json")).unwrap();
    }

    #[test]
    fn statusline_leaves_non_command_lines_alone() {
        let host = fake_bin("kith");
        let text = r#"{"statusLine":{"type":"static","text":"hi"}}"#;
        let f = temp_settings(text);
        assert!(!ensure_statusline(&f, Some(&host)).unwrap());
        restore_statusline(&f).unwrap();
        assert_eq!(read(&f), serde_json::from_str::<Value>(text).unwrap());
    }

    #[test]
    fn statusline_repoints_a_moved_host() {
        let host = fake_bin("kith");
        let old = fake_bin("kith-serve"); // an older Kith build, still on disk
        let f = temp_settings(
            &json!({"statusLine": {"type": "command", "command": format!("'{}' statusline -- sh ~/mine.sh", old.display())}})
                .to_string(),
        );
        assert!(ensure_statusline(&f, Some(&host)).unwrap());
        assert_eq!(command(&f), format!("'{}' statusline -- sh ~/mine.sh", host.display()));
    }

    #[test]
    fn statusline_unwraps_dangling_wrappers() {
        let host = fake_bin("kith");
        let cmd = "'/gone/kith-serve' statusline -- sh ~/mine.sh";
        let f = temp_settings(&format!(r#"{{"statusLine":{{"type":"command","command":"{cmd}"}}}}"#));
        assert!(ensure_statusline(&f, None).unwrap(), "{cmd}");
        assert_eq!(command(&f), "sh ~/mine.sh", "repair only, no wrap");
        let f = temp_settings(&format!(r#"{{"statusLine":{{"type":"command","command":"{cmd}"}}}}"#));
        assert!(ensure_statusline(&f, Some(&host)).unwrap(), "{cmd}");
        assert_eq!(command(&f), format!("'{}' statusline -- sh ~/mine.sh", host.display()));
        // Dangling with nothing wrapped: the line is dropped, not left pointing nowhere.
        let f = temp_settings(r#"{"statusLine":{"type":"command","command":"'/gone/kith-serve' statusline"}}"#);
        assert!(ensure_statusline(&f, None).unwrap());
        assert!(read(&f).get("statusLine").is_none());
    }

    #[test]
    fn statusline_without_a_stable_host_never_wraps() {
        let f = temp_settings(r#"{"statusLine":{"type":"command","command":"sh ~/mine.sh"}}"#);
        assert!(!ensure_statusline(&f, None).unwrap());
        assert_eq!(command(&f), "sh ~/mine.sh");
        let live = fake_bin("kith-serve");
        let wrapped = format!("'{}' statusline -- sh ~/mine.sh", live.display());
        let f = temp_settings(&json!({"statusLine": {"type": "command", "command": wrapped}}).to_string());
        assert!(!ensure_statusline(&f, None).unwrap(), "a live wrapper is left as is");
        assert_eq!(command(&f), wrapped);
    }
}
