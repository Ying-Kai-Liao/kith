//! The person-chat history this Mac keeps (`pc_messages`, `pc_read`), and what it remembers of each contact beyond
//! `pc_contacts`: who invited whom and the contact's recipient directory (phase 4a, designs/2026-11-24-app-to-design/
//! phase4a-build §4.4, §4.5). Kept in `kv` (`pc_meta`) so no migration is needed beside schema 22.
//!
//! A collected message is stored by [`Store::store_collected`] in ONE transaction for the whole batch; the caller acks the
//! cloud only after it returned (commit-then-ack). Nothing here goes through `Hub::add_entry`, which keeps an entry in
//! memory when the store fails: that would ack a message that is not durable.

use super::Store;
use crate::LockExt;
use anyhow::Result;
use kith_wire::cloud::ContactDirectory;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// kv: what the last pull said of each contact beyond the mirror: `{contactId: PcMeta}`.
const META: &str = "pc_meta";

/// A message state: stored and readable, or kept as the cloud sent it because it didn't open.
pub const OK: &str = "ok";
pub const BAD: &str = "bad";

/// What this Mac remembers of a contact besides its mirror row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PcMeta {
    /// The owner invited the other account. A cloud that doesn't say is taken as yes (#1346's behaviour).
    #[serde(default = "yes")]
    pub mine: bool,
    /// The last directory the cloud gave while the contact was live. Kept after it ends, so what is still queued can be
    /// opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory: Option<ContactDirectory>,
}

impl Default for PcMeta {
    fn default() -> Self {
        Self { mine: true, directory: None }
    }
}

const fn yes() -> bool {
    true
}

/// One message of the history. `plaintext` is the decrypted JSON body for an `ok` message and the cloud's envelope (the
/// inbox row, as JSON) for a `bad` one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PcMessage {
    pub msg_id: String,
    pub contact_id: String,
    pub epoch: i64,
    pub sender_user_id: String,
    pub sender_key: String,
    pub sender_device: Option<String>,
    pub plaintext: String,
    pub sent_at: i64,
    pub received_at: i64,
    pub state: String,
}

const COLS: &str =
    "msg_id, contact_id, epoch, sender_user_id, sender_key, sender_device, plaintext, sent_at, received_at, state";

fn row_message(r: &rusqlite::Row) -> rusqlite::Result<PcMessage> {
    Ok(PcMessage {
        msg_id: r.get(0)?,
        contact_id: r.get(1)?,
        epoch: r.get(2)?,
        sender_user_id: r.get(3)?,
        sender_key: r.get(4)?,
        sender_device: r.get(5)?,
        plaintext: r.get(6)?,
        sent_at: r.get(7)?,
        received_at: r.get(8)?,
        state: r.get(9)?,
    })
}

impl Store {
    pub(super) fn meta(&self) -> BTreeMap<String, PcMeta> {
        self.kv_get(META).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
    }

    /// What is remembered of one contact.
    pub fn contact_meta(&self, contact_id: &str) -> PcMeta {
        self.meta().remove(contact_id).unwrap_or_default()
    }

    /// Takes in a listing of the cloud's contacts into the meta, inside the caller's transaction. A contact whose
    /// listing has no directory (it ended, or an older cloud) keeps the one it had.
    pub(super) fn put_meta(tx: &rusqlite::Transaction, listed: &[kith_wire::cloud::HostContact]) -> Result<()> {
        // Read through the caller's transaction: it holds the database lock already.
        let old: BTreeMap<String, PcMeta> = tx
            .query_row("SELECT v FROM kv WHERE k = ?1", [META], |r| r.get::<_, String>(0))
            .optional()?
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default();
        let meta: BTreeMap<String, PcMeta> = listed
            .iter()
            .map(|h| {
                let directory =
                    h.directory.clone().or_else(|| old.get(&h.contact_id).and_then(|m| m.directory.clone()));
                (h.contact_id.clone(), PcMeta { mine: h.mine.unwrap_or(true), directory })
            })
            .collect();
        tx.execute(
            "INSERT INTO kv(k, v) VALUES(?1, ?2) ON CONFLICT(k) DO UPDATE SET v = ?2",
            params![META, serde_json::to_string(&meta)?],
        )?;
        Ok(())
    }

    /// Takes only the directories out of a listing, for the contacts this Mac already has: a sender it did not know yet,
    /// or a send that needs the devices as they are now. The mirror itself is the pull's to write (it applies what an
    /// ended contact means first).
    pub fn put_directories(&self, listed: &[kith_wire::cloud::HostContact]) -> Result<()> {
        let mut meta = self.meta();
        for h in listed {
            if let (Some(d), Some(m)) = (&h.directory, meta.get_mut(&h.contact_id)) {
                m.directory = Some(d.clone());
            }
        }
        self.kv_set(META, &serde_json::to_string(&meta)?)
    }

    /// Keeps the directory the cloud gave in answer to a send that named the wrong devices.
    pub fn put_directory(&self, contact_id: &str, directory: &ContactDirectory) -> Result<()> {
        let mut meta = self.meta();
        meta.entry(contact_id.to_owned()).or_default().directory = Some(directory.clone());
        self.kv_set(META, &serde_json::to_string(&meta)?)
    }

    /// All the contacts this Mac has pulled, oldest listing first.
    pub fn all_contacts(&self) -> Result<Vec<super::contacts::PcContact>> {
        let mut out = self.pc_contacts_rows()?;
        let meta = self.meta();
        for c in &mut out {
            c.mine = meta.get(&c.contact_id).is_none_or(|m| m.mine);
        }
        Ok(out)
    }

    /// The contact with this id, None when this Mac has not pulled it.
    pub fn contact_by_id(&self, contact_id: &str) -> Option<super::contacts::PcContact> {
        self.all_contacts().ok()?.into_iter().find(|c| c.contact_id == contact_id)
    }

    /// Stores a batch of collected messages in one transaction: a message already here is left as it is (a repeat, or
    /// one this Mac sent itself). Returns the ids that are new, in the batch's order. Only after this returns Ok may
    /// the cloud be told to drop the batch.
    pub fn store_collected(&self, batch: &[PcMessage]) -> Result<Vec<String>> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        let mut fresh = Vec::new();
        for m in batch {
            let n = tx.execute(
                &format!("INSERT OR IGNORE INTO pc_messages({COLS}) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)"),
                params![
                    m.msg_id,
                    m.contact_id,
                    m.epoch,
                    m.sender_user_id,
                    m.sender_key,
                    m.sender_device,
                    m.plaintext,
                    m.sent_at,
                    m.received_at,
                    m.state
                ],
            )?;
            if n == 1 {
                fresh.push(m.msg_id.clone());
            }
        }
        tx.commit()?;
        Ok(fresh)
    }

    pub fn pc_message(&self, msg_id: &str) -> Result<Option<PcMessage>> {
        let c = self.db.locked();
        Ok(c.query_row(&format!("SELECT {COLS} FROM pc_messages WHERE msg_id = ?1"), [msg_id], row_message)
            .optional()?)
    }

    /// Up to `limit` messages of a chat older than `before` (a message id; the newest when None), oldest first, and
    /// whether older ones remain. Ordered by when they were sent, then id, so a tie never skips a message.
    pub fn pc_history(&self, contact_id: &str, before: Option<&str>, limit: i64) -> Result<(Vec<PcMessage>, bool)> {
        let c = self.db.locked();
        // A `before` this Mac doesn't have starts from the newest, as no cursor: the app starts again rather than fail.
        let cursor: Option<(i64, String)> = match before {
            Some(id) => c
                .query_row(
                    "SELECT sent_at, msg_id FROM pc_messages WHERE msg_id = ?1 AND contact_id = ?2",
                    params![id, contact_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?,
            None => None,
        };
        let (at, id) = cursor.unwrap_or((i64::MAX, String::new()));
        let mut st = c.prepare(&format!(
            "SELECT {COLS} FROM pc_messages WHERE contact_id = ?1 AND (sent_at < ?2 OR (sent_at = ?2 AND msg_id < ?3))
             ORDER BY sent_at DESC, msg_id DESC LIMIT ?4"
        ))?;
        let mut rows: Vec<PcMessage> =
            st.query_map(params![contact_id, at, id, limit + 1], row_message)?.collect::<rusqlite::Result<_>>()?;
        let more = i64::try_from(rows.len()).is_ok_and(|n| n > limit);
        rows.truncate(usize::try_from(limit).unwrap_or(0));
        rows.reverse();
        Ok((rows, more))
    }

    /// The newest message of a chat.
    pub fn pc_last(&self, contact_id: &str) -> Result<Option<PcMessage>> {
        let c = self.db.locked();
        Ok(c.query_row(
            &format!("SELECT {COLS} FROM pc_messages WHERE contact_id = ?1 ORDER BY sent_at DESC, msg_id DESC LIMIT 1"),
            [contact_id],
            row_message,
        )
        .optional()?)
    }

    /// When the first message of a chat was sent: the chat's start, which a device added later is judged against.
    pub fn pc_first_sent(&self, contact_id: &str) -> Result<Option<i64>> {
        let c = self.db.locked();
        Ok(c.query_row("SELECT MIN(sent_at) FROM pc_messages WHERE contact_id = ?1", [contact_id], |r| r.get(0))?)
    }

    /// Messages of the other account (`from_user`) sent after what was read, that opened.
    pub fn pc_unread(&self, contact_id: &str, from_user: &str) -> Result<i64> {
        let c = self.db.locked();
        Ok(c.query_row(
            "SELECT COUNT(*) FROM pc_messages WHERE contact_id = ?1 AND sender_user_id = ?2 AND state = 'ok'
             AND sent_at > COALESCE((SELECT read_through FROM pc_read WHERE contact_id = ?1), 0)",
            params![contact_id, from_user],
            |r| r.get(0),
        )?)
    }

    /// Marks a chat read through a send time. It only moves forward. Returns where it stands.
    pub fn pc_mark_read(&self, contact_id: &str, through: i64) -> Result<i64> {
        let c = self.db.locked();
        Ok(c.query_row(
            "INSERT INTO pc_read(contact_id, read_through) VALUES(?1, ?2)
             ON CONFLICT(contact_id) DO UPDATE SET read_through = MAX(read_through, ?2) RETURNING read_through",
            params![contact_id, through],
            |r| r.get(0),
        )?)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::store::tests::temp_store;

    fn msg(id: &str, at: i64, from: &str, state: &str) -> PcMessage {
        PcMessage {
            msg_id: id.into(),
            contact_id: "ct_a".into(),
            epoch: 1,
            sender_user_id: from.into(),
            sender_key: "key".into(),
            sender_device: None,
            plaintext: r#"{"v":1,"text":"hi"}"#.into(),
            sent_at: at,
            received_at: at,
            state: state.into(),
        }
    }

    #[test]
    fn a_batch_is_stored_once_and_a_repeat_adds_nothing() {
        let s = temp_store();
        let batch = [msg("pm_1", 10, "user_a", OK), msg("pm_2", 20, "user_a", BAD)];
        assert_eq!(s.store_collected(&batch).unwrap(), ["pm_1", "pm_2"]);
        assert!(s.store_collected(&batch).unwrap().is_empty(), "collected twice: the second finds both there");
        assert_eq!(s.pc_message("pm_2").unwrap().unwrap().state, BAD);
    }

    #[test]
    fn a_failed_write_stores_nothing_of_the_batch() {
        let s = temp_store();
        // The second row cannot be written: the whole batch rolls back.
        s.db.locked()
            .execute_batch(
                "CREATE TRIGGER nope BEFORE INSERT ON pc_messages WHEN NEW.msg_id = 'pm_2' BEGIN SELECT RAISE(ABORT, 'no'); END;",
            )
            .unwrap();
        assert!(s.store_collected(&[msg("pm_1", 10, "user_a", OK), msg("pm_2", 20, "user_a", OK)]).is_err());
        assert!(s.pc_message("pm_1").unwrap().is_none(), "one transaction: the first row is not kept alone");
    }

    #[test]
    fn history_pages_back_from_a_message_with_ties_kept() {
        let s = temp_store();
        let batch: Vec<PcMessage> =
            (1..=5).map(|i| msg(&format!("pm_{i}"), if i >= 3 { 30 } else { i * 10 }, "user_a", OK)).collect();
        s.store_collected(&batch).unwrap();
        let (page, more) = s.pc_history("ct_a", None, 2).unwrap();
        assert_eq!(page.iter().map(|m| m.msg_id.as_str()).collect::<Vec<_>>(), ["pm_4", "pm_5"]);
        assert!(more);
        let (page, more) = s.pc_history("ct_a", Some("pm_4"), 2).unwrap();
        assert_eq!(
            page.iter().map(|m| m.msg_id.as_str()).collect::<Vec<_>>(),
            ["pm_2", "pm_3"],
            "pm_3 ties pm_4's time"
        );
        assert!(more);
        let (page, more) = s.pc_history("ct_a", Some("pm_2"), 5).unwrap();
        assert_eq!(page.len(), 1);
        assert!(!more);
        assert_eq!(s.pc_last("ct_a").unwrap().unwrap().msg_id, "pm_5");
        assert_eq!(s.pc_first_sent("ct_a").unwrap(), Some(10));
    }

    #[test]
    fn unread_counts_the_others_readable_messages_after_the_read_mark_which_only_moves_forward() {
        let s = temp_store();
        s.store_collected(&[
            msg("pm_1", 10, "user_a", OK),
            msg("pm_2", 20, "user_a", BAD),
            msg("pm_3", 30, "user_a", OK),
            msg("pm_4", 40, "user_me", OK),
        ])
        .unwrap();
        assert_eq!(s.pc_unread("ct_a", "user_a").unwrap(), 2);
        assert_eq!(s.pc_mark_read("ct_a", 10).unwrap(), 10);
        assert_eq!(s.pc_unread("ct_a", "user_a").unwrap(), 1);
        assert_eq!(s.pc_mark_read("ct_a", 5).unwrap(), 10, "never back");
    }
}
