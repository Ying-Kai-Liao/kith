//! A guest's own accounts, the host's half (docs/plans/guest-own-connectors.md sections 3, 4 and 6; model
//! `GuestAccounts.tla`). The rows that say who may use what are the core's (`people.own*`, `authority/own_accounts.rs`); the
//! token is at Composio under a Composio user of the guest's own ([`composio::guest`]); this is the order between them.
//!
//! - Finish (the sign-in completed): the slot is written first, then the core makes the profile, then the pending row goes.
//!   A crash leaves the pending row, so the next poll finishes it the same way (the core answers a repeat the same).
//!   A core that refuses (the person was removed, or is not in the start the sign-in began in) ends it: the account at
//!   Composio is deleted, so no late finish makes an account for someone gone (G4).
//! - A sign-in that ends without an account is remembered (`guest::FAILED`) in the step that drops its pending row.
//! - Replace: two live accounts of one app for one person are one too many. Each agent on the older one is moved to the
//!   newer, then the older is marked closing, under one lock; then it is disconnected as below. What is owed is read from
//!   the tables, so a crash anywhere is finished by the next pass, and no agent's row goes before it names the new one. The
//!   guests' apps are brought up to date there too ([`sync_apps`]): the newer account keeps the app's service file.
//! - Disconnect: the core marks the profile closing and drops every row naming it; then the account at Composio is deleted
//!   and revoked; then the slot; then `people.secretDrop`. [`settle_closing`] finishes any closing profile on every pass,
//!   so a crash anywhere leaves a mark that is paid, never a token that stays.

use super::composio::guest::{self, Pending, Slot};
use crate::api::authority::{CoreRefused, owner_call, secrets_view};
use crate::api::people::AUTH_WRITES;
use crate::store::Store;
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};

/// What the host asks of the core: its tables, and its marked writes. The real one is the owner socket; the tests stand in.
pub trait OwnCore {
    async fn view(&self) -> Result<Value>;
    /// A `people.*` write, sent once.
    async fn write(&self, method: &'static str, params: Value) -> Result<Value>;
}

pub struct RealCore;

impl OwnCore for RealCore {
    async fn view(&self) -> Result<Value> {
        secrets_view().await
    }

    async fn write(&self, method: &'static str, mut params: Value) -> Result<Value> {
        params["viaSwitch"] = true.into();
        owner_call(method, params, false).await
    }
}

fn refused(e: &anyhow::Error) -> bool {
    e.downcast_ref::<CoreRefused>().is_some()
}

/// Whether a sign-in that is still open is too old to wait for (Composio's link expires; an abandoned one is dropped).
const OPEN_FOR_MS: i64 = 30 * 60 * 1000;

/// The profile of `connector` that `canon` connected and is not closing, as the tables show it now: (profile, inc).
pub fn own_profiles(view: &Value, canon: &str, connector: &str) -> Vec<(String, String)> {
    let prefix = format!("{connector}/");
    view["profiles"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(name, p)| {
            name.starts_with(&prefix)
                && p["by_person"].as_bool() == Some(true)
                && p["person"].as_str() == Some(canon)
                && view["closing_profiles"].get(name.as_str()).is_none()
        })
        .map(|(name, _)| {
            let inc = view["profile_incs"][name.as_str()].as_str().unwrap_or_default().to_owned();
            (name.clone(), inc)
        })
        .collect()
}

/// The newest of [`own_profiles`], by when its sign-in began (the name is random): the one a use or a list takes while
/// two exist.
pub fn newest(store: &Store, view: &Value, canon: &str, connector: &str) -> Option<(String, String)> {
    own_profiles(view, canon, connector).into_iter().max_by_key(|(profile, inc)| {
        let at = guest::read_slot(store, profile, inc).ok().flatten().map_or(0, |s| s.at);
        (at, profile.clone())
    })
}

/// The outcome of looking at one open sign-in.
#[derive(Debug, PartialEq, Eq)]
pub enum Finish {
    /// Still open at Google.
    Open,
    /// Done: the profile exists.
    Done,
    /// Over without an account (abandoned, refused or removed): nothing was made and nothing is left at Composio.
    Failed,
}

/// Ends a sign-in that will not become an account: its account at Composio is owed a delete (with the key it was made
/// under) before the row goes, and the row goes only if it is still this one. Whoever replaced it owes its own.
async fn abandon(store: &Store, p: &Pending, why: &str) -> Result<Finish> {
    guest::owe_delete(store, &p.account_id, &p.key_fp)?;
    {
        let _w = AUTH_WRITES.lock().await;
        guest::end_failed(store, p)?;
    }
    if let Err(e) = guest::pay_owed(store, &p.account_id).await {
        tracing::warn!(error = format!("{e:#}"), why, "couldn't delete a guest sign-in yet; it is owed");
    }
    Ok(Finish::Failed)
}

/// Looks at one pending sign-in and finishes it when Composio says it is active.
pub async fn finish(store: &Store, core: &impl OwnCore, p: &Pending) -> Result<Finish> {
    // Made under a key that is not the one in use (changed since): owed, never landed.
    if !p.key_fp.is_empty() && guest::current_fp(store).as_deref() != Some(p.key_fp.as_str()) {
        return abandon(store, p, "the key changed").await;
    }
    let open = |status: &str| matches!(status, "initiated" | "initializing" | "");
    let Some(seen) = guest::seen(store, &p.account_id, &p.key_fp).await? else {
        // Gone at Composio. The row goes only if it is still this one (a newer sign-in may hold it now).
        let _w = AUTH_WRITES.lock().await;
        guest::end_failed(store, p)?;
        return Ok(Finish::Failed);
    };
    if seen.status != "active" {
        if open(&seen.status) && crate::store::now_ms() - p.started_at < OPEN_FOR_MS {
            return Ok(Finish::Open);
        }
        return abandon(store, p, "abandoned").await;
    }
    // Active, but not asking only for read-only scopes (or Composio says nothing of them): never landed.
    if !seen.read_only {
        return abandon(store, p, "not read only").await;
    }
    let landed = {
        // Under the lock removal takes: the read of the pending row and the core's write are one step against it.
        let _w = AUTH_WRITES.lock().await;
        if guest::read_pending(store, &p.first, &p.connector)?.as_ref() != Some(p) {
            // Replaced by a newer sign-in, or removed with the person: not ours to finish.
            return Ok(Finish::Failed);
        }
        let slot = Slot {
            first: p.first.clone(),
            toolkit: guest::toolkit_of(&p.connector)?,
            user_id: p.user_id.clone(),
            account_id: p.account_id.clone(),
            key_fp: p.key_fp.clone(),
            at: p.started_at,
        };
        guest::write_slot(store, &p.profile, &p.inc, &slot)?;
        let made = core
            .write(
                "people.ownProfileCreate",
                json!({"person": p.first, "profile": p.profile, "start": p.first, "inc": p.inc}),
            )
            .await;
        match made {
            Ok(_) => {
                guest::clear_failed(store, &p.first, &p.connector)?;
                guest::drop_pending(store, p)?;
                true
            }
            // Refused (removed, cut off, another start): the finish lands nowhere.
            Err(e) if refused(&e) => {
                // Owed before anything is forgotten: the account is live at Composio until it is deleted.
                guest::owe_delete(store, &p.account_id, &p.key_fp)?;
                guest::end_failed(store, p)?;
                guest::remove_slot(store, &p.profile, &p.inc)?;
                false
            }
            // The core could not be asked: the pending row stays and the next poll finishes it.
            Err(e) => return Err(e),
        }
    };
    if !landed {
        if let Err(e) = guest::pay_owed(store, &p.account_id).await {
            tracing::warn!(error = format!("{e:#}"), "couldn't delete a refused guest sign-in yet; it is owed");
        }
        return Ok(Finish::Failed);
    }
    // The account this one replaces goes now; what can't be done now is the next pass's.
    let replaced = async {
        let canon = crate::market::access::canonical(&core.view().await?, &p.first);
        replace_older(store, core, &canon, &p.connector).await
    };
    if let Err(e) = replaced.await {
        tracing::warn!(error = format!("{e:#}"), "couldn't replace a guest's older account yet");
    }
    Ok(Finish::Done)
}

/// Whether the account behind `profile` can be used now. An error is "could not ask", never "no".
async fn works(store: &Store, slot: &Slot) -> Result<bool> {
    if !slot.key_fp.is_empty() && guest::current_fp(store).as_deref() != Some(slot.key_fp.as_str()) {
        return Ok(false);
    }
    let seen = guest::seen(store, &slot.account_id, &slot.key_fp).await?;
    Ok(seen.is_some_and(|s| s.status == "active" && s.read_only))
}

/// Leaves `canon` one account of `connector`: the newest that works, else the newest.
async fn replace_older(store: &Store, core: &impl OwnCore, canon: &str, connector: &str) -> Result<()> {
    let held = own_profiles(&core.view().await?, canon, connector);
    if held.len() < 2 {
        return Ok(());
    }
    let mut ranked = Vec::new();
    for (profile, inc) in held {
        let (works, at) = match guest::read_slot(store, &profile, &inc)? {
            Some(slot) => (works(store, &slot).await?, slot.at),
            None => (false, 0),
        };
        ranked.push((works, at, profile));
    }
    ranked.sort();
    let Some((_, _, keep)) = ranked.pop() else { return Ok(()) };
    for (_, _, old) in ranked {
        {
            // One step against every other write of these rows: no agent takes the older one between the move and the mark.
            let _w = AUTH_WRITES.lock().await;
            if !move_agents(core, canon, connector, &old, &keep).await? {
                continue;
            }
            core.write("people.ownAccountDisconnect", json!({"person": canon, "profile": old})).await?;
        }
        let closed = close(store, core, &old).await;
        // Whether or not the delete went through: `keep` holds the app's file while `old` is still closing.
        if let Err(e) = sync_apps(store, core).await {
            tracing::warn!(error = format!("{e:#}"), "couldn't update the guests' apps");
        }
        closed?;
    }
    Ok(())
}

/// Puts every agent of `canon` that is on `old` onto `keep`. False when either is no longer live (another pass or the
/// person got there first). A move the core refuses is an error: `old` then stays, so no agent loses the app unsaid.
/// The caller holds `AUTH_WRITES`.
async fn move_agents(core: &impl OwnCore, canon: &str, connector: &str, old: &str, keep: &str) -> Result<bool> {
    let view = core.view().await?;
    let live = own_profiles(&view, canon, connector);
    if ![old, keep].iter().all(|p| live.iter().any(|(name, _)| name == p)) {
        return Ok(false);
    }
    for (key, row) in view["grants"].as_object().into_iter().flatten() {
        let Some((agent, who)) = key.rsplit_once('@') else { continue };
        let names: Vec<&str> = match &row[connector] {
            Value::String(s) => vec![s.as_str()],
            Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
            _ => continue,
        };
        if who != canon || !names.contains(&old) || names.contains(&keep) {
            continue;
        }
        let rev = view["grant_revs"][key.as_str()][connector].as_u64().unwrap_or(0);
        core.write("people.ownAccountUse", json!({"agent": agent, "person": canon, "profile": keep, "ifRev": rev}))
            .await?;
    }
    Ok(true)
}

/// [`replace_older`] for everyone who has two accounts of one app, on every pass.
async fn settle_replaced(store: &Store, core: &impl OwnCore) -> Result<()> {
    let view = core.view().await?;
    let held: std::collections::BTreeSet<(String, String)> = guest_profiles(&view, None)
        .into_iter()
        .filter_map(|(profile, person)| Some((person, profile.split_once('/')?.0.to_owned())))
        .collect();
    let mut first = None;
    for (person, connector) in held {
        if let Err(e) = replace_older(store, core, &person, &connector).await {
            tracing::warn!(error = format!("{e:#}"), "couldn't replace a guest's older account yet");
            first.get_or_insert(e);
        }
    }
    first.map_or(Ok(()), Err)
}

/// Disconnects `profile` of `canon`, in the order that leaves a mark rather than a token on a crash.
pub async fn disconnect(store: &Store, core: &impl OwnCore, canon: &str, profile: &str) -> Result<()> {
    {
        let _w = AUTH_WRITES.lock().await;
        match core.write("people.ownAccountDisconnect", json!({"person": canon, "profile": profile})).await {
            Ok(_) => {}
            // After the drop the core says it is not their account: that is done, not an error.
            Err(e) if refused(&e) && !profile_known(&core.view().await?, profile) => return Ok(()),
            Err(e) => return Err(e),
        }
    }
    close(store, core, profile).await?;
    // The account is gone either way; a file this leaves behind starts nothing and the next pass takes it.
    if let Err(e) = sync_apps(store, core).await {
        tracing::warn!(error = format!("{e:#}"), "couldn't update the guests' apps");
    }
    Ok(())
}

/// One reader of the tables writes the list at a time, so an older view never lands over a newer one.
static APPS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Tells the mirror which apps guests hold a live account of, so each has its service file (level-triggered from the
/// core's tables: a crash between a profile and its file is put right by the next pass).
pub async fn sync_apps(store: &Store, core: &impl OwnCore) -> Result<()> {
    let _one = APPS.lock().await;
    let view = core.view().await?;
    let mut apps: Vec<String> = guest_profiles(&view, None)
        .into_iter()
        .filter(|(profile, _)| view["closing_profiles"].get(profile.as_str()).is_none())
        .filter_map(|(profile, _)| Some(profile.split_once('/')?.0.to_owned()))
        .collect();
    apps.sort();
    apps.dedup();
    super::mirror::set_guest_apps(store, &apps)
}

/// What `myAccountUse` checks before it turns an account on: that the guest's next run of `agent` can really get the
/// server (the share and its switch, their own live read-only sign-in under the key in use, and the service file). Each
/// refusal is a sentence for the guest.
pub async fn ready_for_use(
    store: &Store,
    core: &impl OwnCore,
    first: &str,
    agent: &str,
    connector: &str,
) -> Result<()> {
    let view = core.view().await?;
    let canon = crate::market::access::canonical(&view, first);
    let app = super::mirror::app_name(connector);
    if crate::market::access::cut_off(&view, &canon) {
        bail!("This isn't available to this account.");
    }
    let share = &view["members"][agent][canon.as_str()];
    if !share.is_object() {
        bail!("{agent} isn't shared with you.");
    }
    if share["own_accounts"].as_bool() != Some(true) {
        bail!("The owner has turned off using your own accounts on {agent}.");
    }
    // The same pick as [`use_account`]'s, so what is checked is what gets turned on.
    let Some((profile, inc)) = newest(store, &view, &canon, connector) else {
        bail!("Connect your {app} first, then turn it on for {agent}.");
    };
    let Some(key) = guest::current_fp(store) else {
        bail!("{app} isn't set up yet. The owner needs to set it up first.");
    };
    let slot = guest::read_slot(store, &profile, &inc)?.filter(|s| s.key_fp.is_empty() || s.key_fp == key);
    let Some(slot) = slot else {
        bail!("Your {app} sign-in no longer works here. Disconnect it and connect it again.");
    };
    let seen = guest::seen(store, &slot.account_id, &slot.key_fp).await.map_err(|e| {
        tracing::warn!(error = format!("{e:#}"), "couldn't check a guest's account before turning it on");
        anyhow!("Kith couldn't check your {app} just now. Try again in a moment.")
    })?;
    if !seen.is_some_and(|s| s.status == "active" && s.read_only) {
        bail!("Your {app} is signed out. Connect it again.");
    }
    sync_apps(store, core).await?;
    if !super::mirror::guest_ready(connector) {
        bail!(
            "{app} can't be used by agents on this computer yet. Ask the person who shared {agent} with you to check it."
        );
    }
    Ok(())
}

fn profile_known(view: &Value, profile: &str) -> bool {
    view["profiles"].get(profile).is_some()
}

/// Steps 2 and 3 of a disconnect for a profile the core has marked closing: the token, the slot, the drop. Safe to repeat.
async fn close(store: &Store, core: &impl OwnCore, profile: &str) -> Result<()> {
    let view = core.view().await?;
    let Some(inc) = view["closing_profiles"][profile].as_str().map(str::to_owned) else {
        // No mark: the drop already ended it (or it was never closing, which is not ours to end).
        return Ok(());
    };
    if let Some(slot) = guest::read_slot(store, profile, &inc)? {
        let revoke = !consent_in_use(store, &view, profile, &slot).await;
        guest::delete_account_fp(store, &slot.account_id, &slot.key_fp, revoke).await?;
        guest::remove_slot(store, profile, &inc)?;
    }
    match core.write("people.secretDrop", json!({"profile": profile, "inc": inc})).await {
        Ok(_) => Ok(()),
        // Dropped by a pass that ran at the same time.
        Err(e) if refused(&e) && core.view().await?["closing_profiles"].get(profile).is_none() => Ok(()),
        Err(e) => Err(e),
    }
}

/// Whether another live account of the same person and app may hang on the same Google consent as `profile`: revoking one
/// token takes the consent with it, so a replaced account is then deleted without revoking. Only two emails that are both
/// known and differ say otherwise.
async fn consent_in_use(store: &Store, view: &Value, profile: &str, slot: &Slot) -> bool {
    let (Some(person), Some((connector, _))) = (view["profiles"][profile]["person"].as_str(), profile.split_once('/'))
    else {
        return false;
    };
    let others = own_profiles(view, person, connector);
    if others.is_empty() {
        return false;
    }
    let mine = email_of(store, slot).await;
    for (other, inc) in others {
        let Ok(Some(theirs)) = guest::read_slot(store, &other, &inc) else { return true };
        let theirs = email_of(store, &theirs).await;
        let apart = mine.as_deref().zip(theirs.as_deref()).is_some_and(|(a, b)| !a.eq_ignore_ascii_case(b));
        if !apart {
            return true;
        }
    }
    false
}

async fn email_of(store: &Store, slot: &Slot) -> Option<String> {
    let seen = guest::seen(store, &slot.account_id, &slot.key_fp).await.ok().flatten()?;
    seen.email.filter(|e| e.contains('@'))
}

/// Finishes every closing guest profile (level-triggered, like `removal::settle_owed`): run on every pass that looks at
/// accounts. The first failure is the error; the marks stay and the next pass tries again.
pub async fn settle_closing(store: &Store, core: &impl OwnCore) -> Result<()> {
    let view = core.view().await?;
    let closing: Vec<String> = view["closing_profiles"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(p, _)| p.clone())
        .filter(|p| {
            p.starts_with(super::composio::PREFIX) && view["profiles"][p.as_str()]["by_person"].as_bool() == Some(true)
        })
        .collect();
    let mut first = None;
    for profile in closing {
        if let Err(e) = close(store, core, &profile).await {
            tracing::warn!(error = format!("{e:#}"), "couldn't finish deleting a guest's account");
            first.get_or_insert(e);
        }
    }
    first.map_or(Ok(()), Err)
}

/// `myAccountUse`: one agent uses (or stops using) the caller's own account of `connector`. The row's revision is read from
/// `agent@<canonical id>` and, when a rename moved it between the read and the write, read again once.
pub async fn use_account(
    store: &Store,
    core: &impl OwnCore,
    first: &str,
    agent: &str,
    connector: &str,
    on: bool,
) -> Result<()> {
    let mut last = None;
    for _ in 0..2 {
        let view = core.view().await?;
        let canon = crate::market::access::canonical(&view, first);
        let key = format!("{agent}@{canon}");
        let done = if on {
            let (profile, _) = newest(store, &view, &canon, connector)
                .ok_or_else(|| anyhow!("connect your account first, then turn it on for {agent}"))?;
            let rev = view["grant_revs"][key.as_str()][connector].as_u64().unwrap_or(0);
            let _w = AUTH_WRITES.lock().await;
            core.write(
                "people.ownAccountUse",
                json!({"agent": agent, "person": canon, "profile": profile, "ifRev": rev}),
            )
            .await
        } else {
            let _w = AUTH_WRITES.lock().await;
            core.write("people.ownAccountUnuse", json!({"agent": agent, "person": canon, "service": connector})).await
        };
        match done {
            Ok(_) => return Ok(()),
            Err(e) if refused(&e) && format!("{e}").contains("changed while this ran") => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap_or_else(|| anyhow!("the account changed while this ran; try again")))
}

/// Every guest account (a profile a person made of a Composio app, live or closing): its name and its person.
fn guest_profiles(view: &Value, connector: Option<&str>) -> Vec<(String, String)> {
    view["profiles"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(name, p)| {
            p["by_person"].as_bool() == Some(true)
                && name.starts_with(super::composio::PREFIX)
                && connector.is_none_or(|c| name.starts_with(&format!("{c}/")))
        })
        .filter_map(|(name, p)| Some((name.clone(), p["person"].as_str()?.to_owned())))
        .collect()
}

/// Closes every live guest account whose sign-in was made under a key that is not the one in use (level-triggered: a key
/// change that found the core down, or a start that straddled it, is caught by the next pass).
async fn close_stale(store: &Store, core: &impl OwnCore) -> Result<()> {
    let view = core.view().await?;
    let now = guest::current_fp(store);
    let mut first = None;
    for (profile, person) in guest_profiles(&view, None) {
        if view["closing_profiles"].get(profile.as_str()).is_some() {
            continue;
        }
        let Some(inc) = view["profile_incs"][profile.as_str()].as_str() else { continue };
        let Some(slot) = guest::read_slot(store, &profile, inc)? else { continue };
        if !slot.key_fp.is_empty()
            && now.as_deref() != Some(slot.key_fp.as_str())
            && let Err(e) = disconnect(store, core, &person, &profile).await
        {
            first.get_or_insert(e);
        }
    }
    first.map_or(Ok(()), Err)
}

/// An End (the contact ended by Remove or a leave, the last membership gone, a forget): the person's own accounts are
/// deleted whatever happens to the rest of them, and no undo brings them back (plan section 6). Core writes only, so a
/// caller that holds `AUTH_WRITES` (`forget_whole`) can run it: every switch of theirs goes off (the rows go with it), and
/// every own account of theirs under any id they went by is marked closing with its rows dropped. The tokens are then
/// deleted by [`settle_closing`], which every pass runs. Safe to repeat: a second run finds nothing to do.
pub async fn end_marks(core: &impl OwnCore, person: &str) -> Result<()> {
    let view = core.view().await?;
    let (canon, agents, profiles) = owed_ending(&view, person);
    for agent in agents {
        core.write("people.ownAccounts", json!({"agent": agent, "person": canon, "off": true})).await?;
    }
    for (profile, who) in profiles {
        core.write("people.ownAccountDisconnect", json!({"person": who, "profile": profile})).await?;
    }
    Ok(())
}

/// What an End of `person` still has to do in this view: their id now, the agents whose switch for them is on, and their
/// own accounts (under any id they went by) not yet marked closing. All empty: nothing is left to end.
fn owed_ending(view: &Value, person: &str) -> (String, Vec<String>, Vec<(String, String)>) {
    // The person as the core has them now (their current id and every id they went by); an id the core no longer has is
    // only itself, and the profiles that carry it are still theirs.
    let canon = crate::market::access::canonical(view, person);
    let mut ids = vec![canon.clone(), person.to_owned()];
    if let Some(was) = view["people"][canon.as_str()]["was"].as_array() {
        ids.extend(was.iter().filter_map(Value::as_str).map(str::to_owned));
    }
    let agents: Vec<String> = view["members"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, rows)| rows.get(canon.as_str()).is_some_and(|r| r["own_accounts"].as_bool() == Some(true)))
        .map(|(a, _)| a.clone())
        .collect();
    let profiles = guest_profiles(view, None)
        .into_iter()
        .filter(|(profile, who)| ids.contains(who) && view["closing_profiles"].get(profile.as_str()).is_none())
        .collect();
    (canon, agents, profiles)
}

/// An ended person's failed sign-ins are forgotten, under every id they went by (their first is one of them).
fn forget_failed(store: &Store, view: &Value, person: &str) -> Result<()> {
    let canon = crate::market::access::canonical(view, person);
    let was = view["people"][canon.as_str()]["was"].as_array().into_iter().flatten().filter_map(Value::as_str);
    for id in was.chain([canon.as_str(), person]) {
        for connector in guest::failed_of(store, id) {
            guest::clear_failed(store, id, &connector)?;
        }
    }
    Ok(())
}

/// [`end_marks`] under the write lock, then the deletes it owes.
pub async fn end_person(store: &Store, core: &impl OwnCore, person: &str) -> Result<()> {
    {
        let _w = AUTH_WRITES.lock().await;
        forget_failed(store, &core.view().await?, person)?;
        end_marks(core, person).await?;
    }
    settle_closing(store, core).await
}

/// Every person whose contact has ended is ended here, on every pass (level-triggered): a Remove, a leave from either
/// side and a cloud removal all end the contact, and a pause does not. So is anyone with an own account and no membership
/// here at all (live or set aside), which an `end_access` that failed leaves behind while their contact is still live or
/// has no row. The view is read once; the write lock is taken only for a person who still has something to end.
async fn settle_ended(store: &Store, core: &impl OwnCore) -> Result<()> {
    let view = core.view().await?;
    let joined = store.membership_people()?;
    let mut people = store.ended_people()?;
    for (profile, who) in guest_profiles(&view, None) {
        if view["closing_profiles"].get(profile.as_str()).is_some() {
            continue;
        }
        let canon = crate::market::access::canonical(&view, &who);
        let mut ids = vec![canon.clone(), who.clone()];
        if let Some(was) = view["people"][canon.as_str()]["was"].as_array() {
            ids.extend(was.iter().filter_map(Value::as_str).map(str::to_owned));
        }
        if !ids.iter().any(|i| joined.contains(i)) {
            people.push(canon);
        }
    }
    people.sort();
    people.dedup();
    let mut first = None;
    for person in people {
        if let Err(e) = forget_failed(store, &view, &person) {
            first.get_or_insert(e);
        }
        let (_, agents, profiles) = owed_ending(&view, &person);
        if agents.is_empty() && profiles.is_empty() {
            continue;
        }
        if let Err(e) = end_person(store, core, &person).await {
            tracing::warn!(error = format!("{e:#}"), person, "couldn't end an ended person's own accounts yet");
            first.get_or_insert(e);
        }
    }
    first.map_or(Ok(()), Err)
}

/// One pass runs at a time: a second asks (the status poll, the loop) find one underway and leave it to finish.
static PASS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// One pass over every guest, whether or not any of them calls in (a removed person can't): owed deletes, every closing
/// profile, every open sign-in. Level-triggered like `removal::settle_owed`; the first failure is the error and the marks
/// stay for the next pass. Each debt is paid with the key it was made under, so this needs no key in use for the old ones.
pub async fn settle_all(store: &Store, core: &impl OwnCore) -> Result<()> {
    if !store.vault.is_open() {
        return Ok(());
    }
    let Ok(_one) = PASS.try_lock() else { return Ok(()) };
    let mut first = None;
    let mut note = |r: Result<()>| {
        if let Err(e) = r {
            first.get_or_insert(e);
        }
    };
    note(guest::settle_owed(store).await);
    note(settle_ended(store, core).await);
    note(settle_closing(store, core).await);
    for p in guest::all_pendings(store) {
        note(finish(store, core, &p).await.map(drop));
    }
    note(close_stale(store, core).await);
    note(settle_replaced(store, core).await);
    // Last, so the list is read from the tables as this pass leaves them.
    note(sync_apps(store, core).await);
    if first.is_none() {
        // Keys kept only for what is owed under them go once nothing names them: no debt, no open sign-in, no guest account
        // (live or closing). Under the lock a start takes, so one that keeps its key and then writes its row is not cut.
        let _w = AUTH_WRITES.lock().await;
        let view = core.view().await?;
        // A row that can't be read may name any key: then nothing is dropped this pass (and it is said).
        let counted = (|| -> Result<(Vec<Slot>, Vec<Pending>)> {
            let mut slots = Vec::new();
            for (profile, _) in guest_profiles(&view, None) {
                let inc = view["profile_incs"][profile.as_str()]
                    .as_str()
                    .ok_or_else(|| anyhow!("{profile} has no incarnation to find its sign-in by"))?;
                slots.extend(guest::read_slot(store, &profile, inc)?);
            }
            Ok((slots, guest::all_pendings_strict(store)?))
        })();
        match counted.and_then(|(slots, pendings)| guest::prune_retired(store, &slots, &pendings)) {
            Ok(()) => {}
            Err(e) => tracing::warn!(error = format!("{e:#}"), "kept Composio keys are all kept: a row can't be read"),
        }
    }
    first.map_or(Ok(()), Err)
}

/// How often the host looks, besides at its start.
const SWEEP_EVERY: std::time::Duration = std::time::Duration::from_secs(60);

/// The host's loop: [`settle_all`] at start and every minute.
pub async fn sweep_loop(hub: std::sync::Arc<crate::hub::Hub>) {
    loop {
        if let Err(e) = settle_all(&hub.store, &RealCore).await {
            tracing::debug!(error = format!("{e:#}"), "guest accounts: a pass left something for the next");
        }
        tokio::time::sleep(SWEEP_EVERY).await;
    }
}

/// Owes the account of every open sign-in (of `connector`, or all) and drops the rows, under the lock a finish takes.
pub async fn owe_pendings(store: &Store, connector: Option<&str>) {
    let _w = AUTH_WRITES.lock().await;
    for p in guest::all_pendings(store) {
        if connector.is_some_and(|c| c != p.connector) {
            continue;
        }
        let owed = guest::owe_delete(store, &p.account_id, &p.key_fp);
        match owed.and_then(|()| guest::end_failed(store, &p)) {
            Ok(()) => {}
            Err(e) => tracing::warn!(error = format!("{e:#}"), "couldn't owe an open guest sign-in"),
        }
    }
}

/// Closes the guests' profiles of `connector` (all of them with `None`) and owes their open sign-ins, before the app or the
/// key they sit under goes: each profile is marked closing in the core (nothing is granted on it any more) and its account
/// is deleted now or by the sweep. Never blocks the owner; what can't be done now stays a mark or a debt.
pub async fn close_guests(store: &Store, core: &impl OwnCore, connector: Option<&str>) {
    owe_pendings(store, connector).await;
    let Ok(view) = core.view().await else { return };
    let mine = guest_profiles(&view, connector);
    for (profile, person) in mine {
        if let Err(e) = disconnect(store, core, &person, &profile).await {
            tracing::warn!(error = format!("{e:#}"), "couldn't close a guest's account first; the sweep will");
        }
    }
}

/// The owner changed or forgot the Composio key (the old one was kept first, `guest::stash_current_key`): everything made
/// under it is closed or owed, paid now if it can be. What this cannot do now (the core is down) the sweep does: it closes
/// any account whose key is not the one in use, and the old key is kept while anything names it.
pub async fn retire_key(store: &Store, core: &impl OwnCore) {
    close_guests(store, core, None).await;
    if let Err(e) = settle_all(store, core).await {
        tracing::warn!(error = format!("{e:#}"), "guest accounts are still owed a delete under the old key");
    }
}

/// Runs `change` (the owner's key change at the Composio setup) with the guests' accounts looked after around it: the key in
/// use is kept before, and again once the change worked (a sweep may have dropped the first copy meanwhile, and a sign-in
/// may have started under that key), and only then are the guests closed and owed. This holds when the change fails after
/// the new key was saved; one that fails with the key unchanged closes nothing.
pub async fn around_key_change<T>(
    store: &Store,
    core: &impl OwnCore,
    new_key: &str,
    change: impl Future<Output = Result<T>>,
) -> Result<T> {
    let changing = guest::key_changes(store, new_key);
    let old = guest::current_key(store).filter(|_| changing);
    if old.is_some() {
        guest::stash_current_key(store)?;
    }
    let out = change.await;
    // Whatever the change returned: the new key may already be saved (it can fail after, on the first read with it), so what
    // counts is the key in use now. If it is no longer the old one, the old one is kept again and the guests are closed.
    if let Some(old) = old
        && guest::current_fp(store).as_deref() != Some(guest::key_fp(&old).as_str())
    {
        if let Err(e) = guest::stash_key(store, &old) {
            tracing::warn!(error = format!("{e:#}"), "couldn't keep the old Composio key again; the early copy stands");
        }
        retire_key(store, core).await;
    }
    out
}
