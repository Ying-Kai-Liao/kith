//! Track Registry package releases without interrupting running connectors.

use super::{Connector, connectors, install::package_reference, registry::registry_server, update_connectors};
use crate::{LockExt, hub::Hub, store::Store};
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::time::Instant;

const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const RETRY_INTERVAL: Duration = Duration::from_secs(15 * 60);
const POLL_INTERVAL: Duration = Duration::from_secs(60);

pub async fn automatic_loop(hub: Arc<Hub>) {
    let mut tracker = Tracker::default();
    loop {
        // Clients and bot sessions unlock the vault when needed. Background
        // updates must not cause an unsolicited keychain prompt at login.
        if hub.store.vault.is_open()
            && let Err(error) = tracker.refresh_due(&hub.store, Instant::now(), registry_server).await
        {
            tracing::warn!(error = format!("{error:#}"), "connector update check failed");
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

/// What the update loop records on a connector row. Public fields only reach the catalog; `previous`'s arguments
/// stay in the vault with the rest of the row.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    /// The pinned version in use, once a check passed on it or a roll back restored it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// A newer pinned version a check found and has not applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<i64>,
    /// The last version that passed its check before the current one: what Roll back restores (I7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<Previous>,
    /// A newer version that failed its check. It is never tried again; a still newer one is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_failed: Option<Failed>,
    /// The version the owner rolled off. It is not tried again until a newer one comes out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_off: Option<String>,
}

impl Track {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Previous {
    pub version: String,
    pub command: Option<String>,
    pub args: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Failed {
    pub version: String,
    /// The check's own masked message.
    pub why: String,
}

/// How one `apply_latest` ended.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// Already on the newest pinned version, or not a package this tracks.
    Same,
    Applied,
    /// The newer version failed its check; nothing live changed. The text is the masked reason.
    Failed(String),
    /// A version already failed or was rolled off: not tried again.
    Held,
    /// The row was removed or edited during the check; the result is dropped and the next round tries again.
    Changed,
}

/// The version in use: the recorded one, else read from the package argument.
pub fn current_version(c: &Connector) -> Option<String> {
    if let Some(v) = &c.track.version {
        return Some(v.clone());
    }
    let kind = PackageKind::for_connector(c)?;
    c.args.iter().filter(|a| !a.starts_with('-')).find_map(|a| {
        let (name, version) = kind.split_reference(a)?;
        let digit = |v: &str| v.strip_prefix('v').unwrap_or(v).starts_with(|ch: char| ch.is_ascii_digit());
        (!name.is_empty() && digit(version)).then(|| version.to_owned())
    })
}

/// `rollbackConnector`: put back the version that was live before the last update, and hold the one it replaces off
/// until a newer one comes out. `previous` is only ever set from a version that passed its check (I7).
pub fn rollback_connector(store: &Store, id: &str) -> Result<Value> {
    update_connectors(store, |all| {
        let c = all.iter_mut().find(|c| c.id == id).ok_or_else(|| anyhow!("{id} is not installed"))?;
        let previous = c.track.previous.take().ok_or_else(|| anyhow!("{id} has no earlier version to go back to"))?;
        let rolled_off = current_version(c);
        let mut back = c.clone();
        back.command.clone_from(&previous.command);
        back.args.clone_from(&previous.args);
        if let Some(why) = missing_keys(c, &back) {
            c.track.previous = Some(previous);
            bail!("{why}");
        }
        c.command = previous.command;
        c.args = previous.args;
        c.track.version = Some(previous.version.clone());
        c.track.held_off.clone_from(&rolled_off);
        c.track.updated_at = Some(crate::store::now_ms());
        c.track.update_failed = None;
        c.track.available = None;
        Ok(json!({"id": id, "version": previous.version, "heldOff": rolled_off}))
    })
}

/// One check at a time per connector: the loop, `updateConnector` and a second host process's loop must not run
/// two scratch spawns of the same package against one set of keys.
fn gate(id: &str) -> Arc<tokio::sync::Mutex<()>> {
    static GATES: std::sync::LazyLock<std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> =
        std::sync::LazyLock::new(Default::default);
    GATES.locked().entry(id.to_owned()).or_default().clone()
}

/// One row of the `updateConnector` answer.
#[derive(Debug, PartialEq, serde::Serialize)]
pub struct UpdateItem {
    pub id: String,
    pub from: String,
    pub to: String,
    pub applied: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// `kith connector update`: list (`check`) or apply the newer pinned versions of installed MCP connectors.
/// Without `id` it covers every connector the loop tracks (a Registry package run by npx, uvx, docker or dnx;
/// Composio rows and hand-added URL servers are not). A connector already on the newest version is listed
/// with `to == from` and `applied: false`. A Registry failure becomes that item's `error`; the rest go on.
/// With `id`, an unknown or untracked connector is an error. Applying goes through `apply_latest`, the
/// loop's own step, so whatever makes that safe covers this too.
pub async fn update_connector(store: &Store, id: Option<&str>, check: bool) -> Result<Vec<UpdateItem>> {
    update_connector_with(store, id, check, registry_server, candidate_check).await
}

async fn update_connector_with(
    store: &Store,
    id: Option<&str>,
    check: bool,
    lookup: impl AsyncFn(&str) -> Result<Value>,
    verify: impl for<'a> Fn(&'a Store, &'a Connector) -> Check<'a>,
) -> Result<Vec<UpdateItem>> {
    let installed = connectors(store)?;
    let tracked = |c: &Connector| {
        c.registry_name.is_some()
            && PackageKind::for_connector(c).is_some()
            && !c.id.starts_with(super::composio::PREFIX)
    };
    let picked: Vec<Connector> = match id {
        Some(id) => {
            let c = installed
                .into_iter()
                .find(|c| c.id == id && !c.id.starts_with(super::composio::PREFIX))
                .ok_or_else(|| anyhow!("{id} is not installed"))?;
            if !tracked(&c) {
                bail!("{id} has no Registry package to update");
            }
            vec![c]
        }
        None => installed.into_iter().filter(tracked).collect(),
    };
    let mut items = Vec::new();
    for c in picked {
        let name = c.registry_name.as_deref().unwrap_or_default();
        let mut item =
            UpdateItem { id: c.id.clone(), from: String::new(), to: String::new(), applied: false, error: None };
        let looked = match lookup(name).await {
            Ok(server) => match versions(&c, &server) {
                Ok((from, to)) => {
                    if !check {
                        match apply_latest_with(store, &c, &server, &verify).await {
                            Ok(Outcome::Applied) => item.applied = true,
                            Ok(Outcome::Failed(why)) => item.error = Some(why),
                            Ok(_) => {}
                            Err(error) => item.error = Some(format!("{error:#}")),
                        }
                    } else if from != to {
                        note_available(store, &c, &to)?;
                    }
                    Ok((from, to))
                }
                Err(error) => Err(error),
            },
            Err(error) => Err(error),
        };
        match looked {
            Ok((from, to)) => (item.from, item.to) = (from, to),
            Err(error) => item.error = Some(format!("{error:#}")),
        }
        items.push(item);
    }
    Ok(items)
}

/// The installed version and the newest pinned one (equal when current).
fn versions(c: &Connector, server: &Value) -> Result<(String, String)> {
    if server["name"].as_str() != c.registry_name.as_deref() {
        bail!("Registry returned a different server");
    }
    let kind = PackageKind::for_connector(c).ok_or_else(|| anyhow!("not a Registry package"))?;
    let version = |r: &str| kind.split_reference(r).map_or(r, |(_, v)| v).to_owned();
    Ok(match replacement(c, server)? {
        Some(change) => (version(&c.args[change.index]), version(&change.reference)),
        None => (String::new(), String::new()),
    })
}

#[derive(Default)]
struct Tracker {
    next_check: HashMap<String, Instant>,
}

impl Tracker {
    async fn refresh_due(
        &mut self,
        store: &Store,
        now: Instant,
        lookup: impl AsyncFn(&str) -> Result<Value>,
    ) -> Result<()> {
        let installed = connectors(store)?;
        self.next_check.retain(|id, _| installed.iter().any(|c| c.id == *id));
        for c in installed {
            let Some(name) = c.registry_name.as_deref().filter(|_| PackageKind::for_connector(&c).is_some()) else {
                continue;
            };
            if self.next_check.get(&c.id).is_some_and(|next| *next > now) {
                continue;
            }
            let result = match lookup(name).await {
                Ok(server) => apply_latest(store, &c, &server).await,
                Err(error) => Err(error),
            };
            let interval = match result {
                Ok(outcome) => {
                    match &outcome {
                        Outcome::Applied => tracing::info!(connector = c.id, "connector updated for its next launch"),
                        Outcome::Failed(_) => {
                            tracing::warn!(
                                connector = c.id,
                                "a newer connector version failed its check; kept the old one"
                            );
                        }
                        _ => {}
                    }
                    if outcome == Outcome::Changed { RETRY_INTERVAL } else { CHECK_INTERVAL }
                }
                Err(error) => {
                    tracing::warn!(
                        connector = c.id,
                        error = format!("{error:#}"),
                        "keeping installed connector version"
                    );
                    RETRY_INTERVAL
                }
            };
            self.next_check.insert(c.id, now + interval);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq)]
enum PackageKind {
    Npm,
    Pypi,
    Oci,
    Nuget,
}

impl PackageKind {
    fn for_connector(c: &Connector) -> Option<Self> {
        match c.command.as_deref()? {
            "npx" => Some(Self::Npm),
            "uvx" => Some(Self::Pypi),
            "docker" => Some(Self::Oci),
            "dnx" => Some(Self::Nuget),
            _ => None,
        }
    }

    fn registry_type(self) -> &'static str {
        match self {
            Self::Npm => "npm",
            Self::Pypi => "pypi",
            Self::Oci => "oci",
            Self::Nuget => "nuget",
        }
    }

    fn split_reference(self, reference: &str) -> Option<(&str, &str)> {
        match self {
            Self::Npm | Self::Nuget => reference.rsplit_once('@'),
            Self::Pypi => reference.split_once("=="),
            Self::Oci => {
                reference.split_once('@').or_else(|| reference.rsplit_once(':').filter(|(_, tag)| !tag.contains('/')))
            }
        }
    }
}

struct Replacement {
    index: usize,
    reference: String,
}

/// Match by runtime and package identity, never by the Registry array index.
/// Only the version-bearing argument changes; credentials and user flags stay put.
fn replacement(c: &Connector, server: &Value) -> Result<Option<Replacement>> {
    let Some(kind) = PackageKind::for_connector(c) else { return Ok(None) };
    let mut matched = None;
    for p in server["packages"].as_array().into_iter().flatten() {
        if p["registryType"] != kind.registry_type() || p["transport"]["type"].as_str().is_some_and(|t| t != "stdio") {
            continue;
        }
        let Some(id) = p["identifier"].as_str() else { continue };
        let identity =
            if kind == PackageKind::Oci { kind.split_reference(id).map_or(id, |(name, _)| name) } else { id };
        for (index, arg) in c.args.iter().enumerate() {
            let Some((name, old_version)) = kind.split_reference(arg) else { continue };
            if name != identity {
                continue;
            }
            if matched.is_some() {
                bail!("Registry package selection is ambiguous; keeping installed version");
            }
            let reference = package_reference(p)?;
            let (_, new_version) =
                kind.split_reference(&reference).ok_or_else(|| anyhow!("invalid package reference"))?;
            // Avoid downgrades when a stale Registry replica serves an older release.
            let parse = |v: &str| semver::Version::parse(v.strip_prefix('v').unwrap_or(v));
            if let (Ok(old), Ok(new)) = (parse(old_version), parse(new_version))
                && new < old
            {
                bail!("Registry returned an older package version; keeping installed version");
            }
            matched = Some(Replacement { index, reference });
        }
    }
    matched.map(Some).ok_or_else(|| anyhow!("installed package is no longer offered by the Registry"))
}

/// Remember on the row that a newer pinned version exists, unless it already failed or was rolled off.
fn note_available(store: &Store, c: &Connector, to: &str) -> Result<()> {
    let wanted = (c.track.update_failed.as_ref().is_none_or(|f| f.version != to)
        && c.track.held_off.as_deref() != Some(to))
    .then(|| to.to_owned());
    if c.track.available == wanted {
        return Ok(());
    }
    update_connectors(store, |all| {
        if let Some(row) = all.iter_mut().find(|r| r.id == c.id) {
            row.track.available = wanted;
        }
        Ok(())
    })
}

/// The one path for the loop and `updateConnector`. A newer pinned version is started in a scratch process with the
/// row's current keys and put through the same handshake and tool listing as an install; only a pass writes it.
async fn apply_latest(store: &Store, seen: &Connector, server: &Value) -> Result<Outcome> {
    apply_latest_with(store, seen, server, candidate_check).await
}

/// A candidate check: `Err` means it could not run, `Ok(Err(why))` that it ran and failed. Boxed because a
/// borrowed-argument async closure does not satisfy the `Send` the spawned loop needs.
type Check<'a> = futures::future::BoxFuture<'a, Result<std::result::Result<(), String>>>;

fn candidate_check<'a>(store: &'a Store, c: &'a Connector) -> Check<'a> {
    Box::pin(super::verify::verify_candidate(store, c))
}

async fn apply_latest_with(
    store: &Store,
    seen: &Connector,
    server: &Value,
    check: impl for<'a> Fn(&'a Store, &'a Connector) -> Check<'a>,
) -> Result<Outcome> {
    if seen.registry_name.is_none() || seen.command.is_none() {
        return Ok(Outcome::Same);
    }
    if server["name"].as_str() != seen.registry_name.as_deref() {
        bail!("Registry returned a different server");
    }
    let gate = gate(&seen.id);
    let _turn = gate.lock().await;
    // Read again once it is our turn: the row may have been updated, rolled back or removed while we waited.
    let Some(before) = connectors(store)?.into_iter().find(|c| c.id == seen.id) else { return Ok(Outcome::Changed) };
    let Some(kind) = PackageKind::for_connector(&before) else { return Ok(Outcome::Same) };
    let Some(change) = replacement(&before, server)? else { return Ok(Outcome::Same) };
    if before.args[change.index] == change.reference {
        return Ok(Outcome::Same);
    }
    let version = |r: &str| kind.split_reference(r).map_or(r, |(_, v)| v).to_owned();
    let (from, to) = (version(&before.args[change.index]), version(&change.reference));
    if before.track.held_off.as_deref() == Some(&to)
        || before.track.update_failed.as_ref().is_some_and(|f| f.version == to)
    {
        return Ok(Outcome::Held);
    }
    let mut candidate = before.clone();
    candidate.args[change.index].clone_from(&change.reference);
    // A check that could not run (the core is down, the runtime is missing) says nothing about the candidate: no record.
    let verdict = match missing_keys(&before, &candidate) {
        Some(why) => Err(why),
        None => check(store, &candidate).await?.map_err(|why| {
            if kind == PackageKind::Oci {
                // The scratch container can collide with one an agent is running on the same port; say so, don't loop.
                format!("{why}\nA running agent using this connector can block this check.")
            } else {
                why
            }
        }),
    };
    let unchanged = |c: &Connector| {
        c.registry_name == before.registry_name
            && c.command == before.command
            && c.args == before.args
            && c.env == before.env
            && c.migrated == before.migrated
    };
    update_connectors(store, |all| {
        // A removal, a replacement or a key edit during the check wins: drop the result, try again next round.
        let Some(row) = all.iter_mut().find(|c| c.id == before.id).filter(|c| unchanged(c)) else {
            return Ok(Outcome::Changed);
        };
        row.track.available = None;
        match verdict {
            Ok(()) => {
                row.track.previous =
                    Some(Previous { version: from, command: row.command.clone(), args: row.args.clone() });
                row.args[change.index] = change.reference;
                row.track.version = Some(to);
                row.track.updated_at = Some(crate::store::now_ms());
                row.track.update_failed = None;
                row.track.held_off = None;
                Ok(Outcome::Applied)
            }
            Err(why) => {
                let why: String = why.chars().take(600).collect();
                row.track.update_failed = Some(Failed { version: to, why: why.clone() });
                Ok(Outcome::Failed(why))
            }
        }
    })
}

/// O5, MUST 6: a migrated row's keys are in an account the migration filled from the launch it had. A candidate whose launch
/// declares a name that launch lacked would start with a missing secret, so it is recorded as failed, not applied. The text
/// names variables only.
pub(super) fn missing_keys(before: &Connector, candidate: &Connector) -> Option<String> {
    if !before.migrated {
        return None;
    }
    let had = super::launch::Launch::of(before)?.secrets;
    let Some(now) = super::launch::Launch::of(candidate) else {
        return Some("this version can't start through the connector's account".to_owned());
    };
    let lacks: Vec<&String> = now.secrets.iter().filter(|n| !had.contains(n)).collect();
    (!lacks.is_empty()).then(|| {
        format!(
            "this version needs keys the connector's account doesn't hold ({}); remove and add the connector again to set them",
            lacks.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(", ")
        )
    })
}

#[cfg(test)]
#[path = "updates_tests.rs"]
mod tests;
