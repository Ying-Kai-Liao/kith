//! Connect cards: a run that needs an app it doesn't have asks the owner to connect it (`requestConnection`, the
//! `request_connection` permit tool), and the owner connects it with one tap, in the owner's chat with the agent. A card
//! of the one ledger (`store/cards.rs`), like a secret card, a Permission entry with `data.card = "connect"`:
//!
//! ```text
//! data.connect = {service, title, logo?, kind: "composio" | "native", plan: "grant" | "signin", agent, why, account?, state}
//! ```
//!
//! The plan comes from state, never from the agent: `grant` when the owner is already connected and the agent doesn't
//! hold the app (one tap, `respondPermission` `connect`, which an app that doesn't know the card answers too), `signin` when
//! it is not connected or signed out (`connectStart` -> a link, or the fields a key app needs; `connectCheck` settles). What
//! the card gives out is the owner's own account of the app, shown as `account`; the agent holds the connector from then on.
//! A guest's own account of an app is never read or given here: settle reads only the owner's Composio user.
//!
//! Who may ask is the run socket's (`runauth.rs`): the owner's run outside a room. Who may answer is the owner alone (no
//! `answerable_by`, and the three methods below are on no member or bot list).
//!
//! Closing is one function ([`settle`], settle.rs) however it is triggered, and its order is model-checked
//! (verification/connect-settle). "Not now" closes the card, the run is told no the way it is for a secret card (no wake).

mod ports;
mod settle;
#[cfg(test)]
#[cfg(unix)]
mod tests;

use super::secret::{Origin, Slot, agent_ok};
use super::{Card, chat_for, close_entry, settings, starter};
use crate::api::UserError;
use crate::hub::Hub;
use crate::market::{catalog, composio, oauth, removal};
use crate::store::{CardState, ConnectRow, EntryKind, Lane, NewCard, Opened, now_ms};
use serde_json::{Value, json};
use std::sync::Arc;

pub use ports::{Live, Ports, Via};
pub use settle::{Settled, settle};

/// The tool name a connect card carries.
pub const TOOL: &str = "request_connection";

const CLOSED: &str = "That request is closed";
/// What a tap meets while a settle holds the card's slot: the card is still open, so the owner may try again.
const BUSY: &str = "That request is being answered; try again in a moment.";
/// What an app that doesn't draw the sign-in says for a `signin` card.
pub const OLD_APP_DETAIL: &str = "Update Kith to connect here.";
const MAX_WHY: usize = 200;
/// A settle has this long before the card's own deadline matters again.
pub(crate) const CLAIM_MS: i64 = 5 * 60 * 1000;
/// A saved card keeps its owed resume alive at least this long.
pub(crate) const RESUME_KEEP_MS: i64 = 60 * 60 * 1000;

fn refused(why: &str) -> Value {
    json!({"ok": false, "carded": false, "error": why, "message": why})
}

fn closed() -> anyhow::Error {
    UserError(CLOSED.into()).into()
}

fn busy() -> anyhow::Error {
    UserError(BUSY.into()).into()
}

fn clean_why(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(MAX_WHY).collect::<String>().trim().to_owned()
}

// ---- what the run asked for

/// The app a service word names, and what is true of it now.
struct Target {
    /// The connector id: a catalog id, or `composio-<toolkit>`.
    id: String,
    kind: &'static str,
    title: String,
    logo: Option<String>,
    /// The owner is connected and it is usable: an agent can be given it with no sign-in.
    ready: bool,
    /// The owner's account of it, as the apps label it.
    account: Option<String>,
}

fn word_ok(s: &str) -> bool {
    (1..=80).contains(&s.len())
        && s.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-'))
}

/// A catalog connector id, `composio-<toolkit>` or a bare Composio toolkit slug, as the owner's app or connector.
async fn resolve(hub: &Hub, service: &str) -> Result<Target, String> {
    let said = service.trim().to_lowercase();
    let unknown = || format!("no connector called {}; use a catalog id or a Composio toolkit", service.trim());
    if !word_ok(&said) {
        return Err(unknown());
    }
    let store = &hub.store;
    let listed = catalog::entries(store).unwrap_or_default();
    if let Some(entry) = listed.iter().find(|e| e.id == said) {
        if entry.kind != catalog::COMPOSIO {
            return Ok(Target {
                id: entry.id.clone(),
                kind: "native",
                title: entry.name.clone(),
                logo: entry.logo.clone(),
                ready: entry.auth != "signedOut",
                account: entry.account_label.clone(),
            });
        }
        return composio_target(hub, entry.id.strip_prefix(composio::PREFIX).unwrap_or(&entry.id)).await;
    }
    composio_target(hub, said.strip_prefix(composio::PREFIX).unwrap_or(&said)).await
}

async fn composio_target(hub: &Hub, toolkit: &str) -> Result<Target, String> {
    let store = &hub.store;
    let unknown = || format!("no connector called {toolkit}; use a catalog id or a Composio toolkit");
    if !word_ok(toolkit) {
        return Err(unknown());
    }
    if !composio::status(store).is_ok_and(|s| s["configured"] == true) {
        return Err("Composio isn't set up on this computer. Ask the owner to add a Composio key in Extensions.".into());
    }
    let id = format!("{}{toolkit}", composio::PREFIX);
    // The cached list is a minute old at most; a failed read leaves what there is.
    let _ = composio::refresh_if_stale(store).await;
    let known = composio::connections(store).unwrap_or_default();
    let (title, logo, ready, account) = if let Some(c) = composio::preferred(&known, toolkit) {
        (c.name.clone(), c.logo.clone(), c.active(), c.label.clone())
    } else {
        // Not connected: it must still be an app Composio has.
        let found = composio::toolkits(store, toolkit, "").await.map_err(|e| format!("{e:#}"))?;
        let item =
            found["items"].as_array().into_iter().flatten().find(|t| t["slug"] == toolkit).ok_or_else(unknown)?;
        (
            item["name"].as_str().map_or_else(|| composio::title_case(toolkit), str::to_owned),
            item["logo"].as_str().map(str::to_owned),
            false,
            None,
        )
    };
    // Being disconnected: a card now would meet the release (`removal.rs`); the owner's removal comes first.
    if removal::owed(store).map_or(true, |all| all.contains(&id)) {
        return Err(format!("{title} is being disconnected. Ask again in a minute."));
    }
    Ok(Target { id, kind: "composio", title, logo, ready, account })
}

/// `requestConnection`: makes (or finds) the card and answers at once. Never waits for the owner and never carries a secret.
pub async fn request(hub: &Arc<Hub>, who: &crate::runauth::RunIdentity, service: &str, why: &str) -> Value {
    request_with(hub, &Live, who, service, why).await
}

pub(crate) async fn request_with(
    hub: &Arc<Hub>,
    ports: &impl Ports,
    who: &crate::runauth::RunIdentity,
    service: &str,
    why: &str,
) -> Value {
    let o = Origin::run(who);
    if !agent_ok(&o.agent) {
        return refused("Connections aren't available for this agent.");
    }
    let target = match resolve(hub, service).await {
        Ok(t) => t,
        Err(why) => return json!({"ok": false, "error": why}),
    };
    ask(hub, ports, &o, &target, why).await
}

/// The card for `o`'s agent and `target`: an existing open one is shown again, else a new one is made.
async fn ask(hub: &Arc<Hub>, ports: &impl Ports, o: &Origin, target: &Target, why: &str) -> Value {
    // A connector the agent already holds is not asked for again: it is told so, and where.
    if target.ready && ports.holders(&target.id).await.is_ok_and(|rows| rows.contains(&o.agent)) {
        return json!({"ok": true, "carded": false, "message": format!("already yours: use {}", target.id)});
    }
    let why = clean_why(why);
    let plan = if target.ready { "grant" } else { "signin" };
    let chat = chat_for(hub, "", &o.agent);
    // One open card per agent and app, whichever run asked (`card_open` joins only within one session).
    if let Some(card) = hub.store.connect_card_open_for(&o.agent, &target.id) {
        replan(hub, &card, target, plan);
        if show(hub, &chat, &card, target, plan, &why, o.starter(hub).as_deref()) {
            return carded(&o.agent, target).await;
        }
        return refused("Connections aren't available right now.");
    }
    let now = now_ms();
    let chain = o.starter(hub);
    let new = NewCard {
        session: o.session.clone(),
        source: o.source,
        bot_id: o.bot_id.clone(),
        run_id: o.run_id.clone(),
        person: String::new(),
        agent: o.agent.clone(),
        answerable_by: None,
        in_grants: false,
        tool: TOOL.to_owned(),
        input: json!({"service": target.id, "why": why}).to_string(),
        resource: format!("connect:{}", target.id),
        shown: format!("{}\n\nWhy: {why}", target.title),
        deadline: now.saturating_add(settings(&hub.store).expiry_ms),
        reply_to: None,
        asked_by: None,
    };
    let card = match hub.store.card_open(&new, now) {
        Ok(Opened::New(c) | Opened::Joined(c) | Opened::Granted(c)) => c,
        Err(error) => {
            tracing::error!(error = format!("{error:#}"), "couldn't store a connect card");
            return refused("Connections aren't available right now.");
        }
    };
    if let Err(error) = hub.store.connect_row_add(&card.id, &target.id, target.kind, plan) {
        tracing::error!(error = format!("{error:#}"), "couldn't store a connect card's row");
        let _ = hub.store.card_withdraw(&card.id);
        return refused("Connections aren't available right now.");
    }
    if !show(hub, &chat, &card, target, plan, &why, chain.as_deref()) {
        return refused("Connections aren't available right now.");
    }
    carded(&o.agent, target).await
}

async fn carded(agent: &str, target: &Target) -> Value {
    let owner = crate::api::roles::owner_name(agent).await.unwrap_or_else(|| "the owner".into());
    json!({"ok": true, "carded": true,
           "message": format!("Asked {owner} in the Kith app to connect {}; you'll be told when it's done. End your turn.", target.title)})
}

fn options_of(plan: &str) -> Value {
    json!([
        {"optionId": "connect", "name": if plan == "grant" { "Give access" } else { "Connect" }, "kind": "allow_once"},
        {"optionId": "deny", "name": "Not now", "kind": "reject_once"},
    ])
}

fn connect_data(target: &Target, plan: &str, agent: &str, why: &str) -> Value {
    json!({"service": target.id, "title": target.title, "logo": target.logo, "kind": target.kind, "plan": plan,
           "agent": agent, "why": why, "account": target.account, "state": "pending"})
}

/// An open card asked for again after the app's state changed under it (the owner connected it another way, or signed out):
/// its plan follows the state, so a `signin` card never waits for a sign-in nobody will start.
fn replan(hub: &Hub, card: &Card, target: &Target, plan: &str) {
    let Some(row) = hub.store.connect_row(&card.id) else { return };
    if row.plan == plan || row.pending.is_some() || row.g0.is_some() {
        return;
    }
    if hub.store.connect_set_plan(&card.id, plan).is_err() {
        return;
    }
    if let Some(id) = &card.entry_id
        && let Some(mut e) = hub.store.entry(id)
    {
        e.data["connect"]["plan"] = plan.into();
        e.data["connect"]["account"] = target.account.clone().into();
        e.data["options"] = options_of(plan);
        e.data["title"] = title_of(&card.agent, target, plan).into();
        hub.set_entry(id, &e.data);
    }
}

/// A card whose plan no longer matches the app, with no sign-in started and no settle under way. A `signin` card for an
/// app the owner is connected to now (they connected it another way, or someone else's tap did) becomes a `grant` card,
/// so nothing waits on a sign-in nobody will start. A `grant` card for an app the owner is no longer connected to (they
/// signed out) becomes a `signin` card, so its tap starts a sign-in instead of failing. A ready check that errs flips
/// nothing.
async fn reflip(hub: &Arc<Hub>, ports: &impl Ports, row: &ConnectRow, via: Via) {
    if row.pending.is_some() || row.g0.is_some() || row.granting {
        return;
    }
    let flip: fn(&Hub, &Card, &ConnectRow) = match row.plan.as_str() {
        "signin" => {
            let probe = ConnectRow { plan: "grant".into(), ..row.clone() };
            if !ports.ready(&hub.store, &probe, via).await.unwrap_or(false) {
                return;
            }
            flip_to_grant
        }
        "grant" => {
            if !matches!(ports.ready(&hub.store, row, via).await, Ok(false)) {
                return;
            }
            flip_to_signin
        }
        _ => return,
    };
    if let Some(card) = hub.store.card(&row.card_id).filter(|c| c.state.open()) {
        flip(hub, &card, row);
    }
}

/// A `grant` card for an app the owner signed out of: it asks for the sign-in again, naming no account.
fn flip_to_signin(hub: &Hub, card: &Card, row: &ConnectRow) {
    if row.g0.is_some() || row.plan != "grant" || hub.store.connect_set_plan(&card.id, "signin").is_err() {
        return;
    }
    let Some(id) = &card.entry_id else { return };
    let Some(mut e) = hub.store.entry(id) else { return };
    let (agent, title) = (
        e.data["agent"].as_str().unwrap_or(&card.agent).to_owned(),
        e.data["connect"]["title"].as_str().unwrap_or("the app").to_owned(),
    );
    e.data["connect"]["plan"] = "signin".into();
    e.data["connect"]["account"] = Value::Null;
    e.data["options"] = options_of("signin");
    e.data["title"] = format!("{agent} wants you to connect {title}").into();
    e.data["detail"] = OLD_APP_DETAIL.into();
    hub.set_entry(id, &e.data);
}

/// Another agent's `signin` card for an app the owner just connected for someone else: it is its own consent, so it becomes
/// a `grant` card naming the account and waits for its own tap.
pub(super) fn flip_to_grant(hub: &Hub, card: &Card, row: &ConnectRow) {
    if row.g0.is_some() || row.plan == "grant" || hub.store.connect_set_plan(&card.id, "grant").is_err() {
        return;
    }
    let account = composio::connections(&hub.store).ok().and_then(|all| {
        composio::preferred(&all, row.service.strip_prefix(composio::PREFIX).unwrap_or(&row.service))
            .and_then(|c| c.label.clone())
    });
    let Some(id) = &card.entry_id else { return };
    let Some(mut e) = hub.store.entry(id) else { return };
    let (agent, title) = (
        e.data["agent"].as_str().unwrap_or(&card.agent).to_owned(),
        e.data["connect"]["title"].as_str().unwrap_or("the app").to_owned(),
    );
    e.data["connect"]["plan"] = "grant".into();
    e.data["connect"]["account"] = account.into();
    e.data["options"] = options_of("grant");
    e.data["title"] = format!("{agent} wants to use {title}").into();
    e.data["detail"] = format!("{title} is already connected. Give {agent} access to it.").into();
    hub.set_entry(id, &e.data);
}

fn title_of(agent: &str, target: &Target, plan: &str) -> String {
    if plan == "grant" {
        format!("{agent} wants to use {}", target.title)
    } else {
        format!("{agent} wants you to connect {}", target.title)
    }
}

/// Puts the card's entry in the owner's chat with the agent (a repeat reuses the entry it has, and so keeps the first
/// asker's `chain`) and tells the owner. False when it could not be shown.
fn show(
    hub: &Arc<Hub>,
    chat: &crate::store::BotConfig,
    card: &Card,
    target: &Target,
    plan: &str,
    why: &str,
    chain: Option<&str>,
) -> bool {
    if let Some(entry_id) = &card.entry_id
        && let Some(mut e) = hub.store.entry(entry_id)
    {
        e.data["status"] = "pending".into();
        e.data["parked"] = false.into();
        hub.set_entry(entry_id, &e.data);
        return hub.store.card_live(&card.id, None, card.run_id.as_deref()).ok().flatten().is_some();
    }
    let title = title_of(&chat.name, target, plan);
    let detail = if plan == "grant" {
        format!("{} is already connected. Give {} access to it.", target.title, chat.name)
    } else {
        OLD_APP_DETAIL.to_owned()
    };
    let mut data = json!({
        "title": title,
        "tool": TOOL,
        "toolKind": "other",
        "command": Value::Null,
        "detail": detail,
        "diffs": [],
        "cwd": Value::Null,
        "options": options_of(plan),
        "status": "pending",
        "selected": Value::Null,
        "author": chat.id,
        "approver": "owner",
        "agent": card.agent,
        "cardId": card.id,
        "source": card.source,
        "card": "connect",
        "connect": connect_data(target, plan, &card.agent, why),
    });
    if let Some(chain) = chain {
        data["chain"] = chain.into();
    }
    let lane = Lane::main(&chat.id);
    let turn = hub.store.max_turn(&chat.id);
    let Some(entry) = hub.add_entry(&lane, EntryKind::Permission, turn, &data) else { return false };
    if hub.store.card_live(&card.id, Some(&entry.id), card.run_id.as_deref()).ok().flatten().is_none() {
        return false;
    }
    // The owner's devices; the text names the agent, the app and who started the run.
    let mut push_to = chat.clone();
    push_to.person = None;
    crate::remote::push::notify(
        hub,
        &push_to,
        Some(&chat.id),
        &starter::heading(chain, &chat.name),
        &title,
        crate::remote::push::AlertKind::NeedsInput,
    );
    true
}

/// Writes how the card ended on its entry: `status` is what the apps already read (`answered`, `cancelled`), `state` what
/// the connect card says (`connected`, `voided`, `denied`, `expired`).
pub(super) fn entry_end(hub: &Hub, card: &Card, status: &str, state: &str, selected: Option<&str>) {
    let Some(id) = &card.entry_id else { return };
    let Some(mut e) = hub.store.entry(id) else { return };
    e.data["status"] = status.into();
    e.data["selected"] = selected.into();
    e.data["parked"] = false.into();
    e.data["connect"]["state"] = state.into();
    hub.set_entry(id, &e.data);
}

// ---- answers

/// The connect card behind `entry_id`, when it is one and still open.
fn open_card(hub: &Hub, entry_id: &str) -> Option<(Card, ConnectRow)> {
    let card = hub.store.card_by_entry(entry_id).filter(|c| c.tool == TOOL && c.state.open())?;
    let row = hub.store.connect_row(&card.id)?;
    Some((card, row))
}

/// The owner's choice on a connect card (`respondPermission`). Who may answer was decided before this (the owner alone).
pub async fn respond(hub: &Arc<Hub>, entry_id: &str, option: Option<&str>) -> anyhow::Result<Value> {
    respond_with(hub, &Live, entry_id, option).await
}

pub(crate) async fn respond_with(
    hub: &Arc<Hub>,
    ports: &impl Ports,
    entry_id: &str,
    option: Option<&str>,
) -> anyhow::Result<Value> {
    let Some((card, row)) = open_card(hub, entry_id) else { return Ok(json!({"closed": true})) };
    match option {
        None | Some("deny") => {
            deny(hub, &card, option).map(|closed| if closed { json!({"closed": true}) } else { json!({}) })
        }
        Some("connect") => {
            // An app that can't draw the sign-in answers `connect` to a `signin` card: with no sign-in started there is
            // nothing to finish, and the card says what to do.
            if row.plan == "signin" && row.pending.is_none() {
                return Err(UserError(OLD_APP_DETAIL.into()).into());
            }
            match settle(hub, ports, &card.id, Via::Direct).await {
                Settled::Saved => Ok(json!({})),
                Settled::Closed => Ok(json!({"closed": true})),
                Settled::Busy => Err(busy()),
                Settled::NotYet if row.plan == "signin" => {
                    Err(UserError("The sign-in isn't finished yet. Finish it in the browser, then try again.".into())
                        .into())
                }
                Settled::NotYet | Settled::Voided | Settled::Retry => {
                    Err(UserError("Couldn't give access right now".into()).into())
                }
            }
        }
        Some(_) => Err(UserError("That isn't one of the choices on this request.".into()).into()),
    }
}

/// Not now (or a cancel). True when the card turned out to be closed already. A card whose grant is under way (marked
/// `granting`) takes no no: it ends saved or voided. While a settle holds the slot the card is still open, so the answer
/// is busy, not closed: the owner's tap is not taken and they may tap again.
fn deny(hub: &Arc<Hub>, card: &Card, option: Option<&str>) -> anyhow::Result<bool> {
    let Some(_slot) = Slot::take(&card.id) else {
        if hub.store.card(&card.id).is_some_and(|c| c.state.open()) {
            return Err(busy());
        }
        return Ok(true);
    };
    if hub.store.connect_row(&card.id).is_some_and(|r| r.granting) {
        return Ok(false);
    }
    let applied = hub.store.card_answer(&card.id, false, option.unwrap_or("cancel"), "owner", None, now_ms(), false)?;
    let crate::store::Answered::Applied { card, .. } = applied else {
        if hub.store.card(&card.id).is_some_and(|c| c.state == CardState::Expired) {
            close_entry(hub, card, "expired");
        }
        return Ok(true);
    };
    let _ = hub.store.connect_done(&card.id);
    entry_end(hub, &card, if option.is_some() { "answered" } else { "cancelled" }, "denied", option);
    Ok(false)
}

// ---- the owner's methods

fn entry_of(hub: &Hub, entry_id: &str) -> Value {
    json!({"entry": hub.store.entry(entry_id)})
}

/// `connectStart {entryId}`: begins what the card needs. `local`: the browser runs on this computer (a native sign-in's page
/// returns to the host's own address). A `grant` card, or one whose app is ready, is settled at once (`done`).
pub async fn connect_start(hub: &Arc<Hub>, entry_id: &str, local: bool) -> anyhow::Result<Value> {
    let (card, row) = open_card(hub, entry_id).ok_or_else(closed)?;
    reflip(hub, &Live, &row, Via::Direct).await;
    let row = hub.store.connect_row(&card.id).unwrap_or(row);
    if row.plan == "grant" || Live.ready(&hub.store, &row, Via::Direct).await.unwrap_or(false) {
        return start_done(hub, &card, &row, entry_id).await;
    }
    if row.kind == "composio" {
        let toolkit = row.service.strip_prefix(composio::PREFIX).unwrap_or(&row.service);
        // Idempotent on the pending account: a second tap reopens the first link while it still waits.
        if let (Some(pending), Some(url)) = (&row.pending, &row.url)
            && composio::connection(&hub.store, pending)
                .await
                .is_ok_and(|v| v["status"] != "failed" && v["status"] != "expired")
        {
            return Ok(json!({"status": "redirect", "url": url}));
        }
        // An app being disconnected is finished first: a new account must not meet an old grant.
        removal::settle_owed(&hub.store, &removal::AuthCli, Some(toolkit)).await?;
        let started = composio::connect(&hub.store, toolkit).await?;
        if started["status"] != "redirect" {
            // The fields a key app takes: the apps show the form and send it to `connectFields`.
            return Ok(started);
        }
        let Some(url) = started["url"].as_str() else { return Ok(started) };
        if let Some(pending) = started["connection"].as_str() {
            hub.store.connect_set_pending(&card.id, pending, Some(url))?;
        }
        return Ok(json!({"status": "redirect", "url": url}));
    }
    let callback = if local { oauth::Callback::Host } else { oauth::Callback::App };
    let started = oauth::start(&hub.store, hub.port, &row.service, callback, None).await?;
    let url = started["url"].as_str().unwrap_or_default();
    let state = reqwest::Url::parse(url)
        .ok()
        .and_then(|u| u.query_pairs().find(|(k, _)| k == "state").map(|(_, v)| v.into_owned()))
        .unwrap_or_default();
    hub.store.connect_set_pending(&card.id, &state, Some(url))?;
    Ok(json!({"status": "redirect", "url": url}))
}

async fn start_done(hub: &Arc<Hub>, card: &Card, row: &ConnectRow, entry_id: &str) -> anyhow::Result<Value> {
    let _ = row;
    match settle(hub, &Live, &card.id, Via::Direct).await {
        Settled::Saved | Settled::Closed => Ok(json!({"status": "done", "entry": hub.store.entry(entry_id)})),
        Settled::Busy => Err(busy()),
        Settled::NotYet | Settled::Voided | Settled::Retry => {
            Err(UserError("Couldn't give access right now".into()).into())
        }
    }
}

/// `connectFields {entryId, mode, fields}`: the key app's form (Composio's `connect_with_fields`); the card settles when the
/// account turns out active.
pub async fn connect_fields(
    hub: &Arc<Hub>,
    entry_id: &str,
    mode: &str,
    fields: &serde_json::Map<String, Value>,
) -> anyhow::Result<Value> {
    let (card, row) = open_card(hub, entry_id).ok_or_else(closed)?;
    if row.kind != "composio" {
        return Err(UserError("That app signs in with a link, not fields.".into()).into());
    }
    let toolkit = row.service.strip_prefix(composio::PREFIX).unwrap_or(&row.service);
    removal::settle_owed(&hub.store, &removal::AuthCli, Some(toolkit)).await?;
    let account = composio::connect_with_fields(&hub.store, toolkit, mode, fields).await?;
    if let Some(id) = account["id"].as_str() {
        hub.store.connect_set_pending(&card.id, id, None)?;
    }
    settle(hub, &Live, &card.id, Via::Direct).await;
    Ok(entry_of(hub, entry_id))
}

/// `connectCheck {entryId}`: re-reads and settles. Safe to repeat: a closed card answers with its entry as it is.
pub async fn connect_check(hub: &Arc<Hub>, entry_id: &str) -> anyhow::Result<Value> {
    if let Some((card, _)) = open_card(hub, entry_id) {
        settle(hub, &Live, &card.id, Via::Direct).await;
    }
    Ok(entry_of(hub, entry_id))
}

// ---- the other triggers

/// A native sign-in finished (`oauth::finish`, on the desktop with no client to call back): every open card waiting on
/// that connector settles.
pub async fn after_signin(hub: &Arc<Hub>, connector: &str) {
    for row in hub.store.connect_rows_open(Some(connector)) {
        if row.kind != "composio" && row.plan == "signin" {
            settle(hub, &Live, &row.card_id, Via::Direct).await;
        }
    }
}

/// At the host's start, before the clock runs: a claim a stopped host left (the in-memory slot is gone, the row is not) is
/// finished or given back. Marked `granting` it ends saved or voided; the card's slot is taken here, synchronously, so no
/// closer runs between the start and its settle.
pub fn start(hub: &Arc<Hub>) {
    for row in hub.store.connect_rows_open(None).into_iter().filter(|r| r.g0.is_some()) {
        let Some(slot) = Slot::take(&row.card_id) else { continue };
        let hub = hub.clone();
        tokio::spawn(async move { settle::recover(&hub, &Live, row, slot).await });
    }
    for row in hub.store.connect_rows_orphaned() {
        let Some(slot) = Slot::take(&row.card_id) else { continue };
        let hub = hub.clone();
        tokio::spawn(async move {
            let _slot = slot;
            settle::recover_orphan(&hub, &Live, &row).await;
        });
    }
}

/// Every sweep: finishes what a stopped settle left, and looks at the cards waiting on a sign-in (one cached read of the
/// owner's accounts serves them all), so a card still closes when the app that started the sign-in is gone.
pub async fn sweep(hub: &Arc<Hub>) {
    sweep_with(hub, &Live).await;
}

pub(crate) async fn sweep_with(hub: &Arc<Hub>, ports: &impl Ports) {
    for row in hub.store.connect_rows_orphaned() {
        if let Some(_slot) = Slot::take(&row.card_id) {
            settle::recover_orphan(hub, ports, &row).await;
        }
    }
    for row in hub.store.connect_rows_open(None) {
        if row.g0.is_some() {
            if let Some(slot) = Slot::take(&row.card_id) {
                settle::recover(hub, ports, row, slot).await;
            }
        } else if row.plan == "signin" && row.pending.is_some() {
            settle(hub, ports, &row.card_id, Via::Cached).await;
        } else {
            reflip(hub, ports, &row, Via::Cached).await;
        }
    }
}

// ---- the resume note

/// What the agent is told when its connect card was saved.
pub fn note(hub: &Hub, who: &str, card: &Card) -> String {
    let data = card.entry_id.as_deref().and_then(|id| hub.store.entry(id)).map(|e| e.data).unwrap_or_default();
    let title = data["connect"]["title"].as_str().unwrap_or("the app");
    let id = data["connect"]["service"].as_str().unwrap_or_default();
    format!("{who} connected {title} and gave you access. Use the {id} connector; go on.")
}
