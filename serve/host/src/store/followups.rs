//! The follow-up rows (`follow_ups`) and the owner's routine marks (`owner_routine_marks`), designs/2026-12-08-follow-ups 1.
//! Only `crate::followups` writes them. A row is `setting` (the job write is in flight), `set` (live) or `ended`; at most
//! one row per `(agent, key)` is `set` (a unique index), so a replace is "new row set, old row ended" in one transaction.

use super::Store;
use crate::LockExt;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};

/// A follow-up row as stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FollowUp {
    pub id: String,
    pub agent: String,
    pub key: String,
    pub job_id: String,
    pub trigger_json: String,
    pub task_hash: String,
    pub state: String,
    /// `owner_app`, `terminal`, `routine` or `agent`.
    pub set_by_kind: String,
    pub set_by_run: Option<String>,
    pub owner_requested: bool,
    pub urgent: bool,
    pub reason: String,
    pub topic: Option<String>,
    pub source_chat: Option<String>,
    pub source_thread: Option<String>,
    pub source_entry: Option<String>,
    pub source_excerpt: Option<String>,
    pub at_ms: i64,
    pub expires_at: i64,
    pub until_card: Option<String>,
    pub created_at: i64,
    pub set_at: Option<i64>,
    pub ended_at: Option<i64>,
    /// `fired`, `expired`, `cancelled`, `replaced` or `failed`.
    pub ended_kind: Option<String>,
    pub ended_why: Option<String>,
    pub reply_chat: Option<String>,
    pub reply_entry: Option<String>,
}

const COLS: &str = "id, agent, key, job_id, trigger_json, task_hash, state, set_by_kind, set_by_run, owner_requested, urgent, \
    reason, topic, source_chat, source_thread, source_entry, source_excerpt, at_ms, expires_at, until_card, created_at, \
    set_at, ended_at, ended_kind, ended_why, reply_chat, reply_entry";

fn row(r: &Row<'_>) -> rusqlite::Result<FollowUp> {
    Ok(FollowUp {
        id: r.get(0)?,
        agent: r.get(1)?,
        key: r.get(2)?,
        job_id: r.get(3)?,
        trigger_json: r.get(4)?,
        task_hash: r.get(5)?,
        state: r.get(6)?,
        set_by_kind: r.get(7)?,
        set_by_run: r.get(8)?,
        owner_requested: r.get::<_, i64>(9)? != 0,
        urgent: r.get::<_, i64>(10)? != 0,
        reason: r.get(11)?,
        topic: r.get(12)?,
        source_chat: r.get(13)?,
        source_thread: r.get(14)?,
        source_entry: r.get(15)?,
        source_excerpt: r.get(16)?,
        at_ms: r.get(17)?,
        expires_at: r.get(18)?,
        until_card: r.get(19)?,
        created_at: r.get(20)?,
        set_at: r.get(21)?,
        ended_at: r.get(22)?,
        ended_kind: r.get(23)?,
        ended_why: r.get(24)?,
        reply_chat: r.get(25)?,
        reply_entry: r.get(26)?,
    })
}

fn list(c: &Connection, tail: &str, args: impl rusqlite::Params) -> Result<Vec<FollowUp>> {
    let mut st = c.prepare(&format!("SELECT {COLS} FROM follow_ups {tail}"))?;
    Ok(st.query_map(args, row)?.collect::<rusqlite::Result<_>>()?)
}

impl Store {
    /// Writes a new row (state as given, `setting` for a create).
    pub fn fu_insert(&self, f: &FollowUp) -> Result<()> {
        let c = self.db.locked();
        c.execute(
            &format!("INSERT INTO follow_ups({COLS}) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26,?27)"),
            params![
                f.id, f.agent, f.key, f.job_id, f.trigger_json, f.task_hash, f.state, f.set_by_kind, f.set_by_run,
                f.owner_requested, f.urgent, f.reason, f.topic, f.source_chat, f.source_thread, f.source_entry,
                f.source_excerpt, f.at_ms, f.expires_at, f.until_card, f.created_at, f.set_at, f.ended_at, f.ended_kind,
                f.ended_why, f.reply_chat, f.reply_entry
            ],
        )?;
        Ok(())
    }

    pub fn fu_get(&self, id: &str) -> Option<FollowUp> {
        let c = self.db.locked();
        list(&c, "WHERE id = ?1", [id]).ok()?.pop()
    }

    /// The live (`set`) row of a job id.
    pub fn fu_set_for_job(&self, job_id: &str) -> Option<FollowUp> {
        let c = self.db.locked();
        list(&c, "WHERE job_id = ?1 AND state = 'set'", [job_id]).ok()?.pop()
    }

    /// The newest row of a job id in any state: a post or call of a run judges by its stored origin, the row may have ended since.
    pub fn fu_for_job(&self, job_id: &str) -> Option<FollowUp> {
        let c = self.db.locked();
        list(&c, "WHERE job_id = ?1 ORDER BY created_at DESC, id LIMIT 1", [job_id]).ok()?.pop()
    }

    /// The newest row of a job id in any state: the launch's answer for a job whose live row is gone.
    pub fn fu_last_for_job(&self, job_id: &str) -> Option<FollowUp> {
        let c = self.db.locked();
        list(&c, "WHERE job_id = ?1 ORDER BY created_at DESC, id DESC LIMIT 1", [job_id]).ok()?.pop()
    }

    /// The live row of `(agent, key)`.
    pub fn fu_set_for_key(&self, agent: &str, key: &str) -> Result<Option<FollowUp>> {
        let c = self.db.locked();
        Ok(list(&c, "WHERE agent = ?1 AND key = ?2 AND state = 'set'", [agent, key])?.pop())
    }

    /// The agent's rows that are `setting` or `set`, soonest first.
    pub fn fu_pending(&self, agent: &str) -> Result<Vec<FollowUp>> {
        let c = self.db.locked();
        list(&c, "WHERE agent = ?1 AND state IN ('setting','set') ORDER BY at_ms, id", [agent])
    }

    /// Every row that is `setting` or `set`, every agent's.
    pub fn fu_all_pending(&self) -> Result<Vec<FollowUp>> {
        let c = self.db.locked();
        list(&c, "WHERE state IN ('setting','set') ORDER BY agent, at_ms, id", [])
    }

    /// Rows that ended at or after `since`, for the listing ("until local midnight") and for the sweep's leftover jobs.
    pub fn fu_ended_since(&self, since: i64) -> Result<Vec<FollowUp>> {
        let c = self.db.locked();
        list(&c, "WHERE state = 'ended' AND ended_at >= ?1 ORDER BY ended_at, id", [since])
    }

    /// How many agent-initiated rows the agent made since `since` (a failed write does not count; a cancel does not refund).
    pub fn fu_agent_made_since(&self, agent: &str, since: i64) -> Result<i64> {
        let c = self.db.locked();
        Ok(c.query_row(
            "SELECT COUNT(*) FROM follow_ups WHERE agent = ?1 AND owner_requested = 0 AND created_at >= ?2
               AND COALESCE(ended_kind, '') NOT IN ('failed', 'replaced')",
            params![agent, since],
            |r| r.get(0),
        )?)
    }

    /// `setting` -> `set`; the row it replaces (same key) ends as `replaced` in the same transaction.
    pub fn fu_mark_set(&self, id: &str, replaces: Option<&str>, at: i64) -> Result<bool> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        if let Some(old) = replaces {
            tx.execute(
                "UPDATE follow_ups SET state = 'ended', ended_at = ?2, ended_kind = 'replaced', ended_why = 'replaced by a newer one with the same key' WHERE id = ?1 AND state = 'set'",
                params![old, at],
            )?;
        }
        let n = tx.execute(
            "UPDATE follow_ups SET state = 'set', set_at = ?2 WHERE id = ?1 AND state = 'setting'",
            params![id, at],
        )?;
        tx.commit()?;
        Ok(n == 1)
    }

    /// Ends a row that is not ended yet; false when it already was.
    pub fn fu_end(&self, id: &str, kind: &str, why: &str, at: i64) -> Result<bool> {
        let c = self.db.locked();
        let n = c.execute(
            "UPDATE follow_ups SET state = 'ended', ended_at = ?3, ended_kind = ?2, ended_why = ?4 WHERE id = ?1 AND state <> 'ended'",
            params![id, kind, at, why],
        )?;
        Ok(n == 1)
    }

    /// Records the reply a fired follow-up made (P3/P4 call it): where the apps open it from.
    pub fn fu_reply(&self, id: &str, chat: &str, entry: &str) -> Result<()> {
        let c = self.db.locked();
        c.execute("UPDATE follow_ups SET reply_chat = ?2, reply_entry = ?3 WHERE id = ?1", params![id, chat, entry])?;
        Ok(())
    }

    /// The owner made (or changed) this job: its task as it was saved. Only the owner's own save writes it.
    pub fn routine_mark_put(&self, agent: &str, job_id: &str, task_hash: &str, at: i64) -> Result<()> {
        let c = self.db.locked();
        c.execute(
            "INSERT INTO owner_routine_marks(agent, job_id, task_hash, at) VALUES(?1, ?2, ?3, ?4)
             ON CONFLICT(agent, job_id) DO UPDATE SET task_hash = ?3, at = ?4",
            params![agent, job_id, task_hash, at],
        )?;
        Ok(())
    }

    /// The owner removed the job: its mark goes with it.
    pub fn routine_mark_delete(&self, agent: &str, job_id: &str) -> Result<()> {
        let c = self.db.locked();
        c.execute("DELETE FROM owner_routine_marks WHERE agent = ?1 AND job_id = ?2", params![agent, job_id])?;
        Ok(())
    }

    pub fn routine_mark_get(&self, agent: &str, job_id: &str) -> Option<String> {
        let c = self.db.locked();
        super::logged(
            "routine mark",
            c.query_row(
                "SELECT task_hash FROM owner_routine_marks WHERE agent = ?1 AND job_id = ?2",
                params![agent, job_id],
                |r| r.get(0),
            )
            .optional(),
        )
        .flatten()
    }
}
