//! `roomPhoto`: the face of someone in a group room, for the owner and the people who sit in it. Members need it because
//! the room is where they meet each other: they are already told each other's names, and nothing more leaves here.
//!
//! The reader is the owner or holds a live seat; the face asked for is the owner's, or of someone listed in the room now
//! (`room_members`) who holds one too. Every refusal is the same answer, so it tells nothing about a room, a key or
//! who has a photo.

use super::room_people::{live_seat, live_seat_held};
use super::room_post::is_room;
use crate::api::devices::{Caller, NotAllowed, Principal, principal};
use crate::hub::Hub;
use crate::remote::core_revokes::held;
use crate::remote::crypto::b64;
use crate::store::{Photo, Store};
use anyhow::Result;
use serde_json::{Value, json};
use std::ops::ControlFlow;

pub async fn call(hub: &Hub, caller: &Caller, method: &str, b: Value) -> Result<ControlFlow<Value, Value>> {
    Ok(ControlFlow::Break(match method {
        "roomPhoto" => {
            let photo =
                find(hub, caller, &b).await.ok_or_else(|| NotAllowed("There is no photo to show.".to_owned()))?;
            json!({"type": photo.kind, "data": b64(&photo.data)})
        }
        _ => return Ok(ControlFlow::Continue(b)),
    }))
}

async fn find(hub: &Hub, caller: &Caller, b: &Value) -> Option<Photo> {
    let store = &hub.store;
    let reader = match principal(store, caller) {
        Principal::Owner => None,
        Principal::Member(person) => Some(person),
        _ => return None,
    };
    let room = b["room"].as_str().filter(|room| is_room(store, room))?;
    if let Some(person) = &reader {
        live_seat(store, person, room).await?;
    }
    if b["key"].is_null() {
        return owners(store).map(|(_, photo)| photo);
    }
    let person = store.person_of_key(b["key"].as_str()?)?;
    let ids = held(&person).await.ok()?;
    live_seat_held(store, &ids.first, &ids, room).await?;
    store.photo_of(&ids.ids)
}

/// The pinned owner's photo and its hash: never one kept for another account.
pub fn owners(store: &Store) -> Option<(String, Photo)> {
    store.photo_of_owner(&crate::remote::owner::pinned_id(store)?)
}

/// The owner's `people` rows with a photo held say how to ask for it: the person's `key` and the `photo` hash. A paused
/// person's is kept and not shown.
pub async fn add_to_people(hub: &Hub, rows: &mut [Value]) {
    if hub.store.photo_people().is_empty() {
        return;
    }
    let held_rows = crate::remote::core_revokes::held_rows().await;
    for row in rows {
        let Some(id) = row["personId"].as_str().map(str::to_owned) else { continue };
        let ids = match &held_rows {
            Some(all) => crate::remote::core_revokes::held_in_rows(all, &id).ids,
            None => vec![id],
        };
        if row["revoked"] == true || ids.iter().any(|i| hub.store.is_suspended(i)) {
            continue;
        }
        if let Some(hash) = hub.store.photo_hash(&ids) {
            row["key"] = hub.store.person_key(&ids).into();
            row["photo"] = hash.into();
        }
    }
}
