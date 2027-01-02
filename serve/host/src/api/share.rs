//! Sharing an agent with a contact (design 2026-12-06-people-share 4.3): the owner's Mac grants the agents, makes (or
//! reuses) an invite bound to the contact's account while that account has no live binding here, and puts a sealed
//! `agentShared` card into the person chat. `shareReopen` from the other side asks for the card again; a level change or
//! Stop sharing sends `shareChanged` / `shareStopped`. The cards are advisory: this Mac's grant is the truth.
//!
//! `shareAgent` is the owner's alone (default-deny: it is on no member, bot or unproven list). A retry with the same
//! `requestId` is the same share: the same card, the same message id (the cloud's `duplicate`), the same invite.

use super::people::{AUTH_WRITES, auth_bin, grant, hex};
use super::{invite_preview, roles, str_arg};
use crate::api::UserError;
use crate::chat::names::{self, View};
use crate::hub::Hub;
use crate::remote::{cloud, crypto, members, person_chat};
use crate::store::{Invite, now_ms};
use anyhow::{Context, Result, anyhow, bail};
use kith_wire::cloud::{CreateInvite, path};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

/// A bound invite lasts this long (the cloud's cap for one).
const BOUND_INVITE_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// A card is re-sent for a `shareReopen` at most this often.
const REOPEN_EVERY_MS: i64 = 60 * 1000;
const CARD_KEY: &str = "share.card.";

/// `ask` is the guest preset, `work` the member preset.
fn role_of(level: &str) -> &'static str {
    if level == "work" { "member" } else { "guest" }
}

fn level_of(role: &str) -> &'static str {
    if role == "member" { "work" } else { "ask" }
}

fn digest22(tag: &str, text: &str) -> String {
    hex(&crypto::sha256(&[tag.as_bytes(), b"\0", text.as_bytes()])).chars().take(22).collect()
}

/// The card id of a share: `sc_` and 22 characters of sha256(requestId).
fn card_of(request_id: &str) -> String {
    format!("sc_{}", hex(&crypto::sha256(&[request_id.as_bytes()])).chars().take(22).collect::<String>())
}

/// A message id that is the same for the same card and purpose, so a retry is the cloud's duplicate.
fn msg_id_of(card: &str, purpose: &str) -> String {
    format!("pm_{}", digest22(purpose, card))
}

/// What this Mac remembers of a card: whom it went to and what it shares, for a reopen, a change and a stop.
#[derive(Clone, Debug, PartialEq, Eq)]
struct CardRecord {
    card: String,
    user_id: String,
    person_id: String,
    contact_id: String,
    /// agent -> `ask` | `work`; empty once sharing stopped.
    agents: BTreeMap<String, String>,
}

impl CardRecord {
    fn save(&self, hub: &Hub) -> Result<()> {
        let v = json!({"userId": self.user_id, "personId": self.person_id, "contactId": self.contact_id,
            "agents": self.agents});
        hub.store.kv_set(&format!("{CARD_KEY}{}", self.card), &v.to_string())
    }

    fn load(hub: &Hub, card: &str) -> Option<Self> {
        let v: Value = serde_json::from_str(&hub.store.kv_get(&format!("{CARD_KEY}{card}"))?).ok()?;
        Some(Self {
            card: card.to_owned(),
            user_id: v["userId"].as_str()?.to_owned(),
            person_id: v["personId"].as_str()?.to_owned(),
            contact_id: v["contactId"].as_str()?.to_owned(),
            agents: serde_json::from_value(v["agents"].clone()).unwrap_or_default(),
        })
    }

    fn of_person(hub: &Hub, person: &str) -> Vec<Self> {
        hub.store
            .kv_prefix(CARD_KEY)
            .into_iter()
            .filter_map(|k| Self::load(hub, k.strip_prefix(CARD_KEY)?))
            .filter(|r| r.person_id == person)
            .collect()
    }
}

/// The agents of a card as the app shows them: the name and one line come from the agent's own package, never folders,
/// paths or other people.
fn agent_items(hub: &Hub, levels: &BTreeMap<String, String>) -> Vec<Value> {
    let bots = hub.store.bots().unwrap_or_default();
    levels
        .iter()
        .map(|(agent, level)| {
            let bot = bots.iter().find(|r| {
                r.is_hq_live()
                    && r.config.person.is_none()
                    && !r.config.is_group()
                    && r.config.hq_agent.as_deref() == Some(agent.as_str())
            });
            let mut item = json!({"agent": agent, "name": bot.map_or(agent.as_str(), |r| r.config.name.as_str()),
                "level": level});
            if let Some(r) = bot {
                let line = super::welcome::one_line(&r.config.description);
                if !line.is_empty() {
                    item["line"] = line.into();
                }
            }
            item
        })
        .collect()
}

fn names_of(items: &[Value]) -> String {
    items.iter().filter_map(|i| i["name"].as_str()).collect::<Vec<_>>().join(", ")
}

/// An invite a card carries: its id, the link's secret and when it ends.
struct CardInvite {
    id: String,
    token: String,
    expires_at: i64,
}

/// Puts one share event into the person chat, sealed, from this computer. The sealed body's `system` slot is believed
/// only from `computer:<id>` of the owner's account.
async fn send_event(hub: &Arc<Hub>, contact_id: &str, text: &str, msg_id: &str, system: Value) -> Result<()> {
    let owner = hub.cloud.status().owner.map(|o| o.user_id).context("not signed in")?;
    let mut system = system;
    system["ofUser"] = owner.into();
    person_chat::send_with(hub, contact_id, text, msg_id, &json!({"system": system}), None).await.map(drop)
}

/// The `agentShared` card, with the invite while the person has no live binding.
async fn send_card(
    hub: &Arc<Hub>,
    rec: &CardRecord,
    msg_id: &str,
    invite: Option<&CardInvite>,
    fallback: &str,
) -> Result<()> {
    let items = agent_items(hub, &rec.agents);
    let text = format!("{fallback}{} with you", names_of(&items));
    let system = json!({"event": "agentShared", "card": rec.card, "agents": items,
        "computerId": hub.identity.computer_id(),
        "inviteId": invite.map(|i| i.id.as_str()), "token": invite.map(|i| i.token.as_str()),
        "expiresAt": invite.map(|i| i.expires_at)});
    send_event(hub, &rec.contact_id, &text, msg_id, system).await
}

/// An invite the card carries, and the cloud's copy still to post (None: it is already there).
struct Reserved {
    invite: CardInvite,
    post: Option<CreateInvite>,
}

/// Makes an invite bound to `user` under the contact's `base`, kept here but not posted: the post is slow and waits for
/// the caller to let go of the auth lock (`post_reserved`). The token is kept on this Mac (bound invites only) for the
/// card, and never logged.
async fn reserve_bound_invite(
    hub: &Arc<Hub>,
    person: &str,
    user: &str,
    base: i64,
    levels: &BTreeMap<String, String>,
) -> Result<Reserved> {
    let token = crypto::b64(&crypto::random::<32>());
    let proof = hex(&crypto::sha256(&[token.as_bytes()]));
    let invite_id = format!("inv_{}", hex(&crypto::random::<12>()));
    let now = now_ms();
    let roles: BTreeMap<String, String> = levels.iter().map(|(a, l)| (a.clone(), role_of(l).to_owned())).collect();
    let invite = Invite {
        invite_id: invite_id.clone(),
        person_id: person.to_owned(),
        token_hash: proof.clone(),
        agents: roles.clone(),
        created_at: now,
        expires_at: now + BOUND_INVITE_MS,
        used_at: None,
        revoked_at: None,
    };
    hub.store.put_invite(&invite)?;
    hub.store.put_bound_invite(&invite_id, user, base)?;
    let content = invite_preview::build(hub, &roles, &[], None, invite.expires_at).await;
    let preview = invite_preview::seal(&token, &invite_id, &hub.identity.computer_id(), &content);
    let body = CreateInvite {
        invite_id: invite_id.clone(),
        token_hash: hex(&crypto::sha256(&[proof.as_bytes()])),
        expires_at: invite.expires_at,
        preview,
        addr_hash: None,
        for_user: Some(user.to_owned()),
        made_base: Some(base),
    };
    Ok(Reserved { invite: CardInvite { id: invite_id, token, expires_at: invite.expires_at }, post: Some(body) })
}

/// Posts a reserved invite to the cloud, with no lock held. A refusal takes the invite back, so a retry makes a new one
/// and no card ever carries an invite the cloud doesn't have.
async fn post_reserved(hub: &Arc<Hub>, reserved: &Reserved) -> Result<()> {
    let Some(body) = &reserved.post else { return Ok(()) };
    let posted = cloud::post(hub, path::HOST_CREATE_INVITE, body).await;
    // The token is kept only once the cloud has the invite, so a row whose post never happened (a refusal, a restart)
    // is never reused for a card.
    let posted = match posted {
        Ok(_) => hub.store.put_invite_token(&reserved.invite.id, &reserved.invite.token),
        Err(e) => Err(e),
    };
    if posted.is_err() {
        hub.store.delete_invite(&reserved.invite.id).ok();
    }
    posted.map_err(|e| e.context("The Kith cloud didn't take the invite, so nothing was shared"))
}

/// Whether the card still tells the truth after the cloud post: the contact is live in the start the share was made
/// in, the person holds every agent of the card and is not set aside. Read under the lock, so a revoke or a new start
/// that landed meanwhile means no card goes out (and an invite posted for nothing is revoked).
async fn still_holds(hub: &Arc<Hub>, rec: &CardRecord, base: i64, reserved: Option<&Reserved>) -> bool {
    let holds = {
        let _w = AUTH_WRITES.lock().await;
        let live = hub
            .store
            .contact_of_user(&rec.user_id)
            .is_some_and(|c| c.live && c.base == base && c.contact_id == rec.contact_id);
        let (for_user, person_base) = hub.store.person_binding(&rec.person_id);
        let mut held = live
            && for_user.as_deref().is_none_or(|u| u == rec.user_id)
            && person_base.is_none_or(|b| b == base)
            && !super::invite_proof::suspended_any(hub, &rec.person_id).await;
        for agent in rec.agents.keys() {
            held = held && roles::may_use(&rec.person_id, agent).await;
        }
        held
    };
    if !holds && let Some(r) = reserved.filter(|r| r.post.is_some()) {
        // This share posted it: the cloud's copy goes even if the local row is gone (a forget in the window).
        hub.store.revoke_invite(&r.invite.id).ok();
        cloud::post(hub, &path::host_revoke_invite(&r.invite.id), &json!({})).await.ok();
    }
    holds
}

/// The open invite bound to `user` in the contact's current start that this Mac still holds the token of, or a new one.
async fn invite_for(
    hub: &Arc<Hub>,
    person: &str,
    user: &str,
    base: i64,
    levels: &BTreeMap<String, String>,
) -> Result<Reserved> {
    let now = now_ms();
    hub.store.clear_dead_tokens(now).ok();
    if let Some(open) = hub.store.open_bound_invite(person, user, now) {
        let bound = hub.store.invite_bound(&open.invite_id);
        if bound.made_base == Some(base)
            && let Some(token) = bound.token
        {
            let invite = CardInvite { id: open.invite_id, token, expires_at: open.expires_at };
            return Ok(Reserved { invite, post: None });
        }
    }
    reserve_bound_invite(hub, person, user, base, levels).await
}

fn user_error(text: String) -> anyhow::Error {
    UserError(text).into()
}

/// What the owner reads when they removed or paused the account themself: sharing is refused, not silently undone.
fn removed_by_owner(name: &str) -> anyhow::Error {
    user_error(format!("You removed {name}. Undo to share again."))
}

/// Test hook: runs after the forget, where a background pull could move the contact.
#[cfg(test)]
#[allow(clippy::type_complexity, reason = "a test hook")]
pub(super) static AFTER_FORGET: std::sync::Mutex<Option<Box<dyn Fn(&Hub) + Send>>> = std::sync::Mutex::new(None);

/// `shareAgent {userId, agents: [{agent, level}], requestId, name?}` -> `{personId, card, sent}`. Every outcome is one
/// info line in host.log, the refusals too (the phone shows only that the Mac didn't answer); never the invite or its token.
pub(super) async fn share_agent(hub: &Arc<Hub>, b: &Value) -> Result<Value> {
    let request: String = b["requestId"].as_str().unwrap_or_default().chars().take(8).collect();
    let agents = b["agents"].as_array().map_or(0, Vec::len);
    let out = share_agent_inner(hub, b).await;
    match &out {
        Ok(v) => tracing::info!(
            request,
            agents,
            person = v["personId"].as_str(),
            card = v["card"].as_str(),
            sent = v["sent"].as_bool(),
            "shareAgent done"
        ),
        Err(e) => tracing::info!(request, agents, error = format!("{e:#}"), "shareAgent refused"),
    }
    out
}

async fn share_agent_inner(hub: &Arc<Hub>, b: &Value) -> Result<Value> {
    let (user, request_id) = (str_arg(b, "userId")?, str_arg(b, "requestId")?);
    if request_id.is_empty() || request_id.len() > 200 {
        bail!("`requestId` is 1 to 200 characters");
    }
    let mut want: BTreeMap<String, String> = BTreeMap::new();
    for item in b["agents"]
        .as_array()
        .ok_or_else(|| anyhow!("`agents` is required, like [{{\"agent\": \"house\", \"level\": \"ask\"}}]"))?
    {
        let agent =
            item["agent"].as_str().filter(|a| !a.is_empty()).ok_or_else(|| anyhow!("each agent names `agent`"))?;
        // A level this version doesn't know reads as ask, the least.
        let level = if item["level"] == "work" { "work" } else { "ask" };
        want.insert(agent.to_owned(), level.to_owned());
    }
    if want.is_empty() {
        bail!("Name at least one agent to share.");
    }
    let owner = hub.cloud.status().owner.ok_or_else(|| user_error("Sign in on this computer to share.".into()))?;
    if owner.user_id == user {
        bail!("That is you: there is nothing to share with yourself.");
    }
    // This Mac sees the contact as the cloud has it now, so a share doesn't grant into a contact that has ended or moved
    // on without this Mac having looked. A cloud it can't reach is a share not made (the app retries).
    let Some(base_url) = cloud::url(&hub.store) else {
        return Err(user_error("The Kith cloud is off on this computer, so nothing was shared.".into()));
    };
    cloud::pull(hub, &base_url)
        .await
        .map_err(|e| user_error(format!("This computer couldn't check your contact with the Kith cloud: {e:#}")))?;
    let bin = auth_bin().await?;
    let auth_lock = AUTH_WRITES.lock().await;
    // The contact as it stands now: the whole share happens in the start seen here. The base may have moved since the
    // pull wrote the contacts (a background pull takes no lock), so whoever is of an earlier start goes first, so a grant
    // never lands on them (model B7); if it moves again meanwhile the share is refused, not made in another start.
    let seen = hub.store.contact_of_user(user).filter(|c| c.live);
    crate::remote::forget::forget_stale_held(hub, &bin).await?;
    #[cfg(test)]
    if let Some(hook) = AFTER_FORGET.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref() {
        hook(hub);
    }
    let contact = seen.ok_or_else(|| {
        user_error("That person isn't in your people (any more), so nothing was shared. Add them first.".into())
    })?;
    if hub.store.contact_of_user(user).is_none_or(|c| !c.live || c.base != contact.base) {
        return Err(user_error("Try again in a moment: this computer is catching up with the Kith cloud.".into()));
    }
    // The owner's own revocation row stands: sharing is refused, and lifting it is its own act (`unrevokePerson`).
    let bound_person = hub.store.membership_of_user(user).map(|m| m.person_id);
    let pending = hub.store.person_for_user(user);
    let known = bound_person.clone().or(pending.clone());
    let name =
        known.as_deref().map_or_else(|| "this person".to_owned(), |p| names::name_of(&hub.store, p, View::Owner));
    if members::stored_revoked(&hub.store).iter().any(|u| u == user) {
        return Err(removed_by_owner(&name));
    }
    if let Some(p) = &known
        && members::auth_person(&bin, p).await?.is_some_and(|a| a.revoked_at.is_some())
    {
        // Another account that had this Mac paused them, or someone here did: the same undo lifts it.
        let owner = match cloud::cloud_owner(hub) {
            cloud::CloudOwner::Account(owner) => owner,
            _ => String::new(),
        };
        if hub.store.pause_makers(user)?.iter().any(|maker| *maker != owner || maker.is_empty()) {
            return Err(removed_by_owner(&name));
        }
        // Revoked here, but the cloud lists no row of the owner's and the contact is live: this Mac lags (the person's
        // own end, or an undo it has not pulled). Not the owner's removal, so not that wording.
        return Err(user_error("Try again in a moment: this computer is catching up with the Kith cloud.".into()));
    }
    // The person: the one bound to the account, else a pending one for it, else a new one.
    let person = match (bound_person, pending) {
        (Some(p), _) => p,
        (None, Some(p)) if super::people::person_exists(&bin, &p).await => p,
        _ => {
            let id = loop {
                let id = format!("guest-{}", hex(&crypto::random::<3>()));
                if !super::people::retired(&bin, &id).await && !super::people::person_exists(&bin, &id).await {
                    break id;
                }
            };
            let display = b["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(&id).to_owned();
            if display == id {
                super::authority::run_auth(&bin, &["person", &id]).await?;
            } else {
                super::authority::run_auth(&bin, &["person", &id, &format!("name={display}")]).await?;
            }
            hub.store.put_person(&id, &display)?;
            hub.store.set_person_binding(&id, user, contact.base)?;
            id
        }
    };
    // The person's one monthly limit over all their agents, as an invite's person has.
    crate::limits::default_person_cap(&bin, &person).await.context("setting their monthly limit")?;
    // Grant each agent at its level.
    let row = hub.store.person(&person).ok_or_else(|| anyhow!("`{person}` isn't someone you invited"))?;
    let (mut mirror, mut made) = (row.agents.clone(), row.made.clone());
    for (agent, level) in &want {
        let had = roles::may_use(&person, agent).await;
        grant(&bin, &person, agent, role_of(level), !had).await.with_context(|| format!("giving {person} {agent}"))?;
        if !had && !made.contains(agent) {
            made.push(agent.clone());
        }
        mirror.insert(agent.clone(), role_of(level).to_owned());
    }
    hub.store.set_person_agents(&person, &mirror)?;
    hub.store.set_person_made(&person, &made)?;
    // Shared by the owner: an earlier invite's cancel no longer takes these back.
    let ids = crate::remote::core_revokes::held_under(&person).await;
    let shared: Vec<&str> = want.keys().map(String::as_str).collect();
    hub.store.end_invite_claims(&ids, Some(&shared))?;
    hub.auth_changed();
    // With no live binding the card carries an invite for this account: the person's own open one, else a new one.
    let bound_now = hub.store.membership_of_user(user).is_some_and(|m| m.person_id == person);
    let reserved = if bound_now { None } else { Some(invite_for(hub, &person, user, contact.base, &want).await?) };
    let card = card_of(request_id);
    let mut rec = CardRecord::load(hub, &card).unwrap_or(CardRecord {
        card: card.clone(),
        user_id: user.to_owned(),
        person_id: person.clone(),
        contact_id: contact.contact_id.clone(),
        agents: BTreeMap::new(),
    });
    rec.agents = want;
    rec.save(hub)?;
    // The cloud is slow or down at times: let go of the auth lock for its post and the card (design 4.3). Access was
    // decided above; what follows only tells the person, and only while that is still true.
    drop(auth_lock);
    if let Some(r) = &reserved {
        post_reserved(hub, r).await?;
    }
    if !still_holds(hub, &rec, contact.base, reserved.as_ref()).await {
        return Err(user_error("Try again in a moment: this computer is catching up with the Kith cloud.".into()));
    }
    let invite = reserved.as_ref().map(|r| &r.invite);
    let sent = match send_card(hub, &rec, &msg_id_of(&card, "share"), invite, "Shared ").await {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!(
                error = format!("{e:#}"),
                person,
                "couldn't put a share card into the chat; a retry sends it"
            );
            false
        }
    };
    Ok(json!({"personId": person, "card": card, "sent": sent}))
}

/// After a person's agents changed (`setPersonAccess`): their cards hear it (`shareChanged`, or `shareStopped` once none
/// of the card's agents is left), and with no agent and no binding left an open bound invite is revoked. Never fails the
/// change: what goes wrong here is logged.
pub(super) async fn after_access_change(hub: &Arc<Hub>, person: &str) {
    let Some(row) = hub.store.person(person) else { return };
    for mut rec in CardRecord::of_person(hub, person).into_iter().filter(|r| !r.agents.is_empty()) {
        let now: BTreeMap<String, String> = rec
            .agents
            .keys()
            .filter_map(|a| row.agents.get(a).map(|role| (a.clone(), level_of(role).to_owned())))
            .collect();
        if now == rec.agents {
            continue;
        }
        let (event, shown) =
            if now.is_empty() { ("shareStopped", rec.agents.clone()) } else { ("shareChanged", now.clone()) };
        let items = agent_items(hub, &shown);
        let msg_id = msg_id_of(&rec.card, &format!("{event}.{}", now_ms()));
        let text = format!(
            "{} {}",
            if now.is_empty() { "Stopped sharing" } else { "Changed what is shared:" },
            names_of(&items)
        );
        let system = json!({"event": event, "card": rec.card, "agents": items});
        match send_event(hub, &rec.contact_id, &text, &msg_id, system).await {
            Ok(()) => {
                rec.agents = now;
                if let Err(e) = rec.save(hub) {
                    tracing::warn!(error = format!("{e:#}"), person, "couldn't keep a share card's new levels");
                }
            }
            Err(e) => tracing::warn!(error = format!("{e:#}"), person, event, "couldn't tell the chat a share changed"),
        }
    }
    let bound = hub.store.memberships().is_ok_and(|ms| ms.iter().any(|m| m.person_id == person));
    if row.agents.is_empty() && !bound {
        for invite in hub.store.open_bound_invites_of(person, now_ms()) {
            if let Err(e) = super::invite_undo::revoke_invite(hub, &invite).await {
                tracing::warn!(error = format!("{e:#}"), person, "couldn't revoke an invite nobody can use");
            }
        }
    }
}

/// The other side asks for a card again (`shareReopen`): a device with no token (a new phone) or an invite that ended.
/// The Mac re-sends `agentShared` for the same card (a fresh invite when the old one has gone) only if the contact is
/// live, the grants still stand, the person is not set aside under any id, the request's account is the card's, and
/// the person is of the contact's current start. At most once a minute per card.
pub(crate) async fn reopen(hub: &Arc<Hub>, contact_id: &str, from_user: &str, card: &str) -> Result<()> {
    let Some(rec) = CardRecord::load(hub, card) else { return Ok(()) };
    if rec.user_id != from_user || rec.contact_id != contact_id || rec.agents.is_empty() {
        return Ok(());
    }
    let Some(contact) = hub.store.contact_of_user(from_user).filter(|c| c.live && c.contact_id == contact_id) else {
        return Ok(());
    };
    let bin = auth_bin().await?;
    let auth_lock = AUTH_WRITES.lock().await;
    for agent in rec.agents.keys() {
        if !roles::may_use(&rec.person_id, agent).await {
            return Ok(());
        }
    }
    if super::invite_proof::suspended_any(hub, &rec.person_id).await {
        return Ok(());
    }
    let membership = hub.store.membership_of_user(from_user).filter(|m| m.person_id == rec.person_id);
    // The person is of this start of the contact (the invite's `made_base` is checked with it below).
    let (for_user, person_base) = hub.store.person_binding(&rec.person_id);
    if for_user.as_deref().is_some_and(|u| u != from_user) || person_base.is_some_and(|b| b != contact.base) {
        return Ok(());
    }
    if members::auth_person(&bin, &rec.person_id).await?.is_none() {
        return Ok(());
    }
    if !hub.store.reopen_due(card, REOPEN_EVERY_MS) {
        return Ok(());
    }
    let reserved = if membership.is_some() {
        None
    } else {
        Some(invite_for(hub, &rec.person_id, from_user, contact.base, &rec.agents).await?)
    };
    drop(auth_lock);
    if let Some(r) = &reserved {
        post_reserved(hub, r).await?;
    }
    if !still_holds(hub, &rec, contact.base, reserved.as_ref()).await {
        return Ok(());
    }
    let invite = reserved.as_ref().map(|r| &r.invite);
    send_card(hub, &rec, &msg_id_of(card, &format!("reopen.{}", now_ms())), invite, "Shared ").await
}

/// The owner lifts their own revocation row on a contact (`unrevokePerson {userId}`), for an account that has no person
/// on this Mac (a fresh start forgot them). Its own act: a share never lifts it silently. The cloud keeps the pair cut
/// in the owner's direction until this. A person who is here after all, paused by another account that had this Mac, is
/// given back too: the pull alone wouldn't.
pub(super) async fn lift_row(hub: &Arc<Hub>, user: &str) -> Result<Value> {
    let Some(base_url) = cloud::url(&hub.store) else { bail!("The Kith cloud is off on this computer.") };
    let request = super::people::contact_request(hub, user, false, kith_wire::cloud::PersonRevokeMode::Pause);
    cloud::post(hub, path::HOST_UNREVOKE_PERSON, &request)
        .await
        .map_err(|e| anyhow!("The row wasn't lifted: the Kith cloud couldn't be reached ({e:#})"))?;
    cloud::pull(hub, &base_url).await.context("couldn't pull after lifting the row")?;
    super::people::lift_other_pauses(hub, user).await?;
    Ok(json!({"revoked": false, "everywhere": true, "coreUpdated": true}))
}

/// "<name> joined" (people share 6.4): an invite that was not bound took its account. The owner's Feed gets one line, with
/// the sign-in name and email and a Remove (with Undo) action, and the new chat gets an `agentShared` card with no token,
/// so both read like any other share. Never fails the bind: what goes wrong here is logged.
pub(crate) async fn joined(
    hub: &Arc<Hub>,
    person: &str,
    membership: &members::Listed,
    agents: &BTreeMap<String, String>,
) {
    let user = &membership.user_id;
    let shown = names::name_of(&hub.store, person, View::Owner);
    let levels: BTreeMap<String, String> = agents.iter().map(|(a, r)| (a.clone(), level_of(r).to_owned())).collect();
    let items = agent_items(hub, &levels);
    // The Feed line, on the first agent's own chat.
    let bots = hub.store.bots().unwrap_or_default();
    if let Some((agent, bot)) = levels.keys().find_map(|a| {
        bots.iter()
            .find(|r| {
                r.is_hq_live()
                    && r.config.person.is_none()
                    && !r.config.is_group()
                    && r.config.hq_agent.as_deref() == Some(a.as_str())
            })
            .map(|r| (a.clone(), r.config.id.clone()))
    }) {
        let agent_name =
            items.iter().find(|i| i["agent"] == agent.as_str()).and_then(|i| i["name"].as_str()).unwrap_or(&agent);
        let who = match &membership.email {
            Some(e) if !e.is_empty() => format!("{shown} · {e}"),
            _ => shown.clone(),
        };
        crate::feed::host::host_post(
            hub,
            crate::feed::host::HostFact {
                chat: bot,
                person: None,
                agent: Some(agent.clone()),
                entry: None,
                fold: crate::feed::Fold::Tool {
                    fold: Some(format!("joined-{}", digest22("joined", &membership.membership_id))),
                },
                kind: "joined".into(),
                title: format!("{shown} joined · {agent_name}"),
                line: who,
                attachment: Some(json!({"action": {"kind": "removePerson", "personId": person, "userId": user,
                    "undo": true}})),
                fact_at: now_ms(),
                fact_id: membership.membership_id.clone(),
            },
        );
    }
    let Some(contact) = hub.store.contact_of_user(user).filter(|c| c.live) else { return };
    let card = format!("sc_{}", digest22("joined", &membership.membership_id));
    let rec = CardRecord {
        card: card.clone(),
        user_id: user.clone(),
        person_id: person.to_owned(),
        contact_id: contact.contact_id.clone(),
        agents: levels,
    };
    if let Err(e) = rec.save(hub) {
        tracing::warn!(error = format!("{e:#}"), person, "couldn't keep the card of a join");
    }
    if let Err(e) = send_card(hub, &rec, &msg_id_of(&card, "share"), None, "Shared ").await {
        tracing::warn!(error = format!("{e:#}"), person, "couldn't put the card of a join into the chat");
    }
}
