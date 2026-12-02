//! A key edit (`credentialUpdateConnector`): the vault row's env or header values, and for a migrated row the account's too
//! (O5, MUST 5).
//!
//! Whether the row is migrated is decided inside the connector lock, where the migration's mark is set. A migrated row's
//! account is written first (`set <id>/default --stdin-json`), then the vault, so a downgrade and the stale-file path both
//! see the new value, and a refused write leaves the vault as it was. A row that is not migrated is written as before:
//! the migration's fingerprint (`migrate::migrate_one`, m5) stops a mark that raced the edit.

use super::launch::{self, Launch};
use super::migrate::{AuthPorts, Ports, write_account};
use super::update_connectors;
use anyhow::{Result, anyhow, bail};
use serde_json::{Map, Value};
use tokio::runtime::Handle;

/// Applies `fields` (name to value; an empty value clears it) to connector `id`. Runs on a blocking thread: a migrated
/// row's account is written by a child process while the lock is held, driven through `handle`.
pub fn edit(store: &crate::store::Store, handle: &Handle, id: &str, fields: &Map<String, Value>) -> Result<()> {
    edit_with(store, handle, &AuthPorts, id, fields)
}

pub(super) fn edit_with(
    store: &crate::store::Store,
    handle: &Handle,
    ports: &impl Ports,
    id: &str,
    fields: &Map<String, Value>,
) -> Result<()> {
    update_connectors(store, |all| {
        let c = all.iter_mut().find(|c| c.id == id).ok_or_else(|| anyhow!("Unknown connector"))?;
        let had = Launch::of(c);
        let values = if c.command.is_some() { &mut c.env } else { &mut c.headers };
        for (key, value) in fields {
            if !values.contains_key(key) {
                bail!("Unknown credential field");
            }
            // An empty value clears the field (the Keys screen's Delete).
            let value =
                value.as_str().filter(|s| s.len() <= 64 * 1024).ok_or_else(|| anyhow!("Invalid credential value"))?;
            values.insert(key.clone(), value.to_owned());
        }
        if !c.migrated {
            return Ok(());
        }
        // Migrated: the account is the truth for the agents, so it takes the new value before the vault does.
        let now = Launch::of(c).ok_or_else(|| anyhow!("{} can't take this change through its account", c.name))?;
        let had = had.map(|l| l.secrets).unwrap_or_default();
        let var = |key: &String| if c.command.is_some() { key.clone() } else { launch::header_var(key) };
        let edited: Vec<String> = fields.keys().map(var).collect();
        let items: Vec<_> = now
            .copies(c)
            .ok_or_else(|| anyhow!("{} can't take this change", c.name))?
            .into_iter()
            .filter(|(name, _)| edited.contains(name))
            .collect();
        if items.iter().any(|(name, _)| !had.contains(name)) {
            // The account has no such key (it was empty when they moved, so it was never declared): a set would be refused.
            bail!(
                "This key wasn't set when {}'s keys moved into its account; remove and add the connector again to set it",
                c.name
            );
        }
        if !items.is_empty() {
            handle.block_on(write_account(ports, id, &items))?;
        }
        Ok(())
    })
}
