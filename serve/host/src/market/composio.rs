//! Composio (<https://composio.dev>): hosted sign-in and tools for ~1,000 apps
//! (Gmail, Slack, GitHub, Notion…), as Marketplace connectors.
//!
//! The user pastes a Composio API key once. Connecting an app goes through
//! Composio's hosted auth link (OAuth works from the phone: Composio owns the
//! callback) or, for key-based apps, a form whose fields the toolkit declares.
//! Each connected app shows up as a connector `composio-<toolkit>`; a bot with
//! some turned on gets the built-in `composio` MCP server, limited to those
//! apps, which searches, describes and runs their tools through this host.
//! The key never leaves the computer.

use crate::store::Store;
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

pub mod guest;
#[cfg(test)]
mod guest_tests;

const API: &str = "https://backend.composio.dev/api/v3.1";
const TIMEOUT: Duration = Duration::from_secs(30);
/// How long the cached accounts count as fresh: a tool call or a status poll inside it asks Composio nothing.
const FRESH_MS: i64 = 60_000;
/// The longest Composio error text we pass on.
const MESSAGE_CAP: usize = 200;

/// Where the tests' fake Composio listens; None means the real one.
#[cfg(test)]
static TEST_API: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

fn api() -> String {
    #[cfg(test)]
    if let Some(base) = TEST_API.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
        return base;
    }
    API.to_owned()
}
/// Connector ids for Composio apps: `composio-<toolkit slug>`.
pub const PREFIX: &str = "composio-";
const SLOT: &str = "composio";
pub const KEY_URL: &str = "https://platform.composio.dev";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    key: String,
    /// Composio's "user": one per computer.
    user_id: String,
    #[serde(default)]
    connections: Vec<Connection>,
    /// When `connections` was last read from Composio (ms since the epoch); 0 for a slot written before this existed.
    #[serde(default)]
    refreshed_at: i64,
    /// Bumped under the connector lock by everything that changes accounts at Composio (a disconnect, dropping older
    /// accounts, a new key) before it calls Composio: a refresh that started earlier saw the old accounts and must not
    /// save them over what came after.
    #[serde(default)]
    generation: u64,
}

/// A connected account, cached so connector listings work offline.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    /// Composio's connected account id.
    pub id: String,
    pub toolkit: String,
    pub name: String,
    #[serde(default)]
    pub logo: Option<String>,
    /// The account's email or label, when Composio's listing names one.
    #[serde(default)]
    pub label: Option<String>,
    /// Composio's status, lowercased (`active`, `initiated`, `failed`, `expired`…).
    pub status: String,
}

impl Connection {
    pub fn active(&self) -> bool {
        self.status == "active"
    }
}

fn load(store: &Store) -> Result<Option<Config>> {
    let Some(raw) = super::vault::read(store, SLOT)?.filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let c: Config = serde_json::from_str(&raw)?;
    Ok((!c.key.is_empty()).then_some(c))
}

fn save(store: &Store, c: &Config) -> Result<()> {
    super::vault::write(store, SLOT, &serde_json::to_string(c)?)?;
    publish(store, &c.connections);
    Ok(())
}

/// Puts the connected apps in the catalog and the mirror, after the vault write and under the connector lock. Failing
/// to is only logged: the vault is the truth and the next vault open rebuilds the catalog.
fn publish(store: &Store, connections: &[Connection]) {
    match super::catalog::write_composio(store, super::catalog::composio_entries_in(store, connections)) {
        Ok(Some(entries)) => super::mirror::refresh(store, &entries),
        Ok(None) => {}
        Err(error) => tracing::warn!(error = format!("{error:#}"), "couldn't update the Composio apps in the catalog"),
    }
}

/// `publish` from the cached accounts, for a change of the owed marks (call it under the connector lock).
pub(super) fn publish_cached(store: &Store) {
    match load(store) {
        Ok(c) => publish(store, c.as_ref().map(|c| c.connections.as_slice()).unwrap_or_default()),
        Err(error) => tracing::warn!(error = format!("{error:#}"), "couldn't read the Composio apps for the catalog"),
    }
}

/// Raises the generation (see `Config::generation`) and returns the config as it now is.
fn bump(store: &Store) -> Result<Config> {
    let _guard = store.connector_lock.lock().map_err(|_| anyhow!("connector storage is busy"))?;
    let mut c = config(store)?;
    c.generation += 1;
    save(store, &c)?;
    Ok(c)
}

fn config(store: &Store) -> Result<Config> {
    load(store)?.ok_or_else(|| anyhow!("Set up Composio in Extensions first."))
}

/// The cached accounts and when they were read from Composio, or None with no key.
pub(super) fn cached(store: &Store) -> Result<Option<(Vec<Connection>, i64)>> {
    Ok(load(store)?.map(|c| (c.connections, c.refreshed_at)))
}

/// Cached connected apps (possibly stale; `refresh` updates them).
pub fn connections(store: &Store) -> Result<Vec<Connection>> {
    Ok(load(store)?.map(|c| c.connections).unwrap_or_default())
}

async fn request(
    key: &str,
    method: reqwest::Method,
    path: &str,
    query: &[(&str, &str)],
    body: Option<&Value>,
) -> Result<Value> {
    let url = reqwest::Url::parse_with_params(&format!("{}{path}", api()), query)?;
    let mut req = crate::http().request(method.clone(), url).header("x-api-key", key).timeout(TIMEOUT);
    if let Some(body) = body {
        req = req.json(body);
    }
    let res = req.send().await.with_context(|| format!("can't reach Composio ({method} {path})"))?;
    let status = res.status();
    let text = res.text().await.unwrap_or_default();
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if !status.is_success() {
        if status.as_u16() == 401 {
            bail!("Composio did not accept the API key. Reconnect in Extensions.");
        }
        match error_message(&v, key) {
            Some(why) => bail!("Composio request failed ({status}): {why}"),
            None => bail!("Composio request failed ({status}). Check the connection and try again."),
        }
    }
    Ok(v)
}

/// What Composio itself said was wrong (`error.message`, `message`, a string `error` or `detail`): one line, capped, and
/// never the API key, whatever the answer echoes.
fn error_message(body: &Value, key: &str) -> Option<String> {
    let said = text(&body["error"]["message"])
        .or_else(|| text(&body["message"]))
        .or_else(|| text(&body["error"]))
        .or_else(|| text(&body["detail"]))?;
    let mut line = said.split_whitespace().collect::<Vec<_>>().join(" ");
    if !key.is_empty() {
        line = line.replace(key, "***");
    }
    if line.chars().count() > MESSAGE_CAP {
        line = line.chars().take(MESSAGE_CAP).collect::<String>() + "…";
    }
    Some(line)
}

async fn get(key: &str, path: &str, query: &[(&str, &str)]) -> Result<Value> {
    request(key, reqwest::Method::GET, path, query, None).await
}

async fn post(key: &str, path: &str, body: &Value) -> Result<Value> {
    request(key, reqwest::Method::POST, path, &[], Some(body)).await
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

/// Lowercase letters, digits, `_` and `-`: toolkit and tool slugs go into URLs.
fn checked_slug(s: &str) -> Result<&str> {
    let ok = !s.is_empty() && s.len() <= 100 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if ok { Ok(s) } else { bail!("`{s}` isn't a Composio slug") }
}

/// `google_calendar` → `Google Calendar`.
pub fn title_case(s: &str) -> String {
    s.split(['_', '-'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

// MARK: setup

pub fn status(store: &Store) -> Result<Value> {
    Ok(json!({"configured": load(store)?.is_some(), "keyUrl": KEY_URL}))
}

/// Checks the key with Composio, then keeps it. An empty key forgets Composio.
pub async fn set_key(store: &Store, key: &str) -> Result<Value> {
    let key = key.trim();
    if key.is_empty() {
        let _guard = store.connector_lock.lock().map_err(|_| anyhow!("connector storage is busy"))?;
        super::vault::write(store, SLOT, "")?;
        publish(store, &[]);
        return status(store);
    }
    get(key, "/toolkits", &[("limit", "1")]).await?;
    {
        let _guard = store.connector_lock.lock().map_err(|_| anyhow!("connector storage is busy"))?;
        let mut c = load(store)?.unwrap_or_default();
        if c.key != key {
            // Another key means another account list.
            c.refreshed_at = 0;
        }
        c.generation += 1;
        key.clone_into(&mut c.key);
        if c.user_id.is_empty() {
            c.user_id = format!("kith-{}", uuid::Uuid::new_v4());
        }
        save(store, &c)?;
    }
    refresh(store).await?;
    status(store)
}

/// Re-reads this computer's connected accounts from Composio.
pub async fn refresh(store: &Store) -> Result<Vec<Connection>> {
    let mut c = config(store)?;
    let v = get(&c.key, "/connected_accounts", &[("user_ids", &c.user_id), ("limit", "200")]).await?;
    // An answer without the list is a failed read, never "no accounts": the cache and the catalog stay as they are.
    if !v["items"].is_array() {
        bail!("Composio's answer had no list of connected apps. Try again.");
    }
    let mut dated: Vec<(String, Connection)> = v["items"]
        .as_array()
        .into_iter()
        .flatten()
        // Belt and braces: the filter is a query parameter Composio could ignore.
        .filter(|a| a["user_id"].as_str().is_none_or(|u| u == c.user_id))
        .filter_map(|a| {
            Some((
                text(&a["created_at"]).unwrap_or_default(),
                Connection {
                    id: text(&a["id"])?,
                    toolkit: text(&a["toolkit"]["slug"])?.to_lowercase(),
                    name: text(&a["toolkit"]["name"]).unwrap_or_default(),
                    logo: text(&a["toolkit"]["logo"]),
                    label: ["data", "params"]
                        .iter()
                        .find_map(|k| text(&a[*k]["email"]))
                        .or_else(|| text(&a["label"]))
                        .or_else(|| text(&a["alias"])),
                    status: text(&a["status"]).unwrap_or_default().to_lowercase(),
                },
            ))
        })
        .collect();
    // Newest first, so the first active account of an app is the one `call` uses.
    dated.sort_by(|a, b| b.0.cmp(&a.0));
    let mut list: Vec<Connection> = dated.into_iter().map(|(_, c)| c).collect();
    // Names and logos from the toolkit list when the account listing omits them.
    for conn in &mut list {
        if let Some(old) = c.connections.iter().find(|o| o.toolkit == conn.toolkit) {
            if conn.name.is_empty() {
                conn.name.clone_from(&old.name);
            }
            if conn.logo.is_none() {
                conn.logo.clone_from(&old.logo);
            }
        }
        if conn.name.is_empty() {
            conn.name = title_case(&conn.toolkit);
        }
    }
    c.connections.clone_from(&list);
    c.refreshed_at = crate::store::now_ms();
    save_refresh(store, &c)?;
    Ok(list)
}

fn fresh(c: &Config) -> bool {
    let age = crate::store::now_ms() - c.refreshed_at;
    (0..FRESH_MS).contains(&age)
}

/// The cached accounts while they are under a minute old, else a fresh read.
pub async fn refresh_if_stale(store: &Store) -> Result<Vec<Connection>> {
    let c = config(store)?;
    if fresh(&c) {
        return Ok(c.connections);
    }
    refresh(store).await
}

/// `refresh_if_stale` for a caller that must not wait (a status poll): one runs at a time, a failure is only logged.
pub async fn refresh_soon(store: &Store) {
    static RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    /// Puts the flag back however this ends, a cancelled task included.
    struct Running;
    impl Drop for Running {
        fn drop(&mut self) {
            RUNNING.store(false, std::sync::atomic::Ordering::Release);
        }
    }
    if RUNNING.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    let _running = Running;
    if let Err(error) = refresh_if_stale(store).await {
        tracing::debug!(error = format!("{error:#}"), "couldn't refresh the Composio accounts");
    }
}

fn save_refresh(store: &Store, refreshed: &Config) -> Result<()> {
    let _guard = store.connector_lock.lock().map_err(|_| anyhow!("connector storage is busy"))?;
    let current = config(store)?;
    if current.key != refreshed.key || current.user_id != refreshed.user_id {
        bail!("Composio credentials changed. Refresh the connections again.");
    }
    if current.generation != refreshed.generation {
        bail!("Composio's accounts changed while they were being read. Refresh the connections again.");
    }
    save(store, refreshed)
}

/// Toolkits to connect: the popular ones, or matches for `search`.
pub async fn toolkits(store: &Store, search: &str, cursor: &str) -> Result<Value> {
    let c = config(store)?;
    let mut query = vec![("limit", "30")];
    let search = search.trim();
    if !search.is_empty() {
        query.push(("search", search));
    }
    if !cursor.is_empty() {
        query.push(("cursor", cursor));
    }
    let (v, connected) = tokio::join!(get(&c.key, "/toolkits", &query), refresh(store));
    let v = v?;
    let connected = connected.unwrap_or(c.connections);
    let items: Vec<Value> = v["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| {
            let slug = text(&t["slug"])?.to_lowercase();
            // Composio's own meta-toolkits aren't apps.
            if slug.starts_with("composio") {
                return None;
            }
            let conn = preferred(&connected, &slug);
            Some(json!({
                "slug": slug,
                "name": text(&t["name"]).unwrap_or_else(|| slug.clone()),
                "description": text(&t["meta"]["description"]).or_else(|| text(&t["description"])),
                "logo": text(&t["meta"]["logo"]).or_else(|| text(&t["logo"])),
                "connection": conn.map(|c| json!({"id": c.id, "status": c.status, "accountLabel": c.label})),
                // Connected but not usable: the app should offer Sign in again.
                "needsSignIn": conn.is_some_and(|c| !c.active()).then_some(true),
            }))
        })
        .collect();
    Ok(json!({"items": items, "nextCursor": text(&v["next_cursor"])}))
}

// MARK: connecting

/// Starts connecting `toolkit`: a hosted link to open, or the fields a key-based app needs.
pub async fn connect(store: &Store, toolkit: &str) -> Result<Value> {
    let c = config(store)?;
    let slug = checked_slug(toolkit)?.to_lowercase();
    let detail = get(&c.key, &format!("/toolkits/{slug}"), &[]).await?;
    let managed = detail["composio_managed_auth_schemes"].as_array().is_some_and(|a| !a.is_empty());
    if !managed && let Some((mode, fields)) = key_fields(&detail) {
        return Ok(json!({"status": "needsFields", "mode": mode, "fields": fields}));
    }
    let name = text(&detail["name"]).unwrap_or_else(|| title_case(&slug));
    let auth_config = auth_config_for(&c.key, &slug, managed, &name).await?;
    let v =
        post(&c.key, "/connected_accounts/link", &json!({"auth_config_id": auth_config, "user_id": c.user_id})).await?;
    let url = text(&v["redirect_url"]).ok_or_else(|| anyhow!("Composio didn't return a sign-in link"))?;
    Ok(json!({"status": "redirect", "url": url, "connection": text(&v["connected_account_id"])}))
}

/// The first non-OAuth scheme a toolkit declares, with its input fields.
fn key_fields(detail: &Value) -> Option<(String, Vec<Value>)> {
    detail["auth_config_details"].as_array()?.iter().find_map(|d| {
        let mode = text(&d["mode"])?.to_uppercase();
        if mode.starts_with("OAUTH") {
            return None;
        }
        let init = &d["fields"]["connected_account_initiation"];
        let mut fields: Vec<Value> = [("required", true), ("optional", false)]
            .iter()
            .flat_map(|(k, required)| {
                init[*k].as_array().into_iter().flatten().filter_map(move |f| {
                    let name = text(&f["name"])?;
                    let secret = f["is_secret"].as_bool().unwrap_or_else(|| {
                        let n = name.to_lowercase();
                        ["key", "token", "secret", "password"].iter().any(|h| n.contains(h))
                    });
                    Some(json!({
                        "name": name,
                        "label": text(&f["display_name"]).unwrap_or_else(|| title_case(&name)),
                        "description": text(&f["description"]),
                        "secret": secret,
                        "required": *required || f["required"].as_bool().unwrap_or(false),
                    }))
                })
            })
            .collect();
        if fields.is_empty() {
            fields.push(json!({"name": "generic_api_key", "label": "API key", "secret": true, "required": true}));
        }
        Some((mode, fields))
    })
}

fn enabled(auth_config: &Value) -> bool {
    text(&auth_config["status"]).is_none_or(|s| s.eq_ignore_ascii_case("enabled") || s.eq_ignore_ascii_case("active"))
}

async fn auth_configs(key: &str, slug: &str) -> Result<Vec<Value>> {
    let list = get(key, "/auth_configs", &[("toolkit_slug", slug), ("limit", "100")]).await?;
    Ok(list["items"].as_array().cloned().unwrap_or_default())
}

/// The auth config a hosted sign-in for `slug` uses. A toolkit Composio manages gets its managed one, made on first use.
/// One it doesn't manage uses an enabled config the owner made in the Composio dashboard, or is refused with what to do.
async fn auth_config_for(key: &str, slug: &str, managed: bool, name: &str) -> Result<String> {
    let all = auth_configs(key, slug).await?;
    let existing = all
        .iter()
        .filter(|a| enabled(a) && !guest::is_guest_config(a))
        .find(|a| !managed || a["is_composio_managed"] == true);
    if let Some(id) = existing.and_then(|a| text(&a["id"])) {
        return Ok(id);
    }
    if !managed {
        bail!(
            "Composio has no managed sign-in for {name}; set up an auth config for it in the Composio dashboard first."
        );
    }
    let v = post(
        key,
        "/auth_configs",
        &json!({"toolkit": {"slug": slug}, "auth_config": {"type": "use_composio_managed_auth", "name": format!("Kith {slug}")}}),
    )
    .await?;
    text(&v["auth_config"]["id"])
        .or_else(|| text(&v["id"]))
        .ok_or_else(|| anyhow!("Composio didn't return an auth config"))
}

/// Connects a key-based app with the fields `connect` asked for.
pub async fn connect_with_fields(
    store: &Store,
    toolkit: &str,
    mode: &str,
    fields: &serde_json::Map<String, Value>,
) -> Result<Value> {
    let c = config(store)?;
    let slug = checked_slug(toolkit)?.to_lowercase();
    let mode = checked_slug(mode)?.to_uppercase();
    let values: serde_json::Map<String, Value> = fields
        .iter()
        .filter(|(_, v)| v.as_str().is_some_and(|s| !s.trim().is_empty()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if values.is_empty() {
        bail!("Fill in the fields first.");
    }
    // One custom config per app and sign-in mode, however many times the form is sent.
    let reuse = auth_configs(&c.key, &slug)
        .await?
        .into_iter()
        .filter(|a| a["is_composio_managed"] != true && enabled(a))
        .filter(|a| text(&a["auth_scheme"]).is_some_and(|s| s.eq_ignore_ascii_case(&mode)))
        .find_map(|a| text(&a["id"]));
    let config = if let Some(id) = reuse {
        id
    } else {
        let created = post(
            &c.key,
            "/auth_configs",
            &json!({"toolkit": {"slug": slug}, "auth_config": {"type": "use_custom_auth", "authScheme": mode, "name": format!("Kith {slug}")}}),
        )
        .await?;
        text(&created["auth_config"]["id"])
            .or_else(|| text(&created["id"]))
            .ok_or_else(|| anyhow!("Composio didn't return an auth config"))?
    };
    let v = post(
        &c.key,
        "/connected_accounts",
        &json!({"auth_config": {"id": config}, "connection": {"user_id": c.user_id, "state": {"authScheme": mode, "val": values}}}),
    )
    .await?;
    let id = text(&v["id"]).ok_or_else(|| anyhow!("Composio didn't return the connection"))?;
    connection(store, &id).await
}

/// One connection's state (polled while the user signs in).
pub async fn connection(store: &Store, id: &str) -> Result<Value> {
    let c = config(store)?;
    let v = get(&c.key, &format!("/connected_accounts/{}", checked_slug(id)?), &[]).await?;
    let status = text(&v["status"]).unwrap_or_default().to_lowercase();
    let toolkit = text(&v["toolkit"]["slug"]).map(|t| t.to_lowercase());
    if status == "active" {
        // A reconnect: the new account is the one, the older ones of the app go (grants stay: they are on the app).
        if let Some(toolkit) = &toolkit {
            drop_older(&c.key, store, toolkit, id).await;
        }
        refresh(store).await?;
    }
    Ok(json!({"id": id, "status": status, "toolkit": toolkit}))
}

/// Deletes every other account of `toolkit` at Composio, so exactly `keep` stays. Best effort: a failure is logged and
/// the next poll tries again.
async fn drop_older(key: &str, store: &Store, toolkit: &str, keep: &str) {
    let Ok(listed) = refresh(store).await else { return };
    let older: Vec<&Connection> = listed.iter().filter(|x| x.toolkit == toolkit && x.id != keep).collect();
    if older.is_empty() {
        return;
    }
    // A read that started before this must not put the accounts about to go back.
    if let Err(error) = bump(store) {
        tracing::warn!(toolkit, error = format!("{error:#}"), "couldn't drop an older Composio account");
        return;
    }
    for old in older {
        let gone = match checked_slug(&old.id) {
            Ok(id) => request(key, reqwest::Method::DELETE, &format!("/connected_accounts/{id}"), &[], None).await,
            Err(e) => Err(e),
        };
        if let Err(error) = gone {
            tracing::warn!(toolkit, error = format!("{error:#}"), "couldn't drop an older Composio account");
        }
    }
}

/// A disconnect that did not finish: how many accounts went before it stopped (0 means nothing changed at Composio).
pub struct DisconnectFailed {
    pub removed: usize,
    pub error: anyhow::Error,
}

/// Disconnects the app behind connector `composio-<toolkit>` (every account of it).
pub async fn disconnect(store: &Store, toolkit: &str) -> Result<(), DisconnectFailed> {
    let fail = |removed, error| DisconnectFailed { removed, error };
    let c = bump(store).map_err(|e| fail(0, e))?;
    let listed = refresh(store).await.map_err(|e| fail(0, e))?;
    let mut removed = 0;
    let mut stopped = None;
    for conn in listed.iter().filter(|x| x.toolkit == toolkit) {
        let gone = match checked_slug(&conn.id) {
            Ok(id) => request(&c.key, reqwest::Method::DELETE, &format!("/connected_accounts/{id}"), &[], None).await,
            Err(e) => Err(e),
        };
        match gone {
            Ok(_) => removed += 1,
            Err(e) => {
                stopped = Some(e);
                break;
            }
        }
    }
    // Also after a failure: an account that did go must not stay listed. A read that fails here only leaves the cache as
    // it was; the app is held back by its owed mark until the next read.
    if let Err(error) = refresh(store).await {
        tracing::warn!(toolkit, error = format!("{error:#}"), "couldn't read the Composio accounts after a disconnect");
    }
    match stopped {
        Some(error) => Err(fail(removed, error)),
        None => Ok(()),
    }
}

// MARK: tools for kith agents

/// The account of `toolkit` to show and to use: its active one, else the newest (`connections` is newest first), so an
/// abandoned connect never hides a working account.
pub fn preferred<'a>(connections: &'a [Connection], toolkit: &str) -> Option<&'a Connection> {
    let mut mine = connections.iter().filter(|c| c.toolkit == toolkit);
    let newest = mine.next()?;
    Some(if newest.active() { newest } else { mine.find(|c| c.active()).unwrap_or(newest) })
}

/// The account a call for `toolkit` runs as: the newest active one (`connections` is newest first). An app that is
/// connected but not active says so the way the app does; one not connected at all says to connect it.
fn account<'a>(connections: &'a [Connection], toolkit: &str) -> Result<&'a Connection> {
    let mine: Vec<&Connection> = connections.iter().filter(|c| c.toolkit == toolkit).collect();
    let Some(first) = mine.first() else {
        bail!("{} isn't connected. Connect it in Kith first.", title_case(toolkit));
    };
    let active = mine.iter().find(|c| c.active()).ok_or_else(|| anyhow!("Sign in to {} again in Kith", first.name))?;
    if mine.iter().filter(|c| c.active()).count() > 1 {
        tracing::info!(toolkit, account = %active.id, "several active Composio accounts; using the newest");
    }
    Ok(active)
}

/// A tool belongs to the connector's app, or the call is refused.
fn check_toolkit(tool: &Value, toolkit: &str) -> Result<()> {
    let of = text(&tool["toolkit"]["slug"]).unwrap_or_default().to_lowercase();
    if of == toolkit {
        return Ok(());
    }
    let slug = text(&tool["slug"]).unwrap_or_default();
    bail!("{slug} belongs to another app; this connector only runs {} tools", title_case(toolkit))
}

async fn tool(key: &str, slug: &str) -> Result<Value> {
    get(key, &format!("/tools/{slug}"), &[("toolkit_versions", "latest")]).await
}

/// A tool call from `kith serve mcp composio --connector <id>`: `search_tools`, `get_tool` or `execute`, all on the
/// connector's app. Runs with this Mac's key and its one Composio user.
pub async fn call(
    store: &Store,
    connector: &str,
    name: &str,
    args: &Value,
    held: &super::access::Held,
) -> Result<Value> {
    let toolkit = connector
        .strip_prefix(PREFIX)
        .map(str::to_lowercase)
        .filter(|t| checked_slug(t).is_ok())
        .ok_or_else(|| anyhow!("`{connector}` isn't a Composio connector"))?;
    // A guest's call runs as their own Composio user and account (the slot beside their profile), never as this
    // computer's user or "the toolkit's one account": nothing below is reachable for them.
    if held.guest {
        return guest::call(store, &toolkit, held, name, args).await;
    }
    let c = config(store)?;
    // The cache serves while it is under a minute old and when Composio can't be reached; an account that is not usable
    // there is looked up once more, since the app may have been signed in since.
    let mut read_now = !fresh(&c);
    let connections = if read_now {
        match refresh(store).await {
            Ok(list) => list,
            Err(error) => {
                read_now = false;
                tracing::debug!(error = format!("{error:#}"), "using the cached Composio accounts");
                c.connections.clone()
            }
        }
    } else {
        c.connections.clone()
    };
    let account = match account(&connections, &toolkit) {
        Ok(a) => a.clone(),
        Err(first) if !read_now => match refresh(store).await {
            Ok(list) => account(&list, &toolkit)?.clone(),
            Err(_) => return Err(first),
        },
        Err(error) => return Err(error),
    };
    let account = &account;
    let result = run_tool(&c, &toolkit, account, name, args).await;
    if result.is_err() && !read_now {
        // A failure on the cached account may be its expiry: look again so the next call and the app say so.
        let _ = refresh(store).await;
    }
    result
}

async fn run_tool(c: &Config, toolkit: &str, account: &Connection, name: &str, args: &Value) -> Result<Value> {
    let toolkit = toolkit.to_owned();
    match name {
        "search_tools" => {
            let query = args["query"].as_str().unwrap_or_default();
            let v = get(&c.key, "/tools", &[("toolkit_slug", &toolkit), ("query", query), ("limit", "10")]).await?;
            let found: Vec<Value> = v["items"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|t| {
                    json!({
                        "slug": t["slug"], "name": t["name"],
                        "description": t["description"].as_str().map(|d| d.chars().take(300).collect::<String>()),
                    })
                })
                .collect();
            Ok(json!(found))
        }
        "get_tool" => {
            let slug = checked_slug(args["slug"].as_str().unwrap_or_default())?;
            let t = tool(&c.key, slug).await?;
            check_toolkit(&t, &toolkit)?;
            Ok(
                json!({"slug": t["slug"], "name": t["name"], "description": t["description"], "input_parameters": t["input_parameters"]}),
            )
        }
        "execute" => {
            let slug = checked_slug(args["slug"].as_str().unwrap_or_default())?;
            let t = tool(&c.key, slug).await?;
            check_toolkit(&t, &toolkit)?;
            let arguments = args.get("arguments").filter(|a| a.is_object()).cloned().unwrap_or_else(|| json!({}));
            let v = post(
                &c.key,
                &format!("/tools/execute/{slug}"),
                &json!({"user_id": c.user_id, "connected_account_id": account.id, "arguments": arguments}),
            )
            .await?;
            if v["successful"] == false {
                bail!("{}", text(&v["error"]).unwrap_or_else(|| "the tool failed".into()));
            }
            Ok(v["data"].clone())
        }
        other => bail!("unknown tool {other}"),
    }
}

/// MCP tools of the `composio` server, all on the one app the server was started for.
pub const INSTRUCTIONS: &str = "Act in one connected app through Composio. Find a tool with `search_tools`, read its \
parameters with `get_tool`, then run it with `execute`. Tool slugs look like GMAIL_SEND_EMAIL.";

pub fn tools() -> Value {
    json!([
        {
            "name": "search_tools",
            "description": "Find tools in this app by what they do, e.g. \"send an email\" or \"create an issue\".",
            "inputSchema": {
                "type": "object",
                "properties": {"query": {"type": "string", "description": "What you want to do."}},
                "required": ["query"],
            },
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "get_tool",
            "description": "A tool's description and input parameters (JSON Schema).",
            "inputSchema": {"type": "object", "properties": {"slug": {"type": "string"}}, "required": ["slug"]},
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "execute",
            "description": "Run a tool with arguments that match its input parameters.",
            "inputSchema": {
                "type": "object",
                "properties": {"slug": {"type": "string"}, "arguments": {"type": "object"}},
                "required": ["slug", "arguments"],
            },
        },
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn(id: &str, toolkit: &str, status: &str) -> Connection {
        Connection {
            id: id.into(),
            toolkit: toolkit.into(),
            name: title_case(toolkit),
            logo: None,
            label: None,
            status: status.into(),
        }
    }

    #[test]
    fn a_tool_of_another_app_is_refused() {
        let tool = json!({"slug": "SLACK_SEND_MESSAGE", "toolkit": {"slug": "slack"}});
        assert!(check_toolkit(&tool, "gmail").is_err());
        assert!(check_toolkit(&tool, "slack").is_ok());
        assert!(check_toolkit(&json!({"slug": "X"}), "gmail").is_err(), "no toolkit named: refused");
    }

    #[test]
    fn an_expired_or_unfinished_account_is_refused_and_the_newest_active_one_is_used() {
        let list = [conn("c1", "gmail", "expired"), conn("c2", "gmail", "initiated")];
        assert_eq!(account(&list, "gmail").unwrap_err().to_string(), "Sign in to Gmail again in Kith");
        let list = [conn("new", "gmail", "active"), conn("old", "gmail", "active"), conn("x", "slack", "active")];
        assert_eq!(account(&list, "gmail").unwrap().id, "new");
        assert!(account(&list, "notion").unwrap_err().to_string().contains("isn't connected"));
    }

    #[test]
    fn the_server_has_three_tools_and_no_list_apps() {
        let names: Vec<String> =
            tools().as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_owned()).collect();
        assert_eq!(names, ["search_tools", "get_tool", "execute"]);
    }

    #[test]
    fn stale_refresh_cannot_restore_removed_or_replaced_credentials() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let old = Config { key: "old-key".into(), user_id: "user".into(), ..Config::default() };
        save(&store, &old).unwrap();
        super::super::vault::write(&store, SLOT, "").unwrap();
        assert!(save_refresh(&store, &old).is_err());
        assert!(load(&store).unwrap().is_none());
        let new = Config { key: "new-key".into(), ..old.clone() };
        save(&store, &new).unwrap();
        assert!(save_refresh(&store, &old).is_err());
        assert_eq!(load(&store).unwrap().unwrap().key, "new-key");
    }

    #[test]
    fn reads_key_based_fields() {
        let detail = json!({
            "composio_managed_auth_schemes": [],
            "auth_config_details": [
                {"mode": "OAUTH2", "fields": {}},
                {"mode": "API_KEY", "fields": {"connected_account_initiation": {
                    "required": [{"name": "api_key", "display_name": "API Key"}],
                    "optional": [{"name": "subdomain", "description": "Your workspace"}],
                }}},
            ],
        });
        let (mode, fields) = key_fields(&detail).unwrap();
        assert_eq!(mode, "API_KEY");
        assert_eq!(fields[0]["name"], "api_key");
        assert_eq!(fields[0]["secret"], true);
        assert_eq!(fields[0]["required"], true);
        assert_eq!(fields[1]["label"], "Subdomain");
        assert_eq!(fields[1]["secret"], false);
        assert_eq!(fields[1]["required"], false);
    }

    #[test]
    fn slugs_stay_out_of_paths() {
        assert!(checked_slug("GMAIL_SEND_EMAIL").is_ok());
        assert!(checked_slug("ca_abc-123").is_ok());
        assert!(checked_slug("../auth_configs").is_err());
        assert!(checked_slug("a/b").is_err());
        assert!(checked_slug("").is_err());
    }

    // MARK: against a fake Composio

    use super::super::removal;
    use std::sync::{Arc, Mutex};

    pub(super) type Seen = Arc<Mutex<Vec<(String, String, Value)>>>;

    /// A Composio on loopback: `answer(method, path, body)` gives the status and JSON; every request is kept. Holding it
    /// holds the one fake that the module-wide base address allows.
    pub(super) struct Fake {
        pub(super) seen: Seen,
        /// The API key each request came with, in order (a fingerprint is enough to tell which key paid a delete).
        pub(super) keys: Arc<Mutex<Vec<(String, String, String)>>>,
        /// Each request's method, path and query string.
        pub(super) queries: Arc<Mutex<Vec<(String, String, String)>>>,
        _serial: tokio::sync::MutexGuard<'static, ()>,
    }

    impl Fake {
        pub(super) async fn start(answer: impl Fn(&str, &str, &Value) -> (u16, Value) + Send + Sync + 'static) -> Self {
            static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
            let serial = SERIAL.lock().await;
            let seen: Seen = Arc::default();
            let keys: Arc<Mutex<Vec<(String, String, String)>>> = Arc::default();
            let key_log = keys.clone();
            let queries: Arc<Mutex<Vec<(String, String, String)>>> = Arc::default();
            let query_log = queries.clone();
            let log = seen.clone();
            let answer = Arc::new(answer);
            let app = axum::Router::new().fallback(
                move |method: axum::http::Method,
                      uri: axum::http::Uri,
                      headers: axum::http::HeaderMap,
                      body: axum::body::Bytes| {
                    let (log, answer, key_log) = (log.clone(), answer.clone(), key_log.clone());
                    let query_log = query_log.clone();
                    async move {
                        query_log.lock().unwrap().push((
                            method.to_string(),
                            uri.path().to_owned(),
                            uri.query().unwrap_or_default().to_owned(),
                        ));
                        let key = headers.get("x-api-key").and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned();
                        key_log.lock().unwrap().push((method.to_string(), uri.path().to_owned(), key));
                        let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                        let path = uri.path().to_owned();
                        log.lock().unwrap().push((method.to_string(), path.clone(), body.clone()));
                        let (status, v) = answer(method.as_str(), &path, &body);
                        (axum::http::StatusCode::from_u16(status).unwrap(), axum::Json(v))
                    }
                },
            );
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            *TEST_API.lock().unwrap() = Some(format!("http://{}", listener.local_addr().unwrap()));
            tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
            Fake { seen, keys, queries, _serial: serial }
        }

        /// The keys the requests of `method` `path` came with.
        pub(super) fn keys_of(&self, method: &str, path: &str) -> Vec<String> {
            self.keys
                .lock()
                .unwrap()
                .iter()
                .filter(|(m, p, _)| m == method && p == path)
                .map(|(_, _, k)| k.clone())
                .collect()
        }

        pub(super) fn count(&self, method: &str, path: &str) -> usize {
            self.seen.lock().unwrap().iter().filter(|(m, p, _)| m == method && p == path).count()
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            *TEST_API.lock().unwrap() = None;
        }
    }

    pub(super) const KEY: &str = "ak_SECRETKEY";

    pub(super) fn store_with(connections: Vec<Connection>, refreshed_at: i64) -> Store {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        save(&store, &Config { key: KEY.into(), user_id: "u1".into(), connections, refreshed_at, generation: 0 })
            .unwrap();
        store
    }

    fn account_json(id: &str, toolkit: &str, status: &str, created: &str) -> Value {
        json!({"id": id, "user_id": "u1", "status": status, "created_at": created,
               "toolkit": {"slug": toolkit, "name": title_case(toolkit)}})
    }

    #[test]
    fn an_account_that_is_active_beats_a_newer_unfinished_one() {
        let list = [conn("new", "gmail", "initiated"), conn("old", "gmail", "active"), conn("s", "slack", "expired")];
        assert_eq!(preferred(&list, "gmail").unwrap().id, "old");
        assert_eq!(preferred(&list, "slack").unwrap().id, "s");
        let list = [conn("a", "gmail", "failed"), conn("b", "gmail", "expired")];
        assert_eq!(preferred(&list, "gmail").unwrap().id, "a", "none active: the newest");
        assert!(preferred(&list, "notion").is_none());
    }

    #[test]
    fn composios_message_is_passed_on_in_one_short_line_without_the_key() {
        let body = json!({"error": {"message": "Bad   request\n  for ak_SECRETKEY here"}});
        assert_eq!(error_message(&body, KEY).unwrap(), "Bad request for *** here");
        assert_eq!(error_message(&json!({"message": "nope"}), KEY).unwrap(), "nope");
        assert_eq!(error_message(&json!({"error": "plain"}), KEY).unwrap(), "plain");
        assert!(error_message(&json!({"x": 1}), KEY).is_none());
        let long = error_message(&json!({"message": "x".repeat(500)}), KEY).unwrap();
        assert!(long.chars().count() <= MESSAGE_CAP + 1);
    }

    #[tokio::test]
    async fn a_failed_request_says_what_composio_said() {
        let _fake = Fake::start(|_, _, _| (400, json!({"error": {"message": "Toolkit is disabled"}}))).await;
        let store = store_with(vec![], 0);
        let error = connect(&store, "gmail").await.unwrap_err().to_string();
        assert_eq!(error, "Composio request failed (400 Bad Request): Toolkit is disabled");
        assert!(!error.contains(KEY));
    }

    #[tokio::test]
    async fn the_key_being_refused_keeps_its_own_words() {
        let _fake = Fake::start(|_, _, _| (401, json!({"error": {"message": "Invalid API key"}}))).await;
        let store = store_with(vec![], 0);
        let error = connect(&store, "gmail").await.unwrap_err().to_string();
        assert_eq!(error, "Composio did not accept the API key. Reconnect in Extensions.");
    }

    #[tokio::test]
    async fn an_oauth_app_composio_does_not_manage_says_what_to_do() {
        let fake = Fake::start(|_, path, _| match path {
            "/toolkits/zed" => (
                200,
                json!({"name": "Zed", "composio_managed_auth_schemes": [], "auth_config_details": [{"mode": "OAUTH2"}]}),
            ),
            _ => (200, json!({"items": []})),
        })
        .await;
        let store = store_with(vec![], 0);
        let error = connect(&store, "zed").await.unwrap_err().to_string();
        assert_eq!(
            error,
            "Composio has no managed sign-in for Zed; set up an auth config for it in the Composio dashboard first."
        );
        assert_eq!(fake.count("POST", "/auth_configs"), 0, "nothing was made");
    }

    #[tokio::test]
    async fn an_oauth_app_with_a_dashboard_config_uses_it() {
        let _fake = Fake::start(|method, path, _| match (method, path) {
            ("GET", "/toolkits/zed") => (
                200,
                json!({"name": "Zed", "composio_managed_auth_schemes": [], "auth_config_details": [{"mode": "OAUTH2"}]}),
            ),
            ("GET", "/auth_configs") => (200, json!({"items": [{"id": "ac_mine", "status": "ENABLED"}]})),
            ("POST", "/connected_accounts/link") => (200, json!({"redirect_url": "https://x/y", "connected_account_id": "ca1"})),
            _ => (404, json!({})),
        })
        .await;
        let store = store_with(vec![], 0);
        assert_eq!(connect(&store, "zed").await.unwrap()["url"], "https://x/y");
    }

    #[tokio::test]
    async fn the_form_reuses_the_custom_auth_config_of_the_same_mode() {
        let fake = Fake::start(|method, path, _| match (method, path) {
            ("GET", "/auth_configs") => (
                200,
                json!({"items": [
                    {"id": "ac_managed", "is_composio_managed": true, "auth_scheme": "API_KEY", "status": "ENABLED"},
                    {"id": "ac_oauth", "auth_scheme": "OAUTH2", "status": "ENABLED"},
                    {"id": "ac_mine", "auth_scheme": "API_KEY", "status": "ENABLED"},
                ]}),
            ),
            ("POST", "/connected_accounts") => (200, json!({"id": "ca1"})),
            ("GET", "/connected_accounts/ca1") => (200, json!({"status": "INITIATED", "toolkit": {"slug": "acme"}})),
            _ => (404, json!({})),
        })
        .await;
        let store = store_with(vec![], 0);
        let fields = json!({"api_key": "k"}).as_object().unwrap().clone();
        connect_with_fields(&store, "acme", "api_key", &fields).await.unwrap();
        assert_eq!(fake.count("POST", "/auth_configs"), 0, "no second config");
        let seen = fake.seen.lock().unwrap();
        let made = seen.iter().find(|(m, p, _)| m == "POST" && p == "/connected_accounts").unwrap();
        assert_eq!(made.2["auth_config"]["id"], "ac_mine");
    }

    #[tokio::test]
    async fn the_form_makes_a_config_when_there_is_none() {
        let fake = Fake::start(|method, path, _| match (method, path) {
            ("GET", "/auth_configs") => (200, json!({"items": []})),
            ("POST", "/auth_configs") => (200, json!({"auth_config": {"id": "ac_new"}})),
            ("POST", "/connected_accounts") => (200, json!({"id": "ca1"})),
            ("GET", "/connected_accounts/ca1") => (200, json!({"status": "INITIATED", "toolkit": {"slug": "acme"}})),
            _ => (404, json!({})),
        })
        .await;
        let store = store_with(vec![], 0);
        let fields = json!({"api_key": "k"}).as_object().unwrap().clone();
        connect_with_fields(&store, "acme", "API_KEY", &fields).await.unwrap();
        assert_eq!(fake.count("POST", "/auth_configs"), 1);
    }

    #[tokio::test]
    async fn the_toolkit_list_shows_the_active_account_not_an_abandoned_connect() {
        let _fake = Fake::start(|_, path, _| match path {
            "/toolkits" => (200, json!({"items": [{"slug": "gmail", "name": "Gmail"}], "next_cursor": "c2"})),
            "/connected_accounts" => (
                200,
                json!({"items": [
                    account_json("ca_new", "gmail", "INITIATED", "2026-12-03T10:00:00Z"),
                    account_json("ca_old", "gmail", "ACTIVE", "2026-12-01T10:00:00Z"),
                ]}),
            ),
            _ => (404, json!({})),
        })
        .await;
        let store = store_with(vec![], 0);
        let v = toolkits(&store, "", "c1").await.unwrap();
        assert_eq!(v["items"][0]["connection"]["id"], "ca_old");
        assert_eq!(v["items"][0]["connection"]["status"], "active");
        assert!(v["items"][0]["needsSignIn"].is_null());
        assert_eq!(v["nextCursor"], "c2", "the cursor comes back");
    }

    #[tokio::test]
    async fn an_expired_app_is_flagged_for_signing_in_again() {
        let _fake = Fake::start(|_, path, _| match path {
            "/toolkits" => (200, json!({"items": [{"slug": "gmail", "name": "Gmail"}]})),
            "/connected_accounts" => {
                (200, json!({"items": [account_json("ca1", "gmail", "EXPIRED", "2026-12-01T10:00:00Z")]}))
            }
            _ => (404, json!({})),
        })
        .await;
        let store = store_with(vec![], 0);
        let v = toolkits(&store, "", "").await.unwrap();
        assert_eq!(v["items"][0]["needsSignIn"], true);
    }

    #[tokio::test]
    async fn an_answer_without_a_list_does_not_empty_the_cache_or_the_apps() {
        let _fake = Fake::start(|_, _, _| (200, json!({"unexpected": true}))).await;
        let store = store_with(vec![conn("c1", "gmail", "active")], 0);
        assert!(refresh(&store).await.is_err());
        assert_eq!(connections(&store).unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_failed_list_keeps_what_was_cached() {
        let _fake = Fake::start(|_, _, _| (503, json!({}))).await;
        let store = store_with(vec![conn("c1", "gmail", "active")], 0);
        assert!(refresh(&store).await.is_err());
        assert_eq!(connections(&store).unwrap().len(), 1);
    }

    fn tool_fake() -> impl Fn(&str, &str, &Value) -> (u16, Value) + Send + Sync + 'static {
        |method, path, _| match (method, path) {
            ("GET", "/connected_accounts") => {
                (200, json!({"items": [account_json("ca1", "gmail", "ACTIVE", "2026-12-01T10:00:00Z")]}))
            }
            ("GET", "/tools/GMAIL_FETCH") => (200, json!({"slug": "GMAIL_FETCH", "toolkit": {"slug": "gmail"}})),
            ("POST", "/tools/execute/GMAIL_FETCH") => (200, json!({"successful": true, "data": {"n": 1}})),
            _ => (404, json!({})),
        }
    }

    #[tokio::test]
    async fn tool_calls_inside_a_minute_do_not_ask_composio_for_the_accounts() {
        let fake = Fake::start(tool_fake()).await;
        let store = store_with(vec![conn("ca1", "gmail", "active")], crate::store::now_ms());
        let args = json!({"slug": "GMAIL_FETCH", "arguments": {}});
        for _ in 0..3 {
            assert_eq!(
                call(&store, "composio-gmail", "execute", &args, &crate::market::access::Held::default())
                    .await
                    .unwrap(),
                json!({"n": 1})
            );
        }
        assert_eq!(fake.count("GET", "/connected_accounts"), 0);
    }

    #[tokio::test]
    async fn a_stale_cache_is_read_once_and_then_serves() {
        let fake = Fake::start(tool_fake()).await;
        let store = store_with(vec![], 0);
        let args = json!({"slug": "GMAIL_FETCH", "arguments": {}});
        for _ in 0..3 {
            call(&store, "composio-gmail", "execute", &args, &crate::market::access::Held::default()).await.unwrap();
        }
        assert_eq!(fake.count("GET", "/connected_accounts"), 1);
    }

    #[tokio::test]
    async fn an_app_signed_in_since_the_cache_is_found_by_one_more_read() {
        let fake = Fake::start(tool_fake()).await;
        let store = store_with(vec![conn("ca0", "gmail", "expired")], crate::store::now_ms());
        let args = json!({"slug": "GMAIL_FETCH", "arguments": {}});
        assert_eq!(
            call(&store, "composio-gmail", "execute", &args, &crate::market::access::Held::default()).await.unwrap(),
            json!({"n": 1})
        );
        assert_eq!(fake.count("GET", "/connected_accounts"), 1);
    }

    #[tokio::test]
    async fn a_status_poll_refreshes_a_stale_cache_only() {
        let fake = Fake::start(tool_fake()).await;
        let stale = store_with(vec![], 0);
        refresh_soon(&stale).await;
        assert_eq!(fake.count("GET", "/connected_accounts"), 1);
        refresh_soon(&stale).await;
        assert_eq!(fake.count("GET", "/connected_accounts"), 1, "now fresh");
    }

    #[tokio::test]
    async fn signing_in_again_leaves_exactly_one_account() {
        let fake = Fake::start(|method, path, _| match (method, path) {
            ("GET", "/connected_accounts/ca_new") => (200, json!({"status": "ACTIVE", "toolkit": {"slug": "gmail"}})),
            ("GET", "/connected_accounts") => (
                200,
                json!({"items": [
                    account_json("ca_new", "gmail", "ACTIVE", "2026-12-03T10:00:00Z"),
                    account_json("ca_old", "gmail", "ACTIVE", "2026-12-01T10:00:00Z"),
                    account_json("ca_slack", "slack", "ACTIVE", "2026-12-01T10:00:00Z"),
                ]}),
            ),
            ("DELETE", "/connected_accounts/ca_old") => (200, json!({})),
            _ => (404, json!({})),
        })
        .await;
        let store = store_with(vec![], 0);
        connection(&store, "ca_new").await.unwrap();
        assert_eq!(fake.count("DELETE", "/connected_accounts/ca_old"), 1);
        assert_eq!(fake.count("DELETE", "/connected_accounts/ca_new"), 0);
        assert_eq!(fake.count("DELETE", "/connected_accounts/ca_slack"), 0);
    }

    #[test]
    fn a_slot_from_before_these_fields_still_loads() {
        let raw =
            r#"{"key":"k","userId":"u","connections":[{"id":"a","toolkit":"gmail","name":"Gmail","status":"active"}]}"#;
        let c: Config = serde_json::from_str(raw).unwrap();
        assert_eq!(c.refreshed_at, 0);
        assert!(c.connections[0].label.is_none());
        assert!(!fresh(&c));
    }

    /// kith-auth's grants as a fake: the rows that hold each connector, and the order of what was asked.
    #[derive(Default)]
    struct Rows {
        held: Mutex<Vec<(String, String)>>,
        calls: Mutex<Vec<String>>,
        /// kith-auth refusing every release (a core that is down).
        refuse: std::sync::atomic::AtomicBool,
    }

    #[allow(clippy::unused_async_trait_impl)] // the fake rows have nothing to wait for
    impl removal::Grants for Rows {
        async fn holders(&self, connector: &str) -> Result<Vec<String>> {
            self.calls.lock().unwrap().push(format!("holders {connector}"));
            Ok(self.held.lock().unwrap().iter().filter(|(_, c)| c == connector).map(|(r, _)| r.clone()).collect())
        }
        async fn release(&self, row: &str, connector: &str) -> Result<()> {
            self.calls.lock().unwrap().push(format!("release {row}"));
            if self.refuse.load(std::sync::atomic::Ordering::Relaxed) {
                bail!("the core is down");
            }
            self.held.lock().unwrap().retain(|(r, c)| !(r == row && c == connector));
            Ok(())
        }
    }

    fn rows(held: &[(&str, &str)]) -> Rows {
        Rows { held: Mutex::new(held.iter().map(|(r, c)| ((*r).into(), (*c).into())).collect()), ..Rows::default() }
    }

    #[tokio::test]
    async fn removing_an_app_takes_it_from_every_row_including_person_and_retired_ones() {
        let fake = Fake::start(|method, path, _| match (method, path) {
            ("GET", "/connected_accounts") => {
                (200, json!({"items": [account_json("ca1", "gmail", "ACTIVE", "2026-12-01T10:00:00Z")]}))
            }
            ("DELETE", "/connected_accounts/ca1") => (200, json!({})),
            _ => (404, json!({})),
        })
        .await;
        let store = store_with(vec![], 0);
        let grants = rows(&[
            ("nova", "composio-gmail"),
            ("nova@sam", "composio-gmail"),
            ("retired", "composio-gmail"),
            ("nova", "composio-slack"),
        ]);
        removal::remove_composio(&store, "gmail", &grants).await.unwrap();
        assert_eq!(fake.count("DELETE", "/connected_accounts/ca1"), 1);
        assert_eq!(*grants.held.lock().unwrap(), [("nova".to_owned(), "composio-slack".to_owned())]);
        let calls = grants.calls.lock().unwrap();
        assert_eq!(calls[0], "holders composio-gmail", "holders are read before anything is deleted");
    }

    #[tokio::test]
    async fn a_composio_failure_leaves_every_grant_and_says_so() {
        let _fake = Fake::start(|method, path, _| match (method, path) {
            ("GET", "/connected_accounts") => {
                (200, json!({"items": [account_json("ca1", "gmail", "ACTIVE", "2026-12-01T10:00:00Z")]}))
            }
            _ => (500, json!({"message": "upstream down"})),
        })
        .await;
        let store = store_with(vec![], 0);
        let grants = rows(&[("nova", "composio-gmail")]);
        let error = removal::remove_composio(&store, "gmail", &grants).await.unwrap_err().to_string();
        assert_eq!(error, "Couldn't remove Gmail.", "the vendor's words go to the log");
        assert!(!error.contains("composio-"), "no id on screen: {error}");
        assert_eq!(grants.held.lock().unwrap().len(), 1);
        assert!(removal::owed(&store).unwrap().is_empty(), "the mark ended: nothing changed");
        assert!(!grants.calls.lock().unwrap().iter().any(|c| c.starts_with("release")));
    }

    #[tokio::test]
    async fn forgetting_the_key_first_takes_every_composio_app_from_its_holders() {
        let store = store_with(vec![conn("ca1", "gmail", "active"), conn("ca2", "slack", "expired")], 0);
        let grants = rows(&[("nova@sam", "composio-gmail"), ("kit", "composio-slack"), ("kit", "github")]);
        removal::release_composio(&store, &grants).await.unwrap();
        assert_eq!(*grants.held.lock().unwrap(), [("kit".to_owned(), "github".to_owned())]);
        assert_eq!(removal::owed(&store).unwrap().len(), 2, "marked until the slot is cleared and the holders re-read");
        removal::settle_owed(&store, &grants, None).await.unwrap();
        assert_eq!(removal::owed(&store).unwrap().len(), 0);
    }

    fn catalog_with_apps(store: &Store, connections: &[Connection]) {
        super::super::catalog::write(store, &[]).unwrap();
        super::super::catalog::write_composio(store, super::super::catalog::composio_entries_in(store, connections))
            .unwrap();
    }

    fn app_ids(store: &Store) -> Vec<String> {
        super::super::catalog::read(store).unwrap().unwrap().into_iter().map(|e| e.id).collect()
    }

    /// One Gmail account that is gone from the list once it is deleted.
    fn gmail_fake() -> impl Fn(&str, &str, &Value) -> (u16, Value) + Send + Sync + 'static {
        let deleted = std::sync::atomic::AtomicBool::new(false);
        move |method, path, _| match (method, path) {
            ("GET", "/connected_accounts") if deleted.load(std::sync::atomic::Ordering::Relaxed) => {
                (200, json!({"items": []}))
            }
            ("GET", "/connected_accounts") => {
                (200, json!({"items": [account_json("ca1", "gmail", "ACTIVE", "2026-12-01T10:00:00Z")]}))
            }
            ("DELETE", "/connected_accounts/ca1") => {
                deleted.store(true, std::sync::atomic::Ordering::Relaxed);
                (200, json!({}))
            }
            _ => (404, json!({})),
        }
    }

    #[tokio::test]
    async fn an_owed_release_survives_a_failed_one_and_the_app_stays_out_of_the_catalog() {
        let _fake = Fake::start(gmail_fake()).await;
        let store = store_with(vec![conn("ca1", "gmail", "active")], 0);
        catalog_with_apps(&store, &[conn("ca1", "gmail", "active")]);
        assert_eq!(app_ids(&store), ["composio-gmail"]);
        let grants = rows(&[("nova@sam", "composio-gmail")]);
        grants.refuse.store(true, std::sync::atomic::Ordering::Relaxed);
        let error = removal::remove_composio(&store, "gmail", &grants).await.unwrap_err().to_string();
        assert_eq!(error, "Couldn't finish removing Gmail.");
        assert_eq!(removal::owed(&store).unwrap(), ["composio-gmail"], "the mark is durable");
        assert!(app_ids(&store).is_empty(), "no row, so no service file: nothing can connect it");
        // The sweep (host start, a status poll) finishes it once kith-auth answers.
        assert!(removal::settle_owed(&store, &grants, None).await.is_err(), "still refused: the mark stays");
        assert_eq!(removal::owed(&store).unwrap().len(), 1);
        grants.refuse.store(false, std::sync::atomic::Ordering::Relaxed);
        removal::settle_owed(&store, &grants, None).await.unwrap();
        assert_eq!(removal::owed(&store).unwrap().len(), 0);
        assert!(grants.held.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn connecting_an_app_first_finishes_its_owed_release_and_refuses_if_it_cannot() {
        let store = store_with(vec![], 0);
        removal::release_apps(&store, &rows(&[]), &[]).await.unwrap();
        let grants = rows(&[("nova", "composio-gmail"), ("nova", "composio-slack")]);
        grants.refuse.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(removal::release_apps(&store, &grants, &["gmail".to_owned(), "slack".to_owned()]).await.is_err());
        assert_eq!(removal::owed(&store).unwrap().len(), 2);
        let refused = removal::settle_owed(&store, &grants, Some("gmail")).await.unwrap_err().to_string();
        assert_eq!(refused, "Couldn't finish removing Gmail.");
        grants.refuse.store(false, std::sync::atomic::Ordering::Relaxed);
        removal::settle_owed(&store, &grants, Some("gmail")).await.unwrap();
        assert_eq!(removal::owed(&store).unwrap(), ["composio-slack"], "only that app was finished");
        assert_eq!(grants.held.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_partial_delete_does_not_say_nothing_changed_and_keeps_the_mark() {
        let fake = Fake::start(|method, path, _| match (method, path) {
            ("GET", "/connected_accounts") => (
                200,
                json!({"items": [
                    account_json("ca1", "gmail", "ACTIVE", "2026-12-02T10:00:00Z"),
                    account_json("ca2", "gmail", "ACTIVE", "2026-12-01T10:00:00Z"),
                ]}),
            ),
            ("DELETE", "/connected_accounts/ca1") => (200, json!({})),
            _ => (500, json!({"message": "boom"})),
        })
        .await;
        let store = store_with(vec![], 0);
        let grants = rows(&[("nova", "composio-gmail")]);
        let error = removal::remove_composio(&store, "gmail", &grants).await.unwrap_err().to_string();
        assert_eq!(error, "Couldn't finish removing Gmail.");
        assert_eq!(removal::owed(&store).unwrap(), ["composio-gmail"]);
        assert_eq!(fake.count("DELETE", "/connected_accounts/ca1"), 1);
        assert_eq!(grants.held.lock().unwrap().len(), 1, "grants wait for the sweep");
    }

    #[tokio::test]
    async fn a_refresh_that_started_before_a_disconnect_cannot_save_over_it() {
        let _fake = Fake::start(gmail_fake()).await;
        let store = store_with(vec![conn("ca1", "gmail", "active")], 0);
        let before = config(&store).unwrap();
        removal::remove_composio(&store, "gmail", &rows(&[])).await.unwrap();
        assert!(config(&store).unwrap().generation > before.generation);
        // The old read still carries the account that was deleted.
        assert!(save_refresh(&store, &before).is_err());
        assert!(connections(&store).unwrap().is_empty(), "the stale list was not put back");
        // A new key counts too.
        let keyed = config(&store).unwrap();
        let mut other = keyed.clone();
        other.generation += 1;
        save(&store, &other).unwrap();
        assert!(save_refresh(&store, &keyed).is_err());
    }

    #[test]
    fn a_new_key_that_lists_none_of_an_apps_accounts_releases_that_app() {
        let before = [conn("a1", "gmail", "active"), conn("s1", "slack", "active"), conn("s2", "slack", "expired")];
        let after = [conn("s2", "slack", "expired"), conn("n1", "notion", "active")];
        assert_eq!(removal::gone_apps(&before, &after), ["gmail"]);
        assert_eq!(removal::gone_apps(&before, &before).len(), 0);
    }

    #[tokio::test]
    #[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
    async fn the_real_kith_auth_lists_and_releases_every_kind_of_row() {
        let r = crate::api::rig::Rig::new().await;
        let held = |row: &str| json!({row: {"composio-gmail": "composio-gmail/host", "github": "github/host"}});
        // auth.json as kith-auth keeps it: a live agent, a person's row on it, and a retired agent that is gone.
        let path = r.dir.join("auth.json");
        let mut auth: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        for row in ["house", "house@sam", "retired-agent"] {
            auth["grants"].as_object_mut().unwrap().extend(held(row).as_object().unwrap().clone());
        }
        std::fs::write(&path, serde_json::to_string(&auth).unwrap()).unwrap();
        let mut seen = removal::Grants::holders(&removal::AuthCli, "composio-gmail").await.unwrap();
        seen.sort();
        assert_eq!(seen, ["house", "house@sam", "retired-agent"], "agent@person and retired rows are listed");
        for row in &seen {
            removal::Grants::release(&removal::AuthCli, row, "composio-gmail").await.unwrap();
        }
        assert_eq!(removal::Grants::holders(&removal::AuthCli, "composio-gmail").await.unwrap().len(), 0);
        let others = removal::Grants::holders(&removal::AuthCli, "github").await.unwrap();
        assert_eq!(others.len(), 3, "another connector is untouched");
    }

    #[tokio::test]
    async fn a_second_remove_that_fails_early_does_not_end_an_earlier_owed_release() {
        let _fake = Fake::start(|_, _, _| (503, json!({}))).await;
        let store = store_with(vec![conn("ca1", "gmail", "active")], 0);
        let grants = rows(&[("nova@sam", "composio-gmail")]);
        // An earlier remove left gmail owed: its grant is still held.
        removal::release_apps(&store, &rows(&[]), &[]).await.unwrap();
        store.kv_set("composio.release_owed", r#"["composio-gmail"]"#).unwrap();
        let error = removal::remove_composio(&store, "gmail", &grants).await.unwrap_err().to_string();
        assert_eq!(error, "Couldn't remove Gmail.");
        assert_eq!(removal::owed(&store).unwrap(), ["composio-gmail"], "the earlier mark stays");
        assert_eq!(grants.held.lock().unwrap().len(), 1);
    }

    #[test]
    fn an_owed_list_that_cannot_be_read_hides_every_app() {
        let store = store_with(vec![conn("ca1", "gmail", "active")], 0);
        let list = [conn("ca1", "gmail", "active")];
        assert_eq!(super::super::catalog::composio_entries_in(&store, &list).len(), 1);
        store.kv_set("composio.release_owed", "{broken").unwrap();
        assert_eq!(super::super::catalog::composio_entries_in(&store, &list).len(), 0);
    }

    #[tokio::test]
    async fn a_key_change_is_compared_on_the_first_good_read_even_if_the_first_one_failed() {
        let store = store_with(vec![conn("a1", "gmail", "active"), conn("s1", "slack", "active")], 1);
        let grants = rows(&[("nova", "composio-gmail"), ("nova", "composio-slack")]);
        removal::note_key_change(&store).unwrap();
        // The new key was saved but its first read failed: nothing to compare yet, nothing released.
        let mut c = config(&store).unwrap();
        c.key = "ak_NEWKEY".into();
        c.generation += 1;
        save(&store, &c).unwrap();
        removal::settle_owed(&store, &grants, None).await.unwrap();
        assert_eq!(grants.held.lock().unwrap().len(), 2);
        // A later read lists slack's account only.
        let mut c = config(&store).unwrap();
        c.connections = vec![conn("s1", "slack", "active")];
        c.refreshed_at = crate::store::now_ms() + 1000;
        save(&store, &c).unwrap();
        removal::settle_owed(&store, &grants, None).await.unwrap();
        assert_eq!(*grants.held.lock().unwrap(), [("nova".to_owned(), "composio-slack".to_owned())]);
        assert!(store.kv_read("composio.key_change").unwrap().is_none(), "the note is spent");
        assert_eq!(removal::owed(&store).unwrap().len(), 0);
    }
}
