//! The disk half of an agent's rename (design 2026-12-01-agent-rename, package P2). `agents.rename` commits the re-keyed rows
//! and a record `{seq, old, new, at, state: moving, steps}`; this does what lives outside core.db, on the core's folder
//! thread, and then marks the record `done` (which is what the host follows).
//!
//! The steps run in this order, each idempotent, each written into the record's `steps` once it is done:
//! `folder` (skipped for a folder moved by hand), `ledger`, `transcripts`, `cost`, `sched`, `pins`, `agents-json`.
//! A step that fails stops the run with the record still `moving` and the error in the notes (the daemon's log); the next
//! start (the repair) or a repeat of the same `kith rename` runs it again from there. The record is the truth about what is
//! done, read when the run starts, so the same record queued twice, or a run after a restart, repeats nothing.

use std::path::PathBuf;
use std::sync::Arc;

use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

use super::agent_move_files as files;
use crate::db::Core;
use crate::error::{Error, Result};

/// The key of the records in `authority_settings` (`agents.rs`).
const KEY: &str = "agent_renames";

/// How the folder thread reaches the core for a short transaction. It is set by the daemon once the core is open (`None` before
/// that: the step then fails and is retried), and takes the lock only for the length of a step's rows.
pub(crate) type Door = Arc<dyn Fn(&mut dyn FnMut(&mut Core)) + Send + Sync>;

/// A rename's disk work: the record's `seq`, and where the folders are (as the caller of the rename saw them).
#[derive(Clone, Debug)]
pub(crate) struct AgentMove {
    pub(crate) folders: kith_kernel::paths::Paths,
    pub(crate) kernel: PathBuf,
    /// Every Claude config dir that may hold transcripts: the main login's and each extra account's.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub(crate) config_dirs: Vec<PathBuf>,
    pub(crate) seq: i64,
    /// How many times a run of this record failed already (the folder thread retries with a growing wait).
    pub(crate) attempt: u32,
}

impl AgentMove {
    pub(crate) fn new(folders: kith_kernel::paths::Paths, kernel: PathBuf, seq: i64) -> Self {
        let config_dirs = config_dirs(&folders);
        AgentMove {
            folders,
            kernel,
            config_dirs,
            seq,
            attempt: 0,
        }
    }
}

/// The main login's config dir (`CLAUDE_CONFIG_DIR` when it is set and is not one of the accounts' own folders, else
/// `~/.claude`) and each folder under `<machine>/accounts/claude`.
fn config_dirs(p: &kith_kernel::paths::Paths) -> Vec<PathBuf> {
    let accounts = p.machine.join("accounts").join("claude");
    let mut out = Vec::new();
    let env = std::env::var("CLAUDE_CONFIG_DIR")
        .ok()
        .filter(|e| !e.is_empty())
        .map(PathBuf::from)
        .filter(|e| e.parent() != Some(accounts.as_path()));
    if let Some(main) = env.or_else(|| kith_kernel::paths::known_home().map(|h| h.join(".claude")))
    {
        out.push(main);
    }
    if let Ok(rd) = std::fs::read_dir(&accounts) {
        let mut found: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        found.sort();
        out.extend(found);
    }
    out
}

/// What a run did: whether the record is `done` now, and notes (a step that failed, a folder left as it was) for the log and
/// the rename's answer.
#[derive(Clone, Debug, Default)]
pub(crate) struct AgentReport {
    pub(crate) done: bool,
    /// Nothing more to try: the record is gone, so a retry would find nothing.
    pub(crate) gone: bool,
    pub(crate) notes: Vec<String>,
}

/// One run's facts, from the record.
pub(super) struct Job<'a> {
    pub(super) door: &'a Door,
    pub(super) mv: &'a AgentMove,
    pub(super) old: String,
    pub(super) new: String,
    pub(super) at: i64,
    pub(super) hand_moved: bool,
}

/// Runs `f` on the core through the door.
pub(super) fn with<T>(door: &Door, f: impl FnOnce(&mut Core) -> Result<T>) -> Result<T> {
    let mut f = Some(f);
    let mut out = None;
    door(&mut |c| {
        if let Some(f) = f.take() {
            out = Some(f(c));
        }
    });
    out.unwrap_or_else(|| {
        Err(Error::Io(
            "kith-core: the core did not answer the mover".into(),
        ))
    })
}

#[cfg(unix)]
fn transcripts_step(j: &Job<'_>) -> std::result::Result<Vec<String>, String> {
    super::agent_move_transcripts::step(j)
}

#[cfg(unix)]
fn registry_step(j: &Job<'_>) -> std::result::Result<Vec<String>, String> {
    super::agent_move_registry::step(j)
}

/// The core holds no engine sessions or terminal registry on Windows yet, so there is nothing to carry.
#[cfg(not(unix))]
#[allow(clippy::unnecessary_wraps, reason = "a step of the table")]
fn transcripts_step(_: &Job<'_>) -> std::result::Result<Vec<String>, String> {
    Ok(vec![
        "note: the transcripts are not carried on this OS (the core holds none here)".to_owned(),
    ])
}

#[cfg(not(unix))]
#[allow(clippy::unnecessary_wraps, reason = "a step of the table")]
fn registry_step(_: &Job<'_>) -> std::result::Result<Vec<String>, String> {
    Ok(Vec::new())
}

fn cost(j: &Job<'_>) -> std::result::Result<Vec<String>, String> {
    kith_kernel::cost::rekey_agent(&j.mv.folders.machine, &j.old, &j.new, j.at).map(|_| Vec::new())
}

#[allow(
    clippy::unnecessary_wraps,
    reason = "a step of the table: they all return a Result"
)]
fn agents_json(j: &Job<'_>) -> std::result::Result<Vec<String>, String> {
    Ok(files::agents_json(j))
}

type StepFn = fn(&Job<'_>) -> std::result::Result<Vec<String>, String>;

/// In order. A later step may rest on an earlier one (the transcripts copy rests on the folder being where the new cwd says).
const STEPS: &[(&str, StepFn)] = &[
    ("folder", files::folder),
    ("ledger", files::ledger),
    ("transcripts", transcripts_step),
    ("registry", registry_step),
    ("cost", cost),
    ("sched", files::sched),
    ("pins", files::pins),
    ("agents-json", agents_json),
];

/// The record with this `seq`, as stored.
fn read_record(core: &Core, seq: i64) -> Result<Option<Value>> {
    let kept: Option<String> = core
        .conn()
        .query_row(
            "SELECT value FROM authority_settings WHERE key = ?1",
            [KEY],
            |r| r.get(0),
        )
        .optional()?;
    let recs: Vec<Value> = kept
        .and_then(|k| serde_json::from_str(&k).ok())
        .unwrap_or_default();
    Ok(recs
        .into_iter()
        .find(|r| r.get("seq").and_then(Value::as_i64) == Some(seq)))
}

/// Changes the record with this `seq` in one core transaction.
fn update_record(core: &mut Core, seq: i64, f: impl FnOnce(&mut Value)) -> Result<()> {
    let tx = core.claim_tx()?;
    let kept: Option<String> = tx
        .query_row(
            "SELECT value FROM authority_settings WHERE key = ?1",
            [KEY],
            |r| r.get(0),
        )
        .optional()?;
    let mut recs: Vec<Value> = kept
        .and_then(|k| serde_json::from_str(&k).ok())
        .unwrap_or_default();
    if let Some(r) = recs
        .iter_mut()
        .find(|r| r.get("seq").and_then(Value::as_i64) == Some(seq))
    {
        f(r);
        tx.execute(
            "INSERT OR REPLACE INTO authority_settings (key, value) VALUES (?1, ?2)",
            params![KEY, Value::Array(recs).to_string()],
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// Every record not `done`, as the moves the repair queues at a start.
pub(crate) fn unfinished(core: &Core, mv: &AgentMove) -> Result<Vec<AgentMove>> {
    let kept: Option<String> = core
        .conn()
        .query_row(
            "SELECT value FROM authority_settings WHERE key = ?1",
            [KEY],
            |r| r.get(0),
        )
        .optional()?;
    let recs: Vec<Value> = kept
        .and_then(|k| serde_json::from_str(&k).ok())
        .unwrap_or_default();
    Ok(recs
        .iter()
        .filter(|r| r.get("state").and_then(Value::as_str) == Some("moving"))
        .filter_map(|r| r.get("seq").and_then(Value::as_i64))
        .map(|seq| AgentMove { seq, ..mv.clone() })
        .collect())
}

/// Does the record's disk work, step by step, and marks it `done` when every step is.
pub(crate) fn run(door: &Door, mv: &AgentMove) -> AgentReport {
    let mut report = AgentReport::default();
    let rec = match with(door, |c| read_record(c, mv.seq)) {
        Ok(Some(r)) => r,
        Ok(None) => {
            report
                .notes
                .push(format!("note: agent rename record {} is gone", mv.seq));
            report.gone = true;
            return report;
        }
        Err(e) => {
            report.notes.push(format!(
                "note: agent rename {}: the core did not answer: {e}",
                mv.seq
            ));
            return report;
        }
    };
    if rec.get("state").and_then(Value::as_str) == Some("done") {
        report.done = true;
        return report;
    }
    let text = |k: &str| {
        rec.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let job = Job {
        door,
        mv,
        old: text("old"),
        new: text("new"),
        at: rec.get("at").and_then(Value::as_i64).unwrap_or(0),
        hand_moved: rec.get("handMoved").and_then(Value::as_bool) == Some(true),
    };
    let mut steps: Vec<String> = rec
        .get("steps")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    // What the record keeps of the notes: the leftovers set aside, so the owner can find them.
    let mut kept: Vec<Value> = rec
        .get("notes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for (name, step) in STEPS {
        if steps.iter().any(|s| s == name) {
            continue;
        }
        match step(&job) {
            Ok(notes) => {
                kept.extend(
                    notes
                        .iter()
                        .filter(|n| n.starts_with("leftover"))
                        .map(|n| json!(n)),
                );
                report.notes.extend(notes);
            }
            Err(e) => {
                report.notes.push(format!(
                    "note: agent rename {} -> {}: step {name} failed: {e}; it runs again at the next start",
                    job.old, job.new
                ));
                return report;
            }
        }
        steps.push((*name).to_owned());
        let (done_steps, notes) = (steps.clone(), kept.clone());
        if let Err(e) = with(door, |c| {
            update_record(c, mv.seq, |r| {
                r["steps"] = json!(done_steps);
                if !notes.is_empty() {
                    r["notes"] = json!(notes);
                }
            })
        }) {
            report.notes.push(format!(
                "note: agent rename {} -> {}: step {name} is done but not written down: {e}",
                job.old, job.new
            ));
            return report;
        }
    }
    match with(door, |c| {
        update_record(c, mv.seq, |r| r["state"] = json!("done"))
    }) {
        Ok(()) => report.done = true,
        Err(e) => report.notes.push(format!(
            "note: agent rename {} -> {}: every step is done but the record could not be marked: {e}",
            job.old, job.new
        )),
    }
    report
}
