//! The `bots` table: roster rows, sessions, read marks and unread counts.

use super::model::{BotConfig, BotRow, EntryKind, LastMessage, ReadScope, Sender};
use super::{Store, logged, next_rev};
use crate::LockExt;
use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use serde_json::Value;

/// Raw `bots` row before the config JSON is parsed.
type RawBot = (String, String, i64, bool, Option<String>, i64);

fn row_bot(r: &rusqlite::Row) -> rusqlite::Result<RawBot> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)? != 0, r.get(4)?, r.get(5)?))
}

/// A stored config that no longer parses is skipped (and logged) rather than failing every listing.
fn parse_bot((id, cfg, rev, deleted, session_id, read_rev): RawBot) -> Option<BotRow> {
    match serde_json::from_str(&cfg) {
        Ok(config) => Some(BotRow { config, rev, deleted, session_id, read_rev }),
        Err(error) => {
            tracing::warn!(bot = %id, %error, "skipping unreadable bot config");
            None
        }
    }
}

const BOT_COLS: &str = "id, config, rev, deleted, session_id, read_rev";

/// The lead of room `room` as stored, on a connection the caller holds; none for a missing or deleted room.
pub(super) fn stored_lead(c: &rusqlite::Connection, room: &str) -> Result<Option<String>> {
    let row = c.query_row(&format!("SELECT {BOT_COLS} FROM bots WHERE id = ?1"), [room], row_bot).optional()?;
    Ok(row.and_then(parse_bot).filter(|b| !b.deleted).and_then(|b| b.config.lead))
}

/// Every row, read on a connection the caller holds (a transaction of its own).
pub(super) fn bots_in(c: &rusqlite::Connection) -> Result<Vec<BotRow>> {
    let mut st = c.prepare(&format!("SELECT {BOT_COLS} FROM bots"))?;
    let rows = st.query_map([], row_bot)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows.into_iter().filter_map(parse_bot).collect())
}

impl Store {
    pub fn bots(&self) -> Result<Vec<BotRow>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!("SELECT {BOT_COLS} FROM bots"))?;
        let rows = st.query_map([], row_bot)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.into_iter().filter_map(parse_bot).collect())
    }

    pub fn bot(&self, id: &str) -> Result<Option<BotRow>> {
        let c = self.db.locked();
        let row = c.query_row(&format!("SELECT {BOT_COLS} FROM bots WHERE id = ?1"), [id], row_bot).optional()?;
        Ok(row.and_then(parse_bot))
    }

    /// The live bot whose main chat runs session `sid` (`bots.session_id`, where `set_session` keeps it). An empty id
    /// matches nothing, and a deleted bot's row has no session. The lowest id answers if two rows ever name one session.
    pub fn bot_by_session(&self, sid: &str) -> Result<Option<BotRow>> {
        if sid.is_empty() {
            return Ok(None);
        }
        let c = self.db.locked();
        let row = c
            .query_row(
                &format!("SELECT {BOT_COLS} FROM bots WHERE session_id = ?1 AND deleted = 0 ORDER BY id LIMIT 1"),
                [sid],
                row_bot,
            )
            .optional()?;
        Ok(row.and_then(parse_bot))
    }

    /// Refuses to change a room's lead while the room has a live goal, checked under the connection lock the write holds:
    /// `team_goal_add` reads the lead under that lock too, so the two never interleave (S6). The callers' own checks give
    /// the wording; this one closes the window between their check and the write.
    pub fn save_bot(&self, cfg: &BotConfig) -> Result<i64> {
        save_row(&self.db.locked(), cfg)
    }

    /// Saves the new group `cfg` made for the app's request `request`, or answers the group that request already made
    /// (also one deleted since): the check, the row and the request's record are one transaction, so a lost answer and a
    /// second try, or two tries at once, leave one group.
    pub fn save_requested_group(&self, cfg: &BotConfig, request: &str) -> Result<Option<String>> {
        let mut c = self.db.locked();
        let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let key = request_key(request);
        let made = tx.query_row("SELECT v FROM kv WHERE k = ?1", [&key], |r| r.get(0)).optional()?;
        if made.is_some() {
            return Ok(made);
        }
        save_row(&tx, cfg)?;
        tx.execute("INSERT INTO kv(k, v) VALUES(?1, ?2)", params![key, cfg.id])?;
        tx.commit()?;
        Ok(None)
    }

    /// The group the app's request `request` made, if it made one.
    pub fn requested_group(&self, request: &str) -> Option<String> {
        self.kv_get(&request_key(request))
    }

    pub fn touch_bot(&self, id: &str) -> Result<i64> {
        let c = self.db.locked();
        let rev = next_rev(&c)?;
        c.execute("UPDATE bots SET rev = ?2 WHERE id = ?1", params![id, rev])?;
        Ok(rev)
    }

    pub fn delete_bot(&self, id: &str) -> Result<i64> {
        let c = self.db.locked();
        let rev = next_rev(&c)?;
        c.execute("UPDATE bots SET rev = ?2, deleted = 1, session_id = NULL WHERE id = ?1", params![id, rev])?;
        // The roles it held in rooms, and (if it is a room) the room's own.
        c.execute("DELETE FROM room_roles WHERE holder = ?1 OR room = ?1", [id])?;
        c.execute("DELETE FROM kv WHERE k IN (SELECT 'read.' || id FROM entries WHERE bot_id = ?1)", [id])?;
        // The people's read markers of a room (`Store::mark_room_read`).
        c.execute("DELETE FROM kv WHERE substr(k, 1, length(?1) + 10) = 'roomread.' || ?1 || '.'", [id])?;
        c.execute("DELETE FROM kv WHERE substr(k, 1, length(?1) + 10) = 'roommute.' || ?1 || '.'", [id])?;
        // The owner's read marks of a group's people lines (`mark_seq`): the chat's and its threads'.
        c.execute(
            "DELETE FROM kv WHERE k = 'readseq.' || ?1 OR substr(k, 1, length(?1) + 9) = 'readseq.' || ?1 || '.'",
            [id],
        )?;
        // Its threads' summaries go with it, and stay gone (a late write is refused).
        let mut threads: Vec<String> = c
            .prepare("SELECT DISTINCT thread_id FROM entries WHERE bot_id = ?1 AND thread_id IS NOT NULL")?
            .query_map([id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        threads.push(format!("main:{id}"));
        kith_mem::summary::forget_threads(&c, &threads, super::now_ms())?;
        c.execute("DELETE FROM entries WHERE bot_id = ?1", [id])?;
        kith_mem::store::drop_bot(&c, id)?;
        // Its tidying bookmark, notices' revisions and the record of its moved memory.
        c.execute("DELETE FROM kv WHERE k GLOB ?1", [format!("memory.*{id}*")])?;
        // Lane state (see `lane_key`) it owned, or that bots kept in it.
        c.execute("DELETE FROM kv WHERE k GLOB ?1 OR k GLOB ?2", [format!("lane.*.{id}@*"), format!("lane.*@{id}*")])?;
        // ponytail: snapshots of replaced sessions stay until the bot goes; prune by session if kv grows.
        c.execute(
            "DELETE FROM kv WHERE k GLOB ?1 OR k GLOB ?2",
            [format!("context.{id}.*"), format!("context.epoch.{id}.*")],
        )?;
        Ok(rev)
    }

    pub fn set_session(&self, id: &str, session: Option<&str>) -> Result<()> {
        let c = self.db.locked();
        c.execute("UPDATE bots SET session_id = ?2 WHERE id = ?1", params![id, session])?;
        Ok(())
    }

    /// Main chat read: bumps the bot's `read_rev`. A thread never opened counts from `read_rev`
    /// (see `unread`), so it keeps the old one: reading the chat doesn't read its threads.
    pub fn mark_read(&self, id: &str) -> Result<i64> {
        let c = self.db.locked();
        let rev = next_rev(&c)?;
        c.execute(
            "INSERT OR IGNORE INTO kv(k, v)
             SELECT DISTINCT 'read.' || thread_id, (SELECT read_rev FROM bots WHERE id = ?1)
             FROM entries WHERE bot_id = ?1 AND thread_id IS NOT NULL",
            [id],
        )?;
        c.execute("UPDATE bots SET read_rev = ?2, rev = ?2 WHERE id = ?1", params![id, rev])?;
        mark_seq(&c, "thread_id IS NULL", &[&id])?;
        Ok(rev)
    }

    /// One thread read (kv `read.<root>`); the bot's row changes too, since its badge does.
    pub fn mark_thread_read(&self, id: &str, root: &str) -> Result<i64> {
        let c = self.db.locked();
        let rev = next_rev(&c)?;
        c.execute("UPDATE bots SET rev = ?2 WHERE id = ?1", params![id, rev])?;
        c.execute(
            "INSERT INTO kv(k, v) VALUES(?1, ?2) ON CONFLICT(k) DO UPDATE SET v = ?2",
            params![format!("read.{root}"), rev.to_string()],
        )?;
        mark_seq(&c, "thread_id = ?2", &[&id, &root])?;
        Ok(rev)
    }

    /// The main chat and every thread read.
    pub fn mark_all_read(&self, id: &str) -> Result<i64> {
        let rev = self.mark_read(id)?;
        let c = self.db.locked();
        c.execute(
            "UPDATE kv SET v = ?2 WHERE k IN (SELECT 'read.' || id FROM entries WHERE bot_id = ?1 AND thread_id IS NULL)",
            params![id, rev.to_string()],
        )?;
        mark_seq(&c, "thread_id IS NOT NULL", &[&id])?;
        Ok(rev)
    }

    /// The newest `seq` the owner has read of a group's main chat (`thread` is `None`) or of one thread, which is what
    /// people's lines are unread against: kv `readseq.<group>[.<root>]`, else the upgrade floor (schema step 43). A
    /// `seq` and not the `rev` of `read_rev`, because a reaction or a reply bumps a line's `rev` without its being new.
    pub fn owner_read_seq(&self, id: &str, thread: Option<&str>) -> i64 {
        let key = thread.map_or_else(|| format!("readseq.{id}"), |t| format!("readseq.{id}.{t}"));
        self.kv_get(&key).or_else(|| self.kv_get("unread.floor")).and_then(|v| v.parse().ok()).unwrap_or(0)
    }

    /// Final agent messages + pending permission cards newer than what the user has read in
    /// `scope`. A thread counts from when it was last read (never read: the main chat's `read_rev`). A thread root or a
    /// reacted-to message of these doesn't count again when it changes: the user replied or reacted, so they have seen it.
    ///
    /// In a group, people's messages too (`sender.person`; none is the owner's own and a bot guest's `botId` is not
    /// counted), not unsent: those newer by `seq` than [`Self::owner_read_seq`] of their chat or thread, whatever
    /// reactions or replies others put on them (the owner's own reaction reads them, `Hub::react_as`).
    pub fn unread(&self, id: &str, read_rev: i64, scope: ReadScope) -> i64 {
        self.unread_counts(id, read_rev, scope).0
    }

    /// [`Self::unread`] and the part of it people wrote (a group's `unreadPeople`).
    pub fn unread_counts(&self, id: &str, read_rev: i64, scope: ReadScope) -> (i64, i64) {
        let mut args: Vec<&dyn rusqlite::ToSql> = vec![&id, &read_rev];
        let filter = match &scope {
            // Aside lines stay out of the main chat's count; a thread under an aside root keeps its own, so a room
            // still shows unread replies.
            ReadScope::All => "AND aside = 0",
            ReadScope::Chat => "AND thread_id IS NULL AND aside = 0",
            ReadScope::Thread(root) => {
                args.push(root);
                "AND thread_id = ?3"
            }
        };
        let c = self.db.locked();
        let n = c.query_row(
            &format!(
                "SELECT COUNT(*), COALESCE(SUM(kind = 'user'), 0) FROM entries WHERE bot_id = ?1 {filter} AND
                   ((kind = 'user' AND json_extract(data, '$.sender.person') IS NOT NULL
                     AND json_extract(data, '$.sender.botId') IS NULL
                     AND COALESCE(json_extract(data, '$.status'), '') NOT IN ('unsent', 'cancelled')
                     AND seq > COALESCE(
                       (SELECT CAST(v AS INTEGER) FROM kv WHERE k = 'readseq.' || ?1 || COALESCE('.' || thread_id, '')),
                       (SELECT CAST(v AS INTEGER) FROM kv WHERE k = 'unread.floor'), 0)
                     AND EXISTS(SELECT 1 FROM bots WHERE id = ?1 AND json_extract(config, '$.kind') = 'group')) OR
                    (((kind = 'agent' AND json_extract(data, '$.final') = 1) OR
                      (kind = 'permission' AND json_extract(data, '$.status') = 'pending')) AND
                     json_extract(data, '$.reactions') IS NULL AND
                     CASE WHEN thread_id IS NULL THEN rev > ?2 AND json_extract(data, '$.thread') IS NULL
                          ELSE rev > COALESCE((SELECT CAST(v AS INTEGER) FROM kv WHERE k = 'read.' || thread_id), ?2)
                     END))"
            ),
            args.as_slice(),
            |r| Ok((r.get(0)?, r.get(1)?)),
        );
        logged("unread", n).unwrap_or_default()
    }

    /// Roots whose summary shows unread replies.
    pub fn unread_roots(&self, id: &str) -> Vec<String> {
        let c = self.db.locked();
        let roots = c
            .prepare("SELECT id FROM entries WHERE bot_id = ?1 AND json_extract(data, '$.thread.unread') > 0")
            .and_then(|mut st| st.query_map([id], |r| r.get(0))?.collect());
        logged("unread roots", roots).unwrap_or_default()
    }

    /// The newest thread summary on a root of this bot, with who may see it: `(text, audience)`. A forgotten thread's
    /// row carries none (the host strips it), so none is returned for it.
    pub fn last_thread_summary(&self, id: &str) -> Option<(String, String)> {
        let c = self.db.locked();
        let row = c.query_row(
            "SELECT json_extract(data, '$.thread.summary.text'), json_extract(data, '$.thread.summaryAudience')
             FROM entries WHERE bot_id = ?1 AND thread_id IS NULL AND
               json_extract(data, '$.thread.summary.text') IS NOT NULL
             ORDER BY json_extract(data, '$.thread.summary.writtenAt') DESC, seq DESC LIMIT 1",
            [id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default())),
        );
        logged("last thread summary", row.optional()).flatten().filter(|(t, _)| !t.is_empty())
    }

    /// Newest chat-visible line in the main chat or a task's thread for the roster preview, with its
    /// author (a group reply names the bot that wrote it) or, for a `user` entry that is not the owner's, its sender.
    pub fn last_message(&self, id: &str) -> Option<LastMessage> {
        let c = self.db.locked();
        let row = c.query_row(
            "SELECT kind, data, updated_at FROM entries WHERE bot_id = ?1 AND aside = 0 AND
               (thread_id IS NULL OR EXISTS (SELECT 1 FROM entries root WHERE root.id = entries.thread_id AND
                 json_extract(root.data, '$.task') = 1)) AND
               (kind = 'user' OR (kind = 'agent' AND json_extract(data, '$.final') = 1))
             ORDER BY seq DESC LIMIT 1",
            [id],
            |r| {
                let kind: String = r.get(0)?;
                let data: String = r.get(1)?;
                let at: i64 = r.get(2)?;
                let data = serde_json::from_str::<Value>(&data).unwrap_or_default();
                let mut text = data["text"].as_str().unwrap_or_default().to_owned();
                // A files-only message previews as its file names.
                if text.is_empty() {
                    let names: Vec<&str> = data["attachments"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|a| a["name"].as_str())
                        .collect();
                    text = names.join(", ");
                }
                let author =
                    (kind != EntryKind::User.as_str()).then(|| data["author"].as_str().unwrap_or(id).to_owned());
                let from = &data["sender"];
                let name = from["name"].as_str().unwrap_or_default().to_owned();
                let sender = match (from["botId"].as_str(), from["person"].as_str()) {
                    (Some(id), _) => Some(Sender::Bot { id: id.to_owned(), name }),
                    (None, Some(id)) => Some(Sender::Person { id: id.to_owned(), name }),
                    (None, None) => None,
                };
                let unsent = data["status"] == "unsent";
                Ok(LastMessage { text, at, author, sender, unsent })
            },
        );
        logged("last message", row.optional()).flatten()
    }
}

/// Moves the owner's `readseq` marks ([`Store::owner_read_seq`]) of a group to the newest line of each place of it that
/// `places` picks (`?1` is the group). Other chats have no people's lines and get none.
fn mark_seq(c: &rusqlite::Connection, places: &str, args: &[&dyn rusqlite::ToSql]) -> Result<()> {
    c.execute(
        &format!(
            "INSERT INTO kv(k, v)
             SELECT 'readseq.' || bot_id || COALESCE('.' || thread_id, ''), MAX(seq) FROM entries
             WHERE bot_id = ?1 AND {places}
               AND EXISTS(SELECT 1 FROM bots WHERE id = ?1 AND json_extract(config, '$.kind') = 'group')
             GROUP BY thread_id
             ON CONFLICT(k) DO UPDATE SET v = excluded.v"
        ),
        args,
    )?;
    Ok(())
}

fn request_key(request: &str) -> String {
    format!("newgroup.{request}")
}

/// The write of [`Store::save_bot`], on a connection the caller holds.
fn save_row(c: &rusqlite::Connection, cfg: &BotConfig) -> Result<i64> {
    if cfg.is_group() && stored_lead(c, &cfg.id)? != cfg.lead {
        let live: i64 = c.query_row(
            "SELECT COUNT(*) FROM team_goals WHERE room = ?1 AND state IN ('open', 'stuck', 'paused')",
            [&cfg.id],
            |r| r.get(0),
        )?;
        anyhow::ensure!(live == 0, "this room has a goal in progress: stop it or finish it first");
    }
    let rev = next_rev(c)?;
    c.execute(
        "INSERT INTO bots(id, rev, config) VALUES(?1, ?2, ?3)
         ON CONFLICT(id) DO UPDATE SET rev = ?2, config = ?3 WHERE deleted = 0",
        params![cfg.id, rev, serde_json::to_string(cfg)?],
    )?;
    if cfg.is_group() {
        // An agent this member list no longer has holds no role of the room: gone in the same write (see `room_roles`).
        c.execute(
            "DELETE FROM room_roles WHERE room = ?1 AND holder NOT IN (SELECT value FROM json_each(?2))",
            params![cfg.id, serde_json::to_string(&cfg.members)?],
        )?;
    }
    Ok(rev)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::model::{BotKind, EntryKind, Lane, Permission};
    use crate::store::tests::temp_store;

    #[test]
    fn rev_sync_and_unread() {
        let s = temp_store();
        let cfg = BotConfig {
            id: "b1".into(),
            kind: BotKind::Agent,
            members: vec![],
            name: "Rev".into(),
            description: String::new(),
            avatar_color: "blue".into(),
            avatar_shape: "blob".into(),
            avatar_source: "auto".into(),
            backend: "claude".into(),
            command: None,
            cwd: "/tmp".into(),
            permission: Permission::Ask,
            model: None,
            model_options: std::collections::BTreeMap::new(),
            pinned: false,
            position: 0,
            hidden: false,
            notify: None,
            connectors: vec![],
            skills: vec![],
            computer: false,
            shared_memory: None,
            harness_memory: false,
            row_shows_summary: false,
            labels: vec![],
            auto_name: false,
            tasks: None,
            hq_agent: None,
            builtin: false,
            project: None,
            person: None,
            merged_into: None,
            lead: None,
            created_at: 0,
        };
        s.save_bot(&cfg).unwrap();
        let u = s.insert_entry(&Lane::main("b1"), EntryKind::User, 1, &serde_json::json!({"text": "hi"})).unwrap();
        let a = s
            .insert_entry(&Lane::main("b1"), EntryKind::Agent, 1, &serde_json::json!({"text": "yo", "final": false}))
            .unwrap();
        assert!(a.rev > u.rev);
        assert_eq!(s.unread("b1", 0, ReadScope::All), 0, "narration is not unread");
        let a2 = s.update_entry(&a.id, &serde_json::json!({"text": "yo!", "final": true})).unwrap().unwrap();
        assert_eq!(s.unread("b1", 0, ReadScope::All), 1);
        assert_eq!(s.entries_since(a2.rev - 1, 500).unwrap().len(), 1);
        assert_eq!(s.entries_since(0, 1).unwrap().len(), 1, "fresh sync is capped per bot");
        assert_eq!(s.last_message("b1").unwrap().text, "yo!");
        let r = s.mark_read("b1").unwrap();
        assert_eq!(s.unread("b1", r, ReadScope::All), 0);
        assert_eq!(s.history("b1", a.seq, 10).unwrap().len(), 1);
        assert_eq!(s.bot("b1").unwrap().unwrap().config.permission, Permission::Ask);
        assert!(s.bot("missing").unwrap().is_none());

        // Reading the chat leaves a thread nobody opened unread.
        let reply = serde_json::json!({"text": "done", "final": true});
        s.insert_entry(&Lane::in_thread("b1", &u.id), EntryKind::Agent, 2, &reply).unwrap();
        let r = s.mark_read("b1").unwrap();
        assert_eq!(s.unread("b1", r, ReadScope::Thread(&u.id)), 1);
        assert_eq!(s.unread("b1", r, ReadScope::All), 1);

        // The roster previews a task's answer, never a reply in a plain thread.
        assert_eq!(s.last_message("b1").unwrap().text, "yo!");
        let task =
            s.insert_entry(&Lane::main("b1"), EntryKind::User, 3, &serde_json::json!({"text": "deploy", "task": true}));
        let task = task.unwrap();
        let answer = serde_json::json!({"text": "deployed", "final": true});
        s.insert_entry(&Lane::in_thread("b1", &task.id), EntryKind::Agent, 3, &answer).unwrap();
        assert_eq!(s.last_message("b1").unwrap().text, "deployed");

        // Deleting the bot takes its thread summaries (a thread's and the chat's) with it, however often.
        let put = |thread: &str| {
            s.memory_write(|c, now, _| {
                let sum = kith_mem::summary::Summary {
                    thread_id: thread.into(),
                    room: "1:1:kith:owner".into(),
                    agent: "kith".into(),
                    audience: "owner".into(),
                    projects: vec![],
                    text: "Fine.".into(),
                    links: vec![],
                    covered_seq: 1,
                    reason: kith_mem::summary::Reason::End,
                    written_at: now,
                    cost_via: "summary".into(),
                };
                Ok(kith_mem::summary::put(c, &sum).is_ok())
            })
            .unwrap()
        };
        assert!(put(&u.id) && put("main:b1"));
        let has = |thread: &str| s.memory_read(|c| Ok(kith_mem::summary::get(c, thread)?.is_some())).unwrap();

        // A deleted bot stays deleted, and its winding-down actor leaves no lines behind.
        s.delete_bot("b1").unwrap();
        assert!(s.insert_entry(&Lane::main("b1"), EntryKind::Notice, 3, &reply).is_err());
        s.save_bot(&cfg).unwrap();
        assert!(s.bot("b1").unwrap().unwrap().deleted);
        assert!(!has(&u.id) && !has("main:b1"));
        s.delete_bot("b1").unwrap();
        assert!(!has(&u.id) && !has("main:b1"));
        assert!(!put(&u.id), "a late summary is refused");
    }
}
