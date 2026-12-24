//! A person's own jobs: what `schedule.put`, `.drop`, `.setPaused` and `.jobs` do when the caller says who is asking
//! (`caller: {person}`), and what the fire and the claim check before such a job runs (design 2026-12-23-guest-routines).
//!
//! Such a job carries `person` (their first id, which a rename keeps) and `share` (the number of the share it was asked
//! under), both read by the core, never taken from the caller. Its id in the file is `p<share>.<name>`: a number is never
//! used twice, so two people, the owner, and the same person shared again can all pick the same name without meeting.
//! The person only ever says and is told `<name>`. It is always a `trigger` object with this Mac's `mac`, which
//! `kith-sched` skips; a core older than the share numbers refuses to open a core.db that has them.

use std::path::Path;

use kith_kernel::paths::Paths;
use rusqlite::{Connection, OptionalExtension as _, Transaction, params};
use serde_json::{Map, Value, json};

use super::{index, not_on_this_mac, slot_of_ms, trigger_of};
use crate::authority::{self, routines};
use crate::db::Core;
use crate::error::{Error, Result};

/// The most characters of the name a person gives a job.
const MAX_NAME: usize = 40;
/// A person's job takes none of these from the caller.
const NOT_THEIRS: [&str; 4] = ["person", "model", "effort", "harness"];

fn bad(what: impl std::fmt::Display) -> Error {
    Error::BadParams(format!("kith-core: schedule: {what}"))
}

fn refused(what: &str) -> Error {
    Error::Refused(format!("kith-core: schedule: {what}"))
}

/// The one answer for every job that is not the caller's to touch, and for one that does not exist. It names only what
/// they said.
pub(super) fn no_job(name: &str) -> Error {
    bad(format!("no job '{name}'"))
}

/// The person a call is for: none without `caller`, the owner's call. Anything else in `caller` is refused, never read as
/// the owner's.
pub(super) fn caller_of(params: &Value) -> Result<Option<String>> {
    let Some(caller) = params.get("caller") else {
        return Ok(None);
    };
    caller
        .as_object()
        .filter(|o| o.len() == 1)
        .and_then(|o| o.get("person"))
        .and_then(Value::as_str)
        .filter(|p| !p.is_empty())
        .map(|p| Some(p.to_owned()))
        .ok_or_else(|| bad("caller is {\"person\": \"<id>\"}"))
}

/// The caller's share of the agent, as the tables have it now.
pub(super) struct Pair {
    first: String,
    share: i64,
    pub on: bool,
}

pub(super) fn pair(conn: &Connection, agent: &str, person: &str) -> Result<Option<Pair>> {
    let auth = authority::tables_within(conn)?;
    Ok(
        routines::share_now(&auth, agent, person).map(|(share, on)| Pair {
            first: routines::first_id(&auth, person),
            share,
            on,
        }),
    )
}

impl Pair {
    fn prefix(&self) -> String {
        format!("p{}.", self.share)
    }

    /// The id in the file of the job this person calls `name`.
    pub(super) fn stored(&self, name: &str) -> String {
        format!("{}{name}", self.prefix())
    }

    /// The name of `job`, when it is this person's job of this share on this Mac.
    fn name_of<'a>(&self, job: &'a Value, machine: &Path) -> Result<Option<&'a str>> {
        let name = job
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| id.strip_prefix(&self.prefix()));
        let theirs = job.get("share").and_then(Value::as_i64) == Some(self.share)
            && job.get("person").and_then(Value::as_str) == Some(&self.first)
            && job.get("routine").is_none()
            && !not_on_this_mac(job, machine)?;
        Ok(name.filter(|_| theirs))
    }

    /// Where the person's job `name` is in the list.
    pub(super) fn find(&self, jobs: &[Value], machine: &Path, name: &str) -> Result<usize> {
        for (at, job) in jobs.iter().enumerate() {
            if self.name_of(job, machine)? == Some(name) {
                return Ok(at);
            }
        }
        Err(no_job(name))
    }

    /// Makes `job` (as the owner's put would write it) this person's, or refuses: the id in the file is taken by a job that
    /// is not theirs.
    pub(super) fn own(&self, job: &mut Value, jobs: &[Value], machine: &Path) -> Result<()> {
        let name = job["id"].as_str().unwrap_or_default().to_owned();
        let stored = self.stored(&name);
        for old in jobs.iter().filter(|j| j["id"] == stored.as_str()) {
            if self.name_of(old, machine)?.is_none() {
                return Err(refused(&format!(
                    "can't save a job with the id '{name}'; choose another"
                )));
            }
        }
        job["id"] = json!(stored);
        job["person"] = json!(self.first);
        job["share"] = json!(self.share);
        Ok(())
    }
}

/// What a person's put may not say, checked before anything is read.
pub(super) fn check_put(params: &Value) -> Result<()> {
    if let Some(k) = NOT_THEIRS
        .iter()
        .find(|k| params.get(**k).is_some_and(|v| !v.is_null()))
    {
        return Err(refused(&format!("{k} can't be chosen for a person's job")));
    }
    if let Some(id) = params.get("id").filter(|v| !v.is_null()) {
        let fits = id.as_str().is_some_and(|i| {
            (1..=MAX_NAME).contains(&i.len())
                && i.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        });
        if !fits {
            return Err(bad(format!(
                "id must be 1 to {MAX_NAME} letters, digits, - or _"
            )));
        }
    }
    Ok(())
}

pub(super) const NOT_ON: &str = "routines are not turned on for you on this agent";

/// The one answer for an agent that is not there and for one the person has no share of: it does not say which agents
/// there are.
fn no_agent(agent: &str) -> Error {
    bad(format!("no agent '{agent}'"))
}

/// The person's share of `agent`, or [`no_agent`].
pub(super) fn shared(conn: &Connection, agent: &str, person: &str) -> Result<Pair> {
    pair(conn, agent, person)?.ok_or_else(|| no_agent(agent))
}

/// Refuses before anything else of the call is looked at, so no other answer tells an unshared agent from a missing one.
pub(super) fn reachable(conn: &Connection, paths: &Paths, agent: &str, person: &str) -> Result<()> {
    let idx = index(paths, Some(agent));
    if !idx.mounted || idx.agents.is_empty() {
        return Err(no_agent(agent));
    }
    shared(conn, agent, person).map(drop)
}

/// How the job's newest slot went, as its person reads it: `{at, state}`, or null before the first.
fn last(conn: &Connection, agent: &str, job: &str) -> Result<Value> {
    let row: Option<(String, i64, Option<String>, Option<i64>)> = conn
        .query_row(
            "SELECT f.outcome, f.at, t.state, t.finished_at FROM sched_fires f
               LEFT JOIN turns t ON t.id = CAST(f.turn_id AS INTEGER)
             WHERE f.agent = ?1 AND f.job = ?2 ORDER BY f.at DESC, f.slot DESC LIMIT 1",
            params![agent, job],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    Ok(row.map_or(Value::Null, |(outcome, at, turn, finished)| {
        let state = if outcome == "fired" {
            match turn.as_deref() {
                Some("claimed" | "running") => "running",
                Some("queued" | "parked") => "queued",
                Some("failed") => "failed",
                Some("cancelled") => "cancelled",
                _ => "done",
            }
        } else if outcome == "skipped:share_off" || outcome.starts_with("skipped:missed") {
            "missed"
        } else {
            "skipped"
        };
        json!({"at": finished.unwrap_or(at), "state": state})
    }))
}

/// One job as its person sees it: their name for it, and nothing of the Mac's or the owner's.
pub(super) fn row(
    conn: &Connection,
    agent: &str,
    pair: &Pair,
    job: &Value,
    machine: &Path,
    now: i64,
) -> Result<Option<Value>> {
    let Some(name) = pair.name_of(job, machine)? else {
        return Ok(None);
    };
    let paused = super::sync::is_paused(job);
    let mut out = Map::new();
    out.insert("agent".into(), json!(agent));
    out.insert("id".into(), json!(name));
    for k in ["task", "name", "trigger", "timeout"] {
        if let Some(v) = job.get(k).filter(|v| !v.is_null()) {
            out.insert(k.into(), v.clone());
        }
    }
    out.insert("paused".into(), json!(paused));
    out.insert("stopped".into(), json!(!pair.on));
    let next = trigger_of(job)
        .ok()
        .filter(|_| pair.on && !paused)
        .and_then(|t| t.next_after(now));
    out.insert("next".into(), json!(next));
    let stored = pair.stored(name);
    out.insert("last".into(), last(conn, agent, &stored)?);
    Ok(Some(Value::Object(out)))
}

/// `schedule.jobs` for a person: their own jobs of their current share on one agent.
pub(super) fn list(
    core: &Core,
    paths: &Paths,
    params: &Value,
    person: &str,
    now: i64,
) -> Result<Value> {
    let agent = params
        .get("agent")
        .and_then(Value::as_str)
        .filter(|a| !a.is_empty())
        .ok_or_else(|| bad("agent is required"))?;
    reachable(core.conn(), paths, agent, person)?;
    let pair = shared(core.conn(), agent, person)?;
    let mut jobs = Vec::new();
    for a in index(paths, Some(agent)).agents {
        if a.problem.is_some() {
            return Err(refused("the jobs can't be read right now"));
        }
        for job in &a.jobs {
            jobs.extend(row(core.conn(), agent, &pair, job, &paths.machine, now)?);
        }
    }
    Ok(json!({"jobs": jobs}))
}

/// `schedule.shareCurrent`: whether `share` is still the person's share of the agent, switch on or off. The host asks
/// before it delivers what a run of that share made.
pub(super) fn share_current(core: &Core, params: &Value) -> Result<Value> {
    let text = |k: &str| {
        params
            .get(k)
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| bad(format!("{k} is required")))
    };
    let share = params
        .get("share")
        .and_then(Value::as_i64)
        .ok_or_else(|| bad("share is required"))?;
    let auth = authority::tables_within(core.conn())?;
    let now = routines::share_now(&auth, text("agent")?, text("person")?);
    Ok(json!({"current": now.is_some_and(|(n, _)| n == share)}))
}

/// What a job's definition means for who runs it.
pub(crate) enum Gate {
    /// No `share`: the owner's job (or one the owner made for a person), judged as before.
    Owners,
    /// A person's job that is allowed now; the id they have now.
    Run(String),
    /// A person's job that may not run. Never anyone else's run instead.
    Off,
}

pub(crate) fn gate(auth: &Value, agent: &str, def: &Value) -> Gate {
    let Some(share) = def.get("share") else {
        return Gate::Owners;
    };
    match (share.as_i64(), def.get("person").and_then(Value::as_str)) {
        (Some(share), Some(person)) if routines::routines_ok(auth, agent, person, share) => {
            Gate::Run(kith_kernel::secrets::canonical(auth, person))
        }
        _ => Gate::Off,
    }
}

/// Whether a person's job may not run now, for the owner's listing.
pub(crate) fn share_stopped(auth: &Value, agent: &str, def: &Value) -> bool {
    matches!(gate(auth, agent, def), Gate::Off)
}

/// The one-time jobs of `share` whose time has passed get their slot decided as not run.
pub(crate) fn miss_passed_in(
    tx: &Transaction<'_>,
    agent: &str,
    share: i64,
    now: i64,
) -> Result<()> {
    let defs: Vec<(String, String)> = {
        let mut st = tx.prepare("SELECT job, def FROM sched_jobs WHERE agent = ?1")?;
        st.query_map([agent], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<std::result::Result<_, _>>()?
    };
    for (job, def) in defs {
        let def: Value = serde_json::from_str(&def).unwrap_or(Value::Null);
        if def.get("share").and_then(Value::as_i64) != Some(share) {
            continue;
        }
        if let Ok(kith_kernel::schedule::Trigger::Once { at }) = trigger_of(&def)
            && at <= now
            && let Some(slot) = slot_of_ms(at)
        {
            tx.execute(
                "INSERT OR IGNORE INTO sched_fires (agent, job, slot, outcome, turn_id, at)
                 VALUES (?1, ?2, ?3, 'skipped:share_off', NULL, ?4)",
                params![agent, job, slot, now],
            )?;
        }
    }
    Ok(())
}
