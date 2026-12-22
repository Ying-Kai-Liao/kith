//! Which projects a person may work in, derived live and never stored.
//!
//! `projects_of(P) = P's own shares ∪ { room.project : P has an open stay in group room R, is seated there now, and R
//! has a project }`. A union, so the same project from two groups survives leaving one, and a share the owner gave P
//! (`people.projects`) is never touched by a group coming or going. Only a real person row gets a group's project: the
//! owner, a `room-…` id and a bot guest get none (as [`crate::agent::hq::room_projects`] says: no row, none).
//!
//! "Seated now" is the room's live seat rule (`chat::room_people`): an open stay AND the core lets them run an agent of
//! the room, so a paused or revoked person, and one with no agent left in the room, has no group project at all.
//! Nothing here is a grant row: the next launch reads it again, and [`crate::hub::Hub::recheck_project_access`] stops
//! the runs that were started on one that has gone.

use crate::api::authority::Authority;
use crate::chat::room_people::live_seat_held;
use crate::remote::core_revokes::{Held, held};
use crate::store::Store;
use std::collections::BTreeSet;

/// Why a person has a project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Via {
    /// The owner shared it with them (`people.projects`).
    Individual,
    /// The project of group room `room` (named `name`), which they are in now.
    Group { room: String, name: String },
}

/// A project a person may work in, with the reason.
pub type Access = (String, Via);

/// Whether `person` can have a group's project at all: a real person row that isn't a room person or a bot guest.
fn takes_group_projects(store: &Store, person: &str) -> bool {
    store.person(person).is_some()
        && !crate::chat::room_turn::is_room_person(person)
        && store.bot_guest_of_person(person).is_none()
}

/// The group rooms with a project that `person` has had a stay in under any of `ids`: candidates, to be checked for a
/// seat. Each as (room id, room name, project).
fn candidate_rooms(store: &Store, person: &str, ids: &[String]) -> Vec<(String, String, String)> {
    if !takes_group_projects(store, person) {
        return Vec::new();
    }
    let rooms: BTreeSet<String> = ids.iter().flat_map(|id| store.rooms_with_person(id)).collect();
    rooms
        .into_iter()
        .filter_map(|room| {
            let row = store.bot(&room).ok().flatten().filter(|r| !r.deleted && r.config.is_group())?;
            let project = row.config.project.filter(|p| !p.is_empty())?;
            Some((room, row.config.name, project))
        })
        .collect()
}

fn assemble(store: &Store, person: &str, groups: Vec<(String, String, String)>) -> Vec<Access> {
    let own = store.person(person).map(|p| p.projects).unwrap_or_default();
    let mut out: Vec<Access> = own.into_iter().map(|p| (p, Via::Individual)).collect();
    out.extend(groups.into_iter().map(|(room, name, project)| (project, Via::Group { room, name })));
    out
}

/// Every project `person` may work in now, asking the core for their seats. A person whose ids can't be read has only
/// their own shares: fails closed.
pub async fn projects_of(store: &Store, person: &str) -> Vec<Access> {
    // Nothing to ask the core for when they can't have a group project.
    if !takes_group_projects(store, person) {
        return assemble(store, person, Vec::new());
    }
    match held(person).await {
        Ok(held) => projects_held(store, person, &held).await,
        Err(_) => assemble(store, person, Vec::new()),
    }
}

/// [`projects_of`] with the person's ids already read.
pub async fn projects_held(store: &Store, person: &str, held: &Held) -> Vec<Access> {
    let mut seated = Vec::new();
    for (room, name, project) in candidate_rooms(store, person, &held.ids) {
        if live_seat_held(store, person, held, &room).await.is_some() {
            seated.push((room, name, project));
        }
    }
    assemble(store, person, seated)
}

/// [`projects_of`] answered synchronously, as the room lists do ([`crate::chat::room_post::seat_now`]): `ids` are the
/// person's ids as read when the caller began.
pub fn projects_now(access: &dyn Authority, store: &Store, person: &str, ids: &[String]) -> Vec<Access> {
    let seated = candidate_rooms(store, person, ids)
        .into_iter()
        .filter(|(room, _, _)| crate::chat::room_post::seat_now(access, store, person, ids, room).is_some())
        .collect();
    assemble(store, person, seated)
}

/// The project ids of [`projects_of`], once each.
pub async fn allowed(store: &Store, person: &str) -> Vec<String> {
    ids_of(projects_of(store, person).await)
}

/// The project ids of an access list, once each, in order.
pub fn ids_of(list: Vec<Access>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    list.into_iter().map(|(p, _)| p).filter(|p| seen.insert(p.clone())).collect()
}
