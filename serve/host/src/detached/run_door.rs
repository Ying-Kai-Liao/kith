//! The one host module that starts and reports a detached run, whatever kind it is (design 2026-11-21-wake-s4 R3, settled
//! 2026-11-24; the cron job of `kith-sched` was the first kind, `core_cron.rs`, and the wake turn is the second,
//! `cards/resume/wake_clock.rs`). A detached run is a turn the core queued that no host began: the host claims it, starts a
//! process of its own in a group of its own, waits for it and tells the core how it ended.
//!
//! Per pulled turn:
//! 1. **Claim** it with no process yet (`CoreWriter::claim_run_as`, `conversations::sched_run` in the core). A host change
//!    before the run attaches gives the turn back (adopt requeues it); a pause, a revoke or the rollback cancel it.
//! 2. **Spawn** the kind's command in its own process group (Windows: its own process group and no console window), with the
//!    claim's id where the kind says. It outlives a host restart. The process records its own pid on the claim (`claim.attach`,
//!    a check-and-set) before it starts the engine, and goes no further when that fails.
//! 3. **Report**: a thread waits for the child and tells the core `done` (clean exit) or `exit` (anything else: the turn is
//!    `failed`, never put back: its prompt may have gone out). A host that was restarted meanwhile has no such thread: the
//!    core's `end_gone` ends the claim when the process is gone.
//!
//! A call that frees the claim (the cancel of a run that could not start, the cancel and the report of one that ended) is asked
//! again until the core answers ([`until_told`]): a claim of kind `turn` with no process would otherwise hold the conversation
//! for as long as this host lives (only an adopt at the next start ends it) and every later turn would park behind it. A
//! refusal is an answer: the claim or turn is gone. The retry lives on the run's own thread, which ends with the host process
//! (adopt handles what a stop leaves).
//!
//! What a kind gives: its claim kind, the command (its words and environment) and, when it has them, the turn on stdin and the
//! file its stderr goes to. Everything else is here.

use crate::terminal::core_writer::{CoreWriter, RunClaim, Told};
use serde_json::Value;
use std::any::Any;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What [`start`] came to.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Started {
    /// Claimed and running as a process of its own.
    Ran,
    /// Not now (a writer holds the conversation, the core did not answer): the turn stays queued and is pulled again.
    Later,
    /// The turn is gone (the core cancelled it, it was claimed elsewhere, its person was revoked): nothing to do.
    Gone,
    /// It cannot run and the claim is given back: the turn is cancelled with this reason.
    Failed(String),
    /// The claim was made and the run could not start: [`start`] cancelled the turn itself, with this reason.
    Cancelled(String),
}

/// The turn a kind runs.
pub(crate) struct Run<'a> {
    pub turn: i64,
    pub conversation: &'a str,
    pub person: &'a str,
    /// The core's claim kind: `scheduleRun`, `wakeRun` or `askRun`.
    pub kind: &'static str,
    /// What the run is called in a reason ("kith-sched run-turn"): "couldn't start <what>".
    pub what: &'static str,
    /// What the run's end is called in a reason ("the scheduled run"): "<ended> ended with <status>".
    pub ended: &'static str,
    /// Told why when the run did not end well, once the end is reported (the Feed's failing card for a cron job).
    pub on_fail: Option<FailHook>,
}

/// What a kind does with the reason of a run that ended badly. Runs on the waiter's thread.
pub(crate) type FailHook = Arc<dyn Fn(&str) + Send + Sync>;

/// What a kind starts once its turn is claimed.
pub(crate) struct Launch {
    /// The command, not yet started. [`detach`] is applied here.
    pub cmd: Command,
    /// The turn the process reads on stdin (the cron job's); `None` for one that reads none.
    pub stdin: Option<Value>,
    /// A file the process's stderr goes to (the run's log): the reason of a refusal is read from its last line. `None`: stderr
    /// is a pipe the report reads.
    pub err_file: Option<PathBuf>,
    /// Told the process's pid once it started (a run token binds to it); what it answers is held until the process ended and
    /// was reported (the token's grant).
    pub bind: Option<Bind>,
}

/// What a kind does with the started process's pid, and what it keeps until the run is reported.
pub(crate) type Bind = Box<dyn FnOnce(u32) -> Box<dyn Any + Send> + Send>;

/// What a kind adds to the waiter that holds its child (the `ask` kind's: a stop of the ask ends the claim, and the child is the
/// waiter's to kill; the answer is told to the ask once the run is reported).
pub(crate) struct Watch {
    /// How often `ended` is asked while the child lives.
    pub every: Duration,
    /// Whether the core ended the run's claim (`ask.end`, a Stop, a revoke): the child is stopped, and the end is reported as usual.
    pub ended: Box<dyn Fn() -> bool + Send>,
    /// Run once on the waiter's thread after the end was reported (the core's answer to the report settles nothing for an ask).
    pub after: Box<dyn FnOnce() + Send>,
}

/// Claims `run`'s turn, starts what `launch` makes of the claim's id and reports its end. Blocking until the process is started
/// (the wait and the report are a thread of their own).
pub(crate) fn start(
    writer: &Arc<CoreWriter>,
    run: &Run<'_>,
    launch: impl FnOnce(i64) -> Result<Launch, String>,
) -> Started {
    start_timed(writer, run, None, launch)
}

/// [`start`] for a run with a limit: past `timeout` the waiter stops the run's whole group, waits until it is gone and only then
/// reports it failed ("timed out after N s"). `None` is [`start`]: no limit.
pub(crate) fn start_timed(
    writer: &Arc<CoreWriter>,
    run: &Run<'_>,
    timeout: Option<Duration>,
    launch: impl FnOnce(i64) -> Result<Launch, String>,
) -> Started {
    start_inner(writer, run, timeout, |claim| launch(claim).map(|l| (l, None)))
}

/// [`start`] for a kind that also gives the waiter a [`Watch`]. One start, whatever the kind: the claim, the spawn and the report
/// are the same code.
pub(crate) fn start_with(
    writer: &Arc<CoreWriter>,
    run: &Run<'_>,
    launch: impl FnOnce(i64) -> Result<(Launch, Option<Watch>), String>,
) -> Started {
    start_inner(writer, run, None, launch)
}

fn start_inner(
    writer: &Arc<CoreWriter>,
    run: &Run<'_>,
    timeout: Option<Duration>,
    launch: impl FnOnce(i64) -> Result<(Launch, Option<Watch>), String>,
) -> Started {
    let claim = match writer.claim_run_as(run.kind, run.conversation, run.person, run.turn) {
        RunClaim::Claimed(id) => id,
        RunClaim::Later | RunClaim::Down(_) => return Started::Later,
        RunClaim::Gone => return Started::Gone,
        RunClaim::Refused(why) => return Started::Failed(why),
    };
    let launched = match launch(claim) {
        Ok(l) => l,
        Err(why) => {
            free(writer, run.turn, &why);
            return Started::Cancelled(why);
        }
    };
    let (Launch { cmd, stdin, err_file, bind }, watch) = launched;
    match spawn_with(cmd, stdin.as_ref()) {
        Ok(child) => {
            let keep = bind.map(|bind| bind(child.id()));
            let (writer, turn, ended, on_fail) = (writer.clone(), run.turn, run.ended, run.on_fail.clone());
            std::thread::spawn(move || {
                let failed = match watch {
                    None => over_with(&writer, child, claim, turn, &Pace::LIVE, err_file.as_deref(), ended, timeout),
                    Some(Watch { every, ended: gone, after }) => {
                        let pace = &Pace::LIVE;
                        let failed = over_watching(
                            &writer,
                            child,
                            claim,
                            turn,
                            pace,
                            err_file.as_deref(),
                            ended,
                            Some((every, &*gone)),
                            timeout,
                        );
                        after();
                        failed
                    }
                };
                if let (Some(why), Some(on_fail)) = (failed, on_fail) {
                    on_fail(&why);
                }
                drop(keep);
            });
            Started::Ran
        }
        Err(error) => {
            let why = format!("couldn't start {}: {error}", run.what);
            free(writer, run.turn, &why);
            Started::Cancelled(why)
        }
    }
}

/// Gives a claimed turn back for good (cancelled): once now, then on a thread of its own until the core answers, so the
/// puller is never held and the claim never outlives a core that was briefly down.
pub(crate) fn free(writer: &Arc<CoreWriter>, turn: i64, why: &str) {
    if matches!(writer.cancel_told(turn, why), Told::Down(_)) {
        let (writer, why) = (writer.clone(), why.to_owned());
        std::thread::spawn(move || {
            until_told("cancel", turn, &Pace::LIVE, || writer.cancel_told(turn, &why));
        });
    }
}

/// How long to wait between two asks of a core that does not answer: from `first`, doubling, at most `cap`.
pub(crate) struct Pace {
    pub first: Duration,
    pub cap: Duration,
}

impl Pace {
    pub(crate) const LIVE: Pace = Pace { first: Duration::from_secs(2), cap: Duration::from_secs(60) };
}

/// Asks until the core answers (anything but [`Told::Down`]), pacing the asks by `pace`: never a tight loop, and unbounded
/// while the host lives. Logs the first failure only (a core down for minutes would otherwise fill the log). A refusal ends it:
/// the claim or turn it was about is gone. `what` names the call in the log.
pub(crate) fn until_told(what: &str, turn: i64, pace: &Pace, mut ask: impl FnMut() -> Told) -> Told {
    let mut wait = pace.first;
    let mut logged = false;
    loop {
        match ask() {
            Told::Down(why) => {
                if !std::mem::replace(&mut logged, true) {
                    tracing::warn!(
                        why,
                        turn,
                        what,
                        "routines: the core did not answer a detached run's end; asking again"
                    );
                }
                std::thread::sleep(wait);
                wait = (wait * 2).min(pace.cap);
            }
            told => return told,
        }
    }
}

/// Starts `cmd` and hands it the turn on stdin.
#[cfg(test)]
pub(crate) fn spawn_cmd(cmd: Command, spec: &Value) -> std::io::Result<Child> {
    spawn_with(cmd, Some(spec))
}

fn spawn_with(mut cmd: Command, spec: Option<&Value>) -> std::io::Result<Child> {
    let mut child = cmd.spawn()?;
    if let (Some(mut stdin), Some(spec)) = (child.stdin.take(), spec) {
        // A write failing means the child is already gone; its exit code says why.
        let _ = stdin.write_all(spec.to_string().as_bytes());
    }
    Ok(child)
}

/// Puts the child in a group of its own (it leads it, as a run of `start` leads its session), so a host stop or restart does not
/// signal it and a kill by pid reaches the group. Windows has no process groups to signal by pid: its twin is a group of its
/// own with no console, which the launch's job object (windows-owner design) builds on.
pub(crate) fn detach(cmd: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
    }
}

/// Waits for the run and tells the core how it ended, for a run whose stderr is a pipe. Runs on a thread of its own: the run may
/// take hours.
#[cfg(test)]
pub(crate) fn over(writer: &CoreWriter, child: Child, claim: i64, turn: i64, pace: &Pace) {
    over_with(writer, child, claim, turn, pace, None, "the scheduled run", None);
}

/// [`over`] for a run whose stderr may be a file (`err_file`): the reason is the last line of what the run said. `timeout`: see
/// [`over_watching`].
#[allow(clippy::too_many_arguments, reason = "over_watching's own, minus the watch")]
pub(crate) fn over_with(
    writer: &CoreWriter,
    child: Child,
    claim: i64,
    turn: i64,
    pace: &Pace,
    err_file: Option<&Path>,
    ended: &str,
    timeout: Option<Duration>,
) -> Option<String> {
    over_watching(writer, child, claim, turn, pace, err_file, ended, None, timeout)
}

/// [`over_with`] for a run whose claim the core may end under it: with `watch` (how often to look, and the question) the child is
/// stopped when the claim is gone, by this waiter, the one that holds it. With `timeout` the child is stopped the same way once it
/// has run that long, and the end is reported as a timeout, never before the group is gone.
#[allow(clippy::too_many_arguments, reason = "over_with's own, plus the watch")]
pub(crate) fn over_watching(
    writer: &CoreWriter,
    mut child: Child,
    claim: i64,
    turn: i64,
    pace: &Pace,
    err_file: Option<&Path>,
    ended: &str,
    watch: Option<(Duration, &(dyn Fn() -> bool + Send))>,
    timeout: Option<Duration>,
) -> Option<String> {
    let pid = child.id();
    let deadline = timeout.map(|t| Instant::now() + t);
    // Until the run is the engine, stderr is its refusal; the engine's own output goes to its log, so this is EOF by then. A run
    // with a limit or a watched claim is read on a thread of its own: a child that holds stderr open must not hold the deadline
    // or the claim check.
    let mut said = String::new();
    let mut reading = None;
    if let Some(mut err) = child.stderr.take() {
        if deadline.is_some() || watch.is_some() {
            reading = Some(std::thread::spawn(move || {
                let mut said = String::new();
                let _ = err.read_to_string(&mut said);
                said
            }));
        } else {
            let _ = err.read_to_string(&mut said);
        }
    }
    let (status, timed_out) = if watch.is_none() && deadline.is_none() {
        (child.wait(), false)
    } else {
        wait_watching(&mut child, watch, deadline)
    };
    if let Some(reading) = reading {
        said = reading.join().unwrap_or_default();
    }
    if said.is_empty()
        && let Some(file) = err_file
    {
        said = std::fs::read_to_string(file).unwrap_or_default();
    }
    let clean = !timed_out && status.as_ref().is_ok_and(std::process::ExitStatus::success);
    let why = if timed_out {
        format!("timed out after {} s", timeout.map_or(0, |t| t.as_secs()))
    } else {
        said.lines().rev().find(|l| !l.is_empty()).map_or_else(
            || format!("{ended} ended with {}", status.map_or_else(|e| e.to_string(), |s| s.to_string())),
            str::to_owned,
        )
    };
    // A run that never attached has its turn cancelled first (a no-op for one that did); both are asked until the core answers.
    if !clean {
        until_told("cancel", turn, pace, || writer.cancel_told(turn, &why));
    }
    until_told("report", turn, pace, || writer.run_over(claim, pid, clean, &why));
    (!clean).then_some(why)
}

/// Waits for the child, asking `gone` every `every` when there is a watch, and until `deadline` when there is one: when the core
/// ended the run's claim or the deadline is past, the child's group is stopped ([`stop_group`], once) and its end is read as any
/// other. The flag says the deadline did it.
fn wait_watching(
    child: &mut Child,
    watch: Option<(Duration, &(dyn Fn() -> bool + Send))>,
    deadline: Option<Instant>,
) -> (std::io::Result<std::process::ExitStatus>, bool) {
    let every = watch.map_or(Duration::MAX, |(every, _)| every);
    let step = every.min(Duration::from_millis(100));
    let mut since = Duration::ZERO;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return (Ok(status), false),
            Ok(None) => {}
            Err(e) => return (Err(e), false),
        }
        if deadline.is_some_and(|d| Instant::now() >= d) {
            return (stop_group(child, GRACE), true);
        }
        if let Some((_, gone)) = watch
            && since >= every
        {
            since = Duration::ZERO;
            if gone() {
                return (stop_group(child, GRACE), false);
            }
        }
        std::thread::sleep(step);
        since = since.saturating_add(step);
    }
}

/// How long a group has to end on a TERM before it is `KILL`ed.
const GRACE: Duration = if cfg!(test) { Duration::from_millis(400) } else { Duration::from_secs(5) };

/// How long [`stop_group`] waits for a group that will not go before it says so in the log (it goes on waiting).
const SLOW: Duration = Duration::from_secs(60);

/// The one way a run's group is ended, for a timeout and for a claim the core ended alike: TERM to the group, a `grace` for it to
/// end, KILL, the leader reaped, then a wait with no limit until no process of the group is left (`killpg(pgid, 0)` says ESRCH).
/// It returns only then, so nothing is reported while a grandchild still runs: the core keeps the claim while the group lives
/// (`orphan_group`) and a report ahead of it would end the turn under a live process. Windows has no group to signal by pid: the
/// child alone is killed (the launch's job object, windows-owner, takes the tree).
pub(crate) fn stop_group(child: &mut Child, grace: Duration) -> std::io::Result<std::process::ExitStatus> {
    #[cfg(unix)]
    {
        let Ok(group) = i32::try_from(child.id()) else { return child.kill().and_then(|()| child.wait()) };
        // SAFETY: killpg with signal 0 only asks; the group is the one `detach` made for this child.
        let alive = || unsafe { libc::killpg(group, 0) } == 0;
        // SAFETY: killpg only sends a signal; the group is the one `detach` made for this child.
        unsafe { libc::killpg(group, libc::SIGTERM) };
        let step = Duration::from_millis(20);
        let mut status = None;
        let mut waited = Duration::ZERO;
        while waited < grace {
            if status.is_none() {
                status = child.try_wait()?;
            }
            if let Some(status) = status
                && !alive()
            {
                return Ok(status);
            }
            std::thread::sleep(step);
            waited += step;
        }
        // SAFETY: as above.
        unsafe { libc::killpg(group, libc::SIGKILL) };
        let status = match status {
            Some(status) => status,
            None => child.wait()?,
        };
        let mut waited = Duration::ZERO;
        let mut said = false;
        while alive() {
            // The KILL goes again each round: a straggler may have forked while the first was being delivered.
            // SAFETY: as above.
            unsafe { libc::killpg(group, libc::SIGKILL) };
            if waited >= SLOW && !std::mem::replace(&mut said, true) {
                tracing::warn!(
                    group,
                    "routines: a stopped run's group is still there after 60 s; waiting for it to be gone"
                );
            }
            std::thread::sleep(step);
            waited += step;
        }
        Ok(status)
    }
    #[cfg(not(unix))]
    {
        let _ = grace;
        child.kill()?;
        child.wait()
    }
}

// Unix-only: the fixture is a scripted core on a Unix socket and the runs are `sh` groups.
#[cfg(test)]
#[cfg(unix)]
#[path = "run_door_tests.rs"]
mod tests;
