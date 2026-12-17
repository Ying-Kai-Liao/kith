//! The rows of team agents (designs/2026-12-08-team-agents T2-T5): goals, items and the delivered marks. Only `crate::team`
//! writes them. A goal is bound to one thread of a room; an item points at ordinary `kith ask` ids and its state is derived
//! from them, never stored. A delivery writes its notice entry and its mark in one transaction (T5).

use super::entries::{ENTRY_COLS, insert_entry_in, row_entry};
use super::model::{Entry, EntryKind, Lane};
use super::{Store, next_rev};
use crate::LockExt;
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;

/// Why a goal is stuck when its lead never started a turn for what it was told (the sweep, `team::sweep`).
pub const NOSTART_REASON: &str = "the lead didn't start";

/// A goal as stored. `thread` is the room thread (its root entry's id) the goal lives in, `topic` that thread's topic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamGoal {
    pub id: String,
    pub room: String,
    pub thread: String,
    pub topic: Option<String>,
    pub lead: String,
    pub title: String,
    pub project: Option<String>,
    /// `open`, `stuck`, `done`, `dropped` or `paused`.
    pub state: String,
    pub progress_seq: i64,
    pub quiet_n: i64,
    pub waiting_on_kai: bool,
    /// The seq of the lead's question while `waiting_on_kai`: Kai's next line after it ends the wait.
    pub asked_seq: i64,
    pub outcome: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    /// The newest seq of the goal thread when the lead's last turn started: a team notice or a line of Kai's above it is one
    /// the lead has not seen (T5). Written by the turn's start, never by the sweep.
    pub lead_seen_seq: i64,
    /// Why the goal is `stuck` when it is not the quiet bound (G4's churn). The hook for the apps' "your turn".
    pub stuck_reason: Option<String>,
    /// The items opened before this ms do not count towards G4 (a reopened goal starts its hour again).
    pub churn_from: i64,
}

/// An item as stored: what the host alone writes (the ask ids, the result line, the P2 PR columns).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamItem {
    pub id: String,
    pub goal: String,
    pub member: String,
    pub title: String,
    pub brief_hash: String,
    /// The item's asks, the newest last.
    pub asks: Vec<String>,
    pub result: Option<String>,
    pub pr_ref: Option<String>,
    pub pr_head: Option<String>,
    /// `open`, `merged` or `closed` as the last read said, none before the first read (T4: `red` is derived from the checks).
    pub pr_state: Option<String>,
    /// The checks of that read: `pass`, `pending`, `none`, or `fail:<names>`.
    pub pr_checks: Option<String>,
    /// When the PR was last read, or tried (ms): the 10-minute spacing survives a restart.
    pub pr_checked_at: Option<i64>,
    /// When its head or checks last changed, or it was tracked (ms): the stall clock.
    pub pr_changed_at: Option<i64>,
    /// When a read first found it missing (ms), cleared by a read that finds it.
    pub pr_missing_since: Option<i64>,
    /// Why the last read of the PR failed, cleared by a read that worked.
    pub pr_error: Option<String>,
    pub created_at: i64,
}

impl TeamItem {
    /// A tracked PR that nobody has resolved: the goal is not quiet while one is open (T6.3).
    pub fn pr_in_flight(&self) -> bool {
        self.pr_ref.is_some() && !matches!(self.pr_state.as_deref(), Some("merged" | "closed"))
    }

    /// T4: the PR's state as the lead is shown it. `PR red` is an open PR whose checks failed.
    pub fn pr_label(&self) -> Option<&'static str> {
        self.pr_ref.as_ref()?;
        Some(match (self.pr_state.as_deref(), self.pr_checks.as_deref()) {
            (Some("merged"), _) => "PR merged",
            (Some("closed"), _) => "PR closed",
            (_, Some(c)) if c.starts_with("fail") => "PR red",
            _ => "PR open",
        })
    }
}

/// What one read of a tracked PR leaves on its item (T6.2), written with the delivery it caused, if any.
pub struct PrSeen<'a> {
    pub state: &'a str,
    pub head: &'a str,
    pub checks: &'a str,
    pub changed_at: i64,
    /// When the read was made.
    pub at: i64,
}

const GOAL_COLS: &str = "id, room, thread, topic, lead, title, project, state, progress_seq, quiet_n, waiting_on_kai, \
    asked_seq, outcome, created_at, updated_at, lead_seen_seq, stuck_reason, churn_from";
const ITEM_COLS: &str = "id, goal, member, title, brief_hash, ask_ids, result, pr_ref, pr_head, pr_state, created_at, pr_checks, pr_checked_at, pr_changed_at, pr_missing_since, pr_error";

fn goal_row(r: &Row<'_>) -> rusqlite::Result<TeamGoal> {
    Ok(TeamGoal {
        id: r.get(0)?,
        room: r.get(1)?,
        thread: r.get(2)?,
        topic: r.get(3)?,
        lead: r.get(4)?,
        title: r.get(5)?,
        project: r.get(6)?,
        state: r.get(7)?,
        progress_seq: r.get(8)?,
        quiet_n: r.get(9)?,
        waiting_on_kai: r.get::<_, i64>(10)? != 0,
        asked_seq: r.get(11)?,
        outcome: r.get(12)?,
        created_at: r.get(13)?,
        updated_at: r.get(14)?,
        lead_seen_seq: r.get(15)?,
        stuck_reason: r.get(16)?,
        churn_from: r.get(17)?,
    })
}

fn item_row(r: &Row<'_>) -> rusqlite::Result<TeamItem> {
    let asks: String = r.get(5)?;
    Ok(TeamItem {
        id: r.get(0)?,
        goal: r.get(1)?,
        member: r.get(2)?,
        title: r.get(3)?,
        brief_hash: r.get(4)?,
        asks: serde_json::from_str(&asks).unwrap_or_default(),
        result: r.get(6)?,
        pr_ref: r.get(7)?,
        pr_head: r.get(8)?,
        pr_state: r.get(9)?,
        created_at: r.get(10)?,
        pr_checks: r.get(11)?,
        pr_checked_at: r.get(12)?,
        pr_changed_at: r.get(13)?,
        pr_missing_since: r.get(14)?,
        pr_error: r.get(15)?,
    })
}

fn goals(c: &Connection, tail: &str, args: impl rusqlite::Params) -> Result<Vec<TeamGoal>> {
    let mut st = c.prepare(&format!("SELECT {GOAL_COLS} FROM team_goals {tail}"))?;
    Ok(st.query_map(args, goal_row)?.collect::<rusqlite::Result<_>>()?)
}

fn items(c: &Connection, tail: &str, args: impl rusqlite::Params) -> Result<Vec<TeamItem>> {
    let mut st = c.prepare(&format!("SELECT {ITEM_COLS} FROM team_items {tail}"))?;
    Ok(st.query_map(args, item_row)?.collect::<rusqlite::Result<_>>()?)
}

/// Every write of a goal that counts as progress (T6.4): the sequence moves and the quiet count starts again.
const PROGRESS: &str = "progress_seq = progress_seq + 1, quiet_n = 0, updated_at = ?2";

/// What a delivery posts and marks (T5): the result `(item, ask, kind, head)` and the notice that tells the lead.
pub struct Delivery<'a> {
    pub goal: &'a str,
    pub item: &'a str,
    pub ask: &'a str,
    pub kind: &'a str,
    /// The PR head the result is for (P2), else empty.
    pub head: &'a str,
    pub lane: &'a Lane,
    /// The topic root the notice belongs to, when the lane's own rule would not pick it.
    pub topic: Option<&'a str>,
    pub data: &'a Value,
    /// The item's result line, kept for `show`.
    pub result: Option<&'a str>,
    /// A PR result (P2): what the read leaves on the item row, in the same transaction as the notice and the mark.
    pub pr: Option<&'a PrSeen<'a>>,
}

impl Store {
    /// Writes a new goal. False when its thread already holds a live one (the unique index). Refused unless `g.lead` still
    /// leads the room, read under the same connection lock as the insert: `save_bot` refuses a lead change while the room
    /// has a live goal under that lock too, so a lead taken out of the room never leaves a live goal behind (S6).
    pub fn team_goal_add(&self, g: &TeamGoal) -> Result<bool> {
        let c = self.db.locked();
        let lead = super::bots::stored_lead(&c, &g.room)?;
        ensure!(lead.as_deref() == Some(g.lead.as_str()), "not authorized");
        let n = c.execute(
            &format!("INSERT OR IGNORE INTO team_goals({GOAL_COLS}) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18)"),
            params![
                g.id,
                g.room,
                g.thread,
                g.topic,
                g.lead,
                g.title,
                g.project,
                g.state,
                g.progress_seq,
                g.quiet_n,
                g.waiting_on_kai,
                g.asked_seq,
                g.outcome,
                g.created_at,
                g.updated_at,
                g.lead_seen_seq,
                g.stuck_reason,
                g.churn_from
            ],
        )?;
        Ok(n == 1)
    }

    pub fn team_goal(&self, id: &str) -> Option<TeamGoal> {
        let c = self.db.locked();
        goals(&c, "WHERE id = ?1", [id]).ok()?.pop()
    }

    /// The live goal of a room's thread.
    pub fn team_goal_in(&self, room: &str, thread: &str) -> Option<TeamGoal> {
        let c = self.db.locked();
        goals(&c, "WHERE room = ?1 AND thread = ?2 AND state IN ('open', 'stuck', 'paused')", [room, thread])
            .ok()?
            .pop()
    }

    /// Every goal that still takes work, oldest first: what the delivery pass reads.
    pub fn team_goals_live(&self) -> Result<Vec<TeamGoal>> {
        let c = self.db.locked();
        goals(&c, "WHERE state IN ('open', 'stuck', 'paused') ORDER BY created_at, id", [])
    }

    /// Moves a goal from one of `from` to `to`; false when it was in none of them (a Stop that landed first, a done twice).
    /// A state change is progress.
    pub fn team_goal_move(&self, id: &str, from: &[&str], to: &str, outcome: Option<&str>, now: i64) -> Result<bool> {
        let c = self.db.locked();
        let list = from.iter().map(|s| format!("'{s}'")).collect::<Vec<_>>().join(", ");
        let n = c.execute(
            &format!(
                "UPDATE team_goals SET state = ?3, outcome = COALESCE(?4, outcome),
                        stuck_reason = CASE WHEN ?3 = 'open' THEN NULL ELSE stuck_reason END, {PROGRESS}
                 WHERE id = ?1 AND state IN ({list})"
            ),
            params![id, now, to, outcome],
        )?;
        Ok(n == 1)
    }

    /// Counts a write of the goal as progress (T6.4).
    pub fn team_goal_progress(&self, id: &str, now: i64) -> Result<()> {
        let c = self.db.locked();
        c.execute(&format!("UPDATE team_goals SET {PROGRESS} WHERE id = ?1"), params![id, now])?;
        Ok(())
    }

    /// Sets or clears "waiting on Kai"; asking is progress, Kai's answer clears it.
    pub fn team_goal_waiting(&self, id: &str, waiting: bool, asked_seq: i64, now: i64) -> Result<()> {
        let c = self.db.locked();
        c.execute(
            &format!("UPDATE team_goals SET waiting_on_kai = ?3, asked_seq = ?4, {PROGRESS} WHERE id = ?1"),
            params![id, now, waiting, asked_seq],
        )?;
        Ok(())
    }

    /// Writes an item and its first ask in one transaction, after the ask was started (T3).
    pub fn team_item_add(&self, i: &TeamItem, now: i64) -> Result<()> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        tx.execute(
            &format!(
                "INSERT INTO team_items({ITEM_COLS}) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)"
            ),
            params![
                i.id,
                i.goal,
                i.member,
                i.title,
                i.brief_hash,
                serde_json::to_string(&i.asks)?,
                i.result,
                i.pr_ref,
                i.pr_head,
                i.pr_state,
                i.created_at,
                i.pr_checks,
                i.pr_checked_at,
                i.pr_changed_at,
                i.pr_missing_since,
                i.pr_error
            ],
        )?;
        tx.execute(&format!("UPDATE team_goals SET {PROGRESS} WHERE id = ?1"), params![i.goal, now])?;
        tx.commit()?;
        Ok(())
    }

    /// Adds a new ask to an item (`teamMore`), the newest last, and counts it as progress.
    pub fn team_item_more(&self, item: &str, ask: &str, now: i64) -> Result<()> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        let row = items(&tx, "WHERE id = ?1", [item])?.pop();
        let row = row.ok_or_else(|| anyhow::anyhow!("no such item"))?;
        let mut asks = row.asks;
        asks.push(ask.to_owned());
        tx.execute("UPDATE team_items SET ask_ids = ?2 WHERE id = ?1", params![item, serde_json::to_string(&asks)?])?;
        tx.execute(&format!("UPDATE team_goals SET {PROGRESS} WHERE id = ?1"), params![row.goal, now])?;
        tx.commit()?;
        Ok(())
    }

    pub fn team_item(&self, id: &str) -> Option<TeamItem> {
        let c = self.db.locked();
        items(&c, "WHERE id = ?1", [id]).ok()?.pop()
    }

    /// A goal's items, oldest first. Items handed in the same ms keep hand order: the ids are random, so ordering by id
    /// would not be hand order, and the lead's first ask must be the first item.
    pub fn team_items(&self, goal: &str) -> Result<Vec<TeamItem>> {
        let c = self.db.locked();
        items(&c, "WHERE goal = ?1 ORDER BY created_at, rowid", [goal])
    }

    /// Whether any result of `ask` was delivered or set aside (a drop marks `ended` without a notice).
    pub fn team_ask_done(&self, item: &str, ask: &str) -> bool {
        let c = self.db.locked();
        c.query_row("SELECT 1 FROM team_deliveries WHERE item = ?1 AND ask = ?2", params![item, ask], |_| Ok(()))
            .optional()
            .ok()
            .flatten()
            .is_some()
    }

    /// Sets a result aside without a notice (the lead dropped the item itself, so it needs no telling).
    pub fn team_mark(&self, item: &str, ask: &str, kind: &str, now: i64) -> Result<()> {
        let c = self.db.locked();
        c.execute(
            "INSERT OR IGNORE INTO team_deliveries(item, ask, kind, head, at) VALUES(?1, ?2, ?3, '', ?4)",
            params![item, ask, kind, now],
        )?;
        Ok(())
    }

    /// Posts the notice of a result and marks it delivered, in one transaction (T5): either both are there or neither. A
    /// result already marked posts nothing (`None`). The caller holds the membership lock and has checked the room has no
    /// person in it, so a join cannot land between that check and this write.
    pub fn team_deliver(&self, d: &Delivery<'_>, now: i64) -> Result<Option<Entry>> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        if delivered(&tx, d.item, d.ask, d.kind, d.head)? {
            return Ok(None);
        }
        tx.execute(
            "INSERT INTO team_deliveries(item, ask, kind, head, at) VALUES(?1, ?2, ?3, ?4, ?5)",
            params![d.item, d.ask, d.kind, d.head, now],
        )?;
        let id = format!("team-{}-{}-{}-{}", d.item, d.ask, d.kind, d.head);
        let entry = notice_in(&tx, &id, d.lane, d.topic, d.data, now)?;
        if let Some(result) = d.result {
            tx.execute("UPDATE team_items SET result = ?2 WHERE id = ?1", params![d.item, result])?;
        }
        if let Some(seen) = d.pr {
            write_seen(&tx, d.item, seen)?;
        }
        tx.execute(&format!("UPDATE team_goals SET {PROGRESS} WHERE id = ?1"), params![d.goal, now])?;
        tx.commit()?;
        Ok(Some(entry))
    }

    /// T3 `track`: attaches a PR to an item, in the goal's progress. The same PR again changes nothing (`false`), unless it was
    /// merged or closed: then it is read again from the start (a closed PR that was reopened). Another PR replaces it with a fresh
    /// head, state and checks, so the new PR's keys `(item, PR, kind, head)` start empty. (Coming back to a PR the item had before
    /// finds its old marks: what was told for it is not told twice, and a notice id is never reused.)
    pub fn team_item_track(&self, item: &str, pr: &str, now: i64) -> Result<bool> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        let row = items(&tx, "WHERE id = ?1", [item])?.pop().ok_or_else(|| anyhow::anyhow!("no such item"))?;
        let same = row.pr_ref.as_deref() == Some(pr);
        if same && !matches!(row.pr_state.as_deref(), Some("merged" | "closed")) {
            return Ok(false);
        }
        tx.execute(
            "UPDATE team_items SET pr_ref = ?2, pr_head = NULL, pr_state = NULL, pr_checks = NULL, pr_checked_at = NULL,
                pr_changed_at = ?3, pr_missing_since = NULL, pr_error = NULL WHERE id = ?1",
            params![item, pr, now],
        )?;
        tx.execute(&format!("UPDATE team_goals SET {PROGRESS} WHERE id = ?1"), params![row.goal, now])?;
        tx.commit()?;
        Ok(true)
    }

    /// A dropped item reads no more PRs.
    pub fn team_item_untrack(&self, item: &str) -> Result<()> {
        let c = self.db.locked();
        c.execute(
            "UPDATE team_items SET pr_ref = NULL, pr_head = NULL, pr_state = NULL, pr_checks = NULL, pr_checked_at = NULL,
                pr_changed_at = NULL, pr_missing_since = NULL, pr_error = NULL WHERE id = ?1",
            [item],
        )?;
        Ok(())
    }

    /// A read made at `at` failed with `error` (or, with `missing`, found no PR): the read time moves forward, never back, so a
    /// slow read cannot undo a newer one, and the error is kept for the stall notice.
    pub fn team_pr_failed(&self, item: &str, error: &str, missing: bool, at: i64) -> Result<()> {
        let c = self.db.locked();
        c.execute(
            "UPDATE team_items SET pr_checked_at = MAX(COALESCE(pr_checked_at, 0), ?2), pr_error = ?3,
                pr_missing_since = CASE WHEN ?4 THEN COALESCE(pr_missing_since, ?2) ELSE pr_missing_since END
             WHERE id = ?1",
            params![item, at, error, missing],
        )?;
        Ok(())
    }

    /// What a read that told the lead nothing leaves on the item (a read that found the PR clears its missing mark).
    pub fn team_pr_seen(&self, item: &str, seen: &PrSeen<'_>) -> Result<()> {
        let c = self.db.locked();
        write_seen(&c, item, seen)
    }

    /// Whether the item's newest ask was ended or dropped (its member left the room, or the lead dropped it): such an item
    /// reads no PR (T6.2).
    pub fn team_item_ended(&self, item: &TeamItem) -> bool {
        let Some(ask) = item.asks.last() else { return false };
        let c = self.db.locked();
        c.query_row(
            "SELECT 1 FROM team_deliveries WHERE item = ?1 AND ask = ?2 AND kind IN ('ended', 'dropped')",
            params![item.id, ask],
            |_| Ok(()),
        )
        .optional()
        .ok()
        .flatten()
        .is_some()
    }

    /// Moves an item's PR times into the past by these many ms (the tests' clock).
    #[cfg(test)]
    pub fn team_pr_backdate(&self, item: &str, checked: i64, changed: i64, missing: i64) {
        let c = self.db.locked();
        c.execute(
            "UPDATE team_items SET pr_checked_at = pr_checked_at - ?2, pr_changed_at = pr_changed_at - ?3,
                pr_missing_since = pr_missing_since - ?4 WHERE id = ?1",
            params![item, checked, changed, missing],
        )
        .unwrap();
    }

    /// Whether the result `(item, ask, kind, head)` was delivered.
    pub fn team_delivered(&self, item: &str, ask: &str, kind: &str, head: &str) -> bool {
        let c = self.db.locked();
        delivered(&c, item, ask, kind, head).unwrap_or(false)
    }

    /// The newest seq of a goal's thread, with the goal's `progress_seq`: what a pass reads first.
    pub fn team_snapshot(&self, goal: &TeamGoal) -> Snapshot {
        let c = self.db.locked();
        let progress_seq = c
            .query_row("SELECT progress_seq FROM team_goals WHERE id = ?1", [&goal.id], |r| r.get(0))
            .unwrap_or(goal.progress_seq);
        Snapshot { progress_seq, thread_seq: thread_seq(&c, &goal.room, &goal.thread) }
    }

    /// The lead's turn started: everything in the goal thread so far is seen (T5). Never moves back.
    /// A goal stuck as "the lead didn't start" is open again: it started, only late. Any other reason is Kai's to clear.
    pub fn team_lead_seen(&self, goal: &str) -> Result<()> {
        let c = self.db.locked();
        c.execute(
            "UPDATE team_goals SET lead_seen_seq = MAX(lead_seen_seq, COALESCE(
                (SELECT MAX(seq) FROM entries WHERE entries.bot_id = team_goals.room AND entries.thread_id = team_goals.thread), 0)),
                state = CASE WHEN state = 'stuck' AND stuck_reason = ?2 THEN 'open' ELSE state END,
                progress_seq = progress_seq + CASE WHEN state = 'stuck' AND stuck_reason = ?2 THEN 1 ELSE 0 END,
                stuck_reason = CASE WHEN state = 'stuck' AND stuck_reason = ?2 THEN NULL ELSE stuck_reason END
             WHERE id = ?1",
            params![goal, NOSTART_REASON],
        )?;
        Ok(())
    }

    /// The team notices and Kai's lines of a goal's thread above `after`, oldest first: what the lead has not seen. A line is
    /// Kai's when no `sender` is on it (an outside bot's ask carries one, `scope::owner_trigger`'s test).
    pub fn team_unseen(&self, room: &str, thread: &str, after: i64) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries
             WHERE bot_id = ?1 AND thread_id = ?2 AND seq > ?3
               AND ((kind = 'notice' AND json_extract(data, '$.team') IS NOT NULL
                     AND COALESCE(json_extract(data, '$.team.cause'), '') <> 'stuck')
                    OR (kind = 'user' AND json_extract(data, '$.sender') IS NULL))
             ORDER BY seq"
        ))?;
        Ok(st.query_map(params![room, thread, after], row_entry)?.collect::<rusqlite::Result<_>>()?)
    }

    /// Whether a card of the goal is open: one a run of its items asked, or one in its thread.
    pub fn team_card_open(&self, goal: &TeamGoal, asks: &[String]) -> bool {
        self.team_cards(goal, asks, "state IN ('pending','live','parked')", None)
    }

    /// Whether a card of the goal was answered after `since` ms.
    pub fn team_card_answered(&self, goal: &TeamGoal, asks: &[String], since: i64) -> bool {
        self.team_cards(goal, asks, "answered_at > ?3 AND state NOT IN ('pending','live','parked')", Some(since))
    }

    fn team_cards(&self, goal: &TeamGoal, asks: &[String], cond: &str, since: Option<i64>) -> bool {
        let c = self.db.locked();
        let list = asks.iter().map(|a| format!("'{}'", a.replace('\'', "''"))).collect::<Vec<_>>().join(",");
        let sql = format!(
            "SELECT 1 FROM cards WHERE {cond} AND (reply_to IN ({list}) OR entry_id IN
                (SELECT id FROM entries WHERE bot_id = ?1 AND thread_id = ?2)) LIMIT 1"
        );
        let found = if let Some(since) = since {
            c.query_row(&sql, params![goal.room, goal.thread, since], |_| Ok(())).optional()
        } else {
            c.query_row(&sql, params![goal.room, goal.thread], |_| Ok(())).optional()
        };
        found.ok().flatten().is_some()
    }

    /// How many items of the goal were opened since `since` ms (G4).
    pub fn team_items_since(&self, goal: &str, since: i64) -> i64 {
        let c = self.db.locked();
        c.query_row("SELECT COUNT(*) FROM team_items WHERE goal = ?1 AND created_at > ?2", params![goal, since], |r| {
            r.get(0)
        })
        .unwrap_or(0)
    }

    /// A person joined the room: an open or stuck goal pauses (T8). The state moves and the quiet count stays, so the goal
    /// comes back where it was.
    pub fn team_goal_pause(&self, id: &str, now: i64) -> Result<bool> {
        let c = self.db.locked();
        let n = c.execute(
            "UPDATE team_goals SET state = 'paused', progress_seq = progress_seq + 1, updated_at = ?2
             WHERE id = ?1 AND state IN ('open', 'stuck')",
            params![id, now],
        )?;
        Ok(n == 1)
    }

    /// The room is the owner's again: a paused goal is open. Its `quiet_n` is kept (a goal that was stuck is stuck at its next
    /// quiet moment without more wakes).
    pub fn team_goal_resume(&self, id: &str, now: i64) -> Result<bool> {
        let c = self.db.locked();
        let n = c.execute(
            "UPDATE team_goals SET state = CASE WHEN stuck_reason IS NULL THEN 'open' ELSE 'stuck' END,
                progress_seq = progress_seq + 1, updated_at = ?2
             WHERE id = ?1 AND state = 'paused'",
            params![id, now],
        )?;
        Ok(n == 1)
    }

    /// A line of Kai's in the goal thread (T6.4): progress, the wait on him ends, and a stuck goal is open again with its
    /// churn count started over. A paused goal stays paused.
    pub fn team_goal_kai_line(&self, id: &str, now: i64) -> Result<()> {
        let c = self.db.locked();
        c.execute(
            "UPDATE team_goals SET waiting_on_kai = 0, progress_seq = progress_seq + 1, quiet_n = 0, updated_at = ?2,
                churn_from = CASE WHEN state = 'stuck' THEN ?2 ELSE churn_from END,
                stuck_reason = CASE WHEN state = 'stuck' THEN NULL ELSE stuck_reason END,
                state = CASE WHEN state = 'stuck' THEN 'open' ELSE state END
             WHERE id = ?1 AND state IN ('open', 'stuck', 'paused')",
            params![id, now],
        )?;
        Ok(())
    }

    /// T6.3 + T6.4: the quiet wake. In one transaction, only while the goal is still `open` and neither its `progress_seq` nor
    /// its thread's newest seq moved since `seen` was read: the notice (its id carries the stretch and the count, so a restart
    /// cannot post it twice) and `quiet_n + 1`. `None` when any of it moved. The caller holds the goal lock and the membership
    /// lock, and has checked the room has no person.
    pub fn team_quiet_wake(&self, goal: &TeamGoal, seen: Snapshot, wake: &Wake<'_>, now: i64) -> Result<Option<Entry>> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        if !still(&tx, goal, seen)? {
            return Ok(None);
        }
        let entry = notice_in(&tx, &wake.id, wake.lane, wake.topic, wake.data, now)?;
        tx.execute(
            "UPDATE team_goals SET quiet_n = quiet_n + 1, updated_at = ?2 WHERE id = ?1",
            params![goal.id, now],
        )?;
        tx.commit()?;
        Ok(Some(entry))
    }

    /// T6.5 / G4: the goal is `stuck` with one notice, under the same compare-and-set as the wake. `reason` is none for the
    /// quiet bound. No progress: the stretch's count stays.
    pub fn team_goal_stuck(
        &self,
        goal: &TeamGoal,
        seen: Snapshot,
        reason: Option<&str>,
        wake: &Wake<'_>,
        now: i64,
    ) -> Result<Option<Entry>> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        if !still(&tx, goal, seen)? {
            return Ok(None);
        }
        let entry = notice_in(&tx, &wake.id, wake.lane, wake.topic, wake.data, now)?;
        tx.execute(
            "UPDATE team_goals SET state = 'stuck', stuck_reason = ?3, updated_at = ?2 WHERE id = ?1",
            params![goal.id, now, reason],
        )?;
        tx.commit()?;
        Ok(Some(entry))
    }

    /// The thread root and topic a room message sits in: the message's own thread, else (a main-lane line) the thread it
    /// roots, whose topic is the message's own. Makes the thread's topic row when the message has none, as a room thread is
    /// made today (`room_topics`). `None` when the message is not in `room`.
    pub fn team_thread_of(&self, room: &str, message: &str, now: i64) -> Result<Option<(String, String)>> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        let Some(m) = tx
            .query_row(
                "SELECT thread_id, topic_id FROM entries WHERE id = ?1 AND bot_id = ?2",
                params![message, room],
                |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?)),
            )
            .optional()?
        else {
            return Ok(None);
        };
        let thread = m.0.unwrap_or_else(|| message.to_owned());
        let existing = super::topics::thread_topic_in(&tx, room, &thread);
        let topic = match existing.or(m.1.map(|t| super::topics::resolve(&tx, &t))) {
            Some(t) => t,
            None => super::topics::make(&tx, "thread", None, "Chat", None, now)?,
        };
        tx.execute(
            "INSERT OR IGNORE INTO thread_topics(bot, thread, topic) VALUES(?1, ?2, ?3)",
            params![room, thread, topic],
        )?;
        let topic = super::topics::thread_topic_in(&tx, room, &thread).unwrap_or(topic);
        tx.commit()?;
        Ok(Some((thread, topic)))
    }

    /// The lines Kai wrote in a goal's thread after `after_seq`, oldest first: what `teamShow` hands the lead, `(seq, text)`.
    pub fn team_kai_lines(&self, room: &str, thread: &str, after_seq: i64) -> Result<Vec<(i64, String)>> {
        let c = self.db.locked();
        let mut st = c.prepare(
            "SELECT seq, json_extract(data, '$.text') FROM entries
             WHERE bot_id = ?1 AND thread_id = ?2 AND kind = 'user' AND seq > ?3
             ORDER BY seq",
        )?;
        let rows =
            st.query_map(params![room, thread, after_seq], |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?)))?;
        Ok(rows.flatten().filter_map(|(seq, text)| Some((seq, text?))).collect())
    }

    /// The seq of the newest line in a goal's thread of `kind` (`user`: Kai's; `agent` with `author`: that member's), 0 when none.
    pub fn team_newest_seq(&self, room: &str, thread: &str, kind: &str, author: Option<&str>) -> i64 {
        let c = self.db.locked();
        c.query_row(
            "SELECT COALESCE(MAX(seq), 0) FROM entries WHERE bot_id = ?1 AND thread_id = ?2 AND kind = ?3
               AND (?4 IS NULL OR json_extract(data, '$.author') = ?4)",
            params![room, thread, kind, author],
            |r| r.get(0),
        )
        .unwrap_or(0)
    }
}

/// A team notice in a goal's thread: no `origin_gen`, so no person is ever shown it (`chat::room_turn`). Its id is the key of the
/// result or the wake it tells, so the same one cannot be posted twice.
fn notice_in(tx: &Connection, id: &str, lane: &Lane, topic: Option<&str>, data: &Value, now: i64) -> Result<Entry> {
    let (entry, added) = insert_entry_in(tx, id, lane, EntryKind::Notice, 0, data, now, None, None, false)?;
    ensure!(added, "the notice of this result is there already");
    Ok(match topic {
        Some(topic) => {
            let rev = next_rev(tx)?;
            tx.execute("UPDATE entries SET topic_id = ?2, rev = ?3 WHERE id = ?1", params![entry.id, topic, rev])?;
            tx.query_row(&format!("SELECT {ENTRY_COLS} FROM entries WHERE id = ?1"), [&entry.id], row_entry)?
        }
        None => entry,
    })
}

fn thread_seq(c: &Connection, room: &str, thread: &str) -> i64 {
    c.query_row(
        "SELECT COALESCE(MAX(seq), 0) FROM entries WHERE bot_id = ?1 AND thread_id = ?2",
        params![room, thread],
        |r| r.get(0),
    )
    .unwrap_or(0)
}

/// What a quiet wake or a stuck mark is made against (T6.4): the goal's `progress_seq` and the newest entry seq of its thread,
/// read at the start of the pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub progress_seq: i64,
    pub thread_seq: i64,
}

/// The notice the sweep posts with a change of the goal (a quiet wake, `stuck`): its id is the idempotency key.
pub struct Wake<'a> {
    pub id: String,
    pub lane: &'a Lane,
    pub topic: Option<&'a str>,
    pub data: &'a Value,
}

/// The goal is still `open` and nothing moved since `seen`.
fn still(c: &Connection, goal: &TeamGoal, seen: Snapshot) -> Result<bool> {
    let row: Option<(String, i64)> = c
        .query_row("SELECT state, progress_seq FROM team_goals WHERE id = ?1", [&goal.id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?;
    Ok(row.is_some_and(|(state, progress)| {
        state == "open" && progress == seen.progress_seq && thread_seq(c, &goal.room, &goal.thread) == seen.thread_seq
    }))
}

fn write_seen(c: &Connection, item: &str, seen: &PrSeen<'_>) -> Result<()> {
    c.execute(
        "UPDATE team_items SET pr_state = ?2, pr_head = ?3, pr_checks = ?4, pr_changed_at = ?5, pr_missing_since = NULL,
            pr_error = NULL, pr_checked_at = MAX(COALESCE(pr_checked_at, 0), ?6) WHERE id = ?1",
        params![item, seen.state, seen.head, seen.checks, seen.changed_at, seen.at],
    )?;
    Ok(())
}

fn delivered(c: &Connection, item: &str, ask: &str, kind: &str, head: &str) -> Result<bool> {
    Ok(c.query_row(
        "SELECT 1 FROM team_deliveries WHERE item = ?1 AND ask = ?2 AND kind = ?3 AND head = ?4",
        params![item, ask, kind, head],
        |_| Ok(()),
    )
    .optional()?
    .is_some())
}

#[cfg(test)]
mod order_tests {
    use super::*;
    use crate::store::tests::temp_store;

    fn item(id: &str, created_at: i64) -> TeamItem {
        TeamItem {
            id: id.into(),
            goal: "g".into(),
            member: "coder".into(),
            title: id.into(),
            brief_hash: "h".into(),
            asks: vec![],
            result: None,
            pr_ref: None,
            pr_head: None,
            pr_state: None,
            pr_checks: None,
            pr_checked_at: None,
            pr_changed_at: None,
            pr_missing_since: None,
            pr_error: None,
            created_at,
        }
    }

    /// Items handed in one ms come back in hand order, even when their random ids sort the other way.
    #[test]
    fn same_ms_items_keep_hand_order() {
        let store = temp_store();
        for id in ["izzz", "iaaa", "immm"] {
            store.team_item_add(&item(id, 5000), 5000).unwrap();
        }
        let ids: Vec<String> = store.team_items("g").unwrap().into_iter().map(|i| i.id).collect();
        assert_eq!(ids, ["izzz", "iaaa", "immm"]);
    }
}
