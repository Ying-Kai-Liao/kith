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
    pub pr_state: Option<String>,
    pub created_at: i64,
}

const GOAL_COLS: &str = "id, room, thread, topic, lead, title, project, state, progress_seq, quiet_n, waiting_on_kai, \
    asked_seq, outcome, created_at, updated_at";
const ITEM_COLS: &str = "id, goal, member, title, brief_hash, ask_ids, result, pr_ref, pr_head, pr_state, created_at";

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
}

impl Store {
    /// Writes a new goal. False when its thread already holds a live one (the unique index).
    pub fn team_goal_add(&self, g: &TeamGoal) -> Result<bool> {
        let c = self.db.locked();
        let n = c.execute(
            &format!("INSERT OR IGNORE INTO team_goals({GOAL_COLS}) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)"),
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
                g.updated_at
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
                "UPDATE team_goals SET state = ?3, outcome = COALESCE(?4, outcome), {PROGRESS}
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
            &format!("INSERT INTO team_items({ITEM_COLS}) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)"),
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
                i.created_at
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

    /// A goal's items, oldest first.
    pub fn team_items(&self, goal: &str) -> Result<Vec<TeamItem>> {
        let c = self.db.locked();
        items(&c, "WHERE goal = ?1 ORDER BY created_at, id", [goal])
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
        // No `origin_gen`: no person is ever shown a team notice (chat::room_turn).
        let id = format!("team-{}-{}-{}-{}", d.item, d.ask, d.kind, d.head);
        let (entry, added) = insert_entry_in(&tx, &id, d.lane, EntryKind::Notice, 0, d.data, now, None, None, false)?;
        ensure!(added, "the notice of this result is there already");
        let entry = match d.topic {
            Some(topic) => {
                let rev = next_rev(&tx)?;
                tx.execute("UPDATE entries SET topic_id = ?2, rev = ?3 WHERE id = ?1", params![entry.id, topic, rev])?;
                tx.query_row(&format!("SELECT {ENTRY_COLS} FROM entries WHERE id = ?1"), [&entry.id], row_entry)?
            }
            None => entry,
        };
        if let Some(result) = d.result {
            tx.execute("UPDATE team_items SET result = ?2 WHERE id = ?1", params![d.item, result])?;
        }
        tx.execute(&format!("UPDATE team_goals SET {PROGRESS} WHERE id = ?1"), params![d.goal, now])?;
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

fn delivered(c: &Connection, item: &str, ask: &str, kind: &str, head: &str) -> Result<bool> {
    Ok(c.query_row(
        "SELECT 1 FROM team_deliveries WHERE item = ?1 AND ask = ?2 AND kind = ?3 AND head = ?4",
        params![item, ask, kind, head],
        |_| Ok(()),
    )
    .optional()?
    .is_some())
}
