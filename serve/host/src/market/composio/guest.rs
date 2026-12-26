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
    let id = if let Some(id) = found {
        id
    } else {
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
            .ok_or_else(|| anyhow!("Composio didn't return the read-only sign-in"))?
    };
    Ok(id)
}

/// The scopes a guest's account may hold: read-only Drive and who they are. Judged on the connected account at finish
/// (`requested_scopes`), because a v3 auth config carries no scopes field to read back.
const ALLOWED_SCOPES: [&str; 3] =
    ["https://www.googleapis.com/auth/drive.readonly", "https://www.googleapis.com/auth/userinfo.email", "openid"];

/// Whether a connected account asked only for [`ALLOWED_SCOPES`]. A missing or empty field is not read only.
pub fn scopes_within(account: &Value) -> bool {
    let list: Vec<String> = match &account["requested_scopes"] {
        Value::Array(a) => a.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
        Value::String(s) => s.split([',', ' ']).filter(|x| !x.is_empty()).map(str::to_owned).collect(),
        _ => return false,
    };
    !list.is_empty() && list.iter().all(|x| ALLOWED_SCOPES.contains(&x.as_str()))
}

/// Whether a Drive tool only reads. Anything that is not clearly a read is refused: the scope is the real fence, this is the
/// second one.
pub fn read_only_tool(slug: &str) -> bool {
    const READS: [&str; 7] = ["FIND", "LIST", "GET", "DOWNLOAD", "EXPORT", "SEARCH", "READ"];
    const WRITES: [&str; 22] = [
        "CREATE",
        "UPDATE",
        "DELETE",
        "EDIT",
        "COPY",
        "MOVE",
        "TRASH",
        "UNTRASH",
        "SHARE",
        "UPLOAD",
        "ADD",
        "REMOVE",
        "PATCH",
        "EMPTY",
        "WATCH",
        "STOP",
        "GENERATE",
        "MODIFY",
        "SET",
        "INSERT",
        "STAR",
        "RESUMABLE",
    ];
    let mut words = slug.split('_');
    words.next() == Some("GOOGLEDRIVE")
        && words.clone().next().is_some_and(|w| READS.contains(&w))
        && !words.any(|w| WRITES.contains(&w))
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
    /// The fingerprint of the Composio key this account was made under (never the key).
    #[serde(default)]
    pub key_fp: String,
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

/// Every open sign-in of every person (the sweep's: it does not wait for a guest to call in).
pub fn all_pendings(store: &Store) -> Vec<Pending> {
    store
        .kv_prefix(PENDING)
        .into_iter()
        .filter_map(|k| store.kv_get(&k))
        .filter_map(|raw| serde_json::from_str(&raw).ok())
        .collect()
}

/// [`all_pendings`], but a row that can't be read is an error: a caller that decides by what is open (the key prune) must
/// not count an unreadable one as nothing.
pub fn all_pendings_strict(store: &Store) -> Result<Vec<Pending>> {
    store
        .kv_prefix(PENDING)
        .into_iter()
        .map(|k| {
            let raw = store.kv_read(&k)?.ok_or_else(|| anyhow!("a sign-in row vanished"))?;
            serde_json::from_str(&raw).map_err(|e| anyhow!("a sign-in row can't be read ({e})"))
        })
        .collect()
}

/// Drops the row only while it still holds exactly `p` (one statement): a row a newer sign-in has replaced is not ours to
/// delete. True when it was dropped.
pub fn drop_pending(store: &Store, p: &Pending) -> Result<bool> {
    store.kv_delete_if(&pending_key(&p.first, &p.connector), &serde_json::to_string(p)?)
}

/// What the host keeps beside a guest's profile: where their token is.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Slot {
    pub first: String,
    pub toolkit: String,
    pub user_id: String,
    pub account_id: String,
    #[serde(default)]
    pub key_fp: String,
    /// When its sign-in began: the newer of a person's two accounts is told by this, never by its random name. 0 for one
    /// made before it was kept.
    #[serde(default)]
    pub at: i64,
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

/// A sign-in that ended without an account, per person and app: `guest.failed.<first id>@<connector>`. It holds no account
/// id and no email, only that the last one failed, so `myAccounts` can say so to every device. A new start, a disconnect,
/// a sign-in that worked and the person's end clear it.
pub const FAILED: &str = "guest.failed.";

fn failed_key(first: &str, connector: &str) -> String {
    format!("{FAILED}{first}@{connector}")
}

pub fn mark_failed(store: &Store, first: &str, connector: &str) -> Result<()> {
    store.kv_set(&failed_key(first, connector), "1")
}

pub fn clear_failed(store: &Store, first: &str, connector: &str) -> Result<()> {
    store.kv_delete(&failed_key(first, connector))
}

/// The apps whose last sign-in by this person failed.
pub fn failed_of(store: &Store, first: &str) -> Vec<String> {
    let prefix = format!("{FAILED}{first}@");
    store.kv_prefix(&prefix).iter().filter_map(|k| k.strip_prefix(&prefix).map(str::to_owned)).collect()
}

/// Ends `p` as failed, if the row is still this one (a newer sign-in may hold it now). The caller holds `AUTH_WRITES`, so
/// no start sits between the look and the writes. The mark goes first: a crash between leaves the row to be ended again.
pub fn end_failed(store: &Store, p: &Pending) -> Result<()> {
    if read_pending(store, &p.first, &p.connector)?.as_ref() == Some(p) {
        mark_failed(store, &p.first, &p.connector)?;
        drop_pending(store, p)?;
    }
    Ok(())
}

/// Accounts at Composio that must be deleted: `guest.owed.<account id>`. An account is never forgotten before it is
/// deleted: the row is written first (durably), the delete is tried, and only a delete that worked ends the row. The sweep
/// pays the rest, so a failed delete leaves a debt and never a token Kith has no record of (G4).
pub const OWED: &str = "guest.owed.";

pub fn owe_delete(store: &Store, account_id: &str, key_fp: &str) -> Result<()> {
    store.kv_set(&format!("{OWED}{account_id}"), &json!({"accountId": account_id, "keyFp": key_fp}).to_string())
}

/// The accounts a delete is owed for.
pub fn owed(store: &Store) -> Vec<String> {
    store.kv_prefix(OWED).into_iter().filter_map(|k| k.strip_prefix(OWED).map(str::to_owned)).collect()
}

fn owed_fp(store: &Store, account_id: &str) -> String {
    store
        .kv_get(&format!("{OWED}{account_id}"))
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|v| text(&v["keyFp"]))
        .unwrap_or_default()
}

/// The fingerprint of a Composio key: a hash, never the key.
pub fn key_fp(key: &str) -> String {
    use sha2::{Digest as _, Sha256};
    use std::fmt::Write as _;
    Sha256::digest(key.as_bytes()).iter().take(8).fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

/// The fingerprint of the key in use, None with no key.
pub fn current_fp(store: &Store) -> Option<String> {
    config(store).ok().map(|c| key_fp(&c.key))
}

/// The key in use, None with no key.
pub fn current_key(store: &Store) -> Option<String> {
    config(store).ok().map(|c| c.key)
}

/// Whether `new_key` is not the key in use (a computer with no key has nothing to change).
pub fn key_changes(store: &Store, new_key: &str) -> bool {
    current_fp(store).is_some_and(|fp| fp != key_fp(new_key.trim()))
}

const RETIRED: &str = "composio-retired-keys";

/// The kept keys. A read or parse that fails is an error, never "none": a stash would write back over keys it could not see.
fn retired(store: &Store) -> Result<std::collections::BTreeMap<String, String>> {
    match crate::market::vault::read(store, RETIRED)? {
        None => Ok(std::collections::BTreeMap::default()),
        Some(raw) if raw.is_empty() => Ok(std::collections::BTreeMap::default()),
        Some(raw) => serde_json::from_str(&raw).map_err(|e| anyhow!("the kept Composio keys can't be read ({e})")),
    }
}

fn save_retired(store: &Store, m: &std::collections::BTreeMap<String, String>) -> Result<()> {
    crate::market::vault::write(store, RETIRED, &if m.is_empty() { String::new() } else { serde_json::to_string(m)? })
}

/// One writer of the retired-key map at a time: a stash and a prune each read it, change it and write it back.
static RETIRED_STEP: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Keeps `key` beside its fingerprint, so what was made under it can still be deleted with it after the key is changed or
/// forgotten. Dropped again by [`prune_retired`] once no account, sign-in or debt names it.
pub fn stash_key(store: &Store, key: &str) -> Result<()> {
    let _step = RETIRED_STEP.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut m = retired(store)?;
    m.insert(key_fp(key), key.to_owned());
    save_retired(store, &m)
}

/// [`stash_key`] of the key in use (a computer with no key has nothing to keep).
pub fn stash_current_key(store: &Store) -> Result<()> {
    match config(store) {
        Ok(c) => stash_key(store, &c.key),
        Err(_) => Ok(()),
    }
}

/// The retired keys that nothing names any more are forgotten: a key stays while a debt, an open sign-in or any guest
/// account (live or closing) was made under it. The caller holds `AUTH_WRITES`, so a start that stashes its key and then
/// writes its row is never between the two.
pub fn prune_retired(store: &Store, slots: &[Slot], pendings: &[Pending]) -> Result<()> {
    let _step = RETIRED_STEP.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut m = retired(store)?;
    let before = m.len();
    // A debt row that can't be read may name any key: nothing is forgotten then.
    for id in owed(store) {
        let readable = store
            .kv_read(&format!("{OWED}{id}"))?
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .is_some_and(|v| v["keyFp"].is_string());
        if !readable {
            bail!("the debt row of {id} can't be read, so no kept key is dropped");
        }
    }
    m.retain(|fp, _| {
        owed(store).iter().any(|id| owed_fp(store, id) == *fp)
            || slots.iter().any(|s| s.key_fp == *fp)
            || pendings.iter().any(|p| p.key_fp == *fp)
    });
    if m.len() == before { Ok(()) } else { save_retired(store, &m) }
}

/// The key a debt made under `fp` is paid with: the one in use when it is that one, else its retired copy. A key that is
/// gone leaves the debt owed; it is never paid with another project's key, whose 404 would mean nothing.
fn key_for(store: &Store, fp: &str) -> Result<String> {
    if let Ok(c) = config(store)
        && (fp.is_empty() || key_fp(&c.key) == fp)
    {
        return Ok(c.key);
    }
    retired(store)?
        .remove(fp)
        .ok_or_else(|| anyhow!("the Composio key this account was made under is not here any more"))
}

/// Deletes an owed account with the key it was made under; the debt ends only when Composio has it gone.
pub async fn pay_owed(store: &Store, account_id: &str) -> Result<()> {
    delete_account_fp(store, account_id, &owed_fp(store, account_id), true).await?;
    store.kv_delete(&format!("{OWED}{account_id}"))
}

/// Pays every owed delete. The first failure is the error; the rest are still tried.
pub async fn settle_owed(store: &Store) -> Result<()> {
    let mut first = None;
    for id in owed(store) {
        if let Err(e) = pay_owed(store, &id).await {
            first.get_or_insert(e);
        }
    }
    first.map_or(Ok(()), Err)
}

/// How many sign-ins one person may start in an hour: each makes a Composio user and a link on the owner's account.
const STARTS_PER_HOUR: usize = 5;
const HOUR_MS: i64 = 60 * 60 * 1000;
/// What a person who has used their hour's starts reads.
pub const TOO_MANY: &str = "Too many sign-ins started in the last hour; try again later.";
/// Each person's recent starts: `guest.rate.<first id>@`.
pub const RATE: &str = "guest.rate.";

/// Counts a start against the person's hour, or refuses when they have used it.
fn take_start(store: &Store, first: &str) -> Result<()> {
    let key = format!("{RATE}{first}@");
    let now = crate::store::now_ms();
    let mut starts: Vec<i64> = store.kv_read(&key)?.and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default();
    starts.retain(|t| now - t < HOUR_MS);
    if starts.len() >= STARTS_PER_HOUR {
        bail!(TOO_MANY);
    }
    starts.push(now);
    store.kv_set(&key, &serde_json::to_string(&starts)?)
}

/// Begins a guest's sign-in: a Composio user of its own, the read-only config, a link. Replaces an earlier pending one of
/// the same person and app (its unfinished account is owed a delete, paid at once and by the sweep). At most five starts a
/// person an hour. Returns the pending row and the link.
pub async fn start(store: &Store, first: &str, connector: &str) -> Result<(Pending, String)> {
    let toolkit = toolkit_of(connector)?;
    let c = config(store).map_err(|_| anyhow!("Composio isn't set up on this computer yet"))?;
    {
        // The count and the swap below are steps under the lock removal and finish take, so two starts at once count both.
        let _w = crate::api::people::AUTH_WRITES.lock().await;
        take_start(store, first)?;
    }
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
        key_fp: key_fp(&c.key),
    };
    let old = {
        let _w = crate::api::people::AUTH_WRITES.lock().await;
        // A key changed since this start read it is still the one this account lives under: kept before the row says so.
        if current_fp(store).as_deref() != Some(pending.key_fp.as_str()) {
            stash_key(store, &c.key)?;
        }
        let old = swap_pending(store, &pending)?;
        clear_failed(store, first, connector)?;
        old
    };
    if let Some(old) = old
        && let Err(error) = pay_owed(store, &old.account_id).await
    {
        tracing::warn!(error = format!("{error:#}"), "couldn't delete an abandoned guest sign-in yet; it is owed");
    }
    Ok((pending, url))
}

/// Puts `pending` in the person's row and owes the account of the one it replaces, in one step (the caller holds
/// `AUTH_WRITES`): the old one is owed before its row is overwritten, the new one if its row cannot be kept.
fn swap_pending(store: &Store, pending: &Pending) -> Result<Option<Pending>> {
    let old = read_pending(store, &pending.first, &pending.connector)?;
    if let Some(old) = &old {
        owe_delete(store, &old.account_id, &old.key_fp)?;
    }
    if let Err(e) = store.kv_set(&pending_key(&pending.first, &pending.connector), &serde_json::to_string(pending)?) {
        let _ = owe_delete(store, &pending.account_id, &pending.key_fp);
        return Err(e);
    }
    Ok(old)
}

/// A connected account as Composio shows it: status (lowercased) and the email it names, when it does.
pub struct Seen {
    pub status: String,
    pub email: Option<String>,
    /// The account asked only for read-only scopes (see [`scopes_within`]).
    pub read_only: bool,
}

/// One guest account's state, read live. `Ok(None)` when Composio no longer has it.
pub async fn seen(store: &Store, account_id: &str, key_fp: &str) -> Result<Option<Seen>> {
    let key = key_for(store, key_fp)?;
    match get(&key, &format!("/connected_accounts/{}", super::checked_slug(account_id)?), &[]).await {
        Ok(v) => Ok(Some(Seen {
            status: text(&v["status"]).unwrap_or_default().to_lowercase(),
            email: ["data", "params"]
                .iter()
                .find_map(|k| text(&v[*k]["email"]))
                .or_else(|| text(&v["label"]))
                .or_else(|| text(&v["alias"])),
            read_only: scopes_within(&v),
        })),
        Err(e) if gone(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

fn gone(e: &anyhow::Error) -> bool {
    format!("{e:#}").contains("(404")
}

/// Deletes a guest's account at Composio with `key`, and with `revoke` its token at the provider. A 404 is "gone" only
/// because the caller names the key the account was made under.
async fn delete_account(key: &str, account_id: &str, revoke: bool) -> Result<()> {
    let id = super::checked_slug(account_id)?;
    let path = format!("/connected_accounts/{id}");
    match request(
        key,
        reqwest::Method::DELETE,
        &path,
        &[("revoke_on_delete", if revoke { "true" } else { "false" })],
        None,
    )
    .await
    {
        Ok(_) => Ok(()),
        Err(e) if gone(&e) => Ok(()),
        Err(e) => Err(e),
    }
}

/// [`delete_account`] with the key `key_fp` names.
pub async fn delete_account_fp(store: &Store, account_id: &str, key_fp: &str, revoke: bool) -> Result<()> {
    delete_account(&key_for(store, key_fp)?, account_id, revoke).await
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
    if name == "execute" {
        let slug = args["slug"].as_str().unwrap_or_default();
        if !read_only_tool(slug) {
            bail!("{slug} would change something in the Drive, and this account is read only");
        }
    }
    if !slot.key_fp.is_empty() && current_fp(store).as_deref() != Some(slot.key_fp.as_str()) {
        bail!("the account {profile} was signed in under another Composio key; connect it again");
    }
    // The sign-in was made for the person the check resolved, whatever id they go by now.
    let view = crate::api::authority::secrets_view().await?;
    if crate::market::access::canonical(&view, &slot.first) != held.person {
        bail!("the account {profile} was not made by this person");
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

#[cfg(test)]
pub(super) fn key_for_test(store: &Store, fp: &str) -> Result<String> {
    key_for(store, fp)
}
