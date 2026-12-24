//! The owner's switch "may have routines" on a person's share (design 2026-12-23-guest-routines): `guestRoutines` reads it,
//! with how many routines the person keeps under that share, and `setGuestRoutines` turns it. The switch and the routines
//! are the core's (`people.routines`, `schedule.jobs`); the owner is told a number, never a task, a name or a time.
//!
//! A read that fails means "no switch here", never "off": authority not yet the core's, or a core without the switch
//! (its `schedule.jobs` row has no `caller`, so the call is refused as a mismatch and never answered with the owner's
//! own listing). A count the core can't give for one share is left out of that share, never sent as 0: the app asks
//! before it ends routines for good.
//!
//! No event goes out for a change, as none does for `setGuestAccounts`: an app reads again when it shows the switch.

use super::authority::{CoreDown, CoreRefused, owner_call};
use super::devices::{Caller, NotAllowed, Principal, principal};
use super::{UserError, plain, str_arg};
use crate::hub::Hub;
use crate::market::access::{canonical, cut_off};
use anyhow::{Result, anyhow};
use kith_kernel::paths::Paths;
use serde_json::{Value, json};
use std::ops::ControlFlow;

pub(super) async fn call(hub: &Hub, caller: &Caller, method: &str, b: Value) -> Result<ControlFlow<Value, Value>> {
    if !matches!(method, "guestRoutines" | "setGuestRoutines") {
        return Ok(ControlFlow::Continue(b));
    }
    if !matches!(principal(&hub.store, caller), Principal::Owner) {
        return Err(NotAllowed("This isn't available to this account.".to_owned()).into());
    }
    Ok(ControlFlow::Break(if method == "guestRoutines" {
        read(b["agent"].as_str(), b["person"].as_str()).await?
    } else {
        let on = b["on"].as_bool().ok_or_else(|| anyhow!("`on` is required"))?;
        set(str_arg(&b, "agent")?, str_arg(&b, "person")?, on).await?
    }))
}

const NOT_ON: &str = "Couldn't turn this on. Try again.";
const NOT_OFF: &str = "Couldn't turn this off. The routines are still on. Try again.";

/// The tables from the core itself, which refuses while auth.json is still the truth: the switch exists only there.
async fn tables() -> Result<Value> {
    Ok(owner_call("people.secretsView", json!({"viaSwitch": true}), true).await?["auth"].take())
}

/// The shares a person holds in their own name: (agent, person, switch on). No owner, bot, everyone row or anyone cut off.
fn listed(view: &Value, agent: Option<&str>, person: Option<&str>) -> Vec<(String, String, bool)> {
    let person = person.map(|p| canonical(view, p));
    let mut out = Vec::new();
    for (name, rows) in view["members"].as_object().into_iter().flatten() {
        if agent.is_some_and(|a| a != name) {
            continue;
        }
        for (who, row) in rows.as_object().into_iter().flatten() {
            let p = &view["people"][who.as_str()];
            if who == "*"
                || !row.is_object()
                || !p.is_object()
                || person.as_ref().is_some_and(|x| x != who)
                || p["owner"].as_bool() == Some(true)
                || p["bot_of"].is_string()
                || cut_off(view, who)
            {
                continue;
            }
            out.push((name.clone(), who.clone(), row["routines"].as_bool() == Some(true)));
        }
    }
    out
}

/// The daemon's folders. A `schedule.*` row takes no view of the caller's (no home, kernel or env), so `owner_call`,
/// which adds one, is not the way to it.
fn folders() -> Paths {
    #[cfg(test)]
    if let Some(c) = super::authority::TEST_CORE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
        return c.folders.clone();
    }
    crate::core_front::process_folders()
}

/// How many routines `person` keeps under their share of `agent`, switch on or off. `None`: the core would not say
/// (the agent's folder is away, a jobs.json can't be read). A core that can't be asked at all is an error.
async fn kept(agent: &str, person: &str) -> Result<Option<usize>> {
    let folders = folders();
    let params = json!({"agent": agent, "caller": {"person": person}});
    let answer =
        tokio::task::spawn_blocking(move || crate::core_front::call_owner(&folders, "schedule.jobs", &params, true))
            .await
            .map_err(|e| anyhow!(CoreDown(e.to_string())))?;
    match answer {
        crate::core_front::Answer::Done(said) => Ok(said["jobs"].as_array().map(Vec::len)),
        crate::core_front::Answer::Refused(said) => {
            tracing::warn!(error = %said, "couldn't count a person's routines");
            Ok(None)
        }
        crate::core_front::Answer::Down { why, .. } => Err(anyhow!(CoreDown(why))),
    }
}

fn row(agent: &str, person: &str, on: bool, kept: Option<usize>) -> Value {
    let mut row = json!({"agent": agent, "person": person, "on": on});
    if let Some(n) = kept {
        row["kept"] = n.into();
    }
    row
}

async fn read(agent: Option<&str>, person: Option<&str>) -> Result<Value> {
    let shares = listed(&tables().await?, agent, person);
    // With no share to count, a core without the switch would answer an empty list and the app would offer it: ask once
    // for a pair that can't exist. Only whether the core understands the call matters.
    if shares.is_empty() {
        kept("-", "-").await?;
    }
    let mut out = Vec::new();
    for (agent, who, on) in shares {
        let n = kept(&agent, &who).await?;
        out.push(row(&agent, &who, on, n));
    }
    Ok(json!({"shares": out}))
}

/// The core's refusal as the sentence for the way the switch was going. Its own words name ids and its rules, and go to
/// the log. Any other error passes as it is: a lost connection may have made the change.
pub(super) fn not_turned(e: anyhow::Error, on: bool) -> anyhow::Error {
    if !e.is::<CoreRefused>() {
        return e;
    }
    tracing::warn!(error = format!("{e:#}"), "the core refused the routines switch");
    e.context(plain::Plain(if on { NOT_ON } else { NOT_OFF }))
}

async fn set(agent: &str, person: &str, on: bool) -> Result<Value> {
    let (who, on) = {
        let _w = crate::api::people::AUTH_WRITES.lock().await;
        let Some((_, who, _)) = listed(&tables().await?, Some(agent), Some(person)).pop() else {
            return Err(UserError(format!("{agent} isn't shared with them.")).into());
        };
        let mut params = json!({"agent": agent, "person": who, "viaSwitch": true});
        if !on {
            params["off"] = true.into();
        }
        let said = owner_call("people.routines", params, false).await.map_err(|e| not_turned(e, on))?;
        (who, said["routines"].as_bool().unwrap_or(on))
    };
    // The change is made: a count that can't be had now is left out, never a failed change.
    let n = kept(agent, &who).await.unwrap_or_else(|e| {
        tracing::warn!(error = format!("{e:#}"), "couldn't count a person's routines after the switch");
        None
    });
    Ok(row(agent, &who, on, n))
}
