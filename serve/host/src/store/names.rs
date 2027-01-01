//! What names are made from (`chat::names` decides them): the account's name as the last pull gave it, and the random
//! key people in a room know a person by.

use super::{Store, logged};
use crate::LockExt;
use anyhow::Result;
use rusqlite::{OptionalExtension, params};

impl Store {
    /// The name of the person's Kith account, `None` until a pull brought one.
    pub fn account_name(&self, person: &str) -> Option<String> {
        let c = self.db.locked();
        let row =
            c.query_row("SELECT account_name FROM people WHERE person_id = ?1", [person], |r| r.get(0)).optional();
        logged("account name", row).flatten().flatten()
    }

    /// Keeps the account name of a person with a row; whether it changed anything.
    pub fn set_account_name(&self, person: &str, name: &str) -> Result<bool> {
        let n = self.db.locked().execute(
            "UPDATE people SET account_name = ?2 WHERE person_id = ?1 AND account_name IS NOT ?2",
            params![person, name],
        )?;
        Ok(n > 0)
    }

    /// The person a membership is for, live or set aside.
    pub fn person_of_membership(&self, membership: &str) -> Option<String> {
        let c = self.db.locked();
        let row = c
            .query_row(
                "SELECT person_id FROM memberships WHERE membership_id = ?1
                 UNION SELECT person_id FROM suspended_memberships WHERE membership_id = ?1",
                [membership],
                |r| r.get(0),
            )
            .optional();
        logged("person of membership", row).flatten()
    }

    /// The key of the person held under `ids`, made on first use, and kept under each of those ids so a later read by
    /// any one of them finds it. Writes only a row that is missing or differs: every line of history asks. A failed
    /// read or write still answers with a random key, never with an id.
    pub fn person_key(&self, ids: &[String]) -> String {
        let c = self.db.locked();
        let find = |id: &String| {
            let row = c.query_row("SELECT key FROM person_keys WHERE person_id = ?1", [id], |r| r.get(0)).optional();
            logged("person key", row).flatten()
        };
        let had: Vec<Option<String>> = ids.iter().map(find).collect();
        let key: String = had
            .iter()
            .flatten()
            .next()
            .cloned()
            .unwrap_or_else(|| format!("p_{:016x}", u64::from_be_bytes(crate::remote::crypto::random::<8>())));
        for (id, _) in ids.iter().zip(&had).filter(|(_, had)| had.as_ref() != Some(&key)) {
            let done = c.execute(
                "INSERT INTO person_keys(person_id, key) VALUES(?1, ?2)
                 ON CONFLICT(person_id) DO UPDATE SET key = ?2 WHERE key <> ?2",
                params![id, key],
            );
            if let Err(error) = done {
                tracing::warn!(%error, "couldn't keep a person's key");
            }
        }
        key
    }

    /// The account of the person held under `ids`: their live membership's (the first by membership id), else a paused
    /// one's, else the one they were made for.
    pub fn account_of(&self, ids: &[String]) -> Option<String> {
        let c = self.db.locked();
        for table in ["memberships", "suspended_memberships"] {
            let sql = format!(
                "SELECT membership_id, user_id FROM {table} WHERE person_id = ?1 ORDER BY membership_id LIMIT 1"
            );
            let first = ids.iter().filter_map(|id| {
                let row = c.query_row(&sql, [id], |r| Ok((r.get::<_, String>(0)?, r.get(1)?))).optional();
                logged("account of", row).flatten()
            });
            if let Some((_, user)) = first.min() {
                return Some(user);
            }
        }
        ids.iter().find_map(|id| {
            let row = c.query_row("SELECT for_user FROM people WHERE person_id = ?1", [id], |r| r.get(0)).optional();
            logged("account of", row).flatten().flatten()
        })
    }

    /// Every id known to be the same person as `person` (itself too, once it has a key).
    pub fn person_aliases(&self, person: &str) -> Vec<String> {
        let c = self.db.locked();
        let rows = (|| -> rusqlite::Result<Vec<String>> {
            let mut st = c.prepare(
                "SELECT person_id FROM person_keys WHERE key = (SELECT key FROM person_keys WHERE person_id = ?1)",
            )?;
            st.query_map([person], |r| r.get(0))?.collect()
        })();
        logged("person aliases", rows).unwrap_or_default()
    }
}
