//! The plan, checked again inside the fire's transaction (model row `int` of `verification/schedule-fire/Fire.tla`; the
//! skill `.claude/skills/schedule-fire`).
//!
//! The tick plans an interval slot before its transaction, from the job's newest timed row (or its anchor, or when it was
//! first indexed) and the interval it read. An edit of the interval, or another fire of the job, can land in between. So
//! the transaction runs the SAME planner once more, from the same starting point ([`super::fire::counts_from`]), under the
//! definition `sync_in` just wrote, and the slot and the missed span it was handed must be what that plan says. If not,
//! nothing is written (`Outcome::OffChain`) and the next tick plans again. One read of the chain, inside `claim_tx`, with no
//! rule of its own: the check cannot disagree with the planner about where a chain starts.

use kith_kernel::schedule::Trigger;
use rusqlite::Transaction;
use serde_json::Value;

use super::fire::{Fire, counts_from, floor_minute, plan};
use super::{ms_of_slot, sync};
use crate::error::Result;

const TICK_MS: i64 = 60_000;

/// Whether a timed slot of an interval job is what the planner says now. True for anything that is not a timed interval
/// fire, and for a slot already decided (a retry answers what it decided).
pub(super) fn plan_agrees(
    tx: &Transaction<'_>,
    f: &Fire<'_>,
    def: &Value,
    slot: &str,
    wm: Option<i64>,
) -> Result<bool> {
    let Ok(trigger @ Trigger::Interval { .. }) = sync::trigger_of(def) else {
        return Ok(true);
    };
    let Some(slot_ms) = ms_of_slot(slot) else {
        return Ok(true);
    };
    let decided: i64 = tx.query_row(
        "SELECT count(*) FROM sched_fires WHERE agent = ?1 AND job = ?2 AND slot = ?3",
        rusqlite::params![f.read.agent, f.job, slot],
        |r| r.get(0),
    )?;
    if decided > 0 {
        return Ok(true);
    }
    let nowf = floor_minute(f.now);
    let from = counts_from(
        tx,
        f.read.agent,
        f.job,
        def,
        &trigger,
        wm.unwrap_or(nowf - TICK_MS),
    )?;
    let p = plan(&trigger, from, nowf);
    Ok(p.fire == Some(slot_ms) && p.missed.as_ref() == f.missed)
}
