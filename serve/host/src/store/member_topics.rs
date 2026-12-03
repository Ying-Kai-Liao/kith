//! What an invited person's Work (`memberWork`, `api/member_work.rs`) reads over the topic tables: the roots of a room's
//! topics, and every line a topic holds. The person is never asked here; the caller judges each line against their stay.

use super::entries::{ENTRY_COLS, row_entry};
use super::{Entry, Store};
use crate::LockExt;
use crate::chat::room_pointer::SEEN_ROWS_SQL;
use anyhow::Result;
use rusqlite::params;

impl Store {
    /// The roots (after merges) of the topics that have a line in room `room`, newest first.
    pub fn room_topic_roots(&self, room: &str) -> Result<Vec<String>> {
        let c = self.db.locked();
        let mut st = c.prepare(
            "SELECT COALESCE(t.merged_into, t.id) AS root FROM entries e JOIN topics t ON t.id = e.topic_id
             WHERE e.bot_id = ?1 GROUP BY root ORDER BY MAX(e.seq) DESC",
        )?;
        let rows = st.query_map([room], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    /// Every message of topic `root` and what was merged into it, in any chat, with the gen it was written in, and the
    /// waiting pointers of its cards that are still open, oldest first. Tool lines, cards and notices are not here.
    pub fn topic_lines(&self, root: &str) -> Result<Vec<(Entry, Option<i64>)>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS}, origin_gen FROM entries
             WHERE topic_id IN (SELECT id FROM topics WHERE id = ?1 OR merged_into = ?1) AND {SEEN_ROWS_SQL}
             ORDER BY seq"
        ))?;
        let rows = st
            .query_map(params![root], |r| Ok((row_entry(r)?, r.get::<_, Option<i64>>(12)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }
}
