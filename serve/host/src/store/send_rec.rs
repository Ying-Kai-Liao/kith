//! Entry updates and key-value writes that land together: the host's send record (`agent::bot::sendrec`) is saved in the
//! same transaction that marks a message sent, and a restart's hold of a lost send is one write too.

use super::model::Entry;
use super::{Store, entries::ENTRY_COLS, entries::row_entry, next_rev, now_ms};
use crate::LockExt;
use anyhow::Result;
use rusqlite::params;
use serde_json::Value;

impl Store {
    /// Saves `entries` (id, new data) and every `kv` write in one transaction: a `Some` value sets the key, `None`
    /// deletes it. With `expect` (a key and the exact value it holds), only while that still stands, and the key is
    /// deleted in the same transaction. Returns the updated entries, or `None` when `expect` no longer stands (someone
    /// else took it) and nothing was written: the compare-and-set two devices retrying at once race on.
    pub fn commit_entries_kv_if(
        &self,
        expect: Option<(&str, &str)>,
        entries: &[(String, Value)],
        kv: &[(String, Option<String>)],
    ) -> Result<Option<Vec<Entry>>> {
        let c = self.db.locked();
        let tx = c.unchecked_transaction()?;
        if let Some((k, v)) = expect
            && tx.execute("DELETE FROM kv WHERE k = ?1 AND v = ?2", params![k, v])? == 0
        {
            return Ok(None);
        }
        let mut saved = Vec::new();
        for (id, data) in entries {
            let rev = next_rev(&tx)?;
            let changed = tx.execute(
                "UPDATE entries SET rev = ?2, data = ?3, updated_at = ?4 WHERE id = ?1",
                params![id, rev, data.to_string(), now_ms()],
            )?;
            if changed == 1 {
                saved.push(tx.query_row(
                    &format!("SELECT {ENTRY_COLS} FROM entries WHERE id = ?1"),
                    [id],
                    row_entry,
                )?);
            }
        }
        for (k, v) in kv {
            match v {
                Some(v) => {
                    tx.execute(
                        "INSERT INTO kv(k, v) VALUES(?1, ?2) ON CONFLICT(k) DO UPDATE SET v = ?2",
                        params![k, v],
                    )?;
                }
                None => {
                    tx.execute("DELETE FROM kv WHERE k = ?1", [k])?;
                }
            }
        }
        tx.commit()?;
        Ok(Some(saved))
    }
}
