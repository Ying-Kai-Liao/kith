//! The end of a detached run's group (`run_door.rs`): a timeout and a claim the core ended both stop the whole group, grandchildren
//! included, and the end is reported only once the group is gone.

#![allow(clippy::unwrap_used)]

use super::{Pace, detach, over_watching, over_with};
use crate::core_front::Answer;
use crate::terminal::core_claims::tests::{Fake, register};
use crate::terminal::core_writer::CoreWriter;
use kith_kernel::paths::Paths;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const FAST: Pace = Pace { first: Duration::from_millis(1), cap: Duration::from_millis(4) };

/// What the core was told, and whether the grandchild of the run was still there when the report came.
#[derive(Default)]
struct Seen {
    calls: Vec<String>,
    /// For each `hostclaim.report`: the `kind` it carried, whether the grandchild lived, and the reason.
    reports: Vec<(String, bool, String)>,
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the process exists.
    unsafe { libc::kill(pid, 0) == 0 }
}

/// A core that answers everything and notes each report with whether the pid in `pidfile` still lived at that moment.
fn core(pidfile: PathBuf) -> (CoreWriter, Arc<Mutex<Seen>>) {
    let dir = std::env::temp_dir().join(format!("kith-door-{}", uuid::Uuid::new_v4()));
    let state = dir.join("state");
    let folders = Paths {
        home: dir.clone(),
        state: state.clone(),
        agents: dir.join("agents"),
        home_real: dir.clone(),
        state_real: state.clone(),
        agents_real: dir.join("agents"),
        machine: dir.join("machine"),
        secrets: dir.join("secrets"),
        logs: dir.join("logs"),
        cache: dir.join("cache"),
        store: dir.join("store"),
    };
    let seen = Arc::new(Mutex::new(Seen::default()));
    let log = seen.clone();
    let fake: Fake = Arc::new(move |method: &str, p: &Value| {
        let mut seen = log.lock().unwrap();
        seen.calls.push(method.to_owned());
        if method == "hostclaim.report" {
            let grand = std::fs::read_to_string(&pidfile).ok().and_then(|s| s.trim().parse::<i32>().ok());
            let body: Value = serde_json::from_str(p["body"].as_str().unwrap_or("{}")).unwrap_or_default();
            seen.reports.push((
                p["kind"].as_str().unwrap_or_default().to_owned(),
                grand.is_some_and(alive),
                body["why"].as_str().unwrap_or_default().to_owned(),
            ));
        }
        Answer::Done(json!({}))
    });
    register(&state, fake);
    (CoreWriter::with_instance(folders, "test".to_owned()), seen)
}

/// A run in a group of its own that starts a grandchild (its pid in `pidfile`, same group) and waits for it. `stubborn`: the
/// whole group ignores TERM, so only the KILL ends it. stderr is a pipe the grandchild holds too.
#[allow(clippy::zombie_processes, reason = "the caller hands the child to the waiter under test")]
fn run_with_grandchild(pidfile: &Path, stubborn: bool) -> Child {
    let trap = if stubborn { "trap '' TERM; " } else { "" };
    let script = format!("{trap}sleep 300 & echo $! > {}; wait", pidfile.display());
    let mut cmd = Command::new("sh");
    cmd.args(["-c", &script]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    detach(&mut cmd);
    let child = cmd.spawn().unwrap();
    // The grandchild is there once its pid is written.
    for _ in 0..300 {
        if std::fs::read_to_string(pidfile).is_ok_and(|s| !s.trim().is_empty()) {
            return child;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the run never started its grandchild");
}

fn pidfile() -> PathBuf {
    std::env::temp_dir().join(format!("kith-door-pid-{}", uuid::Uuid::new_v4()))
}

fn grandchild(pidfile: &Path) -> i32 {
    std::fs::read_to_string(pidfile).unwrap().trim().parse().unwrap()
}

fn exits_clean() -> Child {
    Command::new("sh").args(["-c", "exit 0"]).stderr(Stdio::piped()).spawn().unwrap()
}

#[test]
fn a_timeout_kills_the_group_and_reports_only_after_the_grandchild_is_gone() {
    let pids = pidfile();
    let (writer, seen) = core(pids.clone());
    let child = run_with_grandchild(&pids, false);
    let grand = grandchild(&pids);
    assert!(alive(grand));
    let failed = over_with(&writer, child, 9, 7, &FAST, None, "the scheduled run", Some(Duration::from_millis(200)));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.calls, ["hostclaim.cancel", "hostclaim.report"], "the turn is cancelled, then the claim reported");
    assert_eq!(seen.reports.len(), 1, "reported once");
    let (kind, grand_alive, why) = &seen.reports[0];
    assert_eq!(kind, "exit", "a timeout is not a clean end");
    assert!(!grand_alive, "the grandchild was gone before the report");
    assert!(why.starts_with("timed out after "), "{why}");
    assert_eq!(failed.as_deref(), Some(why.as_str()));
    assert!(!alive(grand));
}

#[test]
fn a_group_that_ignores_term_is_killed_and_still_reported_after_it_is_gone() {
    let pids = pidfile();
    let (writer, seen) = core(pids.clone());
    let child = run_with_grandchild(&pids, true);
    let grand = grandchild(&pids);
    over_with(&writer, child, 9, 7, &FAST, None, "the scheduled run", Some(Duration::from_millis(100)));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.reports.len(), 1);
    assert!(!seen.reports[0].1, "the KILL took the grandchild before the report");
    assert!(!alive(grand));
}

#[test]
fn a_claim_the_core_ended_kills_the_group_too_not_only_the_leader() {
    let pids = pidfile();
    let (writer, seen) = core(pids.clone());
    let child = run_with_grandchild(&pids, true);
    let grand = grandchild(&pids);
    let gone = || true;
    let failed =
        over_watching(&writer, child, 9, 7, &FAST, None, "the ask", Some((Duration::from_millis(10), &gone)), None);
    let seen = seen.lock().unwrap();
    assert_eq!(seen.reports.len(), 1);
    assert!(!seen.reports[0].1, "the grandchild was gone before the report");
    assert!(!alive(grand));
    assert!(failed.is_some_and(|why| !why.starts_with("timed out")), "a stop is not a timeout");
}

#[test]
fn a_run_with_no_timeout_is_left_alone_and_one_that_ends_inside_its_limit_is_reported_clean() {
    let (writer, seen) = core(pidfile());
    assert_eq!(
        over_with(&writer, exits_clean(), 9, 7, &FAST, None, "the scheduled run", Some(Duration::from_secs(60))),
        None
    );
    assert_eq!(over_with(&writer, exits_clean(), 9, 7, &FAST, None, "the scheduled run", None), None);
    let seen = seen.lock().unwrap();
    assert_eq!(seen.calls, ["hostclaim.report", "hostclaim.report"], "clean: reported done, nothing cancelled");
    assert!(seen.reports.iter().all(|r| r.0 == "done"));
}

#[test]
fn the_timeout_is_the_turns_settings_and_nothing_else() {
    use crate::detached::core_cron::settings_timeout;
    assert_eq!(settings_timeout(&json!({"settings": {"timeout": 90}})), Some(Duration::from_secs(90)));
    assert_eq!(settings_timeout(&json!({"settings": {"model": "m"}})), None, "queued before the field: unlimited");
    assert_eq!(settings_timeout(&json!({"settings": null})), None);
    assert_eq!(settings_timeout(&json!({"settings": {"timeout": 0}})), None);
}
