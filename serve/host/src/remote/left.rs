//! A member who left (designs/2026-12-07-leave): the first step of `cloud::pull`. The cloud lists every membership its
//! person ended themselves (`HostState.left`) until this Mac acks it; the Mac forgets the person whole, keeps a
//! `people_left` row and tells the cloud it has. The cloud is the authority and the Mac lags, so a leave works while the
//! Mac sleeps, and this step runs even while an owner change is `held` (it only narrows).
//!
//! The rules the model (`verification/leave`) checked:
//!
//! - L1/L2: one hold of `AUTH_WRITES` for the whole step, and before `apply_revoked_and_contacts`: a pull that forgot
//!   in one step and un-revoked in another would give a paused person's lends back first.
//! - The person is found through the invite this Mac made for the membership, else through the membership row, never
//!   through the account: a person made after the forget has a fresh id, so an account never maps to a person id.
//! - The forget is `forget::forget_whole`: written once, shared with a fresh start of a contact (C2). It is not written
//!   again here. A paused person is forgotten too, so no later un-revoke finds anyone.
//! - L5, as the Mac sees it: the cloud acks a late copy whose person holds another newer membership (live or cut by a
//!   pause), so one never reaches here; if one does, the person is kept (the row is recorded and acked, nothing else).
//! - Idempotent: a membership already in `people_left` is only acked (and a forget left marked is finished). A crash
//!   before the ack repeats this; a failed ack is tried again at the next pull, because the cloud keeps listing it.

use super::{forget, members};
use crate::api::people::AUTH_WRITES;
use crate::feed::host::{HostFact, try_host_post};
use crate::feed::{Fold, fold};
use crate::hub::Hub;
use crate::remote::cloud;
use crate::store::{LeftAgent, PeopleLeft};
use anyhow::{Result, bail};
use kith_wire::cloud::{HostLeft, LeftAck, path};
use std::fmt::Write;
use std::path::Path;

/// What a leaver is called when this Mac no longer knows them (forgotten before the leave arrived).
const UNKNOWN: &str = "Someone";

/// Applies the cloud's `left` list (None from a cloud that predates it: nothing changes), acks it, and writes the sharer's
/// Feed line for every membership that has none yet. An error fails the pull: this host stays out of sync rather than
/// serve on a membership its person ended.
pub async fn apply(hub: &Hub, bin: Option<&Path>, left: Option<&[HostLeft]>) -> Result<()> {
    let rows = left.unwrap_or_default();
    if !rows.is_empty() {
        let Some(bin) = bin else { bail!("kith-auth is missing, so a member who left could not be forgotten") };
        let mut fresh = Vec::new();
        let mut again = false;
        for row in rows {
            if hub.store.people_left_has(&row.membership_id)? {
                again = true;
            } else {
                fresh.push(row);
            }
        }
        {
            let _w = AUTH_WRITES.lock().await;
            for row in fresh {
                forget_one(hub, bin, row).await?;
            }
            // A forget a failed pull left marked is finished in the same hold, before the ack.
            if again {
                forget::forget_stale_held(hub, bin).await?;
            }
        }
        ack(hub, rows).await;
    }
    // Every pass: a line that failed to write is written now (level-triggered, as the limits lines are).
    notices(hub);
    Ok(())
}

async fn forget_one(hub: &Hub, bin: &Path, row: &HostLeft) -> Result<()> {
    let found = hub.store.person_of_left(&row.membership_id, &row.invite_id)?;
    // A person who holds another membership here, live or paused, is a later share's: this row is a late copy.
    let later = match &found {
        Some(person) => hub.store.has_other_membership(person, &row.membership_id)?,
        None => false,
    };
    let (name, agents) = match &found {
        Some(person) => known_of(hub, bin, person).await,
        None => (UNKNOWN.to_owned(), Vec::new()),
    };
    let forgetting = found.as_deref().filter(|_| !later);
    // Marked before the row is kept: if the forget fails or the Mac stops, the mark brings it back on a later pull, since
    // the kept row alone would read as "done".
    if let Some(person) = forgetting {
        hub.store.mark_forgetting(person)?;
    }
    // Before the forget removes the rows the name and the agents are read from. Nothing to say when nobody was forgotten.
    hub.store.put_people_left(&PeopleLeft {
        membership_id: row.membership_id.clone(),
        user_id: row.user_id.clone(),
        name,
        agents,
        left_at: row.left_at,
        noticed: forgetting.is_none(),
    })?;
    if let Some(person) = forgetting {
        forget::forget_whole(hub, bin, person).await?;
    }
    Ok(())
}

/// The name (never an email) and agents of a person as the sharer knew them, read before they are forgotten.
async fn known_of(hub: &Hub, bin: &Path, person: &str) -> (String, Vec<LeftAgent>) {
    let row = hub.store.person(person);
    let auth = members::auth_person(bin, person).await.ok().flatten();
    let name = [row.as_ref().map(|r| r.name.as_str()), auth.as_ref().map(|a| a.name.as_str())]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|n| !n.is_empty() && !n.contains('@') && *n != person)
        .unwrap_or(UNKNOWN)
        .to_owned();
    let mut ids: Vec<String> =
        auth.iter().flat_map(|a| a.agents.iter()).filter(|a| a.via == "own").map(|a| a.agent.clone()).collect();
    if ids.is_empty() {
        ids = row.map(|r| r.agents.into_keys().collect()).unwrap_or_default();
    }
    ids.dedup();
    let bots = hub.store.bots().unwrap_or_default();
    let agents = ids
        .into_iter()
        .map(|agent| {
            let shown =
                bots.iter().find(|b| owner_chat_of(b, &agent)).map_or_else(|| agent.clone(), |b| b.config.name.clone());
            LeftAgent { agent, name: shown }
        })
        .collect();
    (name, agents)
}

/// Whether `bot` is the owner's own chat with `agent` (not a person's, not a room).
fn owner_chat_of(bot: &crate::store::BotRow, agent: &str) -> bool {
    bot.is_hq_live()
        && bot.config.person.is_none()
        && !bot.config.is_group()
        && bot.config.hq_agent.as_deref() == Some(agent)
}

/// Tells the cloud these memberships are forgotten here. A failure is logged: the cloud keeps listing them, so the next
/// pull finds them in `people_left` and only acks again.
async fn ack(hub: &Hub, rows: &[HostLeft]) {
    let body = LeftAck { membership_ids: rows.iter().map(|r| r.membership_id.clone()).collect() };
    if let Err(e) = cloud::post(hub, path::HOST_LEFT_ACK, &body).await {
        tracing::warn!(error = format!("{e:#}"), "couldn't tell the cloud a member who left was forgotten here");
    }
}

/// The sharer's Feed line for each leaver that has none: informational (no card, no Needs-you), on the sharer's own chat
/// with the first agent the person held, dated by the cloud's `leftAt`. It has the person's name, never an email.
fn notices(hub: &Hub) {
    let rows = match hub.store.people_left_unnoticed() {
        Ok(rows) => rows,
        Err(e) => {
            tracing::warn!(error = format!("{e:#}"), "couldn't read the members who left");
            return;
        }
    };
    for l in rows {
        match notice(hub, &l) {
            Ok(()) => {
                if let Err(e) = hub.store.mark_left_noticed(&l.membership_id) {
                    tracing::warn!(error = format!("{e:#}"), "couldn't mark a member who left as noticed");
                }
            }
            Err(e) => tracing::warn!(error = format!("{e:#}"), "couldn't write the Feed line of a member who left"),
        }
    }
}

fn notice(hub: &Hub, l: &PeopleLeft) -> Result<()> {
    let bots = hub.store.bots().unwrap_or_default();
    // No chat with any of their agents any more: there is nowhere to show it, and nothing to retry.
    let Some((agent, chat)) = l
        .agents
        .iter()
        .find_map(|a| bots.iter().find(|b| owner_chat_of(b, &a.agent)).map(|b| (a.agent.clone(), b.config.id.clone())))
    else {
        return Ok(());
    };
    let names = l.agents.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ");
    let title = if names.is_empty() {
        format!("{} left your agents", l.name)
    } else {
        format!("{} left your agents · {names}", l.name)
    };
    let sum = crate::remote::crypto::sha256(&[b"left\0", l.membership_id.as_bytes()]);
    let slug = sum.iter().take(11).fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    });
    try_host_post(
        hub,
        HostFact {
            chat,
            person: None,
            agent: Some(agent),
            entry: None,
            fold: Fold::Tool { fold: Some(format!("left-{slug}")) },
            kind: "left".into(),
            title: fold::one_line(&title, 80),
            line: String::new(),
            attachment: None,
            fact_at: l.left_at,
            fact_id: l.membership_id.clone(),
        },
    )
}
