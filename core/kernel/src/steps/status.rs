//! What a step leaves behind, under `<state>/steps/`:
//!
//! - `<agent>.lock`: the agent's flock. The step's process group inherits it, so it is held while any step code runs;
//! - `<agent>/run.json`: the process group of the step that runs now, written before the program may start;
//! - `<agent>/<service>.json`: the last result of a step, redacted (no secret value in the tail, argv or file).
//!
//! The host's timer and the broker read the results through `kith kernel steps status`, never the folder.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

/// How much of what a step printed a result keeps.
pub const TAIL: usize = 2048;

/// `<state>/steps`.
pub fn dir(state: &Path) -> PathBuf {
    state.join("steps")
}

/// `<state>/steps/<agent>`: its results, its run record and its `tmp`.
pub fn agent_dir(state: &Path, agent: &str) -> PathBuf {
    dir(state).join(agent)
}

pub fn lock_file(state: &Path, agent: &str) -> PathBuf {
    dir(state).join(format!("{agent}.lock"))
}

fn result_file(state: &Path, agent: &str, service: &str) -> PathBuf {
    agent_dir(state, agent).join(format!("{service}.json"))
}

fn run_file(state: &Path, agent: &str) -> PathBuf {
    agent_dir(state, agent).join("run.json")
}

/// Seconds since the epoch.
pub fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// How a step ended (or why it did not start).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    Failed,
    Timeout,
    NotGranted,
    Gone,
    /// Not run, and not recorded: another pass holds the agent's lock, or the step started too recently.
    Busy,
    Recent,
}

impl Outcome {
    pub fn word(self) -> &'static str {
        match self {
            Outcome::Ok => "ok",
            Outcome::Failed => "failed",
            Outcome::Timeout => "timeout",
            Outcome::NotGranted => "not-granted",
            Outcome::Gone => "gone",
            Outcome::Busy => "busy",
            Outcome::Recent => "recent",
        }
    }

    /// Whether the row replaces the step's last result: a pass that did nothing leaves it as it was.
    pub fn recorded(self) -> bool {
        !matches!(self, Outcome::Busy | Outcome::Recent)
    }
}

/// One step's result.
#[derive(Debug, Clone)]
pub struct Row {
    pub agent: String,
    pub service: String,
    pub outcome: Outcome,
    pub started: f64,
    pub ended: f64,
    pub version: String,
    pub exit: Option<i32>,
    /// The last [`TAIL`] bytes of what it printed, redacted; or why it did not start.
    pub tail: String,
}

impl Row {
    /// A row for a step that did not start.
    pub fn refused(agent: &str, service: &str, outcome: Outcome, version: &str, why: &str) -> Row {
        let t = now();
        Row {
            agent: agent.to_owned(),
            service: service.to_owned(),
            outcome,
            started: t,
            ended: t,
            version: version.to_owned(),
            exit: None,
            tail: why.to_owned(),
        }
    }

    pub fn json(&self) -> Value {
        json!({
            "agent": self.agent,
            "service": self.service,
            "outcome": self.outcome.word(),
            "started": self.started,
            "ended": self.ended,
            "version": self.version,
            "exit": self.exit,
            "tail": self.tail,
        })
    }
}

/// The last [`TAIL`] bytes of `text`, cut at a character.
pub fn tail_of(text: &str) -> String {
    if text.len() <= TAIL {
        return text.to_owned();
    }
    let mut at = text.len() - TAIL;
    while !text.is_char_boundary(at) {
        at += 1;
    }
    text[at..].to_owned()
}

/// `text` with every one of `secrets` replaced. Longest first, so a value that holds another is covered whole.
pub fn redact(text: &str, secrets: &[String]) -> String {
    let mut all: Vec<&String> = secrets.iter().filter(|s| !s.is_empty()).collect();
    all.sort_by_key(|s| std::cmp::Reverse(s.len()));
    let mut out = text.to_owned();
    for s in all {
        out = out.replace(s.as_str(), "[redacted]");
    }
    out
}

/// A file written whole or not at all: a temp file beside it, renamed over.
pub fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_file_name(format!(
        ".{}.{}",
        path.file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_default(),
        std::process::id()
    ));
    fs::write(&tmp, format!("{text}\n"))?;
    fs::rename(&tmp, path)
}

/// Records a result (the outcomes that are only "nothing done" are not).
pub fn write_row(state: &Path, row: &Row) -> std::io::Result<()> {
    if !row.outcome.recorded() {
        return Ok(());
    }
    write_atomic(
        &result_file(state, &row.agent, &row.service),
        &row.json().to_string(),
    )
}

/// When the step last started, from its last result.
pub fn last_started(state: &Path, agent: &str, service: &str) -> Option<f64> {
    read_json(&result_file(state, agent, service))?
        .get("started")?
        .as_f64()
}

/// The step's last recorded result as written (redacted when it was written), for the broker's answer to a step that is busy.
pub fn last_row(state: &Path, agent: &str, service: &str) -> Option<Value> {
    read_json(&result_file(state, agent, service))
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

/// The step that runs now, as the verb wrote it before the program could start.
#[derive(Debug, Clone, PartialEq)]
pub struct Running {
    pub agent: String,
    pub service: String,
    pub pgid: i64,
    /// The leader's start stamp (`procstart`): tells it from a stranger that got the pid after a reboot.
    pub stamp: String,
    pub started: f64,
    pub deadline: f64,
    pub version: String,
}

impl Running {
    /// Still running at `at`, past twice its time limit (`deadline - started`): the kill that ends a step at its deadline
    /// did not, and the step's lock is held until someone ends the group. `kith doctor` says so.
    pub fn overdue(&self, at: f64) -> bool {
        at > self.started + 2.0 * (self.deadline - self.started)
    }

    fn json(&self) -> Value {
        json!({
            "agent": self.agent,
            "service": self.service,
            "pgid": self.pgid,
            "stamp": self.stamp,
            "started": self.started,
            "deadline": self.deadline,
            "version": self.version,
        })
    }
}

pub fn write_running(state: &Path, r: &Running) -> std::io::Result<()> {
    write_atomic(&run_file(state, &r.agent), &r.json().to_string())
}

pub fn read_running(state: &Path, agent: &str) -> Option<Running> {
    let v = read_json(&run_file(state, agent))?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    let f = |k: &str| v.get(k).and_then(Value::as_f64);
    Some(Running {
        agent: s("agent")?,
        service: s("service")?,
        pgid: v.get("pgid")?.as_i64()?,
        stamp: s("stamp")?,
        started: f("started")?,
        deadline: f("deadline")?,
        version: s("version").unwrap_or_default(),
    })
}

pub fn clear_running(state: &Path, agent: &str) {
    let _ = fs::remove_file(run_file(state, agent));
}

/// Every agent with something under `<state>/steps`, sorted.
fn agents(state: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir(state))
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().is_dir())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// `kith kernel steps status`: `{"steps": [rows], "running": [what runs now]}`. `agent` narrows it. A run record counts as
/// running only while `alive` says its group is; `overdue` marks one past twice its time limit.
pub fn report(state: &Path, agent: Option<&str>, alive: &dyn Fn(&Running) -> bool) -> Value {
    let mut rows = Vec::new();
    let mut running = Vec::new();
    for a in agents(state)
        .iter()
        .filter(|a| agent.is_none_or(|w| w == a.as_str()))
    {
        let mut files: Vec<PathBuf> = fs::read_dir(agent_dir(state, a))
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.path())
                    .filter(|p| p.extension().is_some_and(|x| x == "json"))
                    .filter(|p| p.file_name().is_some_and(|n| n != "run.json"))
                    .collect()
            })
            .unwrap_or_default();
        files.sort();
        rows.extend(files.iter().filter_map(|p| read_json(p)));
        if let Some(r) = read_running(state, a).filter(|r| alive(r)) {
            let mut row = r.json();
            row["overdue"] = r.overdue(now()).into();
            running.push(row);
        }
    }
    json!({"steps": rows, "running": running})
}
