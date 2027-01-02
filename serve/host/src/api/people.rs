//! Inviting people to this computer, and the owner's view of them: invites, people, what each may use, the grants ledger,
//! revoking, the audit log. The owner-only methods are simply absent from `roles::MEMBER_METHODS`; `startChat` is the
//! one method here an invited person calls.
//!
//! kith-auth is the truth about who may use which agent; this module only calls it. The cloud is told about the invite
//! and learns of memberships back through `remote::members`.

use super::devices::{Caller, NotAllowed, Principal, principal};
use super::invite_undo::{Undo, revoke_invite};
use super::{invite_preview, roles, str_arg};
use crate::LockExt;
use crate::agent::bot::Cmd;
use crate::chat::names;
use crate::chat::{invite_rooms, room_people};
use crate::hub::Hub;
use crate::remote::{account, cloud, crypto};
use crate::store::{Invite, InviteMade, MADE_HERE, PersonRow, Store, now_ms};
use anyhow::{Context, Result, anyhow, bail};
use kith_wire::cloud::{ContactChange, CreateInvite, PersonRevoke, PersonRevokeMode, PersonRevoked, path};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;

use kith_kernel::GUESTS_NOT_ON_WINDOWS;

/// An invite's link stays good this long (the cloud allows 7 days for an unbound one; people share 6.2).
const INVITE_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// kith-auth rewrites auth.json whole on every change: one writer at a time.
pub(crate) static AUTH_WRITES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub(super) async fn call(hub: &Arc<Hub>, caller: &Caller, method: &str, b: Value) -> Result<ControlFlow<Value, Value>> {
    Ok(ControlFlow::Break(match method {
        // Refused before `create_invite` writes an invite row, a token or a card.
        "createInvite" if cfg!(windows) => return Err(NotAllowed(GUESTS_NOT_ON_WINDOWS.into()).into()),
        "createInvite" => create_invite(hub, &b).await?,
        "invites" => invites(hub)?,
        "revokeInvite" => revoke_invite(hub, str_arg(&b, "inviteId")?).await?,
        "people" => people(hub).await?,
        "setPersonAccess" => set_person_access(hub, &b).await?,
        "setPersonName" => set_person_name(hub, &b).await?,
        // `kith people grant|revoke` write the core, then ask the host to end what the rows no longer allow.
        "enforcePersonAccess" => {
            let id = str_arg(&b, "personId")?;
            // The owner set these from the terminal: no invite's cancel takes them back any more.
            let agents: Vec<&str> = b["agents"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            if !agents.is_empty() {
                let ids = crate::remote::core_revokes::held_under(id).await;
                hub.store.end_invite_claims(&ids, Some(&agents))?;
            }
            // First what must stop: it needs no kith-auth, so a missing one never leaves a turn running.
            enforce_person_access(hub, id, b["lost"].as_bool().unwrap_or(false)).await;
            // The CLI wrote the core outside this lock: bring the People list's copy of their agents up to date. It gates
            // nothing (the guard reads the core), so a read that fails only leaves the list for the next poll.
            let mut changed = {
                let _w = AUTH_WRITES.lock().await;
                let auth = match auth_bin().await {
                    Ok(bin) => crate::remote::members::auth_people(&bin).await,
                    Err(e) => Err(e),
                };
                match auth {
                    Ok(auth) => crate::remote::members::mirror_agents(&hub.store, &auth),
                    Err(e) => {
                        tracing::warn!(error = format!("{e:#}"), person = id, "couldn't refresh the people copy");
                        Vec::new()
                    }
                }
            };
            // What it was before the CLI's write is not known here, so always sent.
            resync_persons(hub, id).await;
            // The same look may have found another person's change, which no later one will.
            changed.retain(|p| p != id);
            resync_each(hub, &changed).await;
            hub.auth_changed();
            json!({})
        }
        // `mode` is `pause` (the default, and what any word but `remove` means) or `remove`, which ends the person's chat
        // contact too; the undo ignores it and undoes whichever the person's contact stands at (§2.4).
        "revokePerson" => {
            let mode = if b["mode"] == "remove" { PersonRevokeMode::Remove } else { PersonRevokeMode::Pause };
            revoke_person(hub, str_arg(&b, "personId")?, true, mode).await?
        }
        // The owner lifting their own row on a contact that has no person here (a fresh start forgot them): by account.
        "unrevokePerson" if b["personId"].is_null() && b["userId"].is_string() => {
            super::share::lift_row(hub, str_arg(&b, "userId")?).await?
        }
        "shareAgent" => super::share::share_agent(hub, &b).await?,
        "unrevokePerson" => revoke_person(hub, str_arg(&b, "personId")?, false, PersonRevokeMode::Pause).await?,
        "accessLedger" => json!({"grants": access_ledger(&b).await?}),
        "removeGrant" => remove_grant(str_arg(&b, "kind")?, str_arg(&b, "key")?).await?,
        "addGuestSite" => add_guest_site(str_arg(&b, "agent")?, str_arg(&b, "host")?).await?,
        "audit" => json!({"audit": hub.store.audit_list(b["since"].as_i64().unwrap_or(0), b["personId"].as_str())?}),
        "startChat" => start_chat(hub, caller, &b).await?,
        "proveInvite" => super::invite_proof::prove_invite(hub, caller, &b).await?,
        _ => return Ok(ControlFlow::Continue(b)),
    }))
}

/// kith-auth's person id rule.
fn valid_person_id(id: &str) -> bool {
    id.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// A person id from a name: lowercase letters, digits and dashes, starting with a letter (kith-auth's rule). Test rigs
/// alone: a real id is never made from a name ([`new_person_id`]).
#[cfg(test)]
pub(super) fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_owned();
    match out.chars().next() {
        // `room-<id>` is a room's own id (rooms with people): kith-auth refuses a person by it, so a name that would make one
        // is given another.
        Some(_) if crate::chat::room_turn::is_room_person(&out) => format!("p-{out}"),
        Some(c) if c.is_ascii_lowercase() => out,
        Some(_) => format!("p-{out}"),
        None => "guest".to_owned(),
    }
}

fn roles_of(b: &Value) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for (agent, role) in b.as_object().ok_or_else(|| anyhow!("`agents` is required, like {{\"house\": \"member\"}}"))? {
        match role.as_str() {
            Some(r @ ("member" | "guest")) => out.insert(agent.clone(), r.to_owned()),
            _ => bail!("{agent}: the role is `member` or `guest`"),
        };
    }
    Ok(out)
}

/// kith-auth, or why not.
pub(super) async fn auth_bin() -> Result<std::path::PathBuf> {
    account::bin().await.ok_or_else(|| anyhow!("kith-auth wasn't found on this computer, so people can't be invited."))
}

pub(super) async fn person_exists(bin: &Path, id: &str) -> bool {
    super::authority::run_auth(bin, &["people", id]).await.is_ok()
}

/// A removed person's id (or someone's old one): a new person never takes it, so never their memory, files or logins.
pub(super) async fn retired(bin: &Path, id: &str) -> bool {
    super::authority::run_auth(bin, &["retired", id]).await.is_ok()
}

/// A grant carries no per-agent budget any more (`_fresh`, whether it is the first of this agent, is kept for the
/// callers): the person's one monthly limit over all their agents is set where the person is made.
pub(super) async fn grant(bin: &Path, person: &str, agent: &str, role: &str, _fresh: bool) -> Result<()> {
    let preset = format!("preset={role}");
    super::authority::run_auth(bin, &["member", agent, person, preset.as_str()]).await.map(drop)
}

/// [`grant`] through the core: `people.grant`, with the settings `kith-auth member` gets.
async fn core_grant(person: &str, agent: &str, role: &str, _fresh: bool) -> Result<()> {
    let params = json!({"person": person, "agent": agent, "preset": role});
    super::authority::owner_call("people.grant", params, false).await.map(drop)
}

/// `member agent person --rm` through the core.
async fn core_revoke(person: &str, agent: &str) -> Result<()> {
    super::authority::owner_call("people.revoke", json!({"person": person, "agent": agent}), false).await.map(drop)
}

/// The `rooms` of a `createInvite`: group rooms that take people, and only while the setting is on. Plain invites
/// (no `rooms`) are not asked anything.
fn invite_rooms_of(hub: &Hub, v: &Value) -> Result<Vec<String>> {
    let mut rooms: Vec<String> = match v {
        Value::Null => vec![],
        Value::Array(a) => a
            .iter()
            .map(|r| r.as_str().map(str::to_owned).ok_or_else(|| anyhow!("`rooms` lists room ids")))
            .collect::<Result<_>>()?,
        _ => bail!("`rooms` lists room ids"),
    };
    rooms.sort();
    rooms.dedup();
    if rooms.is_empty() {
        return Ok(rooms);
    }
    if !room_people::enabled(&hub.store) {
        bail!("People in rooms aren't turned on.");
    }
    for room in &rooms {
        room_people::room_agents(&hub.store, room)?;
    }
    Ok(rooms)
}

pub(crate) async fn create_invite(hub: &Arc<Hub>, b: &Value) -> Result<Value> {
    if hub.cloud.status().owner.is_none() {
        bail!("Sign in to a Kith account on this computer first: invites need it to be claimed.");
    }
    if cloud::url(&hub.store).is_none() {
        bail!("The Kith cloud is off on this computer, so an invite can't be sent.");
    }
    let agents = roles_of(&b["agents"])?;
    let rooms = invite_rooms_of(hub, &b["rooms"])?;
    // Refused before anything is made, so junk leaves nothing to undo.
    // People share: "Someone new" carries no address, and a link is the one way in. An address an old app still sends
    // is logged and dropped, so it can't bind an invite to anyone.
    if b["address"].as_str().is_some_and(|a| !a.trim().is_empty()) {
        tracing::info!("createInvite: an address was sent and is ignored");
    }
    // Refused here, before anything is made; `make_invite` reads it again from `b`.
    invite_preview::parse_note(b["note"].as_str())?;
    let bin = auth_bin().await?;
    account::person_of(&bin, &Principal::Owner).await?;
    let auth_lock = AUTH_WRITES.lock().await;

    let mut undo = Undo::default();
    let reserved = match reserve_invite(hub, &bin, b, &agents, &rooms, &mut undo).await {
        Ok(r) => r,
        Err(e) => {
            let changed = undo.run(hub, &bin).await;
            drop(auth_lock);
            resync_each(hub, &changed).await;
            return Err(e);
        }
    };
    // The cloud is slow or down at times: let go of the auth lock for its post (as `shareAgent` does). The person, their
    // grants and the invite row are decided above; the post only tells the cloud, and the link goes out only while that
    // is still true.
    drop(auth_lock);
    if let Err(e) = cloud::post(hub, path::HOST_CREATE_INVITE, &reserved.body).await {
        let w = AUTH_WRITES.lock().await;
        let changed = undo.run(hub, &bin).await;
        drop(w);
        resync_each(hub, &changed).await;
        return Err(e.context("The Kith cloud didn't take the invite, so none was made"));
    }
    let w = AUTH_WRITES.lock().await;
    if !still_live(hub, &reserved.invite).await {
        // A revoke, a cancel or a removal landed in the window: the cloud's copy goes, and no link is returned.
        hub.store.revoke_invite(&reserved.invite.invite_id).ok();
        cloud::post(hub, &path::host_revoke_invite(&reserved.invite.invite_id), &json!({})).await.ok();
        let changed = undo.run(hub, &bin).await;
        drop(w);
        resync_each(hub, &changed).await;
        bail!("Try again in a moment: this computer is catching up with the Kith cloud.");
    }
    finish_invite(hub, &agents, reserved, &undo)
}

/// An invite kept here, and the cloud's copy still to post.
struct Reserved {
    invite: Invite,
    token: String,
    body: CreateInvite,
}

/// Whether the invite is still open here and its person is still here and not set aside. Read under the lock.
async fn still_live(hub: &Arc<Hub>, invite: &Invite) -> bool {
    hub.store.invite(&invite.invite_id).is_some_and(|i| i.revoked_at.is_none())
        && hub.store.person(&invite.person_id).is_some()
        && !super::invite_proof::suspended_any(hub, &invite.person_id).await
}

/// Test rigs keep ids readable (`sam`) so their cases can name people; no host build reads this.
#[cfg(test)]
pub(super) const READABLE_IDS: &str = "test.readable_ids";

/// An id for a new person: `guest-<6 hex>`, never made from the name the owner typed, which would carry it to whoever
/// is shown the id. One no person has or had.
async fn new_person_id(hub: &Hub, bin: &Path, name: &str) -> String {
    #[cfg(test)]
    if !name.is_empty() && hub.store.kv_get(READABLE_IDS).is_some() {
        let base = slug(name);
        let (mut id, mut n) = (base.clone(), 1);
        while retired(bin, &id).await || person_exists(bin, &id).await {
            n += 1;
            id = format!("{base}-{n}");
        }
        return id;
    }
    #[cfg(not(test))]
    let _ = (hub, name);
    loop {
        let id = format!("guest-{}", hex(&crypto::random::<3>()));
        if !retired(bin, &id).await && !person_exists(bin, &id).await {
            return id;
        }
    }
}

/// The one person the owner calls `name` who can take another invite: never joined here (live or set aside) and not
/// revoked. None when there is no such person, or more than one.
async fn waiting_named(hub: &Hub, bin: &Path, name: &str) -> Result<Option<String>> {
    let joined = hub.store.membership_people()?;
    let mut found = Vec::new();
    for p in hub.store.people()? {
        let id = p.person_id;
        if p.name != name || joined.contains(&id) || hub.store.bot_guest_of_person(&id).is_some() {
            continue;
        }
        if retired(bin, &id).await
            || !person_exists(bin, &id).await
            || super::invite_proof::suspended_any(hub, &id).await
            || crate::remote::members::auth_person(bin, &id).await?.is_some_and(|a| a.revoked_at.is_some())
        {
            continue;
        }
        found.push(id);
    }
    Ok(if found.len() == 1 { found.pop() } else { None })
}

async fn reserve_invite(
    hub: &Arc<Hub>,
    bin: &Path,
    b: &Value,
    agents: &BTreeMap<String, String>,
    rooms: &[String],
    undo: &mut Undo,
) -> Result<Reserved> {
    // An owner-supplied id obeys kith-auth's rule: no leading dash, nothing that could pass for a flag.
    if let Some(id) = b["personId"].as_str().filter(|s| !s.is_empty())
        && !valid_person_id(id)
    {
        bail!("`{id}` isn't a person id (lowercase letters, digits and dashes, starting with a letter).");
    }
    let person = match (b["personId"].as_str().filter(|s| !s.is_empty()), b["name"].as_str().map(str::trim)) {
        (Some(id), _) => {
            if !person_exists(bin, id).await {
                bail!("There is no person `{id}` in kith-auth.");
            }
            // The same lookup `createInvite` made (the core's owner row when switched), not a kith-auth call of its own.
            if account::person_of(bin, &Principal::Owner).await? == id {
                bail!("That is you: the owner doesn't need an invite.");
            }
            // kith-auth's name for them is the owner's; the id stands where there is none.
            let auth = crate::remote::members::auth_person(bin, id).await?;
            let label = auth.map(|a| a.name).filter(|n| !n.is_empty());
            hub.store.put_person(id, label.as_deref().unwrap_or(id))?;
            id.to_owned()
        }
        (None, Some(name)) if !name.is_empty() => {
            // The same name again is the person still waiting to join under it; anyone else by that name is someone new.
            if let Some(id) = waiting_named(hub, bin, name).await? {
                id
            } else {
                let id = new_person_id(hub, bin, name).await;
                let arg = format!("name={name}");
                super::authority::run_auth(bin, &["person", &id, &arg]).await?;
                undo.person = Some(id.clone());
                hub.store.put_person(&id, name)?;
                id
            }
        }
        // No name (Someone new): the person is stored under their id, and named by their account's when it lands.
        _ => {
            let id = new_person_id(hub, bin, "").await;
            super::authority::run_auth(bin, &["person", &id]).await?;
            undo.person = Some(id.clone());
            hub.store.put_person(&id, &id)?;
            id
        }
    };
    // The person's one monthly limit over all their agents, unless they have one or the owner chose none.
    crate::limits::default_person_cap(bin, &person).await.context("setting their monthly limit")?;
    // A room part joins only through this invite's own proof, and an account that already joined here is not accepted
    // again (`members::apply`), so rooms on such an invite would never join.
    if !rooms.is_empty() && hub.store.memberships()?.iter().any(|m| m.person_id == person) {
        bail!("{person} is already here: add them to the room directly.");
    }
    for (agent, role) in agents {
        let had = roles::may_use(&person, agent).await;
        grant(bin, &person, agent, role, !had).await.with_context(|| format!("giving {person} {agent}"))?;
        if !had {
            undo.agents.push((person.clone(), agent.clone()));
        }
    }
    // Rule 5: a person joins a room only when granted every agent in it. Asked live, after the grants above, so the
    // agents this invite gives count; a refusal puts those grants back (`undo`).
    for room in rooms {
        for agent in room_people::room_agents(&hub.store, room)? {
            if !roles::may_use(&person, &agent).await {
                bail!(
                    "{person} isn't granted {agent}, which is in the room; add it to the invite or leave the room out."
                );
            }
        }
    }
    // The link carries `token`; the app shows the cloud only `proof` = sha256(token), and the host posts sha256(proof), so
    // the cloud can neither accept nor prove an invite by itself. The host keeps `proof` to check `proveInvite`.
    let token = crypto::b64(&crypto::random::<32>());
    let proof = hex(&crypto::sha256(&[token.as_bytes()]));
    let invite_id = format!("inv_{}", hex(&crypto::random::<12>()));
    let now = now_ms();
    let invite = Invite {
        invite_id: invite_id.clone(),
        person_id: person.clone(),
        token_hash: proof.clone(),
        agents: agents.clone(),
        created_at: now,
        expires_at: now + INVITE_MS,
        used_at: None,
        revoked_at: None,
    };
    hub.store.put_invite(&invite)?;
    undo.invite = Some(invite_id.clone());
    hub.store.put_invite_rooms(&invite_id, rooms)?;
    // What this invite made, so that cancelling it unused takes exactly that back (`invite_undo`).
    let made: BTreeMap<String, String> =
        undo.agents.iter().filter_map(|(_, a)| agents.get(a).map(|role| (a.clone(), role.clone()))).collect();
    if undo.person.is_some() || !made.is_empty() {
        hub.store.put_invite_made(&InviteMade {
            invite_id: invite_id.clone(),
            person_id: person.clone(),
            made_person: undo.person.is_some(),
            agents: made,
            created_at: now,
        })?;
    }
    // Sealed with the token, so only the link opens it; one that can't be made leaves the invite with the generic text.
    let note = invite_preview::parse_note(b["note"].as_str())?;
    let content = invite_preview::build(hub, agents, rooms, note.as_deref(), invite.expires_at).await;
    let preview = invite_preview::seal(&token, &invite_id, &hub.identity.computer_id(), &content);
    let body = CreateInvite {
        invite_id: invite_id.clone(),
        token_hash: hex(&crypto::sha256(&[proof.as_bytes()])),
        expires_at: invite.expires_at,
        preview,
        addr_hash: None,
        for_user: None,
        made_base: None,
    };
    Ok(Reserved { invite, token, body })
}

/// The invite is posted and still live: the mirror of the person's agents, and the link.
fn finish_invite(hub: &Arc<Hub>, agents: &BTreeMap<String, String>, reserved: Reserved, undo: &Undo) -> Result<Value> {
    let Reserved { invite, token, .. } = reserved;
    let (invite_id, person) = (invite.invite_id.clone(), invite.person_id.clone());
    // Only now: a refused invite leaves the mirror as it was.
    let mut mirror = hub.store.person(&person).map(|p| p.agents).unwrap_or_default();
    mirror.extend(agents.clone());
    hub.store.set_person_agents(&person, &mirror)?;
    let mut made = hub.store.person(&person).map(|p| p.made).unwrap_or_default();
    for (_, agent) in &undo.agents {
        if !made.contains(agent) {
            made.push(agent.clone());
        }
    }
    hub.store.set_person_made(&person, &made)?;
    let cid = hub.identity.computer_id();
    let app_link = format!("{}://invite?c={cid}&i={invite_id}&t={token}", crate::environment::URL_SCHEME);
    // The secret rides in the fragment so it never reaches the web host's logs; no `r=` (the page knows its cloud).
    // The web client of the cloud this host is on: the production cloud serves it at kithbot.app/join, any other cloud has no web client unless `KITH_WEB_ORIGIN` names one.
    let cloud_url = cloud::url(&hub.store);
    let web_origin = match cloud_url.as_deref() {
        Some(u) if cloud::is_main_cloud(u) => Some(cloud::links_base(u)),
        _ => crate::environment::web_origin(),
    };
    let web_link = web_origin.map(|o| format!("{o}/join#c={cid}&i={invite_id}&t={token}"));
    // The cloud's page opens the app (or says how to get it); the token stays in the fragment here too.
    let page_link = cloud_url.map(|u| format!("{}/i/{cid}/{invite_id}#t={token}", cloud::links_base(&u)));
    let link = shared_link(page_link.as_deref(), web_link.as_deref(), &app_link);
    Ok(json!({"inviteId": invite_id, "link": link, "appLink": app_link, "kithLink": app_link, "webLink": web_link,
        "pageLink": page_link,
        "expiresAt": invite.expires_at, "personId": person}))
}

/// What the share sheets show as `link`: the page link first, because it opens the installed app (the page offers the
/// browser join to everyone else); then the web link (a configured web client); else the app link.
pub(super) fn shared_link<'a>(page: Option<&'a str>, web: Option<&'a str>, app: &'a str) -> &'a str {
    page.or(web).unwrap_or(app)
}

/// The invites, each with the rooms it names and whether each is done (joined, or the room was gone). A part not done
/// is waiting for the person to prove the invite, or for the room to take them.
fn invites(hub: &Hub) -> Result<Value> {
    let mut out = vec![];
    for invite in hub.store.invites()? {
        let mut row = serde_json::to_value(&invite)?;
        let rooms = hub.store.invite_rooms(&invite.invite_id);
        if !rooms.is_empty() {
            let parts: Vec<Value> = rooms
                .into_iter()
                .map(|room| {
                    let done = hub.store.invite_room_done(&invite.invite_id, &room);
                    let mut part = json!({"room": room, "done": done});
                    if !done {
                        part["waiting"] = json!(invite_room_waiting(hub, &invite, &room));
                    }
                    part
                })
                .collect();
            row["rooms"] = json!(parts);
        }
        out.push(row);
    }
    Ok(json!({"invites": out}))
}

/// Why a room part of an invite is not done yet, for the invites list: the same rows `invite_rooms::reconcile` reads.
fn invite_room_waiting(hub: &Hub, invite: &Invite, room: &str) -> String {
    if !invite_rooms::proved(hub, invite) {
        // A revoked person's membership is set aside, so it would read as never accepted.
        if hub.store.is_suspended(&invite.person_id) {
            return "not joined: the person's access was revoked".into();
        }
        let accepted = hub
            .store
            .memberships()
            .is_ok_and(|ms| ms.iter().any(|m| m.person_id == invite.person_id && m.invite_id == invite.invite_id));
        return if accepted {
            "not yet joined: no device has shown the invite".into()
        } else {
            "not yet joined: the invite isn't accepted".into()
        };
    }
    if invite_rooms::room_gone(hub, room) != Some(false) {
        return "room gone".into();
    }
    if !room_people::enabled(&hub.store) {
        return "not yet joined: people in rooms are turned off".into();
    }
    // A room that takes no people says so; the grant is the reason only when the room itself is fine.
    match room_people::room_agents(&hub.store, room) {
        Err(e) => format!("not yet joined: {e}"),
        Ok(_) => "not yet joined: the person isn't granted every agent in the room".into(),
    }
}

/// The owner's people list. Who a person is, their name, whether they are revoked and which agents they hold come
/// from kith-auth (`kith-auth people --json`, read through the CLI, so a person or member added there shows too); the
/// store only adds what kith-auth does not know: devices, membership, invites, projects, auto-bots. Read from
/// kith-auth directly rather than through `kith people ls`: it needs nothing that adds, and costs a second process.
/// A person only the store knows (kith-auth lost or renamed them) is left out: no access is shown that kith-auth
/// doesn't give. kith-auth unreadable is an error, never an empty list that reads as "nobody".
async fn people(hub: &Arc<Hub>) -> Result<Value> {
    let now = now_ms();
    let bin = account::bin().await.ok_or_else(|| anyhow!("can't list people: kith-auth wasn't found"))?;
    // Read and mirror under the lock `setPersonAccess` takes, so an older list never overwrites a newer copy.
    let (auth, changed) = {
        let _w = AUTH_WRITES.lock().await;
        let auth = crate::remote::members::auth_people_now(&bin).await.map_err(|e| {
            // A core that is down is not kith-auth being unreadable; say which it was.
            if e.downcast_ref::<super::authority::CoreDown>().is_some() {
                e.context("can't list people")
            } else {
                e.context("can't list people: kith-auth wasn't readable")
            }
        })?;
        let changed = crate::remote::members::mirror_agents(&hub.store, &auth);
        (auth, changed)
    };
    // Whoever mirrors a change first tells them: the 10 s look would find nothing left.
    resync_each(hub, &changed).await;
    let connected = hub.connected.locked().clone();
    let memberships = hub.store.memberships()?;
    let invites = hub.store.invites()?;
    let stored: BTreeMap<String, PersonRow> =
        hub.store.people()?.into_iter().map(|p| (p.person_id.clone(), p)).collect();
    // Looked up under every id a person is held under, which asks the core: only when a note exists at all.
    let mut undo_notes: BTreeMap<String, &str> = BTreeMap::new();
    if crate::remote::core_revokes::any_undo_note(hub) {
        for a in auth.iter().filter(|a| !a.owner && a.bot_of.is_empty()) {
            let ids = crate::remote::core_revokes::held_under(&a.id).await;
            if let Some(note) = crate::remote::core_revokes::undo_note(hub, &ids) {
                undo_notes.insert(a.id.clone(), note);
            }
        }
    }
    // The projects a person has through the groups they are in now: read-only, for the client to show "via group". Never
    // merged into `projects` (what setPersonAccess writes back) and never stored.
    // One read of the core's people for every row, then the synchronous seat check ([`projects_now`]): the live check
    // is for a launch, not for a list. A core that can't say leaves no group project listed.
    let mut group_projects: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    if let Some(held_rows) = crate::remote::core_revokes::held_rows().await {
        let access = crate::api::authority::HostData(&hub.store);
        for a in auth.iter().filter(|a| !a.owner && a.bot_of.is_empty()) {
            let ids = crate::remote::core_revokes::held_in_rows(&held_rows, &a.id).ids;
            let via = crate::agent::project_access::projects_now(&access, &hub.store, &a.id, &ids);
            let groups: Vec<Value> = via
                .into_iter()
                .filter_map(|(project, via)| match via {
                    crate::agent::project_access::Via::Group { room, name } => {
                        Some(json!({"project": project, "room": room, "roomName": name}))
                    }
                    crate::agent::project_access::Via::Individual => None,
                })
                .collect();
            group_projects.insert(a.id.clone(), groups);
        }
    }
    let mut rows: Vec<Value> = auth
        .iter()
        .filter(|a| !a.owner && a.bot_of.is_empty())
        .map(|a| {
            let host = stored.get(&a.id);
            let devices: Vec<Value> = hub
                .store
                .devices_of(&a.id)
                .unwrap_or_default()
                .into_iter()
                .map(|d| {
                    json!({"key": d.key, "name": d.name, "platform": d.platform, "lastSeenAt": d.last_seen_at,
                    "connected": connected.contains_key(&d.key)})
                })
                .collect();
            let joined = memberships.iter().find(|m| m.person_id == a.id);
            let waiting = invites.iter().filter(|i| i.person_id == a.id && i.open(now)).count();
            // `agents` is what they hold by their own row (what setPersonAccess edits); the `*` row is listed apart.
            let roles = |via: &str| -> BTreeMap<&str, &str> {
                a.agents.iter().filter(|r| r.via == via).map(|r| (r.agent.as_str(), r.role.as_str())).collect()
            };
            let (name, typed_name) = names::listed(&hub.store, &a.id, &a.name);
            json!({
                "personId": a.id, "name": name, "typedName": typed_name,
                "agents": roles("own"), "everyoneAgents": roles("everyone"),
                "projects": host.map(|p| p.projects.clone()).unwrap_or_default(),
                "groupProjects": group_projects.get(&a.id),
                // A pending person (shared with a contact who hasn't opened it yet) names the account they are for.
                "joined": joined.is_some(),
                "userId": joined.map(|m| m.user_id.clone()).or_else(|| hub.store.person_binding(&a.id).0),
                "membershipId": joined.map(|m| m.membership_id.clone()),
                "openInvites": waiting, "devices": devices, "createdAt": host.map(|p| p.created_at),
                "autoBots": host.is_some_and(|p| p.auto_bots),
                "revoked": a.revoked_at.is_some(),
                // The person's chat contact as last pulled, so a client tells paused from removed; null with none.
                "contact": contact_of(hub, a),
                // Set while an undo could not give back everything it should: what to do is in the text.
                "undoNote": undo_notes.get(&a.id),
            })
        })
        .collect();
    crate::chat::room_photo::add_to_people(hub, &mut rows).await;
    let mut listed = json!({"people": rows});
    if let Some((hash, _)) = crate::chat::room_photo::owners(&hub.store) {
        listed["ownerPhoto"] = hash.into();
    }
    if let Some(sky) = crate::chat::sky::owners(&hub.store) {
        listed["ownerSky"] = sky.into();
    }
    Ok(listed)
}

/// The `contact` of a `people` row: where the person's chat contact stands, from the account they are bound to (the
/// handle a revoked person keeps, as their binding waits in `suspended_*`). `removed` is an ended contact, `paused` a
/// live one whose person is revoked. None for a person with no account or no contact row.
fn contact_of(hub: &Hub, a: &crate::remote::members::AuthPerson) -> Option<Value> {
    if a.kith.is_empty() {
        return None;
    }
    let c = hub.store.contact_of_user(&a.kith)?;
    Some(json!({
        "userId": c.user_id, "contactId": c.contact_id, "live": c.live, "epoch": c.epoch, "pgen": c.pgen,
        "paused": c.live && a.revoked_at.is_some(), "removed": !c.live,
    }))
}

fn invited_person(hub: &Hub, id: &str) -> Result<PersonRow> {
    hub.store.person(id).ok_or_else(|| anyhow!("`{id}` isn't someone you invited"))
}

/// `invited_person`, and on a switched host also a person the core holds but the host never invited: one the owner
/// added from the terminal (`kith-auth person` + `member`) and `kith migrate --authority` imported. The People list
/// shows them, so the owner must be able to change their access. Only when switched: on a host that is not, the owner
/// can still run `kith-auth member` from the terminal, but on a switched one kith-auth exits 3 on the tombstone (G1),
/// so this is the only way in. The row made is `createInvite`'s (`put_person`, a repeat
/// keeps what is there, so two calls at once make one); it holds no access of its own. The owner, a bot and a revoked
/// person are refused as before.
pub(super) async fn invited_or_core_person(hub: &Hub, bin: &Path, id: &str) -> Result<PersonRow> {
    if let Some(p) = hub.store.person(id) {
        return Ok(p);
    }
    if super::authority::switched_now()
        && let Some(a) = crate::remote::members::auth_person(bin, id).await?
        && !a.owner
        && a.bot_of.is_empty()
        && a.revoked_at.is_none()
    {
        let name = if a.name.is_empty() { id } else { a.name.as_str() };
        hub.store.put_person(id, name)?;
        if let Some(p) = hub.store.person(id) {
            return Ok(p);
        }
    }
    invited_person(hub, id)
}

/// What a change of a person's agents ends, once their rows say what they may use. Under every id the host may hold them
/// under: a rename leaves their turns, bots and room stays under the old one. `lost` is that an agent was taken away: a
/// room turn they are part of runs on the meet of everyone's grant, so one of them losing an agent ends it, and its
/// cards go (adding an agent ends nothing). Changes no row, so it is safe to run again.
pub(super) async fn enforce_person_access(hub: &Arc<Hub>, id: &str, lost: bool) {
    let ids = crate::remote::core_revokes::held_under(id).await;
    // An agent taken away can unseat them from a group room, and with the seat goes its project.
    if lost {
        hub.recheck_project_access(&ids);
    }
    for held in ids {
        // A bot never has more than its owner: a turn on an agent the owner just lost stops now.
        super::botguests::enforce(hub, &held).await;
        // So does any other turn of theirs on an agent they may no longer use.
        stop_runs(hub, &held, true).await;
        if lost {
            hub.end_room_turns_and_cards_of(&held);
        }
    }
}

/// Tells `id`'s open apps to read again: after a change of their agents, the events that would say so (a stopped run's
/// last state included) are no longer theirs to hear. `persons` picks the streams (`roles::route`) and is never sent.
/// Also for every change `members::mirror_agents` finds ([`resync_each`]). Never call it under `AUTH_WRITES`:
/// `held_under` asks the core.
async fn resync_persons(hub: &Hub, id: &str) {
    let persons = crate::remote::core_revokes::held_under(id).await;
    // No open stream is fine.
    let _ = hub.events.send(json!({"type": "resync", "persons": persons}));
}

/// [`resync_persons`] for each person a mirror found changed.
pub(crate) async fn resync_each(hub: &Hub, ids: &[String]) {
    for id in ids {
        resync_persons(hub, id).await;
    }
}

/// The owner changes the name they see for a person, in kith-auth first and then here (the People list reads the
/// first, everything else the second). The id, the account name, handles, grants and invites stay, and nobody else is
/// shown this name.
async fn set_person_name(hub: &Arc<Hub>, b: &Value) -> Result<Value> {
    let id = str_arg(b, "person")?;
    let name = str_arg(b, "name")?.trim();
    if names::clean(name).as_deref() != Some(name) {
        bail!("A name is one line of at most 100 characters, without `@`.");
    }
    let bin = auth_bin().await?;
    let ids = crate::remote::core_revokes::held_under(id).await;
    let changed = {
        let _w = AUTH_WRITES.lock().await;
        // Checked first: `kith-auth person` makes an id it does not know.
        let person = crate::remote::members::auth_person(&bin, id).await?;
        let Some(person) = person.filter(|a| !a.owner && a.bot_of.is_empty()) else {
            bail!("`{id}` isn't someone you invited");
        };
        if hub.store.bot_guest_of_person(id).is_some() {
            bail!("`{id}` isn't someone you invited");
        }
        super::authority::run_auth(&bin, &["person", id, &format!("name={name}")]).await?;
        let mut rows: Vec<PersonRow> = ids.iter().filter_map(|i| hub.store.person(i)).collect();
        if rows.is_empty() {
            hub.store.put_person(id, name)?;
        }
        for row in &mut rows {
            hub.store.set_person_name(&row.person_id, name)?;
        }
        person.name != name || rows.iter().any(|r| r.name != name)
    };
    if changed {
        // Names are read at each read; no entry's rev moves. No open stream is fine.
        let _ = hub.events.send(json!({"type": "resync"}));
    }
    Ok(json!({"person": id, "name": names::name_of(&hub.store, id, names::View::Owner)}))
}

async fn set_person_access(hub: &Arc<Hub>, b: &Value) -> Result<Value> {
    let id = str_arg(b, "personId")?;
    let bin = auth_bin().await?;
    let person = invited_or_core_person(hub, &bin, id).await?;
    let changed_agents = !b["agents"].is_null();
    let mut warnings: Vec<String> = Vec::new();
    let mut lost_agent = false;
    // What their apps were told they may use differs, so they are told to read again.
    let mut tell = false;
    let mut projects_changed = false;
    // Everyone whose copy this call's mirror changed: `id`, and whoever's CLI-made change it was the first to find.
    let mut mirrored: Vec<String> = Vec::new();
    // Asked before the lock: it asks the core.
    let ids = if changed_agents { crate::remote::core_revokes::held_under(id).await } else { Vec::new() };
    // Boxed for CI's `large_futures`. It yields rather than returns, so a failure after the mirror still tells them.
    let written = Box::pin(async {
        let _w = AUTH_WRITES.lock().await;
        if changed_agents {
            let want = roles_of(&b["agents"])?;
            let copy = || hub.store.person(id).map(|p| p.agents);
            let before = copy();
            // What kith-auth says they hold by their own row, whoever made it (the owner may have added one with the
            // CLI): a read that fails stops here, before anything is changed. Until the switch the file is the
            // truth and the core a copy of it; on a switched host this read goes to the core.
            let held: BTreeMap<String, String> = crate::remote::members::auth_person(&bin, id)
                .await
                .context("couldn't read what kith-auth says they hold")?
                .ok_or_else(|| anyhow!("`{id}` isn't a person in kith-auth"))?
                .agents
                .into_iter()
                .filter(|r| r.via == "own")
                .map(|r| (r.agent, r.role))
                .collect();
            // An agent added, taken away or given another role is the owner's own decision from here: no invite's
            // cancel takes it back. One sent as they already hold it (a share to a project sends them all) keeps its
            // claim.
            let changed: Vec<&str> = want
                .iter()
                .filter(|(agent, role)| held.get(*agent) != Some(*role))
                .map(|(agent, _)| agent)
                .chain(held.keys().filter(|a| !want.contains_key(*a)))
                .map(String::as_str)
                .collect();
            hub.store.end_invite_claims(&ids, Some(&changed))?;
            // An agent taken away: a grant or a role change alone ends nothing in a room.
            lost_agent = held.keys().any(|a| !want.contains_key(a));
            let mut made = person.made.clone();
            // With KITH_CORE_AUTHORITY=1 the core is told after kith-auth, the order of kith-auth's own `mirror_to_core`
            // (M2-18a): the file is the truth until the switch, so a change that reached only the core would close the
            // gate and send the guard back to a file that never got it (a revoke undone). A mirror that fails is
            // logged: the file has the change, and the gate only closes until `core-migrate` imports it.
            // A switched host wrote the core already (`run_auth`): no second copy to make.
            let on_core = super::authority::mirrors_to_core() && !super::authority::switched_now();
            // A grant carries no per-agent budget: an old person with no limit over all their agents gets the default
            // before they get another agent, so a new agent never runs uncapped.
            crate::limits::default_person_cap(&bin, id).await.context("setting their monthly limit")?;
            for (agent, role) in &want {
                let had = roles::may_use(id, agent).await;
                grant(&bin, id, agent, role, !had).await.with_context(|| format!("giving {id} {agent}"))?;
                if on_core && let Err(e) = core_grant(id, agent, role, !had).await {
                    tracing::warn!(error = format!("{e:#}"), person = id, agent, "couldn't mirror a grant to the core");
                }
                if !had && !made.contains(agent) {
                    made.push(agent.clone());
                }
            }
            // An unticked own row goes, whoever made it; the `*` row is never touched from here. kith-auth refusing
            // (say the agent's folder is gone) must not stop the rest: it is reported, and the row stays in `made`
            // so a later change tries again.
            for agent in held.keys().filter(|a| !want.contains_key(*a)) {
                match super::authority::run_auth(&bin, &["member", agent, id, "--rm"]).await {
                    Ok(_) => {
                        made.retain(|m| m != agent);
                        if on_core && let Err(e) = core_revoke(id, agent).await {
                            tracing::warn!(
                                error = format!("{e:#}"),
                                person = id,
                                agent,
                                "couldn't mirror a revoke to the core"
                            );
                        }
                    }
                    Err(e) => warnings.push(format!("couldn't take {agent} away from {id}: {e:#}")),
                }
            }
            // The copy follows kith-auth, not what was asked: a row that wouldn't go still shows.
            match crate::remote::members::auth_people(&bin).await {
                Ok(auth) => {
                    mirrored = crate::remote::members::mirror_agents(&hub.store, &auth);
                }
                Err(e) => {
                    warnings.push(format!("couldn't read kith-auth after the change: {e:#}"));
                    hub.store.set_person_agents(id, &BTreeMap::new())?;
                }
            }
            hub.store.set_person_made(id, &made)?;
            // A role change shows only in the copy; an agent the `*` row still reaches, only in `lost_agent`.
            tell = lost_agent || copy() != before;
        }
        if !b["projects"].is_null() {
            let projects: Vec<String> =
                serde_json::from_value(b["projects"].clone()).context("`projects` is a list of project ids")?;
            hub.store.set_person_projects(id, &projects)?;
            projects_changed = true;
        }
        anyhow::Ok(())
    })
    .await;
    // Nothing below runs, so `id` is told here too: no later look finds a difference.
    if let Err(e) = written {
        resync_each(hub, &mirrored).await;
        return Err(e);
    }
    // `id` is told below, once their runs are stopped.
    mirrored.retain(|p| p != id);
    resync_each(hub, &mirrored).await;
    // An un-share cuts their runs in that project, the 1:1 ones too (their next launch drops it either way).
    if projects_changed {
        hub.recheck_project_access(&crate::remote::core_revokes::held_under(id).await);
    }
    if changed_agents {
        enforce_person_access(hub, id, lost_agent).await;
        // After the rows are written and the runs stopped, so what they read again is the new state.
        if tell {
            resync_persons(hub, id).await;
        }
        // The cards of what was shared hear the change (shareChanged, shareStopped), and an invite nobody can use goes.
        super::share::after_access_change(hub, id).await;
    }
    for w in &warnings {
        tracing::warn!(person = id, "{w}");
    }
    let mut out = json!({"person": hub.store.person(id)});
    if !warnings.is_empty() {
        out["warnings"] = json!(warnings);
    }
    Ok(out)
}

/// `revokePerson {personId}` / `unrevokePerson {personId}`: the owner's revoke and its undo (designs/revoke-person).
/// Revoke is one fact, the person's revoked state in kith-auth, which refuses them (and their bots) before any row;
/// no row is touched, so undo gives back exactly what they had (R1, R2, R4). A person with a Kith account is revoked
/// through the cloud first, which holds it on every Mac of the owner and refuses their app there (R6, R7); when the
/// cloud can't be reached the change is refused, never made here alone (R9). A person known only on this Mac (by a
/// Telegram or Discord handle), or while no account owns this Mac, is revoked here only. Who made the pause is kept, so a
/// later owner's list doesn't undo it; an undo here lifts it whoever made it. Also what `kith-auth person <id> --revoke`
/// calls on a Mac linked to the cloud. Owner history (memory, threads, costs) is never touched (R3). `revokePerson` takes a `mode`: `pause`
/// (the default) keeps the person's chat contact, `remove` ends it (phase 4a, [`contact_request`]); here the person's
/// access is cut the same either way.
async fn revoke_person(hub: &Arc<Hub>, id: &str, revoke: bool, mode: PersonRevokeMode) -> Result<Value> {
    let bin = auth_bin().await?;
    let who = match crate::remote::members::auth_person(&bin, id).await {
        Ok(who) => who.ok_or_else(|| {
            anyhow!(
                "`{id}` isn't a person on this computer, so nothing was changed. Check the name on the People list."
            )
        })?,
        // The record of who is who is out of reach (a switched Mac whose core is not running). A revoke still stops what
        // runs and takes their devices, from this host's own record: an invited person, never the owner or a bot. The
        // owner is told it is not done everywhere, and nothing of it reaches the cloud or the core until they try again.
        Err(e) if revoke && hub.store.person(id).is_some() && hub.store.bot_guest_of_person(id).is_none() => {
            tracing::warn!(error = format!("{e:#}"), person = id, "a revoke without the core: cut off here only");
            // Under the given id now; a former one is owed and cut once the core answers. Under the lock the undo takes,
            // as `local_revoke`'s failure branch: an undo between the cut and the owed row would leave the row behind it.
            {
                let _w = AUTH_WRITES.lock().await;
                cut_off_held(hub, id).await;
            }
            bail!(
                "{id} was cut off on this computer: their turns were stopped and their devices set aside. The Kith core \
                 isn't running, so the revoke is not complete yet; start it and revoke again to finish."
            );
        }
        Err(e) => return Err(unreadable(id, revoke, &e)),
    };
    if who.owner {
        if revoke {
            bail!("You can't revoke yourself.");
        }
        // Undo on the owner clears old data (an owner who was also revoked). It stays on this Mac: the cloud never holds
        // the owner (apply_revoked skips them), so there is nothing to post and no other computer to tell.
        let (core_updated, _) = local_revoke(hub, &bin, id, false).await.map_err(|e| unfinished(id, false, &e))?;
        return Ok(json!({"revoked": false, "everywhere": false, "coreUpdated": core_updated}));
    }
    if !who.bot_of.is_empty() {
        bail!("`{id}` is a bot of {}'s; revoke {} and it goes quiet with them.", who.bot_of, who.bot_of);
    }
    let owner = cloud::cloud_owner(hub);
    let everywhere = !who.kith.is_empty() && cloud::url(&hub.store).is_some() && owner != cloud::CloudOwner::Nobody;
    if everywhere {
        let (to, what) =
            if revoke { (path::HOST_REVOKE_PERSON, "revoked") } else { (path::HOST_UNREVOKE_PERSON, "restored") };
        let answered = cloud::post(hub, to, &contact_request(hub, &who.kith, revoke, mode)).await.map_err(|e| {
            anyhow!(
                "{id} wasn't {what}: a change to someone's access has to reach your other computers through the Kith \
                 cloud, and it couldn't be reached ({e:#}). Try again once this computer is online."
            )
        })?;
        if settle_contact(hub, id, &who.kith, answered).await? && !revoke {
            return undone_elsewhere(hub, &bin, id).await;
        }
    }
    let (core_updated, pending) = if who.kith.is_empty() {
        // Known only by a chat handle: the cloud knows nothing of them, so the owner's other computers hear it over Mac link.
        crate::remote::handle_revokes::owner_change(hub, &bin, &who, revoke).await
    } else {
        let maker = match &owner {
            _ if !everywhere => Some(MADE_HERE),
            cloud::CloudOwner::Account(owner) => Some(owner.as_str()),
            // The next pull names the owner and lists the pause.
            _ => None,
        };
        flip_here(hub, &bin, id, revoke, Some(Paused { account: &who.kith, maker })).await
    }
    .map_err(|e| unfinished(id, revoke, &e))?;
    // false: auth.json has it but the core's copy missed it (or may have); the owner runs it again once the core is up.
    let mut out = json!({"revoked": revoke, "everywhere": everywhere, "coreUpdated": core_updated});
    // The core took the revoke but could not finish stopping their runs: said to the owner, not only logged.
    if let Some(pending) = pending {
        out["revokePending"] = pending.into();
    }
    // A Remove ends their own connector accounts now (a pause keeps them). A failure is the sweep's to finish, since the
    // contact it ended is read on every pass.
    if revoke && mode == PersonRevokeMode::Remove {
        use crate::market::own_accounts::{RealCore, end_person};
        if let Err(e) = end_person(&hub.store, &RealCore, id).await {
            tracing::warn!(
                error = format!("{e:#}"),
                person = id,
                "couldn't end a removed person's own accounts yet; the sweep will"
            );
        }
    }
    Ok(out)
}

/// What the cloud is asked in a person's revoke or undo (§2.4, §2.6). A person with a contact this Mac has pulled is asked
/// with the mode and the generation it saw: a pause names the pause generation, a remove the contact epoch, and an undo
/// names what it undoes, the removal when the synced contact is ended and the pause (a resume) when it is live, never
/// guessed by the cloud. A person with no contact row (an older cloud, or an account that never accepted) is asked as
/// before 4a, with no mode, which the cloud reads as a pause that can't end a contact. So is a person who invited the
/// owner first: that contact is hers, the owner's Remove must never be sent as an end of it (the cloud would run a remove
/// of someone else's contact as a pause), and its undo is not the owner's to name an epoch for.
pub(super) fn contact_request(hub: &Hub, user_id: &str, revoke: bool, mode: PersonRevokeMode) -> PersonRevoke {
    let plain = PersonRevoke { user_id: user_id.to_owned(), ..Default::default() };
    let Some(c) = hub.store.contact_of_user(user_id) else { return plain };
    let removal = PersonRevoke { mode: Some(PersonRevokeMode::Remove), epoch: Some(c.epoch), ..plain.clone() };
    // Who ended it, as the cloud said; a legacy contact (no ender) is the owner's when the owner invited it.
    let ended_by_owner = c.ender.as_deref().map_or(c.mine, |e| e == "owner");
    if revoke {
        // Remove ends ANY contact, one the other account made too (people share: either side ends). A pause of a contact
        // this Mac knows is ended is a remove of that epoch: the cloud answers alreadyEnded, which counts.
        if mode == PersonRevokeMode::Remove || !c.live {
            return removal;
        }
    } else if !c.live {
        // An undo is the owner's only for what the owner ended; the other side's end is theirs to undo.
        return if ended_by_owner { removal } else { plain };
    }
    if c.mine { PersonRevoke { mode: Some(PersonRevokeMode::Pause), pgen: Some(c.pgen), ..plain } } else { plain }
}

/// Reads the cloud's answer to [`contact_request`]. A change it refused because the contact moved on (`staleEpoch`,
/// `stalePause`, or `removed` for a pause of an ended contact) changes nothing here: this Mac pulls to see the contact as
/// it is now and the owner is told to try again. A repeat of a change that stands (`alreadyEnded`) is a
/// success (`alreadyLive` too, but the caller then pulls instead of undoing, see [`undone_elsewhere`]), and so is an answer from a cloud that says nothing of contacts. A success is kept as the contact's state
/// until the next pull, so an undo straight after a remove names the epoch it ended.
async fn settle_contact(hub: &Arc<Hub>, id: &str, user_id: &str, answered: Value) -> Result<bool> {
    let answer = serde_json::from_value::<PersonRevoked>(answered)
        .unwrap_or_else(|_| PersonRevoked { ok: true, ..Default::default() });
    let moved_on =
        matches!(answer.status, Some(ContactChange::StaleEpoch | ContactChange::StalePause | ContactChange::Removed));
    if moved_on || !answer.ok {
        if let Some(base) = cloud::url(&hub.store)
            && let Err(e) = cloud::pull(hub, &base).await
        {
            tracing::warn!(
                error = format!("{e:#}"),
                person = id,
                "couldn't pull after the cloud's contact had moved on"
            );
        }
        bail!("Something changed, try again. Nothing was changed for {id}.");
    }
    hub.store.note_contact_answer(user_id, answer.epoch, answer.live, answer.pgen);
    Ok(answer.status == Some(ContactChange::AlreadyLive))
}

/// An undo the cloud answered `alreadyLive`: it was made elsewhere, and a pause may have followed it (the cloud's check
/// ignores the generation), so it is not run here. This Mac pulls and applies what the cloud lists, as every other Mac does,
/// and answers from that: restored when the cloud no longer lists the person as revoked, else the owner tries again.
async fn undone_elsewhere(hub: &Arc<Hub>, bin: &Path, id: &str) -> Result<Value> {
    if let Some(base) = cloud::url(&hub.store)
        && let Err(e) = cloud::pull(hub, &base).await
    {
        tracing::warn!(error = format!("{e:#}"), person = id, "couldn't pull after an undo made elsewhere");
    }
    let revoked = crate::remote::members::auth_person(bin, id).await?.is_none_or(|p| p.revoked_at.is_some());
    if revoked {
        bail!("Something changed, try again. Nothing was changed for {id}.");
    }
    Ok(json!({"revoked": false, "everywhere": true, "coreUpdated": true}))
}

/// The owner lifted `user`'s pause by account and the cloud no longer lists it: a pause another account made on this Mac is
/// lifted too. Nothing when the cloud still holds them, or when nobody here is paused.
pub(super) async fn lift_other_pauses(hub: &Arc<Hub>, user: &str) -> Result<()> {
    if hub.store.contact_of_user(user).is_some_and(|c| !c.live)
        || crate::remote::members::stored_revoked(&hub.store).iter().any(|u| u == user)
    {
        return Ok(());
    }
    let bin = auth_bin().await?;
    let people = crate::remote::members::auth_people(&bin).await?;
    if let Some(p) = people.iter().find(|p| p.kith == user && p.revoked_at.is_some() && !p.owner) {
        let paused = Paused { account: user, maker: None };
        flip_here(hub, &bin, &p.id, false, Some(paused)).await.map_err(|e| unfinished(&p.id, false, &e))?;
        return Ok(());
    }
    // Nobody to give back. Read again under the lock: a pull may have paused them since, and that pause keeps its row.
    let w = AUTH_WRITES.lock().await;
    let people = crate::remote::members::auth_people(&bin).await?;
    if people.iter().any(|p| p.kith == user && p.revoked_at.is_some()) {
        return Ok(());
    }
    hub.store.pause_lifted(&w, user)
}

/// What the owner reads when the record of who is who can't be read at all: nothing was changed, and what to do. The
/// core being down is said in plain words; any other reason follows as it was given.
fn unreadable(id: &str, revoke: bool, e: &anyhow::Error) -> anyhow::Error {
    let (did, again) = if revoke { ("revoked", "revoke") } else { ("restored", "undo the revoke") };
    if e.downcast_ref::<super::authority::CoreDown>().is_some() {
        anyhow!(
            "{id} was not {did}. Kith's core isn't running, so this computer can't tell who {id} is yet. Start it, \
             then {again} again."
        )
    } else {
        anyhow!(
            "{id} was not {did}: {e:#}. Nothing was changed; try again, and if it keeps failing, check that Kith is running."
        )
    }
}

/// What the owner reads when this computer's half of a revoke or undo was refused. A refused revoke has still stopped
/// what runs (`local_revoke` cuts first); a refused undo gave nothing back.
fn unfinished(id: &str, revoke: bool, e: &anyhow::Error) -> anyhow::Error {
    if revoke {
        anyhow!(
            "{id} was cut off on this computer (their turns were stopped and their devices set aside), but the revoke \
             didn't finish: {e:#}. Revoke again once that is sorted out."
        )
    } else {
        anyhow!("{id} was not restored: {e:#}. Nothing was given back on this computer; try the undo again.")
    }
}

/// This computer's half of a revoke or its undo, for the owner's own call, a change from the cloud and one from a paired
/// computer: kith-auth's revoked state, then what the host holds. A revoke cuts the person off at once (R5) and keeps
/// their devices, memberships and open invites for undo (R1, R2); an undo gives them back. Either repeats harmlessly.
/// True when the core's copy of the person took the change too; false when kith-auth warned that it didn't (logged here).
/// The second is what a switched core said it could not finish of the revoke order (`revokePending`), for the owner.
pub(crate) async fn local_revoke(hub: &Hub, bin: &Path, id: &str, revoke: bool) -> Result<(bool, Option<String>)> {
    flip_here(hub, bin, id, revoke, None).await
}

/// The Kith account of the person a press pauses or gives back, and whose pause it is (`store::pause_makers`; None: not
/// known yet). An undo takes every maker's row.
struct Paused<'a> {
    account: &'a str,
    maker: Option<&'a str>,
}

impl Paused<'_> {
    fn keep(&self, store: &Store, auth_writes: &tokio::sync::MutexGuard<'_, ()>, revoke: bool) -> Result<()> {
        match self.maker {
            _ if !revoke => store.pause_lifted(auth_writes, self.account),
            Some(maker) => store.pause_made(self.account, maker),
            None => Ok(()),
        }
    }
}

/// [`local_revoke`], and who made the pause in the flip's own hold: a pull that pauses the person right after an undo
/// writes its row after this one took them, never before (model `OwnerChange`, row split-rows).
async fn flip_here(
    hub: &Hub,
    bin: &Path,
    id: &str,
    revoke: bool,
    paused: Option<Paused<'_>>,
) -> Result<(bool, Option<String>)> {
    let (core_updated, pending) = {
        let w = AUTH_WRITES.lock().await;
        let said = super::authority::run_auth_noted(
            bin,
            &["person", id, if revoke { "--revoke" } else { "--unrevoke" }, "--local"],
        )
        .await;
        let said = match said {
            Ok((_, said)) => said,
            Err(e) => {
                // Switched or not (a switch may have landed a moment ago and kith-auth exits 3 on the tombstone): a
                // revoke that was not taken must still stop what runs (the host's half is fail-closed), and the owner
                // is told to run it again.
                if revoke {
                    cut_off_held(hub, id).await;
                }
                return Err(e);
            }
        };
        account::note_stderr(id, &said);
        // A miss only keeps someone paused until the next undo here; the change itself is made.
        if let Some(Err(e)) = paused.map(|p| p.keep(&hub.store, &w, revoke)) {
            tracing::warn!(error = format!("{e:#}"), person = id, "couldn't keep who paused a person");
        }
        if revoke {
            crate::remote::core_revokes::set_aside_held(hub, id).await;
        } else {
            // In the undo's own locked section: a cut still owed from a revoke without the core must not land after it.
            crate::remote::core_revokes::clear_owed(hub, id).await;
            // The give-back in the same hold as the unrevoke: after it, a re-revoke could land first and be undone.
            crate::remote::core_revokes::restore_held(hub, id).await;
        }
        let pending = said.lines().find(|l| l.contains("part of the revoke is pending")).map(str::to_owned);
        (!account::core_missed(&said), pending)
    };
    if revoke {
        cut_off_held(hub, id).await;
    }
    Ok((core_updated, pending))
}

/// Undo: what the revoke kept is back as it was.
pub(crate) fn restored(hub: &Hub, person: &str) {
    match hub.store.restore_person(person) {
        Ok(m) => tracing::info!(person, ?m, "an undone revoke gave back what it kept"),
        Err(e) => tracing::warn!(
            error = format!("{e:#}"),
            person,
            "couldn't give back a revoked person's devices and invites"
        ),
    }
    hub.auth_changed();
}

/// [`cut_off`] under every id the host may hold `person` under (`held_under`: a renamed person's rows, room stays and
/// room turns stay under the old id), as the undo gives back under every one. Just `person` when the core can't say
/// (it is down): the core shows no revoke then, so its poll's reconcile would never cut a former id. The cut is owed
/// instead (`core_revokes::owe_cut`), and the poll pays it under every id once the core answers, unless an undo clears
/// it first.
pub(crate) async fn cut_off_held(hub: &Hub, person: &str) {
    // A new revoke settles an earlier undo that could not finish: its note would be false now.
    // (Under the id given; the ids read just below are cleared with it.)
    crate::remote::core_revokes::clear_undo_note(hub, &[person.to_owned()]);
    let ids = match crate::remote::core_revokes::held(person).await {
        Ok(held) => held.ids,
        Err(e) => {
            tracing::warn!(
                error = format!("{e:#}"),
                person,
                "a revoke whose ids can't be read: cut by this id, the rest owed"
            );
            crate::remote::core_revokes::owe_cut(hub, person);
            vec![person.to_owned()]
        }
    };
    crate::remote::core_revokes::clear_undo_note(hub, &ids);
    for held in ids {
        cut_off(hub, &held).await;
    }
}

/// After `person` was revoked here (by the owner or from the cloud): every turn of theirs and of their bots stops, and
/// their devices go; their cards are withdrawn (R5).
pub(crate) async fn cut_off(hub: &Hub, person: &str) {
    // Their devices, memberships and open invites stop granting anything now and wait for an undo (R1, R2).
    match hub.store.suspend_person(person) {
        Ok(m) => tracing::info!(person, ?m, "a revoked person's devices, memberships and invites are kept for undo"),
        Err(e) => tracing::warn!(error = format!("{e:#}"), person, "couldn't set aside a revoked person's devices"),
    }
    hub.auth_changed();
    super::botguests::enforce(hub, person).await;
    stop_runs(hub, person, false).await;
    // Every room turn whose basis holds them ends (rooms with people, rule 12); the room persons those turns run as are
    // swept below with their own claims, helpers and doors (a run's id is the room's, not theirs).
    let room_turns = hub.end_room_turns_and_cards_of(person);
    // Their bots too, and the runs a restarted host no longer knows, found by their claims.
    let mut ids = vec![person.to_owned()];
    ids.extend(room_turns);
    ids.extend(hub.room_person_ids_of(person));
    ids.extend(
        hub.store
            .bot_guests()
            .unwrap_or_default()
            .into_iter()
            .filter(|g| g.state.live() && g.owner_person.as_deref() == Some(person))
            .map(|g| g.person_id),
    );
    sweep_asks(hub, &ids).await;
    super::botguests::sweep_claims(hub, ids, false).await;
    // Once nothing of theirs runs: the Claude Code temp folder their runs wrote in (<machine>/run/t/<id>).
    if let Some(bin) = account::bin().await
        && let Err(e) = super::authority::run_auth(&bin, &["person", person, "--clear-temp"]).await
    {
        tracing::warn!(error = format!("{e:#}"), person, "couldn't remove a revoked person's temp folder");
    }
}

/// Revoke and removal end what these people started and are owed (R5): their delegations (`kith ask` jobs, stopped, their
/// records settled, no answer delivered later) and mailboxes, and the wakes and waiters of their sessions.
pub(crate) async fn sweep_asks(hub: &Hub, persons: &[String]) {
    crate::delegation::end(&[], persons).await;
    let (state, persons) = (hub.terminal.env().state, persons.to_vec());
    crate::wake::blocking(move || crate::wake::withdraw_person(&state, &persons)).await;
}

/// Stops the turns `person` has running: chats of their bots and runs of their linked chat accounts. With
/// `only_denied` only those on an agent they may no longer use; otherwise all (the person is gone). Callers pass
/// invited people only, so the owner's own runs are never touched.
async fn stop_runs(hub: &Hub, person: &str, only_denied: bool) {
    for bot in hub.store.bots().unwrap_or_default() {
        if bot.deleted || bot.config.person.as_deref() != Some(person) {
            continue;
        }
        if only_denied {
            match bot.config.hq_agent.as_deref() {
                Some(agent) if !roles::may_use(person, agent).await => {}
                _ => continue,
            }
        }
        if let Err(e) = hub.send_cmd(&bot.config.id, Cmd::Stop) {
            tracing::warn!(error = format!("{e:#}"), person, "couldn't stop a turn");
        }
    }
    // Their cards end with the access (A7): all of them, or those of every agent they lost, chat or no chat.
    if only_denied {
        for agent in hub.store.cards_agents(person) {
            if !roles::may_use(person, &agent).await {
                crate::cards::withdraw_person(hub, person, Some(&agent));
            }
        }
    } else {
        crate::cards::withdraw_person(hub, person, None);
    }
    crate::channels::stop_person_runs(person, only_denied).await;
    // Runs a restarted host no longer knows: found by their claims. Their bots' runs too (a bot may use what its owner may).
    if only_denied {
        let mut ids = vec![person.to_owned()];
        ids.extend(
            hub.store
                .bot_guests()
                .unwrap_or_default()
                .into_iter()
                .filter(|g| g.state.live() && g.owner_person.as_deref() == Some(person))
                .map(|g| g.person_id),
        );
        super::botguests::sweep_claims(hub, ids, true).await;
    }
}

/// The kinds of entry in kith-auth's grants ledger: an escape card's "always" (a folder to read or write, a website) and
/// a person's own service grant.
const LEDGER_KINDS: &[&str] = &["read", "write", "domain", "service"];

/// `accessLedger {person?, agent?}`: the grants ledger (`kith-auth ledger --json`), every grant that outlives one run for
/// anyone but the owner, narrowed to one person, one agent, or both. Each entry is `{key, kind, agent, person, name,
/// target, since, approved_by}`; `key` is kith-auth's (`<kind>:<agent>:<person>:<target>`) and what `removeGrant` takes.
async fn access_ledger(b: &Value) -> Result<Vec<Value>> {
    let mut args = vec!["ledger", "--json"];
    for (field, flag) in [("person", "--person"), ("agent", "--agent")] {
        match &b[field] {
            Value::Null => {}
            Value::String(v) if !v.is_empty() && !v.starts_with('-') => args.extend([flag, v.as_str()]),
            _ => bail!("`{field}` is an id, or left out"),
        }
    }
    ledger(&args).await
}

async fn ledger(args: &[&str]) -> Result<Vec<Value>> {
    let bin = account::bin().await.ok_or_else(|| anyhow!("kith-auth wasn't found on this computer"))?;
    let out =
        super::authority::run_auth(&bin, args).await.map_err(|e| anyhow!("couldn't read the grants ledger: {e:#}"))?;
    serde_json::from_str(&out).context("kith-auth's ledger wasn't JSON")
}

/// `removeGrant {kind, key}`: takes one ledger entry away (`kith-auth ledger --rm <key>`) and answers `{removed}`, the
/// entry as it was listed. A key the ledger doesn't hold, one of another kind, or one kith-auth still lists afterwards
/// is refused. No sweep follows, as none exists for a grant: every launch reads the ledger afresh (`consumeAccess` for
/// access, kith-auth itself for a service), so the person's next run lacks it, and a run already going keeps what it
/// started with.
async fn remove_grant(kind: &str, key: &str) -> Result<Value> {
    if !LEDGER_KINDS.contains(&kind) {
        bail!("`kind` is read, write, domain or service");
    }
    let listed = ledger(&["ledger", "--json"]).await?;
    let entry = listed.into_iter().find(|e| e["key"] == key).ok_or_else(|| anyhow!("There's no such grant."))?;
    if entry["kind"] != kind {
        bail!("That grant isn't a `{kind}` one.");
    }
    let bin = account::bin().await.ok_or_else(|| anyhow!("kith-auth wasn't found on this computer"))?;
    {
        let _w = AUTH_WRITES.lock().await;
        super::authority::run_auth(&bin, &["ledger", "--rm", key])
            .await
            .map_err(|e| anyhow!("couldn't remove it: {e:#}"))?;
    }
    if ledger(&["ledger", "--json"]).await?.iter().any(|e| e["key"] == key) {
        bail!("kith-auth still lists it; it wasn't removed");
    }
    Ok(json!({"removed": entry}))
}

/// `addGuestSite {agent, host}`: every guest of the agent may connect to one more website (`kith-auth agent-access`), and
/// `{added}` is its ledger row. `host` is a host name or a pasted http(s) address. One that is kept already, by the package
/// or the owner, is answered as it is and nothing is written. Owner only (on neither the member nor the bot list) and, like
/// `removeGrant`, outside the contract. It applies from the guests' next message, as every launch reads the list afresh.
async fn add_guest_site(agent: &str, given: &str) -> Result<Value> {
    if !crate::limits::valid_agent(agent) || !agent_here(agent) {
        bail!("There's no agent called `{agent}`.");
    }
    let host = site_of(given)?;
    if let Some(row) = site_row(agent, &host).await? {
        return Ok(json!({"added": row}));
    }
    let bin = account::bin().await.ok_or_else(|| anyhow!("kith-auth wasn't found on this computer"))?;
    {
        let _w = AUTH_WRITES.lock().await;
        // kith-auth itself, not `run_auth`: it takes the write to the core on a switched computer.
        account::run(&bin, &["agent-access", agent, "domain", &host])
            .await
            .map_err(|e| anyhow!("couldn't add it: {e:#}"))?;
    }
    let row = site_row(agent, &host).await?.ok_or_else(|| anyhow!("kith-auth doesn't list it; it wasn't added"))?;
    Ok(json!({"added": row}))
}

async fn site_row(agent: &str, host: &str) -> Result<Option<Value>> {
    let key = format!("domain:{agent}:*:{host}");
    Ok(ledger(&["ledger", "--json", "--agent", agent]).await?.into_iter().find(|e| e["key"] == key.as_str()))
}

/// The host name in what a person typed or pasted, lower case: a name, or an http(s) address of which only the host is kept.
fn site_of(given: &str) -> Result<String> {
    let text = given.trim().to_ascii_lowercase();
    let host = match text.strip_prefix("https://").or_else(|| text.strip_prefix("http://")) {
        Some(rest) => {
            let at = rest.split(['/', '?', '#']).next().unwrap_or_default();
            // A port is dropped; a user part stays and is refused below, so an address can't pass for another site's.
            match at.rsplit_once(':') {
                Some((host, port)) if port.parse::<u16>().is_ok() => host,
                _ => at,
            }
        }
        None => &text,
    };
    if !kith_kernel::access::valid_domain(host) {
        bail!("That isn't a website name. Type one like example.org, or paste its address.");
    }
    if kith_kernel::webfence::local_name(host) {
        bail!("{host} only answers on your own network, so guests can't connect to it.");
    }
    Ok(host.to_owned())
}

/// Whether this computer has the agent, found as a launch finds it.
fn agent_here(agent: &str) -> bool {
    let env = |name: &str| {
        // Tests give the kernel its temp folders here, as `channels::hq::output` does for the tools.
        #[cfg(test)]
        if let Some((_, v)) = crate::channels::hq::TEST_ENV
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .find(|e| e.0 == name)
        {
            return Some(v.to_string_lossy().into_owned());
        }
        kith_kernel::paths::process_env(name)
    };
    let home = kith_kernel::paths::known_home().unwrap_or_default();
    let kernel = crate::kernel::current_kernel().unwrap_or_else(|| home.join("kith/kernel"));
    let folders = kith_kernel::paths::paths(&home, &kernel, &env);
    kith_kernel::launch::prompt::agent_dir(&folders, &kernel, agent).is_some()
}

/// `startChat`: an invited person's own chat with an agent granted to them (one per agent), made from the owner's bot
/// of that agent so it works in the agent's own folder with the agent's own prompt.
async fn start_chat(hub: &Arc<Hub>, caller: &Caller, b: &Value) -> Result<Value> {
    let Principal::Member(person) = principal(&hub.store, caller) else {
        bail!("Your chat with an agent is the one on the home screen.");
    };
    let agent = str_arg(b, "agent")?;
    if !roles::may_use(&person, agent).await {
        return Err(NotAllowed(format!("You don't have access to {agent}.")).into());
    }
    let mut answer = roles::shape_bot(&hub.store, json!({"bot": chat_with(hub, &person, agent).await?}));
    super::welcome::attach_chat(hub, &person, agent, &mut answer).await;
    Ok(answer)
}

/// `person`'s chat with `agent` (one per agent): the one they have, else a new one made from the owner's bot of that
/// agent. The caller has checked the person may use the agent. Shared with bot guests, whose runs are a person's too.
pub(super) async fn chat_with(hub: &Arc<Hub>, person: &str, agent: &str) -> Result<Value> {
    let (hub, person, agent) = (hub.clone(), person.to_owned(), agent.to_owned());
    tokio::task::spawn_blocking(move || chat_with_now(&hub, &person, &agent)).await?
}

/// [`chat_with`] for a caller already off the async threads (`deliver`, which reaches a person who has not opened the
/// agent yet).
pub(crate) fn chat_with_now(hub: &Arc<Hub>, person: &str, agent: &str) -> Result<Value> {
    // The app and a delivery may both find none: one of them makes it.
    static MAKING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _making = MAKING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let rows = hub.store.bots()?;
    let mine = |r: &&crate::store::BotRow| r.config.hq_agent.as_deref() == Some(agent) && r.is_hq_live();
    if let Some(row) = rows.iter().filter(mine).find(|r| r.config.person.as_deref() == Some(person)) {
        return Ok(hub.bot_json(row));
    }
    let template = rows
        .iter()
        .find(|r| r.config.hq_agent.as_deref() == Some(agent) && r.config.person.is_none() && r.is_hq_live())
        .ok_or_else(|| anyhow!("{agent} isn't set up on this computer."))?;
    let c = &template.config;
    let cfg = serde_json::from_value(json!({
        "id": "", "name": c.name, "description": c.description, "backend": "claude", "cwd": c.cwd,
        "hqAgent": agent, "permission": "default", "tasks": false, "connectors": [], "skills": [], "person": person,
    }))
    .expect("a valid bot");
    hub.create_bot(cfg)
}

#[cfg(test)]
mod site_tests {
    use super::site_of;

    #[test]
    fn a_name_or_a_pasted_address_gives_the_host_and_anything_else_is_refused() {
        for (given, host) in [
            ("example.org", "example.org"),
            ("  Docs.Example.ORG  ", "docs.example.org"),
            ("https://example.org/a/b?q=1#x", "example.org"),
            ("HTTP://Example.org:8080", "example.org"),
            ("https://example.org?next=https://other.example", "example.org"),
        ] {
            assert_eq!(site_of(given).unwrap(), host, "{given}");
        }
        for bad in [
            "",
            "example",
            "*.example.org",
            "10.0.0.1",
            "example.org/path",
            "example.org:443",
            "ftp://example.org",
            "https://",
            "https://user@example.org",
            "https://[::1]/",
            "https://example.org:x",
            "two words.example",
            "--rm",
            "printer.local",
            "https://nas.home.arpa/admin",
        ] {
            let said = site_of(bad).unwrap_err().to_string();
            assert!(said.ends_with('.') && !super::super::plain::leaks(&said), "{bad}: {said}");
        }
    }
}
