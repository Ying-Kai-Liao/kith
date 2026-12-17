//! Agent follow-ups: a one-time job an owner's agent sets for itself while it works ("check back at 3 pm"), designs/
//! 2026-12-08-follow-ups. The job is an ordinary once job (`schedule.put`, fired by the core as any other); the host's row
//! (`follow_ups` in serve.db, `store/followups.rs`) is the judge: who set it, whether the owner asked for it, where it came
//! from, when it stops mattering. Nothing that grants anything is in jobs.json, which the agent's own runs can write: a job
//! whose trigger or task no longer matches its row is a plain job again.
//!
//! - `create.rs`: the create path (`followUp`), the list and the cancel an agent makes; one lock around all writes.
//! - `caps.rs`: the numbers of design section 3, and the judge of a request against them.
//! - `source.rs`: where a run came from, and whether the owner asked (decided here, never by the agent: design section 5).
//! - `sweep.rs`: the ten-minute sweep, the owner's cancel, and `still_valid` (what the launch asks before an engine starts).
//! - `listing.rs`: the `followUp` object Routines rows carry.
//! - `jobs.rs`: the way to the core's jobs, so tests stand in for it.

pub mod caps;
mod create;
pub mod fire;
pub mod jobs;
mod listing;
pub mod source;
pub mod sweep;
#[cfg(test)]
mod tests;

pub use create::{Request, Who, cancel_by_agent, create, pending_json};
pub use jobs::CoreJobs;
pub use listing::annotate;
pub use sweep::{cancelled_by_owner, start};

use sha2::{Digest as _, Sha256};

/// The id of the job a follow-up of `agent` under `key` is written as: the same key is the same job, so a rerun replaces.
pub fn job_id(agent: &str, key: &str) -> String {
    let d = sha256_hex(&format!("{agent}\0{key}"));
    format!("fu-{}", &d[..12])
}

/// The hash of a job's task text: what a row remembers to tell an edit.
pub fn task_hash(task: &str) -> String {
    sha256_hex(task)
}

fn sha256_hex(s: &str) -> String {
    use std::fmt::Write as _;
    Sha256::digest(s.as_bytes()).iter().fold(String::new(), |mut acc, b| {
        let _ = write!(acc, "{b:02x}");
        acc
    })
}

/// Whether job `def` (a row of `schedule.jobs`) is still what the row set: its trigger and its task, nothing else (a
/// pause, a model change are the owner's to make and do not void anything).
pub(crate) fn matches(row: &crate::store::FollowUp, def: &serde_json::Value) -> bool {
    let trigger: Option<serde_json::Value> = serde_json::from_str(&row.trigger_json).ok();
    trigger.is_some()
        && def.get("trigger") == trigger.as_ref()
        && def.get("task").and_then(|t| t.as_str()).is_some_and(|t| task_hash(t) == row.task_hash)
}

pub(crate) fn now_ms() -> i64 {
    crate::store::now_ms()
}
