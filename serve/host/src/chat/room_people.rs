//! People in a group room (rooms with people, design 2026-11-12): who is let in, and when.
//!
//! A person's stay is a row in the host store (`store::room_people`) whose gen is the `seq` of its `personJoined` /
//! `personLeft` line in the room's main lane, written with the line under [`group::membership_lock`], the lock a bot's
//! join and a room edit already use, so the room has one lock and one gen space.
//!
//! Whether a person may be there is never stored. [`room_member_may`] asks the authority live (`room_access::standing`, which
//! answers for the switched core and for kith-auth alike): an open stay AND a given or allowed agent of the room now. A revoke
//! writes no room row, so an undo gives back exactly what was there.
//!
//! The room's people are Kai's to set (owner-only methods in `api/room_people.rs`), and the whole feature is behind the
//! host setting [`FLAG`], on unless Kai sets it off.
//!
//! A person is one identity across every id the core lists for them (R-rename, design 2026-11-16-rooms-rename): on a
//! switched Mac a rename leaves the host's rows under the old id. So every step here first reads the person's ids
//! ([`held`], an async core call, before the membership lock): a join writes the stay under their FIRST id and checks
//! "already in" over all of them, and a removal or a leave ends every stay and marks every waiting invite room part
//! under any of them. Two joins that read the ids on either side of a rename still write one stay (`RoomsRename.tla`).

use super::group::membership_lock;
use super::names::{self, Stored, View};
use crate::hub::Hub;
use crate::remote::core_revokes::{Held, held};
use crate::store::{Stay, Store};
use anyhow::{Context as _, Result, bail};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::Arc;

/// The host setting (kv, read each time) that lets a person be added to a room. On unless it is `off`, `false` or `0`
/// (the room-person turns exist, so it is on by default; the setting stays as Kai's way to turn it off).
pub const FLAG: &str = "rooms.people";

pub fn enabled(store: &Store) -> bool {
    !matches!(store.kv_get(FLAG).as_deref().map(str::trim), Some("off" | "false" | "0"))
}

/// What a join or a leave did: the room's gen after it, and whether it changed anything (a repeat does not).
#[derive(Debug, PartialEq, Eq)]
pub struct Change {
    pub room_gen: i64,
    pub changed: bool,
}

/// The agents of the room's members, sorted and without repeats. A room takes people only when every member is a Kith
/// agent bot and there is at least one: a bot guest reads by seq floor, not by gen, and a room with no agent leaves
/// nothing for the live check to fail (a revoked person would read it). Errors say why, for Kai.
pub(crate) fn room_agents(store: &Store, room: &str) -> Result<Vec<String>> {
    let Some(group) = store.bot(room)?.filter(|r| !r.deleted && r.config.is_group()) else {
        bail!("That isn't a group room.");
    };
    let mut agents = BTreeSet::new();
    for id in &group.config.members {
        if store.bot_guest(id).is_some() {
            bail!("A room with people takes only Kith agents; {id} is an outside bot.");
        }
        match store.bot(id)?.filter(|b| !b.deleted) {
            None => {}
            Some(bot) => match bot.config.hq_agent {
                Some(agent) => {
                    agents.insert(agent);
                }
                None => bail!("A room with people takes only Kith agents; {} isn't one.", bot.config.name),
            },
        }
    }
    if agents.is_empty() {
        bail!("A room with no Kith agent takes no people.");
    }
    Ok(agents.into_iter().map(String::from).collect())
}

/// The room's open people and its gen, read together under the membership lock (so no join or leave lands between).
pub fn people_and_gen(store: &Store, room: &str) -> (Vec<String>, i64) {
    let _members = membership_lock();
    (store.room_open_people(room), store.room_gen(room))
}

/// What a live check found: the open stay's `joined_gen` (the gen an entry must have come from for the person to see
/// it), the room's agents the check asked about, the id the stay is under, and every id of the person.
#[derive(Debug, PartialEq, Eq)]
pub struct Seat {
    pub joined: i64,
    pub agents: Vec<String>,
    /// The id the open stay is under (the person's first id): what a synchronous re-check under the lock looks at.
    pub under: String,
    /// Every id of the person: a revoke that set any of them aside refuses a write.
    pub ids: Vec<String>,
}

/// [`room_member_may`] with what it found. `None` when `person` has no open stay under any of their ids, the room
/// takes no people, any agent in it is a no (or could not be asked), or their ids could not be read. Never stored.
pub async fn live_seat(store: &Store, person: &str, room: &str) -> Option<Seat> {
    live_seat_held(store, person, &held(person).await.ok()?, room).await
}

/// [`live_seat`] with the person's ids already read (one read for many rooms: `myRooms`).
pub async fn live_seat_held(store: &Store, person: &str, held: &Held, room: &str) -> Option<Seat> {
    let (under, joined) = store.room_open_stay(room, &held.ids)?;
    let agents = room_agents(store, room).ok()?;
    let may = may_run_one(person, &held.ids, room, &agents).await;
    seated(store, &held.ids, may).then(|| Seat { joined, agents, under, ids: held.ids.clone() })
}

/// Whether the core lets `person` run at least one of `agents` (the room's agents now) in `room`: given it, or allowed it
/// in this room by the owner (`room_access::standing`). Asks about every agent, and records which ones were `Allowed`
/// for the synchronous check ([`super::room_access::allowed_now`]), unless a take-back or removal landed while it asked.
async fn may_run_one(person: &str, ids: &[String], room: &str, agents: &[String]) -> bool {
    let taken = super::room_access::epoch(room);
    let mut may = false;
    let mut allowed = BTreeSet::new();
    for agent in agents {
        match super::room_access::standing(person, agent, room).await {
            Some(super::room_access::Standing::Given) => may = true,
            Some(super::room_access::Standing::Allowed) => {
                may = true;
                allowed.insert(agent.clone());
            }
            Some(super::room_access::Standing::Reader) | None => {}
        }
    }
    super::room_access::note_allowed(room, ids, &allowed, taken);
    may
}

/// The one seat rule, for the live check above and the synchronous one ([`super::room_post::seat_now`]): not set aside under
/// any of the person's ids (a fact about the person, never only "every agent answers no"), and the core lets her run at
/// least one agent in the room now (`may_run`: given, or allowed in this room). An agent she was not given is met in the
/// room as its reader, so it does not keep her out, nor does it seat her.
pub fn seated(store: &Store, ids: &[String], may_run: bool) -> bool {
    !ids.iter().any(|id| store.is_suspended(id)) && may_run
}

/// Whether `person` may be in `room` right now: an open stay AND the live standing Given or Allowed for one agent in it,
/// and a room that takes people at all. Never stored; fails closed on any doubt. The member side asks this before
/// every read, post and event (the events through `Authority`, which answers the same question synchronously).
pub async fn room_member_may(store: &Store, person: &str, room: &str) -> bool {
    live_seat(store, person, room).await.is_some()
}

fn notice(store: &Store, held: &Held, joined: bool) -> Value {
    let person = held.first.as_str();
    // The room's line, so never the owner's own name for them; the owner's copy is named again on each read.
    let name = names::shown_name(store, &held.ids, Stored::NONE, View::Room);
    let kind = if joined { "personJoined" } else { "personLeft" };
    let text = names::membership_line(joined, &name);
    let mut line = json!({"notice": kind, "person": {"id": person, "name": name}, "style": "info", "text": text});
    names::mark_room(&mut line);
    line
}

/// Whether `person` can be a room person at all: Kai is never one (the room's basis is its non-owner people), nor a
/// room person's own id.
fn check_person(person: &str) -> Result<&str> {
    let person = person.trim();
    if person.is_empty() || person == "owner" || person.starts_with("room-") {
        bail!("That can't be added to a room's people.");
    }
    Ok(person)
}

/// Adds `person` to `room`: one step, one new gen. Refused while the setting is off, for the owner and `room-` ids,
/// for a room that takes no people ([`room_agents`]), and for a person not granted any agent in it, asked live. A
/// person already in the room changes nothing and bumps no gen.
pub async fn add_person(hub: &Arc<Hub>, room: &str, person: &str) -> Result<Change> {
    add_person_for(hub, room, person, None).await
}

/// [`add_person`] for the room part of invite `part`: the same checks and the same step, with the part's done mark
/// written in that step's transaction, so a removal that follows can't be undone by a later prove.
pub async fn add_person_for(hub: &Arc<Hub>, room: &str, person: &str, part: Option<&str>) -> Result<Change> {
    if !enabled(&hub.store) {
        bail!("People in rooms aren't turned on.");
    }
    let person = check_person(person)?;
    // Every id of theirs, read before the lock: the stay goes under the first, and "already in" looks under all.
    let held = held(person).await.context("couldn't read who they are from the Kith core; try again")?;
    // The live checks are async and the lock is not held across them: the room's agents are read again under it, and a
    // room that changed meanwhile is checked again.
    for _ in 0..3 {
        let agents = room_agents(&hub.store, room)?;
        // The same seat rule as `seated`: an agent given, or one the owner allowed in this room only (`room_access`).
        if !may_run_one(person, &held.ids, room, &agents).await {
            bail!("{person} isn't granted any agent in this room; a room's people need at least one.");
        }
        if let Some(change) = commit(hub, room, &held, true, Some(&agents), part)? {
            return Ok(change);
        }
    }
    bail!("The room changed while it was checked; try again.");
}

/// Takes `person` out of `room`: one step, one new gen, ending their stay under whichever of their ids it is (and any
/// waiting invite room part under any of them). Always allowed (also while the setting is off); someone who is not in
/// the room changes nothing and bumps no gen. Refused when their ids can't be read: a removal that missed an id would
/// leave them in while it said they were out.
pub async fn remove_person(hub: &Hub, room: &str, person: &str) -> Result<Change> {
    let held = held(person.trim()).await.context("couldn't read who they are from the Kith core; try again")?;
    remove_held(hub, room, &held)
}

/// [`remove_person`] with the person's ids already read.
pub fn remove_held(hub: &Hub, room: &str, held: &Held) -> Result<Change> {
    if hub.store.bot(room)?.is_none_or(|r| r.deleted || !r.config.is_group()) {
        bail!("That isn't a group room.");
    }
    Ok(commit(hub, room, held, false, None, None)?
        .unwrap_or(Change { room_gen: hub.store.room_gen(room), changed: false }))
}

/// The write itself, under the membership lock. `None` only when `agents` (what a join was checked against) is no
/// longer the room's agents.
fn commit(
    hub: &Hub,
    room: &str,
    held: &Held,
    join: bool,
    agents: Option<&[String]>,
    part: Option<&str>,
) -> Result<Option<Change>> {
    let _members = membership_lock();
    if let Some(checked) = agents
        && room_agents(&hub.store, room)? != checked
    {
        return Ok(None);
    }
    let line = notice(&hub.store, held, join);
    let written = match part {
        None => hub.commit_room_person(room, held, join, &line)?,
        Some(_) => hub.commit_room_person_for(room, held, join, &line, part)?,
    };
    Ok(Some(match written {
        Some(e) => {
            // Its goals pause or open again (team agents T8): the sweep's next pass does it, under the goal locks.
            crate::team::poke();
            // Somebody joined or left: what was asked of the owner about this room before is asked again.
            super::room_hold::room_changed(hub, room, e.seq);
            if !join {
                super::room_invite::drop_left(hub, room, &held.ids);
                crate::cards::withdraw_room_cards_on_leave(hub, room, &held.ids);
                // The room's project goes with the seat: a run of theirs started in it ends (the stay is already closed).
                hub.recheck_project_access(&held.ids);
            }
            Change { room_gen: e.seq, changed: true }
        }
        None => Change { room_gen: hub.store.room_gen(room), changed: false },
    }))
}

/// Every stay in `room` and its gen, for `roomPeople`.
pub fn stays(store: &Store, room: &str) -> (i64, Vec<Stay>) {
    let _members = membership_lock();
    (store.room_gen(room), store.room_stays(room))
}

/// What the async handler checked before an edit of a room's members, which [`guard_adds`] holds the save to.
#[derive(Debug)]
pub struct Verified {
    /// The people in the room when it was checked.
    people: Vec<String>,
    /// The members the edit adds, each of them checked against every person in the room.
    added: Vec<String>,
}

fn added_members(before: &[String], after: &[String]) -> Vec<String> {
    after.iter().filter(|m| !before.contains(m)).cloned().collect()
}

/// A Kith agent bot's agent: not an outside bot, not a bot that isn't an hq agent.
fn agent_of(store: &Store, member: &str) -> Result<String> {
    if store.bot_guest(member).is_some() {
        bail!("A room with people takes only Kith agents; {member} is an outside bot.");
    }
    match store.bot(member)?.filter(|b| !b.deleted).and_then(|b| b.config.hq_agent) {
        Some(agent) => Ok(agent.into()),
        None => bail!("A room with people takes only Kith agents; {member} isn't one."),
    }
}

/// The edit `patch` makes to a room's members, checked live before it is saved: while the room has people, each member
/// it adds must be a Kith agent that every one of them is granted. `None` when the edit adds nothing or the room has
/// nobody (and [`guard_adds`] sees to a person joining before the save).
pub async fn verify_adds(hub: &Hub, patch: &Value) -> Result<Option<Verified>> {
    let (Some(room), Some(members)) = (patch["id"].as_str(), patch["members"].as_array()) else { return Ok(None) };
    let Some(row) = hub.store.bot(room)?.filter(|r| !r.deleted && r.config.is_group()) else { return Ok(None) };
    let after: Vec<String> = members.iter().filter_map(|m| m.as_str()).map(|m| m.trim().to_owned()).collect();
    let added = added_members(&row.config.members, &after);
    let people = hub.store.room_open_people(room);
    if added.is_empty() || people.is_empty() {
        return Ok(None);
    }
    // An agent a person in the room was not given joins as one they meet but cannot start (`room_access`); it only has to
    // be a Kith agent.
    for member in &added {
        agent_of(&hub.store, member)?;
    }
    Ok(Some(Verified { people, added }))
}

/// Under the membership lock, at the save of a group's members: the members `after` that were not there are allowed
/// only when the room has no people, or `verified` checked exactly this room's people and covers each added member. So
/// a join and an agent's add check each other under one lock, and neither passes on a stale read.
pub fn guard_adds(store: &Store, room: &str, after: &[String], verified: Option<&Verified>) -> Result<()> {
    let before = store.bot(room)?.map(|r| r.config.members).unwrap_or_default();
    let added = added_members(&before, after);
    let people = store.room_open_people(room);
    if added.is_empty() || people.is_empty() {
        return Ok(());
    }
    match verified {
        Some(v) if v.people == people && added.iter().all(|m| v.added.contains(m)) => Ok(()),
        _ => bail!("The room's people changed, or its members did; check again."),
    }
}
