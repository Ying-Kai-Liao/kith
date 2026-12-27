//! Group routines (designs/2026-12-23-group-routines): a room's scheduled task for one of its roles, and the runs it fired.
//! The host judges them here, in serve.db, beside the room they belong to; they are never written to an agent's jobs.json,
//! where an older reader would run a job with no person as the owner (core `schedules/fire.rs` `person_of`).
//!
//! One routine belongs to exactly one room (`room` is never empty; there is no person column). A run is one slot of one
//! routine (`UNIQUE(routine, slot)`): fired once, started at most once. Every move of a run is a compare-and-set from the
//! state it must be in, so two writers racing (the actor starting it, the clock giving up on it, a Stop, the repair) never
//! both win:
//!
//! - fire: a new row, `queued` (or `skipped` at once), in the same write that moves the routine's `next_at`;
//! - start ([`Store::rr_start`]): `queued -> running`, only while the routine is not paused and its room not deleted;
//! - back ([`Store::rr_requeue`]): `running -> queued` when the start's later live check refused;
//! - settle ([`Store::rr_settle`]): `queued|running -> done|failed|skipped|interrupted`; one that the owner must hear of is
//!   `owed_tell` until [`Store::rr_told`];
//! - stop: pause stops what is queued, a room's Stop what is queued and running ([`Store::rr_stop_room`]).
//!
//! The rows go with their room in `drop_room`'s transaction (`room_bots.rs`).

use super::{Store, now_ms};
use crate::LockExt;
use anyhow::Result;
use rusqlite::{OptionalExtension, Row, params};

/// A group routine as stored. `trigger` is the core's trigger JSON (`kith_kernel::schedule::Trigger`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomRoutineRow {
    pub id: String,
    pub room: String,
    /// The role's id (`room_roles.id`, or the reserved `lead`).
    pub role: String,
    pub name: String,
    pub task: String,
    pub trigger: String,
    pub timeout_s: i64,
    pub paused: bool,
    pub next_at: Option<i64>,
    /// The owner was told the role has no holder; not again until a slot finds one.
    pub told_empty: bool,
    pub created_at: i64,
}

/// One run (one slot) of a group routine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomRunRow {
    pub id: String,
    pub routine: String,
    pub slot: i64,
    pub state: String,
    /// The bot that ran it.
    pub agent: Option<String>,
    /// The room message that is its answer.
    pub entry: Option<String>,
    pub detail: Option<String>,
    pub owed_tell: bool,
    /// When it was fired, then when it started or settled; back to when it was fired when a start is refused.
    pub at: i64,
}

const ROUTINE_COLS: &str = "id, room, role, name, task, trigger, timeout_s, paused, next_at, told_empty, created_at";
const RUN_COLS: &str = "id, routine, slot, state, agent, entry, detail, owed_tell, at";

fn routine_of(r: &Row) -> rusqlite::Result<RoomRoutineRow> {
    Ok(RoomRoutineRow {
        id: r.get(0)?,
        room: r.get(1)?,
        role: r.get(2)?,
        name: r.get(3)?,
        task: r.get(4)?,
        trigger: r.get(5)?,
        timeout_s: r.get(6)?,
        paused: r.get(7)?,
        next_at: r.get(8)?,
        told_empty: r.get(9)?,
        created_at: r.get(10)?,
    })
}

fn run_of(r: &Row) -> rusqlite::Result<RoomRunRow> {
    Ok(RoomRunRow {
        id: r.get(0)?,
        routine: r.get(1)?,
        slot: r.get(2)?,
        state: r.get(3)?,
        agent: r.get(4)?,
        entry: r.get(5)?,
        detail: r.get(6)?,
        owed_tell: r.get(7)?,
        at: r.get(8)?,
    })
}

impl Store {
    /// The group routines of `room`, or of every room, in the order they were made.
    pub fn rr_list(&self, room: Option<&str>) -> Result<Vec<RoomRoutineRow>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ROUTINE_COLS} FROM room_routines WHERE ?1 IS NULL OR room = ?1 ORDER BY created_at, rowid"
        ))?;
        let rows = st.query_map([room], routine_of)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn rr_get(&self, id: &str) -> Result<Option<RoomRoutineRow>> {
        let c = self.db.locked();
        Ok(c.query_row(&format!("SELECT {ROUTINE_COLS} FROM room_routines WHERE id = ?1"), [id], routine_of)
            .optional()?)
    }

    /// Makes or changes a routine (its room never changes: an edit names the room it is in).
    pub fn rr_put(&self, r: &RoomRoutineRow) -> Result<()> {
        let c = self.db.locked();
        c.execute(
            "INSERT INTO room_routines(id, room, role, name, task, trigger, timeout_s, paused, next_at, told_empty, created_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(id) DO UPDATE SET role = ?3, name = ?4, task = ?5, trigger = ?6, timeout_s = ?7, paused = ?8,
                next_at = ?9, told_empty = ?10 WHERE room = ?2",
            params![
                r.id,
                r.room,
                r.role,
                r.name,
                r.task,
                r.trigger,
                r.timeout_s,
                r.paused,
                r.next_at,
                r.told_empty,
                r.created_at
            ],
        )?;
        Ok(())
    }

    /// The routine and its runs go. A run that is running finishes; its row is gone, so nothing settles or is told.
    pub fn rr_remove(&self, id: &str) -> Result<bool> {
        let c = self.db.locked();
        let tx = c.unchecked_transaction()?;
        tx.execute("DELETE FROM room_routine_runs WHERE routine = ?1", [id])?;
        let gone = tx.execute("DELETE FROM room_routines WHERE id = ?1", [id])? > 0;
        tx.commit()?;
        Ok(gone)
    }

    /// Pauses (what is queued is stopped in the same write; a running run finishes) or resumes, with the next fire.
    pub fn rr_pause(&self, id: &str, paused: bool, next_at: Option<i64>) -> Result<()> {
        let c = self.db.locked();
        let tx = c.unchecked_transaction()?;
        tx.execute("UPDATE room_routines SET paused = ?2, next_at = ?3 WHERE id = ?1", params![id, paused, next_at])?;
        if paused {
            tx.execute(
                "UPDATE room_routine_runs SET state = 'stopped', detail = 'Paused before it started.', at = ?2
                 WHERE routine = ?1 AND state = 'queued'",
                params![id, now_ms()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// One slot of `routine`: a run in `state` (queued, or skipped with `detail`), and the routine's next fire, in one
    /// write. `told_empty` is what the routine's mark becomes. `None` when that slot was fired already.
    #[allow(clippy::too_many_arguments, reason = "one write, every fact of it")]
    pub fn rr_fire(
        &self,
        routine: &str,
        slot: i64,
        next_at: Option<i64>,
        state: &str,
        detail: Option<&str>,
        owed_tell: bool,
        told_empty: bool,
    ) -> Result<Option<String>> {
        let c = self.db.locked();
        let tx = c.unchecked_transaction()?;
        let id = format!("rrun-{}", uuid::Uuid::new_v4().simple());
        let added = tx.execute(
            "INSERT OR IGNORE INTO room_routine_runs(id, routine, slot, state, detail, owed_tell, at)
             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7 WHERE EXISTS (SELECT 1 FROM room_routines WHERE id = ?2)",
            params![id, routine, slot, state, detail, owed_tell, now_ms()],
        )? > 0;
        tx.execute(
            "UPDATE room_routines SET next_at = ?2, told_empty = ?3 WHERE id = ?1",
            params![routine, next_at, told_empty],
        )?;
        tx.commit()?;
        Ok(added.then_some(id))
    }

    #[cfg(test)]
    pub fn rr_run(&self, id: &str) -> Result<Option<RoomRunRow>> {
        let c = self.db.locked();
        Ok(c.query_row(&format!("SELECT {RUN_COLS} FROM room_routine_runs WHERE id = ?1"), [id], run_of).optional()?)
    }

    /// The runs of `routine`, newest first.
    pub fn rr_runs(&self, routine: &str, limit: usize) -> Result<Vec<RoomRunRow>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {RUN_COLS} FROM room_routine_runs WHERE routine = ?1 ORDER BY slot DESC, rowid DESC LIMIT ?2"
        ))?;
        let rows = st
            .query_map(params![routine, i64::try_from(limit).unwrap_or(i64::MAX)], run_of)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Whether `routine` has a run that is queued or running.
    pub fn rr_has_live(&self, routine: &str) -> Result<bool> {
        let c = self.db.locked();
        let n: i64 = c.query_row(
            "SELECT COUNT(*) FROM room_routine_runs WHERE routine = ?1 AND state IN ('queued', 'running')",
            [routine],
            |r| r.get(0),
        )?;
        Ok(n > 0)
    }

    /// Every run in `state`, oldest first.
    pub fn rr_in_state(&self, state: &str) -> Result<Vec<RoomRunRow>> {
        let c = self.db.locked();
        let mut st =
            c.prepare(&format!("SELECT {RUN_COLS} FROM room_routine_runs WHERE state = ?1 ORDER BY slot, rowid"))?;
        let rows = st.query_map([state], run_of)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The runs whose end the owner has not been told yet.
    pub fn rr_owed(&self) -> Result<Vec<RoomRunRow>> {
        let c = self.db.locked();
        let mut st =
            c.prepare(&format!("SELECT {RUN_COLS} FROM room_routine_runs WHERE owed_tell = 1 ORDER BY rowid"))?;
        let rows = st.query_map([], run_of)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn rr_told(&self, run: &str) -> Result<()> {
        let c = self.db.locked();
        c.execute("UPDATE room_routine_runs SET owed_tell = 0 WHERE id = ?1", [run])?;
        Ok(())
    }

    /// The start's compare-and-set: `queued -> running` by `agent`, only while the routine is not paused and its room is
    /// a room that is not deleted. The caller has checked, under the membership lock it still holds, that `agent` is seated
    /// and holds the role and that the room's people are the ones the turn was composed for. False: it does not start.
    pub fn rr_start(&self, run: &str, agent: &str) -> Result<bool> {
        let c = self.db.locked();
        Ok(c.execute(
            "UPDATE room_routine_runs SET state = 'running', agent = ?2, at = ?3
             WHERE id = ?1 AND state = 'queued' AND EXISTS (
                SELECT 1 FROM room_routines r JOIN bots b ON b.id = r.room
                WHERE r.id = room_routine_runs.routine AND r.paused = 0 AND b.deleted = 0)",
            params![run, agent, now_ms()],
        )? > 0)
    }

    /// The start's live check refused after the compare-and-set: `running -> queued`, to be composed again. `queued_at`: when it was
    /// first queued, which its time to start still counts from.
    pub fn rr_requeue(&self, run: &str, queued_at: i64) -> Result<bool> {
        let c = self.db.locked();
        Ok(c.execute(
            "UPDATE room_routine_runs SET state = 'queued', agent = NULL, at = ?2 WHERE id = ?1 AND state = 'running'",
            params![run, queued_at],
        )? > 0)
    }

    /// Moves a run from one of `from` to `to` (an end state), with its answer's entry and why. `owed_tell`: the owner is to
    /// be told. False when the run was not in `from` (someone else settled it first).
    pub fn rr_settle(
        &self,
        run: &str,
        from: &[&str],
        to: &str,
        entry: Option<&str>,
        detail: Option<&str>,
        owed_tell: bool,
    ) -> Result<bool> {
        let c = self.db.locked();
        let from = serde_json::to_string(from)?;
        Ok(c.execute(
            "UPDATE room_routine_runs SET state = ?3, entry = COALESCE(?4, entry), detail = ?5, owed_tell = ?6, at = ?7
             WHERE id = ?1 AND state IN (SELECT value FROM json_each(?2))",
            params![run, from, to, entry, detail, owed_tell, now_ms()],
        )? > 0)
    }

    /// A room's Stop: its routines' queued and running runs are stopped (the running turn is cancelled by the caller).
    pub fn rr_stop_room(&self, room: &str) -> Result<usize> {
        let c = self.db.locked();
        Ok(c.execute(
            "UPDATE room_routine_runs SET state = 'stopped', detail = 'Stopped in the room.', at = ?2
             WHERE state IN ('queued', 'running') AND routine IN (SELECT id FROM room_routines WHERE room = ?1)",
            params![room, now_ms()],
        )?)
    }

    /// The room message that carries run `run` as its routine stamp (`data.routine.run`), if one was written.
    pub fn rr_entry_of(&self, room: &str, run: &str) -> Option<String> {
        let c = self.db.locked();
        c.query_row(
            "SELECT id FROM entries WHERE bot_id = ?1 AND json_extract(data, '$.routine.run') = ?2 ORDER BY seq DESC LIMIT 1",
            params![room, run],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::BotConfig;
    use serde_json::json;

    fn store_with_room() -> Store {
        let s = Store::open(std::path::Path::new(":memory:")).unwrap();
        let room: BotConfig = serde_json::from_value(json!({"id": "room1", "kind": "group", "name": "Crew"})).unwrap();
        s.save_bot(&room).unwrap();
        s
    }

    fn routine(id: &str) -> RoomRoutineRow {
        RoomRoutineRow {
            id: id.into(),
            room: "room1".into(),
            role: "writer".into(),
            name: "Brief".into(),
            task: "Sum up the day".into(),
            trigger: json!({"type": "interval", "every": 3600}).to_string(),
            timeout_s: 600,
            paused: false,
            next_at: Some(1000),
            told_empty: false,
            created_at: 1,
        }
    }

    #[test]
    fn a_slot_fires_once_and_starts_once() {
        let s = store_with_room();
        s.rr_put(&routine("r1")).unwrap();
        let run = s.rr_fire("r1", 1000, Some(2000), "queued", None, false, false).unwrap().unwrap();
        assert_eq!(s.rr_fire("r1", 1000, Some(2000), "queued", None, false, false).unwrap(), None, "the same slot");
        assert_eq!(s.rr_get("r1").unwrap().unwrap().next_at, Some(2000));
        assert!(s.rr_start(&run, "bot-a").unwrap());
        assert!(!s.rr_start(&run, "bot-b").unwrap(), "a slot never starts twice");
        assert!(s.rr_requeue(&run, 1000).unwrap());
        assert!(s.rr_start(&run, "bot-b").unwrap(), "after a refused live check it may start again");
        assert!(s.rr_settle(&run, &["running"], "done", Some("e1"), None, false).unwrap());
        assert!(!s.rr_settle(&run, &["running"], "interrupted", None, None, true).unwrap(), "settled once");
        let row = s.rr_run(&run).unwrap().unwrap();
        assert_eq!(
            (row.state.as_str(), row.entry.as_deref(), row.agent.as_deref()),
            ("done", Some("e1"), Some("bot-b"))
        );
        assert_eq!(s.rr_owed().unwrap(), Vec::<RoomRunRow>::new());
    }

    #[test]
    fn nothing_starts_while_paused_or_after_the_room_is_deleted_and_the_rows_go_with_the_room() {
        let s = store_with_room();
        s.rr_put(&routine("r1")).unwrap();
        let a = s.rr_fire("r1", 1000, Some(2000), "queued", None, false, false).unwrap().unwrap();
        s.rr_pause("r1", true, None).unwrap();
        assert_eq!(s.rr_run(&a).unwrap().unwrap().state, "stopped", "pause stops what is queued in the same write");
        s.rr_pause("r1", false, Some(3000)).unwrap();
        let b = s.rr_fire("r1", 3000, Some(4000), "queued", None, false, false).unwrap().unwrap();
        s.delete_bot("room1").unwrap();
        assert!(!s.rr_start(&b, "bot-a").unwrap(), "a deleted room starts nothing");
        s.drop_room("room1").unwrap();
        assert!(s.rr_get("r1").unwrap().is_none() && s.rr_run(&b).unwrap().is_none(), "gone with the room");
    }

    #[test]
    fn a_rooms_stop_stops_queued_and_running_and_settling_after_it_does_nothing() {
        let s = store_with_room();
        s.rr_put(&routine("r1")).unwrap();
        s.rr_put(&routine("r2")).unwrap();
        let a = s.rr_fire("r1", 1000, None, "queued", None, false, false).unwrap().unwrap();
        let b = s.rr_fire("r2", 1000, None, "queued", None, false, false).unwrap().unwrap();
        assert!(s.rr_start(&b, "bot-a").unwrap());
        assert_eq!(s.rr_stop_room("room1").unwrap(), 2);
        assert!(!s.rr_settle(&b, &["running"], "done", None, None, false).unwrap());
        assert_eq!(s.rr_run(&a).unwrap().unwrap().state, "stopped");
        assert_eq!(s.rr_run(&b).unwrap().unwrap().state, "stopped");
    }
}
