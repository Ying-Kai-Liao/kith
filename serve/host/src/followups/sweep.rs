//! "The reason is gone" (design section 4): the sweep every ten minutes, the owner's cancel, and the check the launch asks.
//!
//! Level-triggered: the sweep reads the chat store, the cards and the core's job list and ends what no longer holds; it needs
//! no hook in any of them. The order is always job first, row second, so a crash between leaves a live row with no job (the
//! next sweep ends it), never a live job whose row is ended. A job whose trigger or task was edited is not dropped: the edit
//! made it a plain job, which is not this module's to remove.

use super::caps::SETTING_MAX_MS;
use super::create::LOCK;
use super::jobs::{CoreJobs, Jobs};
use super::{matches, now_ms};
use crate::hub::Hub;
use crate::store::{FollowUp, Store};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

const EVERY: Duration = Duration::from_secs(10 * 60);
/// How long after its time a follow-up's finished run counts as it having fired.
const FIRED_AFTER_MS: i64 = 5 * 60_000;

/// Whether the core ran the job at the row's time and that run is done (`schedule.jobs` shows the job's newest fire as
/// `last`). The core keeps runs by agent and job id, so after a replace the last run may be the replaced row's: it counts
/// only when its slot is this row's time, rounded up to the minute the core fires on.
/// Only `state == "done"` counts: `running: false` alone also covers a turn still queued or parked and a claimed one whose
/// process is gone, which have not run. A failed or cancelled turn does not count either: the launch that started it marks
/// the row fired when it ends, and a run no launch started leaves the row to expire as missed.
fn ran(row: &FollowUp, def: &serde_json::Value) -> bool {
    let last = &def["last"];
    let slot = last["slot"].as_str().and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok());
    last["state"] == "done" && slot.is_some_and(|t| (row.at_ms..row.at_ms + 60_000).contains(&t.timestamp_millis()))
}

/// How far back ended rows are looked at for a job they left behind.
const LEFTOVER_DAYS: i64 = 3;

/// Drops the row's job when it is still the job the row set, then ends the row. `Err`: the job could not be read or
/// dropped; the row stays live and the sweep tries again.
pub(super) fn end_row(
    store: &Store,
    jobs: &dyn Jobs,
    row: &FollowUp,
    kind: &str,
    why: &str,
    now: i64,
) -> Result<(), String> {
    drop_job_of(jobs, row)?;
    store.fu_end(&row.id, kind, why, now).map_err(|e| format!("{e:#}"))?;
    Ok(())
}

fn drop_job_of(jobs: &dyn Jobs, row: &FollowUp) -> Result<(), String> {
    let Some(list) = jobs.list(&row.agent)? else { return Err("the agents folder is not mounted".into()) };
    match list.iter().find(|j| j["id"] == row.job_id) {
        Some(def) if matches(row, def) => jobs.drop_job(&row.agent, &row.job_id),
        _ => Ok(()),
    }
}

/// The owner removed the job in Routines (`kithSchedule` remove, after the job was dropped): the row ends as theirs.
pub fn cancelled_by_owner(store: &Store, agent: &str, job_id: &str, now: i64) {
    let _lock = LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(row) = store.fu_set_for_job(job_id).filter(|r| r.agent == agent) {
        let _ = store.fu_end(&row.id, "cancelled", "cancelled by Kai", now);
    }
}

/// The launch of row `row_id` ran (P3): the row ends as fired if still live, and takes the reply the run made when it is
/// known. The run's end (no reply yet) and the outbox's reply come in either order, and a restart may repeat either: a row
/// keeps its first reply. By the row, never by job id: a run that set the same key again made a new row on the same job id,
/// which is live and must stay so (it ended this one `replaced`, which still takes this run's reply).
pub fn mark_fired(store: &Store, row_id: &str, reply: Option<(&str, &str)>, now: i64) {
    let _lock = LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(row) = store.fu_get(row_id) else { return };
    if row.state == "set" {
        let _ = store.fu_end(&row.id, "fired", "fired", now);
    }
    if let Some((chat, entry)) = reply
        && row.reply_entry.is_none()
    {
        let _ = store.fu_reply(&row.id, chat, entry);
    }
}

fn source_gone(store: &Store, row: &FollowUp) -> bool {
    let chat_gone = row.source_chat.as_deref().is_some_and(|c| store.bot(c).ok().flatten().is_none_or(|b| b.deleted));
    let thread_gone = row.source_thread.as_deref().is_some_and(|t| store.entry(t).is_none());
    chat_gone || thread_gone
}

/// Why a `set` row no longer holds, from what the host itself knows (not the job): `(kind, why)`.
fn gone(store: &Store, row: &FollowUp, now: i64) -> Option<(&'static str, &'static str)> {
    if now > row.expires_at {
        // Past its time and its grace with no launch having marked it fired: the Mac was away, or the run never started.
        return Some((
            "expired",
            if row.expires_at >= row.at_ms { "missed: its time passed" } else { "not needed any more" },
        ));
    }
    if source_gone(store, row) {
        return Some(("expired", "the chat it came from was deleted"));
    }
    if row.until_card.as_deref().is_some_and(|c| store.card(c).is_none_or(|c| !c.state.open())) {
        return Some(("expired", "the card it waited for was answered"));
    }
    None
}

/// What the launch asks before an engine starts for the job `job_id` (P3): the row, still valid, or why not (the row is
/// ended with that reason). `Err("no follow-up")` means the job has no live row: a plain job, or a follow-up already ended.
pub fn still_valid(store: &Store, jobs: &dyn Jobs, job_id: &str, now: i64) -> Result<FollowUp, String> {
    let _lock = LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let row = store.fu_set_for_job(job_id).ok_or_else(|| "no follow-up".to_owned())?;
    let end = |kind: &str, why: &str| {
        let _ = store.fu_end(&row.id, kind, why, now);
        Err(why.to_owned())
    };
    if let Some((kind, why)) = gone(store, &row, now) {
        return end(kind, why);
    }
    match jobs.list(&row.agent) {
        Ok(Some(list)) => match list.iter().find(|j| j["id"] == job_id) {
            Some(def) if matches(&row, def) => Ok(row),
            // The job is being fired, so it is there; a def that differs was edited and is a plain job now.
            _ => end("expired", "its job was edited"),
        },
        _ => Err("the job list could not be read".to_owned()),
    }
}

/// One pass. Returns how many rows it ended or settled.
pub fn sweep_once(store: &Store, jobs: &dyn Jobs, now: i64) -> usize {
    let _lock = LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut done = 0;
    let rows = store.fu_all_pending().unwrap_or_default();
    let mut lists: HashMap<String, Option<Vec<serde_json::Value>>> = HashMap::new();
    let mut list = |agent: &str| -> Option<Vec<serde_json::Value>> {
        lists.entry(agent.to_owned()).or_insert_with(|| jobs.list(agent).ok().flatten()).clone()
    };
    for row in &rows {
        // A job list that cannot be read says nothing about the job: wait for the next pass.
        let Some(defs) = list(&row.agent) else { continue };
        let def = defs.iter().find(|j| j["id"] == row.job_id);
        if row.state == "setting" {
            if now - row.created_at < SETTING_MAX_MS {
                continue;
            }
            // A create that stopped between its row and its mark: the job is there as written, or it never was.
            if def.is_some_and(|d| matches(row, d)) {
                let old = store.fu_set_for_key(&row.agent, &row.key).ok().flatten();
                let _ = store.fu_mark_set(&row.id, old.as_ref().map(|o| o.id.as_str()), now);
            } else {
                let _ = store.fu_end(&row.id, "failed", "the job was never written", now);
            }
            done += 1;
            continue;
        }
        // An empty list for an agent that has live rows reads as a jobs file that could not be read, not as every job gone:
        // wait for the next pass.
        if defs.is_empty() {
            continue;
        }
        let ended = match def {
            None => store.fu_end(&row.id, "expired", "its job is gone", now).is_ok(),
            Some(d) if !matches(row, d) => store.fu_end(&row.id, "expired", "its job was edited", now).is_ok(),
            // The core ran the job at this row's time and the run is done: fired, whether or not the launch marked it. Given a
            // few minutes past the time, so the launch's own check, which follows the core's claim, is never ended under.
            Some(d) if ran(row, d) && now >= row.at_ms + FIRED_AFTER_MS => {
                // The job stays an hour more (its run may still be using its conversation); the ended-row pass below drops it.
                store.fu_end(&row.id, "fired", "fired", now).is_ok()
            }
            Some(_) => match gone(store, row, now) {
                Some((kind, why)) => end_row(store, jobs, row, kind, why, now).is_ok(),
                None => false,
            },
        };
        done += usize::from(ended);
    }
    // Ended rows whose job is still there as the row set it (a launch ended the row; a crash before the drop): dropped now,
    // unless a live row has taken the same job (a replace with the same time and task).
    let live: Vec<&str> = rows.iter().map(|r| r.job_id.as_str()).collect();
    let since = now - LEFTOVER_DAYS * 86_400_000;
    for row in store.fu_ended_since(since).unwrap_or_default() {
        if live.contains(&row.job_id.as_str())
            || matches!(row.ended_kind.as_deref(), Some("replaced"))
            || store.fu_set_for_job(&row.job_id).is_some()
            // A run that just fired may still be using its job's conversation: given an hour.
            || row.ended_at.is_some_and(|t| now - t < 3_600_000)
        {
            continue;
        }
        let Some(defs) = list(&row.agent) else { continue };
        if defs.iter().any(|d| d["id"] == row.job_id && matches(&row, d))
            && jobs.drop_job(&row.agent, &row.job_id).is_ok()
        {
            done += 1;
        }
    }
    done
}

/// The sweep, every ten minutes, off the async workers (it asks the core).
pub fn start(hub: &Arc<Hub>) {
    if cfg!(test) {
        return;
    }
    let weak = Arc::downgrade(hub);
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(EVERY);
        loop {
            tick.tick().await;
            let Some(hub) = weak.upgrade() else { return };
            let _ = tokio::task::spawn_blocking(move || {
                let jobs = CoreJobs::new(&hub);
                if jobs.on() {
                    let n = sweep_once(&hub.store, &jobs, now_ms());
                    if n > 0 {
                        tracing::info!(ended = n, "follow-ups: swept");
                    }
                }
            })
            .await;
        }
    });
}
