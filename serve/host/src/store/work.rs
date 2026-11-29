//! Work items (designs/2026-11-29-work-topics): the owner's topics, each spanning chats. A row says what the topic is
//! and where it stands; which entries belong to it is `entries.topic_id`, and which agents are in it `work_members`.
//! The host never makes an item on its own: only the owner's send does (`api/bots.rs`).

use super::{Store, now_ms};
use crate::LockExt;
use anyhow::{Result, ensure};
use rusqlite::{OptionalExtension, params};

/// The longest title an item keeps (chars).
pub const TITLE_MAX: usize = 80;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkItem {
    pub id: String,
    pub title: String,
    /// Set once, when the item is made; `None` is "not in a project".
    pub project_id: Option<String>,
    /// `open`, `done` or `dropped`. Only the owner takes a closed item back to `open`.
    pub status: String,
    pub waiting_on_name: Option<String>,
    pub waiting_on_since: Option<i64>,
    pub done_word: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub done_at: Option<i64>,
}

const COLS: &str =
    "id, title, project_id, status, waiting_on_name, waiting_on_since, done_word, created_at, updated_at, done_at";

fn row_item(r: &rusqlite::Row) -> rusqlite::Result<WorkItem> {
    Ok(WorkItem {
        id: r.get(0)?,
        title: r.get(1)?,
        project_id: r.get(2)?,
        status: r.get(3)?,
        waiting_on_name: r.get(4)?,
        waiting_on_since: r.get(5)?,
        done_word: r.get(6)?,
        created_at: r.get(7)?,
        updated_at: r.get(8)?,
        done_at: r.get(9)?,
    })
}

/// A title as it is kept: trimmed, at most [`TITLE_MAX`] chars; `None` when nothing is left.
pub fn clean_title(title: &str) -> Option<String> {
    let t: String = title.trim().chars().take(TITLE_MAX).collect();
    let t = t.trim_end().to_owned();
    (!t.is_empty()).then_some(t)
}

impl Store {
    /// Makes an open item and puts `bot` in it (`by` is who put it there), in one step.
    pub fn create_work_item(&self, title: &str, project_id: Option<&str>, bot: &str, by: &str) -> Result<WorkItem> {
        let title = clean_title(title);
        ensure!(title.is_some(), "a topic needs a title");
        let (id, now) = (uuid::Uuid::new_v4().to_string(), now_ms());
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        tx.execute(
            "INSERT INTO work_items(id, title, project_id, status, created_at, updated_at)
             VALUES(?1, ?2, ?3, 'open', ?4, ?4)",
            params![id, title, project_id, now],
        )?;
        tx.execute(
            "INSERT INTO work_members(item, bot, \"by\", joined_at) VALUES(?1, ?2, ?3, ?4)",
            params![id, bot, by, now],
        )?;
        let item = tx.query_row(&format!("SELECT {COLS} FROM work_items WHERE id = ?1"), [&id], row_item)?;
        tx.commit()?;
        Ok(item)
    }

    pub fn work_item(&self, id: &str) -> Option<WorkItem> {
        let c = self.db.locked();
        c.query_row(&format!("SELECT {COLS} FROM work_items WHERE id = ?1"), [id], row_item).optional().ok().flatten()
    }

    #[cfg_attr(not(test), expect(dead_code, reason = "the reads package (workItems) calls it"))]
    /// The items named in `ids`, in one read; an unknown id is left out.
    pub fn work_items_by_ids(&self, ids: &[&str]) -> Vec<WorkItem> {
        let c = self.db.locked();
        let mut out = Vec::new();
        for chunk in ids.chunks(400) {
            let marks = vec!["?"; chunk.len()].join(",");
            let Ok(mut st) = c.prepare(&format!("SELECT {COLS} FROM work_items WHERE id IN ({marks})")) else {
                continue;
            };
            let rows = st.query_map(rusqlite::params_from_iter(chunk.iter()), row_item);
            out.extend(rows.into_iter().flatten().flatten());
        }
        out
    }

    /// Puts `bot` in the item; false when it already was (the first `by` and time stay).
    pub fn add_work_member(&self, item: &str, bot: &str, by: &str) -> Result<bool> {
        let c = self.db.locked();
        let added = c.execute(
            "INSERT OR IGNORE INTO work_members(item, bot, \"by\", joined_at) VALUES(?1, ?2, ?3, ?4)",
            params![item, bot, by, now_ms()],
        )?;
        Ok(added == 1)
    }

    #[cfg_attr(not(test), expect(dead_code, reason = "the reads package (workItems) calls it"))]
    /// The agents in the item, in the order they joined.
    pub fn work_members(&self, item: &str) -> Vec<String> {
        let c = self.db.locked();
        let Ok(mut st) = c.prepare("SELECT bot FROM work_members WHERE item = ?1 ORDER BY joined_at, rowid") else {
            return Vec::new();
        };
        st.query_map([item], |r| r.get(0)).into_iter().flatten().flatten().collect()
    }

    /// Marks the item as changed now.
    pub fn touch_work_item(&self, id: &str) -> Result<()> {
        let c = self.db.locked();
        c.execute("UPDATE work_items SET updated_at = ?2 WHERE id = ?1", params![id, now_ms()])?;
        Ok(())
    }

    /// Takes a done or dropped item back to open, because the owner wrote into it; true when it was closed.
    pub fn reopen_work_item(&self, id: &str) -> Result<bool> {
        let c = self.db.locked();
        let changed = c.execute(
            "UPDATE work_items SET status = 'open', done_at = NULL, done_word = NULL, updated_at = ?2
             WHERE id = ?1 AND status != 'open'",
            params![id, now_ms()],
        )?;
        Ok(changed == 1)
    }

    /// The topic the agent last spoke in in `chat`: the topic of its newest own entry that has one. What the owner
    /// said, and plain chat after it, do not move it.
    pub fn current_topic(&self, chat: &str) -> Option<String> {
        let c = self.db.locked();
        c.query_row(
            "SELECT topic_id FROM entries WHERE bot_id = ?1 AND kind = 'agent' AND topic_id IS NOT NULL
             ORDER BY created_at DESC, seq DESC LIMIT 1",
            [chat],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
    }

    /// How many items exist, for tests.
    #[cfg(test)]
    pub fn work_item_count_for_test(&self) -> i64 {
        let c = self.db.locked();
        c.query_row("SELECT COUNT(*) FROM work_items", [], |r| r.get(0)).unwrap_or(-1)
    }
}
