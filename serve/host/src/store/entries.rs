//! The `entries` table: the transcript of every chat and thread.

use super::model::{Entry, EntryKind, Lane, ReadScope};
use super::{Store, logged, next_rev, now_ms};
use crate::LockExt;
use crate::chat::room_pointer::SEEN_ROWS_SQL;
use crate::chat::room_post::MEMBERSHIP_SQL;
use anyhow::{Result, ensure};
use rusqlite::{OptionalExtension, params};
use serde_json::Value;

pub(super) fn row_entry(r: &rusqlite::Row) -> rusqlite::Result<Entry> {
    let data: String = r.get(6)?;
    Ok(Entry {
        seq: r.get(0)?,
        id: r.get(1)?,
        bot_id: r.get(2)?,
        rev: r.get(3)?,
        kind: r.get(4)?,
        turn: r.get(5)?,
        data: serde_json::from_str(&data).unwrap_or(Value::Null),
        created_at: r.get(7)?,
        updated_at: r.get(8)?,
        thread_id: r.get(9)?,
        topic_id: r.get(10)?,
        aside: r.get::<_, i64>(11)? != 0,
    })
}

pub(super) const ENTRY_COLS: &str =
    "seq, id, bot_id, rev, kind, turn, data, created_at, updated_at, thread_id, topic_id, aside";
/// A bot still winding down after its deletion can't leave lines behind (`?2` is the chat).
const LIVE_CHAT: &str = "WHERE NOT EXISTS (SELECT 1 FROM bots WHERE id = ?2 AND deleted = 1)";

/// Writes one entry on `c` (a connection or a transaction); an `id` already stored comes back as that entry.
#[allow(clippy::too_many_arguments)]
pub(super) fn insert_entry_in(
    c: &rusqlite::Connection,
    id: &str,
    lane: &Lane,
    kind: EntryKind,
    turn: i64,
    data: &Value,
    now: i64,
    origin_gen: Option<i64>,
    hint: Option<&str>,
    turn_aside: bool,
) -> Result<(Entry, bool)> {
    if let Some(e) =
        c.query_row(&format!("SELECT {ENTRY_COLS} FROM entries WHERE id = ?1"), [id], row_entry).optional()?
    {
        return Ok((e, false));
    }
    // The topic is decided and the line written as one step, so two inserts racing for a new thread make one topic.
    c.execute_batch("SAVEPOINT entry_topic")?;
    let written = write_with_topic(c, id, lane, kind, turn, data, now, origin_gen, hint, turn_aside);
    c.execute_batch(if written.is_ok() {
        "RELEASE entry_topic"
    } else {
        "ROLLBACK TO entry_topic; RELEASE entry_topic"
    })?;
    written
}

#[allow(clippy::too_many_arguments)]
fn write_with_topic(
    c: &rusqlite::Connection,
    id: &str,
    lane: &Lane,
    kind: EntryKind,
    turn: i64,
    data: &Value,
    now: i64,
    origin_gen: Option<i64>,
    hint: Option<&str>,
    turn_aside: bool,
) -> Result<(Entry, bool)> {
    let topic = super::topic_assign::assign(c, id, lane, kind, data, hint, now)?;
    let aside = super::aside::decide(c, id, lane, kind, data, turn_aside);
    let topic_id = topic.as_deref();
    let rev = next_rev(c)?;
    let added = c.execute(
        &format!(
            "INSERT INTO entries(id, bot_id, thread_id, rev, kind, turn, data, created_at, updated_at, origin_gen, topic_id, aside)
             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?9, ?10, ?11 {LIVE_CHAT}"
        ),
        params![id, lane.chat, lane.thread, rev, kind.as_str(), turn, data.to_string(), now, origin_gen, topic_id, aside],
    )?;
    ensure!(added == 1, "the chat was deleted");
    Ok((
        Entry {
            id: id.to_owned(),
            seq: c.last_insert_rowid(),
            bot_id: lane.chat.clone(),
            thread_id: lane.thread.clone(),
            rev,
            kind: kind.as_str().to_owned(),
            turn,
            data: data.clone(),
            created_at: now,
            updated_at: now,
            topic_id: topic,
            aside,
        },
        true,
    ))
}

impl Store {
    /// Production writes go through `Hub::add_entry` (which holds and retries); this is the tests' direct way in.
    #[cfg(test)]
    pub fn insert_entry(&self, lane: &Lane, kind: EntryKind, turn: i64, data: &Value) -> Result<Entry> {
        self.insert_entry_at(lane, kind, turn, data, now_ms())
    }

    /// [`Self::insert_entry`] stamped `now` (ms): lines imported from a terminal session keep when they were said.
    pub fn insert_entry_at(&self, lane: &Lane, kind: EntryKind, turn: i64, data: &Value, now: i64) -> Result<Entry> {
        self.insert_entry_as(&uuid::Uuid::new_v4().to_string(), lane, kind, turn, data, now).map(|(e, _)| e)
    }

    /// [`Self::insert_entry_at`] under a caller-chosen `id`, so a failed write can be retried without a duplicate:
    /// an `id` already stored comes back as that entry.
    pub fn insert_entry_as(
        &self,
        id: &str,
        lane: &Lane,
        kind: EntryKind,
        turn: i64,
        data: &Value,
        now: i64,
    ) -> Result<(Entry, bool)> {
        let c = self.db.locked();
        insert_entry_in(&c, id, lane, kind, turn, data, now, None, None, false)
    }

    /// [`Self::insert_entry_as`] naming the room gen the line comes from (`origin_gen`)
    /// and the running turn's topic (`hint`, see `topic_assign`), both written with the row and never changed after.
    #[allow(clippy::too_many_arguments)]
    pub fn insert_entry_stamped(
        &self,
        id: &str,
        lane: &Lane,
        kind: EntryKind,
        turn: i64,
        data: &Value,
        now: i64,
        origin_gen: Option<i64>,
        hint: Option<&str>,
        turn_aside: bool,
    ) -> Result<(Entry, bool)> {
        let c = self.db.locked();
        insert_entry_in(&c, id, lane, kind, turn, data, now, origin_gen, hint, turn_aside)
    }

    /// [`Self::insert_entry_at`] naming the room gen the entry comes from (`origin_gen`): a person's post takes the gen
    /// at its append, a turn's output the gen its turn started in. Written with the row and never changed after, so
    /// nothing re-stamps it; a row without one is unstamped, which a person in a room never sees.
    #[cfg(test)]
    pub fn insert_entry_from_gen(
        &self,
        lane: &Lane,
        kind: EntryKind,
        turn: i64,
        data: &Value,
        now: i64,
        origin_gen: i64,
    ) -> Result<Entry> {
        let c = self.db.locked();
        let id = uuid::Uuid::new_v4().to_string();
        insert_entry_in(&c, &id, lane, kind, turn, data, now, Some(origin_gen), None, false).map(|(e, _)| e)
    }

    /// The room gen entry `id` came from; `None` for an entry that was never stamped (or no such entry). An unstamped
    /// entry is hidden from every person in a room: only the writers that name a gen make an entry visible to one.
    pub fn origin_gen(&self, id: &str) -> Option<i64> {
        let c = self.db.locked();
        c.query_row("SELECT origin_gen FROM entries WHERE id = ?1", [id], |r| r.get(0))
            .optional()
            .ok()
            .flatten()
            .flatten()
    }

    /// Whether `room` has a message a person whose stay opened at `seat` is shown (the rows and gens of
    /// [`Self::history_seen`]) that attaches the upload `upload` (compared without regard to case: the folder is lowercase,
    /// an app may name the id in capitals).
    pub fn seen_attachment(&self, room: &str, upload: &str, seat: i64) -> bool {
        let c = self.db.locked();
        let hit = c.query_row(
            &format!(
                "SELECT 1 FROM entries WHERE bot_id = ?1 AND {SEEN_ROWS_SQL} AND origin_gen >= ?3
                   AND EXISTS (SELECT 1 FROM json_each(json_extract(entries.data, '$.attachments')) a
                               WHERE lower(json_extract(a.value, '$.id')) = lower(?2)) LIMIT 1"
            ),
            params![room, upload, seat],
            |_| Ok(()),
        );
        logged("seen attachment", hit.optional()).flatten().is_some()
    }

    /// The files of `room`'s messages stamped from `floor` to `upto`: what every person of a turn whose newest join is
    /// `floor` and whose gen is `upto` is shown (the kinds of `chat::room_post::SEEN_KINDS`; an unstamped line is shown to
    /// none). Lowercase ids, newest first, each once, with whether an agent sent it: an upload attached to a message, or a
    /// file of a finished agent message (`data.files`, `send_file`). A message held for the agent bot `agent` (`heldFor`,
    /// `chat::room_hold`) does not count: what its prompt hides, its launch does not open. A file also on a line it may
    /// read stays in.
    pub fn attached_files(&self, room: &str, floor: i64, upto: i64, agent: &str) -> Vec<(String, bool)> {
        const SHOWN: &str = "entries.bot_id = ?1 AND entries.origin_gen >= ?2 AND entries.origin_gen <= ?3
             AND NOT EXISTS (SELECT 1 FROM json_each(json_extract(entries.data, '$.heldFor')) h WHERE h.value = ?4)";
        let c = self.db.locked();
        let read = || -> rusqlite::Result<Vec<(String, bool)>> {
            let mut st = c.prepare(&format!(
                "SELECT lower(json_extract(a.value, '$.id')), 0, entries.seq AS seq
                 FROM entries, json_each(json_extract(entries.data, '$.attachments')) a
                 WHERE {SHOWN} AND entries.kind IN ('user', 'agent')
                 UNION ALL
                 SELECT lower(json_extract(f.value, '$.id')), 1, entries.seq
                 FROM entries, json_each(json_extract(entries.data, '$.files')) f
                 WHERE {SHOWN} AND entries.kind = 'agent' AND json_type(entries.data, '$.final') = 'true'
                 ORDER BY seq DESC"
            ))?;
            let rows = st.query_map(params![room, floor, upto, agent], |r| {
                let id: Option<String> = r.get(0)?;
                let sent: bool = r.get(1)?;
                Ok(id.map(|id| (id, sent)))
            })?;
            let mut seen = std::collections::HashSet::new();
            Ok(rows.filter_map(|r| r.ok().flatten()).filter(|file| seen.insert(file.clone())).collect())
        };
        logged("attached files", read()).unwrap_or_default()
    }

    /// The uploads (lowercase ids, newest first, each once) attached to a `user` message of the 1:1 chat `chat`, its
    /// threads included. No gen filter: a 1:1's entries carry none.
    pub fn chat_uploads(&self, chat: &str) -> Vec<String> {
        let c = self.db.locked();
        let read = || -> rusqlite::Result<Vec<String>> {
            let mut st = c.prepare(
                "SELECT lower(json_extract(a.value, '$.id'))
                 FROM entries, json_each(json_extract(entries.data, '$.attachments')) a
                 WHERE entries.bot_id = ?1 AND entries.kind = 'user'
                 ORDER BY entries.seq DESC",
            )?;
            let rows = st.query_map(params![chat], |r| r.get::<_, Option<String>>(0))?;
            let mut seen = std::collections::HashSet::new();
            Ok(rows.filter_map(|r| r.ok().flatten()).filter(|id| seen.insert(id.clone())).collect())
        };
        logged("chat uploads", read()).unwrap_or_default()
    }

    /// The gen of each of `ids` that has one (an unstamped entry is left out), in one read, for marking a page of a
    /// room's history for its owner.
    pub fn origin_gens(&self, ids: &[&str]) -> std::collections::HashMap<String, i64> {
        let c = self.db.locked();
        let mut out = std::collections::HashMap::new();
        for chunk in ids.chunks(400) {
            let marks = vec!["?"; chunk.len()].join(",");
            let Ok(mut st) = c.prepare(&format!(
                "SELECT id, origin_gen FROM entries WHERE origin_gen IS NOT NULL AND id IN ({marks})"
            )) else {
                continue;
            };
            let rows = st.query_map(rusqlite::params_from_iter(chunk.iter()), |r| Ok((r.get(0)?, r.get(1)?)));
            out.extend(rows.into_iter().flatten().flatten());
        }
        out
    }

    /// Deterministic IDs make routine transcript publication retryable after a crash.
    #[cfg(test)]
    pub fn insert_entry_once(&self, id: &str, lane: &Lane, kind: EntryKind, data: &Value) -> Result<(Entry, bool)> {
        self.insert_entry_once_in(id, lane, kind, data, None)
    }

    /// [`Self::insert_entry_once`] written under the topic `hint` (a routine's job topic), the way a turn's lines are.
    pub fn insert_entry_once_in(
        &self,
        id: &str,
        lane: &Lane,
        kind: EntryKind,
        data: &Value,
        hint: Option<&str>,
    ) -> Result<(Entry, bool)> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        if let Some(entry) =
            tx.query_row(&format!("SELECT {ENTRY_COLS} FROM entries WHERE id = ?"), [id], row_entry).optional()?
        {
            return Ok((entry, false));
        }
        let rev = next_rev(&tx)?;
        let now = now_ms();
        // A routine's lines name their job topic (`hint`); the mark is the same rule as a turn's: its root and failure
        // notices are aside, and its result line (`routine-result-*`) is not.
        let topic = super::topic_assign::assign(&tx, id, lane, kind, data, hint, now)?;
        // A run's root names its thread's topic, so Kai's replies in the room stay in it.
        if let Some(t) =
            topic.as_deref().filter(|_| hint.is_some() && kind == EntryKind::Notice && lane.thread.is_none())
        {
            tx.execute(
                "INSERT INTO thread_topics(bot, thread, topic) VALUES(?1, ?2, ?3)
                 ON CONFLICT(bot, thread) DO NOTHING",
                params![lane.chat, id, t],
            )?;
        }
        let aside = super::aside::decide(&tx, id, lane, kind, data, false);
        let added = tx.execute(&format!("INSERT INTO entries(id, bot_id, thread_id, rev, kind, turn, data, created_at, updated_at, aside, topic_id) SELECT ?1, ?2, ?3, ?4, ?5, 0, ?6, ?7, ?7, ?8, ?9 {LIVE_CHAT}"),
            params![id, lane.chat, lane.thread, rev, kind.as_str(), data.to_string(), now, aside, topic])?;
        ensure!(added == 1, "the chat was deleted");
        let entry = tx.query_row(&format!("SELECT {ENTRY_COLS} FROM entries WHERE id = ?"), [id], row_entry)?;
        tx.commit()?;
        Ok((entry, true))
    }

    pub fn update_entry(&self, id: &str, data: &Value) -> Result<Option<Entry>> {
        let c = self.db.locked();
        let rev = next_rev(&c)?;
        c.execute(
            "UPDATE entries SET rev = ?2, data = ?3, updated_at = ?4 WHERE id = ?1",
            params![id, rev, data.to_string(), now_ms()],
        )?;
        Ok(c.query_row(&format!("SELECT {ENTRY_COLS} FROM entries WHERE id = ?1"), [id], row_entry).optional()?)
    }

    /// Every entry of the chat (main chat and threads) made at or after `from` (ms), oldest first: what a topic folds.
    pub fn entries_from(&self, bot_id: &str, from: i64) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND created_at >= ?2 ORDER BY created_at, seq"
        ))?;
        Ok(st.query_map(params![bot_id, from], row_entry)?.collect::<rusqlite::Result<_>>()?)
    }

    /// The entries of the chat that start a topic.
    pub fn topic_roots(&self, bot_id: &str) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND json_type(data, '$.topic') = 'object' ORDER BY created_at, seq"
        ))?;
        Ok(st.query_map([bot_id], row_entry)?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn entry(&self, id: &str) -> Option<Entry> {
        let c = self.db.locked();
        let row = c.query_row(&format!("SELECT {ENTRY_COLS} FROM entries WHERE id = ?1"), [id], row_entry);
        logged("entry", row.optional()).flatten()
    }

    /// [`Self::find_by_nonce`] among the lines `person` posted in a room: another sender's line with the same nonce is
    /// never theirs to be handed back.
    pub fn find_person_nonce(&self, room: &str, person: &str, nonce: &str, stay: i64) -> Option<Entry> {
        let c = self.db.locked();
        // Only this stay's lines: a nonce the person used in an earlier stay (before a leave and a re-add) names a line
        // they were never shown, and answering with it would hand it back.
        let row = c.query_row(
            &format!(
                "SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND kind = 'user'
                   AND json_extract(data, '$.clientNonce') = ?2 AND json_extract(data, '$.sender.person') = ?3
                   AND origin_gen >= ?4"
            ),
            params![room, nonce, person, stay],
            row_entry,
        );
        logged("entry by person nonce", row.optional()).flatten()
    }

    pub fn find_by_nonce(&self, bot_id: &str, nonce: &str) -> Option<Entry> {
        let c = self.db.locked();
        // The owner's own lines: a person's post in the same room with the same nonce is another sender's, and the owner
        // must not be answered with it.
        let row = c.query_row(
            &format!(
                "SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND kind = 'user' AND json_extract(data, '$.clientNonce') = ?2
                   AND json_extract(data, '$.sender.person') IS NULL"
            ),
            params![bot_id, nonce],
            row_entry,
        );
        logged("entry by nonce", row.optional()).flatten()
    }

    /// The ask this bot guest already sent with `nonce`, in any of its conversations (a bot's nonce is its own across
    /// agents, which `find_by_nonce` by chat row can't see).
    pub fn find_bot_guest_nonce(&self, bot_guest_id: &str, nonce: &str) -> Option<Entry> {
        let c = self.db.locked();
        let row = c.query_row(
            &format!(
                "SELECT {ENTRY_COLS} FROM entries WHERE kind = 'user' AND json_extract(data, '$.sender.botId') = ?1 AND json_extract(data, '$.clientNonce') = ?2 ORDER BY seq LIMIT 1"
            ),
            params![bot_guest_id, nonce],
            row_entry,
        );
        logged("entry by bot guest nonce", row.optional()).flatten()
    }

    pub fn max_turn(&self, bot_id: &str) -> i64 {
        let c = self.db.locked();
        let n = c.query_row("SELECT COALESCE(MAX(turn), 0) FROM entries WHERE bot_id = ?1", [bot_id], |r| r.get(0));
        logged("max turn", n).unwrap_or(0)
    }

    /// Entries changed after `since`. A fresh client (`since == 0`) only gets the
    /// newest `cap` entries per bot and pages older ones in with `history`. The roots of threads whose replies
    /// made that window come too, or a long task's card (root far back, replies fresh) would reach no client.
    pub fn entries_since(&self, since: i64, cap: i64) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let sql = if since == 0 {
            format!(
                "WITH ranked AS (SELECT *, ROW_NUMBER() OVER (PARTITION BY bot_id ORDER BY seq DESC) AS rn FROM entries)
                 SELECT {ENTRY_COLS} FROM ranked
                 WHERE (rn <= ?2 AND rev > ?1)
                    OR id IN (SELECT thread_id FROM ranked WHERE rn <= ?2 AND thread_id IS NOT NULL)
                 ORDER BY seq"
            )
        } else {
            format!("SELECT {ENTRY_COLS} FROM entries WHERE rev > ?1 AND ?2 > 0 ORDER BY seq")
        };
        let mut st = c.prepare(&sql)?;
        Ok(st.query_map(params![since, cap], row_entry)?.collect::<rusqlite::Result<_>>()?)
    }

    /// An app's catch-up: entries changed after `since`, exactly, once it has a cursor. A fresh app (`since == 0`) gets
    /// a window that does not grow with a chat's history: per chat the newest `cap` main-chat entries and the newest
    /// `cap` thread replies (ranked apart, so one busy task can't push the chat's own messages out), plus the roots of
    /// those replies. Older messages page in with `history`, threads with `thread`.
    pub fn catch_up_since(&self, since: i64, cap: i64) -> Result<Vec<Entry>> {
        if since != 0 {
            return self.entries_since(since, cap);
        }
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "WITH ranked AS (SELECT *, ROW_NUMBER() OVER (PARTITION BY bot_id, thread_id IS NULL ORDER BY seq DESC) AS rn
                             FROM entries)
             SELECT {ENTRY_COLS} FROM ranked
             WHERE rn <= ?1
                OR id IN (SELECT thread_id FROM ranked WHERE rn <= ?1 AND thread_id IS NOT NULL)
             ORDER BY seq"
        ))?;
        Ok(st.query_map(params![cap], row_entry)?.collect::<rusqlite::Result<_>>()?)
    }

    /// The entries of one chat (a room, threads included) after `since`, oldest first, at most `cap`. A fresh reader
    /// (`since == 0`) gets the newest `cap`; one with a cursor gets the next `cap` after it, so it skips nothing.
    /// Only entries inserted after `after_seq` count (an outside bot's join point), however far an edit moved their `rev`.
    pub fn chat_entries_since(&self, chat: &str, since: i64, cap: i64, after_seq: i64) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let newest = since == 0;
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND rev > ?2 AND seq > ?4
             ORDER BY seq {} LIMIT ?3",
            if newest { "DESC" } else { "ASC" }
        ))?;
        let mut rows: Vec<Entry> =
            st.query_map(params![chat, since, cap, after_seq], row_entry)?.collect::<rusqlite::Result<_>>()?;
        if newest {
            rows.reverse();
        }
        Ok(rows)
    }

    /// Older main-chat entries (threads load whole with [`Self::thread`]).
    pub fn history(&self, bot_id: &str, before_seq: i64, limit: i64) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND thread_id IS NULL AND seq < ?2
             ORDER BY seq DESC LIMIT ?3"
        ))?;
        let mut rows: Vec<Entry> =
            st.query_map(params![bot_id, before_seq, limit], row_entry)?.collect::<rusqlite::Result<_>>()?;
        rows.reverse();
        Ok(rows)
    }

    /// [`Self::history`] as the owner reads it: without the aside lines (asks, briefs, routine runs), which are not Kai and
    /// the agent talking. Internal readers (`history` itself) still see every line.
    pub fn history_owner(&self, bot_id: &str, before_seq: i64, limit: i64) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND thread_id IS NULL AND seq < ?2 AND aside = 0
             ORDER BY seq DESC LIMIT ?3"
        ))?;
        let mut rows: Vec<Entry> =
            st.query_map(params![bot_id, before_seq, limit], row_entry)?.collect::<rusqlite::Result<_>>()?;
        rows.reverse();
        Ok(rows)
    }

    /// [`Self::history`] as a person in a room is shown it: only messages (the user's and the agents') stamped with a gen
    /// of at least `seat` (their open stay's `joined_gen`), and the join and leave lines after it
    /// (`room_post::sees_membership`). The test is in the query, so a page is full of what they may see, and a message
    /// with `NULL` (never stamped) matches nothing.
    pub fn history_seen(&self, bot_id: &str, before_seq: i64, limit: i64, seat: i64) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND thread_id IS NULL AND seq < ?2
               AND (({SEEN_ROWS_SQL} AND origin_gen >= ?4) OR ({MEMBERSHIP_SQL} AND seq > ?4))
             ORDER BY seq DESC LIMIT ?3"
        ))?;
        let mut rows: Vec<Entry> =
            st.query_map(params![bot_id, before_seq, limit, seat], row_entry)?.collect::<rusqlite::Result<_>>()?;
        rows.reverse();
        Ok(rows)
    }

    /// A person's read marker in a room (kv `roomread.<room>.<under>`): the seq of the newest line they were shown when
    /// they last read it, `0` before. Their own, apart from the bot row's `read_rev`, which is the owner's.
    pub fn room_read_through(&self, room: &str, under: &str) -> i64 {
        self.kv_get(&format!("roomread.{room}.{under}")).and_then(|v| v.parse().ok()).unwrap_or(0)
    }

    /// The messages by others in the room's main chat that `under` (the stay opened at `seat`) is shown and has not read:
    /// past their marker ([`Self::room_read_through`]). An agent's counts once it is `final` (narration never does); a
    /// person's and the owner's (no sender) count when not written under any of their `ids` and above the upgrade floor
    /// (schema step 43); a bot guest's don't; an unsent one never does. `(all, people's)`: what `myRooms` says as `unread` and
    /// `unreadPeople`.
    pub fn room_unread(&self, room: &str, under: &str, seat: i64, ids: &[String]) -> (i64, i64) {
        let through = self.room_read_through(room, under);
        let c = self.db.locked();
        let n = c.query_row(
            "SELECT COUNT(*), COALESCE(SUM(kind = 'user'), 0) FROM entries
             WHERE bot_id = ?1 AND thread_id IS NULL AND seq > ?2 AND origin_gen >= ?3
               AND COALESCE(json_extract(data, '$.status'), '') NOT IN ('unsent', 'cancelled')
               AND ((kind = 'agent' AND json_extract(data, '$.final') = 1) OR
                    (kind = 'user' AND json_extract(data, '$.sender.botId') IS NULL
                     AND COALESCE(json_extract(data, '$.sender.person'), '') NOT IN (SELECT value FROM json_each(?4))
                     AND seq > COALESCE((SELECT CAST(v AS INTEGER) FROM kv WHERE k = 'unread.floor'), 0)))",
            params![room, through, seat, serde_json::to_string(ids).unwrap_or_default()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        );
        logged("room unread", n).unwrap_or_default()
    }

    /// Drops the read markers and mutes of `ids` in `room` (they left or were taken out: a later stay starts unread and
    /// unmuted).
    pub fn forget_room_read(&self, room: &str, ids: &[String]) {
        for id in ids {
            let _ = self.kv_delete(&format!("roomread.{room}.{id}"));
            let _ = self.kv_delete(&format!("roommute.{room}.{id}"));
        }
    }

    /// Whether the person held under `ids` muted `room` for themselves (kv `roommute.<room>.<under>`, beside the read
    /// marker). The owner's mute is the group's `notify` flag, not this.
    pub fn room_muted(&self, room: &str, ids: &[String]) -> bool {
        ids.iter().any(|id| self.kv_get(&format!("roommute.{room}.{id}")).is_some())
    }

    /// Mutes `room` for the person whose stay is under `under` (their `ids` all unmuted when `on` is false).
    pub fn set_room_muted(&self, room: &str, under: &str, ids: &[String], on: bool) -> Result<()> {
        if on {
            return self.kv_set(&format!("roommute.{room}.{under}"), "1");
        }
        for id in ids {
            self.kv_delete(&format!("roommute.{room}.{id}"))?;
        }
        Ok(())
    }

    /// Moves the marker to the newest main-chat line `seat` is shown (see [`Self::history_seen`]); it never moves back.
    pub fn mark_room_read(&self, room: &str, under: &str, seat: i64) -> Result<i64> {
        let newest: Option<i64> = {
            let c = self.db.locked();
            c.query_row(
                &format!(
                    "SELECT MAX(seq) FROM entries WHERE bot_id = ?1 AND thread_id IS NULL
                       AND {SEEN_ROWS_SQL} AND origin_gen >= ?2"
                ),
                params![room, seat],
                |r| r.get(0),
            )?
        };
        let through = newest.unwrap_or(0).max(self.room_read_through(room, under));
        self.kv_set(&format!("roomread.{room}.{under}"), &through.to_string())?;
        Ok(through)
    }

    /// [`Self::thread`] as a person in a room is shown it (see [`Self::history_seen`]).
    pub fn thread_seen(&self, bot_id: &str, root: &str, limit: i64, seat: i64) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND thread_id = ?2
               AND {SEEN_ROWS_SQL} AND origin_gen >= ?4
             ORDER BY seq DESC LIMIT ?3"
        ))?;
        let mut rows: Vec<Entry> =
            st.query_map(params![bot_id, root, limit, seat], row_entry)?.collect::<rusqlite::Result<_>>()?;
        rows.reverse();
        Ok(rows)
    }

    /// Every "waiting" pointer still marked `waiting`, whatever became of its card (for the start-up sweep).
    pub fn waiting_room_pointers(&self) -> Vec<Entry> {
        let c = self.db.locked();
        let rows = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE kind = 'notice'
               AND json_extract(data, '$.notice') = 'roomCardWaiting' AND json_extract(data, '$.state') = 'waiting'"
        ));
        let found = rows.and_then(|mut st| st.query_map([], row_entry)?.collect::<rusqlite::Result<_>>());
        logged("waiting_room_pointers", found).unwrap_or_default()
    }

    /// The "waiting" pointers (any lane of the room) of the card entry `card_entry`, open or closed.
    pub fn room_pointers_of(&self, card_entry: &str) -> Vec<Entry> {
        let c = self.db.locked();
        let rows = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE kind = 'notice'
               AND json_extract(data, '$.notice') = 'roomCardWaiting' AND json_extract(data, '$.card') = ?1"
        ));
        let found = rows.and_then(|mut st| st.query_map([card_entry], row_entry)?.collect::<rusqlite::Result<_>>());
        logged("room_pointers_of", found).unwrap_or_default()
    }

    /// The room holds still waiting for the owner (`data.roomAllow`, `chat::room_hold`), oldest first.
    pub fn pending_room_holds(&self) -> Vec<Entry> {
        let c = self.db.locked();
        let rows = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE kind = 'permission' AND json_extract(data, '$.roomAllow') IS NOT NULL
               AND json_extract(data, '$.status') = 'pending' ORDER BY seq"
        ));
        let found = rows.and_then(|mut st| st.query_map([], row_entry)?.collect::<rusqlite::Result<_>>());
        logged("pending_room_holds", found).unwrap_or_default()
    }

    /// The proposals of a person to let someone into a room still waiting for the owner (`data.roomInvite`,
    /// `chat::room_invite`), oldest first.
    pub fn pending_room_invites(&self) -> Vec<Entry> {
        let c = self.db.locked();
        let rows = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE kind = 'permission' AND json_extract(data, '$.roomInvite') IS NOT NULL
               AND json_extract(data, '$.status') = 'pending' ORDER BY seq"
        ));
        let found = rows.and_then(|mut st| st.query_map([], row_entry)?.collect::<rusqlite::Result<_>>());
        logged("pending_room_invites", found).unwrap_or_default()
    }

    /// The open "keeps failing" cards of one service step (`data.steps`, `steps.rs`), oldest first.
    pub fn pending_step_cards(&self, agent: &str, service: &str) -> Vec<Entry> {
        let c = self.db.locked();
        let rows = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE kind = 'permission' AND json_extract(data, '$.status') = 'pending'
               AND json_extract(data, '$.steps.agent') = ?1 AND json_extract(data, '$.steps.service') = ?2 ORDER BY seq"
        ));
        let found = rows.and_then(|mut st| st.query_map([agent, service], row_entry)?.collect::<rusqlite::Result<_>>());
        logged("pending_step_cards", found).unwrap_or_default()
    }

    /// Cards still waiting for the user to sign in to agent `backend`, oldest first.
    // ponytail: scans notices without an index; sign-ins are rare, add one if it shows up in profiles.
    pub fn pending_sign_ins(&self, backend: &str) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE kind = 'notice'
               AND json_extract(data, '$.connectionRequest.kind') = 'agent'
               AND json_extract(data, '$.connectionRequest.status') = 'pending'
               AND json_extract(data, '$.connectionRequest.backend') = ?1
             ORDER BY rev"
        ))?;
        Ok(st.query_map([backend], row_entry)?.collect::<rusqlite::Result<_>>()?)
    }

    /// The open limit card of `kind` (agent | person) in a lane, if any: a second held message joins it.
    pub fn pending_limit_card(&self, bot_id: &str, thread: Option<&str>, kind: &str) -> Option<Entry> {
        let c = self.db.locked();
        let mut st = c
            .prepare(&format!(
                "SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND thread_id IS ?2 AND kind = 'permission'
                   AND json_extract(data, '$.status') = 'pending' AND json_extract(data, '$.limit.kind') = ?3
                 ORDER BY seq DESC LIMIT 1"
            ))
            .ok()?;
        st.query_row(rusqlite::params![bot_id, thread, kind], row_entry).ok()
    }

    /// A thread's newest `limit` entries, oldest first.
    pub fn thread(&self, bot_id: &str, root: &str, limit: i64) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND thread_id = ?2 ORDER BY seq DESC LIMIT ?3"
        ))?;
        let mut rows: Vec<Entry> =
            st.query_map(params![bot_id, root, limit], row_entry)?.collect::<rusqlite::Result<_>>()?;
        rows.reverse();
        Ok(rows)
    }

    /// The newest `limit` bot-to-bot notices in `bot_id`'s main chat that involve `peer_id`, oldest first.
    pub fn bot_conversation(&self, bot_id: &str, peer_id: &str, limit: i64) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND thread_id IS NULL AND kind = 'notice'
               AND json_type(data, '$.botMessage') = 'object'
               AND ?2 IN (json_extract(data, '$.botMessage.sourceBotId'), json_extract(data, '$.botMessage.targetBotId'))
             ORDER BY seq DESC LIMIT ?3"
        ))?;
        let mut rows: Vec<Entry> =
            st.query_map(params![bot_id, peer_id, limit], row_entry)?.collect::<rusqlite::Result<_>>()?;
        rows.reverse();
        Ok(rows)
    }

    /// Messages in all of `bot_id`'s own lanes (its chat and threads) after `after_seq`, oldest first, narrowed to
    /// the owner's own words, which tidying reads: a user message with no `sender` (a bot
    /// guest) and no `person` (an invited person), and a final reply only when every user message of its turn is
    /// the owner's. Tidying learns from these; whoever wrote the rest is not the owner.
    pub fn owner_conversation_since(&self, bot_id: &str, after_seq: i64, limit: i64) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries e WHERE bot_id = ?1 AND seq > ?2 AND (
               (kind = 'user' AND json_type(data, '$.sender') IS NULL AND json_type(data, '$.person') IS NULL)
               OR (kind = 'agent' AND json_extract(data, '$.final') = 1 AND NOT EXISTS (
                 SELECT 1 FROM entries u WHERE u.bot_id = e.bot_id AND u.thread_id IS e.thread_id
                   AND u.turn = e.turn AND u.kind = 'user'
                   AND (json_type(u.data, '$.sender') IS NOT NULL OR json_type(u.data, '$.person') IS NOT NULL))))
             ORDER BY seq LIMIT ?3"
        ))?;
        Ok(st.query_map(params![bot_id, after_seq, limit], row_entry)?.collect::<rusqlite::Result<_>>()?)
    }

    /// What the outside bot `guest` (a `bot_guest`'s id) said in its chat `chat`, and the final replies its asks got, after
    /// `after_seq`, oldest first: the record the bot-thread tidy pass reads (G8 of the bots design). Nothing another
    /// sender or the owner wrote in those threads is in it, nor the replies to them.
    pub fn bot_thread_since(&self, chat: &str, guest: &str, after_seq: i64, limit: i64) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries e WHERE bot_id = ?1 AND seq > ?2 AND (
               (kind = 'user' AND json_extract(data, '$.sender.botId') = ?3)
               OR (kind = 'agent' AND json_extract(data, '$.final') = 1 AND EXISTS (
                 SELECT 1 FROM entries u WHERE u.bot_id = e.bot_id AND u.thread_id IS e.thread_id
                   AND u.turn = e.turn AND u.kind = 'user' AND json_extract(u.data, '$.sender.botId') = ?3)))
             ORDER BY seq LIMIT ?4"
        ))?;
        Ok(st.query_map(params![chat, after_seq, guest, limit], row_entry)?.collect::<rusqlite::Result<_>>()?)
    }

    /// The newest entry of a bot's chat and threads.
    pub fn last_seq(&self, bot_id: &str) -> i64 {
        let c = self.db.locked();
        logged(
            "last seq",
            c.query_row("SELECT COALESCE(MAX(seq), 0) FROM entries WHERE bot_id = ?1", [bot_id], |r| r.get(0)),
        )
        .unwrap_or(0)
    }

    /// Chat-visible messages (the user's, final replies) in `lane` after `after_seq`, oldest first.
    pub fn messages_after(&self, lane: &Lane, after_seq: i64, limit: i64) -> Result<Vec<Entry>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!(
            "SELECT {ENTRY_COLS} FROM entries WHERE bot_id = ?1 AND thread_id IS ?2 AND seq > ?3 AND
               (kind = 'user' OR (kind = 'agent' AND json_extract(data, '$.final') = 1))
             ORDER BY seq DESC LIMIT ?4"
        ))?;
        let mut rows: Vec<Entry> = st
            .query_map(params![lane.chat, lane.thread, after_seq, limit], row_entry)?
            .collect::<rusqlite::Result<_>>()?;
        rows.reverse();
        Ok(rows)
    }

    /// The `rev` of the last entry bot guest `bot_guest_id` wrote in `chat` (0 if it never has): where its next read
    /// of the room starts.
    pub fn last_rev_of_bot_guest(&self, chat: &str, bot_guest_id: &str) -> i64 {
        let c = self.db.locked();
        let n = c.query_row(
            "SELECT COALESCE(MAX(rev), 0) FROM entries WHERE bot_id = ?1 AND kind = 'user'
               AND json_extract(data, '$.sender.botId') = ?2",
            params![chat, bot_guest_id],
            |r| r.get(0),
        );
        logged("last rev of bot guest", n).unwrap_or(0)
    }

    /// The `seq` of `bot`'s last reply in `lane` (0 if it hasn't spoken there). A file it sent is no reply: a turn cut off
    /// after one is still shown the person's message.
    pub fn last_spoke(&self, lane: &Lane, bot: &str) -> i64 {
        let c = self.db.locked();
        let n = c.query_row(
            "SELECT COALESCE(MAX(seq), 0) FROM entries WHERE bot_id = ?1 AND thread_id IS ?2 AND kind = 'agent'
               AND json_extract(data, '$.final') = 1 AND json_extract(data, '$.author') = ?3
               AND json_type(data, '$.files') IS NULL",
            params![lane.chat, lane.thread, bot],
            |r| r.get(0),
        );
        logged("last spoke", n).unwrap_or(0)
    }

    /// A thread's reply count, newest reply time, the bots that replied (first reply first)
    /// and how many replies are unread.
    pub fn thread_summary(&self, chat: &str, root: &str) -> Result<Value> {
        let read_rev = self.bot(chat)?.map_or(0, |r| r.read_rev);
        let unread = self.unread(chat, read_rev, ReadScope::Thread(root));
        let c = self.db.locked();
        let mut st = c.prepare(
            "SELECT kind, json_extract(data, '$.author'), created_at FROM entries WHERE bot_id = ?1 AND thread_id = ?2
               AND (kind = 'user' OR (kind = 'agent' AND json_extract(data, '$.final') = 1)) ORDER BY seq",
        )?;
        let rows = st.query_map(params![chat, root], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, i64>(2)?))
        })?;
        let (mut count, mut last_at, mut authors) = (0, 0, Vec::<String>::new());
        for row in rows {
            let (kind, author, at) = row?;
            count += 1;
            last_at = at;
            let author = if kind == EntryKind::User.as_str() { "user".to_owned() } else { author.unwrap_or_default() };
            if !author.is_empty() && !authors.contains(&author) {
                authors.push(author);
            }
        }
        Ok(serde_json::json!({"count": count, "lastAt": last_at, "authors": authors, "unread": unread}))
    }

    /// The user's messages that wait in the kernel's wake queue for a terminal to let go of their thread
    /// (`data.waitsFor`). A restart keeps them: the queue is the record, not this process.
    pub fn waiting_for_terminal(&self) -> Result<Vec<Entry>> {
        let ids: Vec<String> = {
            let c = self.db.locked();
            let mut st = c.prepare(
                "SELECT id FROM entries WHERE kind = 'user' AND json_extract(data, '$.status') = 'queued'
                   AND json_extract(data, '$.waitsFor') IS NOT NULL ORDER BY seq",
            )?;
            st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        Ok(ids.iter().filter_map(|id| self.entry(id)).collect())
    }

    /// Permission cards left `pending` (and sends left `queued`) by a crash or restart
    /// can never be honored (unless the card store still holds the card open, parked); returns how many were closed out.
    pub fn expire_pending(&self) -> Result<usize> {
        let ids: Vec<String> = {
            let c = self.db.locked();
            let mut st = c.prepare(
                "SELECT id FROM entries WHERE (kind = 'permission' AND json_extract(data, '$.status') = 'pending'
                      AND NOT EXISTS (SELECT 1 FROM cards WHERE cards.entry_id = entries.id
                                      AND cards.state IN ('pending','live','parked')))
                  OR (kind = 'user' AND json_extract(data, '$.status') = 'queued'
                      AND json_extract(data, '$.waitsFor') IS NULL)
                  OR (kind = 'notice' AND json_extract(data, '$.delegationId') IS NOT NULL
                      AND json_extract(data, '$.status') IN ('queued', 'sent'))",
            )?;
            st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        for id in &ids {
            if let Some(mut e) = self.entry(id) {
                let status = if e.kind == EntryKind::Notice.as_str() {
                    let heading = e.data["heading"].as_str().unwrap_or("Bot request");
                    e.data["text"] = format!(
                        "{heading}\nInterrupted by host restart. Partial work may have happened; check before retrying."
                    )
                    .into();
                    if let Some(message) = e.data.get_mut("botMessage").and_then(Value::as_object_mut) {
                        message.insert(
                            "detail".into(),
                            "Interrupted by host restart. Partial work may have happened; check before retrying."
                                .into(),
                        );
                    }
                    e.data["style"] = "error".into();
                    "failed"
                } else if e.kind == EntryKind::User.as_str() {
                    "failed"
                } else {
                    "expired"
                };
                e.data["status"] = status.into();
                self.update_entry(id, &e.data)?;
            }
        }
        Ok(ids.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::temp_store;
    use serde_json::json;

    #[test]
    fn the_owner_conversation_leaves_out_guests_and_people() {
        let s = temp_store();
        let main = Lane::main("b1");
        s.insert_entry(&main, EntryKind::User, 1, &json!({"text": "owner"})).unwrap();
        s.insert_entry(&main, EntryKind::Agent, 1, &json!({"text": "to owner", "final": true})).unwrap();
        s.insert_entry(&main, EntryKind::User, 2, &json!({"text": "guest", "sender": {"botId": "g"}})).unwrap();
        s.insert_entry(&main, EntryKind::Agent, 2, &json!({"text": "to guest", "final": true})).unwrap();
        s.insert_entry(&main, EntryKind::User, 3, &json!({"text": "sam", "person": "sam"})).unwrap();
        s.insert_entry(&main, EntryKind::Agent, 3, &json!({"text": "to sam", "final": true})).unwrap();
        s.insert_entry(&main, EntryKind::User, 4, &json!({"text": "owner again"})).unwrap();
        s.insert_entry(&main, EntryKind::Agent, 4, &json!({"text": "narration", "final": false})).unwrap();
        let texts: Vec<String> = s
            .owner_conversation_since("b1", 0, 50)
            .unwrap()
            .into_iter()
            .map(|e| e.data["text"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(texts, ["owner", "to owner", "owner again"]);
    }

    #[test]
    fn a_bots_thread_record_holds_only_that_bots_words_and_the_replies_to_them() {
        let s = temp_store();
        let chat = Lane::main("c1");
        let (rex, other) = (json!({"botId": "rex"}), json!({"botId": "other"}));
        s.insert_entry(&chat, EntryKind::User, 1, &json!({"text": "rex asks", "sender": rex})).unwrap();
        s.insert_entry(&chat, EntryKind::Agent, 1, &json!({"text": "to rex", "final": true})).unwrap();
        s.insert_entry(&chat, EntryKind::Agent, 1, &json!({"text": "narration", "final": false})).unwrap();
        s.insert_entry(&chat, EntryKind::User, 2, &json!({"text": "other bot", "sender": other})).unwrap();
        s.insert_entry(&chat, EntryKind::Agent, 2, &json!({"text": "to other", "final": true})).unwrap();
        s.insert_entry(&chat, EntryKind::User, 3, &json!({"text": "owner typed in the thread"})).unwrap();
        s.insert_entry(&chat, EntryKind::Agent, 3, &json!({"text": "to owner", "final": true})).unwrap();
        s.insert_entry(&chat, EntryKind::User, 4, &json!({"text": "sam", "person": "sam"})).unwrap();
        s.insert_entry(&chat, EntryKind::Agent, 4, &json!({"text": "to sam", "final": true})).unwrap();
        // Rex's words in another chat are not this chat's record, and a later ask is read after the bookmark.
        s.insert_entry(&Lane::main("c2"), EntryKind::User, 1, &json!({"text": "elsewhere", "sender": rex})).unwrap();
        let later = s.insert_entry(&chat, EntryKind::User, 5, &json!({"text": "rex again", "sender": rex})).unwrap();
        let texts = |after: i64| -> Vec<String> {
            s.bot_thread_since("c1", "rex", after, 50)
                .unwrap()
                .into_iter()
                .map(|e| e.data["text"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(texts(0), ["rex asks", "to rex", "rex again"]);
        assert_eq!(texts(later.seq - 1), ["rex again"]);
        assert_eq!(s.bot_thread_since("c1", "nobody", 0, 50).unwrap().len(), 0);
    }

    #[test]
    fn a_fresh_sync_brings_the_root_of_a_thread_whose_replies_fill_the_window() {
        let s = temp_store();
        let root =
            s.insert_entry(&Lane::main("b1"), EntryKind::User, 1, &json!({"text": "task", "task": true})).unwrap();
        s.insert_entry(&Lane::main("b1"), EntryKind::User, 2, &json!({"text": "other chat"})).unwrap();
        let thread = Lane::in_thread("b1", &root.id);
        for i in 0..5 {
            s.insert_entry(&thread, EntryKind::Agent, 1, &json!({"text": format!("reply {i}"), "final": true}))
                .unwrap();
        }
        let ids = |cap| -> Vec<String> {
            s.entries_since(0, cap).unwrap().into_iter().map(|e| e.data["text"].as_str().unwrap().to_owned()).collect()
        };
        // The newest 3 are all replies; the old root rides along, and the main chat row outside the window does not.
        assert_eq!(ids(3), ["task", "reply 2", "reply 3", "reply 4"]);
    }

    #[test]
    fn an_apps_fresh_catch_up_ranks_main_chat_and_replies_apart_and_stays_exact_with_a_cursor() {
        let s = temp_store();
        let root =
            s.insert_entry(&Lane::main("b1"), EntryKind::User, 1, &json!({"text": "task", "task": true})).unwrap();
        for i in 0..4 {
            s.insert_entry(&Lane::main("b1"), EntryKind::User, 1, &json!({"text": format!("main {i}")})).unwrap();
        }
        let thread = Lane::in_thread("b1", &root.id);
        for i in 0..5 {
            s.insert_entry(&thread, EntryKind::Agent, 1, &json!({"text": format!("reply {i}"), "final": true}))
                .unwrap();
        }
        let texts = |rows: Vec<Entry>| -> Vec<String> {
            rows.into_iter().map(|e| e.data["text"].as_str().unwrap().to_owned()).collect()
        };
        // The busy task's replies don't push the chat's own newest messages out; its old root rides along.
        assert_eq!(texts(s.catch_up_since(0, 2).unwrap()), ["task", "main 2", "main 3", "reply 3", "reply 4"]);
        // With a cursor nothing is cut.
        assert_eq!(texts(s.catch_up_since(root.rev, 2).unwrap()).len(), 9);
    }

    #[test]
    fn a_fresh_catch_up_stays_bounded_however_long_the_history() {
        let s = temp_store();
        // 10,000 entries over 20 chats, a quarter of them thread replies under a few tasks per chat.
        for chat in 0..20 {
            let main = Lane::main(&format!("b{chat}"));
            let mut root = None;
            for i in 0..500 {
                if i % 4 == 3 {
                    let r: &Entry = root.as_ref().unwrap();
                    let lane = Lane::in_thread(&r.bot_id, &r.id);
                    s.insert_entry(&lane, EntryKind::Agent, 1, &json!({"text": "reply", "final": true})).unwrap();
                } else {
                    let e =
                        s.insert_entry(&main, EntryKind::User, 1, &json!({"text": "m", "task": i % 100 == 0})).unwrap();
                    if i % 100 == 0 {
                        root = Some(e);
                    }
                }
            }
        }
        let cold = s.catch_up_since(0, 40).unwrap();
        let old = s.entries_since(0, 200).unwrap();
        let bytes = |rows: &[Entry]| serde_json::to_vec(rows).unwrap().len();
        println!(
            "10k entries over 20 chats: cold catch-up {} entries, {} B (was {}, {} B)",
            cold.len(),
            bytes(&cold),
            old.len(),
            bytes(&old)
        );
        assert!(cold.len() <= 20 * (40 + 40 + 5), "{}", cold.len());
        for chat in 0..20 {
            let id = format!("b{chat}");
            let main = cold.iter().filter(|e| e.bot_id == id && e.thread_id.is_none()).count();
            assert!((40..=45).contains(&main), "{id}: {main} main rows");
        }
    }

    #[test]
    fn restart_expires_pending_cards_and_queued_sends() {
        let s = temp_store();
        s.insert_entry(&Lane::main("b1"), EntryKind::Permission, 1, &serde_json::json!({"status": "pending"})).unwrap();
        let q =
            s.insert_entry(&Lane::main("b1"), EntryKind::User, 2, &serde_json::json!({"status": "queued"})).unwrap();
        s.insert_entry(&Lane::main("b1"), EntryKind::User, 1, &serde_json::json!({"status": "sent"})).unwrap();
        assert_eq!(s.expire_pending().unwrap(), 2);
        assert_eq!(s.entry(&q.id).unwrap().data["status"], "failed");
        assert_eq!(s.expire_pending().unwrap(), 0, "idempotent");
    }

    #[test]
    fn bot_conversation_lists_one_peers_notices_oldest_first() {
        let s = temp_store();
        let notice = |bot: &str, source: &str, target: &str, text: &str| {
            let data = json!({"text": text, "sourceBotId": source, "targetBotId": target,
                "botMessage": {"sourceBotId": source, "targetBotId": target, "text": text}});
            s.insert_entry(&Lane::main(bot), EntryKind::Notice, 1, &data).unwrap();
        };
        notice("a", "a", "b", "first");
        notice("a", "a", "c", "other peer");
        notice("a", "b", "a", "second");
        notice("b", "a", "b", "other chat");
        s.insert_entry(&Lane::main("a"), EntryKind::Notice, 1, &json!({"text": "plain"})).unwrap();
        let old = s
            .insert_entry(
                &Lane::main("a"),
                EntryKind::Notice,
                1,
                &json!({"text": "Messaged b: old", "heading": "Messaged b: old", "delegationId": "old",
                "sourceBotId": "a", "targetBotId": "b", "status": "completed"}),
            )
            .unwrap();
        let old_data = old.data.clone();
        let texts: Vec<_> = s
            .bot_conversation("a", "b", 10)
            .unwrap()
            .into_iter()
            .map(|e| e.data["text"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(texts, ["first", "second"]);
        assert_eq!(s.entry(&old.id).unwrap().data, old_data, "existing notice is untouched");
        assert_eq!(s.bot_conversation("a", "b", 1).unwrap().len(), 1, "limit keeps the newest");
    }
}
