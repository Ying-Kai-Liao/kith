//! The marketplace behind the phone's Plugins screen:
//!
//! - **Connectors** are MCP servers, found in the official MCP Registry
//!   (<https://registry.modelcontextprotocol.io>) or added by hand. They're
//!   installed once per computer and handed to the agent as `mcpServers` when a
//!   bot that has them turned on starts or resumes its session.
//! - **Apps** are connected through Composio and listed as `composio-*`
//!   connectors; see `composio`.
//! - **Skills** are instruction folders (a `SKILL.md` plus any files it uses),
//!   from <https://github.com/anthropics/skills> or written by hand, kept in
//!   `~/.kith/serve/skills/<id>`. A bot that has one turned on is told where it is
//!   and reads it when the task calls for it.
//! - **Agents** come from the ACP registry; see `backends`.
//!
//! Registry and GitHub JSON is untrusted input: names become ids and paths, so
//! they're reduced to a safe slug first. Secret values (API keys, tokens) stay
//! on this computer; listings only say which keys are set.

pub mod access;
pub mod backfill;
pub mod catalog;
pub mod composio;
pub mod credentials;
pub mod launch;
pub mod logins;
pub mod migrate;
pub mod mirror;
pub mod oauth;
pub mod own_accounts;
pub mod passwords;
pub mod removal;
pub mod requests;
pub mod runtime;
pub mod vault;
pub mod verify;

mod install;
mod registry;
mod skills;
mod template;
mod updates;
pub use updates::Track;

pub use install::{add_custom_connector, import_connectors, install_connector, list_connectors};
pub use registry::{browse_connectors, connector_info, refresh_first_page};
pub use skills::{
    add_custom_skill, browse_skills, expand_command, install_skill, list_skills, remove_skill, skill_details,
    slash_command, turn_on_installed_once,
};

/// Test switch: while on, a registry lookup on this thread panics.
#[cfg(test)]
pub fn registry_no_lookups(on: bool) {
    registry::NO_LOOKUPS.set(on);
}

pub use updates::{automatic_loop, rollback_connector, update_connector};

use crate::LockExt;
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

const MCP_REGISTRY: &str = "https://registry.modelcontextprotocol.io/v0/servers";
const SKILLS_REPO: &str = "anthropics/skills";
const UA: &str = concat!("kith-serve/", env!("CARGO_PKG_VERSION"));
const TIMEOUT: Duration = Duration::from_secs(15);
/// Registry search is slow (often 20-30 s); lookups by name are fast.
const SEARCH_TIMEOUT: Duration = Duration::from_secs(45);

// MARK: stored items

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Connector {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// The MCP Registry name it was installed from, if any.
    #[serde(default)]
    pub registry_name: Option<String>,
    /// stdio servers: the command the agent spawns.
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Remote (streamable HTTP) servers.
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// Remote servers that want sign-in; see `oauth`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth: Option<oauth::OAuth>,
    /// Positions of `args` that hold a secret (a positional one too), recorded at install so an error masks them. `None`:
    /// installed before marks existed, so the name of the flag in front of a value stands in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_args: Option<Vec<usize>>,
    /// Set by the migration (O5, plan 7.5 step 4) once kith-auth holds this connector's keys: the mirror then starts the
    /// server as its real command through `kith-auth exec`, and the host stops serving its values. Never set elsewhere;
    /// rows from before it load as false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub migrated: bool,
    /// The incarnation of `<id>/default` the migration copied the keys to (`profile_incs`; `"0"` for an account made before
    /// incarnations), set with `migrated`. The old-form proxies' fallback serves the vault only to that account at that
    /// incarnation (R-incRefs). An older host ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub migrated_inc: Option<String>,
    /// For a migrated row: the key fields (env keys, header names) that were empty when the keys moved and have been set
    /// since (O5K). They are the account's OPTIONAL names: the service file lists them under `optional`, not `secrets`, so
    /// `kith-auth exec` fills one only for an account that holds it and never refuses an account that lacks it. Set in the
    /// commit that writes the value; an older host ignores it (its residual: the key counts as required there).
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub optional_keys: std::collections::BTreeSet<String>,
    /// What the update loop knows about this row's version; rows from before it load as empty.
    #[serde(default, skip_serializing_if = "updates::Track::is_empty")]
    pub track: Track,
}

impl Connector {
    /// What clients see: everything but the secret values.
    pub fn public(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "description": self.description,
            "registryName": self.registry_name,
            "kind": if self.command.is_some() { "local" } else { "remote" },
            "command": self.command.clone(),
            "url": self.url.as_deref().and_then(|raw| reqwest::Url::parse(raw).ok()).map(|mut url| {
                let _ = url.set_username(""); let _ = url.set_password(None);
                url.set_query(None); url.set_fragment(None); url.to_string()
            }),
            "keys": self.env.keys().chain(self.headers.keys()).collect::<Vec<_>>(),
            "auth": match &self.oauth {
                None => "none",
                Some(o) if o.signed_in() => "signedIn",
                Some(_) => "signedOut",
            },
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Skill {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// "anthropics/skills" or "custom".
    #[serde(default)]
    pub source: String,
}

impl Skill {
    pub fn dir(&self) -> PathBuf {
        skills_dir().join(&self.id)
    }

    fn public(&self) -> Value {
        json!({"id": self.id, "name": self.name, "description": self.description, "source": self.source,
               "path": self.dir().join("SKILL.md").to_string_lossy()})
    }
}

fn skills_dir() -> PathBuf {
    crate::service::data_dir().join("skills")
}

/// Lowercase ASCII letters, digits and dashes; never empty, never a path.
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').chars().take(48).collect::<String>();
    if out.is_empty() { "item".into() } else { out }
}

fn load<T: for<'de> Deserialize<'de>>(store: &crate::store::Store, key: &str) -> Vec<T> {
    store.kv_get(key).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn connectors(store: &crate::store::Store) -> Result<Vec<Connector>> {
    vault::read(store, "connectors")?.map_or_else(|| Ok(Vec::new()), |s| serde_json::from_str(&s).map_err(Into::into))
}

pub fn skills(store: &crate::store::Store) -> Vec<Skill> {
    load(store, "skills")
}

fn save<T: Serialize>(store: &crate::store::Store, key: &str, items: &[T]) -> Result<()> {
    store.kv_set(key, &serde_json::to_string(items)?)
}

pub fn save_connectors(store: &crate::store::Store, items: &[Connector]) -> Result<()> {
    vault::write(store, "connectors", &serde_json::to_string(items)?)
}

/// Serialize read/modify/write so OAuth refreshes and installations cannot replace each other.
pub fn update_connectors<T>(
    store: &crate::store::Store,
    change: impl FnOnce(&mut Vec<Connector>) -> Result<T>,
) -> Result<T> {
    let _guard = store.connector_lock.locked();
    let mut all = connectors(store)?;
    let result = change(&mut all)?;
    // The vault first: a failed write must leave the catalog and the mirror as they were.
    save_connectors(store, &all)?;
    // The vault is the truth; a catalog that can't be written is put right the next time the vault opens.
    match catalog::write(store, &all) {
        Ok(entries) => {
            mirror::refresh(store, &entries);
            migrate::wake_for(&entries);
        }
        Err(error) => tracing::warn!(error = format!("{error:#}"), "couldn't update the connector catalog"),
    }
    Ok(result)
}

fn add_connector(store: &crate::store::Store, mut c: Connector) -> Result<Value> {
    update_connectors(store, |all| {
        if let Some(name) = c.registry_name.as_deref()
            && let Some(existing) = all.iter().find(|x| x.registry_name.as_deref() == Some(name))
        {
            return Ok(existing.public());
        }
        c.id = connector_id(store, &c.name, all)?;
        let public = c.public();
        all.push(c);
        Ok(public)
    })
}

/// An id for a new connector: unlike any installed one, any removed one (a removed id is never used again, so no grant
/// left behind can reach a newcomer: see `removal`) and any service name it would shadow.
fn connector_id(store: &crate::store::Store, name: &str, all: &[Connector]) -> Result<String> {
    let mut taken: Vec<String> = all.iter().map(|c| c.id.clone()).collect();
    taken.extend(removal::removed_ids(store)?);
    taken.extend(mirror::taken_names());
    Ok(unique_id(name, &taken))
}

fn unique_id(base: &str, taken: &[String]) -> String {
    let base = slug(base);
    let mut id = base.clone();
    let mut n = 2;
    while taken.contains(&id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

async fn get_json(url: &str) -> Result<Value> {
    get_json_within(url, TIMEOUT).await
}

async fn get_json_within(url: &str, timeout: Duration) -> Result<Value> {
    let res = crate::http().get(url).header("user-agent", UA).timeout(timeout).send().await?;
    if !res.status().is_success() {
        bail!("{} answered {}", url.split('/').nth(2).unwrap_or(url), res.status());
    }
    Ok(res.json().await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_are_safe() {
        assert_eq!(slug("GitHub MCP Server"), "github-mcp-server");
        assert_eq!(slug("../../etc/passwd"), "etc-passwd");
        assert_eq!(slug("中文"), "item");
    }

    #[test]
    fn a_connectors_public_view_hides_its_secrets() {
        let mut c = Connector {
            id: "gh".into(),
            name: "Hub".into(),
            description: String::new(),
            registry_name: None,
            command: Some("npx".into()),
            args: vec!["-y".into(), "pkg@1".into()],
            env: BTreeMap::from([("TOKEN".into(), "x".into())]),
            url: None,
            headers: BTreeMap::new(),
            oauth: None,
            secret_args: None,
            migrated: false,
            migrated_inc: None,
            optional_keys: std::collections::BTreeSet::new(),
            track: Track::default(),
        };
        assert!(c.public().get("env").is_none(), "secrets never leave the host");
        c.command = None;
        c.url = Some("https://example.com/mcp".into());
        c.oauth = Some(oauth::OAuth::default());
        assert_eq!(c.public()["auth"], "signedOut");
    }
}
