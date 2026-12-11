//! The runner. One agent's steps run one at a time, under the agent's flock, from the agent's pinned snapshot:
//!
//! 1. the lock (`<state>/steps/<agent>.lock`, try-lock): held means a step runs (or a verb is about to start one), so this pass
//!    skips, after killing the group of a step that is past its deadline;
//! 2. the snapshot: `.pointers/<agent>.pin`, else `.good`; never a re-resolve, never a version that failed its checks;
//! 3. per step: the grant and the secrets (`secrets::step_grant`, with a fixed environment, never the caller's), then the
//!    record-then-run start the TLC model (`Steps.tla`, P4) requires:
//!    fork the child parked in its own process group, write `{pgid, stamp, deadline}` to `run.json`, only then write the go
//!    byte. A verb that dies before the byte closes the pipe and the child exits without exec'ing. The lock's descriptor is
//!    inherited by the child (and so by everything it starts), so the lock means "no step code still runs";
//! 4. wait, with a deadline that kills the whole group (TERM, a grace, KILL); the output is captured (64 KB), redacted, and the
//!    result written to `<state>/steps/<agent>/<service>.json`.
//!
//! A verb killed in the middle leaves the group and the lock; the next pass kills the group once it is past its deadline.
//! The broker's `call_<service>` children start the same way (`spawn_parked`, `go_and_wait`, serve.rs), into the same
//! lock and record, so a broker killed mid-call leaves a group the next pass ends the same way.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::Read as _;
use std::os::unix::io::AsRawFd as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use fs2::FileExt as _;

use super::status::{self, Outcome, Row, Running};
use super::sys::{self, Waited};
use super::{Step, declared, program_in};
use crate::lifecycle::proc;
use crate::pkg;
use crate::procstart::{self, Probe};
use crate::secrets::{self, StepRefusal};
use crate::threads::os;

/// What a step prints is kept to this much (the last of it).
const CAPTURE: usize = 64 * 1024;
/// A step that runs past this is killed, with everything it started.
pub const DEADLINE: Duration = Duration::from_secs(300);
/// Between TERM and KILL.
pub const GRACE: Duration = Duration::from_secs(5);
/// A timer pass skips a step that started less than this ago (a little under the timer's ten minutes, so a pass that comes
/// a few seconds early is not a skipped one).
pub const MIN_GAP: Duration = Duration::from_secs(9 * 60);
/// The service-less PATH of a step.
pub(super) const PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

/// Where things are for a run of steps.
pub struct Ctx {
    pub pkg: pkg::Ctx,
    pub secrets: secrets::Ctx,
    /// The account's home folder (the step's `HOME`).
    pub home: PathBuf,
    /// The environment the grant is read in: where Kith's folders are (`KITH_*`), never the caller's secrets or person.
    pub env: HashMap<String, String>,
    /// `USER` and `LANG` of the fixed environment.
    pub user: String,
    pub lang: String,
}

/// Variables of the caller that name a person, a run or a claim: never part of the environment a grant is read in.
const NOT_LOCATIONS: [&str; 7] = [
    "KITH_PERSON",
    "KITH_RUN_TOKEN",
    "KITH_RUN_SOCKET",
    "KITH_CORE_RUN_SOCKET",
    "KITH_TURN_CLAIM",
    "KITH_TURN_CONVERSATION",
    "KITH_AUTH_PROFILE",
];

impl Ctx {
    /// This process: its folders and its `KITH_*` locations, the given kernel folder.
    pub fn from_process(kernel: &Path) -> Ctx {
        let home = crate::paths::process_home();
        let mut env: HashMap<String, String> = std::env::vars()
            .filter(|(k, _)| {
                (k.starts_with("KITH_") || k.starts_with("HQ_"))
                    && !NOT_LOCATIONS.contains(&k.as_str())
            })
            .collect();
        env.insert("HOME".to_owned(), home.to_string_lossy().into_owned());
        env.insert("PATH".to_owned(), PATH.to_owned());
        let mut secrets = secrets::Ctx::from_process(kernel);
        secrets.person = None;
        Ctx {
            pkg: pkg::Ctx::from_process(kernel),
            secrets,
            home,
            env,
            user: std::env::var("USER").unwrap_or_default(),
            lang: std::env::var("LANG").unwrap_or_else(|_| "en_US.UTF-8".to_owned()),
        }
    }

    fn state(&self) -> &Path {
        &self.pkg.state
    }
}

/// How a pass runs.
#[derive(Debug, Clone, Copy)]
pub struct Opts {
    pub deadline: Duration,
    pub grace: Duration,
    /// Skip a step whose last start is newer than this.
    pub min_gap: Option<Duration>,
}

impl Default for Opts {
    fn default() -> Self {
        Opts {
            deadline: DEADLINE,
            grace: GRACE,
            min_gap: None,
        }
    }
}

/// The agents that declare steps in their snapshot, run one after the other (a pass over all of them: the host's timer).
pub fn run_all(ctx: &Ctx, opts: &Opts) -> Vec<Row> {
    let mut rows = Vec::new();
    for agent in pkg::installed(&ctx.pkg).into_keys() {
        let declares =
            snapshot_of(ctx, &agent).is_ok_and(|(snap, _)| !declared_in(&snap).steps.is_empty());
        if declares {
            rows.extend(run_agent(ctx, &agent, None, opts));
        }
    }
    rows
}

/// One step of one agent now, under the same lock as the timer's pass (the broker's `step_<service>`): a pass that holds the
/// lock answers `busy`, and nothing waits. `opts.min_gap` coalesces: a step that started less than that ago answers `recent`.
pub fn step_now(ctx: &Ctx, agent: &str, service: &str, opts: &Opts) -> Row {
    run_agent(ctx, agent, Some(service), opts)
        .pop()
        .unwrap_or_else(|| Row::refused(agent, service, Outcome::Failed, "", "no result"))
}

pub(super) fn declared_in(snap: &Path) -> super::Declared {
    let text = std::fs::read_to_string(snap.join("capabilities.yaml")).unwrap_or_default();
    declared(&text)
}

/// The folder a step runs from, and its version: the pinned one, else the good one; never one that failed its checks.
pub(super) fn snapshot_of(ctx: &Ctx, agent: &str) -> Result<(PathBuf, String), String> {
    let pointers = ctx.pkg.store.join(".pointers");
    let named = |ext: &str| {
        std::fs::read_to_string(pointers.join(format!("{agent}.{ext}")))
            .map(|v| v.trim().to_owned())
            .ok()
            .filter(|v| !v.is_empty() && ctx.pkg.store.join(format!("{agent}@{v}")).is_dir())
    };
    let Some(version) = named("pin").or_else(|| named("good")) else {
        return Err(format!(
            "{agent} has no pinned or good version in the store"
        ));
    };
    let snap = ctx.pkg.store.join(format!("{agent}@{version}"));
    if snap.join(".unchecked").exists() {
        return Err(format!("{agent}@{version} has not passed its checks"));
    }
    Ok((snap, version))
}

/// All of an agent's steps (or the one named), one at a time, or `busy` when another pass holds its lock.
pub fn run_agent(ctx: &Ctx, agent: &str, service: Option<&str>, opts: &Opts) -> Vec<Row> {
    let state = ctx.state();
    let who = service.unwrap_or("-");
    if !pkg::installed(&ctx.pkg).contains_key(agent) {
        return vec![Row::refused(
            agent,
            who,
            Outcome::Gone,
            "",
            &format!("no agent {agent}"),
        )];
    }
    let lock = match take_lock(state, agent) {
        Ok(Some(l)) => l,
        Ok(None) => {
            kill_overdue(state, agent, opts.grace);
            return vec![Row::refused(
                agent,
                who,
                Outcome::Busy,
                "",
                "another pass holds the lock",
            )];
        }
        Err(e) => {
            return vec![Row::refused(
                agent,
                who,
                Outcome::Failed,
                "",
                &format!("the lock: {e}"),
            )];
        }
    };
    // The lock is ours, so no step of this agent runs: a record that is left is from a verb that died.
    status::clear_running(state, agent);
    let (snap, version) = match snapshot_of(ctx, agent) {
        Ok(s) => s,
        Err(why) => return vec![failed(agent, who, "", &why)],
    };
    let d = declared_in(&snap);
    if !d.errors.is_empty() {
        return vec![failed(agent, who, &version, &d.errors.join("; "))];
    }
    let steps: Vec<&Step> = d
        .steps
        .iter()
        .filter(|s| service.is_none_or(|w| w == s.service))
        .collect();
    if steps.is_empty() && service.is_some() {
        return vec![failed(
            agent,
            who,
            &version,
            &format!("{agent} declares no step {who}"),
        )];
    }
    // A run is recorded in the snapshot so `gc` keeps the version while a step runs from it.
    let marker = snap
        .join(".runs")
        .join(format!("{}.step", std::process::id()));
    let _ = std::fs::create_dir_all(snap.join(".runs"));
    let _ = std::fs::write(&marker, "");
    let rows: Vec<Row> = steps
        .into_iter()
        .map(|s| {
            let row = run_step(ctx, &lock, agent, s, &snap, &version, opts);
            let _ = status::write_row(state, &row);
            row
        })
        .collect();
    let _ = std::fs::remove_file(marker);
    rows
}

fn failed(agent: &str, service: &str, version: &str, why: &str) -> Row {
    Row::refused(agent, service, Outcome::Failed, version, why)
}

/// `<state>/steps/<agent>.lock`, taken (flock, exclusive, no waiting), or `None` when another process holds it.
pub(super) fn take_lock(state: &Path, agent: &str) -> std::io::Result<Option<File>> {
    let path = status::lock_file(state, agent);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let f = OpenOptions::new().create(true).append(true).open(path)?;
    match f.try_lock_exclusive() {
        Ok(()) => Ok(Some(f)),
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(None),
        Err(e) => Err(e),
    }
}

/// The group of a step recorded in `run.json` that still runs: the leader (same start stamp), or, once the leader is gone,
/// the members it left. A record from before a reboot names nothing.
fn live_group(r: &Running) -> Option<i64> {
    let pid = u32::try_from(r.pgid).ok().filter(|p| *p > 1)?;
    if !procstart::from_this_boot(&r.stamp) {
        return None;
    }
    match procstart::probe(pid) {
        Probe::Alive(now) => now
            .as_deref()
            .is_none_or(|n| procstart::same_process(&r.stamp, n))
            .then_some(r.pgid),
        Probe::Gone => procstart::orphan_group(pid, &r.stamp).map(i64::from),
        Probe::Unknown => None,
    }
}

fn group_runs(pgid: i64) -> bool {
    os::pid_probe(-pgid)
}

/// A pass that found the lock held: when the step recorded for it is past its deadline, kill its group (TERM, the grace, KILL).
/// Not past it, or not recorded yet (a verb between the lock and the go byte): leave it.
pub(super) fn kill_overdue(state: &Path, agent: &str, grace: Duration) {
    let Some(r) = status::read_running(state, agent) else {
        return;
    };
    if status::now() < r.deadline {
        return;
    }
    if let Some(pgid) = live_group(&r) {
        terminate(pgid, grace);
    }
}

/// TERM to the group, the grace for it to leave, then KILL.
fn terminate(pgid: i64, grace: Duration) {
    os::signal_group(pgid, os::SIGTERM);
    let until = Instant::now() + grace;
    while group_runs(pgid) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    if group_runs(pgid) {
        os::signal_group(pgid, os::SIGKILL);
    }
}

/// The environment of a step: the fixed set, then the service's own variables. Nothing of the caller's.
pub(super) fn child_env(
    ctx: &Ctx,
    agent: &str,
    service: &str,
    own: &HashMap<String, String>,
) -> Vec<(OsString, OsString)> {
    let tmp = status::agent_dir(ctx.state(), agent).join("tmp");
    let _ = std::fs::create_dir_all(&tmp);
    let mut env: Vec<(String, String)> = vec![
        ("HOME".into(), ctx.home.to_string_lossy().into_owned()),
        ("USER".into(), ctx.user.clone()),
        ("LANG".into(), ctx.lang.clone()),
        ("PATH".into(), PATH.into()),
        ("TMPDIR".into(), tmp.to_string_lossy().into_owned()),
        ("KITH_AGENT".into(), agent.into()),
        (
            "KITH_HOME".into(),
            pkg::life(&ctx.pkg, agent).to_string_lossy().into_owned(),
        ),
        ("KITH_STEP".into(), service.into()),
        ("PYTHONNOUSERSITE".into(), "1".into()),
        ("PYTHONDONTWRITEBYTECODE".into(), "1".into()),
    ];
    for (k, v) in own {
        env.retain(|(have, _)| have != k);
        env.push((k.clone(), v.clone()));
    }
    env.into_iter().map(|(k, v)| (k.into(), v.into())).collect()
}

/// What a step is started with: everything the grant and the snapshot decided.
pub(super) struct Job<'a> {
    pub(super) ctx: &'a Ctx,
    pub(super) agent: &'a str,
    pub(super) service: &'a str,
    pub(super) version: &'a str,
    pub(super) snap: &'a Path,
    pub(super) argv: Vec<OsString>,
    pub(super) env: Vec<(OsString, OsString)>,
    /// The secret values in `env`: redacted from what the step prints.
    pub(super) secrets: Vec<String>,
    pub(super) opts: &'a Opts,
}

fn run_step(
    ctx: &Ctx,
    lock: &File,
    agent: &str,
    step: &Step,
    snap: &Path,
    version: &str,
    opts: &Opts,
) -> Row {
    let state = ctx.state();
    let svc = step.service.as_str();
    if let (Some(gap), Some(last)) = (opts.min_gap, status::last_started(state, agent, svc))
        && status::now() - last < gap.as_secs_f64()
    {
        return Row::refused(agent, svc, Outcome::Recent, version, "started a moment ago");
    }
    let Some(program) = program_in(snap, &step.program) else {
        return failed(
            agent,
            svc,
            version,
            &format!(
                "{} is not a file under tools/ of {agent}@{version}",
                step.program
            ),
        );
    };
    // No grant, no start: nothing of the service is read before this answers.
    let grant = match secrets::step_grant(&ctx.secrets, ctx.env.clone(), agent, svc) {
        Ok(g) => g,
        Err(StepRefusal::NotGranted(why)) => {
            return Row::refused(agent, svc, Outcome::NotGranted, version, &why);
        }
        Err(StepRefusal::Failed(why)) => return failed(agent, svc, version, &why),
    };
    let mut argv: Vec<OsString> = vec![program.into_os_string()];
    argv.extend(step.args.iter().map(OsString::from));
    let job = Job {
        ctx,
        agent,
        service: svc,
        version,
        snap,
        argv,
        env: child_env(ctx, agent, svc, &grant.own),
        secrets: grant.secrets,
        opts,
    };
    match spawn_parked(&job, lock, false) {
        Ok(started) => finish(&job, &started),
        Err(why) => failed(agent, svc, version, &why),
    }
}

/// A step forked and recorded, not yet allowed to exec.
pub(super) struct Started {
    pub(super) parked: proc::Parked,
    /// The read end of the child's standard output, and of its standard error unless `err_fd` is its own.
    pub(super) capture_fd: i32,
    /// The read end of the child's standard error, when `split` gave it a pipe of its own (the broker's calls answer each).
    pub(super) err_fd: Option<i32>,
    pub(super) record: Running,
}

/// Record-then-run, the first half (TLC P4): the child is forked parked in a process group of its own, holding the lock, and its
/// group is on disk in `run.json` before anything lets it exec. A verb that dies here closes the go pipe; the child exits.
/// `split`: standard error on a pipe of its own, else on the output's.
pub(super) fn spawn_parked(job: &Job, lock: &File, split: bool) -> Result<Started, String> {
    // one parked child at a time in this process: a second fork would hold the first one's go pipe open
    let _one = proc::exclusive();
    let pipe = || {
        proc::pipe()
            .map(|(r, w)| (proc::high(r), proc::high(w)))
            .map_err(|e| format!("the output pipe: {e}"))
    };
    let (cap_r, cap_w) = pipe()?;
    let err = if split {
        match pipe() {
            Ok(p) => Some(p),
            Err(e) => {
                proc::close(cap_r);
                proc::close(cap_w);
                return Err(e);
            }
        }
    } else {
        None
    };
    let close_reads = || {
        proc::close(cap_r);
        if let Some((r, _)) = err {
            proc::close(r);
        }
    };
    let started = status::now();
    // The lock goes to the child as its descriptor 9 (`keep`), made in the child alone: it holds the lock for as long as any step
    // code runs (everything it starts inherits it), and nothing else this process starts ever has it.
    let parked = proc::parked_to(
        &job.argv,
        job.snap,
        &job.env,
        true,
        Some(lock.as_raw_fd()),
        Some((cap_w, err.map_or(cap_w, |(_, w)| w))),
    );
    proc::close(cap_w);
    if let Some((_, w)) = err {
        proc::close(w);
    }
    let p = match parked {
        Ok(p) => p,
        Err(e) => {
            close_reads();
            return Err(format!("could not start: {e}"));
        }
    };
    let abandon = |p: &proc::Parked, why: String| {
        // the child exits without running anything
        proc::close(p.go);
        proc::close(p.err);
        close_reads();
        proc::reap(p.pid, None, true);
        why
    };
    let Some(stamp) = u32::try_from(p.pid).ok().and_then(procstart::start_stamp) else {
        return Err(abandon(
            &p,
            "could not read the start of the step's process".to_owned(),
        ));
    };
    let record = Running {
        agent: job.agent.to_owned(),
        service: job.service.to_owned(),
        pgid: i64::from(p.pid),
        stamp,
        started,
        deadline: started + job.opts.deadline.as_secs_f64(),
        version: job.version.to_owned(),
    };
    if let Err(e) = status::write_running(job.ctx.state(), &record) {
        return Err(abandon(&p, format!("could not record the step: {e}")));
    }
    Ok(Started {
        parked: p,
        capture_fd: cap_r,
        err_fd: err.map(|(r, _)| r),
        record,
    })
}

/// The second half: the go byte, then the wait with its deadline, the output and the result.
pub(super) fn finish(job: &Job, s: &Started) -> Row {
    let (buf, done) = capture(s.capture_fd);
    let (exit, timed_out) = match go_and_wait(job, s) {
        Ok(w) => w,
        Err(why) => return failed(job.agent, job.service, job.version, &why),
    };
    let _ = done.recv_timeout(Duration::from_secs(2));
    let text = {
        let b = buf
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        String::from_utf8_lossy(&b).into_owned()
    };
    let outcome = match (timed_out, exit) {
        (true, _) => Outcome::Timeout,
        (false, Some(0)) => Outcome::Ok,
        _ => Outcome::Failed,
    };
    Row {
        agent: job.agent.to_owned(),
        service: job.service.to_owned(),
        outcome,
        started: s.record.started,
        ended: status::now(),
        version: job.version.to_owned(),
        exit,
        tail: status::tail_of(&status::redact(&text, &job.secrets)),
    }
}

/// The go byte, then the wait with its deadline: the leader's exit code and whether the deadline killed it, or why it could not
/// start. Its output pipes are the caller's to read. When this returns, nothing of the group runs and `run.json` is cleared.
pub(super) fn go_and_wait(job: &Job, s: &Started) -> Result<(Option<i32>, bool), String> {
    let state = job.ctx.state();
    let (p, pgid) = (&s.parked, s.record.pgid);
    proc::write_byte(p.go, b'1');
    proc::close(p.go);
    let said = proc::read_to_end(p.err);
    proc::close(p.err);
    if !said.is_empty() {
        // the exec failed: the child is gone
        let why = p.why(&said);
        proc::reap(p.pid, None, true);
        status::clear_running(state, job.agent);
        return Err(format!("could not start: {why}"));
    }
    let end = Instant::now() + job.opts.deadline;
    let (exit, timed_out) = wait_for(p.pid, pgid, end, job.opts.grace);
    // anything the step left behind goes with it: the lock is free when this returns
    if group_runs(pgid) {
        os::signal_group(pgid, os::SIGKILL);
    }
    status::clear_running(state, job.agent);
    Ok((exit, timed_out))
}

/// Reads the capture pipe on a thread, keeping the last [`CAPTURE`] bytes; the receiver hears when it reached the end.
fn capture(fd: i32) -> (Arc<Mutex<Vec<u8>>>, mpsc::Receiver<()>) {
    let buf = Arc::new(Mutex::new(Vec::new()));
    let (tx, rx) = mpsc::channel();
    let (sink, mut file) = (Arc::clone(&buf), sys::own(fd));
    std::thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        while let Ok(n) = file.read(&mut chunk) {
            if n == 0 {
                break;
            }
            let mut b = sink
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            b.extend_from_slice(&chunk[..n]);
            if b.len() > CAPTURE {
                let cut = b.len() - CAPTURE;
                b.drain(..cut);
            }
        }
        let _ = tx.send(());
    });
    (buf, rx)
}

/// The leader's exit code (negative: a signal) and whether the deadline killed it. At the deadline the whole group gets TERM,
/// then KILL after the grace.
fn wait_for(pid: i32, group: i64, end: Instant, grace: Duration) -> (Option<i32>, bool) {
    let mut late = false;
    let mut termed: Option<Instant> = None;
    loop {
        match sys::try_wait(pid) {
            Waited::Exited(code) => return (Some(code), late),
            Waited::Gone => return (None, late),
            Waited::Running => {}
        }
        let now = Instant::now();
        if termed.is_none() && now >= end {
            late = true;
            os::signal_group(group, os::SIGTERM);
            termed = Some(now);
        }
        if termed.is_some_and(|t| now >= t + grace) {
            os::signal_group(group, os::SIGKILL);
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Whether a group recorded in `run.json` still runs (for `status`).
pub fn running_now(r: &Running) -> bool {
    live_group(r).is_some_and(group_runs)
}
