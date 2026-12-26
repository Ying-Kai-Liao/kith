//! Taking back what an invite made: a `createInvite` that failed, and an invite that was never used, once the owner
//! cancels it or it runs out. One implementation ([`Undo::take_back`]) for all. What is taken back is what
//! `store::invite_made` recorded; an invite with no record (made before there was one, or a share's card) takes nothing
//! back.

use super::people::{AUTH_WRITES, auth_bin, enforce_person_access, resync_each};
use super::roles;
use crate::hub::Hub;
use crate::remote::cloud;
use crate::store::{Invite, InviteMade, now_ms};
use anyhow::{Context, Result};
use kith_wire::cloud::{InviteState, path};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

/// How long past its end an invite is left alone: this computer's clock and the cloud's need not agree.
const EXPIRED_MARGIN_MS: i64 = 60 * 60 * 1000;

/// One cancel at a time, from the store's mark to the take-back: a repeat that lands while the first one waits for the
/// cloud must not take back before the cloud has said whether the invite was already accepted.
static CANCELS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// What an invite made, to put back.
#[derive(Default)]
pub(super) struct Undo {
    pub person: Option<String>,
    /// `(person, agent)`: grants the person did not have before.
    pub agents: Vec<(String, String)>,
    pub invite: Option<String>,
}

struct TakenBack {
    /// The people whose copy the mirror changed: resynced once the lock is let go of.
    changed: Vec<String>,
    /// Agents that were to go and are still held: kith-auth or the core didn't take the change.
    kept: Vec<String>,
}

impl Undo {
    /// A failed create: its invite row goes, then what it made. Run under `AUTH_WRITES`. Returns the people whose copy
    /// the mirror changed: the caller resyncs them once it lets go of the lock.
    pub(super) async fn run(self, hub: &Hub, bin: &Path) -> Vec<String> {
        if let Some(i) = &self.invite {
            hub.store.delete_invite(i).ok();
        }
        // Unreadable invites read as none: what this made goes (default-deny).
        let invites = hub.store.invites().unwrap_or_default();
        self.take_back(hub, bin, &invites).await.changed
    }

    /// Run under `AUTH_WRITES`. The lock was let go since the grants were made, so another invite may have come to rely
    /// on what this one made: an agent another open, unexpired, unrevoked invite of the person offers stays granted, and
    /// a person with another open or used invite stays (S7). That invite takes the claim over, so that cancelling it
    /// later takes it back. Nothing else keeps a grant. Not a used invite: its row keeps the agents it offered after the
    /// owner takes one away. Not the host's mirror either: kith-auth holds this invite's grant during the cloud post, so
    /// any refresh in that window copies it into the mirror, and trusting the mirror would keep a grant from an invite
    /// that never went out. An owner who granted the agent meanwhile grants it again (default-deny).
    async fn take_back(&self, hub: &Hub, bin: &Path, invites: &[Invite]) -> TakenBack {
        let now = now_ms();
        let others: Vec<&Invite> = invites
            .iter()
            .filter(|i| self.invite.as_ref() != Some(&i.invite_id))
            .filter(|i| i.revoked_at.is_none() && (i.used_at.is_some() || i.expires_at > now))
            .collect();
        // The one that lasts longest of the person's open invites (that offer `agent`, when one is named).
        let relying = |person: &str, agent: Option<&str>| {
            others
                .iter()
                .filter(|i| i.used_at.is_none() && i.person_id == person)
                .filter(|i| agent.is_none_or(|a| i.agents.contains_key(a)))
                .max_by_key(|i| i.expires_at)
                .copied()
        };
        let mut kept = Vec::new();
        for (person, agent) in &self.agents {
            if let Some(other) = relying(person, Some(agent)) {
                hand_on(hub, other, Some(agent));
            } else if super::authority::run_auth(bin, &["member", agent, person, "--rm"]).await.is_err()
                && still_holds(bin, person, agent).await
            {
                kept.push(agent.clone());
            } else if let Some(mut made) = hub.store.person(person).map(|p| p.made) {
                made.retain(|m| m != agent);
                hub.store.set_person_made(person, &made).ok();
            }
        }
        // What a refresh in the window copied into the mirror is gone from kith-auth now: bring the mirror back in step.
        let mut changed = Vec::new();
        if !self.agents.is_empty()
            && let Ok(auth) = crate::remote::members::auth_people_now(bin).await
        {
            changed = crate::remote::members::mirror_agents(&hub.store, &auth);
        }
        // Nobody joined by the id, so it isn't retired (--unused, which kith-auth refuses if they have anything).
        // Refused, they stay in both: a retry with the same name finds them again.
        if let Some(p) = &self.person
            && !others.iter().any(|i| &i.person_id == p && i.used_at.is_some())
        {
            if let Some(other) = relying(p, None) {
                hand_on(hub, other, None);
            } else if !has_more(hub, p)
                && super::authority::run_auth(bin, &["person", p, "--rm", "--unused"]).await.is_ok()
            {
                hub.store.delete_person(p).ok();
            }
        }
        TakenBack { changed, kept }
    }
}

/// `other` now answers for `agent` (`None`: for the person), which the invite being undone made.
fn hand_on(hub: &Hub, other: &Invite, agent: Option<&str>) {
    let written = hub.store.invite_made(&other.invite_id).and_then(|made| {
        let mut made = made.unwrap_or_else(|| InviteMade {
            invite_id: other.invite_id.clone(),
            person_id: other.person_id.clone(),
            made_person: false,
            agents: std::collections::BTreeMap::new(),
            created_at: other.created_at,
        });
        match agent.and_then(|a| other.agents.get_key_value(a)) {
            Some((a, role)) => {
                made.agents.insert(a.clone(), role.clone());
            }
            None => made.made_person = true,
        }
        hub.store.put_invite_made(&made)
    });
    // Lost, the grant stays when that invite is cancelled, as before there was a record.
    if let Err(e) = written {
        tracing::warn!(error = format!("{e:#}"), invite = other.invite_id, "couldn't hand on what an invite made");
    }
}

/// Whether the person still has their own row for `agent`; a read that fails says yes, so it is tried again.
async fn still_holds(bin: &Path, person: &str, agent: &str) -> bool {
    if roles::may_use(person, agent).await {
        return true;
    }
    match crate::remote::members::auth_person(bin, person).await {
        Ok(who) => who.is_some_and(|p| p.agents.iter().any(|r| r.via == "own" && r.agent == agent)),
        Err(_) => true,
    }
}

/// What the host alone knows a person to have, which kith-auth's `--unused` can't see: projects, auto-bots and the rooms
/// they were allowed an agent in.
fn has_more(hub: &Hub, person: &str) -> bool {
    hub.store.person(person).is_some_and(|p| !p.projects.is_empty() || p.auto_bots)
        || crate::chat::room_access::list(&hub.store).iter().any(|g| g["person"] == person)
}

/// Takes back what a cancelled or expired invite made. Nothing of a person who has joined; a person set aside by a revoke keeps
/// what they had until the undo (the record waits). What can't be done now keeps its record for the next try.
async fn take_back_unused(hub: &Arc<Hub>, id: &str) -> Result<()> {
    let Some(made) = hub.store.invite_made(id)? else { return Ok(()) };
    let bin = auth_bin().await?;
    // Asked before the lock: it asks the core.
    let ids = crate::remote::core_revokes::held_under(&made.person_id).await;
    let (changed, took) = {
        let _w = AUTH_WRITES.lock().await;
        // Read again under the lock: the owner may have set their access meanwhile.
        let Some(made) = hub.store.invite_made(id)? else { return Ok(()) };
        // One read for "used" and "relied on", so an invite accepted meanwhile is one of the two.
        let invites = hub.store.invites()?;
        if hub.store.has_joined(&ids)? || invites.iter().any(|i| i.used_at.is_some() && ids.contains(&i.person_id)) {
            return hub.store.delete_invite_made(id);
        }
        if ids.iter().any(|p| hub.store.is_suspended(p)) {
            return Ok(());
        }
        let undo = Undo {
            person: made.made_person.then(|| made.person_id.clone()),
            agents: made.agents.keys().map(|a| (made.person_id.clone(), a.clone())).collect(),
            invite: Some(id.to_owned()),
        };
        let done = undo.take_back(hub, &bin, &invites).await;
        if done.kept.is_empty() {
            hub.store.delete_invite_made(id)?;
        } else {
            tracing::warn!(invite = id, agents = ?done.kept, "couldn't take back an unused invite's grants yet");
            let mut left = made.clone();
            left.agents.retain(|a, _| done.kept.contains(a));
            hub.store.put_invite_made(&left)?;
        }
        (done.changed, !made.agents.is_empty())
    };
    resync_each(hub, &changed).await;
    if took {
        // They never joined, but may reach an agent another way (a chat handle): what they lost stops.
        enforce_person_access(hub, &made.person_id, true).await;
        hub.auth_changed();
    }
    Ok(())
}

/// `revokeInvite`: cancels an invite that was not used, and takes back what it made.
pub(crate) async fn revoke_invite(hub: &Arc<Hub>, id: &str) -> Result<Value> {
    let _one = CANCELS.lock().await;
    // Marked first: from here no membership can take the invite (`use_invite` wants it unrevoked), so whoever wrote
    // first, the cancel or the join, wins.
    let revoked = hub.store.revoke_invite(id)?;
    let mut in_cloud = false;
    // A repeat does nothing, unless the first cancel did not finish.
    if revoked || hub.store.unfinished_cancels()?.iter().any(|i| i == id) {
        match cloud::post(hub, &path::host_revoke_invite(id), &json!({})).await {
            Ok(_) => in_cloud = true,
            // Accepted there already: the membership is the thing to revoke, and this host won't honour it. The grants
            // stay.
            Err(e) if cloud::refused_with(&e, 409) => {
                hub.store.delete_invite_made(id)?;
                return Ok(json!({"revoked": revoked, "cloud": false}));
            }
            Err(e) if cloud::refused_with(&e, 404) => {}
            Err(e) => tracing::warn!(error = format!("{e:#}"), invite = id, "couldn't revoke an invite in the cloud"),
        }
        // The invite is cancelled whatever happens here: a take-back that fails is logged and tried again.
        if let Err(e) = take_back_unused(hub, id).await {
            tracing::warn!(error = format!("{e:#}"), invite = id, "couldn't take back what a cancelled invite made");
        }
    }
    Ok(json!({"revoked": revoked, "cloud": revoked && in_cloud}))
}

/// Finishes the cancels a stopped host left half done.
pub(crate) async fn finish_cancelled(hub: &Arc<Hub>) {
    for id in hub.store.unfinished_cancels().unwrap_or_default() {
        if let Err(e) = revoke_invite(hub, &id).await {
            tracing::warn!(error = format!("{e:#}"), invite = id, "couldn't finish cancelling an invite");
        }
    }
}

/// Takes back what the invites that ran out unused made. The invite itself is left as it is, so it still reads as
/// expired, here and on its page. Someone may have accepted it in the cloud just before it ran out while this computer
/// was offline, so the cloud is asked first, and with no clear answer nothing happens until the next sweep.
pub(crate) async fn sweep_expired(hub: &Arc<Hub>) {
    for id in hub.store.expired_unused(now_ms() - EXPIRED_MARGIN_MS).unwrap_or_default() {
        if let Err(e) = take_back_expired(hub, &id).await {
            tracing::debug!(error = format!("{e:#}"), invite = id, "an expired invite's take-back waits");
        }
    }
}

async fn take_back_expired(hub: &Arc<Hub>, id: &str) -> Result<()> {
    let _one = CANCELS.lock().await;
    // A cancel or another sweep may have done it while this one waited.
    let open = hub.store.invite(id).is_some_and(|i| i.revoked_at.is_none() && i.used_at.is_none());
    if !open || hub.store.invite_made(id)?.is_none() {
        return Ok(());
    }
    // The preview route only reads: a revoke would turn the invite's page from "expired" into "cancelled".
    let answer = cloud::get(hub, &path::invite_preview(&hub.identity.computer_id(), id)).await?;
    let state = serde_json::from_value(answer["state"].clone()).context("reading where the invite stands")?;
    match state {
        // Accepted: the grants stay, and there is nothing left to ask.
        InviteState::Used => hub.store.delete_invite_made(id),
        InviteState::Expired | InviteState::Cancelled => take_back_unused(hub, id).await,
        _ => Ok(()),
    }
}

/// At a start of the host: what a stopped host left half cancelled, and what ran out meanwhile.
pub(crate) fn start(hub: &Arc<Hub>) {
    let hub = hub.clone();
    tokio::spawn(async move {
        finish_cancelled(&hub).await;
        sweep_expired(&hub).await;
    });
}
