//! The `kith` entry point: one binary for the host (`kith serve ...`) and the kernel's bash commands.
//!
//! `kith serve <host subcommand>` runs the host here. Everything else (`kith <agent>`, `kith doctor`,
//! `kith serve start`, ...) is handed to the kernel's bash entry with the same arguments, so it behaves
//! exactly like `hq ...` does. Run as `kith-serve` (the launchd job's binary name) the host never looks
//! for a kernel.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

#[cfg(not(test))]
use kith_kernel::helpers::executable;

/// The kernel's command, relative to the kernel folder. The only place that names it: change it here when
/// the kernel's entry point is renamed.
pub const KERNEL_ENTRY: &str = "bin/kith";
/// What a kernel from before the rename called its entry point: accepted when there is no `KERNEL_ENTRY`.
const OLD_KERNEL_ENTRY: &str = "bin/hq";
/// The kernel folder inside a packaged install, relative to the folder holding `bin/`.
const SHIPPED_KERNEL: &str = "share/kith/kernel";
/// Env var that names a kernel folder, first in the lookup.
pub const KERNEL_ENV: &str = "KITH_KERNEL";
/// `kith serve <verb>` that the kernel handles (building, installing and configuring the host; its bash
/// wrapper then calls this binary's host subcommands). Anything else after `serve` is the host's.
const KERNEL_SERVE_VERBS: &[&str] = &["start", "stop", "restart", "status", "relay", "help", "-h", "--help"];
/// Host subcommands that the host starts itself with its own binary (MCP servers, npm installs, Claude's
/// statusLine): never the kernel's, whatever the binary is called.
/// `kith memory <verb>` that the host answers (checks and history over the memory files); `ls` and `search` stay with
/// the kernel's kith-memory, which hands these here.
const MEMORY_VERBS: &[&str] = &["check", "log", "diff", "undo", "rm", "forget", "tidy", "hook", "summary"];
const HOST_INTERNAL: &[&str] = &["mcp", "npm", "node", "statusline", "compat"];

#[derive(Debug, PartialEq, Eq)]
pub enum Route {
    /// Run the host with these arguments (the first is the program name for usage text).
    Host(Vec<OsString>),
    /// Run the kernel's entry point with these arguments.
    Kernel(Vec<OsString>),
    /// Print the version.
    Version,
}

fn base(arg0: &OsString) -> String {
    Path::new(arg0).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Decides what a command line means. `args[0]` is the name the program was started under.
pub fn route(args: &[OsString]) -> Route {
    let Some(name0) = args.first() else { return Route::Host(vec!["kith-serve".into()]) };
    let rest = &args[1..];
    let kernel = |a: &[OsString]| Route::Kernel(a.to_vec());
    match base(name0).as_str() {
        "kith" => {}
        // `hq` as a second name for the same binary.
        "hq" => return kernel(rest),
        // kith-serve, and anything else: the host, as before.
        _ => return Route::Host(args.to_vec()),
    }
    match rest.first().and_then(|a| a.to_str()) {
        Some("--version" | "-V") => Route::Version,
        Some("serve") => match rest.get(1).and_then(|a| a.to_str()) {
            None => kernel(rest),
            Some(v) if KERNEL_SERVE_VERBS.contains(&v) => kernel(rest),
            // `kith serve --port N`: the foreground host (what the background job runs).
            Some(v) if v.starts_with('-') => Route::Host(host_args(&rest[..1], &rest[1..])),
            Some(_) => Route::Host(host_args(&[], &rest[1..])),
        },
        Some("memory") if rest.get(1).and_then(|a| a.to_str()).is_some_and(|v| MEMORY_VERBS.contains(&v)) => {
            Route::Host(host_args(&[], rest))
        }
        // `kith paths` and `kith kernel ...`: answered here by the kith-kernel crate. `kith logs` reads the host's JSON
        // log (read-only), so it works with the host down.
        Some("paths" | "kernel" | "logs") => Route::Host(host_args(&[], rest)),
        Some(s) if HOST_INTERNAL.contains(&s) => Route::Host(host_args(&[], rest)),
        _ => kernel(rest),
    }
}

fn host_args(lead: &[OsString], rest: &[OsString]) -> Vec<OsString> {
    let mut v: Vec<OsString> = vec!["kith serve".into()];
    v.extend(lead.iter().cloned());
    v.extend(rest.iter().cloned());
    v
}

/// The arguments that make this binary run a host subcommand: `install`, or `serve install` when it is
/// the `kith` binary. For the host starting itself.
pub fn self_args(sub: &[&str]) -> Vec<OsString> {
    let is_kith = std::env::current_exe().is_ok_and(|e| base(&e.into_os_string()) == "kith");
    let mut v: Vec<OsString> = Vec::new();
    if is_kith && !sub.first().is_some_and(|s| HOST_INTERNAL.contains(s)) {
        v.push("serve".into());
    }
    v.extend(sub.iter().map(OsString::from));
    v
}

/// The kernel's entry point in `dir`, if it is a kernel.
pub fn entry_in(dir: &Path) -> Option<PathBuf> {
    [KERNEL_ENTRY, OLD_KERNEL_ENTRY].iter().map(|e| dir.join(e)).find(|p| p.is_file())
}

fn is_kernel(dir: &Path) -> bool {
    // The Windows kernel folder is data only (no `bin/`, no `lib/`: nothing in it is a script); its `VERSION` says it is one.
    entry_in(dir).is_some() || (cfg!(windows) && dir.join("VERSION").is_file())
}

/// `KITH_<name>`, else the old `HQ_<name>`: how the host reads every setting the kernel names both ways. (`HQ_BIN` is
/// `KITH_KERNEL_BIN`: `KITH_BIN` already names the kith binary itself.)
pub fn var(name: &str) -> Option<OsString> {
    let new = if name == "BIN" { "KERNEL_BIN" } else { name };
    [format!("KITH_{new}"), format!("HQ_{name}")].iter().find_map(|k| std::env::var_os(k).filter(|v| !v.is_empty()))
}

/// Both spellings of a setting for a process the host starts: agents' role repos still read the HQ_ one.
pub fn both(name: &str, value: &str) -> [(String, String); 2] {
    let new = if name == "BIN" { "KERNEL_BIN" } else { name };
    [(format!("KITH_{new}"), value.to_owned()), (format!("HQ_{name}"), value.to_owned())]
}

/// The state folder, `KITH_STATE` in `kernel/lib/kith_paths.py` (the source of truth; the `kith-kernel` crate is its
/// port): `KITH_STATE`/`HQ_STATE`, else `~/.kith` once `~/.kith/.migrated` exists, else a real `~/.hq` (not migrated
/// yet), else `~/.kith`; in the old link layout (`~/.hq` links elsewhere) `<home>/state`, while the machine's own things
/// are in `~/.config/kith`: `machine_dir` is for those.
pub fn state_dir(home: &Path) -> PathBuf {
    folders(home).state
}

/// Where this Mac keeps what only it needs (`KITH_MACHINE`: auth, accounts, the host socket, live/ask): the state
/// folder on a real install, `~/.config/kith` in the old link layout.
pub fn machine_dir(home: &Path) -> PathBuf {
    folders(home).machine
}

/// All the kernel's folders for this process (`kith paths`): `KITH_HOME`/`HQ_HOME`, else `~/kith`, else `~/hq`, and
/// the rest of `kith_paths.py`'s rules. The folder around the kernel is the last fallback for the Kith folder.
pub fn folders(home: &Path) -> kith_kernel::paths::Paths {
    #[cfg(test)]
    if let Some(unit) = unit_folders(home, kith_kernel::paths::known_home().as_deref()) {
        return unit;
    }
    let kernel = current_kernel().unwrap_or_else(|| home.join("kith/kernel"));
    kith_kernel::paths::paths(home, &kernel, &kith_kernel::paths::process_env)
}

/// Unit tests never see this machine's Kith install: the one choke point for every `folders(process_home())` and
/// `machine_dir(known_home())` caller (the core link, the run mint, the schedule calls, the socket paths). A test that
/// gives its own home to `folders` keeps it; the process's own home (`real`) becomes a folder of this test process,
/// shared by its tests as `service::default_data_dir` is, and the variables that would point back out of it are not read.
#[cfg(test)]
fn unit_folders(home: &Path, real: Option<&Path>) -> Option<kith_kernel::paths::Paths> {
    let tmp = unit_home();
    if real != Some(home) && home != tmp {
        return None;
    }
    Some(kith_kernel::paths::paths(&tmp, &tmp.join("kith/kernel"), &unit_env))
}

/// The folder of this test process that stands for the machine's home.
#[cfg(test)]
fn unit_home() -> PathBuf {
    std::env::temp_dir().join(format!("kith-unit-home-{}", std::process::id()))
}

/// The variables that would point back out of [`unit_home`] are not read.
#[cfg(test)]
fn unit_env(name: &str) -> Option<String> {
    let hidden = ["STATE", "HOME", "AGENTS", "MACHINE", "KERNEL", "BIN"];
    let from_folder_var = hidden.iter().any(|h| name == format!("KITH_{h}") || name == format!("HQ_{h}"));
    if from_folder_var { None } else { kith_kernel::paths::process_env(name) }
}

/// The view a test's `CoreData::from_process` sends and resolves with: the confined home and the environment without the
/// folder variables, so what it sends and what `folders` resolves are the same folders.
#[cfg(test)]
pub(crate) fn unit_view(
    env: serde_json::Map<String, serde_json::Value>,
) -> (PathBuf, serde_json::Map<String, serde_json::Value>) {
    let env = env.into_iter().filter(|(k, _)| unit_env(k).is_some()).collect();
    (unit_home(), env)
}

/// The Kith folder: `KITH_HOME`/`HQ_HOME`, else `~/kith`, else `~/hq`.
pub fn home_dir(home: &Path) -> PathBuf {
    folders(home).home
}

/// Where the kernel is, in order: `$KITH_KERNEL` (a developer's checkout; the only way to run one), the installed CLI
/// (`<machine>/cli/current/share/kith/kernel`, the release the installer links), the old flat install
/// (`<machine>/share/kith/kernel`), then a kernel shipped next to the (real, symlinks resolved) binary
/// (`<prefix>/share/kith/kernel`: Homebrew and other packaged installs). No checkout is ever found by itself, and
/// the Mac app's own copy is not looked at: the app installs the CLI.
pub fn find_kernel(env: Option<OsString>, exe: Option<&Path>, machine: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = env.filter(|e| !e.is_empty()).map(PathBuf::from) {
        return is_kernel(&dir).then_some(dir);
    }
    let installed =
        machine.into_iter().flat_map(|m| [m.join("cli/current").join(SHIPPED_KERNEL), m.join(SHIPPED_KERNEL)]);
    let prefix =
        exe.and_then(|e| e.canonicalize().ok()).and_then(|e| e.parent()?.parent().map(|p| p.join(SHIPPED_KERNEL)));
    installed.chain(prefix).find(|c| is_kernel(c))
}

/// The kernel this process would run, by `find_kernel`'s rules for this binary and this machine. Looked up on every
/// call: `kith update` flips `cli/current` while the host runs, and the next run must use the new release.
pub fn current_kernel() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    // The machine folder is found without a kernel (`folders` asks `current_kernel` for its last fallback, which
    // would loop back here), as `folders` itself does when there is none.
    let machine = kith_kernel::paths::known_home().map(|h| machine_without_kernel(&h));
    find_kernel(std::env::var_os(KERNEL_ENV), exe.as_deref(), machine.as_deref())
}

fn machine_without_kernel(home: &Path) -> PathBuf {
    #[cfg(test)]
    if let Some(unit) = unit_folders(home, kith_kernel::paths::known_home().as_deref()) {
        return unit.machine;
    }
    kith_kernel::paths::paths(home, &home.join("kith/kernel"), &kith_kernel::paths::process_env).machine
}

/// The oldest kith CLI this host runs agents on: this host's own major.minor. The one place that names it.
pub const MIN_CLI: &str = concat!(env!("CARGO_PKG_VERSION_MAJOR"), ".", env!("CARGO_PKG_VERSION_MINOR"), ".0");

/// Which kith CLI the host runs agents on, and whether it may (`cli` in `compat` and `hello`).
#[derive(Debug, PartialEq, Eq)]
pub struct Cli {
    /// The kernel's `VERSION`; none for a checkout or a kernel from before the file.
    pub version: Option<String>,
    pub kernel: Option<PathBuf>,
    /// `$KITH_KERNEL` is set: a developer's kernel, never gated.
    pub dev: bool,
    pub ok: bool,
}

fn triple(v: &str) -> Option<(u64, u64, u64)> {
    let mut parts = v.trim().split(['-', '+']).next()?.split('.').map(|n| n.parse::<u64>().ok());
    Some((parts.next()??, parts.next()??, parts.next()??))
}

/// Judges the kernel `find_kernel` gives against `MIN_CLI`.
pub fn cli_status(env: Option<OsString>, exe: Option<&Path>, machine: Option<&Path>) -> Cli {
    let dev = env.as_ref().is_some_and(|e| !e.is_empty());
    let kernel = find_kernel(env, exe, machine);
    let version = kernel
        .as_ref()
        .and_then(|k| std::fs::read_to_string(k.join("VERSION")).ok())
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty());
    let new_enough = version.as_deref().and_then(triple).zip(triple(MIN_CLI)).is_some_and(|(v, min)| v >= min);
    Cli { ok: kernel.is_some() && (dev || new_enough), version, kernel, dev }
}

impl Cli {
    /// What the host tells apps: `{version, kernel, dev, min, ok}`.
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "version": self.version,
            "kernel": self.kernel.as_ref().map(|k| k.to_string_lossy()),
            "dev": self.dev,
            "min": MIN_CLI,
            "ok": self.ok,
        })
    }

    /// Why agent runs are refused, when they are.
    pub fn refusal(&self) -> Option<String> {
        let found = if self.kernel.is_none() { "none" } else { self.version.as_deref().unwrap_or("none") };
        (!self.ok).then(|| {
            format!(
                "Kith needs the kith CLI {MIN_CLI} or newer (found {found}). Run `kith update`, or update the Mac app."
            )
        })
    }
}

/// Whether `engine` is a word for Claude, in any case: the two doors that run a waiting turn take it from a turn's row and
/// from agent.md. An empty name is not one (a row that names no engine says nothing).
pub(crate) fn names_claude(engine: &str) -> bool {
    !engine.is_empty() && kith_kernel::engines::canonical(&engine.to_ascii_lowercase()) == kith_kernel::engines::DEFAULT
}

/// The `harness:` of the agent's pinned snapshot (`kith-pkg resolve`, what the launch reads: `$pkg/agent.md`), `claude` when
/// it names none; `None` when the snapshot cannot be read. Blocking (a process and the agents folder): call it off the async
/// workers.
pub(crate) fn harness_of_agent(agent: &str) -> Option<String> {
    let kernel = current_kernel()?;
    let out = std::process::Command::new(kernel.join("bin/kith-pkg"))
        .args(["resolve", agent])
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    let dir = out.status.success().then(|| PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()))?;
    harness_of_snapshot(&dir)
}

/// The harness the snapshot in `dir` names; `None` when its agent.md cannot be read (which `agent_harness` would call
/// `claude`).
fn harness_of_snapshot(dir: &Path) -> Option<String> {
    let file = dir.join("agent.md");
    std::fs::read_to_string(&file).ok()?;
    Some(kith_kernel::accounts::agent_harness(Some(&file)))
}

/// [`cli_status`] for this process and this machine.
pub fn current_cli() -> Cli {
    let exe = std::env::current_exe().ok();
    let machine = kith_kernel::paths::known_home().map(|h| machine_dir(&h));
    cli_status(std::env::var_os(KERNEL_ENV), exe.as_deref(), machine.as_deref())
}

/// The conversation lock's launcher the kernel's `kith <agent>` starts claude under (`kernel/bin/kith`, `KITH_STUB_BIN`).
/// A run the host starts has an empty environment, so the host names it: beside this program (a service copy in
/// `~/.kith/serve/bin`, a checkout's target folder), in the Mac app's bundle (`Resources/kith-serve` with
/// `Resources/kith/bin/kith-stub`), or beside the real path of the `kith` on PATH (`install.sh` links only `kith`).
#[cfg(not(test))]
const STUB_ENV: &str = "KITH_STUB_BIN";

/// [`STUB_ENV`]'s program for a host at `exe` with `kith` first on PATH, symlinks resolved before looking beside either:
/// beside the host or in the Mac app's CLI folder (`kith_kernel::helpers::beside`), else beside the `kith` on PATH.
pub fn find_stub(exe: Option<&Path>, kith: Option<&Path>) -> Option<PathBuf> {
    kith_kernel::helpers::find_stub(exe, kith)
}

/// `kith-holder` (the process holder Writer mode connects to) for a host at `exe`. Unlike the stub there is no PATH
/// step: the holder's one user is the core inside this host, which looks only where `kith_kernel::helpers::beside`
/// does, so a holder found anywhere else would be one the core never connects to.
pub fn find_holder(exe: &Path) -> Option<PathBuf> {
    kith_kernel::helpers::beside(exe, if cfg!(windows) { "kith-holder.exe" } else { "kith-holder" })
}

/// The program the Rust launch (`<program> kernel launch AGENT --exec ...`) is started from: `$KITH_BIN`, else this very binary (the host
/// and the kernel crate are one program). Not [`crate::agent::hq::bin`]: that is the bash entry when `KITH_KERNEL_BIN` is unset, and the
/// bash entry has no `kernel` verb. The schedule's launch (`detached/sched_launch.rs`) makes the same choice through it.
pub fn launch_program() -> Option<PathBuf> {
    launch_program_of(std::env::var_os("KITH_BIN"), std::env::current_exe().ok())
}

/// [`launch_program`] over its two inputs, so a test makes the choice production makes, with the built `kith` as `KITH_BIN`.
pub fn launch_program_of(kith_bin: Option<OsString>, current: Option<PathBuf>) -> Option<PathBuf> {
    kith_bin.map(PathBuf::from).filter(|p| p.is_file()).or(current)
}

/// `(KITH_STUB_BIN, program)` for a process the host starts, resolved once: an explicit `KITH_STUB_BIN` that runs wins.
/// None when there is no stub (the kernel then warns and runs unlocked, or refuses under `KITH_REQUIRE_STUB=1`).
pub fn stub_env() -> Option<(String, String)> {
    // Unit tests compare the environments of the runs they see; `find_stub` has its own test.
    #[cfg(test)]
    {
        None
    }
    #[cfg(not(test))]
    stub_env_found()
}

#[cfg(not(test))]
fn stub_env_found() -> Option<(String, String)> {
    static STUB: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    let found = STUB.get_or_init(|| {
        if let Some(given) = std::env::var_os(STUB_ENV).map(PathBuf::from).filter(|p| executable(p)) {
            return Some(given);
        }
        find_stub(std::env::current_exe().ok().as_deref(), crate::agent::backends::which("kith").as_deref())
    });
    found.as_ref().map(|p| (STUB_ENV.to_owned(), p.to_string_lossy().into_owned()))
}

/// Replaces this process with the kernel's entry point. Only returns on failure.
#[cfg(unix)]
pub fn exec_kernel(args: &[OsString]) -> anyhow::Error {
    use std::os::unix::process::CommandExt as _;
    let exe = std::env::current_exe().ok();
    let Some(kernel) = current_kernel() else {
        return anyhow::anyhow!(
            "kith: no kernel found. Install the CLI (curl -fsSL https://kithbot.app/install.sh | sh), or set {KERNEL_ENV} to a checkout's kernel folder"
        );
    };
    let entry = entry_in(&kernel).unwrap_or_else(|| kernel.join(KERNEL_ENTRY));
    let mut cmd = std::process::Command::new(&entry);
    cmd.args(args);
    // So the kernel's kith-serve installs this very binary on a packaged install, without cargo.
    if let Some(e) = exe.and_then(|e| e.canonicalize().ok()) {
        cmd.env("KITH_BIN", e);
    }
    anyhow::Error::new(cmd.exec()).context(format!("running {}", entry.display()))
}

/// Windows has no kernel entry to hand a verb to: the table in `kernel_windows` runs the ported verbs here and refuses
/// the rest by name. Only returns on failure.
#[cfg(not(unix))]
pub fn exec_kernel(args: &[OsString]) -> anyhow::Error {
    use crate::kernel_windows::{Answer, answer};
    match answer(args) {
        Answer::Refuse(why) => anyhow::anyhow!("kith: {why}"),
        Answer::Run(own) => {
            match std::env::current_exe().and_then(|e| std::process::Command::new(e).args(own).status()) {
                Ok(status) => std::process::exit(status.code().unwrap_or(1)),
                Err(e) => anyhow::Error::new(e).context("running the verb"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snapshot_says_its_harness_and_an_unreadable_one_says_nothing() {
        let dir = std::env::temp_dir().join(format!("kith-snapshot-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(harness_of_snapshot(&dir), None);
        for (line, said) in [("harness: codex\n", "codex"), ("harness: claude-code\n", "claude"), ("", "claude")] {
            std::fs::write(dir.join("agent.md"), format!("---\nname: a\n{line}---\nbody\n")).unwrap();
            assert_eq!(harness_of_snapshot(&dir).as_deref(), Some(said), "{line}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn v(a: &[&str]) -> Vec<OsString> {
        a.iter().map(OsString::from).collect()
    }

    fn stub_at(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    #[test]
    fn a_unit_test_never_gets_the_folders_of_the_machines_own_install() {
        let real = kith_kernel::paths::known_home().unwrap();
        for p in [crate::core_front::process_folders(), folders(&real)] {
            for dir in [&p.home, &p.state, &p.machine, &p.agents] {
                assert!(!dir.starts_with(&real), "{} is under the real home {}", dir.display(), real.display());
            }
        }
        assert!(machine_dir(&real).starts_with(std::env::temp_dir()));
    }

    #[test]
    fn a_home_a_test_names_is_kept_and_only_the_process_home_is_confined() {
        let own = std::env::temp_dir().join(format!("kith-own-home-test-{}", std::process::id()));
        assert!(unit_folders(&own, Some(Path::new("/some/real/home"))).is_none());
        assert!(unit_folders(Path::new("/some/real/home"), Some(Path::new("/some/real/home"))).is_some());
    }

    #[test]
    fn the_confined_folders_do_not_see_a_switch_in_the_real_home() {
        // A faked real home with a switched module; the confinement keeps the host out of it.
        let fake = std::env::temp_dir().join(format!("kith-fake-real-{}", std::process::id()));
        let switch = fake.join(".kith/core/cutover/schedules.switch");
        std::fs::create_dir_all(switch.parent().unwrap()).unwrap();
        std::fs::write(&switch, "").unwrap();
        let confined = unit_folders(&fake, Some(&fake)).unwrap();
        assert!(!confined.machine.starts_with(&fake));
        assert!(!crate::core_front::switch_file_exists(&confined, "schedules"));
        let _ = std::fs::remove_dir_all(&fake);
    }

    #[test]
    fn the_stub_and_holder_are_found_beside_the_host_in_the_app_bundle_and_through_the_kith_link() {
        let t = std::env::temp_dir().join(format!("kith-stub-find-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let (stub, holder) =
            if cfg!(windows) { ("kith-stub.exe", "kith-holder.exe") } else { ("kith-stub", "kith-holder") };
        // The app: Resources/kith-serve (the service runs it), Resources/kith/bin/{kith,kith-stub}.
        let res = t.join("Kith.app/Contents/Resources");
        std::fs::create_dir_all(&res).unwrap();
        std::fs::write(res.join("kith-serve"), "").unwrap();
        stub_at(&res.join(format!("kith/bin/{stub}")));
        assert_eq!(
            find_stub(Some(&res.join("kith-serve")), None),
            Some(res.join(format!("kith/bin/{stub}")).canonicalize().unwrap())
        );
        assert_eq!(find_holder(&res.join("kith-serve")), None, "no holder in this bundle yet");
        stub_at(&res.join(format!("kith/bin/{holder}")));
        assert_eq!(
            find_holder(&res.join("kith-serve")),
            Some(res.join(format!("kith/bin/{holder}")).canonicalize().unwrap())
        );
        // A service copy with the stub beside it wins over the bundle layout.
        let svc = t.join("serve/bin");
        std::fs::create_dir_all(&svc).unwrap();
        std::fs::write(svc.join("kith-serve"), "").unwrap();
        assert_eq!(find_stub(Some(&svc.join("kith-serve")), None), None, "nothing beside it, nothing on PATH");
        stub_at(&svc.join(stub));
        assert_eq!(find_stub(Some(&svc.join("kith-serve")), None), Some(svc.join(stub).canonicalize().unwrap()));
        // install.sh links only `kith` into ~/.local/bin; the stub is beside the link's target.
        #[cfg(unix)]
        {
            let (cli, local) = (t.join("cli/0.1.0/bin"), t.join(".local/bin"));
            std::fs::create_dir_all(&local).unwrap();
            std::fs::write(t.join("lone-serve"), "").unwrap();
            stub_at(&cli.join("kith-stub"));
            std::fs::write(cli.join("kith"), "").unwrap();
            std::os::unix::fs::symlink(cli.join("kith"), local.join("kith")).unwrap();
            assert_eq!(
                find_stub(Some(&t.join("lone-serve")), Some(&local.join("kith"))),
                Some(cli.join("kith-stub").canonicalize().unwrap())
            );
            // The holder has no PATH step: the core inside this host would never look there.
            stub_at(&cli.join("kith-holder"));
            assert_eq!(find_holder(&t.join("lone-serve")), None);
            // A stub that is not executable is not a stub.
            std::fs::set_permissions(
                cli.join("kith-stub"),
                <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o644),
            )
            .unwrap();
            assert_eq!(find_stub(Some(&t.join("lone-serve")), Some(&local.join("kith"))), None);
        }
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn kith_routes() {
        assert_eq!(route(&v(&["/x/kith", "--version"])), Route::Version);
        assert_eq!(route(&v(&["kith", "doctor"])), Route::Kernel(v(&["doctor"])));
        assert_eq!(route(&v(&["kith", "coder", "-p", "x"])), Route::Kernel(v(&["coder", "-p", "x"])));
        assert_eq!(
            route(&v(&["kith", "serve", "start", "--no-build"])),
            Route::Kernel(v(&["serve", "start", "--no-build"]))
        );
        assert_eq!(route(&v(&["kith", "serve"])), Route::Kernel(v(&["serve"])));
        assert_eq!(
            route(&v(&["kith", "serve", "install", "--port", "1"])),
            Route::Host(v(&["kith serve", "install", "--port", "1"]))
        );
        assert_eq!(
            route(&v(&["kith", "serve", "--port", "1"])),
            Route::Host(v(&["kith serve", "serve", "--port", "1"]))
        );
        assert_eq!(
            route(&v(&["kith", "statusline", "--", "x"])),
            Route::Host(v(&["kith serve", "statusline", "--", "x"]))
        );
        assert_eq!(route(&v(&["hq", "ls"])), Route::Kernel(v(&["ls"])));
        assert_eq!(route(&v(&["kith", "memory", "search", "x"])), Route::Kernel(v(&["memory", "search", "x"])));
        assert_eq!(route(&v(&["kith", "memory", "log", "f"])), Route::Host(v(&["kith serve", "memory", "log", "f"])));
        assert_eq!(route(&v(&["kith", "paths", "--json"])), Route::Host(v(&["kith serve", "paths", "--json"])));
        assert_eq!(route(&v(&["kith", "kernel", "version"])), Route::Host(v(&["kith serve", "kernel", "version"])));
        assert_eq!(
            route(&v(&["kith", "logs", "--since", "10m"])),
            Route::Host(v(&["kith serve", "logs", "--since", "10m"]))
        );
    }

    #[cfg(unix)]
    #[test]
    fn machine_folder_follows_the_migration_marker() {
        let t = std::env::temp_dir().join(format!("kith-machine-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let (new, old) = (t.join(".kith"), t.join(".hq"));
        // A Mac that has only kith serve's data in ~/.kith and its real state in ~/.hq: not migrated.
        std::fs::create_dir_all(new.join("serve")).unwrap();
        std::fs::create_dir_all(&old).unwrap();
        assert_eq!(machine_dir(&t), old);
        // `kith migrate` writes the marker (and links ~/.hq to ~/.kith).
        std::fs::write(new.join(".migrated"), "").unwrap();
        assert_eq!(machine_dir(&t), new);
        std::fs::remove_file(new.join(".migrated")).unwrap();
        std::fs::remove_dir(&old).unwrap();
        // ~/.hq a link to ~/.kith, or no ~/.hq at all: ~/.kith.
        std::os::unix::fs::symlink(&new, &old).unwrap();
        assert_eq!(machine_dir(&t), new);
        std::fs::remove_file(&old).unwrap();
        assert_eq!(machine_dir(&t), new);
        std::fs::remove_dir_all(&t).unwrap();
    }

    /// The host's three readers of the state folder (`machine_dir`, the memory `Layout`, the crate) never disagree.
    #[test]
    fn host_readers_agree_with_the_crate() {
        let t = std::env::temp_dir().join(format!("kith-agree-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let (new, old) = (t.join(".kith"), t.join(".hq"));
        let check = |want: &Path| {
            assert_eq!(state_dir(&t), want);
            assert_eq!(folders(&t).state, want);
            assert_eq!(crate::hqmem::Layout::for_home(&t).state, want);
        };
        // ~/.kith exists (kith serve made it) and ~/.hq is the real folder, no marker: ~/.hq. Layout used to say ~/.kith.
        std::fs::create_dir_all(new.join("serve")).unwrap();
        std::fs::create_dir_all(&old).unwrap();
        check(&old);
        // Migrated while a real ~/.hq is still there: ~/.kith.
        std::fs::write(new.join(".migrated"), "").unwrap();
        check(&new);
        assert_eq!(machine_dir(&t), new);
        std::fs::remove_dir_all(&t).unwrap();
    }

    /// Old link layout (`~/.hq` links elsewhere): the state is `<home>/state`, the machine's own things `~/.config/kith`.
    #[cfg(unix)]
    #[test]
    fn machine_is_not_state_in_the_old_link_layout() {
        let t = std::env::temp_dir().join(format!("kith-oldlink-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        std::fs::create_dir_all(t.join("disk/kernel")).unwrap();
        std::os::unix::fs::symlink(t.join("disk"), t.join(".hq")).unwrap();
        assert_eq!(machine_dir(&t), t.join(".config/kith"));
        assert_eq!(state_dir(&t).file_name().unwrap(), "state");
        assert_eq!(crate::hqmem::Layout::for_home(&t).state, state_dir(&t));
        std::fs::remove_dir_all(&t).unwrap();
    }

    #[test]
    fn kith_home_is_preferred_over_hq() {
        let t = std::env::temp_dir().join(format!("kith-home-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        std::fs::create_dir_all(t.join("hq")).unwrap();
        assert_eq!(home_dir(&t), t.join("hq"));
        std::fs::create_dir_all(t.join("kith")).unwrap();
        assert_eq!(home_dir(&t), t.join("kith"));
        std::fs::remove_dir_all(&t).unwrap();
    }

    #[test]
    fn both_spellings_of_a_setting() {
        assert_eq!(
            both("VIA", "serve"),
            [("KITH_VIA".to_owned(), "serve".to_owned()), ("HQ_VIA".to_owned(), "serve".to_owned())]
        );
        // KITH_BIN is the kith binary itself, so the kernel's command has its own name.
        assert_eq!(both("BIN", "/k")[0].0, "KITH_KERNEL_BIN");
        assert_eq!(both("BIN", "/k")[1].0, "HQ_BIN");
    }

    fn fake_kernel(dir: &Path) {
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::write(dir.join(KERNEL_ENTRY), "").unwrap();
    }

    fn fake_exe(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "").unwrap();
    }

    #[test]
    fn kith_serve_is_the_host() {
        assert_eq!(route(&v(&["/h/kith-serve", "install"])), Route::Host(v(&["/h/kith-serve", "install"])));
    }

    fn temp(name: &str) -> PathBuf {
        let t = std::env::temp_dir().join(format!("kith-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        std::fs::create_dir_all(&t).unwrap();
        t.canonicalize().unwrap()
    }

    #[test]
    fn finds_kernel_in_order() {
        let t = temp("kernel-order");
        let (m, exe) = (t.join("m"), t.join("p/bin/kith"));
        fake_exe(&exe);
        // A checkout under the home folder is never found by itself.
        fake_kernel(&t.join("home/kith/kernel"));
        assert_eq!(find_kernel(None, Some(&exe), Some(&m)), None);
        // Beside the binary (Homebrew), not `<prefix>/kernel`.
        fake_kernel(&t.join("p/kernel"));
        assert_eq!(find_kernel(None, Some(&exe), Some(&m)), None);
        let shipped = t.join("p").join(SHIPPED_KERNEL);
        fake_kernel(&shipped);
        assert_eq!(find_kernel(None, Some(&exe), Some(&m)), Some(shipped));
        // Old flat install wins over the packaged one, the installed CLI over both.
        let flat = m.join(SHIPPED_KERNEL);
        fake_kernel(&flat);
        assert_eq!(find_kernel(None, Some(&exe), Some(&m)), Some(flat));
        let cli = m.join("cli/current").join(SHIPPED_KERNEL);
        fake_kernel(&cli);
        assert_eq!(find_kernel(None, Some(&exe), Some(&m)), Some(cli));
        // $KITH_KERNEL wins over everything; a dir that is no kernel finds nothing.
        let envk = t.join("e");
        fake_kernel(&envk);
        assert_eq!(find_kernel(Some(envk.clone().into()), Some(&exe), Some(&m)), Some(envk));
        assert_eq!(find_kernel(Some(t.join("nope").into()), Some(&exe), Some(&m)), None);
        // The Mac app's own copy is not looked at.
        let app = t.join("App.app/Contents/Resources");
        fake_exe(&app.join("kith-serve"));
        fake_kernel(&app.join("kith").join(SHIPPED_KERNEL));
        assert_eq!(find_kernel(None, Some(&app.join("kith-serve")), None), None);
        std::fs::remove_dir_all(&t).unwrap();
    }

    #[test]
    fn the_gate_judges_the_found_kernel() {
        let t = temp("gate");
        let m = t.join("m");
        let kernel = m.join("cli/current").join(SHIPPED_KERNEL);
        // No CLI at all.
        let none = cli_status(None, None, Some(&m));
        assert!(!none.ok && none.version.is_none() && !none.dev);
        assert!(none.refusal().unwrap().contains("found none"));
        // An old install without VERSION is too old.
        fake_kernel(&kernel);
        let old = cli_status(None, None, Some(&m));
        assert!(!old.ok && old.kernel.is_some());
        assert!(old.refusal().unwrap().contains(&format!("CLI {MIN_CLI} or newer (found none)")));
        // Below, at, and above the minimum.
        let version = |v: &str| {
            std::fs::write(kernel.join("VERSION"), format!("{v}\n")).unwrap();
            cli_status(None, None, Some(&m))
        };
        assert!(!version("0.0.9").ok);
        assert!(version(MIN_CLI).ok);
        assert!(version("99.0.0").ok && version("99.0.0").refusal().is_none());
        assert!(!version("garbage").ok);
        assert_eq!(version("99.1.2-rc1").version.as_deref(), Some("99.1.2-rc1"));
        // A developer's kernel is not gated, and says so.
        let checkout = t.join("checkout/kernel");
        fake_kernel(&checkout);
        let dev = cli_status(Some(checkout.clone().into()), None, Some(&m));
        assert!(dev.ok && dev.dev && dev.version.is_none());
        assert_eq!(dev.json()["dev"], true);
        // KITH_KERNEL naming no kernel reports none, and refuses.
        let bad = cli_status(Some(t.join("nope").into()), None, Some(&m));
        assert!(bad.dev && !bad.ok && bad.kernel.is_none());
        std::fs::remove_dir_all(&t).unwrap();
    }

    #[test]
    fn versions_compare_numerically() {
        assert!(triple("0.10.0") > triple("0.9.9"));
        assert_eq!(triple("1.2.3-rc.1"), Some((1, 2, 3)));
        assert_eq!(triple("1.2"), None);
    }
}
