//! Which host a run may reach. The kernel's tools ask [`find`], and only [`may_restart`] lets one touch the launchd job.
//! `kith serve mcp` (`serve/host/src/mcp.rs`) and the statusline (`serve/host/src/main.rs`) do not ask yet: they take
//! `service::data_dir()`. Python twin: `kernel/lib/kith_hostlocal.py`.
//!
//! - `KITH_SERVE_DIR` set: that host, as told. It may be restarted only when the folder really is the account's own
//!   `~/.kith/serve`: the launchd job is that host's, so a sandbox that is down must not restart it.
//! - Else, a Kith folder, agents folder or state folder that really is somewhere else than this account's default (a scratch
//!   home, a worker's own state): no host. Without this, such a run raised cards on the owner's live host.
//! - Else the default folders under a `HOME` that is not the account's (a test's throwaway home): only a host that answers on
//!   `$HOME/.kith/serve`'s own socket, never a knock on the live port and never a restart.
//! - Else this account's host.
//!
//! The `cloud-sync.json` lookups (`access.rs`, `kith-auth`) deliberately do not ask here: they decide whether a guest is held
//! after a revoke, and "no host" must not read as "not held".

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::{LocalErr, connect};
use crate::paths::{self, Env};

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
fn same(a: &Path, b: &Path) -> bool {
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

/// Whether this run may restart the account's launchd job: never from another home or a throwaway `HOME`, and for a named
/// folder only when it is the account's own.
pub fn may_restart(home: &Path, kernel: &Path, env: Env<'_>) -> bool {
    may_restart_for(home, crate::secrets::os_home().as_deref(), kernel, env)
}

pub(crate) fn may_restart_for(
    home: &Path,
    account: Option<&Path>,
    kernel: &Path,
    env: Env<'_>,
) -> bool {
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
