//! Installed connectors as kith services: one secret-free `<machine dir>/services/<id>.json` per connector, so
//! `kith <agent> connect <id>` can grant it and the kernel's `kith-auth mcp-config` can start it as
//! `kith serve mcp local|remote --connector <id>`. Env and header values, URLs and OAuth tokens stay in the vault; the
//! proxy asks this host for them with the local API token when the agent's session starts.
//!
//! A file is ours when it has a `connector` key. Files without one (a service the owner wrote) are never touched, and
//! their names count as taken when a connector gets its id. A connected Composio app is mirrored too, as
//! `composio-<toolkit>` served by `kith serve mcp composio`; it holds no secret, the host keeps the key.

use super::catalog::{self, Entry};
use super::slug;
use crate::LockExt;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

struct Target {
    /// `<machine dir>/services`.
    services: PathBuf,
    /// `<kernel>/services`, whose names a connector id must not take.
    kernel_services: Option<PathBuf>,
}

/// Unset until `start`: tests and a host that never started write nothing into the owner's folders.
static TARGET: OnceLock<Target> = OnceLock::new();
/// Clashing ids already reported, so a log line comes once per run, not on every update.
static REPORTED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The mirror of a connector, or None when its id can't be a file name.
fn service(c: &Entry) -> Option<Value> {
    let keys: Vec<Value> = c.keys.iter().map(|k| json!({"name": k.name, "set": k.set, "secret": k.secret})).collect();
    if c.kind == catalog::COMPOSIO {
        // Toolkit slugs have underscores, which `slug` would turn into dashes; kith-auth's service names take them,
        // up to 40 characters.
        let toolkit = c.id.strip_prefix(super::composio::PREFIX)?;
        let ok = !toolkit.is_empty()
            && c.id.len() <= 40
            && toolkit.chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' || ch == '-');
        if !ok {
            return None;
        }
        return Some(json!({
            "description": c.description,
            "kind": "mcp",
            "connector": {"id": c.id, "name": c.name, "kind": "composio", "registryName": null, "auth": c.auth, "keys": []},
            "mcp": {"command": "kith", "args": ["serve", "mcp", "composio", "--connector", c.id]},
            "secrets": [],
        }));
    }
    if slug(&c.id) != c.id {
        return None;
    }
    let kind = json!(c.kind);
    let description =
        if c.description.is_empty() { format!("{} (MCP connector)", c.name) } else { c.description.clone() };
    Some(json!({
        "description": description,
        "kind": "mcp",
        "connector": {
            "id": c.id, "name": c.name, "kind": kind,
            "registryName": c.registry_name, "auth": c.auth, "keys": keys,
        },
        "mcp": {
            "command": "kith",
            "args": ["serve", "mcp", kind.as_str().unwrap_or("local"), "--connector", c.id],
        },
        "secrets": [],
    }))
}

fn read(file: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
}

fn is_ours(file: &Path) -> bool {
    read(file).is_some_and(|v| v["connector"].is_object())
}

fn stems(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.strip_suffix(".json").map(str::to_owned))
        .collect()
}

/// Names a new connector id must avoid: the kernel's services and the owner's own files in the machine folder.
fn taken_in(target: &Target) -> Vec<String> {
    let mut names = target.kernel_services.as_deref().map(stems).unwrap_or_default();
    names.extend(stems(&target.services).into_iter().filter(|n| !is_ours(&target.services.join(format!("{n}.json")))));
    names
}

/// For `unique_id`: the service names a connector id must not take (none before `start`).
pub(super) fn taken_names() -> Vec<String> {
    TARGET.get().map(taken_in).unwrap_or_default()
}

fn write_atomic(path: &Path, value: &Value) -> Result<()> {
    let tmp = path.with_extension(format!("json.tmp{}", std::process::id()));
    std::fs::write(&tmp, serde_json::to_string_pretty(value)? + "\n")?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })?;
    Ok(())
}

/// Makes the folder match the connectors: writes what is missing or changed, deletes our files for connectors that
/// are gone, leaves every other file alone.
fn sync(target: &Target, all: &[Entry]) -> Result<()> {
    std::fs::create_dir_all(&target.services).with_context(|| format!("creating {}", target.services.display()))?;
    let kernel: HashSet<String> =
        target.kernel_services.as_deref().map(stems).unwrap_or_default().into_iter().collect();
    let mut keep = HashSet::new();
    for c in all {
        let file = target.services.join(format!("{}.json", c.id));
        let Some(want) = service(c) else { continue };
        if kernel.contains(&c.id) || (file.exists() && !is_ours(&file)) {
            let mut reported = REPORTED.locked();
            if !reported.contains(&c.id) {
                tracing::warn!(connector = %c.id, "not offered to kith agents: its id is already a service name");
                reported.push(c.id.clone());
            }
            continue;
        }
        keep.insert(c.id.clone());
        if read(&file).as_ref() != Some(&want) {
            write_atomic(&file, &want).with_context(|| format!("writing {}", file.display()))?;
        }
    }
    for name in stems(&target.services) {
        let file = target.services.join(format!("{name}.json"));
        if !keep.contains(&name) && is_ours(&file) {
            let _ = std::fs::remove_file(&file);
        }
    }
    Ok(())
}

/// After every change to the connector list (called under the list's lock).
pub(super) fn refresh(all: &[Entry]) {
    if let Some(target) = TARGET.get()
        && let Err(error) = sync(target, all)
    {
        tracing::warn!(error = format!("{error:#}"), "couldn't update the connector services");
    }
}

/// Host start-up: turns the mirror on and brings the folder in line with the catalog. It never reads the vault, so it
/// needs neither the key store nor the core. With no catalog yet it leaves the folder alone (unknown is not empty); the
/// catalog is built, and the folder synced, when the vault first opens.
pub fn start(store: &crate::store::Store) {
    let home = crate::service::home();
    let target = Target {
        services: crate::kernel::machine_dir(&home).join("services"),
        kernel_services: crate::kernel::current_kernel().map(|k| k.join("services")),
    };
    let _ = TARGET.set(target);
    if let Some(target) = TARGET.get() {
        sync_from_catalog(target, store);
    }
}

fn sync_from_catalog(target: &Target, store: &crate::store::Store) {
    let _guard = store.connector_lock.locked();
    match catalog::read(store) {
        Ok(Some(all)) => {
            if let Err(error) = sync(target, &all) {
                tracing::warn!(error = format!("{error:#}"), "couldn't update the connector services");
            }
        }
        Ok(None) => tracing::info!("connector catalog not built yet; it will be when the vault opens"),
        Err(error) => {
            tracing::warn!(error = format!("{error:#}"), "couldn't read the connector catalog to offer to kith agents");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::market::Connector;
    use std::collections::BTreeMap;

    fn connector(id: &str, remote: bool) -> Entry {
        Entry::from(&Connector {
            id: id.into(),
            name: id.to_uppercase(),
            description: String::new(),
            registry_name: Some(format!("io.example/{id}")),
            command: (!remote).then(|| "npx".to_owned()),
            args: vec!["--token=ARGSECRET".into()],
            env: BTreeMap::from([("API_KEY".into(), "ENVSECRET".into())]),
            url: remote.then(|| "https://user:URLSECRET@example.com/mcp?key=QUERYSECRET".to_owned()),
            headers: BTreeMap::from([("Authorization".into(), "HEADERSECRET".into())]),
            oauth: None,
            secret_args: None,
            track: crate::market::Track::default(),
        })
    }

    fn setup() -> (PathBuf, Target) {
        let dir = std::env::temp_dir().join(format!("kith-mirror-{}", uuid::Uuid::new_v4()));
        let kernel = dir.join("kernel/services");
        std::fs::create_dir_all(&kernel).unwrap();
        std::fs::write(kernel.join("slack.json"), "{}").unwrap();
        let target = Target { services: dir.join("machine/services"), kernel_services: Some(kernel) };
        (dir, target)
    }

    #[test]
    fn the_file_has_the_contract_shape_and_no_secret() {
        let (dir, target) = setup();
        sync(&target, &[connector("linear", true), connector("files", false)]).unwrap();
        let text = std::fs::read_to_string(target.services.join("linear.json")).unwrap();
        for secret in ["ENVSECRET", "HEADERSECRET", "URLSECRET", "QUERYSECRET", "ARGSECRET", "example.com"] {
            assert!(!text.contains(secret), "{secret} leaked");
        }
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["kind"], "mcp");
        assert_eq!(v["secrets"], json!([]));
        assert_eq!(v["connector"]["kind"], "remote");
        assert_eq!(v["connector"]["auth"], "none");
        assert_eq!(v["connector"]["registryName"], "io.example/linear");
        assert_eq!(
            v["connector"]["keys"],
            json!([
                {"name": "API_KEY", "set": true, "secret": true},
                {"name": "Authorization", "set": true, "secret": true}
            ])
        );
        assert_eq!(v["mcp"], json!({"command": "kith", "args": ["serve", "mcp", "remote", "--connector", "linear"]}));
        let local = read(&target.services.join("files.json")).unwrap();
        assert_eq!(local["mcp"]["args"][2], "local");
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn app(toolkit: &str) -> Entry {
        catalog::composio_entries(&[crate::market::composio::Connection {
            id: "ca_SECRETACCOUNT".into(),
            toolkit: toolkit.into(),
            name: "Gmail".into(),
            logo: Some("https://logos/g.png".into()),
            status: "active".into(),
        }])
        .remove(0)
    }

    #[test]
    fn a_composio_app_is_mirrored_without_a_secret_and_goes_when_disconnected() {
        let (dir, target) = setup();
        sync(&target, &[connector("linear", true), app("gmail"), app("google_calendar")]).unwrap();
        let text = std::fs::read_to_string(target.services.join("composio-gmail.json")).unwrap();
        assert!(!text.contains("SECRETACCOUNT"));
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["kind"], "mcp");
        assert_eq!(v["secrets"], json!([]));
        assert_eq!(v["connector"]["kind"], "composio");
        assert_eq!(
            v["mcp"],
            json!({"command": "kith", "args": ["serve", "mcp", "composio", "--connector", "composio-gmail"]})
        );
        assert!(target.services.join("composio-google_calendar.json").is_file());
        sync(&target, &[connector("linear", true)]).unwrap();
        assert!(!target.services.join("composio-gmail.json").exists());
        assert!(target.services.join("linear.json").is_file());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn sync_adds_updates_and_removes_only_its_own_files() {
        let (dir, target) = setup();
        std::fs::create_dir_all(&target.services).unwrap();
        std::fs::write(target.services.join("mine.json"), r#"{"kind":"cli"}"#).unwrap();
        sync(&target, &[connector("a", true), connector("b", true)]).unwrap();
        assert!(target.services.join("a.json").is_file() && target.services.join("b.json").is_file());
        sync(&target, &[connector("a", false)]).unwrap();
        assert!(!target.services.join("b.json").exists());
        assert_eq!(read(&target.services.join("a.json")).unwrap()["connector"]["kind"], "local");
        assert!(target.services.join("mine.json").is_file());
        sync(&target, &[]).unwrap();
        assert!(!target.services.join("a.json").exists());
        assert!(target.services.join("mine.json").is_file());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_clashing_id_is_not_mirrored_and_names_are_taken() {
        let (dir, target) = setup();
        std::fs::create_dir_all(&target.services).unwrap();
        std::fs::write(target.services.join("mine.json"), r#"{"kind":"cli"}"#).unwrap();
        sync(&target, &[connector("slack", true), connector("mine", true), connector("ok", true)]).unwrap();
        assert!(!target.services.join("slack.json").exists());
        assert_eq!(std::fs::read_to_string(target.services.join("mine.json")).unwrap(), r#"{"kind":"cli"}"#);
        assert!(target.services.join("ok.json").is_file());
        let taken = taken_in(&target);
        assert!(taken.contains(&"slack".to_owned()) && taken.contains(&"mine".to_owned()));
        assert!(!taken.contains(&"ok".to_owned()));
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn memory_store() -> crate::store::Store {
        // A sealed vault whose core is down: nothing here may need it.
        let link = std::sync::Arc::new(crate::market::vault::memory::MemoryLink::default());
        *link.refuse.locked() = Some("the core is not running".into());
        let mut store = crate::store::Store::open(Path::new(":memory:")).unwrap();
        store.vault = crate::market::vault::Vault::with_link(link, false);
        store
    }

    #[test]
    fn start_syncs_from_the_catalog_with_the_vault_locked() {
        let (dir, target) = setup();
        let store = memory_store();
        let c = Connector {
            id: "files".into(),
            name: "Files".into(),
            description: String::new(),
            registry_name: None,
            command: Some("npx".into()),
            args: vec![],
            env: BTreeMap::new(),
            url: None,
            headers: BTreeMap::new(),
            oauth: None,
            secret_args: None,
            track: crate::market::Track::default(),
        };
        catalog::write(&store, &[c]).unwrap();
        sync_from_catalog(&target, &store);
        assert!(target.services.join("files.json").is_file());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn start_without_a_catalog_deletes_nothing() {
        let (dir, target) = setup();
        sync(&target, &[connector("keep", true)]).unwrap();
        let store = memory_store();
        sync_from_catalog(&target, &store);
        assert!(target.services.join("keep.json").is_file());
        // A catalog that cannot be read is unknown too.
        store.kv_set("connectors.catalog", "{broken").unwrap();
        sync_from_catalog(&target, &store);
        assert!(target.services.join("keep.json").is_file());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
