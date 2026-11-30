//! The chain an interval counts along, read inside the fire's transaction (model row `int` of
//! `verification/schedule-fire/Fire.tla`; the skill `.claude/skills/schedule-fire`).
//!
//! The tick plans an interval slot before its transaction, from the job's newest timed row (or when the job was first
//! indexed) and the interval it read. An edit of the interval, or another fire of the job, can land in between. The
//! transaction therefore reads the newest timed row ONCE more, under the definition it just synced, and a slot that is not
//! on the chain from it is `Outcome::OffChain`: nothing is written, the watermark is not held, and the next tick plans again. Calls to the core are serialized
//! today, so this cannot differ from the plan yet; it is what keeps the period if they stop being.

use kith_kernel::schedule::{CATCH_UP_MS, Trigger};
use rusqlite::{OptionalExtension as _, Transaction, params};
use serde_json::Value;

use super::{ms_of_slot, sync};
use crate::error::Result;

/// Slots walked from a start before giving up on it (`fire::MAX_SLOTS`, which the plan also stops at).
const MAX_WALK: usize = 2000;
const TICK_MS: i64 = 60_000;

/// Whether `slot_ms`, a timed slot of `job` whose row this transaction has just inserted, is a point of the job's interval
/// chain: counting from the newest OTHER timed row (any outcome, so a span the fire records as missed counts), or from when
/// the job was first indexed when it has none. The plan counts from its start or from the start of the catch-up window,
/// whichever is later, so both are tried. A job that is not an interval, one with no start to count from, and an imported
/// routine's first plan (it counts from the host's anchor) are not looked at: true.
pub(super) fn on_the_chain(
    tx: &Transaction<'_>,
    agent: &str,
    job: &str,
    def: &Value,
    slot_ms: i64,
    now: i64,
) -> Result<bool> {
    let Ok(trigger @ Trigger::Interval { .. }) = sync::trigger_of(def) else {
        return Ok(true);
    };
    let newest: Option<String> = tx
        .query_row(
            "SELECT slot FROM sched_fires WHERE agent = ?1 AND job = ?2 AND slot != ?3
               AND slot NOT LIKE 'manual:%' AND slot NOT LIKE 'event:%'
             ORDER BY slot DESC LIMIT 1",
            params![agent, job, super::slot_of_ms(slot_ms).unwrap_or_default()],
            |r| r.get(0),
        )
        .optional()?;
    let base = match newest.as_deref().and_then(ms_of_slot) {
        Some(b) => b,
        None if super::anchor::of(def).is_some() => return Ok(true),
        None => match sync::first_seen(tx, agent, job)? {
            Some(b) => b,
            None => return Ok(true),
        },
    };
    let window = now.div_euclid(TICK_MS) * TICK_MS - CATCH_UP_MS;
    Ok([base, base.max(window)]
        .into_iter()
        .any(|from| reaches(&trigger, from, slot_ms)))
}

fn reaches(trigger: &Trigger, from: i64, slot_ms: i64) -> bool {
    let mut at = from;
    for _ in 0..MAX_WALK {
        match trigger.next_after(at) {
            Some(n) if n < slot_ms => at = n,
            Some(n) => return n == slot_ms,
            None => return false,
        }
    }
    false
}
