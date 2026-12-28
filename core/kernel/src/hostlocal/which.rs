//! Which host a run may reach. The kernel's tools ask [`find`], and only [`may_restart`] (stop, restart, uninstall, the
//! relay URL) and [`may_install`] (install, start, a typed update) let one touch the launchd job ([`elsewhere`] says when a refusal is about another Kith home).
//! The host binary's own clients (`kith serve mcp`, the statusline, `kith memory summary`, the preview of `kith rename`) and
//! the core's cutover ask [`find_own`]. Python twin of the kernel's half: `kernel/lib/kith_hostlocal.py`, whose `store_host`
//! also takes [`find_own`]'s sandbox for `kith recall`, `forget`, `summarise` and the recall index.
//!
//! - `KITH_SERVE_DIR` set: that host, as told. It may be restarted only when the folder really is the account's own
//!   `~/.kith/serve`: the launchd job is that host's, so a sandbox that is down must not restart it.
//! - Else, a Kith folder, agents folder or state folder that really is somewhere else than this account's default (a scratch
//!   home, a worker's own state): no host. Without this, such a run raised cards on the owner's live host.
//! - Else the default folders under a `HOME` that is not the account's (a test's throwaway home): only a host that answers on
//!   `$HOME/.kith/serve`'s own socket, never a knock on the live port and never a restart.
//! - Else this account's host.
//!
//! The job has a second condition on top of that, the moved-folder test on `KITH_SERVE_HOME`, which the host binary takes
//! its data folder from (and so `install` writes into the job). `KITH_SERVE_DIR` never excuses it. It passes when the
//! variable is unset or empty, or really is the account's own `~/.kith/serve`, or the folder the account's job file names
//! ([`super::job`]); with no job file at all, for [`may_install`] only. A relative path, or a job file that does not say,
//! refuses. Not asked on Windows, whose Run key records no folder.
//!
//! [`find_own`] differs in two ways. `KITH_SERVE_HOME` (the host binary's own data folder) names the host when it really is
//! somewhere else than the account's `~/.kith/serve` and `$HOME/.kith/serve`: a sandbox host's children keep reaching the
//! sandbox, while the live host's launchd job, whose runs inherit the variable, names nothing. And `kith-serve endpoint` is
//! never run: the account's folder is `~/.kith/serve`.
//!
//! The `cloud-sync.json` lookups (`access.rs`, `kith-auth`) deliberately do not ask here: they decide whether a guest is held
//! after a revoke, and "no host" must not read as "not held".

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::job::{self, Job};
use super::{LocalErr, connect};
use crate::paths::{self, Env};

/// The system whose job file the moved-folder test reads.
const MAC: bool = cfg!(target_os = "macos");

/// What a run with no host is told. Part of a sentence: each caller says around it what that costs.
pub const NOT_MINE: &str = "its Kith folder is not this account's default, so it has no host; to use one, set KITH_SERVE_DIR \
                            and KITH_SERVE_PORT";

/// The port of this account's host when `kith-serve endpoint` does not say.
const PORT: &str = "19224";

/// The variables that move a run's folders, the old spellings too: the default is what the paths are without them.
const FOLDERS: [&str; 6] = [
    "KITH_HOME",
    "KITH_AGENTS",
    "KITH_STATE",
    "HQ_HOME",
    "HQ_AGENTS",
    "HQ_STATE",
];

/// What names a run's host and folders, for an MCP server's entry: an engine may give the server only what the entry lists
/// (`secrets::mcp`).
pub const HOST_VARS: [&str; 8] = [
    "KITH_SERVE_DIR",
    "KITH_SERVE_PORT",
    "KITH_HOME",
    "KITH_STATE",
    "KITH_AGENTS",
    "HQ_HOME",
    "HQ_STATE",
    "HQ_AGENTS",
];

/// What the caller of [`find_own`] does with the folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// Opens the host's socket: under a throwaway `HOME`, only a host that answers there.
    Socket,
    /// Reads or writes the folder's files, host up or not: under a throwaway `HOME`, `$HOME/.kith/serve` unless that really
    /// is the account's.
    Files,
}

/// The home the OS names for this account, not `$HOME`.
pub fn account_home() -> Option<PathBuf> {
    crate::secrets::os_home()
}

/// [`find`]'s answer.
#[derive(Debug, PartialEq, Eq)]
pub enum Find {
    /// The host to ask. `said` is false when neither the run nor `kith-serve endpoint` named it and the defaults filled in
    /// (on Windows, any run without both variables).
    Host {
        data: PathBuf,
        port: String,
        said: bool,
    },
    /// Not this run's host: read no token, open no socket, knock on no port, restart nothing.
    NotMine,
}

#[derive(Debug, PartialEq, Eq)]
enum Whose {
    Told,
    Mine,
    TempHome,
    Other,
}

/// Whether two paths really are one place. A path that cannot be resolved (a loop of links) counts as different.
pub fn same(a: &Path, b: &Path) -> bool {
    paths::realpath_strict(a).is_some_and(|a| Some(a) == paths::realpath_strict(b))
}

/// `account` is the home the OS names (`None`: it can't say, which is not the account's home).
fn whose(home: &Path, account: Option<&Path>, kernel: &Path, env: Env<'_>) -> Whose {
    if env("KITH_SERVE_DIR").is_some_and(|v| !v.is_empty()) {
        return Whose::Told;
    }
    let own = paths::paths(home, kernel, env);
    let bare = |n: &str| (!FOLDERS.contains(&n)).then(|| env(n)).flatten();
    let default = paths::paths(home, kernel, &bare);
    if !(same(&own.home, &default.home)
        && same(&own.agents, &default.agents)
        && same(&own.state, &default.state))
    {
        return Whose::Other;
    }
    if account.is_some_and(|a| same(home, a)) {
        Whose::Mine
    } else {
        Whose::TempHome
    }
}

/// `$HOME` unset is the account's home, as Python's `Path.home()`.
fn or_account<'a>(home: &'a Path, account: Option<&'a Path>) -> &'a Path {
    match account {
        Some(a) if home.as_os_str().is_empty() => a,
        _ => home,
    }
}

/// The host of a run with this home, kernel and environment.
pub fn find(home: &Path, kernel: &Path, env: Env<'_>) -> Find {
    find_for(home, crate::secrets::os_home().as_deref(), kernel, env)
}

fn find_for(home: &Path, account: Option<&Path>, kernel: &Path, env: Env<'_>) -> Find {
    let home = or_account(home, account);
    let default_data = || home.join(".kith").join("serve");
    match whose(home, account, kernel, env) {
        Whose::Other => Find::NotMine,
        Whose::TempHome => {
            let data = default_data();
            // A host may really run under this HOME; nothing answering is no host, not a host that is down.
            match connect(&data, Duration::from_secs(2)) {
                Err(LocalErr::Down) => Find::NotMine,
                // Port 0 takes no connection: `status` can never knock on the live host's port from here.
                _ => Find::Host {
                    data,
                    port: "0".to_owned(),
                    said: true,
                },
            }
        }
        Whose::Told | Whose::Mine => {
            let given = |k: &str| env(k).filter(|v| !v.is_empty());
            let (data, port) = (given("KITH_SERVE_DIR"), given("KITH_SERVE_PORT"));
            if let (Some(d), Some(p)) = (&data, &port) {
                return Find::Host {
                    data: PathBuf::from(d),
                    port: p.clone(),
                    said: true,
                };
            }
            let asked = asked(kernel);
            let said = asked.is_some();
            let (d, p) = asked.unzip();
            Find::Host {
                data: data.or(d).map_or_else(default_data, PathBuf::from),
                port: port.or(p).unwrap_or_else(|| PORT.to_owned()),
                said,
            }
        }
    }
}

/// The host of a client that is part of the host binary or the core (see the top comment). `port` is the caller's
/// `--port`: the account's own run keeps it, any other is given a port only when something names it (`--port` other than
/// the default, or for a named folder `KITH_SERVE_PORT`), so a socket that is down never makes it knock on the live port.
/// Port 0 is none.
pub fn find_own(home: &Path, kernel: &Path, env: Env<'_>, port: u16, used: Use) -> Find {
    find_own_for(home, account_home().as_deref(), kernel, env, port, used)
}

/// [`find_own`] with the account's home given.
pub fn find_own_for(
    home: &Path,
    account: Option<&Path>,
    kernel: &Path,
    env: Env<'_>,
    port: u16,
    used: Use,
) -> Find {
    let home = or_account(home, account);
    let given = |k: &str| env(k).filter(|v| !v.is_empty());
    let sandbox = || {
        let v = PathBuf::from(given("KITH_SERVE_HOME")?);
        let account = account?;
        let live = [account, home].map(|h| h.join(".kith").join("serve"));
        (!live.iter().any(|l| same(&v, l))).then_some(v)
    };
    if let Some(data) = given("KITH_SERVE_DIR").map(PathBuf::from).or_else(sandbox) {
        let own = account.is_some_and(|a| same(&data, &a.join(".kith").join("serve")));
        let port = match (port.to_string(), given("KITH_SERVE_PORT")) {
            (p, _) if p != PORT => p,
            (_, Some(p)) => p,
            (p, None) if own => p,
            _ => "0".to_owned(),
        };
        return Find::Host {
            data,
            port,
            said: true,
        };
    }
    let data = home.join(".kith").join("serve");
    match (whose(home, account, kernel, env), used) {
        (Whose::Mine, _) => Find::Host {
            data,
            port: port.to_string(),
            said: true,
        },
        (Whose::TempHome, Use::Socket) => find_for(home, account, kernel, env),
        (Whose::TempHome, Use::Files)
            if !account.is_some_and(|a| same(&data, &a.join(".kith").join("serve"))) =>
        {
            let port = match port.to_string() {
                p if p != PORT => p,
                _ => "0".to_owned(),
            };
            Find::Host {
                data,
                port,
                said: true,
            }
        }
        // `Told` was answered above.
        _ => Find::NotMine,
    }
}

/// Whether this run may act on the account's installed launchd job (stop, restart, uninstall, the relay URL): the job
/// must be this run's ([`own_job`]) and `KITH_SERVE_HOME` must not point away from it (see the top comment).
pub fn may_restart(home: &Path, kernel: &Path, env: Env<'_>) -> bool {
    may_restart_for(home, crate::secrets::os_home().as_deref(), kernel, env)
}

/// [`may_restart`] with the account's home given.
pub fn may_restart_for(home: &Path, account: Option<&Path>, kernel: &Path, env: Env<'_>) -> bool {
    own_job(home, account, kernel, env) && folder_is_the_jobs(account, env, false, MAC)
}

/// Whether this run may write the job (install, start, a typed update): [`may_restart`], except that with no job file yet
/// there is no folder to disagree with, so a moved one may be installed.
pub fn may_install(home: &Path, kernel: &Path, env: Env<'_>) -> bool {
    may_install_for(home, crate::secrets::os_home().as_deref(), kernel, env)
}

/// [`may_install`] with the account's home given.
pub fn may_install_for(home: &Path, account: Option<&Path>, kernel: &Path, env: Env<'_>) -> bool {
    own_job(home, account, kernel, env) && folder_is_the_jobs(account, env, true, MAC)
}

/// Never from another home or a throwaway `HOME`, and for a named folder only when it is the account's own.
fn own_job(home: &Path, account: Option<&Path>, kernel: &Path, env: Env<'_>) -> bool {
    let home = or_account(home, account);
    match whose(home, account, kernel, env) {
        Whose::Mine => true,
        Whose::Told => account.is_some_and(|a| {
            env("KITH_SERVE_DIR")
                .is_some_and(|d| same(Path::new(&d), &a.join(".kith").join("serve")))
        }),
        Whose::TempHome | Whose::Other => false,
    }
}

/// The moved-folder test. Not [`find_own`]'s sandbox test, which `KITH_SERVE_DIR` answers first.
fn folder_is_the_jobs(
    account: Option<&Path>,
    env: Env<'_>,
    absent_passes: bool,
    mac: bool,
) -> bool {
    if cfg!(windows) {
        return true;
    }
    let Some(named) = env("KITH_SERVE_HOME").filter(|v| !v.is_empty()) else {
        return true;
    };
    let named = Path::new(&named);
    // A relative folder is another one wherever the job runs.
    let Some(account) = account.filter(|_| named.is_absolute()) else {
        return false;
    };
    if same(named, &account.join(".kith").join("serve")) {
        return true;
    }
    match job::read(account, env, mac) {
        Job::Absent => absent_passes,
        Job::Folder(folder) => same(named, &folder),
        Job::Unknown => false,
    }
}

/// Whether this run is from another Kith home with no host named, so that a refusal can say [`NOT_MINE`].
pub fn elsewhere(home: &Path, kernel: &Path, env: Env<'_>) -> bool {
    let account = crate::secrets::os_home();
    let home = or_account(home, account.as_deref());
    whose(home, account.as_deref(), kernel, env) == Whose::Other
}

/// What `kith-serve endpoint` says: two words, within 4 seconds.
#[cfg(unix)]
fn asked(kernel: &Path) -> Option<(String, String)> {
    let mut cmd = std::process::Command::new(kernel.join("bin").join("kith-serve"));
    cmd.arg("endpoint");
    let out = crate::secrets::run_command_with_timeout(cmd, Duration::from_secs(4))?;
    let mut words = out.split_whitespace();
    let (d, p) = (words.next()?, words.next()?);
    words.next().is_none().then(|| (d.to_owned(), p.to_owned()))
}

/// `kith-serve` is a bash script (windows-owner WI2): on Windows only the run's own variables name the host.
#[cfg(not(unix))]
fn asked(_: &Path) -> Option<(String, String)> {
    None
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests;
