//! A key edit (`credentialUpdateConnector`): the vault row's env or header values, and for a migrated row the account's too
//! (O5, MUST 5).
//!
//! Whether the row is migrated is decided inside the connector lock, where the migration's mark is set. A migrated row's
//! account is written first (`set <id>/default --stdin-json --existing`), then the vault, so a downgrade and the stale-file
//! path both see the new value, and a refused write leaves the vault as it was. A row that is not migrated is written as
//! before: the migration's fingerprint (`migrate::migrate_one`, m5) stops a mark that raced the edit.
//!
//! A key that was empty when the keys moved is set the same way (O5K): its name joins the row's `optional_keys` in the same
//! commit as its value, so the service file lists it under `optional` and never grows `secrets`. An account that lacks it
//! starts without it instead of being refused. Every account write passes `--existing` (and the core refuses it as well), so
//! a Delete of `<id>/default` that finished in between cannot be undone by a key edit making the account again with one key.
//!
//! A Delete goes the other way round: the vault is cleared and committed first (the mirror then drops the name from the
//! launch's `secrets`), and only then `unset <id>/default NAME` runs, if the field is still empty. A lost removal leaves an
//! orphan item nothing lists; it is logged and never fails the edit.

use super::launch::{self, Launch};
use super::migrate::{AuthPorts, Ports, closing, remove_from_account, write_account};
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
    let cleared = update_connectors(store, |all| {
        let c = all.iter_mut().find(|c| c.id == id).ok_or_else(|| anyhow!("Unknown connector"))?;
        let had = Launch::of(c);
        let mut added: Vec<String> = Vec::new();
        let values = if c.command.is_some() { &mut c.env } else { &mut c.headers };
        for (key, value) in fields {
            let was_empty = values.get(key).ok_or_else(|| anyhow!("Unknown credential field"))?.trim().is_empty();
            // An empty value clears the field (the Keys screen's Delete).
            let value =
                value.as_str().filter(|s| s.len() <= 64 * 1024).ok_or_else(|| anyhow!("Invalid credential value"))?;
            if was_empty && !value.trim().is_empty() {
                added.push(key.clone());
            }
            values.insert(key.clone(), value.to_owned());
        }
        if !c.migrated {
            return Ok(Vec::new());
        }
        // Migrated: the account is the truth for the agents, so it takes the new value before the vault does. A field that
        // was empty and is now set becomes an OPTIONAL name, in the commit that writes its value, before the launch is
        // computed: `secrets` never grows, so no account that lacks the key is refused (O5K, MUST 5).
        c.optional_keys.extend(added);
        let now = Launch::of(c).ok_or_else(|| anyhow!("{} can't take this change through its account", c.name))?;
        let had: Vec<String> = had.map(|l| l.secrets.into_iter().chain(l.optional).collect()).unwrap_or_default();
        let var = |key: &String| if c.command.is_some() { key.clone() } else { launch::header_var(key) };
        let edited: Vec<String> = fields.keys().map(var).collect();
        let items: Vec<_> = now
            .copies(c)
            .ok_or_else(|| anyhow!("{} can't take this change", c.name))?
            .into_iter()
            .filter(|(name, _)| edited.contains(name))
            .collect();
        // A Delete (an empty value) is not in `copies`, so its key would stay in the account and agents would go on
        // using it. It is taken out AFTER the vault commit (below): clearing the vault first drops the name from the
        // launch's `secrets`, so a lost or failed removal leaves an orphan item nothing lists, never a launch that names
        // a key the account lacks. A key the account never held (it was empty before) has nothing to remove.
        let cleared: Vec<String> = fields
            .iter()
            .filter(|(_, v)| v.as_str().is_some_and(|s| s.trim().is_empty()))
            .filter(|(k, _)| had.contains(&var(k)))
            .map(|(k, _)| k.clone())
            .collect();
        if !items.is_empty() {
            // From the core's view, before anything is written: the account is there and not being deleted. The write checks
            // both again itself (`--existing`), this is the sentence the person reads.
            let view = handle.block_on(ports.view())?;
            if closing(&view, id) || view["profiles"].get(format!("{id}/default")).is_none() {
                bail!("{}'s account is gone; add the connector again", c.name);
            }
            handle.block_on(write_account(ports, id, &items, true))?;
        }
        Ok(cleared)
    })?;
    finish_deletes(store, handle, ports, id, &cleared)
}

/// The second step of a Delete, under the connector lock again: takes `cleared` (field names) out of the account, but only
/// those still empty on a row that is still there and migrated (a refill in between keeps its value in the account). A
/// failure is logged, not returned: the vault already holds the edit.
///
/// A key the account holds that a Delete racing the migration copied (m3) and nothing lists is accepted: no file names it,
/// `exec` never fills it, and a later `set` overwrites it.
pub(super) fn finish_deletes(
    store: &crate::store::Store,
    handle: &Handle,
    ports: &impl Ports,
    id: &str,
    cleared: &[String],
) -> Result<()> {
    if cleared.is_empty() {
        return Ok(());
    }
    update_connectors(store, |all| {
        let Some(c) = all.iter().find(|c| c.id == id && c.migrated) else { return Ok(()) };
        let values = if c.command.is_some() { &c.env } else { &c.headers };
        let vars: Vec<String> = cleared
            .iter()
            .filter(|k| values.get(*k).is_some_and(|v| v.trim().is_empty()))
            .map(|k| if c.command.is_some() { k.clone() } else { launch::header_var(k) })
            .collect();
        if !vars.is_empty()
            && let Err(error) = handle.block_on(remove_from_account(ports, id, &vars))
        {
            tracing::warn!(connector = %id, error = format!("{error:#}"), "couldn't take a deleted key out of its account");
        }
        Ok(())
    })
}
