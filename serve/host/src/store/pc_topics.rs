//! The topics of a person chat (multi-agent people, member Work; architect verdict 2026-12-03). A person chat is sealed
//! messages (`pc_messages`), not entries, so its topics live beside them: the owner's message that @'d an agent and the
//! agent's reply are filed under one topic of the contact, per contact epoch. A message no agent took part in has none.
//!
//! A message continues the contact's newest topic while that is going on (a run of an agent is still working in it, or its
//! last message is within the idle time); otherwise it starts one. The topic row is an ordinary `thread` topic with no
//! entries, so the owner's Work (which counts entries) never lists it. Titles are not read from it: a person's read
//! rebuilds them from the replies they are shown.

use super::topics::{make, resolve};
use super::{Store, now_ms};
use crate::LockExt;
use crate::chat::tasks::still_going;
use anyhow::Result;
use rusqlite::{OptionalExtension, params};

impl Store {
    /// The topic of the owner's message `msg_id` (sent at `at`) that started a run in chat `contact_id`, made on first use.
    /// A repeat of the same message answers the same topic.
    pub fn pc_topic_of_run(&self, contact_id: &str, epoch: i64, msg_id: &str, at: i64) -> Result<String> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        if let Some(t) = tx
            .query_row("SELECT topic FROM pc_topic_msgs WHERE msg_id = ?1", [msg_id], |r| r.get::<_, String>(0))
            .optional()?
        {
            return Ok(resolve(&tx, &t));
        }
        let newest: Option<(String, i64)> = tx
            .query_row(
                "SELECT topic, at FROM pc_topic_msgs WHERE contact_id = ?1 AND epoch = ?2 ORDER BY at DESC, rowid DESC
                 LIMIT 1",
                params![contact_id, epoch],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let working: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pc_agent_runs WHERE contact_id = ?1 AND epoch = ?2 AND state = 'running')",
            params![contact_id, epoch],
            |r| r.get(0),
        )?;
        let now = now_ms();
        let topic = match newest {
            Some((t, last)) if working || still_going(last, now) => resolve(&tx, &t),
            _ => make(&tx, "thread", None, "Chat", None, now)?,
        };
        tx.execute(
            "INSERT INTO pc_topic_msgs(msg_id, topic, contact_id, epoch, at) VALUES(?1, ?2, ?3, ?4, ?5)",
            params![msg_id, topic, contact_id, epoch, at],
        )?;
        tx.execute("UPDATE topics SET updated_at = MAX(updated_at, ?2) WHERE id = ?1", params![topic, now])?;
        tx.commit()?;
        Ok(topic)
    }

    /// Files `msg_id` (an agent's reply, sent at `at`) under the topic of the message `trigger` that started its run.
    /// Nothing happens when the trigger has no topic.
    pub fn pc_topic_follow(&self, trigger: &str, msg_id: &str, at: i64) -> Result<()> {
        let c = self.db.locked();
        c.execute(
            "INSERT OR IGNORE INTO pc_topic_msgs(msg_id, topic, contact_id, epoch, at)
             SELECT ?2, topic, contact_id, epoch, ?3 FROM pc_topic_msgs WHERE msg_id = ?1",
            params![trigger, msg_id, at],
        )?;
        Ok(())
    }

    /// The messages of chat `contact_id` in `epoch` that are in a topic, as `(topic root, msg id)`, oldest first.
    pub fn pc_topic_messages(&self, contact_id: &str, epoch: i64) -> Result<Vec<(String, String)>> {
        let c = self.db.locked();
        let mut st = c.prepare(
            "SELECT topic, msg_id FROM pc_topic_msgs WHERE contact_id = ?1 AND epoch = ?2 ORDER BY at, rowid",
        )?;
        let rows: Vec<(String, String)> = st
            .query_map(params![contact_id, epoch], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows.into_iter().map(|(t, m)| (resolve(&c, &t), m)).collect())
    }
}
