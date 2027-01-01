//! Who sits in a room, as a person in it is told by `myRooms` (the "people" of the prototype's group header).
//!
//! Only what the room already shows: a display name (`names`, the room's view), the person's random key, whether it is the
//! owner, whether it is her. Never an id, a contact, a
//! grant or an agent of someone else's (architect, 2026-12-04). Everyone with an open stay who would see her next post is
//! listed, however they are held (a stay is kept under a person's first id, so the name and key are read under every id); someone set aside is not, as they read nothing now. It is read on every `myRooms`: there is no
//! event for a join, so an app asks again when it opens the room.
//!
//! `photo` is the hash of a face this computer holds and `roomPhoto` would give her: the owner's, or of someone with a
//! live seat. Nothing is fetched here.

use super::names::{self, Stored, View};
use super::room_people::live_seat_held;
use super::sky;
use crate::hub::Hub;
use crate::remote::core_revokes::{Held, held};
use serde_json::{Value, json};

/// One person of the room, before the owner is put first and the rest are sorted.
struct Listed {
    name: String,
    you: bool,
    key: String,
    photo: Option<String>,
    sky: Option<u8>,
}

/// The members of `room` for the person `mine` (their ids), the owner first when `owner` names him, then by name.
pub async fn listed(hub: &Hub, room: &str, mine: &Held, owner: Option<&str>) -> Vec<Value> {
    let mut seen: Vec<String> = vec![];
    let mut people: Vec<Listed> = vec![];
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
        // The key first: it links a renamed person's ids, which the name is then read under.
        let key = hub.store.person_key(&ids.ids);
        let photo = match hub.store.photo_hash(&ids.ids) {
            // Asked of the core only for someone with a photo held.
            Some(hash) => live_seat_held(&hub.store, &ids.first, &ids, room).await.map(|_| hash),
            None => None,
        };
        let name = names::shown_name(&hub.store, &ids.ids, Stored::NONE, View::Room);
        people.push(Listed { name, you, key, photo, sky: sky::of(&hub.store, &ids.ids) });
    }
    people.sort_by_key(|p| p.name.to_lowercase());
    // The owner gets no key: apps read a key as "a person".
    let mut out: Vec<Value> = vec![];
    if let Some(name) = owner {
        let mut entry = json!({"name": name, "owner": true, "you": false});
        if let Some((hash, _)) = super::room_photo::owners(&hub.store) {
            entry["photo"] = hash.into();
        }
        if let Some(sky) = sky::owners(&hub.store) {
            entry["sky"] = sky.into();
        }
        out.push(entry);
    }
    out.extend(people.into_iter().map(|p| {
        let mut entry = json!({"name": p.name, "owner": false, "you": p.you, "key": p.key});
        if let Some(hash) = p.photo {
            entry["photo"] = hash.into();
        }
        if let Some(sky) = p.sky {
            entry["sky"] = sky.into();
        }
        entry
    }));
    out
}
