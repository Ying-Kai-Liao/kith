//! `hostclaim.scheduleEnded`, and what `hostclaim.cancel` notes for it: a person's scheduled turns that did not work for a
//! reason neither they nor the owner caused, read from the turns' final state, so the host can tell the person even after
//! a restart.
//!
//! A `cancelled` turn says nothing about who ended it (a queued one has no claim to carry a reason). So only the host's
//! own give-up counts, which it marks in the cancel's transaction. A revoke, a share switched off and a paused or removed
//! job cancel inside the core and leave no mark.

use rusqlite::{Connection, params};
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
                COALESCE(m.value = 'interrupted', 0)
         FROM turns t JOIN conversations c ON c.id = t.conversation
              LEFT JOIN claims k ON k.claim_id = t.claim_id
              LEFT JOIN meta m ON m.key = ?3 || t.id
         WHERE t.source = 'schedule' AND t.finished_at >= ?1 AND t.person NOT IN ('', ?2)
           AND (t.state IN ('failed', 'expired') OR (t.state = 'cancelled' AND m.key IS NOT NULL))
           AND COALESCE(k.end_reason, '') NOT IN ('revoked', 'share_off')
         ORDER BY t.id",
    )?;
    let turns = st
        .query_map(params![since, owner, MARK], |r| {
            Ok(json!({
                "turn": r.get::<_, i64>(0)?,
                "agent": r.get::<_, String>(1)?,
                "person": r.get::<_, String>(2)?,
                "state": r.get::<_, String>(3)?,
                "job": r.get::<_, Option<String>>(4)?,
                "interrupted": r.get::<_, bool>(5)?,
            }))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(json!({ "turns": turns }))
}
