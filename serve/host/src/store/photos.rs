//! The profile photos this computer keeps (`remote::photos` fetches them): one row per person, and one under
//! [`OWNER`]. A row without bytes is a photo the last pull named and this computer doesn't hold yet. Nothing here
//! decides access.

use super::{Store, logged};
use crate::LockExt;
use anyhow::Result;
use rusqlite::{OptionalExtension, params};

/// The owner's row (no person id is empty). Its `account` says whose photo it is: an owner can change.
pub const OWNER: &str = "";

/// A photo's bytes are served only from a row that has them.
pub struct Photo {
    pub kind: String,
    pub data: Vec<u8>,
}

/// Set aside by a pause, as [`Store::is_suspended`] reads it. A pause beats a live membership of the same person.
macro_rules! paused {
    ($person:literal) => {
        concat!(
            "(EXISTS(SELECT 1 FROM suspended_devices s WHERE s.person_id = ",
            $person,
            ")",
            " OR EXISTS(SELECT 1 FROM suspended_memberships s WHERE s.person_id = ",
            $person,
            ")",
            " OR EXISTS(SELECT 1 FROM suspended_invites s WHERE s.person_id = ",
            $person,
            "))"
        )
    };
}

/// Who a row may still take bytes for: the owner's row exists only while it is wanted, a person's needs a live
/// membership and no pause.
const STILL_HERE: &str = concat!(
    "(person = '' OR (EXISTS(SELECT 1 FROM memberships m WHERE m.person_id = person_photos.person) AND NOT ",
    paused!("person_photos.person"),
    "))"
);

impl Store {
    /// Keeps the hash the last pull named for `person`. Another hash (or account) drops the bytes held; whether there
    /// were any. A paused person gets no row: a pull read before the pause may be applied after it.
    pub fn photo_name(&self, person: &str, account: Option<&str>, hash: &str) -> Result<bool> {
        let c = self.db.locked();
        // Under the same lock as the write, so no pause lands between.
        if person != OWNER && c.query_row(concat!("SELECT ", paused!("?1")), [person], |r| r.get(0))? {
            return Ok(false);
        }
        let had: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM person_photos WHERE person = ?1 AND data IS NOT NULL
             AND (hash <> ?3 OR account IS NOT ?2))",
            params![person, account, hash],
            |r| r.get(0),
        )?;
        c.execute(
            "INSERT INTO person_photos(person, account, hash) VALUES(?1, ?2, ?3)
             ON CONFLICT(person) DO UPDATE SET account = ?2, hash = ?3, type = NULL, data = NULL
             WHERE hash <> ?3 OR account IS NOT ?2",
            params![person, account, hash],
        )?;
        Ok(had)
    }

    /// Removes `person`'s row; whether it held a photo.
    pub fn photo_drop(&self, person: &str) -> Result<bool> {
        let c = self.db.locked();
        let had: Option<bool> = c
            .query_row("DELETE FROM person_photos WHERE person = ?1 RETURNING data IS NOT NULL", [person], |r| r.get(0))
            .optional()?;
        Ok(had == Some(true))
    }

    /// Whose row the owner's is.
    pub fn photo_owner_account(&self) -> Option<String> {
        let c = self.db.locked();
        let row = c.query_row("SELECT account FROM person_photos WHERE person = ?1", [OWNER], |r| r.get(0)).optional();
        logged("owner photo account", row).flatten().flatten()
    }

    /// Everyone but the owner with a row.
    pub fn photo_people(&self) -> Vec<String> {
        let c = self.db.locked();
        let rows = (|| -> rusqlite::Result<Vec<String>> {
            let mut st = c.prepare("SELECT person FROM person_photos WHERE person <> ?1 ORDER BY person")?;
            st.query_map([OWNER], |r| r.get(0))?.collect()
        })();
        logged("photo people", rows).unwrap_or_default()
    }

    /// The hashes named and not held, each once.
    pub fn photo_wanted(&self) -> Vec<String> {
        let c = self.db.locked();
        let rows = (|| -> rusqlite::Result<Vec<String>> {
            let mut st = c.prepare("SELECT DISTINCT hash FROM person_photos WHERE data IS NULL ORDER BY hash")?;
            st.query_map([], |r| r.get(0))?.collect()
        })();
        logged("wanted photos", rows).unwrap_or_default()
    }

    /// Gives the bytes of `hash` to every row that still names it and is still wanted, in one statement: a slow fetch
    /// can't bring back an old or removed photo. Whether any row took them.
    pub fn photo_keep(&self, hash: &str, photo: &Photo) -> Result<bool> {
        let sql =
            format!("UPDATE person_photos SET type = ?2, data = ?3 WHERE hash = ?1 AND data IS NULL AND {STILL_HERE}");
        Ok(self.db.locked().execute(&sql, params![hash, photo.kind, photo.data])? > 0)
    }

    /// The bytes of `hash`, when some row holds them already.
    pub fn photo_by_hash(&self, hash: &str) -> Option<Photo> {
        let c = self.db.locked();
        let row = c
            .query_row(
                "SELECT type, data FROM person_photos WHERE hash = ?1 AND data IS NOT NULL LIMIT 1",
                [hash],
                |r| Ok(Photo { kind: r.get(0)?, data: r.get(1)? }),
            )
            .optional();
        logged("photo by hash", row).flatten()
    }

    /// The photo held for the person known by `ids`, the first of them that has one.
    pub fn photo_of(&self, ids: &[String]) -> Option<Photo> {
        let c = self.db.locked();
        ids.iter().filter(|id| id.as_str() != OWNER).find_map(|id| {
            let row = c
                .query_row("SELECT type, data FROM person_photos WHERE person = ?1 AND data IS NOT NULL", [id], |r| {
                    Ok(Photo { kind: r.get(0)?, data: r.get(1)? })
                })
                .optional();
            logged("photo", row).flatten()
        })
    }

    /// [`Self::photo_of`]'s hash, without reading the bytes.
    pub fn photo_hash(&self, ids: &[String]) -> Option<String> {
        let c = self.db.locked();
        ids.iter().filter(|id| id.as_str() != OWNER).find_map(|id| {
            let row = c
                .query_row("SELECT hash FROM person_photos WHERE person = ?1 AND data IS NOT NULL", [id], |r| r.get(0))
                .optional();
            logged("photo hash", row).flatten()
        })
    }

    /// The hash and bytes held for the owner, only while they are `account`'s.
    pub fn photo_of_owner(&self, account: &str) -> Option<(String, Photo)> {
        let c = self.db.locked();
        let row = c
            .query_row(
                "SELECT hash, type, data FROM person_photos WHERE person = ?1 AND account = ?2 AND data IS NOT NULL",
                [OWNER, account],
                |r| Ok((r.get(0)?, Photo { kind: r.get(1)?, data: r.get(2)? })),
            )
            .optional();
        logged("owner photo", row).flatten()
    }

    /// The person id behind a [`Store::person_key`].
    pub fn person_of_key(&self, key: &str) -> Option<String> {
        let c = self.db.locked();
        let row = c
            .query_row("SELECT person_id FROM person_keys WHERE key = ?1 ORDER BY person_id LIMIT 1", [key], |r| {
                r.get(0)
            })
            .optional();
        logged("person of key", row).flatten()
    }
}
