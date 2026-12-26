//! What a reader of a group room has not seen yet (the catch-up, `chat::catch_up`): one query for the owner and for a
//! person, so the two can not drift apart on what a "message" is.

use super::Store;
use super::entries::{ENTRY_COLS, row_entry};
use crate::LockExt;
use crate::store::Entry;
use anyhow::Result;
use rusqlite::params;

impl Store {
    /// The newest `limit` main-chat messages of `room` after `after` (oldest first), and how many there are in all: the
    /// user's lines and the agents' final replies, never a thread's replies (a thread's root is a main-chat line), a
    /// tool line, a thought, a card or a notice. With `seat` (a person's open stay, its `joined_gen`) only lines stamped
    /// with a gen of at least that: the rule of [`Self::history_seen`], in the query, so what is counted is what they
    /// may read and `NULL` (never stamped) matches nothing. Without it, the owner's: every line.
    pub fn missed_in_room(&self, room: &str, after: i64, limit: i64, seat: Option<i64>) -> Result<(Vec<Entry>, i64)> {
        // A message the sender took back before the agent read it (`cancelled`) was never said.
        const WHERE: &str = "bot_id = ?1 AND thread_id IS NULL AND seq > ?2
               AND (kind = 'user' OR (kind = 'agent' AND json_extract(data, '$.final') = 1))
               AND COALESCE(json_extract(data, '$.status'), '') <> 'cancelled'
               AND (?3 IS NULL OR origin_gen >= ?3)";
        let c = self.db.locked();
        let total: i64 =
            c.query_row(&format!("SELECT COUNT(*) FROM entries WHERE {WHERE}"), params![room, after, seat], |r| {
                r.get(0)
            })?;
        let mut st =
            c.prepare(&format!("SELECT {ENTRY_COLS} FROM entries WHERE {WHERE} ORDER BY seq DESC LIMIT ?4"))?;
        let mut rows: Vec<Entry> =
            st.query_map(params![room, after, seat, limit], row_entry)?.collect::<rusqlite::Result<_>>()?;
        rows.reverse();
        Ok((rows, total))
    }
}
