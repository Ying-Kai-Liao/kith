//! A guest's own Composio account (docs/plans/guest-own-connectors.md sections 3 and 5). Kai's key pays and keeps the
//! tokens, but each guest connection is a Composio user of its own: a random id made for it, never the computer's. The
//! host keeps `{first id, user id, connected account}` in a vault slot named by the profile and its incarnation, so a
//! re-made account never reads its predecessor's, and nothing here is keyed by the person's current id.
//!
//! Guests sign in through a SEPARATE auth config with read-only scopes (Composio managed auth, `credentials.scopes`).
//! Kai's own picks never choose it ([`is_guest_config`]) and this never touches his.

use super::{Config, Connection, config, get, post, request, run_tool, text};
use crate::market::access::Held;
use crate::store::Store;
use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The name of the guest auth config at Composio. Kai's own configs are named `Kith <toolkit>`.
const CONFIG_NAME_PREFIX: &str = "Kith guests read only";
/// The pending sign-ins' keys in the host store: `guest.pending.<first id>@<connector>`. `@` is in no id, so one person's
/// prefix never matches another's.
pub const PENDING: &str = "guest.pending.";

/// What a guest may connect, and the scopes they get. Read-only or nothing: a toolkit with no entry here is refused,
/// never connected with its full scopes.
fn read_only_scopes(toolkit: &str) -> Option<&'static str> {
    match toolkit {
        "googledrive" => {
            Some("https://www.googleapis.com/auth/drive.readonly,https://www.googleapis.com/auth/userinfo.email")
        }
        _ => None,
    }
}

/// The toolkit of a connector id a guest may connect (`composio-googledrive` -> `googledrive`).
pub fn toolkit_of(connector: &str) -> Result<String> {
    let toolkit = connector
        .strip_prefix(super::PREFIX)
        .map(str::to_lowercase)
        .filter(|t| super::checked_slug(t).is_ok())
        .ok_or_else(|| anyhow!("`{connector}` isn't an app a guest can connect"))?;
    if read_only_scopes(&toolkit).is_none() {
        bail!("{} can't be connected read only yet, so it can't be connected from here", super::title_case(&toolkit));
    }
    Ok(toolkit)
}

/// Whether a Composio auth config is the guests' one: Kai's own sign-in never uses it.
pub fn is_guest_config(auth_config: &Value) -> bool {
    text(&auth_config["name"]).is_some_and(|n| n.starts_with(CONFIG_NAME_PREFIX))
}

/// The id of the guest auth config for `slug`, made on first use. Picked by its name and never by "the first managed one",
/// so Kai's own config is never the one a guest signs in through.
async fn auth_config(key: &str, slug: &str) -> Result<String> {
    let scopes = read_only_scopes(slug).ok_or_else(|| anyhow!("no read-only sign-in for {slug}"))?;
    let name = format!("{CONFIG_NAME_PREFIX} {slug}");
    let list = get(key, "/auth_configs", &[("toolkit_slug", slug), ("limit", "100")]).await?;
    let found = list["items"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|a| text(&a["name"]).as_deref() == Some(name.as_str()) && super::enabled(a))
        .and_then(|a| text(&a["id"]));
    if let Some(id) = found {
        return Ok(id);
    }
    let made = post(
        key,
        "/auth_configs",
        &json!({"toolkit": {"slug": slug}, "auth_config": {
            "type": "use_composio_managed_auth", "name": name, "credentials": {"scopes": scopes}}}),
    )
    .await
    // Never fall back to the full scope: a refusal here is the answer.
    .map_err(|e| {
        anyhow!(
            "Composio wouldn't make a read-only sign-in for {}, so nothing was connected ({e:#})",
            super::title_case(slug)
        )
    })?;
    text(&made["auth_config"]["id"])
        .or_else(|| text(&made["id"]))
        .ok_or_else(|| anyhow!("Composio didn't return the read-only sign-in"))
}

/// A sign-in the guest has begun and not finished: bound to their first id, which a re-added person never has again.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Pending {
    /// The person's first id when it began (the core's `start`).
    pub first: String,
    pub connector: String,
    pub profile: String,
    /// The incarnation the profile will be made with: minted here and kept, so a retried finish makes the same one.
    pub inc: String,
    pub user_id: String,
    pub account_id: String,
    pub started_at: i64,
}

pub fn pending_key(first: &str, connector: &str) -> String {
    format!("{PENDING}{first}@{connector}")
}

pub fn read_pending(store: &Store, first: &str, connector: &str) -> Result<Option<Pending>> {
    store.kv_read(&pending_key(first, connector))?.map(|raw| serde_json::from_str(&raw).map_err(Into::into)).transpose()
}

/// Every sign-in the person has begun.
pub fn pendings_of(store: &Store, first: &str) -> Vec<Pending> {
    store
        .kv_prefix(&format!("{PENDING}{first}@"))
        .into_iter()
        .filter_map(|k| store.kv_get(&k))
        .filter_map(|raw| serde_json::from_str(&raw).ok())
        .collect()
}

pub fn drop_pending(store: &Store, p: &Pending) -> Result<()> {
    store.kv_delete(&pending_key(&p.first, &p.connector))
}

/// What the host keeps beside a guest's profile: where their token is.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Slot {
    pub first: String,
    pub toolkit: String,
    pub user_id: String,
    pub account_id: String,
}

fn slot_name(profile: &str, inc: &str) -> String {
    format!("composio-guest:{profile}@{inc}")
}

pub fn read_slot(store: &Store, profile: &str, inc: &str) -> Result<Option<Slot>> {
    crate::market::vault::read(store, &slot_name(profile, inc))?
        .map(|raw| serde_json::from_str(&raw).map_err(Into::into))
        .transpose()
}

pub fn write_slot(store: &Store, profile: &str, inc: &str, slot: &Slot) -> Result<()> {
    crate::market::vault::write(store, &slot_name(profile, inc), &serde_json::to_string(slot)?)
}

pub fn remove_slot(store: &Store, profile: &str, inc: &str) -> Result<()> {
    crate::market::vault::remove(store, &slot_name(profile, inc))
}

pub fn mint_hex(n: usize) -> String {
    uuid::Uuid::new_v4().simple().to_string().chars().take(n).collect()
}

/// Begins a guest's sign-in: a Composio user of its own, the read-only config, a link. Replaces an earlier pending one of
/// the same person and app (its unfinished account is deleted, best effort). Returns the pending row and the link.
pub async fn start(store: &Store, first: &str, connector: &str) -> Result<(Pending, String)> {
    let toolkit = toolkit_of(connector)?;
    let c = config(store).map_err(|_| anyhow!("Composio isn't set up on this computer yet"))?;
    let config_id = auth_config(&c.key, &toolkit).await?;
    let user_id = format!("kith-guest-{}", uuid::Uuid::new_v4());
    let v = post(&c.key, "/connected_accounts/link", &json!({"auth_config_id": config_id, "user_id": user_id})).await?;
    let url = text(&v["redirect_url"]).ok_or_else(|| anyhow!("Composio didn't return a sign-in link"))?;
    let account_id =
        text(&v["connected_account_id"]).ok_or_else(|| anyhow!("Composio didn't return the connected account"))?;
    let pending = Pending {
        first: first.to_owned(),
        connector: connector.to_owned(),
        profile: format!("{connector}/g-{}", mint_hex(8)),
        inc: mint_hex(16),
        user_id,
        account_id,
        started_at: crate::store::now_ms(),
    };
    let old = read_pending(store, first, connector).ok().flatten();
    store.kv_set(&pending_key(first, connector), &serde_json::to_string(&pending)?)?;
    if let Some(old) = old
        && let Err(error) = delete_account(&c, &old.account_id).await
    {
        tracing::warn!(error = format!("{error:#}"), "couldn't delete an abandoned guest sign-in");
    }
    Ok((pending, url))
}

/// A connected account as Composio shows it: status (lowercased) and the email it names, when it does.
pub struct Seen {
    pub status: String,
    pub email: Option<String>,
}

/// One guest account's state, read live. `Ok(None)` when Composio no longer has it.
pub async fn seen(store: &Store, account_id: &str) -> Result<Option<Seen>> {
    let c = config(store)?;
    match get(&c.key, &format!("/connected_accounts/{}", super::checked_slug(account_id)?), &[]).await {
        Ok(v) => Ok(Some(Seen {
            status: text(&v["status"]).unwrap_or_default().to_lowercase(),
            email: ["data", "params"]
                .iter()
                .find_map(|k| text(&v[*k]["email"]))
                .or_else(|| text(&v["label"]))
                .or_else(|| text(&v["alias"])),
        })),
        Err(e) if gone(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

fn gone(e: &anyhow::Error) -> bool {
    format!("{e:#}").contains("(404")
}

/// Deletes a guest's account at Composio and revokes its token at the provider. One Composio already forgot is done.
async fn delete_account(c: &Config, account_id: &str) -> Result<()> {
    let id = super::checked_slug(account_id)?;
    let path = format!("/connected_accounts/{id}");
    match request(&c.key, reqwest::Method::DELETE, &path, &[("revoke_on_delete", "true")], None).await {
        Ok(_) => Ok(()),
        Err(e) if gone(&e) => Ok(()),
        Err(e) => Err(e),
    }
}

/// [`delete_account`] with the computer's key read from the store.
pub async fn delete_account_of(store: &Store, account_id: &str) -> Result<()> {
    delete_account(&config(store)?, account_id).await
}

/// A tool call for a guest: their own Composio user and connected account, from the slot beside the profile `held` names.
/// Never the computer's user or "the toolkit's one account": a guest with no slot is refused.
pub async fn call(store: &Store, toolkit: &str, held: &Held, name: &str, args: &Value) -> Result<Value> {
    let no_sign_in = || anyhow!("this guest's account has no sign-in on this computer; connect it again");
    let (Some(profile), Some(inc)) = (held.profile.as_deref(), held.inc.as_deref()) else {
        return Err(no_sign_in());
    };
    let slot = read_slot(store, profile, inc)?.ok_or_else(no_sign_in)?;
    if slot.toolkit != toolkit {
        bail!("the account {profile} is for another app");
    }
    let c = Config { user_id: slot.user_id.clone(), connections: Vec::new(), ..config(store)? };
    let account = Connection {
        id: slot.account_id,
        toolkit: toolkit.to_owned(),
        name: String::new(),
        logo: None,
        label: None,
        status: "active".to_owned(),
    };
    run_tool(&c, toolkit, &account, name, args).await
}
