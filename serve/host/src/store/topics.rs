//! Topics (designs/2026-11-29-work-topics, v52): the records the owner's Work page is made of. Which topic an entry
//! belongs to is `entries.topic_id`, set on insert by [`super::topic_assign`]; which topic a thread is in is
//! `thread_topics`. A merge is an alias (`merged_into`, one hop); entries are never re-pointed.

#![cfg_attr(not(test), allow(dead_code, reason = "the reads package (workItems) and the namer use the readers"))]

use super::{Store, now_ms};
use crate::LockExt;
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, params};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Topic {
    pub id: String,
    /// `thread`, `pr`, `schedule` or `small`.
    pub kind: String,
    pub title: String,
    /// Where the title came from, strongest first: `owner`, `summary`, `agent`, `prompt`, `fallback`.
    pub title_src: String,
    pub project: Option<String>,
    /// `pr:<repo>#<n>` or `job:<agent>:<job>`; a thread topic has none.
    pub key: Option<String>,
    pub merged_into: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

const COLS: &str = "id, kind, title, title_src, project, key, merged_into, created_at, updated_at";

fn row_topic(r: &rusqlite::Row) -> rusqlite::Result<Topic> {
    Ok(Topic {
        id: r.get(0)?,
        kind: r.get(1)?,
        title: r.get(2)?,
        title_src: r.get(3)?,
        project: r.get(4)?,
        key: r.get(5)?,
        merged_into: r.get(6)?,
        created_at: r.get(7)?,
        updated_at: r.get(8)?,
    })
}

/// The topic `id` stands for: itself, or the one it was merged into (aliases are one hop deep).
pub(super) fn resolve(c: &Connection, id: &str) -> String {
    let into: Option<String> = c
        .query_row("SELECT merged_into FROM topics WHERE id = ?1", [id], |r| r.get(0))
        .optional()
        .ok()
        .flatten()
        .flatten();
    into.unwrap_or_else(|| id.to_owned())
}

/// Makes a topic. With a `key`, the same key is one topic however many inserts race for it (the unique key decides);
/// the answer is that topic's root.
pub(super) fn make(
    c: &Connection,
    kind: &str,
    key: Option<&str>,
    title: &str,
    project: Option<&str>,
    now: i64,
) -> Result<String> {
    let id = uuid::Uuid::new_v4().to_string();
    c.execute(
        "INSERT OR IGNORE INTO topics(id, kind, title, title_src, project, key, created_at, updated_at)
         VALUES(?1, ?2, ?3, 'fallback', ?4, ?5, ?6, ?6)",
        params![id, kind, title, project, key, now],
    )?;
    let Some(key) = key else { return Ok(id) };
    let found: String = c.query_row("SELECT id FROM topics WHERE key = ?1", [key], |r| r.get(0))?;
    Ok(resolve(c, &found))
}

pub(super) fn thread_topic_in(c: &Connection, bot: &str, thread: &str) -> Option<String> {
    let id: String = c
        .query_row("SELECT topic FROM thread_topics WHERE bot = ?1 AND thread = ?2", [bot, thread], |r| r.get(0))
        .optional()
        .ok()
        .flatten()?;
    Some(resolve(c, &id))
}

impl Store {
    /// The topic row as stored (an alias answers as itself; use [`Self::topic_root`] to follow it).
    pub fn topic(&self, id: &str) -> Option<Topic> {
        let c = self.db.locked();
        c.query_row(&format!("SELECT {COLS} FROM topics WHERE id = ?1"), [id], row_topic).optional().ok().flatten()
    }

    /// The topic `id` stands for after merges.
    pub fn topic_root(&self, id: &str) -> String {
        resolve(&self.db.locked(), id)
    }

    /// The schedule topic of one routine job of an agent, made on first use (one per job).
    pub fn job_topic(&self, agent: &str, job: &str, title: &str) -> Result<String> {
        let c = self.db.locked();
        make(&c, "schedule", Some(&format!("job:{agent}:{job}")), title, None, now_ms())
    }

    /// [`Self::job_topic`] for the agent behind chat `bot`: the topic a routine's lines of that chat are written under.
    pub fn job_topic_in_chat(&self, bot: &str, job: &str, title: &str) -> Result<String> {
        let c = self.db.locked();
        let cfg = super::topic_assign::bot_config(&c, bot).context("no such chat")?;
        let agent = cfg.hq_agent.as_deref().unwrap_or(bot);
        make(&c, "schedule", Some(&format!("job:{agent}:{job}")), title, None, now_ms())
    }

    /// The topic a thread is in, through any alias.
    pub fn thread_topic(&self, bot: &str, thread: &str) -> Option<String> {
        thread_topic_in(&self.db.locked(), bot, thread)
    }

    /// Folds topic `from` into `into`: `from` and everything already folded into it become aliases of `into` in one step.
    /// Within one kind only; entries keep the ids they were written with.
    pub fn merge_topics(&self, from: &str, into: &str) -> Result<()> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        let (from, into) = (resolve(&tx, from), resolve(&tx, into));
        if from == into {
            return Ok(());
        }
        let kind = |id: &str| -> Result<String> {
            Ok(tx
                .query_row("SELECT kind FROM topics WHERE id = ?1", [id], |r| r.get(0))
                .optional()?
                .unwrap_or_default())
        };
        let (kf, ki) = (kind(&from)?, kind(&into)?);
        ensure!(!kf.is_empty() && !ki.is_empty(), "unknown topic");
        if kf != ki {
            bail!("topics of different kinds don't merge");
        }
        tx.execute(
            "UPDATE topics SET merged_into = ?2, updated_at = ?3 WHERE id = ?1 OR merged_into = ?1",
            params![from, into, now_ms()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// How many topics exist, for tests.
    #[cfg(test)]
    pub fn topic_count_for_test(&self) -> i64 {
        let c = self.db.locked();
        c.query_row("SELECT COUNT(*) FROM topics", [], |r| r.get(0)).unwrap_or(-1)
    }
}
