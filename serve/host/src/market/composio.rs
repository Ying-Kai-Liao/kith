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

const API: &str = "https://backend.composio.dev/api/v3.1";
const TIMEOUT: Duration = Duration::from_secs(30);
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
    match super::catalog::write_composio(store, super::catalog::composio_entries(connections)) {
        Ok(Some(entries)) => super::mirror::refresh(&entries),
        Ok(None) => {}
        Err(error) => tracing::warn!(error = format!("{error:#}"), "couldn't update the Composio apps in the catalog"),
    }
}

fn config(store: &Store) -> Result<Config> {
    load(store)?.ok_or_else(|| anyhow!("Set up Composio in Extensions first."))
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
    let url = reqwest::Url::parse_with_params(&format!("{API}{path}"), query)?;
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
        bail!("Composio request failed ({status}). Check the connection and try again.");
    }
    Ok(v)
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
fn title_case(s: &str) -> String {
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
    save_refresh(store, &c)?;
    Ok(list)
}

fn save_refresh(store: &Store, refreshed: &Config) -> Result<()> {
    let _guard = store.connector_lock.lock().map_err(|_| anyhow!("connector storage is busy"))?;
    let current = config(store)?;
    if current.key != refreshed.key || current.user_id != refreshed.user_id {
        bail!("Composio credentials changed. Refresh the connections again.");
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
            let conn = connected.iter().find(|c| c.toolkit == slug);
            Some(json!({
                "slug": slug,
                "name": text(&t["name"]).unwrap_or_else(|| slug.clone()),
                "description": text(&t["meta"]["description"]).or_else(|| text(&t["description"])),
                "logo": text(&t["meta"]["logo"]).or_else(|| text(&t["logo"])),
                "connection": conn.map(|c| json!({"id": c.id, "status": c.status})),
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
    let auth_config = managed_auth_config(&c.key, &slug).await?;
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

/// A Composio-managed auth config for `slug`, made on first use.
async fn managed_auth_config(key: &str, slug: &str) -> Result<String> {
    let list = get(key, "/auth_configs", &[("toolkit_slug", slug), ("limit", "100")]).await?;
    let existing = list["items"].as_array().into_iter().flatten().find(|a| {
        a["is_composio_managed"] == true
            && text(&a["status"]).is_none_or(|s| s.eq_ignore_ascii_case("enabled") || s.eq_ignore_ascii_case("active"))
    });
    if let Some(id) = existing.and_then(|a| text(&a["id"])) {
        return Ok(id);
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
    let config = post(
        &c.key,
        "/auth_configs",
        &json!({"toolkit": {"slug": slug}, "auth_config": {"type": "use_custom_auth", "authScheme": mode, "name": format!("Kith {slug}")}}),
    )
    .await?;
    let config = text(&config["auth_config"]["id"])
        .or_else(|| text(&config["id"]))
        .ok_or_else(|| anyhow!("Composio didn't return an auth config"))?;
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
    if status == "active" {
        refresh(store).await?;
    }
    Ok(json!({"id": id, "status": status, "toolkit": text(&v["toolkit"]["slug"])}))
}

/// Disconnects the app behind connector `composio-<toolkit>` (every account of it).
pub async fn disconnect(store: &Store, toolkit: &str) -> Result<()> {
    let c = config(store)?;
    for conn in refresh(store).await?.iter().filter(|x| x.toolkit == toolkit) {
        request(
            &c.key,
            reqwest::Method::DELETE,
            &format!("/connected_accounts/{}", checked_slug(&conn.id)?),
            &[],
            None,
        )
        .await?;
    }
    refresh(store).await?;
    Ok(())
}

// MARK: tools for kith agents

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
pub async fn call(store: &Store, connector: &str, name: &str, args: &Value) -> Result<Value> {
    let toolkit = connector
        .strip_prefix(PREFIX)
        .map(str::to_lowercase)
        .filter(|t| checked_slug(t).is_ok())
        .ok_or_else(|| anyhow!("`{connector}` isn't a Composio connector"))?;
    let c = config(store)?;
    // Fresh state, so an account that expired is refused here; the cache serves when Composio can't be reached.
    let connections = match refresh(store).await {
        Ok(list) => list,
        Err(error) => {
            tracing::debug!(error = format!("{error:#}"), "using the cached Composio accounts");
            c.connections.clone()
        }
    };
    let account = account(&connections, &toolkit)?;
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
        let old = Config { key: "old-key".into(), user_id: "user".into(), connections: vec![] };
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
}
