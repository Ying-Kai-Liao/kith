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

/// Adds to each of the owner's `people` rows the `key` the room knows that person by, so the owner's app draws what
/// the members see, and the `photo` hash when one is held and they are not revoked.
pub async fn add_to_people(hub: &Hub, rows: &mut [Value]) {
    // A core that can't say who is held under what: no key rather than one the room doesn't use.
    let Some(held_rows) = crate::remote::core_revokes::held_rows().await else { return };
    key_people(&hub.store, &held_rows, rows);
}

/// [`add_to_people`] over the core's people rows: every person under all their ids, as `members` reads them.
fn key_people(store: &Store, held_rows: &Value, rows: &mut [Value]) {
    for row in rows {
        let Some(id) = row["personId"].as_str() else { continue };
        let ids = crate::remote::core_revokes::held_in_rows(held_rows, id).ids;
        row["key"] = store.person_key(&ids).into();
        if let Some(sky) = crate::chat::sky::of(store, &ids) {
            row["sky"] = sky.into();
        }
        if row["revoked"] == true || ids.iter().any(|i| store.is_suspended(i)) {
            continue;
        }
        if let Some(hash) = store.photo_hash(&ids) {
            row["photo"] = hash.into();
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_renamed_persons_row_has_the_key_their_messages_and_the_member_list_carry() {
        let dir = std::env::temp_dir().join(format!("kith-room-photo-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        // The key a message written before the rename is shown with.
        let sent = store.person_key(&["sam".to_owned()]);
        let held_rows = json!([{"id": "samuel", "was": ["sam"]}]);
        let mut rows = [json!({"personId": "samuel", "revoked": false}), json!({"personId": "ann", "revoked": true})];
        key_people(&store, &held_rows, &mut rows);
        assert_eq!(rows[0]["key"], sent.as_str());
        let listed = crate::remote::core_revokes::held_in_rows(&held_rows, "sam").ids;
        assert_eq!(store.person_key(&listed), sent, "as the member list reads it");
        assert!(rows[1]["key"].is_string() && rows[1].get("photo").is_none(), "revoked and photoless still have one");
        std::fs::remove_dir_all(&dir).ok();
    }
}
