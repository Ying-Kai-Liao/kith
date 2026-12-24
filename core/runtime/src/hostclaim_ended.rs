//! `hostclaim.scheduleEnded`, and what `hostclaim.cancel` notes for it: a person's scheduled turns that did not work for a
//! reason neither they nor the owner caused, read from the turns' final state, so the host can tell the person even after
//! a restart.
//!
//! A `cancelled` turn says nothing about who ended it (a queued one has no claim to carry a reason). So only the host's
//! own give-up counts, which it marks in the cancel's transaction. A revoke, a share switched off and a paused or removed
//! job cancel inside the core and leave no mark.
//!
//! Each turn says the number of the share its job was asked under, so the host can drop what belongs to a share that has
//! ended: the number, `null` for a job with none (one the owner made for a person), and no `share` at all when it can't
//! be told, which the host must not read as none.

use kith_kernel::launch::sched_turn::filed_parts;
use rusqlite::{Connection, OptionalExtension as _, params};
use serde_json::{Value, json};

use crate::db::Core;
use crate::error::Result;

/// `meta` key of a scheduled turn the host cancelled; the value is only the kind of it, never the reason's text.
const MARK: &str = "host_cancel.";

/// Notes that `hostclaim.cancel` cancelled `turn`, when it is a scheduled one.
pub(super) fn mark(tx: &Connection, turn: i64, reason: &str) -> Result<()> {
    let kind = if reason.starts_with("interrupted") {
        "interrupted"
    } else {
        "gaveUp"
    };
    tx.execute(
        "INSERT INTO meta (key, value) SELECT ?3 || id, ?2 FROM turns WHERE id = ?1 AND source = 'schedule'
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        params![turn, kind, MARK],
    )?;
    Ok(())
}

/// The turns that ended at `since` or later. None when the owner cannot be read: the owner's own are never listed.
pub(super) fn list(core: &Core, owner: Option<&str>, since: i64) -> Result<Value> {
    let Some(owner) = owner else {
        return Ok(json!({ "turns": [] }));
    };
    let mut st = core.conn().prepare(
        "SELECT t.id, c.agent, t.person, t.state,
                (SELECT f.job FROM sched_fires f WHERE f.agent = c.agent AND f.turn_id = CAST(t.id AS TEXT) LIMIT 1),
                COALESCE(m.value = 'interrupted', 0), t.conversation
         FROM turns t JOIN conversations c ON c.id = t.conversation
              LEFT JOIN claims k ON k.claim_id = t.claim_id
              LEFT JOIN meta m ON m.key = ?3 || t.id
         WHERE t.source = 'schedule' AND t.finished_at >= ?1 AND t.person NOT IN ('', ?2)
           AND (t.state IN ('failed', 'expired') OR (t.state = 'cancelled' AND m.key IS NOT NULL))
           AND COALESCE(k.end_reason, '') NOT IN ('revoked', 'share_off')
         ORDER BY t.id",
    )?;
    let rows = st
        .query_map(params![since, owner, MARK], |r| {
            let turn = json!({
                "turn": r.get::<_, i64>(0)?,
                "agent": r.get::<_, String>(1)?,
                "person": r.get::<_, String>(2)?,
                "state": r.get::<_, String>(3)?,
                "job": r.get::<_, Option<String>>(4)?,
                "interrupted": r.get::<_, bool>(5)?,
            });
            Ok((turn, r.get::<_, String>(6)?))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut turns = Vec::with_capacity(rows.len());
    for (mut turn, conversation) in rows {
        // The fire's row is pruned by its age, and a turn can end long after it fired: its conversation names the job too.
        if turn["job"].is_null() {
            turn["job"] = json!(job_in(&conversation));
        }
        let agent = turn["agent"].as_str().unwrap_or_default();
        if let Some(job) = turn["job"].as_str()
            && let Some(share) = share_of(core.conn(), agent, job)?
        {
            turn["share"] = share;
        }
        turns.push(turn);
    }
    Ok(json!({ "turns": turns }))
}

/// The job of a schedule's conversation, `schedule:<agent>:<job>:<engine>` (`schedules/fire.rs`).
fn job_in(conversation: &str) -> Option<&str> {
    let (_agent, rest) = conversation.strip_prefix("schedule:")?.split_once(':')?;
    rest.rsplit_once(':').map(|(job, _engine)| job)
}

/// `job`'s share number, or `null` for a job without one; `None` when its definition can't be read. A job removed or
/// replaced while its run was going has no definition left: the id it is filed under carries the number.
fn share_of(conn: &Connection, agent: &str, job: &str) -> Result<Option<Value>> {
    let def = conn
        .query_row(
            "SELECT def FROM sched_jobs WHERE agent = ?1 AND job = ?2",
            params![agent, job],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    let Some(def) = def else {
        return Ok(Some(json!(filed_parts(job).map(|(share, _)| share))));
    };
    let Ok(def) = serde_json::from_str::<Value>(&def) else {
        return Ok(None);
    };
    Ok(match def.get("share") {
        None => Some(Value::Null),
        Some(share) => share.as_i64().map(Value::from),
    })
}
