//! Who sits in a room, as a person in it is told by `myRooms` (the "people" of the prototype's group header).
//!
//! Only what the room already shows: a display name, whether it is the owner, whether it is her. Never an id, a contact, a
//! grant or an agent of someone else's (architect, 2026-12-04). Everyone with an open stay who would see her next post is
//! listed, however they are held (a stay is kept under a person's first id, so the name comes from their current record,
//! never from the id); someone set aside is not, as they read nothing now. It is read on every `myRooms`: there is no
//! event for a join, so an app asks again when it opens the room.

use crate::hub::Hub;
use crate::remote::core_revokes::{Held, held};
use serde_json::{Value, json};

/// What a person with no record of a name is called. Never their id.
const SOMEONE: &str = "Someone";

/// The members of `room` for the person `mine` (their ids), the owner first when `owner` names him, then by name.
pub async fn listed(hub: &Hub, room: &str, mine: &Held, owner: Option<&str>) -> Vec<Value> {
    let mut seen: Vec<String> = vec![];
    let mut people: Vec<(String, bool)> = vec![];
    for id in hub.store.room_open_people(room) {
        let you = mine.ids.contains(&id);
        let ids = if you { mine.clone() } else { held(&id).await.unwrap_or_else(|_| Held::alone(&id)) };
        if seen.contains(&ids.first) {
            continue;
        }
        seen.push(ids.first.clone());
        if !you && ids.ids.iter().any(|i| hub.store.is_suspended(i)) {
            continue;
        }
        let name = ids.ids.iter().find_map(|i| hub.store.person(i)).map_or_else(|| SOMEONE.to_owned(), |p| p.name);
        people.push((name, you));
    }
    people.sort_by_key(|p| p.0.to_lowercase());
    let mut out: Vec<Value> = owner.map(|n| json!({"name": n, "owner": true, "you": false})).into_iter().collect();
    out.extend(people.into_iter().map(|(name, you)| json!({"name": name, "owner": false, "you": you})));
    out
}
