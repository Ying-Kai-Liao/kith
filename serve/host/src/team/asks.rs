//! The way to `kith ask` (T3): the host talks to asks only through the CLI (`--bg`, `delegations --json`, `--wait`, `--end`), so
//! the same code works when asks move to the core. Behind a trait so tests stand in for it. Every call blocks (a process):
//! callers run on a blocking thread.

use kith_wire::kernel::{Delegation, Delegations, command};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// One `kith ask --bg` the host starts for an item: a member's own conversation, named so a restart can find it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskStart {
    /// The asking agent: the lead. It is `KITH_AGENT` only; no session, so the answer wakes no one (the host delivers).
    pub lead: String,
    pub member: String,
    /// `team-<goal>-<item>`: the conversation every ask of the item continues.
    pub name: String,
    pub project: Option<String>,
    pub text: String,
}

pub trait Asks: Send + Sync {
    /// Starts the ask and answers its id.
    fn start(&self, req: &AskStart) -> Result<String, String>;
    /// The delegation records on this Mac: one call per pass.
    fn list(&self) -> Result<Vec<Delegation>, String>;
    /// The answer of an ask that has settled (`kith ask --wait ID` prints it again on every call).
    fn answer(&self, id: &str) -> Result<String, String>;
    /// Ends these asks: their runs stop and nothing answers into them afterwards.
    fn end(&self, ids: &[String]) -> Result<(), String>;
    /// Whether the run an open ask's record names is still there: `pid` as it was noted at `pid_ms`. A pid that began after
    /// that is a reused one. A doubt (an unreadable start, a stamp of another form) reads as alive: only the system saying
    /// "no such process" loses an item. Tests stand in for it.
    fn alive(&self, pid: i64, pid_ms: i64) -> bool {
        process_alive(pid, pid_ms)
    }
    /// Where the sweep reads GitHub (T6.2). None: no PR is read (the tests that do not look at PRs).
    fn gh(&self) -> Option<&dyn super::pr::Gh> {
        None
    }
}

/// `kith ask`'s own rule (`started_before` in kernel/bin/kith-ask): the run began no later than its record noted the pid, give
/// or take the two seconds the record is made in.
pub fn process_alive(pid: i64, pid_ms: i64) -> bool {
    use kith_kernel::procstart::{Probe, probe};
    let Ok(pid) = u32::try_from(pid) else { return true };
    match probe(pid) {
        Probe::Gone => false,
        Probe::Unknown | Probe::Alive(None) => true,
        Probe::Alive(Some(stamp)) => {
            stamp.strip_prefix('e').and_then(|ms| ms.parse::<i64>().ok()).is_none_or(|began| began <= pid_ms + 2000)
        }
    }
}

/// The real thing: the kernel's `kith ask`, run from the host's own environment.
pub struct KernelAsks;

const START_BUDGET: Duration = Duration::from_secs(60);
const READ_BUDGET: Duration = Duration::from_secs(30);

/// What an agent's run would carry and a host's `kith ask` must not: the caller is named explicitly, never inherited.
const NOT_INHERITED: [&str; 4] = ["KITH_ASK_ID", "CLAUDE_CODE_SESSION_ID", "KITH_PERSON", "KITH_AGENT"];

fn run(args: &[&str], agent: Option<&str>, budget: Duration) -> Result<String, String> {
    let bin = crate::agent::hq::bin().ok_or_else(crate::agent::hq::missing)?;
    let mut cmd = Command::new(bin);
    cmd.args(args).envs(crate::kernel::both("VIA", "serve")).envs(crate::kernel::stub_env());
    for k in NOT_INHERITED {
        cmd.env_remove(k);
    }
    cmd.env_remove(crate::runauth::TOKEN_ENV).env_remove(crate::runauth::SOCKET_ENV);
    if let Some(agent) = agent {
        cmd.env("KITH_AGENT", agent);
    }
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("kith ask: {e}"))?;
    let (mut out, mut err) = (child.stdout.take(), child.stderr.take());
    let (o, e) =
        (std::thread::spawn(move || read_all(out.as_mut())), std::thread::spawn(move || read_all(err.as_mut())));
    let deadline = Instant::now() + budget;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("kith ask took too long".into());
            }
        }
    };
    let (out, err) = (o.join().unwrap_or_default(), e.join().unwrap_or_default());
    if status.success() { Ok(out) } else { Err(format!("kith ask failed: {}", err.trim())) }
}

pub(super) fn read_all(r: Option<&mut impl std::io::Read>) -> String {
    let mut s = String::new();
    if let Some(r) = r {
        let _ = r.read_to_string(&mut s);
    }
    s
}

impl Asks for KernelAsks {
    fn gh(&self) -> Option<&dyn super::pr::Gh> {
        Some(&super::pr::KernelGh)
    }

    fn start(&self, req: &AskStart) -> Result<String, String> {
        let mut args = vec!["ask", "--bg", req.member.as_str(), "-c", "--as", req.name.as_str()];
        if let Some(p) = &req.project {
            args.extend(["-p", p.as_str()]);
        }
        args.extend(["--", req.text.as_str()]);
        let out = run(&args, Some(&req.lead), START_BUDGET)?;
        // `--bg` prints the id at once; the last word of the output is it.
        out.split_whitespace()
            .last()
            .map(str::to_owned)
            .filter(|id| !id.is_empty())
            .ok_or_else(|| "kith ask printed no id".into())
    }

    fn list(&self) -> Result<Vec<Delegation>, String> {
        let out = run(&command::delegations(), None, READ_BUDGET)?;
        serde_json::from_str::<Delegations>(out.trim()).map(|d| d.delegations).map_err(|e| format!("delegations: {e}"))
    }

    fn answer(&self, id: &str) -> Result<String, String> {
        run(&["ask", "--wait", id, "--timeout", "5"], None, READ_BUDGET).map(|s| s.trim().to_owned())
    }

    fn end(&self, ids: &[String]) -> Result<(), String> {
        let mut args = vec!["ask", "--end"];
        for id in ids {
            args.extend(["--ask", id.as_str()]);
        }
        run(&args, None, READ_BUDGET).map(|_| ())
    }
}
