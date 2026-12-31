//! A person in a room asks the owner to let someone else in (multi-agent people, host half).
//!
//! `proposeRoomInvite {room, name, contact?}` (a member method) never creates anything: it writes ONE card, a Permission entry
//! in the room (`data.roomInvite`, the `room_hold` pattern: no card row, answered through `respondPermission`), "<person> asks to let
//! in <name>: Let them in / Not now". The room shows a "waiting on the owner" pointer beside it (`room_pointer`), and the
//! owner's Feed lists the card. Only the owner's answer creates an invite, through the owner's own `createInvite`:
//!
//! - **who may ask**: a person seated now (live) who was given at least one agent of the room (one who sits in the room only
//!   through an allow has nothing to pass on), and has fewer than [`CAP`] open proposals;
//! - **one card per room, proposer and name** (a repeat joins it); two people proposing the same name get one card each;
//! - **Let them in** makes an invite that gives the new person NO agent of its own: they are allowed the room agents the
//!   proposer holds in this room only (`room_access::allow`, the core's `people.roomGrant`, the fixed monthly cap), and the
//!   room part is added once those allows are there. So they reach those agents here and nowhere else, never more than she
//!   has, and Kai's agents never show in a stranger's Crew. The answer carries `createInvite`'s own reply, so the app shares the link; the link is
//!   never written to the card (it is a password) and the card keeps only `{inviteId, personId}`. A name Kai already knows
//!   is not invited again: the answer seats that person in the room (`room_people::add_person`);
//! - **Not now** closes the card; the room is told the owner said not now;
//! - the answer asks again what was true at the proposal: she is still seated and still has an agent to pass on, the room
//!   still takes people, and the name still means a new person (or the same known one), else the card closes "ask again";
//! - her revoke, her removal or her leaving closes her open cards ([`drop_person`], [`drop_left`]). An invite already made is
//!   the owner's to revoke from his invites; closing the card never touches it.

use super::names::{self, View};
use super::room_access;
use super::room_people::{self, live_seat_held, room_agents};
use crate::api::roles::may_use;
use crate::hub::Hub;
use crate::remote::core_revokes::held;
use crate::remote::push::{self, AlertKind};
use crate::store::{Entry, EntryKind, Lane, Store};
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::sync::Arc;

/// The most open proposals one person may have: a member cannot bury the owner's Feed.
pub const CAP: usize = 5;

/// What a proposal's name and contact may hold, so a card stays a card.
const NAME_MAX: usize = 80;
const CONTACT_MAX: usize = 200;

/// One proposal or answer at a time: the one-card-per-name rule and the answered-once rule are checks then writes.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn refused(why: &str) -> anyhow::Error {
    crate::api::devices::NotAllowed(why.to_owned()).into()
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// Who the owner calls a name.
#[derive(Debug, PartialEq, Eq)]
enum Known {
    Nobody,
    One(String),
    /// Nobody is seated by a name two people go by.
    Many,
}

impl Known {
    fn one(self) -> Option<String> {
        match self {
            Self::One(person) => Some(person),
            Self::Nobody | Self::Many => None,
        }
    }
}

/// The people the owner gave this name. Keyed on the owner's own label only, never an account name: an account names
/// itself, and what matches here is seated.
fn named(store: &Store, name: &str) -> Known {
    let mut found = store
        .people()
        .unwrap_or_default()
        .into_iter()
        .filter(|p| same_name(&p.name, name) && store.bot_guest_of_person(&p.person_id).is_none());
    match (found.next(), found.next()) {
        (None, _) => Known::Nobody,
        (Some(p), None) => Known::One(p.person_id),
        _ => Known::Many,
    }
}

/// The proposals still waiting for the owner.
fn pending(hub: &Hub) -> Vec<Entry> {
    hub.store.pending_room_invites()
}

fn proposer_in(e: &Entry, ids: &[String]) -> bool {
    e.data["roomInvite"]["person"].as_str().is_some_and(|p| ids.iter().any(|i| i == p))
}

/// The monthly cap each room allow carries, as the card says it.
fn money() -> String {
    format!("${:.0}", room_access::FALLBACK_BUDGET)
}

/// The agents' display names as the room's bots show them (Crew), in `agents` order. An agent with no bot in the room
/// stands for its own id.
fn display_names(hub: &Hub, room: &str, agents: &[String]) -> Vec<String> {
    let members: Vec<_> = hub
        .store
        .bot(room)
        .ok()
        .flatten()
        .map(|g| g.config.members)
        .unwrap_or_default()
        .iter()
        .filter_map(|id| hub.store.bot(id).ok().flatten())
        .map(|b| b.config)
        .collect();
    agents
        .iter()
        .map(|a| {
            members
                .iter()
                .find(|m| m.hq_agent.as_deref() == Some(a.as_str()))
                .map_or_else(|| a.clone(), |m| m.name.clone())
        })
        .collect()
}

/// The card's words and answers. Group-room text names agents by display name, never by id (`shown` runs parallel to `agents`).
#[allow(clippy::too_many_arguments, reason = "the card's whole content, from one place")]
fn card(
    room: &str,
    room_name: &str,
    proposer: &str,
    name: &str,
    contact: Option<&str>,
    known: Option<&str>,
    agents: &[String],
    shown: &[String],
    room_gen: i64,
    proposer_name: &str,
) -> Value {
    let allow_name = if name.trim().is_empty() { "Let in".to_owned() } else { format!("Let {} in", name.trim()) };
    let new = if known.is_some() { "one of your people" } else { "new person" };
    let gives = if known.is_some() {
        "they already have their own access".to_owned()
    } else {
        format!("can use {} here, up to {} a month", shown.join(", "), money())
    };
    json!({
        "author": room, "approver": "owner", "person": proposer, "personName": proposer_name, "room": room,
        "title": format!("{proposer_name} asks you to let {name} in"),
        "detail": format!(
            "{name} ({new}) joins {room_name} · {gives}, and nowhere else. {} Not now leaves it as it is.",
            contact.map(|c| format!("Contact: {c}.")).unwrap_or_default()
        ),
        "toolKind": "roomInvite", "status": "pending",
        "options": [
            {"optionId": "allow", "name": allow_name, "kind": "roomInvite"},
            {"optionId": "notnow", "name": "Not now", "kind": "roomInvite"},
        ],
        "roomInvite": {"room": room, "person": proposer, "name": name, "contact": contact, "known": known, "agents": agents, "gen": room_gen},
    })
}

/// `proposeRoomInvite`: `person` (a member) asks the owner to let `name` into `room`. Returns whether it joined a card
/// already open; never says whether the name is someone the owner knows.
pub async fn propose(hub: &Arc<Hub>, person: &str, room: &str, name: &str, contact: Option<&str>) -> Result<Value> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > NAME_MAX {
        bail!("Give the name of the person to invite (up to {NAME_MAX} characters).");
    }
    let contact = contact.map(str::trim).filter(|c| !c.is_empty());
    if contact.is_some_and(|c| c.chars().count() > CONTACT_MAX) {
        bail!("That contact is too long (up to {CONTACT_MAX} characters).");
    }
    let ids = held(person).await.map_err(|e| e.context("This computer couldn't check who you are; try again."))?;
    let seat =
        live_seat_held(&hub.store, person, &ids, room).await.ok_or_else(|| refused("You aren't in that room."))?;
    let mut given = Vec::new();
    for agent in &seat.agents {
        if may_use(person, agent).await {
            given.push(agent.clone());
        }
    }
    if given.is_empty() {
        return Err(refused("Only someone given one of this room's agents can invite."));
    }
    let _one = ONE_AT_A_TIME.lock().await;
    let mine: Vec<Entry> = pending(hub).into_iter().filter(|e| proposer_in(e, &seat.ids)).collect();
    if mine.iter().any(|e| {
        e.data["roomInvite"]["room"] == room
            && same_name(e.data["roomInvite"]["name"].as_str().unwrap_or_default(), name)
    }) {
        return Ok(json!({"proposed": true, "repeat": true}));
    }
    if mine.len() >= CAP {
        return Err(refused("You have too many invitations waiting for the owner; wait for an answer."));
    }
    let Some(row) = hub.store.bot(room)?.filter(|r| !r.deleted) else {
        return Err(refused("You aren't in that room."));
    };
    // The card is the owner's; the pointer is a line of the room.
    let proposer_name = names::name_of(&hub.store, &seat.under, View::Owner);
    let room_name_of = names::name_of(&hub.store, &seat.under, View::Room);
    let data = card(
        room,
        &row.config.name,
        &seat.under,
        name,
        contact,
        named(&hub.store, name).one().as_deref(),
        &given,
        &display_names(hub, room, &given),
        hub.store.room_gen(room),
        &proposer_name,
    );
    let Some(entry) = hub.add_entry(&Lane::main(room), EntryKind::Permission, hub.store.max_turn(room), &data) else {
        bail!("Couldn't save the invitation; try again.");
    };
    let owner = hub.owner_name(&given[0]).await;
    let mut pointer = super::room_pointer::data_waiting(&entry.id, name, "owner", owner.as_deref(), &Value::Null);
    pointer["kind"] = "roomInvite".into();
    pointer["proposer"] = room_name_of.clone().into();
    names::mark_room(&mut pointer);
    pointer["invitee"] = name.into();
    pointer["text"] =
        format!("{room_name_of} wants to invite {name} · waiting on {}", owner.as_deref().unwrap_or("the owner"))
            .into();
    hub.add_entry_from(
        &Lane::main(room),
        EntryKind::Notice,
        hub.store.max_turn(room),
        &pointer,
        Some(hub.store.room_gen(room)),
    );
    push::notify(
        hub,
        &row.config,
        None,
        data["title"].as_str().unwrap_or_default(),
        data["detail"].as_str().unwrap_or_default(),
        AlertKind::NeedsInput,
    );
    Ok(json!({"proposed": true, "repeat": false}))
}

fn close(hub: &Hub, e: &Entry, status: &str, selected: &str, outcome: Option<&str>) {
    let mut data = e.data.clone();
    data["status"] = status.into();
    data["selected"] = selected.into();
    if let Some(o) = outcome {
        data["outcome"] = o.into();
    }
    hub.set_entry(&e.id, &data);
}

/// A line in the room, stamped with the gen of the proposal (a person who came later is not told of it: R1).
fn say(hub: &Hub, e: &Entry, text: &str) {
    let a = &e.data["roomInvite"];
    let Some(room) = a["room"].as_str() else { return };
    let data = json!({"text": text, "author": "", "final": true, "unanswered": true});
    hub.add_entry_from(&Lane::main(room), EntryKind::Agent, hub.store.max_turn(room), &data, a["gen"].as_i64());
}

/// Closes `e` because the question no longer holds, and says so to the owner on the card.
fn ask_again(hub: &Hub, e: &Entry, why: &str) -> Value {
    close(hub, e, "cancelled", "", Some(why));
    json!({"closed": true})
}

/// The owner's answer (`respondPermission`). Answered once however many devices send it.
pub async fn respond(hub: &Arc<Hub>, card: &Entry, option: Option<&str>, by: &str) -> Result<Value> {
    if by != "owner" {
        bail!("Only the owner answers this.");
    }
    let _one = ONE_AT_A_TIME.lock().await;
    let Some(e) = hub.store.entry(&card.id).filter(|h| h.data["status"] == "pending") else {
        return Ok(json!({"closed": true}));
    };
    let a = e.data["roomInvite"].clone();
    let (room, person, name) = (
        a["room"].as_str().unwrap_or_default(),
        a["person"].as_str().unwrap_or_default(),
        a["name"].as_str().unwrap_or_default(),
    );
    let owner = match a["agents"].get(0).and_then(Value::as_str) {
        Some(agent) => hub.owner_name(agent).await,
        None => None,
    }
    .unwrap_or_else(|| "The owner".into());
    match option.unwrap_or("notnow") {
        "notnow" => {
            close(hub, &e, "answered", "notnow", None);
            say(hub, &e, &format!("{owner} said not now to inviting {name}."));
            Ok(json!({}))
        }
        "allow" => allow(hub, &e, &a, room, person, name, &owner).await,
        _ => bail!("That isn't one of the choices on this card."),
    }
}

async fn allow(
    hub: &Arc<Hub>,
    e: &Entry,
    a: &Value,
    room: &str,
    person: &str,
    name: &str,
    owner: &str,
) -> Result<Value> {
    let Ok(ids) = held(person).await else { bail!("This computer couldn't check who they are; try again.") };
    if live_seat_held(&hub.store, person, &ids, room).await.is_none() {
        return Ok(ask_again(hub, e, "They are no longer in the room."));
    }
    let Ok(in_room) = room_agents(&hub.store, room) else {
        return Ok(ask_again(hub, e, "The room can't take people any more."));
    };
    // Only what the proposer still has, and the room still has: she can never pass on more than she holds.
    let mut agents = std::collections::BTreeMap::new();
    for agent in a["agents"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        if in_room.iter().any(|r| r == agent) && may_use(person, agent).await {
            agents.insert(agent.to_owned(), "guest".to_owned());
        }
    }
    if agents.is_empty() {
        return Ok(ask_again(hub, e, "They have no agent of this room to share any more."));
    }
    let known_now = match named(&hub.store, name) {
        Known::Many => {
            return Ok(ask_again(hub, e, "More than one of your people goes by that name: add them from People."));
        }
        found => found.one(),
    };
    if known_now.as_deref() != a["known"].as_str() {
        return Ok(ask_again(hub, e, "Who this name means changed: ask again."));
    }
    let mut data = e.data.clone();
    let reply = if let Some(existing) = known_now {
        // The owner already knows them: no new invite, they are seated in this room (the same step the owner's own add takes).
        room_people::add_person(hub, room, &existing).await?;
        data["roomInvite"]["personId"] = existing.clone().into();
        json!({"seated": true, "personId": existing, "name": name})
    } else {
        // Room-only access: the invite gives NO agent of its own. The person is then allowed each agent in this room only
        // (the core's `people.roomGrant`, #1522's allow with its fixed monthly cap), and the room part is added last, so
        // the join at the proof finds the allows already there.
        if !crate::api::authority::switched_now() {
            bail!(
                "Letting someone in with access to this room only needs the Kith core as the authority; it isn't on this computer yet."
            );
        }
        let made = crate::api::people::create_invite(hub, &json!({"name": name, "agents": {}})).await?;
        let invite = made["inviteId"].as_str().unwrap_or_default().to_owned();
        let new_person = made["personId"].as_str().unwrap_or_default().to_owned();
        for agent in agents.keys() {
            if let Err(e) = room_access::allow(hub, room, &new_person, agent, room_access::FALLBACK_BUDGET).await {
                let _ = crate::api::invite_undo::revoke_invite(hub, &invite).await;
                room_access::forget_person(&hub.store, std::slice::from_ref(&new_person));
                return Err(e.context("Couldn't give them access to this room, so no invite was made"));
            }
        }
        if let Err(e) = hub.store.put_invite_rooms(&invite, &[room.to_owned()]) {
            // The allows are written already: undo them like a failed allow, so no half-made invite is left.
            let _ = crate::api::invite_undo::revoke_invite(hub, &invite).await;
            room_access::forget_person(&hub.store, std::slice::from_ref(&new_person));
            return Err(e.context("Couldn't save the invite's room, so no invite was made"));
        }
        data["roomInvite"]["inviteId"] = made["inviteId"].clone();
        data["roomInvite"]["personId"] = made["personId"].clone();
        let mut out = made;
        out["name"] = name.into();
        out["contact"] = a["contact"].clone();
        out
    };
    data["status"] = "answered".into();
    data["selected"] = "allow".into();
    hub.set_entry(&e.id, &data);
    say(hub, e, &format!("{owner} let {name} in."));
    Ok(reply)
}

fn close_where(hub: &Hub, ids: &[String], room: Option<&str>, why: &str) {
    for e in pending(hub) {
        if proposer_in(&e, ids) && room.is_none_or(|r| e.data["roomInvite"]["room"] == r) {
            close(hub, &e, "cancelled", "", Some(why));
        }
    }
}

/// A revoke or a removal of the person (under any of `ids`): their open proposals close. An invite already made stays.
pub fn drop_person(hub: &Hub, ids: &[String]) {
    close_where(hub, ids, None, "They no longer have access.");
}

/// The person (under any of `ids`) left `room`, or the owner took them out: their open proposals for it close.
pub fn drop_left(hub: &Hub, room: &str, ids: &[String]) {
    close_where(hub, ids, Some(room), "They left the room.");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_belongs_to_the_room_and_only_the_owner_answers() {
        let c = card(
            "room-1",
            "5 Dec demo",
            "jas",
            "Ben",
            Some("ben@x.io"),
            None,
            &["video".into()],
            &["Video".into()],
            3,
            "Jasmine",
        );
        assert_eq!(c["author"], "room-1");
        assert_eq!(c["approver"], "owner");
        assert_eq!(c["title"], "Jasmine asks you to let Ben in");
        assert_eq!(c["options"][0]["optionId"], "allow");
        assert_eq!(c["options"][0]["name"], "Let Ben in");
        assert_eq!(c["options"][1]["name"], "Not now");
        let d = c["detail"].as_str().unwrap();
        assert!(
            d.contains("can use Video here, up to $10 a month") && d.contains("ben@x.io") && d.contains("new person"),
            "{d}"
        );
        assert!(!d.contains("video"), "the lowercase id never reaches the text: {d}");
        assert_eq!(c["roomInvite"]["agents"], json!(["video"]), "the stored ids are unchanged");
    }

    #[test]
    fn the_detail_names_each_agent_by_display_name_in_order() {
        let c = card(
            "room-1",
            "5 Dec demo",
            "jas",
            "Ben",
            None,
            None,
            &["house".into(), "coder".into()],
            &["House".into(), "Coder".into()],
            3,
            "Jasmine",
        );
        let d = c["detail"].as_str().unwrap();
        assert!(d.contains("can use House, Coder here"), "{d}");
    }

    #[test]
    fn names_are_the_same_whatever_their_case_and_spaces() {
        assert!(same_name(" Ben ", "ben"));
        assert!(!same_name("Ben", "Benny"));
    }

    #[test]
    fn a_name_two_people_go_by_matches_neither_and_an_account_name_matches_nobody() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        store.put_person("guest-000001", "Ben").unwrap();
        store.set_account_name("guest-000001", "Robin").unwrap();
        assert_eq!(named(&store, "ben"), Known::One("guest-000001".to_owned()));
        assert_eq!(named(&store, "Robin"), Known::Nobody);
        store.put_person("guest-000002", "Ben").unwrap();
        assert_eq!(named(&store, "Ben"), Known::Many);
    }
}
