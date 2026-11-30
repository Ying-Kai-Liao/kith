//! The public view of the installed connectors, kept in serve.db (`connectors.catalog`) beside the vault's full rows.
//!
//! The vault slot `connectors` holds every connector with its env, headers, URL and tokens, so even listing one needs the
//! key store and the core. The catalog is what clients, the registry's "installed" flags and the mirror to
//! `~/.kith/services` read instead: names only, never a value. `update_connectors` writes it after the vault write
//! succeeds, under the same lock, so a failed vault write leaves it as it was.
//!
//! Unknown is not empty: no catalog (first start after an upgrade, or a row that doesn't parse) is `None`/an error and
//! never an empty list, so the mirror keeps its files until the vault opens and the catalog is built from it.

use super::Connector;
use crate::LockExt;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const KEY: &str = "connectors.catalog";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Key {
    pub name: String,
    /// Non-empty, or an `op://` reference (which is non-empty too).
    pub set: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub registry_name: Option<String>,
    /// "local" or "remote".
    pub kind: String,
    /// The pinned version, once connectors record one (F4); room for it now so the row shape does not change then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The program name only, as `Connector::public` shows it.
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub keys: Vec<Key>,
    /// "none", "signedIn" or "signedOut".
    pub auth: String,
    /// A newer pinned version, once a later change records it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available: Option<String>,
}

impl From<&Connector> for Entry {
    fn from(c: &Connector) -> Self {
        let public = c.public();
        let keys = c
            .env
            .iter()
            .chain(c.headers.iter())
            .map(|(name, value)| Key { name: name.clone(), set: !value.trim().is_empty() })
            .collect();
        Entry {
            id: c.id.clone(),
            name: c.name.clone(),
            description: c.description.clone(),
            registry_name: c.registry_name.clone(),
            kind: public["kind"].as_str().unwrap_or("remote").to_owned(),
            version: None,
            command: c.command.clone(),
            keys,
            auth: public["auth"].as_str().unwrap_or("none").to_owned(),
            available: None,
        }
    }
}

impl Entry {
    /// What `connectors` answers, as `Connector::public` did, minus the URL (the catalog keeps none).
    pub fn public(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "description": self.description,
            "registryName": self.registry_name,
            "kind": self.kind,
            "version": self.version,
            "command": self.command,
            "url": null,
            "keys": self.keys.iter().map(|k| &k.name).collect::<Vec<_>>(),
            "auth": self.auth,
        })
    }
}

/// The catalog, or None when it was never written. A row that doesn't parse is an error, not "none installed".
pub fn read(store: &crate::store::Store) -> Result<Option<Vec<Entry>>> {
    store.kv_read(KEY)?.map(|raw| serde_json::from_str(&raw).map_err(Into::into)).transpose()
}

pub fn write(store: &crate::store::Store, all: &[Connector]) -> Result<Vec<Entry>> {
    let entries: Vec<Entry> = all.iter().map(Entry::from).collect();
    let text = serde_json::to_string(&entries)?;
    if store.kv_read(KEY)?.as_deref() != Some(text.as_str()) {
        store.kv_set(KEY, &text)?;
    }
    Ok(entries)
}

/// The catalog for readers that don't need secrets. With none yet it falls back to the vault rows (which needs the vault
/// open), so an upgraded host answers the first call too; it never invents an empty list.
pub fn entries(store: &crate::store::Store) -> Result<Vec<Entry>> {
    match read(store)? {
        Some(all) => Ok(all),
        None => Ok(super::connectors(store)?.iter().map(Entry::from).collect()),
    }
}

/// Builds the catalog from the vault rows and brings the mirror in line. Runs when the vault opens, so a catalog that a
/// rollback or a crash left out of step is put right. Takes the connector lock like every writer.
pub fn rebuild(store: &crate::store::Store) -> Result<()> {
    let _guard = store.connector_lock.locked();
    let all = super::connectors(store)?;
    let entries = write(store, &all)?;
    super::mirror::refresh(&entries);
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::market::vault::memory::open_vault;
    use crate::market::{oauth, save_connectors, update_connectors};
    use crate::store::Store;
    use std::collections::BTreeMap;

    fn connector(id: &str, remote: bool) -> Connector {
        Connector {
            id: id.into(),
            name: id.to_uppercase(),
            description: "d".into(),
            registry_name: Some(format!("io.example/{id}")),
            command: (!remote).then(|| "npx".to_owned()),
            args: vec!["--token=ARGSECRET".into()],
            env: BTreeMap::from([("API_KEY".into(), "ENVSECRET".into()), ("EMPTY".into(), String::new())]),
            url: remote.then(|| "https://user:URLSECRET@example.com/mcp?key=QUERYSECRET".to_owned()),
            headers: BTreeMap::from([("Authorization".into(), "op://vault/item/HEADERSECRET".into())]),
            oauth: None,
        }
    }

    pub(crate) fn store() -> (Store, std::sync::Arc<crate::market::vault::memory::MemoryLink>) {
        let (vault, link) = open_vault();
        let mut store = Store::open(std::path::Path::new(":memory:")).unwrap();
        store.vault = vault;
        (store, link)
    }

    #[test]
    fn the_catalog_follows_install_update_and_remove_and_holds_no_secret() {
        let (store, _) = store();
        assert_eq!(read(&store).unwrap(), None);
        let mut signed = connector("linear", true);
        signed.oauth = Some(oauth::OAuth::default());
        update_connectors(&store, |all| {
            all.push(connector("files", false));
            all.push(signed.clone());
            Ok(())
        })
        .unwrap();
        let raw = store.kv_read(KEY).unwrap().unwrap();
        for secret in
            ["ENVSECRET", "HEADERSECRET", "URLSECRET", "QUERYSECRET", "ARGSECRET", "example.com", "user:", "op://"]
        {
            assert!(!raw.contains(secret), "{secret} leaked");
        }
        let all = read(&store).unwrap().unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].kind, "local");
        assert_eq!(all[0].command.as_deref(), Some("npx"));
        assert_eq!(
            all[0].keys,
            [
                Key { name: "API_KEY".into(), set: true },
                Key { name: "EMPTY".into(), set: false },
                Key { name: "Authorization".into(), set: true }
            ]
        );
        assert_eq!(all[1].auth, "signedOut");
        update_connectors(&store, |all| {
            all[0].env.insert("EMPTY".into(), "x".into());
            Ok(())
        })
        .unwrap();
        assert!(read(&store).unwrap().unwrap()[0].keys[1].set);
        update_connectors(&store, |all| {
            all.retain(|c| c.id != "files");
            Ok(())
        })
        .unwrap();
        let ids: Vec<String> = read(&store).unwrap().unwrap().into_iter().map(|e| e.id).collect();
        assert_eq!(ids, ["linear"]);
    }

    #[test]
    fn a_failed_vault_write_leaves_the_catalog_unchanged() {
        let (store, link) = store();
        update_connectors(&store, |all| {
            all.push(connector("files", false));
            Ok(())
        })
        .unwrap();
        let before = store.kv_read(KEY).unwrap();
        *link.refuse.locked() = Some("the core is not running".into());
        let failed = update_connectors(&store, |all| {
            all.clear();
            Ok(())
        });
        assert!(failed.is_err());
        assert_eq!(store.kv_read(KEY).unwrap(), before);
    }

    #[test]
    fn rebuild_builds_the_catalog_from_the_vault_and_fixes_one_out_of_step() {
        let (store, _) = store();
        save_connectors(&store, &[connector("files", false)]).unwrap();
        assert_eq!(read(&store).unwrap(), None, "a plain vault write (an older host) leaves no catalog");
        rebuild(&store).unwrap();
        assert_eq!(read(&store).unwrap().unwrap().len(), 1);
        save_connectors(&store, &[connector("files", false), connector("b", true)]).unwrap();
        rebuild(&store).unwrap();
        assert_eq!(read(&store).unwrap().unwrap().len(), 2);
    }

    #[test]
    fn the_list_answers_with_the_core_stopped() {
        let (store, link) = store();
        update_connectors(&store, |all| {
            all.push(connector("files", false));
            Ok(())
        })
        .unwrap();
        *link.refuse.locked() = Some("the core is not running".into());
        let list = crate::market::list_connectors(&store).unwrap();
        assert_eq!(list["items"][0]["id"], "files");
        assert!(!list.to_string().contains("ENVSECRET"));
    }

    #[test]
    fn a_catalog_that_does_not_parse_is_an_error_not_an_empty_list() {
        let (store, _) = store();
        store.kv_set(KEY, "{broken").unwrap();
        assert!(read(&store).is_err());
        assert!(entries(&store).is_err());
    }
}
