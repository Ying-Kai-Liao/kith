//! `schedule.put`, `schedule.drop` and `schedule.setPaused` (the write verbs of `kith schedule` once the schedules are the
//! core's): what `kith-sched add`, `rm`, `pause` and `resume` do to an agent's `jobs.json`, done by the core.
//!
//! The definitions stay in the file (see the module doc). Each verb edits it under the exclusive side of the same
//! `<machine>/sched/<agent>.jobs.lock` `kith-sched` takes, replaces it whole (temp file, synced, renamed) with the list as
//! the edit left it, and then brings the index up to the file in one claim transaction ([`super::fire::settle`]), so a job
//! that was paused or removed has its waiting turns cancelled now, not at the next fire. A file that cannot be read is
//! refused, never overwritten as if it were empty. The fire is untouched: it still re-reads the file's hash before it
//! decides anything.

use std::path::Path;
use std::time::Duration;

use kith_kernel::paths::Paths;
use kith_kernel::schedule::{Trigger, Zone};
use serde_json::{Map, Value, json};

use super::call::{known_agent, row_of};
use super::hook_keys;
use super::jobs_io::{lock_jobs, write_list};
use super::person;
use super::{jobs_file, mac_id, not_on_this_mac};
use crate::db::Core;
use crate::error::{Error, Result};

/// The rows this module answers.
pub(crate) fn serves(method: &str) -> bool {
    matches!(
        method,
        "schedule.put" | "schedule.drop" | "schedule.setPaused"
    )
}

/// How long an edit waits for another writer of the same jobs.json (a routine import, `kith-sched`, another edit).
const LOCK_WAIT: Duration = Duration::from_secs(10);

/// What `kith-sched add -e` accepts.
const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

fn bad(what: impl std::fmt::Display) -> Error {
    Error::BadParams(format!("kith-core: schedule: {what}"))
}

/// Answers a write verb on this core, as the caller's view of the folders sees it.
pub(crate) fn call(core: &mut Core, method: &str, params: &Value, now: i64) -> Result<Value> {
    let (paths, _) = core.folders_for(params)?;
    let text = |k: &str| params.get(k).and_then(Value::as_str);
    let need = |k: &str| {
        text(k)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| bad(format!("{k} is required")))
    };
    let agent = need("agent")?;
    // Who is asking; none is the owner. A person reaches only their own jobs (`person.rs`).
    let asker = person::caller_of(params)?;
    match &asker {
        // Same refusal as the listing: the agents there are, named. A person is told none of them.
        None => drop(known_agent(&paths, Some(agent))?),
        Some(_) => person::known_agent(&paths, agent)?,
    }
    // An unmounted agents folder knows no agent, and the write would make the folder: refuse, as the listing says it is off.
    if !paths.agents.is_dir() {
        return Err(Error::Refused(
            "kith-core: schedule: the agents folder is not mounted".into(),
        ));
    }
    let mut put = None;
    let mut key_note = None;
    let mut out = match method {
        "schedule.put" => {
            if asker.is_some() {
                person::check_put(params)?;
            }
            // A person's job is never a plain `cron`: kith-sched would fire it without asking whether it may.
            let mut job = new_job(params, now, asker.is_some())?;
            // A job only the core fires (a `trigger` object: kith-sched skips it) belongs to this Mac, as an imported routine
            // does, or every Mac that syncs the file would fire it.
            if job.get("trigger").is_some() {
                job["mac"] = json!(mac_id(&paths.machine)?);
            }
            let mut id = text_of(&job, "id");
            let delivery = hook_keys::is_delivery(&job);
            if delivery && asker.is_some() {
                return Err(Error::Refused(
                    "kith-core: schedule: a person's job runs on a cron, an interval or once"
                        .into(),
                ));
            }
            if delivery {
                // A guest's call carries `person`; a job's key is the owner's (defence in depth, the sandbox is the boundary).
                if job.get("person").is_some() {
                    return Err(Error::Refused(
                        "kith-core: schedule: a webhook or event job can't be made for a person; its key is the owner's".into(),
                    ));
                }
                // The key first, and before the jobs lock (it writes core.db, which the fire reads under that lock): a
                // record left by a put that then refused is harmless, and the next put reuses it.
                hook_keys::ensure_key(core, agent, &id)?;
            }
            let mut was_delivery = false;
            let out = edit(&paths, agent, |jobs| {
                // The share is read here, under the jobs lock, never taken from the call.
                if let Some(who) = &asker {
                    let pair = person::pair(core.conn(), agent, who)?
                        .filter(|p| p.on)
                        .ok_or_else(|| {
                            Error::Refused(format!("kith-core: schedule: {}", person::NOT_ON))
                        })?;
                    pair.own(&mut job, jobs, &paths.machine)?;
                    id = text_of(&job, "id");
                } else if jobs
                    .iter()
                    .any(|j| text_of(j, "id") == id && j.get("share").is_some())
                {
                    return Err(Error::Refused(format!(
                        "kith-core: schedule: {agent}/{id} is a person's job; remove it first or give the new job another --id"
                    )));
                }
                let replaced = jobs.iter().any(|j| text_of(j, "id") == id);
                // Another Mac's job is that Mac's to change: a replace here would move it to this one.
                for old in jobs.iter().filter(|j| text_of(j, "id") == id) {
                    if not_on_this_mac(old, &paths.machine)? {
                        return Err(Error::Refused(format!(
                            "kith-core: schedule: {agent}/{id} belongs to another Mac; change it there, or give the new job another --id"
                        )));
                    }
                }
                // A job the routine import made is the routine's: replacing it would leave its webhook key behind and a
                // rollback would bring the routine back over it. The import refuses the same collision.
                if jobs
                    .iter()
                    .any(|j| text_of(j, "id") == id && j.get("routine").is_some())
                {
                    return Err(Error::Refused(format!(
                        "kith-core: schedule: {agent}/{id} was imported from a routine and can't be replaced while the schedules can still be rolled back; give the new job another --id, or pause this one with kith schedule pause"
                    )));
                }
                let old = jobs.iter().find(|j| text_of(j, "id") == id);
                was_delivery = old.is_some_and(hook_keys::is_delivery);
                if delivery {
                    // The hook is the job's URL: kept across an edit.
                    let kept = old
                        .and_then(|j| j.get("hook"))
                        .and_then(Value::as_str)
                        .filter(|h| !h.is_empty())
                        .map(str::to_owned);
                    job["hook"] = json!(match kept {
                        Some(h) => h,
                        None => hook_keys::mint_hook()?,
                    });
                }
                jobs.retain(|j| text_of(j, "id") != id);
                jobs.push(job.clone());
                Ok(json!({"replaced": replaced}))
            })?;
            // No longer takes deliveries: its key goes with the trigger.
            if was_delivery
                && !delivery
                && let Err(e) = hook_keys::drop_key(core, agent, &id)
            {
                key_note = Some(e.to_string());
            }
            put = Some(job);
            out
        }
        "schedule.drop" => {
            let id = need("id")?;
            let out = edit(&paths, agent, |jobs| {
                let at = locate(core, &paths, jobs, agent, id, asker.as_deref())?;
                // A rollback rebuilds the routines from the jobs still in the files: a dropped one would stay enabled in
                // serve.db and run again, its webhook key left behind. Pausing is the way to stop it.
                if jobs[at].get("routine").is_some() {
                    let siblings = sibling_ids(jobs, at);
                    return Err(Error::Refused(format!(
                        "kith-core: schedule: {agent}/{id} was imported from a routine and can't be removed while the schedules can still be rolled back; pause it{} with kith schedule pause",
                        if siblings.is_empty() {
                            String::new()
                        } else {
                            format!(", and its sibling jobs ({siblings})")
                        }
                    )));
                }
                jobs.remove(at);
                Ok(json!({"changed": true}))
            })?;
            // The job's key goes with it. A person's job never has one.
            if asker.is_none()
                && let Err(e) = hook_keys::drop_key(core, agent, id)
            {
                key_note = Some(e.to_string());
            }
            out
        }
        _ => {
            let id = need("id")?;
            let pause = params
                .get("paused")
                .and_then(Value::as_bool)
                .ok_or_else(|| bad("paused is required (true or false)"))?;
            edit(&paths, agent, |jobs| {
                let at = locate(core, &paths, jobs, agent, id, asker.as_deref())?;
                let job = jobs[at]
                    .as_object_mut()
                    .ok_or_else(|| bad("the job is not an object"))?;
                let was = job
                    .get("paused")
                    .is_some_and(|p| !matches!(p, Value::Null | Value::Bool(false)));
                job.shift_remove("paused");
                if pause {
                    job.insert("paused".into(), json!(true));
                }
                let mut out = json!({"changed": was != pause});
                if let Some(w) = mixed_triggers(jobs, at) {
                    out["warning"] = json!(w);
                }
                Ok(out)
            })?
        }
    };
    // Said, not hidden: the write is done either way, and a reason here is the next fire's to put right.
    let indexed = settle_agent(core, &paths, agent, now);
    out["indexed"] = json!(indexed.is_none());
    if let Some(why) = indexed {
        out["indexNote"] = json!(why);
    }
    if let Some(why) = key_note {
        out["keyNote"] = json!(why);
    }
    out["ok"] = json!(true);
    out["agent"] = json!(agent);
    if let Some(who) = &asker {
        // Their own words back: no path of the Mac, and their name for the job, not the file's id.
        if let Some(o) = out.as_object_mut() {
            o.remove("indexNote");
            o.remove("warning");
        }
        match put {
            Some(job) => {
                let row = match person::pair(core.conn(), agent, who)? {
                    Some(pair) => {
                        person::row(core.conn(), agent, &pair, &job, &paths.machine, now)?
                    }
                    None => None,
                };
                out["job"] = row.unwrap_or(Value::Null);
            }
            None => out["id"] = json!(need("id")?),
        }
        return Ok(out);
    }
    match put {
        Some(job) => out["job"] = row_of(core, &paths, agent, &job)?,
        None => out["id"] = json!(need("id")?),
    }
    Ok(out)
}

fn text_of(job: &Value, key: &str) -> String {
    match job.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
        None => String::new(),
    }
}

/// `kith-sched`'s slug of a task, the id of a job added without `--id`: runs of anything but a-z and 0-9 become one
/// dash, the ends are stripped, then it is cut to 24 characters (a cut may end on a dash, as it does there).
pub(super) fn slug(task: &str) -> String {
    let mut out = String::new();
    for c in task.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let cut: String = out.trim_matches('-').chars().take(24).collect();
    if cut.is_empty() { "job".into() } else { cut }
}

/// The job `schedule.put` writes, in the order `kith-sched` writes its keys. A cron that follows the Mac is written as the
/// plain `cron` of a kith-sched job; every other trigger as a `trigger` object, which kith-sched on an unswitched Mac skips.
fn new_job(params: &Value, now: i64, always_trigger: bool) -> Result<Value> {
    let text = |k: &str| {
        params
            .get(k)
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
    };
    let task = text("task").ok_or_else(|| bad("task is required"))?;
    let trigger = trigger_param(params, now)?;
    if let Some(e) = text("effort")
        && !EFFORTS.contains(&e)
    {
        return Err(bad(format!("effort must be one of {}", EFFORTS.join(", "))));
    }
    let name = match params.get("name") {
        None | Some(Value::Null) => None,
        Some(Value::String(n)) if !n.is_empty() && n.chars().count() <= MAX_NAME => Some(n),
        Some(_) => return Err(bad(format!("name must be 1 to {MAX_NAME} characters"))),
    };
    let timeout = match params.get("timeout") {
        None | Some(Value::Null) => None,
        Some(t) => match t.as_u64() {
            Some(s) if (1..=MAX_TIMEOUT).contains(&s) => Some(s),
            _ => {
                return Err(bad(format!(
                    "timeout must be whole seconds, 1 to {MAX_TIMEOUT}"
                )));
            }
        },
    };
    let mut job = Map::new();
    job.insert(
        "id".into(),
        json!(text("id").map_or_else(|| slug(task), str::to_owned)),
    );
    match &trigger {
        Trigger::Cron {
            expr,
            tz: Zone::Local,
        } if !always_trigger => job.insert("cron".into(), json!(expr)),
        t => job.insert("trigger".into(), serde_json::to_value(t).map_err(bad)?),
    };
    job.insert("task".into(), json!(task));
    for k in ["person", "model", "effort", "harness"] {
        if let Some(v) = text(k) {
            job.insert(k.into(), json!(v));
        }
    }
    if let Some(n) = name {
        job.insert("name".into(), json!(n));
    }
    if let Some(t) = timeout {
        job.insert("timeout".into(), json!(t));
    }
    Ok(Value::Object(job))
}

/// The trigger the params name: `cron` (with an optional `tz`) or `trigger`, one of them. Refused here, before anything is
/// written: a shape or zone that is wrong, a one-time trigger not in the future, and a cron that never fires.
fn trigger_param(params: &Value, now: i64) -> Result<Trigger> {
    let text = |k: &str| {
        params
            .get(k)
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
    };
    let raw = params.get("trigger").filter(|v| !v.is_null());
    let trigger = match (text("cron"), raw) {
        (Some(_), Some(_)) => return Err(bad("give cron or trigger, not both")),
        (None, None) => return Err(bad("cron or trigger is required")),
        (Some(expr), None) => Trigger::Cron {
            expr: expr.to_owned(),
            tz: match text("tz") {
                Some(z) => Zone::parse(z).map_err(|e| bad(e.0))?,
                None => Zone::Local,
            },
        },
        (None, Some(t)) => {
            if text("tz").is_some() {
                return Err(bad("tz goes with cron; put the zone in the trigger"));
            }
            serde_json::from_value::<Trigger>(t.clone())
                .map_err(|e| bad(format!("trigger: {e}")))?
        }
    };
    trigger.validate().map_err(|e| bad(e.0))?;
    match &trigger {
        Trigger::Once { at } if *at <= now => {
            return Err(bad("one-time trigger must be in the future"));
        }
        Trigger::Cron { expr, .. } if trigger.next_after(now).is_none() => {
            return Err(bad(format!("the cron {expr:?} never fires")));
        }
        _ => {}
    }
    Ok(trigger)
}

/// The most characters of a job's `name`.
const MAX_NAME: usize = 200;
/// The longest a run may take, in seconds (the host's range for a routine's timeout).
const MAX_TIMEOUT: u64 = 86_400;

/// The other jobs of the routine job `at` was imported from, by id, joined for a message.
fn sibling_ids(jobs: &[Value], at: usize) -> String {
    let Some(routine) = jobs[at].get("routine") else {
        return String::new();
    };
    jobs.iter()
        .enumerate()
        .filter(|(i, j)| {
            *i != at
                && j.get("routine").is_some_and(|r| {
                    r.get("id") == routine.get("id") && r.get("bot") == routine.get("bot")
                })
        })
        .map(|(_, j)| text_of(j, "id"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The import made one job per trigger of a routine, and a rollback of the schedules module rebuilds the routine from them:
/// one routine, enabled while any trigger is on. So a pause or a resume that leaves the triggers of one routine mixed (some
/// paused, some on) is lost by a rollback; this says so, naming them. `None` for a job that is not a routine's, a routine
/// with one trigger, or triggers that all agree.
fn mixed_triggers(jobs: &[Value], at: usize) -> Option<String> {
    let routine = jobs[at].get("routine")?;
    let same = |j: &Value| {
        j.get("routine")
            .is_some_and(|r| r.get("id") == routine.get("id") && r.get("bot") == routine.get("bot"))
    };
    let paused = |j: &Value| {
        // Only `true` is paused, as the rollback reads it.
        j.get("paused") == Some(&Value::Bool(true))
    };
    let all: Vec<&Value> = jobs.iter().filter(|j| same(j)).collect();
    let (off, on): (Vec<&Value>, Vec<&Value>) = all.iter().copied().partition(|j| paused(j));
    if all.len() < 2 || off.is_empty() || on.is_empty() {
        return None;
    }
    let names = |v: &[&Value]| {
        v.iter()
            .map(|j| text_of(j, "id"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    Some(format!(
        "this routine has several triggers and they now differ (paused: {}; on: {}); rolling back the schedules module makes the routine one thing again, enabled while any trigger is on, so this is lost there (pause or resume all of its jobs together: {})",
        names(&off),
        names(&on),
        names(&all)
    ))
}

fn find(jobs: &[Value], agent: &str, id: &str) -> Result<usize> {
    jobs.iter()
        .position(|j| text_of(j, "id") == id)
        .ok_or_else(|| {
            let have: Vec<String> = jobs.iter().map(|j| text_of(j, "id")).collect();
            bad(format!(
                "{agent} has no job '{id}' (have: {})",
                if have.is_empty() {
                    "none".into()
                } else {
                    have.join(" ")
                }
            ))
        })
}

/// Where the job `id` names is: for the owner the job with that id, for a person their own job of that name.
fn locate(
    core: &Core,
    paths: &Paths,
    jobs: &[Value],
    agent: &str,
    id: &str,
    asker: Option<&str>,
) -> Result<usize> {
    match asker {
        None => find(jobs, agent, id),
        Some(who) => person::pair(core.conn(), agent, who)?
            .ok_or_else(|| person::no_job(id))?
            .find(jobs, &paths.machine, id),
    }
}

/// Changes the agent's list under the exclusive lock and writes it whole.
fn edit(
    paths: &Paths,
    agent: &str,
    change: impl FnOnce(&mut Vec<Value>) -> Result<Value>,
) -> Result<Value> {
    let file = jobs_file(paths, agent);
    let _lock = lock_jobs(&paths.machine, agent, LOCK_WAIT)?;
    let mut jobs = read_list(&file)?;
    let out = change(&mut jobs)?;
    write_list(&file, &jobs)?;
    Ok(out)
}

/// The jobs in the file, none when there is no file. Read under our own exclusive lock, so not through `read_jobs`
/// (whose shared lock would wait for us).
fn read_list(file: &Path) -> Result<Vec<Value>> {
    let refuse = |why: String| {
        Error::Refused(format!(
            "kith-core: schedule: can't read {} ({why}); fix or remove it first, nothing was changed",
            file.display()
        ))
    };
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(refuse(e.to_string())),
    };
    let v: Value = serde_json::from_str(&text).map_err(|e| refuse(e.to_string()))?;
    match v.as_array() {
        Some(list)
            if list
                .iter()
                .all(|j| j.as_object().is_some_and(|o| o.contains_key("id"))) =>
        {
            Ok(list.clone())
        }
        _ => Err(refuse("not a list of jobs".into())),
    }
}

/// The index brought up to the file just written, so a pause or a removal cancels what the job has waiting. Best effort: the
/// write is done, and a file the index cannot settle on right now is the next fire's to settle (it re-reads the hash). The host
/// gives `kith schedule` thirty seconds, so this must not turn a done write into a long wait or a failure.
fn settle_agent(core: &mut Core, paths: &Paths, agent: &str, now: i64) -> Option<String> {
    let Some(a) = super::index(paths, Some(agent)).agents.pop() else {
        return Some("the agent is gone".into());
    };
    match super::fire::settle(core, paths, a, now) {
        Ok((_, None)) => None,
        Ok((_, Some(why))) => Some(why),
        Err(e) => Some(e.to_string()),
    }
}
