//! Sign-in for remote MCP connectors (MCP authorization: OAuth 2.1 + PKCE,
//! protected resource metadata, dynamic client registration).
//!
//! The tokens live on this computer. The sign-in page redirects to one of two places:
//! - `http://127.0.0.1:<port>/oauth/callback`, served by this host, when the user signs
//!   in on this computer (desktop app, TUI);
//! - `<cloud>/v1/oauth/callback`, a stateless page that bounces to `kith://oauth?…`,
//!   which the phone's sign-in sheet catches and hands back with `connectorSignInFinish`.
//!
//! The authorization code alone is useless: the PKCE verifier never leaves this host.

use crate::LockExt;
use crate::market::{self, Connector};
use crate::store::Store;
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const TIMEOUT: Duration = Duration::from_secs(20);
/// How long a started sign-in waits for its callback.
const PENDING_FOR: Duration = Duration::from_secs(15 * 60);
/// Tokens this close to expiring are refreshed before use.
const EARLY: u64 = 60;

/// A connector's OAuth client and tokens. Present (maybe without tokens) when the server asks for sign-in.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OAuth {
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: Option<String>,
    /// The redirect URIs `client_id` was registered with.
    #[serde(default)]
    pub redirect_uris: Vec<String>,
    #[serde(default)]
    pub token_endpoint: String,
    #[serde(default)]
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    /// Unix seconds.
    #[serde(default)]
    pub expires_at: Option<u64>,
}

impl OAuth {
    pub fn signed_in(&self) -> bool {
        !self.access_token.is_empty()
    }
}

/// What one account holds of a sign-in. The connector row's own `access_token` and friends are the `<id>/host`
/// account's, as before option B; every other account keeps its tokens in a vault slot of its own ([`slot_name`]).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
struct Tokens {
    #[serde(default)]
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_at: Option<u64>,
}

impl Tokens {
    fn of(o: &OAuth) -> Self {
        Self { access_token: o.access_token.clone(), refresh_token: o.refresh_token.clone(), expires_at: o.expires_at }
    }

    fn signed_in(&self) -> bool {
        !self.access_token.is_empty()
    }

    /// These tokens with what a token response says (a refresh that sends no new refresh token keeps the old one).
    fn with(&self, v: &Value) -> Self {
        Self {
            access_token: text(&v["access_token"]).unwrap_or_default(),
            refresh_token: text(&v["refresh_token"]).or_else(|| self.refresh_token.clone()),
            expires_at: v["expires_in"].as_u64().map(|s| now() + s),
        }
    }
}

/// The vault slot of an account's tokens: `oauth:<id>/<account>@<inc>`, naming the one incarnation of the account they
/// were made for (R-incRefs), so a deleted and re-made account never reads its predecessor's tokens. An account with no
/// incarnation (`host`, or one made before incarnations) has none: `oauth:<id>/<account>`.
pub fn slot_name(id: &str, account: &str, inc: Option<&str>) -> String {
    inc.map_or_else(|| format!("oauth:{id}/{account}"), |i| format!("oauth:{id}/{account}@{i}"))
}

/// Where an account's tokens are: the connector row (the host account, until it signs in again into a slot), or a slot.
enum Place {
    Row,
    Slot { slot: String, account: String },
}

/// An account name a sign-in may name: one word of `a-z 0-9 . _ -` (the same a kith-auth account takes).
pub fn account_name(a: &str) -> Result<&str> {
    let ok = !a.is_empty()
        && a.len() <= 40
        && a.starts_with(|c: char| c.is_ascii_alphanumeric())
        && a.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'));
    if ok { Ok(a) } else { bail!("An account is named with a-z, 0-9, dots, dashes and underscores") }
}

/// Where the sign-in page sends the user back to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Callback {
    /// This host's loopback page (the browser runs on this computer).
    Host,
    /// The cloud's bounce page, caught by the phone app.
    App,
}

struct Pending {
    connector: String,
    verifier: String,
    redirect_uri: String,
    resource: String,
    started: Instant,
    /// The account this sign-in is for, and its incarnation when it started; None is the connector's own (host) account.
    account: Option<(String, Option<String>)>,
}

static PENDING: Mutex<Option<HashMap<String, Pending>>> = Mutex::new(None);
/// One refresh at a time: servers that rotate refresh tokens revoke the old one on use.
static REFRESH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn loopback_uri(port: u16) -> String {
    format!("http://127.0.0.1:{port}/oauth/callback")
}

fn app_uri(store: &Store) -> Option<String> {
    crate::remote::cloud::url(store).map(|base| format!("{base}/v1/oauth/callback/kith"))
}

async fn get_json(url: &str) -> Result<Value> {
    let res = crate::http().get(url).header("accept", "application/json").timeout(TIMEOUT).send().await?;
    if !res.status().is_success() {
        bail!("{url} answered {}", res.status());
    }
    Ok(res.json().await?)
}

/// `true` when the server wants sign-in: an unauthenticated `initialize` gets 401, or the server
/// lets `initialize` through, refuses only tool calls, and says so in its resource metadata.
pub async fn required(url: &str, headers: &std::collections::BTreeMap<String, String>) -> bool {
    let mut req = crate::http()
        .post(url)
        .header("accept", "application/json, text/event-stream")
        .json(&json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
            "protocolVersion": crate::mcp::PROTOCOL_VERSION, "capabilities": {},
            "clientInfo": {"name": "kith", "version": env!("CARGO_PKG_VERSION")},
        }}))
        .timeout(TIMEOUT);
    for (k, v) in headers {
        req = req.header(k, v);
    }
    let Ok(res) = req.send().await else { return false };
    if res.status() == reqwest::StatusCode::UNAUTHORIZED {
        return true;
    }
    if res.status().is_success() {
        // Headers the user gave (an API key) are their way in; don't ask for sign-in on top.
        return headers.is_empty()
            && resource_metadata(url).await["authorization_servers"].as_array().is_some_and(|a| !a.is_empty());
    }
    if !matches!(res.status().as_u16(), 400 | 404 | 405) {
        return false;
    }
    // Not streamable HTTP: ask the older SSE endpoint instead (the stream is dropped unread).
    let mut req = crate::http().get(url).header("accept", "text/event-stream").timeout(TIMEOUT);
    for (k, v) in headers {
        req = req.header(k, v);
    }
    req.send().await.is_ok_and(|r| r.status() == reqwest::StatusCode::UNAUTHORIZED)
}

/// `resource_metadata="…"` from a `WWW-Authenticate: Bearer …` header.
fn resource_metadata_hint(header: &str) -> Option<String> {
    let (_, rest) = header.split_once("resource_metadata=")?;
    let rest = rest.trim_start_matches('"');
    let end = rest.find(['"', ',', ' ']).unwrap_or(rest.len());
    Some(rest[..end].to_owned()).filter(|s| s.starts_with("https://") || s.starts_with("http://"))
}

/// `https://a.b/x/y` → (`https://a.b`, `/x/y`), without a trailing `/`.
fn split(url: &str) -> Result<(String, String)> {
    let u = reqwest::Url::parse(url)?;
    let path = u.path().trim_end_matches('/').to_owned();
    Ok((u.origin().ascii_serialization(), path))
}

/// The protected resource metadata (RFC 9728): which authorization server, which scopes.
async fn resource_metadata(url: &str) -> Value {
    let hint = crate::http()
        .post(url)
        .header("accept", "application/json, text/event-stream")
        .json(&json!({"jsonrpc": "2.0", "id": 0, "method": "ping"}))
        .timeout(TIMEOUT)
        .send()
        .await
        .ok()
        .and_then(|r| r.headers().get("www-authenticate")?.to_str().ok().and_then(resource_metadata_hint));
    let mut tries: Vec<String> = hint.into_iter().collect();
    if let Ok((origin, path)) = split(url) {
        tries.push(format!("{origin}/.well-known/oauth-protected-resource{path}"));
        tries.push(format!("{origin}/.well-known/oauth-protected-resource"));
    }
    for t in tries {
        if let Ok(v) = get_json(&t).await {
            return v;
        }
    }
    Value::Null
}

/// The authorization server metadata (RFC 8414, then `OpenID` discovery).
async fn server_metadata(issuer: &str) -> Result<Value> {
    let (origin, path) = split(issuer)?;
    for t in [
        format!("{origin}/.well-known/oauth-authorization-server{path}"),
        format!("{origin}/.well-known/openid-configuration{path}"),
        format!("{issuer}/.well-known/openid-configuration"),
    ] {
        if let Ok(v) = get_json(&t).await
            && v["authorization_endpoint"].is_string()
        {
            return Ok(v);
        }
    }
    bail!("{origin} doesn't describe how to sign in")
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

fn update(store: &Store, id: &str, f: impl FnOnce(&mut Connector)) -> Result<Connector> {
    market::update_connectors(store, |all| {
        let c = all.iter_mut().find(|c| c.id == id).ok_or_else(|| anyhow!("unknown connector"))?;
        f(c);
        Ok(c.clone())
    })
}

/// Starts signing in to connector `id`: the page to open. `account`: an account of the connector other than its own
/// (`host`); it must exist in kith-auth, and the tokens go to its slot.
pub async fn start(store: &Store, port: u16, id: &str, callback: Callback, account: Option<&str>) -> Result<Value> {
    let account = match account.filter(|a| !matches!(*a, "" | "host" | "default")) {
        Some(a) => {
            let held = market::access::account(id, account_name(a)?).await?;
            Some((a.to_owned(), held.inc))
        }
        None => None,
    };
    let c = market::connectors(store)?.into_iter().find(|c| c.id == id).ok_or_else(|| anyhow!("unknown connector"))?;
    let url = c.url.clone().ok_or_else(|| anyhow!("{} runs on this computer; it has nothing to sign in to", c.name))?;
    let app = app_uri(store);
    let redirect_uri = match callback {
        Callback::Host => loopback_uri(port),
        Callback::App => app
            .clone()
            .ok_or_else(|| anyhow!("The Kith cloud is off on this computer, so sign in from the computer itself."))?,
    };

    let resource = resource_metadata(&url).await;
    let issuer = resource["authorization_servers"][0]
        .as_str()
        .map_or_else(|| split(&url).map(|(origin, _)| origin), |s| Ok(s.trim_end_matches('/').to_owned()))?;
    let meta = server_metadata(&issuer).await.with_context(|| format!("signing in to {}", c.name))?;
    let authorize = text(&meta["authorization_endpoint"]).ok_or_else(|| anyhow!("no authorization endpoint"))?;
    let token_endpoint = text(&meta["token_endpoint"]).ok_or_else(|| anyhow!("no token endpoint"))?;

    // Register once with every redirect URI we might use; again if they changed.
    let wanted: Vec<String> = std::iter::once(loopback_uri(port)).chain(app).collect();
    let mut oauth = c.oauth.clone().unwrap_or_default();
    if oauth.client_id.is_empty() || !wanted.iter().all(|u| oauth.redirect_uris.contains(u)) {
        let register = text(&meta["registration_endpoint"]).ok_or_else(|| {
            anyhow!(
                "{} doesn't let new apps sign in on their own. Add it as a custom connector with a token header.",
                c.name
            )
        })?;
        let res = crate::http()
            .post(&register)
            .json(&json!({
                "client_name": "Kith",
                "redirect_uris": wanted,
                "grant_types": ["authorization_code", "refresh_token"],
                "response_types": ["code"],
                "token_endpoint_auth_method": "none",
            }))
            .timeout(TIMEOUT)
            .send()
            .await
            .with_context(|| format!("registering with {}", c.name))?;
        let status = res.status();
        let v: Value = res.json().await.unwrap_or(Value::Null);
        oauth.client_id =
            text(&v["client_id"]).ok_or_else(|| anyhow!("{} refused the registration ({status})", c.name))?;
        oauth.client_secret = text(&v["client_secret"]);
        oauth.redirect_uris = wanted;
    }
    oauth.token_endpoint = token_endpoint;
    let client_id = oauth.client_id.clone();
    update(store, id, |c| c.oauth = Some(oauth))?;

    let verifier = crate::remote::crypto::b64(&crate::remote::crypto::random::<32>());
    let challenge = crate::remote::crypto::b64(&crate::remote::crypto::sha256(&[verifier.as_bytes()]));
    let state = crate::remote::crypto::b64(&crate::remote::crypto::random::<16>());
    let mut link = reqwest::Url::parse(&authorize)?;
    {
        let mut q = link.query_pairs_mut();
        q.append_pair("response_type", "code")
            .append_pair("client_id", &client_id)
            .append_pair("redirect_uri", &redirect_uri)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", &state)
            .append_pair("resource", &url);
        let scopes: Vec<&str> =
            resource["scopes_supported"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        if !scopes.is_empty() {
            q.append_pair("scope", &scopes.join(" "));
        }
    }
    let mut pending = PENDING.locked();
    let map = pending.get_or_insert_with(HashMap::new);
    map.retain(|_, p| p.started.elapsed() < PENDING_FOR);
    map.insert(
        state,
        Pending { connector: id.to_owned(), verifier, redirect_uri, resource: url, started: Instant::now(), account },
    );
    let callback = match callback {
        Callback::Host => "host",
        Callback::App => "app",
    };
    Ok(json!({"url": link.as_str(), "callback": callback}))
}

/// Trades the code from the sign-in page for tokens.
pub async fn finish(store: &Store, state: &str, code: Option<&str>, error: Option<&str>) -> Result<Connector> {
    let p = PENDING
        .locked()
        .as_mut()
        .and_then(|m| m.remove(state))
        .filter(|p| p.started.elapsed() < PENDING_FOR)
        .ok_or_else(|| anyhow!("This sign-in expired. Start it again."))?;
    if let Some(error) = error {
        bail!("Sign-in didn't finish: {error}");
    }
    let code = code.ok_or_else(|| anyhow!("Sign-in didn't return a code"))?;
    let c = market::connectors(store)?
        .into_iter()
        .find(|c| c.id == p.connector)
        .ok_or_else(|| anyhow!("unknown connector"))?;
    let oauth = c.oauth.clone().ok_or_else(|| anyhow!("unknown connector"))?;
    let v = token_request(
        &oauth,
        &[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &p.redirect_uri),
            ("code_verifier", &p.verifier),
            ("resource", &p.resource),
        ],
    )
    .await?;
    let Some((account, inc)) = &p.account else {
        return update(store, &p.connector, |c| store_tokens(c, &v));
    };
    // The account may have been deleted, or deleted and made again, while the page was open: its tokens would sit in a slot
    // nothing reads, or in the place of a newer account's. Look again and write only to the account that started this.
    let now = market::access::account(&p.connector, account).await?;
    if now.inc != *inc {
        bail!("The account {account} was replaced while you signed in. Start again.");
    }
    let place = Place::Slot { slot: slot_name(&c.id, account, inc.as_deref()), account: account.clone() };
    save(store, &c.id, &place, &v)?;
    Ok(c)
}

/// [`finish`], then every open connect card waiting on that connector settles (`cards::connect`). The desktop's loopback page
/// finishes with no client to ask the host to check, so this is what closes the card there; a phone's own finish call also
/// goes through it, and a repeat is safe.
pub async fn finish_for_cards(
    hub: &std::sync::Arc<crate::hub::Hub>,
    state: &str,
    code: Option<&str>,
    error: Option<&str>,
) -> Result<Connector> {
    let c = finish(&hub.store, state, code, error).await?;
    let (hub, id) = (hub.clone(), c.id.clone());
    tokio::spawn(async move { crate::cards::connect::after_signin(&hub, &id).await });
    Ok(c)
}

async fn token_request(oauth: &OAuth, form: &[(&str, &str)]) -> Result<Value> {
    let mut form: Vec<(&str, &str)> = form.to_vec();
    form.push(("client_id", &oauth.client_id));
    if let Some(secret) = &oauth.client_secret {
        form.push(("client_secret", secret));
    }
    let body = form.iter().map(|(k, v)| format!("{}={}", encode(k), encode(v))).collect::<Vec<_>>().join("&");
    let res = crate::http()
        .post(&oauth.token_endpoint)
        .header("content-type", "application/x-www-form-urlencoded")
        .header("accept", "application/json")
        .body(body)
        .timeout(TIMEOUT)
        .send()
        .await
        .context("can't reach the sign-in server")?;
    let status = res.status();
    let v: Value = res.json().await.unwrap_or(Value::Null);
    if !status.is_success() || !v["access_token"].is_string() {
        bail!("The sign-in server refused the request ({status}). Reopen sign-in and try again.");
    }
    Ok(v)
}

fn encode(s: &str) -> String {
    reqwest::Url::parse_with_params("x:", [("", s)])
        .ok()
        .and_then(|u| u.query().map(|q| q.trim_start_matches('=').to_owned()))
        .unwrap_or_default()
}

fn store_tokens(c: &mut Connector, v: &Value) {
    let o = c.oauth.get_or_insert_with(OAuth::default);
    o.access_token = text(&v["access_token"]).unwrap_or_default();
    if let Some(r) = text(&v["refresh_token"]) {
        o.refresh_token = Some(r);
    }
    o.expires_at = v["expires_in"].as_u64().map(|s| now() + s);
}

/// Forgets a connector's tokens (keeps its registration).
fn sign_out(store: &Store, id: &str) -> Result<Connector> {
    update(store, id, |c| {
        if let Some(o) = &mut c.oauth {
            o.access_token.clear();
            o.refresh_token = None;
            o.expires_at = None;
        }
    })
}

/// The owner's "Sign out" of connector `id` (`connectorSignOut`): forgets the host account's tokens and keeps the
/// registration, so signing in works again. Other accounts' slots (a guest's or a person's own sign-in) are left alone.
/// Signing out twice is fine.
pub fn sign_out_host(store: &Store, id: &str) -> Result<Connector> {
    let c = market::connectors(store)?
        .into_iter()
        .find(|c| c.id == id)
        .ok_or_else(|| anyhow!("That connector is gone."))?;
    if c.oauth.is_none() {
        bail!("{} doesn't use a sign-in, so there is nothing to sign out of.", c.name);
    }
    // The host account's tokens are the row's, and a slot of its own once it has one (`place_of`): forget both.
    let slot = slot_name(id, "host", None);
    if market::vault::exists(store, &slot)? {
        clear(store, id, &Place::Slot { slot, account: "host".into() })?;
    }
    sign_out(store, id)
}

/// What the `remote` MCP proxy sends to connector `id`: its URL and headers, with a fresh token.
/// `stale`: the server just said 401, so refresh even if the token looks valid. `held`: the account the caller's grant
/// names (the caller has been checked, see `market::access`); the owner's terminal has none and gets the host account.
#[cfg(test)]
pub async fn target(store: &Store, id: &str, stale: bool, held: &market::access::Held) -> Result<Value> {
    target_with_vault(store, id, stale, held, false).await
}

/// [`target`], and for a migrated key connector the vault's headers when `vault` (see below).
pub async fn target_with_vault(
    store: &Store,
    id: &str,
    stale: bool,
    held: &market::access::Held,
    vault: bool,
) -> Result<Value> {
    let c = market::connectors(store)?.into_iter().find(|c| c.id == id).ok_or_else(|| anyhow!("unknown connector"))?;
    let url = c.url.clone().ok_or_else(|| anyhow!("{} isn't a remote connector", c.name))?;
    let mut headers = std::collections::BTreeMap::new();
    // A migrated key connector's headers are the account's: the proxy reads them from its own environment (kith-auth exec
    // filled it), so the host gives only the URL. A sign-in one keeps its headers.
    // `vault`: the proxy found a variable missing and the caller has been checked as the account the keys were copied to
    // (`launch::fallback_ok`, by the caller).
    let launch = market::launch::Launch::of(&c).filter(|_| !vault);
    for (k, v) in c.headers.iter().filter(|_| launch.is_none()) {
        headers.insert(k.clone(), market::passwords::resolve(store, v).await?);
    }
    if let Some(o) = &c.oauth {
        let place = place_of(store, id, held)?;
        let access = fresh(store, &c, o, &place, stale).await?;
        headers.insert("Authorization".into(), format!("Bearer {access}"));
    }
    let mut target = json!({"url": url, "headers": headers});
    // Which header reads which variable, for a proxy started without `--header-env` (names only, never a value).
    if let Some(launch) = launch {
        target["headerEnv"] = json!(launch.headers);
        // The headers added after the keys moved (O5K): the proxy reads them from its environment when they are there and
        // never asks the vault for them.
        if !launch.optional_headers.is_empty() {
            target["headerEnvOptional"] = json!(launch.optional_headers);
        }
    }
    Ok(target)
}

/// Where this account's tokens are. A non-host account has its slot. The host account has its slot once it has signed in
/// into one; until then the connector row's tokens are its (the single slot of before, so nothing goes dark).
fn place_of(store: &Store, id: &str, held: &market::access::Held) -> Result<Place> {
    let Some(account) = held.account() else { return Ok(Place::Row) };
    let slot = slot_name(id, account, held.inc.as_deref());
    if held.is_host() && !market::vault::exists(store, &slot)? {
        return Ok(Place::Row);
    }
    Ok(Place::Slot { slot, account: account.to_owned() })
}

fn load(store: &Store, id: &str, place: &Place) -> Result<Tokens> {
    match place {
        Place::Row => {
            let c = market::connectors(store)?.into_iter().find(|c| c.id == id);
            Ok(c.and_then(|c| c.oauth).map(|o| Tokens::of(&o)).unwrap_or_default())
        }
        Place::Slot { slot, .. } => match market::vault::read(store, slot)? {
            Some(raw) => serde_json::from_str(&raw).context("a stored sign-in can't be read"),
            None => Ok(Tokens::default()),
        },
    }
}

/// Stores a token response in `place`.
fn save(store: &Store, id: &str, place: &Place, v: &Value) -> Result<Tokens> {
    match place {
        Place::Row => Ok(Tokens::of(&update(store, id, |c| store_tokens(c, v))?.oauth.unwrap_or_default())),
        Place::Slot { slot, .. } => {
            let _guard = store.connector_lock.locked();
            let tokens = load(store, id, place)?.with(v);
            market::vault::write(store, slot, &serde_json::to_string(&tokens)?)?;
            Ok(tokens)
        }
    }
}

/// Forgets the tokens of `place` (a slot keeps an empty record, so the host account does not fall back to old tokens).
fn clear(store: &Store, id: &str, place: &Place) -> Result<()> {
    match place {
        Place::Row => sign_out(store, id).map(drop),
        Place::Slot { slot, .. } => {
            let _guard = store.connector_lock.locked();
            market::vault::write(store, slot, &serde_json::to_string(&Tokens::default())?)
        }
    }
}

/// The access token of `place`, refreshed when it is about to expire (or `stale`).
async fn fresh(store: &Store, c: &Connector, o: &OAuth, place: &Place, stale: bool) -> Result<String> {
    let signed_out = || match place {
        Place::Slot { account, .. } if !matches!(account.as_str(), "host" | "default") => {
            anyhow!("Sign in to {} for the account {account} in Extensions first.", c.name)
        }
        _ => anyhow!("Sign in to {} in Extensions first.", c.name),
    };
    let tokens = load(store, &c.id, place)?;
    if !tokens.signed_in() {
        return Err(signed_out());
    }
    let expiring = tokens.expires_at.is_some_and(|t| t <= now() + EARLY);
    if !stale && !expiring {
        return Ok(tokens.access_token);
    }
    let _one = REFRESH.lock().await;
    // Someone else may have refreshed while we waited.
    let current = load(store, &c.id, place)?;
    if current.access_token != tokens.access_token && current.signed_in() {
        return Ok(current.access_token);
    }
    let Some(refresh) = tokens.refresh_token.clone() else {
        clear(store, &c.id, place)?;
        return Err(signed_out());
    };
    match token_request(o, &[("grant_type", "refresh_token"), ("refresh_token", &refresh)]).await {
        Ok(v) => Ok(save(store, &c.id, place, &v)?.access_token),
        Err(error) => {
            tracing::warn!(connector = %c.id, error = format!("{error:#}"), "token refresh failed");
            clear(store, &c.id, place)?;
            Err(signed_out())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_resource_metadata_hint() {
        let h = r#"Bearer error="invalid_token", resource_metadata="https://mcp.example.com/.well-known/oauth-protected-resource""#;
        assert_eq!(
            resource_metadata_hint(h).as_deref(),
            Some("https://mcp.example.com/.well-known/oauth-protected-resource")
        );
        assert_eq!(resource_metadata_hint("Bearer realm=\"x\""), None);
        assert_eq!(resource_metadata_hint("Bearer resource_metadata=\"javascript:x\""), None);
    }

    #[test]
    fn splits_origin_and_path() {
        assert_eq!(split("https://mcp.linear.app/mcp/").unwrap(), ("https://mcp.linear.app".into(), "/mcp".into()));
        assert_eq!(split("https://a.b").unwrap(), ("https://a.b".into(), String::new()));
    }

    /// Serves `initialize` with `status`, and protected resource metadata when `metadata`.
    async fn server(status: u16, metadata: bool) -> String {
        use axum::{Json, Router, http::StatusCode, routing};
        let code = StatusCode::from_u16(status).unwrap();
        let mut router = Router::new().route("/mcp", routing::post(move || async move { (code, Json(json!({}))) }));
        if metadata {
            router = router.route(
                "/.well-known/oauth-protected-resource",
                routing::get(|| async { Json(json!({"authorization_servers": ["https://auth.example"]})) }),
            );
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        url
    }

    #[tokio::test]
    async fn sign_in_is_required_when_the_server_asks_for_it() {
        let none = std::collections::BTreeMap::new();
        assert!(required(&server(401, false).await, &none).await);
        assert!(!required(&server(200, false).await, &none).await);
        // Lets `initialize` through, refuses tool calls, and publishes its metadata.
        let lazy = server(200, true).await;
        assert!(required(&lazy, &none).await);
        let key = std::collections::BTreeMap::from([("x-api-key".to_owned(), "k".to_owned())]);
        assert!(!required(&lazy, &key).await);
    }

    fn signed_in_store() -> Store {
        let (store, _) = market::catalog::tests::store();
        let linear = Connector {
            id: "linear".into(),
            name: "Linear".into(),
            description: String::new(),
            registry_name: None,
            command: None,
            args: vec![],
            env: std::collections::BTreeMap::default(),
            url: Some("https://mcp.example/mcp".into()),
            headers: std::collections::BTreeMap::default(),
            oauth: Some(OAuth {
                client_id: "c".into(),
                token_endpoint: "https://auth.example/token".into(),
                access_token: "OLDTOKEN".into(),
                expires_at: Some(now() + 3600),
                ..OAuth::default()
            }),
            secret_args: None,
            migrated: false,
            migrated_inc: None,
            optional_keys: std::collections::BTreeSet::new(),
            track: market::Track::default(),
        };
        market::save_connectors(&store, &[linear]).unwrap();
        store
    }

    fn bearer(v: &Value) -> String {
        v["headers"]["Authorization"].as_str().unwrap().to_owned()
    }

    fn held(profile: &str, inc: Option<&str>) -> market::access::Held {
        market::access::Held { profile: Some(profile.to_owned()), inc: inc.map(str::to_owned), ..Default::default() }
    }

    #[tokio::test]
    async fn an_old_single_slot_token_still_serves_the_host_account_and_the_owners_terminal() {
        let store = signed_in_store();
        let host = target(&store, "linear", false, &held("linear/host", None)).await.unwrap();
        assert_eq!(bearer(&host), "Bearer OLDTOKEN");
        let default = target(&store, "linear", false, &held("linear/default", None)).await.unwrap();
        assert_eq!(bearer(&default), "Bearer OLDTOKEN");
        let terminal = target(&store, "linear", false, &market::access::Held::default()).await.unwrap();
        assert_eq!(bearer(&terminal), "Bearer OLDTOKEN");
    }

    #[tokio::test]
    async fn another_account_reads_only_its_own_slot_of_its_own_incarnation() {
        let store = signed_in_store();
        let own = Tokens { access_token: "WORKTOKEN".into(), expires_at: Some(now() + 3600), ..Tokens::default() };
        let name = slot_name("linear", "work", Some("ab12"));
        assert_eq!(name, "oauth:linear/work@ab12");
        market::vault::write(&store, &name, &serde_json::to_string(&own).unwrap()).unwrap();
        let work = target(&store, "linear", false, &held("linear/work", Some("ab12"))).await.unwrap();
        assert_eq!(bearer(&work), "Bearer WORKTOKEN");
        // The account was deleted and made again: a new incarnation never reads the old one's tokens, and never falls
        // back to the host account's.
        let said = target(&store, "linear", false, &held("linear/work", Some("cd34"))).await.unwrap_err();
        assert_eq!(said.to_string(), "Sign in to Linear for the account work in Extensions first.");
        let said = target(&store, "linear", false, &held("linear/home", None)).await.unwrap_err();
        assert!(said.to_string().contains("for the account home"), "{said}");
    }

    #[tokio::test]
    async fn a_host_account_signed_in_into_a_slot_does_not_fall_back_to_the_old_tokens() {
        let store = signed_in_store();
        let signed_out = serde_json::to_string(&Tokens::default()).unwrap();
        market::vault::write(&store, &slot_name("linear", "host", None), &signed_out).unwrap();
        let said = target(&store, "linear", false, &held("linear/host", None)).await.unwrap_err();
        assert_eq!(said.to_string(), "Sign in to Linear in Extensions first.");
    }

    #[tokio::test]
    async fn the_owner_signs_out_of_the_host_account_only_and_the_registration_stays() {
        let store = signed_in_store();
        let own = Tokens { access_token: "WORKTOKEN".into(), expires_at: Some(now() + 3600), ..Tokens::default() };
        let work = slot_name("linear", "work", Some("ab12"));
        market::vault::write(&store, &work, &serde_json::to_string(&own).unwrap()).unwrap();
        let c = sign_out_host(&store, "linear").unwrap();
        assert_eq!(c.public()["auth"], "signedOut");
        let kept = c.oauth.unwrap();
        assert_eq!((kept.client_id.as_str(), kept.token_endpoint.as_str()), ("c", "https://auth.example/token"));
        let said = target(&store, "linear", false, &held("linear/host", None)).await.unwrap_err();
        assert_eq!(said.to_string(), "Sign in to Linear in Extensions first.");
        // Twice is fine, and another account's sign-in is not touched.
        assert_eq!(sign_out_host(&store, "linear").unwrap().public()["auth"], "signedOut");
        let work_target = target(&store, "linear", false, &held("linear/work", Some("ab12"))).await.unwrap();
        assert_eq!(bearer(&work_target), "Bearer WORKTOKEN");
    }

    #[tokio::test]
    async fn signing_out_clears_a_host_slot_too() {
        let store = signed_in_store();
        let slot = slot_name("linear", "host", None);
        let tokens = Tokens { access_token: "SLOT".into(), expires_at: Some(now() + 3600), ..Tokens::default() };
        market::vault::write(&store, &slot, &serde_json::to_string(&tokens).unwrap()).unwrap();
        sign_out_host(&store, "linear").unwrap();
        let said = target(&store, "linear", false, &held("linear/host", None)).await.unwrap_err();
        assert_eq!(said.to_string(), "Sign in to Linear in Extensions first.");
    }

    #[test]
    fn sign_out_refuses_a_connector_with_no_sign_in_and_one_that_is_gone() {
        let store = signed_in_store();
        let mut all = market::connectors(&store).unwrap();
        let mut keyed = all[0].clone();
        keyed.id = "keyed".into();
        keyed.oauth = None;
        all.push(keyed);
        market::save_connectors(&store, &all).unwrap();
        let said = sign_out_host(&store, "keyed").unwrap_err();
        assert_eq!(said.to_string(), "Linear doesn't use a sign-in, so there is nothing to sign out of.");
        assert_eq!(sign_out_host(&store, "nope").unwrap_err().to_string(), "That connector is gone.");
    }

    #[test]
    fn account_names_are_one_plain_word() {
        assert!(account_name("work-2").is_ok());
        for bad in ["", "Work", "a b", "a/b", "-x", "a@b"] {
            assert!(account_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn form_values_are_encoded() {
        assert_eq!(encode("a b&c=d/+"), "a+b%26c%3Dd%2F%2B");
    }

    #[test]
    fn unknown_state_is_refused() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let err = rt.block_on(finish(&store, "nope", Some("code"), None)).unwrap_err();
        assert!(err.to_string().contains("expired"));
    }
}
