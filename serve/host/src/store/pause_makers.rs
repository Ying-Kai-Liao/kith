//! Which accounts' pauses stand on this Mac (`pause_makers`): a person's Kith account, and the account that owned the Mac
//! when the pause was made. The revoked state itself is kith-auth's or the core's and doesn't say who made it, so without
//! these rows a change of owner reads as an undo. A pull gives a person back only when its owner's row is the only one
//! (`remote::members::apply_revoked`, model `verification/revoke/OwnerChange.tla`).

use super::Store;
use crate::LockExt;
use anyhow::Result;
use rusqlite::params;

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

    /// The owner gave `account` back on this Mac: nobody's pause of them stands.
    pub fn pause_lifted(&self, account: &str) -> Result<()> {
        self.db.locked().execute("DELETE FROM pause_makers WHERE account = ?1", [account])?;
        Ok(())
    }

    /// `owner` holds `listed` paused and no one else: its pauses of everyone else were undone.
    pub fn pauses_are(&self, owner: &str, listed: &[String]) -> Result<()> {
        self.db.locked().execute(
            "DELETE FROM pause_makers WHERE owner = ?1 AND account NOT IN (SELECT value FROM json_each(?2))",
            params![owner, serde_json::to_string(listed)?],
        )?;
        Ok(())
    }
}
