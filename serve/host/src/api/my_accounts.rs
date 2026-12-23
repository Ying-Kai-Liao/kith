//! A guest's own accounts (docs/plans/guest-own-connectors.md section 7, P2): the four member methods `myAccounts`,
//! `myAccountConnect`, `myAccountUse`, `myAccountDisconnect`, and the owner's `guestAccounts` / `setGuestAccounts`.
//!
//! The member methods break I1 on purpose (an invited person writes to the owner's authority), so each is narrow: none
//! takes a person or a profile, the person is always the caller's (their first id, from their own device, then the id the
//! core knows them by now), an agent is only one shared with them (the core checks it in the write), and a profile is only
//! one they connected (the core checks `by_person`). Nothing here names another person's profile, an unshared agent or a
//! room. The guest's email is in their own `myAccounts` reply alone: the owner's reads carry service names only.

use super::devices::{Caller, NotAllowed, Principal, principal};
use super::str_arg;
use crate::hub::Hub;
use crate::market::access::{canonical, cut_off};
use crate::market::composio::guest::{self, Pending};
use crate::market::own_accounts::{self, Finish, OwnCore, RealCore};
use crate::remote::core_revokes::held;
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::ops::ControlFlow;
use std::sync::Arc;

pub(super) async fn call(hub: &Arc<Hub>, caller: &Caller, method: &str, b: Value) -> Result<ControlFlow<Value, Value>> {
    // Only a person's own device is asked: the guard let it through, and nobody else has these methods.
    let member = || match principal(&hub.store, caller) {
        Principal::Member(person) => Ok(person),
        _ => Err(NotAllowed("This isn't available to this account.".to_owned())),
    };
    let owner = || match principal(&hub.store, caller) {
        Principal::Owner => Ok(()),
        _ => Err(NotAllowed("This isn't available to this account.".to_owned())),
    };
    let core = RealCore;
    // What a guest reads of a failure is a sentence written for them; the chain goes to the log (never a key or an email).
    let say = |e: anyhow::Error| {
        if e.is::<NotAllowed>() {
            return e;
        }
        tracing::warn!(method, error = format!("{e:#}"), "a guest's own-accounts call failed");
        anyhow!(super::UserError(format!("{e:#}")))
    };
    Ok(ControlFlow::Break(match method {
        "myAccounts" => my_accounts(hub, &core, &member()?).await.map_err(say)?,
        "myAccountConnect" => {
            my_account_connect(hub, &core, &member()?, str_arg(&b, "connector")?).await.map_err(say)?
        }
        "myAccountUse" => {
            let on = b["on"].as_bool().ok_or_else(|| anyhow!("`on` is required"))?;
            let person = member()?;
            let (agent, connector) = (str_arg(&b, "agent")?, str_arg(&b, "connector")?);
            async {
                word(agent)?;
                guest::toolkit_of(connector)?;
                let first = first_of(&person).await?;
                if on {
                    own_accounts::ready_for_use(&hub.store, &core, &first, agent, connector).await?;
                }
                own_accounts::use_account(&core, &first, agent, connector, on).await?;
                Ok(json!({"ok": true}))
            }
            .await
            .map_err(say)?
        }
        "myAccountDisconnect" => {
            my_account_disconnect(hub, &core, &member()?, str_arg(&b, "connector")?).await.map_err(say)?
        }
        "guestAccounts" => {
            owner()?;
            guest_accounts(&core.view().await?, b["agent"].as_str(), b["person"].as_str())
        }
        "setGuestAccounts" => {
            owner()?;
            set_guest_accounts(&core, str_arg(&b, "agent")?, str_arg(&b, "person")?, b["on"].as_bool().unwrap_or(false))
                .await?
        }
        _ => return Ok(ControlFlow::Continue(b)),
    }))
}

/// An agent name as the tables hold it: one word, no `@`.
fn word(s: &str) -> Result<()> {
    let ok =
        !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if ok { Ok(()) } else { bail!("That isn't an agent.") }
}

/// The caller's first id: the start every sign-in of theirs is bound to. A core that can't say is a refusal, not a guess.
async fn first_of(person: &str) -> Result<String> {
    Ok(held(person).await.map_err(|e| e.context("This computer couldn't check who you are; try again."))?.first)
}

fn truthy(v: &Value) -> bool {
    v.as_bool() == Some(true)
}

/// The agents shared with `canon` and whether the owner's switch is on for each, from the core's tables.
fn shares(view: &Value, canon: &str) -> Vec<(String, bool)> {
    view["members"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, rows)| rows[canon].is_object())
        .map(|(agent, rows)| (agent.clone(), truthy(&rows[canon]["own_accounts"])))
        .collect()
}

/// Tidy a connector id for the app: `composio-googledrive` -> `Google Drive`-ish. The apps know better names by `connector`.
fn name_of(connector: &str) -> String {
    crate::market::composio::title_case(connector.strip_prefix(crate::market::composio::PREFIX).unwrap_or(connector))
}

/// The state words of the contract, from Composio's status.
fn state_of(status: &str) -> &'static str {
    match status {
        "active" => "connected",
        "initiated" | "initializing" => "connecting",
        "expired" | "inactive" => "signedOut",
        _ => "failed",
    }
}

async fn my_accounts(hub: &Hub, core: &impl OwnCore, person: &str) -> Result<Value> {
    let first = first_of(person).await?;
    // Level-triggered work first: a closing account is finished, an open sign-in that completed is finished.
    if let Err(e) = own_accounts::settle_closing(&hub.store, core).await {
        tracing::warn!(error = format!("{e:#}"), "couldn't finish deleting a guest's account");
    }
    let mut open: Vec<Pending> = Vec::new();
    for p in guest::pendings_of(&hub.store, &first) {
        match own_accounts::finish(&hub.store, core, &p).await {
            Ok(Finish::Open) => open.push(p),
            Ok(_) => {}
            Err(e) => {
                tracing::warn!(error = format!("{e:#}"), "couldn't look at a guest's sign-in");
                open.push(p);
            }
        }
    }
    let view = core.view().await?;
    let canon = canonical(&view, &first);
    if cut_off(&view, &canon) {
        bail!("This isn't available to this account.");
    }
    let shared = shares(&view, &canon);
    let mut accounts = Vec::new();
    let mut have_any = false;
    let mut connectors: Vec<String> = view["profiles"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, p)| truthy(&p["by_person"]) && p["person"].as_str() == Some(canon.as_str()))
        .filter_map(|(name, _)| name.split_once('/').map(|(c, _)| c.to_owned()))
        .collect();
    connectors.sort();
    connectors.dedup();
    for connector in connectors {
        let Some((profile, inc)) = own_accounts::own_profiles(&view, &canon, &connector).pop() else { continue };
        have_any = true;
        let slot = guest::read_slot(&hub.store, &profile, &inc).ok().flatten();
        let seen = match &slot {
            Some(s) => guest::seen(&hub.store, &s.account_id, &s.key_fp).await.ok().flatten(),
            None => None,
        };
        let used_by: Vec<String> = shared
            .iter()
            .filter(|(agent, _)| match &view["grants"][format!("{agent}@{canon}").as_str()][connector.as_str()] {
                Value::String(s) => *s == profile,
                Value::Array(a) => a.iter().any(|x| x.as_str() == Some(profile.as_str())),
                _ => false,
            })
            .map(|(agent, _)| agent.clone())
            .collect();
        let mut row = json!({
            "connector": connector, "name": name_of(&connector),
            "state": seen.as_ref().map_or("failed", |s| state_of(&s.status)),
            "usedBy": used_by,
        });
        if let Some(email) = seen.and_then(|s| s.email) {
            row["email"] = email.into();
        }
        accounts.push(row);
    }
    for p in open {
        if !accounts.iter().any(|a| a["connector"] == p.connector.as_str()) {
            accounts.push(
                json!({"connector": p.connector, "name": name_of(&p.connector), "state": "connecting", "usedBy": []}),
            );
        }
    }
    // Hidden until the owner allows it on a share; once they do, or while the guest still has an account, the agents show
    // with the switch as it is ("turned off" is a state the app can name).
    let agents: Vec<Value> = shared
        .into_iter()
        .filter(|(_, allowed)| *allowed || have_any)
        .map(|(agent, allowed)| json!({"agent": agent, "allowed": allowed}))
        .collect();
    Ok(json!({"accounts": accounts, "agents": agents}))
}

async fn my_account_connect(hub: &Hub, core: &impl OwnCore, person: &str, connector: &str) -> Result<Value> {
    guest::toolkit_of(connector)?;
    let first = first_of(person).await?;
    let view = core.view().await?;
    let canon = canonical(&view, &first);
    if cut_off(&view, &canon) {
        bail!("This isn't available to this account.");
    }
    if !shares(&view, &canon).iter().any(|(_, allowed)| *allowed) {
        bail!("The owner hasn't allowed own accounts on any agent shared with you.");
    }
    let (_, url) = guest::start(&hub.store, &first, connector).await?;
    Ok(json!({"connector": connector, "url": url}))
}

async fn my_account_disconnect(hub: &Hub, core: &impl OwnCore, person: &str, connector: &str) -> Result<Value> {
    guest::toolkit_of(connector)?;
    let first = first_of(person).await?;
    // An unfinished sign-in goes first, under the lock a finish takes: a finish that began earlier has made its profile
    // before this runs (the view below sees it), and one that begins later finds no row and makes nothing. Its account is
    // owed a delete before the row goes.
    let dropped = {
        let _w = crate::api::people::AUTH_WRITES.lock().await;
        let p = guest::read_pending(&hub.store, &first, connector)?;
        if let Some(p) = &p {
            guest::owe_delete(&hub.store, &p.account_id, &p.key_fp)?;
            guest::drop_pending(&hub.store, p)?;
        }
        p
    };
    if let Some(p) = dropped
        && let Err(e) = guest::pay_owed(&hub.store, &p.account_id).await
    {
        tracing::warn!(error = format!("{e:#}"), "couldn't delete an unfinished guest sign-in yet; it is owed");
    }
    let view = core.view().await?;
    let canon = canonical(&view, &first);
    for (profile, _) in own_accounts::own_profiles(&view, &canon, connector) {
        own_accounts::disconnect(&hub.store, core, &canon, &profile).await?;
    }
    // A mark a crash left (this person's or anyone's) is paid on the way out.
    own_accounts::settle_closing(&hub.store, core).await?;
    Ok(json!({"ok": true}))
}

/// The owner's read: each share and its switch, with the apps the guest chose (service names, never an email).
pub fn guest_accounts(view: &Value, agent: Option<&str>, person: Option<&str>) -> Value {
    let mut out = Vec::new();
    for (name, rows) in view["members"].as_object().into_iter().flatten() {
        if agent.is_some_and(|a| a != name) {
            continue;
        }
        for (who, row) in rows.as_object().into_iter().flatten() {
            let p = &view["people"][who.as_str()];
            if !row.is_object()
                || person.is_some_and(|x| canonical(view, x) != *who)
                || truthy(&p["owner"])
                || p["bot_of"].is_string()
            {
                continue;
            }
            let mut services: Vec<String> = view["grants"][format!("{name}@{who}").as_str()]
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(_, v)| {
                    let own = |s: &str| truthy(&view["profiles"][s]["by_person"]);
                    match v {
                        Value::String(s) => own(s),
                        Value::Array(a) => a.iter().filter_map(Value::as_str).any(own),
                        _ => false,
                    }
                })
                .map(|(svc, _)| svc.clone())
                .collect();
            services.sort();
            out.push(json!({"agent": name, "person": who, "ownAccounts": truthy(&row["own_accounts"]), "services": services}));
        }
    }
    json!({"shares": out})
}

async fn set_guest_accounts(core: &impl OwnCore, agent: &str, person: &str, on: bool) -> Result<Value> {
    word(agent)?;
    let said = {
        let _w = crate::api::people::AUTH_WRITES.lock().await;
        let mut params = json!({"agent": agent, "person": person});
        if !on {
            params["off"] = true.into();
        }
        core.write("people.ownAccounts", params).await?
    };
    Ok(json!({
        "person": said["person"].as_str().unwrap_or(person),
        "ownAccounts": said["ownAccounts"].as_bool().unwrap_or(on),
        "dropped": said["dropped"].as_i64().unwrap_or(0),
    }))
}
