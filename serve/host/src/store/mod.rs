//! SQLite persistence. Every mutation stamps a global, monotonically increasing
//! `rev`; clients sync with `since: rev` and never need a separate event log.
//!
//! Calls are synchronous. They're single-row or indexed queries measured in
//! microseconds, so async callers use them directly; the one bulk read (a fresh
//! client's catch-up) is capped per bot, and the history search runs through `spawn_blocking`.

#[cfg(test)]
mod agent_name_tests;
mod agent_rename;
mod aside;
mod botguests;
mod bots;
mod cards;
mod catch_up;
mod connect_cards;
mod contacts;
mod conversations;
mod devices;
mod entries;
mod followups;
mod invite_made;
mod left;
mod member_topics;
mod memory;
mod model;
mod names;
mod pause_makers;
mod pc_agents;
mod pc_topics;
mod peers;
mod people;
mod person_chats;
mod photos;
mod posts;
mod room_bots;
mod room_people;
mod room_roles;
mod room_routines;
mod room_secrets;
mod schema;
mod send_rec;
mod session_grants;
mod share;
mod suspended;
mod team;
mod threads;

#[cfg(test)]
mod aside_tests;
mod room_topics;
mod topic_assign;
#[cfg(test)]
mod topic_assign_tests;
mod topic_names;
#[cfg(test)]
mod topic_names_tests;
mod topic_reads;
mod topics;

pub use agent_rename::{Applied, Homes, Outcome, RenameRec};
pub use botguests::{BotConversation, BotGuest, BotInvite, BotState};
pub use cards::{Answered, Card, CardState, NewCard, Opened};
pub use connect_cards::ConnectRow;
pub use contacts::PcContact;
#[cfg(test)]
pub use conversations::RoomQueue;
pub use conversations::{Charge, ConvState, Conversation, EndedWhy};
pub use devices::{Device, DeviceSource, PushTicket, Scope};
pub use followups::FollowUp;
pub use invite_made::InviteMade;
pub use left::{LeftAgent, PeopleLeft};
#[cfg(test)]
pub use model::{AgentName, Permission};
pub use model::{BotConfig, BotKind, BotRow, Entry, EntryKind, Lane, ReadScope, Sender, is_person_message, lane_key};
pub use model::{native_ids, native_refusal};
pub use pause_makers::MADE_HERE;
pub use pc_agents::{ASK as PC_ASK, PcAgent, PcRun, WORK as PC_WORK};
pub use peers::{PeerIn, PeerOut};
pub use people::{Invite, Membership, PersonRow};
pub use person_chats::{BAD as PC_BAD, OK as PC_OK, PcMessage};
pub use photos::{OWNER as PHOTO_OWNER, Photo};
pub use posts::{Ended, Post, topic_of};
pub use room_bots::RoomPoint;
pub use room_people::Stay;
pub use room_routines::{RoomRoutineRow, RoomRunRow};
pub use room_secrets::{RoomSecret, SecretTo};
pub use session_grants::{NewSessionGrant, SessionGrant};
pub use suspended::HandleRevoke;
#[cfg(test)]
pub use suspended::Moved;
pub use team::{Delivery, NOSTART_REASON, PrSeen, Snapshot, TeamGoal, TeamItem, Wake};
pub use topic_names::agent_title;

use crate::LockExt;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use std::sync::Mutex;

pub struct Store {
    db: Mutex<Connection>,
    pub(crate) connector_lock: Mutex<()>,
    /// The vault (market/vault.rs): sealed values live in the core's secrets envelope, not in this database.
    pub(crate) vault: crate::market::vault::Vault,
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Logs a failed read and treats it as "nothing there" — for the read paths that feed
/// best-effort details (previews, unread badges), where one bad query mustn't fail a request.
fn logged<T>(what: &str, r: rusqlite::Result<T>) -> Option<T> {
    r.map_err(|error| tracing::warn!(%error, what, "database read failed")).ok()
}

fn next_rev(c: &Connection) -> Result<i64> {
    Ok(c.query_row(
        "INSERT INTO kv(k, v) VALUES('rev', '1') ON CONFLICT(k) DO UPDATE SET v = CAST(v AS INTEGER) + 1 RETURNING CAST(v AS INTEGER)",
        [],
        |r| r.get(0),
    )?)
}

impl Store {
    /// Durable control state must distinguish a missing key from a failed read.
    pub fn kv_read(&self, k: &str) -> Result<Option<String>> {
        Ok(self.db.locked().query_row("SELECT v FROM kv WHERE k = ?", [k], |r| r.get(0)).optional()?)
    }

    pub fn kv_get(&self, k: &str) -> Option<String> {
        let c = self.db.locked();
        logged("kv", c.query_row("SELECT v FROM kv WHERE k = ?", [k], |r| r.get(0)).optional()).flatten()
    }

    pub fn kv_set(&self, k: &str, v: &str) -> Result<()> {
        let c = self.db.locked();
        c.execute("INSERT INTO kv(k, v) VALUES(?1, ?2) ON CONFLICT(k) DO UPDATE SET v = ?2", params![k, v])?;
        Ok(())
    }

    /// Takes the key `k` for `v` when nobody has it: `false` when it is taken. The store's own unique key, so two callers at
    /// once cannot both win.
    pub fn kv_claim(&self, k: &str, v: &str) -> Result<bool> {
        let n = self.db.locked().execute("INSERT OR IGNORE INTO kv(k, v) VALUES(?1, ?2)", params![k, v])?;
        Ok(n > 0)
    }

    pub fn kv_delete(&self, k: &str) -> Result<()> {
        self.db.locked().execute("DELETE FROM kv WHERE k = ?1", [k])?;
        Ok(())
    }

    /// Deletes `k` only while it still holds exactly `v` (one statement): false when it holds another value or none.
    pub fn kv_delete_if(&self, k: &str, v: &str) -> Result<bool> {
        Ok(self.db.locked().execute("DELETE FROM kv WHERE k = ?1 AND v = ?2", params![k, v])? > 0)
    }

    /// Keys whose value starts with `prefix` (the old vault's records). A failed read is an error, not "none": the caller
    /// reports what it could not see.
    pub fn kv_with_value_prefix(&self, prefix: &str) -> Result<Vec<String>> {
        let c = self.db.locked();
        let mut st = c.prepare("SELECT k FROM kv WHERE substr(v, 1, length(?1)) = ?1 ORDER BY k")?;
        Ok(st.query_map([prefix], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?)
    }

    /// Keys starting with `prefix`.
    pub fn kv_prefix(&self, prefix: &str) -> Vec<String> {
        let c = self.db.locked();
        let rows = c
            .prepare("SELECT k FROM kv WHERE substr(k, 1, length(?1)) = ?1")
            .and_then(|mut st| st.query_map([prefix], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>());
        logged("kv prefix", rows).unwrap_or_default()
    }

    /// Runs raw SQL: tests break and mend writes with a trigger, standing in for a full disk.
    #[cfg(test)]
    pub fn exec_for_test(&self, sql: &str) {
        self.db.locked().execute_batch(sql).unwrap();
    }

    pub fn current_rev(&self) -> i64 {
        self.kv_get("rev").and_then(|v| v.parse().ok()).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn temp_store() -> Store {
        let dir = std::env::temp_dir().join(format!("kith-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Store::open(&dir.join("t.db")).unwrap()
    }
}
