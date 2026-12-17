//! The clock of service steps (design 2026-12-07-sandboxed-service-steps, package C). A role declares steps in its
//! capabilities (a fixed program from its pinned snapshot, run outside the box with the secret it needs). The verb that runs
//! them is `kith kernel steps run --all --json`; this module only runs it every ten minutes and watches the rows.
//!
//! - One pass at a time: the pass runs inside the loop, so a long one delays the next tick instead of overlapping it. A pass
//!   is killed at [`KILL_AFTER`].
//! - The pass runs with a cleared environment ([`ENV_KEEP`] only): no run token, person or turn claim, so the verb does not
//!   refuse it as "inside a run".
//! - The first pass runs at start (an interval's first tick is immediate), then every ten minutes.
//! - Three failed or timed-out rows in a row for one (agent, step) raise one Needs-you card; an ok row closes it, and so does a
//!   not-granted or gone row (the step no longer runs; neither counts as a failure). The card is found in the store each pass,
//!   not held in memory, so a host restart neither orphans an open card nor opens a second. A pass whose output can't be read
//!   changes nothing. The card and the log carry the agent, the step, the outcome and the verb's redacted tail only.

use crate::hub::Hub;
use crate::remote::push::{self, AlertKind};
use crate::store::{Entry, EntryKind, Lane};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::process::Command;

const EVERY: Duration = Duration::from_secs(600);
const KILL_AFTER: Duration = Duration::from_secs(15 * 60);
/// Failed rows in a row before the owner is told.
const FAILS: u32 = 3;
/// The variables a pass keeps: where things are, never who is running.
const ENV_KEEP: [&str; 9] =
    ["PATH", "HOME", "USER", "LANG", "TMPDIR", "KITH_HOME", "KITH_MACHINE", "KITH_ROOT", "KITH_BIN"];

/// One row of the verb's `--json`, the fields the host reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub agent: String,
    pub service: String,
    pub outcome: String,
    pub tail: String,
}

/// What a pass gave back.
#[derive(Debug, PartialEq, Eq)]
pub enum Pass {
    Rows(Vec<Row>),
    /// No start, a kill, a refusal or output that is not rows: the pass says nothing.
    Unreadable(String),
}

/// Rows of the verb's output, or None when it is not a list of rows.
pub fn parse(out: &str) -> Option<Vec<Row>> {
    let v: Value = serde_json::from_str(out.trim()).ok()?;
    let rows = v.as_array().or_else(|| v.get("steps").and_then(Value::as_array))?;
    let text = |r: &Value, k: &str| r.get(k).and_then(Value::as_str).map(str::to_owned);
    rows.iter()
        .map(|r| {
            Some(Row {
                agent: text(r, "agent")?,
                service: text(r, "service")?,
                outcome: text(r, "outcome")?,
                tail: text(r, "tail").unwrap_or_default(),
            })
        })
        .collect()
}

/// Where the owner is told: the step's open cards, opening one for a failing step (its id back) and closing one.
pub trait Sink {
    fn pending(&self, agent: &str, service: &str) -> Vec<String>;
    fn open(&self, row: &Row, fails: u32) -> Option<String>;
    fn close(&self, id: &str);
}

#[derive(Default)]
struct Seen {
    fails: u32,
    /// A card was opened since the last ok: the owner's "Got it" closes it without a new one on the next failure. Memory
    /// only: after a restart a step still failing is told again after [`FAILS`] more failed rows.
    told: bool,
}

/// The failures in a row of each (agent, step). The cards themselves are the sink's (the store), read each pass.
#[derive(Default)]
pub struct Tracker {
    seen: HashMap<(String, String), Seen>,
}

impl Tracker {
    /// Folds in one pass. Busy and recent rows did not run the step: they change nothing, as does an outcome this host does
    /// not know. A card that could not be saved is tried again by the next failing row.
    pub fn observe(&mut self, rows: &[Row], sink: &dyn Sink) {
        for row in rows {
            let seen = self.seen.entry((row.agent.clone(), row.service.clone())).or_default();
            match row.outcome.as_str() {
                "ok" | "not-granted" | "gone" => {
                    *seen = Seen::default();
                    for id in sink.pending(&row.agent, &row.service) {
                        sink.close(&id);
                    }
                }
                "failed" | "timeout" => {
                    seen.fails = seen.fails.saturating_add(1);
                    if seen.fails >= FAILS && !seen.told {
                        seen.told =
                            !sink.pending(&row.agent, &row.service).is_empty() || sink.open(row, seen.fails).is_some();
                    }
                }
                _ => {}
            }
        }
    }
}

/// The verb's command: the launch program with the fixed environment.
fn command(program: PathBuf) -> Command {
    let mut cmd = Command::new(program);
    cmd.args(["kernel", "steps", "run", "--all", "--json"]).env_clear();
    for k in ENV_KEEP {
        if let Some(v) = std::env::var_os(k) {
            cmd.env(k, v);
        }
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    cmd
}

/// Runs `cmd` for at most `limit`; its stdout is read as rows. Exit 0 is a pass that ran; anything else says nothing.
pub async fn run_pass(mut cmd: Command, limit: Duration) -> Pass {
    cmd.stdout(Stdio::piped()).kill_on_drop(true);
    let child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return Pass::Unreadable(format!("did not start: {e}")),
    };
    match tokio::time::timeout(limit, child.wait_with_output()).await {
        Err(_) => Pass::Unreadable("killed after the time limit".to_owned()),
        Ok(Err(e)) => Pass::Unreadable(format!("could not be read: {e}")),
        Ok(Ok(out)) if !out.status.success() => Pass::Unreadable(format!("exited {}", out.status)),
        Ok(Ok(out)) => match parse(&String::from_utf8_lossy(&out.stdout)) {
            Some(rows) => Pass::Rows(rows),
            None => Pass::Unreadable("printed no rows".to_owned()),
        },
    }
}

/// Folds in a pass; a pass that said nothing is logged once until one reads again.
pub fn settle(tracker: &mut Tracker, pass: Pass, sink: &dyn Sink, told: &AtomicBool) {
    match pass {
        Pass::Rows(rows) => {
            told.store(false, Ordering::Relaxed);
            tracker.observe(&rows, sink);
        }
        Pass::Unreadable(why) => {
            if !told.swap(true, Ordering::Relaxed) {
                tracing::warn!(why, "steps: a pass said nothing (an older kernel has no steps verb?); nothing changed");
            }
        }
    }
}

/// The owner's Needs-you card for a step that keeps failing.
struct Cards(Arc<Hub>);

pub(crate) fn card(bot: &str, row: &Row, fails: u32) -> Value {
    json!({
        "title": format!("{}: step {} keeps failing", row.agent, row.service),
        "toolKind": "other",
        "command": Value::Null,
        "detail": format!(
            "The step {} of {} failed {fails} times in a row ({}). Last output: {}",
            row.service, row.agent, row.outcome, row.tail),
        "diffs": [],
        "cwd": Value::Null,
        "options": [{"optionId": "ok", "name": "Got it", "kind": "allow_once"}],
        "status": "pending",
        "selected": Value::Null,
        "author": bot,
        "approver": "owner",
        "agent": row.agent,
        "steps": {"agent": row.agent, "service": row.service},
    })
}

impl Sink for Cards {
    fn pending(&self, agent: &str, service: &str) -> Vec<String> {
        self.0.store.pending_step_cards(agent, service).into_iter().map(|e| e.id).collect()
    }

    fn open(&self, row: &Row, fails: u32) -> Option<String> {
        let hub = &self.0;
        let chat = crate::cards::chat_for(hub, "", &row.agent);
        let lane = Lane::main(&chat.id);
        let data = card(&chat.id, row, fails);
        let Some(entry) = hub.add_entry(&lane, EntryKind::Permission, hub.store.max_turn(&lane.chat), &data) else {
            tracing::warn!(agent = %row.agent, step = %row.service, "couldn't save the failing step's card");
            return None;
        };
        let title = data["title"].as_str().unwrap_or_default();
        push::notify(hub, &chat, Some(&chat.id), &format!("{} needs you", row.agent), title, AlertKind::NeedsInput);
        Some(entry.id)
    }

    fn close(&self, id: &str) {
        if let Some(e) = self.0.store.entry(id) {
            respond(&self.0, &e, None);
        }
    }
}

/// The owner's "Got it" on the card (`respondPermission`), or an ok row: either only closes it.
pub fn respond(hub: &Hub, entry: &Entry, option: Option<&str>) -> Value {
    if entry.data["status"] != "pending" {
        return json!({"closed": true});
    }
    let mut data = entry.data.clone();
    data["status"] = "answered".into();
    data["selected"] = option.unwrap_or("ok").into();
    hub.set_entry(&entry.id, &data);
    json!({})
}

/// At start, then every ten minutes.
pub async fn run(hub: Arc<Hub>) {
    let sink = Cards(hub);
    let mut tracker = Tracker::default();
    let told = AtomicBool::new(false);
    let mut tick = tokio::time::interval(EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        let Some(program) = crate::kernel::launch_program() else { continue };
        let pass = run_pass(command(program), KILL_AFTER).await;
        settle(&mut tracker, pass, &sink, &told);
    }
}

#[cfg(test)]
#[path = "steps_tests.rs"]
mod tests;
