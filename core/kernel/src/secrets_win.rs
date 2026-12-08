//! The Windows build of `secrets`: only the pieces other modules stand on (`pyjson`, the timeout helper, the portable `access` re-export). The access decision itself (auth.json with its
//! flock and modes, the password database, `kith-auth`) stays Unix-only until retire-python P3 puts it in the core; nothing
//! that spawns `kith-auth` is reachable from here, and the callers that would are refused by name where they start.

#[path = "secrets/cmd.rs"]
mod cmd;
#[path = "secrets/pyjson.rs"]
pub mod pyjson;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

pub use cmd::run_command_with_timeout;

// The access rules are portable (`kith_kernel::access`); the Unix build re-exports them from here too, so a caller names one path.
pub use crate::access::*;

// ---- what the launch asks of `kith-auth`, and the answers it gets here ---------------------------------------------------
//
// The launch's plan asks `kith-auth` three things: who a run is for (`resolve`: an invited person, a bot guest, a room's
// people), the shared services an agent is granted (`mcp-config`), and the account's home. On Windows there is no `kith-auth`
// (retire-python P3-1 puts the people and the grants in the core), so the first is a refusal by name (the launch also refuses
// a guest before it asks, with the sentence the owner reads) and the second leaves the run without shared services, saying so.

impl Ctx {
    /// This process, for the launch: only the person matters here (nothing reads auth.json on Windows until P3-1).
    pub fn from_process(kernel: &Path) -> Ctx {
        let p = crate::paths::from_process(kernel);
        Ctx {
            auth: p.secrets.join("auth.json"),
            agents: p.agents,
            kernel: kernel.to_path_buf(),
            person: std::env::var("KITH_PERSON").ok().filter(|v| !v.is_empty()),
            now_ms: now_ms(),
            sandbox: Sandbox::Fixed(false),
            serve: ServeDir::Fixed(p.state.join("serve")),
            packages: Packages::Disk,
        }
    }
}

/// What a `kith-auth` command prints and exits with.
#[derive(Debug, PartialEq, Eq)]
pub struct Outcome {
    pub stdout: String,
    pub stderr: String,
    pub code: i32,
}

/// Every verb: refused, naming the package that ports it.
pub fn run(_c: &Ctx, verb: &str, _args: &[String]) -> Outcome {
    Outcome {
        stdout: String::new(),
        stderr: format!(
            "kith-auth {verb}: not on Windows yet (people, members and grants wait retire-python P3-1)\n"
        ),
        code: 1,
    }
}

/// How a shared service's server is started (decided once per launch).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Starter {
    Script,
    Program(String),
}

/// The servers of the shared services a run is granted, and what to say about the ones left out.
pub struct McpConfig {
    pub config: Value,
    pub notes: Vec<String>,
}

pub fn exec_program(
    _kith_bin: Option<&str>,
    _secrets_exec: Option<&str>,
    _lists: impl Fn(&Path) -> bool,
) -> Starter {
    Starter::Script
}

/// The shared services need the keys (`kith-auth`'s store), which Windows has no reader for yet: the run goes on with none.
#[allow(clippy::implicit_hasher)] // the same signature as the Unix build's
pub fn mcp_config(
    _c: &Ctx,
    _env: &HashMap<String, String>,
    _agent: &str,
    _starter: &Starter,
) -> Result<McpConfig, Die> {
    Err(Die {
        msg: "shared services are not on Windows yet (retire-python P3-1)".to_owned(),
        code: 1,
    })
}

/// What the launch exports from the services' `env_from` and what it says on stderr; there is no `env_from` on Windows.
#[derive(Debug, Default)]
pub struct ServiceEnv {
    pub vars: Vec<(String, String)>,
    pub notes: Vec<String>,
}

/// No service env on Windows (the shared services themselves are not there yet): the same signature as the Unix build's.
#[allow(clippy::implicit_hasher)]
pub fn service_env(_c: &Ctx, _env: &HashMap<String, String>, _agent: &str) -> ServiceEnv {
    ServiceEnv::default()
}

/// Takes out what an enclosing launch exported (named in `KITH_SERVICE_ENV`), as the Unix build's: on the inherited
/// environment only, never a name the launcher reads itself.
#[allow(clippy::implicit_hasher)]
pub fn scrub_service_env(env: &mut HashMap<String, String>) {
    let mark = env
        .remove("KITH_SERVICE_ENV")
        .or_else(|| env.remove("HQ_SERVICE_ENV"));
    env.remove("HQ_SERVICE_ENV");
    for k in mark.iter().flat_map(|m| m.split(',')) {
        let own = ["HOME", "PATH", "USERPROFILE"].contains(&k)
            || k.starts_with("KITH_")
            || k.starts_with("HQ_");
        if !own {
            env.remove(k);
        }
    }
}

/// Puts the exported variables into a launch's environment, as the Unix build's: sets each name not already set and
/// records what it set.
#[allow(clippy::implicit_hasher)]
pub fn apply_service_env(env: &mut HashMap<String, String>, vars: Vec<(String, String)>) {
    let mut set = Vec::new();
    for (k, v) in vars {
        if env.get(&k).is_none_or(String::is_empty) {
            env.insert(k.clone(), v);
            set.push(k);
        }
    }
    if !set.is_empty() {
        env.insert("KITH_SERVICE_ENV".to_owned(), set.join(","));
    }
}

/// The account's home folder: `%USERPROFILE%` (an absolute one), or `$HOME` where Git Bash sets it.
pub(crate) fn os_home() -> Option<PathBuf> {
    let home = crate::paths::process_home();
    (!home.as_os_str().is_empty() && home.is_absolute()).then_some(home)
}

/// Run a program and read its standard output; `None` when it can't start, outlives `limit`, or fails.
pub(crate) fn run_with_timeout(program: &Path, args: &[&str], limit: Duration) -> Option<String> {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    run_command_with_timeout(cmd, limit)
}
