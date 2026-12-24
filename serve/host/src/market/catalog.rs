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
use super::composio::{self, Connection};
use super::updates::Failed;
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
    /// The value is a secret. Every env value and header is; a row from before marks existed says so too.
    #[serde(default = "yes")]
    pub secret: bool,
    /// The value is an `op://` reference (1Password), so the screen can say where the key lives.
    #[serde(default)]
    pub op: bool,
}

fn yes() -> bool {
    true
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
    /// A newer pinned version found by a check but not applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available: Option<String>,
    /// When the pinned version last changed (ms since the epoch).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<i64>,
    /// The newer version that failed its check, and the masked reason; it is not tried again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_failed: Option<Failed>,
    /// The version Roll back would restore (the version only, never its arguments).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
    /// The app's logo, for a Composio app (a public URL).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    /// The connected account's email or label, for a Composio app when Composio names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_label: Option<String>,
    /// The connector's keys live in kith-auth (O5 sets it): the host no longer serves their values.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub migrated: bool,
    /// For a migrated key connector, how the mirror starts it (names and `${VAR}` words only); None keeps the proxy form.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch: Option<super::launch::Launch>,
    /// For a key connector that is not migrated yet and could be: the names (never a value) its keys will have in the
    /// account `<id>/default`. The mirror writes them into the service file so kith-auth's `set` takes the migration's
    /// copy (O5, MUST 1), and the driver runs for exactly these rows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub migrating: Vec<String>,
}

/// `kind` of a Composio app's row.
pub const COMPOSIO: &str = "composio";

impl From<&Connector> for Entry {
    fn from(c: &Connector) -> Self {
        let public = c.public();
        let keys = c
            .env
            .iter()
            .chain(c.headers.iter())
            .map(|(name, value)| Key {
                name: name.clone(),
                set: !value.trim().is_empty(),
                secret: true,
                op: value.trim().starts_with("op://"),
            })
            .collect();
        Entry {
            id: c.id.clone(),
            name: c.name.clone(),
            description: c.description.clone(),
            registry_name: c.registry_name.clone(),
            kind: public["kind"].as_str().unwrap_or("remote").to_owned(),
            version: super::updates::current_version(c),
            command: c.command.clone(),
            keys,
            auth: public["auth"].as_str().unwrap_or("none").to_owned(),
            available: c.track.available.clone(),
            updated_at: c.track.updated_at,
            update_failed: c.track.update_failed.clone(),
            previous: c.track.previous.as_ref().map(|p| p.version.clone()),
            logo: None,
            account_label: None,
            migrated: c.migrated,
            launch: super::launch::Launch::of(c),
            migrating: if c.migrated {
                vec![]
            } else {
                super::migrate::movable(c).map(|(l, _)| l.secrets).unwrap_or_default()
            },
        }
    }
}

impl Entry {
    /// A Composio app as a connector `composio-<toolkit>`: name, logo, the account's label and whether it is signed in
    /// (`signedOut` when its account expired, failed or never finished), nothing else. The key and the account ids stay
    /// in the vault.
    fn composio(c: &Connection) -> Self {
        Entry {
            id: format!("{}{}", composio::PREFIX, c.toolkit),
            name: c.name.clone(),
            description: format!("{} through Composio", c.name),
            registry_name: None,
            kind: COMPOSIO.to_owned(),
            version: None,
            command: None,
            keys: vec![],
            auth: if c.active() { "signedIn" } else { "signedOut" }.to_owned(),
            available: None,
            updated_at: None,
            update_failed: None,
            previous: None,
            logo: c.logo.clone(),
            account_label: c.label.clone(),
            migrated: false,
            launch: None,
            migrating: vec![],
        }
    }
}

/// The catalog rows of the apps: one per toolkit however many accounts it has, from its active account or else its newest
/// (`connections` is newest first). An app whose account isn't active keeps its row, marked signed out, so it can be
/// reconnected or removed; the mirror offers no server for it until it is active again.
pub fn composio_entries(connections: &[Connection]) -> Vec<Entry> {
    let mut seen = std::collections::HashSet::new();
    connections
        .iter()
        .filter(|c| seen.insert(c.toolkit.clone()))
        .filter_map(|c| composio::preferred(connections, &c.toolkit))
        .map(Entry::composio)
        .collect()
}

/// `composio_entries` without the apps whose removal is still owed (see `removal::owed`): no row, so no service file and
/// nothing can connect them. An owed list that can't be read hides every app (unknown is not "none owed"); the next
/// write after it reads again puts them back.
pub fn composio_entries_in(store: &crate::store::Store, connections: &[Connection]) -> Vec<Entry> {
    let owed = match super::removal::owed(store) {
        Ok(owed) => owed,
        Err(error) => {
            tracing::warn!(error = format!("{error:#}"), "couldn't read the Composio apps owed a release");
            return Vec::new();
        }
    };
    composio_entries(connections).into_iter().filter(|e| !owed.contains(&e.id)).collect()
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
            // Names and whether each is set, for the Keys screen; never a value.
            "keyStatus": self.keys.iter().map(|k| json!({"name": k.name, "set": k.set, "op": k.op})).collect::<Vec<_>>(),
            "auth": self.auth,
            "available": self.available,
            "updatedAt": self.updated_at,
            "updateFailed": self.update_failed,
            "previous": self.previous,
            "logo": self.logo,
            "accountLabel": self.account_label,
            // A Composio app whose account needs signing in again (also `auth: "signedOut"`); null otherwise.
            "needsSignIn": (self.kind == COMPOSIO && self.auth == "signedOut").then_some(true),
        })
    }
}

/// The catalog, or None when it was never written. A row that doesn't parse is an error, not "none installed".
pub fn read(store: &crate::store::Store) -> Result<Option<Vec<Entry>>> {
    store.kv_read(KEY)?.map(|raw| serde_json::from_str(&raw).map_err(Into::into)).transpose()
}

pub fn write(store: &crate::store::Store, all: &[Connector]) -> Result<Vec<Entry>> {
    let mut entries: Vec<Entry> = all.iter().map(Entry::from).collect();
    // The app rows are written by `write_composio`; a connector change keeps them as they are. A row that doesn't parse
    // has none to keep: the rebuild puts them back from the vault right after (a store error still fails).
    if let Some(raw) = store.kv_read(KEY)?
        && let Ok(old) = serde_json::from_str::<Vec<Entry>>(&raw)
    {
        entries.extend(old.into_iter().filter(|e| e.kind == COMPOSIO));
    }
    let text = serde_json::to_string(&entries)?;
    if store.kv_read(KEY)?.as_deref() != Some(text.as_str()) {
        store.kv_set(KEY, &text)?;
    }
    Ok(entries)
}

/// Puts the connected apps' rows in the catalog, keeping the connector rows. With no catalog yet it does nothing
/// (unknown is not empty: the mirror would then delete every connector file); the first vault open builds it. Call it
/// under the connector lock, after the vault write.
pub fn write_composio(store: &crate::store::Store, apps: Vec<Entry>) -> Result<Option<Vec<Entry>>> {
    let Some(old) = read(store)? else { return Ok(None) };
    let mut entries: Vec<Entry> = old.into_iter().filter(|e| e.kind != COMPOSIO).collect();
    entries.extend(apps);
    let text = serde_json::to_string(&entries)?;
    if store.kv_read(KEY)?.as_deref() != Some(text.as_str()) {
        store.kv_set(KEY, &text)?;
    }
    Ok(Some(entries))
}

/// The catalog for readers that don't need secrets. With none yet it falls back to the vault rows (which needs the vault
/// open), so an upgraded host answers the first call too; it never invents an empty list.
pub fn entries(store: &crate::store::Store) -> Result<Vec<Entry>> {
    if let Some(all) = read(store)? {
        return Ok(all);
    }
    let mut all: Vec<Entry> = super::connectors(store)?.iter().map(Entry::from).collect();
    all.extend(composio::connections(store).map(|c| composio_entries_in(store, &c)).unwrap_or_default());
    Ok(all)
}

/// Builds the catalog from the vault rows and brings the mirror in line. Runs when the vault opens, so a catalog that a
/// rollback or a crash left out of step is put right. Takes the connector lock like every writer.
pub fn rebuild(store: &crate::store::Store) -> Result<()> {
    let _guard = store.connector_lock.locked();
    let all = super::connectors(store)?;
    let apps = composio::connections(store);
    let mut entries = write(store, &all)?;
    // Apps connected before the catalog carried them appear here. A vault read that fails keeps the rows as they are.
    match apps {
        Ok(apps) => {
            if let Some(with_apps) = write_composio(store, composio_entries_in(store, &apps))? {
                entries = with_apps;
            }
        }
        Err(error) => tracing::warn!(error = format!("{error:#}"), "couldn't read the Composio apps for the catalog"),
    }
    super::mirror::refresh(store, &entries);
    super::migrate::wake_for(&entries);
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
            secret_args: None,
            migrated: false,
            migrated_inc: None,
            optional_keys: std::collections::BTreeSet::new(),
            track: crate::market::Track::default(),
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
        let public = all[0].public();
        let shown = public.to_string();
        // Compare as JSON: member order depends on the serde_json features in the build.
        assert_eq!(
            public["keyStatus"].as_array().unwrap()[..2],
            [json!({"name": "API_KEY", "set": true, "op": false}), json!({"name": "EMPTY", "set": false, "op": false})]
        );
        for secret in ["ENVSECRET", "HEADERSECRET", "URLSECRET", "QUERYSECRET", "ARGSECRET", "op://"] {
            assert!(!shown.contains(secret), "{secret} leaked in the public row");
        }
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].kind, "local");
        assert_eq!(all[0].command.as_deref(), Some("npx"));
        assert_eq!(
            all[0].keys,
            [
                Key { name: "API_KEY".into(), set: true, secret: true, op: false },
                Key { name: "EMPTY".into(), set: false, secret: true, op: false },
                Key { name: "Authorization".into(), set: true, secret: true, op: true }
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

    fn gmail(status: &str) -> Connection {
        Connection {
            id: "ca_SECRETACCOUNT".into(),
            toolkit: "gmail".into(),
            name: "Gmail".into(),
            logo: Some("https://logos/g.png".into()),
            label: None,
            status: status.into(),
        }
    }

    #[test]
    fn composio_apps_are_one_public_row_each_and_survive_a_connector_change() {
        let (store, _) = store();
        update_connectors(&store, |all| {
            all.push(connector("files", false));
            Ok(())
        })
        .unwrap();
        let second = Connection { id: "ca_other".into(), ..gmail("active") };
        let list = [gmail("active"), second, Connection { toolkit: "slack".into(), ..gmail("expired") }];
        write_composio(&store, composio_entries(&list)).unwrap();
        let raw = store.kv_read(KEY).unwrap().unwrap();
        assert!(!raw.contains("SECRETACCOUNT") && !raw.contains("ca_other"));
        let ids = |s: &Store| read(s).unwrap().unwrap().into_iter().map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(ids(&store), ["files", "composio-gmail", "composio-slack"], "one row per app");
        let rows = read(&store).unwrap().unwrap();
        assert_eq!(rows[1].auth, "signedIn");
        assert_eq!(rows[2].auth, "signedOut", "an expired app keeps a row, signed out");
        assert_eq!(rows[2].public()["needsSignIn"], true);
        assert!(rows[1].public()["needsSignIn"].is_null());
        update_connectors(&store, |all| {
            all.push(connector("b", true));
            Ok(())
        })
        .unwrap();
        assert_eq!(ids(&store), ["files", "b", "composio-gmail", "composio-slack"]);
        write_composio(&store, vec![]).unwrap();
        assert_eq!(ids(&store), ["files", "b"]);
    }

    #[test]
    fn composio_apps_do_not_build_a_catalog_by_themselves() {
        let (store, _) = store();
        assert!(write_composio(&store, composio_entries(&[gmail("active")])).unwrap().is_none());
        assert_eq!(read(&store).unwrap(), None);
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
