//! Installed connectors as kith services: one secret-free `<machine dir>/services/<id>.json` per connector, so
//! `kith <agent> connect <id>` can grant it and the kernel's `kith-auth mcp-config` can start it as
//! `kith serve mcp local|remote --connector <id>`. Env and header values, URLs and OAuth tokens stay in the vault; the
//! proxy asks this host for them with the local API token when the agent's session starts.
//!
//! A connector marked `migrated` whose row can be cut safely (`launch::Launch`) starts differently (plan 7.3): a key
//! stdio one as its real command with `${VAR}` for each secret and `secrets: [VAR…]`, a key remote one as
//! `kith serve mcp remote --header-env Header=VAR`; `kith-auth exec` fills the variables from the agent's account.
//!
//! A key connector that could be migrated and is not yet carries `migrating: [VAR…]` (names only; see `migrate`).
//!
//! A file is ours when it has a `connector` key. Files without one (a service the owner wrote) are never touched, and
//! their names count as taken when a connector gets its id. A connected Composio app is mirrored too, as
//! `composio-<toolkit>` served by `kith serve mcp composio`; it holds no secret, the host keeps the key.
//!
//! An app a guest holds an account of their own for (guest-own-connectors) has its file too while the owner has no
//! signed-in one, marked `connector.guestOnly`: kith-auth starts it for that guest's row alone, never for the owner's.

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

/// The host store's key of the apps some guest holds an account of their own for (a JSON list of connector ids). Kept
/// there, so a restart needs neither the vault nor the core to keep their files (`own_accounts::sync_apps` writes it).
const GUEST_APPS: &str = "composio.guest_apps";

/// The apps a file is kept for on a guest's account: none of one whose removal is still owed. A list that can't be read
/// is none: the next pass writes the file back.
fn guest_apps(store: &crate::store::Store) -> Vec<String> {
    let owed = super::removal::owed(store);
    let read = store.kv_read(GUEST_APPS).and_then(|raw| {
        raw.map_or_else(|| Ok(Vec::new()), |raw| serde_json::from_str::<Vec<String>>(&raw).map_err(Into::into))
    });
    match (read, owed) {
        (Ok(apps), Ok(owed)) => apps.into_iter().filter(|a| !owed.contains(a)).collect(),
        _ => Vec::new(),
    }
}

/// A Composio app's toolkit slug when `id` can be a service name. Toolkit slugs have underscores, which `slug` would turn
/// into dashes; kith-auth's service names take them, up to 40 characters.
fn toolkit_of(id: &str) -> Option<&str> {
    let toolkit = id.strip_prefix(super::composio::PREFIX)?;
    let ok = !toolkit.is_empty()
        && id.len() <= 40
        && toolkit.chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' || ch == '-');
    ok.then_some(toolkit)
}

fn composio_file(id: &str, name: &str, description: &str, auth: &str) -> Value {
    json!({
        "description": description,
        "kind": "mcp",
        "connector": {"id": id, "name": name, "kind": "composio", "registryName": null, "auth": auth, "keys": []},
        "mcp": {"command": "kith", "args": ["serve", "mcp", "composio", "--connector", id]},
        "secrets": [],
    })
}

/// What a person calls an app a guest connects.
pub(super) fn app_name(id: &str) -> String {
    match toolkit_of(id) {
        Some("googledrive") => "Google Drive".to_owned(),
        toolkit => super::composio::title_case(toolkit.unwrap_or(id)),
    }
}

/// The file of an app only a guest holds.
fn guest_service(id: &str) -> Option<Value> {
    toolkit_of(id)?;
    let name = app_name(id);
    let mut file = composio_file(id, &name, &name, "signedIn");
    file["connector"]["guestOnly"] = json!(true);
    Some(file)
}

/// The mirror of a connector, or None when its id can't be a file name.
fn service(c: &Entry) -> Option<Value> {
    let keys: Vec<Value> = c.keys.iter().map(|k| json!({"name": k.name, "set": k.set, "secret": k.secret})).collect();
    if c.kind == catalog::COMPOSIO {
        // No server for an app that needs signing in again: it would only answer with errors. The grant stays, and the
        // row's return to signedIn writes the file again.
        if c.auth != "signedIn" {
            return None;
        }
        toolkit_of(&c.id)?;
        return Some(composio_file(&c.id, &c.name, &c.description, &c.auth));
    }
    if slug(&c.id) != c.id {
        return None;
    }
    let kind = json!(c.kind);
    let description =
        if c.description.is_empty() { format!("{} (MCP connector)", c.name) } else { c.description.clone() };
    let (mcp, secrets, launched) = match (&c.launch, c.command.as_deref()) {
        // Migrated (plan 7.3): kith-auth starts the real command with the agent's account, so the host is not asked.
        (Some(l), Some(command)) if c.migrated && c.kind == "local" => {
            (json!({"command": command, "args": l.args}), json!(l.secrets), Some(l))
        }
        (Some(l), _) if c.migrated && c.kind == "remote" => {
            let mut args = vec!["serve".to_owned(), "mcp".into(), "remote".into(), "--connector".into(), c.id.clone()];
            for (header, var) in &l.headers {
                args.extend(["--header-env".to_owned(), format!("{header}={var}")]);
            }
            // A header added after the keys moved (O5K): sent when the account holds it, left out when it doesn't.
            for (header, var) in &l.optional_headers {
                args.extend(["--header-env-optional".to_owned(), format!("{header}={var}")]);
            }
            (json!({"command": "kith", "args": args}), json!(l.secrets), Some(l))
        }
        _ => {
            // A migrated row that can't be cut safely (no marks, a name kith-auth refuses) keeps the proxy form; a sign-in
            // connector always does.
            if c.migrated && c.auth == "none" {
                let mut reported = REPORTED.locked();
                let key = format!("{}:launch", c.id);
                if !reported.contains(&key) {
                    tracing::warn!(connector = %c.id, "migrated, but its row can't start through kith-auth; keeping the proxy");
                    reported.push(key);
                }
            }
            (
                json!({"command": "kith", "args": ["serve", "mcp", kind.as_str().unwrap_or("local"), "--connector", c.id]}),
                json!([]),
                None,
            )
        }
    };
    let mut file = json!({
        "description": description,
        "kind": "mcp",
        "connector": {
            "id": c.id, "name": c.name, "kind": kind,
            "registryName": c.registry_name, "auth": c.auth, "keys": keys,
        },
        "mcp": mcp,
        "secrets": secrets,
    });
    // A key row that is not migrated yet names what its account will hold, so kith-auth's `set` takes the migration's copy
    // into `<id>/default` (O5, MUST 1). Names only; `connect`, `mcp-config` and `exec` read `secrets` alone.
    if !c.migrated && !c.migrating.is_empty() {
        file["migrating"] = json!(c.migrating);
    }
    // A migrated row that starts through kith-auth names the keys that were empty when they moved (`addable`) and those set
    // since (`optional`, O5K), so kith-auth's `set` takes them for `<id>/default` and `exec` fills a set one for the accounts
    // that hold it. Names only; `connect`, `mcp-config` and `ls` read `secrets` alone.
    if let Some(l) = launched {
        if !l.optional.is_empty() {
            file["optional"] = json!(l.optional);
        }
        if !l.addable.is_empty() {
            file["addable"] = json!(l.addable);
        }
    }
    Some(file)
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

/// Makes the folder match the connectors and the guests' apps: writes what is missing or changed, deletes our files for
/// those that are gone, leaves every other file alone.
fn sync(target: &Target, all: &[Entry], guests: &[String]) -> Result<()> {
    std::fs::create_dir_all(&target.services).with_context(|| format!("creating {}", target.services.display()))?;
    let kernel: HashSet<String> =
        target.kernel_services.as_deref().map(stems).unwrap_or_default().into_iter().collect();
    let mut keep = HashSet::new();
    let owners = all.iter().filter_map(|c| Some((c.id.as_str(), service(c)?)));
    // After the owner's: a signed-in app of theirs has its own file, which serves the guests too.
    let guests = guests.iter().filter_map(|id| Some((id.as_str(), guest_service(id)?)));
    for (id, want) in owners.chain(guests) {
        if keep.contains(id) {
            continue;
        }
        let file = target.services.join(format!("{id}.json"));
        if kernel.contains(id) || (file.exists() && !is_ours(&file)) {
            let mut reported = REPORTED.locked();
            if !reported.iter().any(|r| r == id) {
                tracing::warn!(connector = %id, "not offered to kith agents: its id is already a service name");
                reported.push(id.to_owned());
            }
            continue;
        }
        keep.insert(id.to_owned());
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

/// Whether a run finds the host's Composio server under `id`: the file is there, ours, and no kernel service has its name.
fn serves(target: &Target, id: &str) -> bool {
    let kernel = target.kernel_services.as_deref().map(stems).unwrap_or_default();
    !kernel.iter().any(|k| k == id)
        && read(&target.services.join(format!("{id}.json")))
            .is_some_and(|v| v["connector"].is_object() && v["mcp"]["args"][2] == "composio")
}

/// [`serves`] on this host's folder. A host that never started has no folder to judge.
pub(super) fn guest_ready(id: &str) -> bool {
    TARGET.get().is_none_or(|target| serves(target, id))
}

/// After every change to the connector list (called under the list's lock).
pub(super) fn refresh(store: &crate::store::Store, all: &[Entry]) {
    if let Some(target) = TARGET.get()
        && let Err(error) = sync(target, all, &guest_apps(store))
    {
        tracing::warn!(error = format!("{error:#}"), "couldn't update the connector services");
    }
}

/// Keeps `apps` as the ones guests hold accounts for and brings the folder in line. With no catalog yet the folder waits
/// for the first vault open, which reads the list.
pub(super) fn set_guest_apps(store: &crate::store::Store, apps: &[String]) -> Result<()> {
    let _guard = store.connector_lock.locked();
    let text = serde_json::to_string(apps)?;
    if store.kv_read(GUEST_APPS)?.as_deref() != Some(text.as_str()) {
        store.kv_set(GUEST_APPS, &text)?;
    }
    if let Some(all) = catalog::read(store)? {
        refresh(store, &all);
    }
    Ok(())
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
            if let Err(error) = sync(target, &all, &guest_apps(store)) {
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
    use std::collections::{BTreeMap, BTreeSet};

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
            migrated: false,
            migrated_inc: None,
            optional_keys: BTreeSet::new(),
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
        sync(&target, &[connector("linear", true), connector("files", false)], &[]).unwrap();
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

    fn migrated(id: &str, remote: bool) -> Entry {
        let mut c = Connector {
            id: id.into(),
            name: id.to_uppercase(),
            description: String::new(),
            registry_name: None,
            command: (!remote).then(|| "npx".to_owned()),
            args: vec!["-y".into(), "pkg@1.4.2".into(), "POSITIONALSECRET".into(), "--lit".into(), "a${b}".into()],
            env: BTreeMap::from([("API_KEY".into(), "ENVSECRET".into())]),
            url: remote.then(|| "https://example.com/mcp".to_owned()),
            headers: BTreeMap::new(),
            oauth: None,
            secret_args: Some(vec![2]),
            migrated: true,
            migrated_inc: None,
            optional_keys: BTreeSet::new(),
            track: crate::market::Track::default(),
        };
        if remote {
            c.args.clear();
            c.env.clear();
            c.headers = BTreeMap::from([("Authorization".into(), "HEADERSECRET".into())]);
        }
        Entry::from(&c)
    }

    #[test]
    fn a_migrated_stdio_connector_starts_as_its_real_command_with_variables() {
        let (dir, target) = setup();
        sync(&target, &[migrated("files", false)], &[]).unwrap();
        let text = std::fs::read_to_string(target.services.join("files.json")).unwrap();
        for secret in ["POSITIONALSECRET", "ENVSECRET"] {
            assert!(!text.contains(secret), "{secret} leaked");
        }
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["mcp"], json!({"command": "npx", "args": ["-y", "pkg@1.4.2", "${ARG_2}", "--lit", "a$${b}"]}));
        assert_eq!(v["secrets"], json!(["API_KEY", "ARG_2"]));
        // Writing it again changes nothing: the names are stable.
        let again = service(&migrated("files", false)).unwrap();
        assert_eq!(read(&target.services.join("files.json")).unwrap(), again);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_migrated_remote_connector_reads_its_headers_from_the_environment() {
        let (dir, target) = setup();
        sync(&target, &[migrated("hosted", true)], &[]).unwrap();
        let text = std::fs::read_to_string(target.services.join("hosted.json")).unwrap();
        assert!(!text.contains("HEADERSECRET") && !text.contains("example.com"));
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            v["mcp"],
            json!({"command": "kith", "args": [
                "serve", "mcp", "remote", "--connector", "hosted", "--header-env", "Authorization=HEADER_AUTHORIZATION"
            ]})
        );
        assert_eq!(v["secrets"], json!(["HEADER_AUTHORIZATION"]));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_migrated_row_lists_its_optional_and_addable_keys_and_a_remote_one_reads_the_optional_header() {
        // O5K, MUST 1: names only; `secrets` is the required names alone.
        let (dir, target) = setup();
        let mut files = Connector {
            id: "files".into(),
            name: "FILES".into(),
            description: String::new(),
            registry_name: None,
            command: Some("npx".into()),
            args: vec!["-y".into(), "POSITIONALSECRET".into()],
            env: BTreeMap::from([
                ("API_KEY".into(), "ENVSECRET".into()),
                ("LATE_KEY".into(), "LATESECRET".into()),
                ("NEXT_KEY".into(), String::new()),
            ]),
            url: None,
            headers: BTreeMap::new(),
            oauth: None,
            secret_args: Some(vec![1]),
            migrated: true,
            migrated_inc: Some("0".into()),
            optional_keys: BTreeSet::from(["LATE_KEY".to_owned()]),
            track: crate::market::Track::default(),
        };
        let mut hosted = files.clone();
        hosted.id = "hosted".into();
        hosted.command = None;
        hosted.args.clear();
        hosted.env.clear();
        hosted.secret_args = None;
        hosted.url = Some("https://example.com/mcp".into());
        hosted.headers = BTreeMap::from([
            ("Authorization".into(), "HEADERSECRET".into()),
            ("X-Late".into(), "LATEHEADER".into()),
            ("X-Next".into(), String::new()),
        ]);
        hosted.optional_keys = BTreeSet::from(["X-Late".to_owned()]);
        sync(&target, &[Entry::from(&files), Entry::from(&hosted)], &[]).unwrap();
        let read_file = |id: &str| -> (String, Value) {
            let text = std::fs::read_to_string(target.services.join(format!("{id}.json"))).unwrap();
            let v = serde_json::from_str(&text).unwrap();
            (text, v)
        };
        let (text, v) = read_file("files");
        for secret in ["ENVSECRET", "LATESECRET", "POSITIONALSECRET"] {
            assert!(!text.contains(secret), "{secret} leaked");
        }
        assert_eq!(v["secrets"], json!(["API_KEY", "ARG_1"]), "an optional key never grows `secrets`");
        assert_eq!(v["optional"], json!(["LATE_KEY"]));
        assert_eq!(v["addable"], json!(["NEXT_KEY"]));
        let (text, v) = read_file("hosted");
        assert!(!text.contains("LATEHEADER") && !text.contains("HEADERSECRET"));
        assert_eq!(v["secrets"], json!(["HEADER_AUTHORIZATION"]));
        assert_eq!(v["optional"], json!(["HEADER_X_LATE"]));
        assert_eq!(v["addable"], json!(["HEADER_X_NEXT"]));
        assert_eq!(
            v["mcp"]["args"],
            json!([
                "serve",
                "mcp",
                "remote",
                "--connector",
                "hosted",
                "--header-env",
                "Authorization=HEADER_AUTHORIZATION",
                "--header-env-optional",
                "X-Late=HEADER_X_LATE"
            ])
        );
        // A row with nothing optional or addable writes neither key, and one that is not migrated writes neither either.
        files.env.remove("NEXT_KEY");
        files.optional_keys.clear();
        files.env.remove("LATE_KEY");
        sync(&target, &[Entry::from(&files)], &[]).unwrap();
        let (_, v) = read_file("files");
        assert!(v.get("optional").is_none() && v.get("addable").is_none());
        files.migrated = false;
        files.env.insert("NEXT_KEY".into(), String::new());
        sync(&target, &[Entry::from(&files)], &[]).unwrap();
        let (_, v) = read_file("files");
        assert!(v.get("optional").is_none() && v.get("addable").is_none(), "unmigrated rows list `migrating` alone");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_key_row_that_could_migrate_names_what_its_account_will_hold_until_it_has() {
        // O5, MUST 1: names only, so kith-auth's `set` takes the migration's copy; nothing else in the file changes.
        let (dir, target) = setup();
        let row = |migrated: bool| Connector {
            id: "files".into(),
            name: "FILES".into(),
            description: String::new(),
            registry_name: None,
            command: Some("npx".into()),
            args: vec!["-y".into(), "POSITIONALSECRET".into()],
            env: BTreeMap::from([("API_KEY".into(), "ENVSECRET".into())]),
            url: None,
            headers: BTreeMap::new(),
            oauth: None,
            secret_args: Some(vec![1]),
            migrated,
            migrated_inc: migrated.then(|| "0".to_owned()),
            optional_keys: BTreeSet::new(),
            track: crate::market::Track::default(),
        };
        sync(&target, &[Entry::from(&row(false))], &[]).unwrap();
        let text = std::fs::read_to_string(target.services.join("files.json")).unwrap();
        assert!(!text.contains("ENVSECRET") && !text.contains("POSITIONALSECRET"));
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["migrating"], json!(["API_KEY", "ARG_1"]));
        assert_eq!(v["secrets"], json!([]), "connect, mcp-config and exec read `secrets` alone");
        assert_eq!(v["mcp"]["args"], json!(["serve", "mcp", "local", "--connector", "files"]));
        sync(&target, &[Entry::from(&row(true))], &[]).unwrap();
        let v: Value =
            serde_json::from_str(&std::fs::read_to_string(target.services.join("files.json")).unwrap()).unwrap();
        assert!(v.get("migrating").is_none(), "nothing is left to move once it has");
        assert_eq!(v["secrets"], json!(["API_KEY", "ARG_1"]));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_is_not_migrated_or_cannot_be_cut_keeps_the_proxy_form() {
        let (dir, target) = setup();
        let plain = [connector("linear", true), connector("files", false)];
        sync(&target, &plain, &[]).unwrap();
        let before: Vec<String> = ["linear", "files"]
            .map(|id| std::fs::read_to_string(target.services.join(format!("{id}.json"))).unwrap())
            .to_vec();
        // Marked migrated but unmarked (cannot be cut), or signing in: still the proxy, no secrets declared.
        let unmarked = Connector {
            id: "files".into(),
            name: "FILES".into(),
            description: String::new(),
            registry_name: Some("io.example/files".into()),
            command: Some("npx".into()),
            args: vec!["--token=ARGSECRET".into()],
            env: BTreeMap::from([("API_KEY".into(), "ENVSECRET".into())]),
            url: None,
            headers: BTreeMap::new(),
            oauth: None,
            secret_args: None,
            migrated: true,
            migrated_inc: None,
            optional_keys: BTreeSet::new(),
            track: crate::market::Track::default(),
        };
        let mut signin = unmarked.clone();
        signin.id = "linear".into();
        signin.name = "LINEAR".into();
        signin.registry_name = Some("io.example/linear".into());
        signin.command = None;
        signin.url = Some("https://example.com/mcp".into());
        signin.secret_args = Some(vec![]);
        signin.oauth = Some(crate::market::oauth::OAuth::default());
        sync(&target, &[Entry::from(&signin), Entry::from(&unmarked)], &[]).unwrap();
        for (id, was) in ["linear", "files"].iter().zip(&before) {
            let now = read(&target.services.join(format!("{id}.json"))).unwrap();
            let was: Value = serde_json::from_str(was).unwrap();
            assert_eq!(now["mcp"], was["mcp"], "{id}");
            assert_eq!(now["secrets"], json!([]), "{id}");
        }
        // A connector that is not migrated: the file is as before, byte for byte.
        sync(&target, &plain, &[]).unwrap();
        for (id, was) in ["linear", "files"].iter().zip(&before) {
            assert_eq!(&std::fs::read_to_string(target.services.join(format!("{id}.json"))).unwrap(), was);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The file through the real kith-auth: `mcp-config` keeps `${VAR}` as written, `exec` fills it from the account.
    #[cfg(unix)]
    #[tokio::test]
    async fn kith_auth_reads_the_migrated_file_and_fills_the_variables() {
        let r = crate::api::rig::Rig::new().await;
        let target = Target { services: r.dir.join("state/services"), kernel_services: None };
        sync(&target, &[migrated("files", false)], &[]).unwrap();
        let values = r.dir.join("values.env");
        std::fs::write(&values, "API_KEY=FAKEENV\nARG_2=FAKEPOSITIONAL\n").unwrap();
        let reference = |var: &str| format!("env-file:{}#{var}", values.display());
        let auth_file = r.dir.join("auth.json");
        let mut auth: Value = serde_json::from_str(&std::fs::read_to_string(&auth_file).unwrap()).unwrap();
        auth["profiles"] = json!({"files/work": {"API_KEY": reference("API_KEY"), "ARG_2": reference("ARG_2")}});
        auth["grants"] = json!({"house": {"files": "files/work"}});
        std::fs::write(&auth_file, auth.to_string()).unwrap();
        let config: Value = serde_json::from_str(&r.auth(&["mcp-config", "house"])).unwrap();
        let args: Vec<&str> =
            config["mcpServers"]["files"]["args"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert_eq!(args[..6], ["exec", "--for", "house", "files", "--", "npx"]);
        assert_eq!(args[6..], ["-y", "pkg@1.4.2", "${ARG_2}", "--lit", "a$${b}"]);
        assert!(!config.to_string().contains("FAKE"), "no value in the config the engine sees");
        // exec with echo for npx: the variable is filled, and the escaped `$${` is a literal `${`.
        let said = r.auth(&[
            "exec",
            "--for",
            "house",
            "files",
            "--",
            "/bin/echo",
            "-y",
            "pkg@1.4.2",
            "${ARG_2}",
            "--lit",
            "a$${b}",
        ]);
        assert_eq!(said.trim(), "-y pkg@1.4.2 FAKEPOSITIONAL --lit a${b}");
    }

    fn app(toolkit: &str) -> Entry {
        catalog::composio_entries(&[crate::market::composio::Connection {
            id: "ca_SECRETACCOUNT".into(),
            toolkit: toolkit.into(),
            name: "Gmail".into(),
            logo: Some("https://logos/g.png".into()),
            label: None,
            status: "active".into(),
        }])
        .remove(0)
    }

    #[test]
    fn a_signed_out_composio_app_has_no_server_until_it_is_active_again() {
        let (dir, target) = setup();
        let mut gmail = app("gmail");
        sync(&target, std::slice::from_ref(&gmail), &[]).unwrap();
        assert!(target.services.join("composio-gmail.json").is_file());
        gmail.auth = "signedOut".into();
        sync(&target, std::slice::from_ref(&gmail), &[]).unwrap();
        assert!(!target.services.join("composio-gmail.json").exists());
        gmail.auth = "signedIn".into();
        sync(&target, &[gmail], &[]).unwrap();
        assert!(target.services.join("composio-gmail.json").is_file());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_composio_app_is_mirrored_without_a_secret_and_goes_when_disconnected() {
        let (dir, target) = setup();
        sync(&target, &[connector("linear", true), app("gmail"), app("google_calendar")], &[]).unwrap();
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
        sync(&target, &[connector("linear", true)], &[]).unwrap();
        assert!(!target.services.join("composio-gmail.json").exists());
        assert!(target.services.join("linear.json").is_file());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn sync_adds_updates_and_removes_only_its_own_files() {
        let (dir, target) = setup();
        std::fs::create_dir_all(&target.services).unwrap();
        std::fs::write(target.services.join("mine.json"), r#"{"kind":"cli"}"#).unwrap();
        sync(&target, &[connector("a", true), connector("b", true)], &[]).unwrap();
        assert!(target.services.join("a.json").is_file() && target.services.join("b.json").is_file());
        sync(&target, &[connector("a", false)], &[]).unwrap();
        assert!(!target.services.join("b.json").exists());
        assert_eq!(read(&target.services.join("a.json")).unwrap()["connector"]["kind"], "local");
        assert!(target.services.join("mine.json").is_file());
        sync(&target, &[], &[]).unwrap();
        assert!(!target.services.join("a.json").exists());
        assert!(target.services.join("mine.json").is_file());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_clashing_id_is_not_mirrored_and_names_are_taken() {
        let (dir, target) = setup();
        std::fs::create_dir_all(&target.services).unwrap();
        std::fs::write(target.services.join("mine.json"), r#"{"kind":"cli"}"#).unwrap();
        sync(&target, &[connector("slack", true), connector("mine", true), connector("ok", true)], &[]).unwrap();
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
            migrated: false,
            migrated_inc: None,
            optional_keys: BTreeSet::new(),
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
        sync(&target, &[connector("keep", true)], &[]).unwrap();
        let store = memory_store();
        sync_from_catalog(&target, &store);
        assert!(target.services.join("keep.json").is_file());
        // A catalog that cannot be read is unknown too.
        store.kv_set("connectors.catalog", "{broken").unwrap();
        sync_from_catalog(&target, &store);
        assert!(target.services.join("keep.json").is_file());
        std::fs::remove_dir_all(dir).unwrap();
    }

    const DRIVE: &str = "composio-googledrive";

    fn drive(dir: &Target) -> Option<Value> {
        read(&dir.services.join(format!("{DRIVE}.json")))
    }

    #[test]
    fn a_guests_app_has_a_file_though_the_owner_never_connected_it_and_goes_with_the_last_need() {
        let (dir, target) = setup();
        let guests = [DRIVE.to_owned()];
        sync(&target, &[connector("linear", true)], &guests).unwrap();
        let file = drive(&target).unwrap();
        assert_eq!(file["connector"]["guestOnly"], true);
        assert_eq!(file["mcp"], json!({"command": "kith", "args": ["serve", "mcp", "composio", "--connector", DRIVE]}));
        assert!(serves(&target, DRIVE));
        sync(&target, &[connector("linear", true)], &[]).unwrap();
        assert!(drive(&target).is_none() && !serves(&target, DRIVE));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_signed_in_owners_file_serves_the_guests_too_and_a_signed_out_one_is_for_guests_only() {
        let (dir, target) = setup();
        let guests = [DRIVE.to_owned()];
        let mut owners = app("googledrive");
        sync(&target, std::slice::from_ref(&owners), &guests).unwrap();
        assert!(drive(&target).unwrap()["connector"].get("guestOnly").is_none());
        sync(&target, std::slice::from_ref(&owners), &[]).unwrap();
        assert!(drive(&target).is_some(), "the owner still needs it");
        owners.auth = "signedOut".into();
        sync(&target, &[owners], &guests).unwrap();
        assert_eq!(drive(&target).unwrap()["connector"]["guestOnly"], true);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_guests_app_never_overwrites_the_owners_own_file_of_the_same_name() {
        let (dir, target) = setup();
        std::fs::create_dir_all(&target.services).unwrap();
        let file = target.services.join(format!("{DRIVE}.json"));
        std::fs::write(&file, r#"{"kind":"mcp"}"#).unwrap();
        sync(&target, &[], &[DRIVE.to_owned()]).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), r#"{"kind":"mcp"}"#);
        assert!(!serves(&target, DRIVE), "so a guest can't be told it is on");
        std::fs::remove_file(&file).unwrap();
        sync(&target, &[], &[DRIVE.to_owned()]).unwrap();
        assert!(serves(&target, DRIVE), "once the name is free the guest's file is written");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_restart_keeps_a_guests_file_without_the_vault_or_the_core_unless_a_removal_is_owed() {
        let (dir, target) = setup();
        let store = memory_store();
        catalog::write(&store, &[]).unwrap();
        set_guest_apps(&store, &[DRIVE.to_owned()]).unwrap();
        sync_from_catalog(&target, &store);
        assert!(drive(&target).is_some());
        store.kv_set("composio.release_owed", &json!([DRIVE]).to_string()).unwrap();
        sync_from_catalog(&target, &store);
        assert!(drive(&target).is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
