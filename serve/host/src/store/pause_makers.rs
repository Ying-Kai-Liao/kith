//! Which accounts' pauses stand on this Mac (`pause_makers`): a person's Kith account, and the account that owned the Mac
//! when the pause was made. The revoked state itself is kith-auth's or the core's and doesn't say who made it, so without
//! these rows a change of owner reads as an undo. A pull gives a person back only when its owner's row is the only one
//! (`remote::members::apply_revoked`, model `verification/revoke/OwnerChange.tla`).
//!
//! A pause with no row is one no pull can lift. So a row goes only in the `AUTH_WRITES` hold that lifts the pause or sees
//! there is none: the methods that delete take that hold's guard.

use super::Store;
use crate::LockExt;
use anyhow::Result;
use rusqlite::params;
use tokio::sync::MutexGuard;

/// The maker of a pause made on this Mac while no account owned it: no account's list ever undoes it.
pub const MADE_HERE: &str = "";

impl Store {
    /// `owner` paused `account`. A repeat changes nothing.
    pub fn pause_made(&self, account: &str, owner: &str) -> Result<()> {
        self.db
            .locked()
            .execute("INSERT OR IGNORE INTO pause_makers(account, owner) VALUES(?1, ?2)", params![account, owner])?;
        Ok(())
    }

    /// Whose pauses of `account` stand here. Empty for one nobody paused, and for a pause whose maker isn't known.
    pub fn pause_makers(&self, account: &str) -> Result<Vec<String>> {
        let c = self.db.locked();
        let mut q = c.prepare("SELECT owner FROM pause_makers WHERE account = ?1 ORDER BY owner")?;
        let rows = q.query_map([account], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// `account` was given back, or isn't paused: nobody's pause of them stands.
    pub fn pause_lifted(&self, _auth_writes: &MutexGuard<'_, ()>, account: &str) -> Result<()> {
        self.db.locked().execute("DELETE FROM pause_makers WHERE account = ?1", [account])?;
        Ok(())
    }

    /// The accounts `owner` has a row for and doesn't list: pauses it undid.
    pub fn pauses_undone(&self, owner: &str, listed: &[String]) -> Result<Vec<String>> {
        let c = self.db.locked();
        let mut q = c.prepare(
            "SELECT account FROM pause_makers WHERE owner = ?1 AND account NOT IN (SELECT value FROM json_each(?2))",
        )?;
        let rows = q.query_map(params![owner, serde_json::to_string(listed)?], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// `owner`'s pause of `account` was undone. The row stays while it is the only one of a pause that still stands
    /// (`paused`): the next pull lifts that pause and takes the row with it.
    pub fn pause_undone(
        &self,
        _auth_writes: &MutexGuard<'_, ()>,
        account: &str,
        owner: &str,
        paused: bool,
    ) -> Result<()> {
        self.db.locked().execute(
            "DELETE FROM pause_makers WHERE account = ?1 AND owner = ?2
             AND (NOT ?3 OR EXISTS(SELECT 1 FROM pause_makers WHERE account = ?1 AND owner <> ?2))",
            params![account, owner, paused],
        )?;
        Ok(())
    }
}
