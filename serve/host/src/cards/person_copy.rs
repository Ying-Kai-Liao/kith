//! What an invited person is shown of their own chat (and of their bot's): cards, and the lines that name a bot's
//! owner.
//!
//! A card's words are written with the owner's name for the person, which is the owner's private label. So the writer
//! keeps a second set, written with the name the person has for everyone ([`View::Room`]), under [`FIELD`]. The owner's
//! copy drops it (`names::for_owner`); everyone else's is overlaid with it here, and ids become the person's key.
//! Nothing stored is edited. A card written before [`FIELD`] has only the owner's words, so the ones that named the
//! person get neutral words instead.

use crate::chat::names::{self, View};
use crate::store::Store;
use serde_json::{Value, json};

/// Where a card keeps the person's words: an object with any of [`WORDS`] and `personName`.
pub const FIELD: &str = "forPerson";

/// The words of a card that name the person.
const WORDS: [&str; 4] = ["title", "detail", "options", "barTitle"];

/// The name a person's own copy of a card is written with.
pub fn name(store: &Store, person: &str) -> String {
    names::name_of(store, person, View::Room)
}

/// The words of `card`, a card written for the person's copy: what [`FIELD`] of the owner's card holds.
pub fn words(card: &Value) -> Value {
    let kept = WORDS.iter().chain(&["personName"]).filter_map(|k| Some(((*k).to_owned(), card.get(k)?.clone())));
    Value::Object(kept.collect())
}

/// Turns the `data` of the permission entry `entry_id` into the copy for `viewer`, someone who is not the owner.
pub fn shown(store: &Store, entry_id: &str, viewer: &str, data: &mut Value) {
    let Some(card) = data.as_object_mut() else { return };
    // `history` and `thread` answer members from the owner's copy, which has dropped the words: they are read from the row.
    let kept = card.remove(FIELD).or_else(|| store.entry(entry_id).and_then(|e| e.data.get(FIELD).cloned()));
    // A room's cards are named by the room, and no person is shown one.
    let Some(person) = card
        .get("person")
        .and_then(Value::as_str)
        .filter(|p| !p.is_empty() && !crate::chat::room_turn::is_room_person(p))
        .map(str::to_owned)
    else {
        return;
    };
    let now = name(store, &person);
    match kept {
        Some(words) => overlay(data, &words, &now),
        None => neutral(store, entry_id, data),
    }
    // The person the card is about is "you" to themselves; a bot's owner or another approver reads their name.
    if viewer == person {
        let always = format!("Always for {now}");
        for option in data.get_mut("options").and_then(Value::as_array_mut).into_iter().flatten() {
            if option["name"] == always.as_str() {
                option["name"] = "Always for you".into();
            }
        }
    }
    let ids = [person];
    let key = store.person_key(&ids);
    data["personName"] = now.into();
    data["person"] = key.as_str().into();
    if data["limit"]["person"].is_string() {
        data["limit"]["person"] = key.into();
    }
    // Why an "always" didn't stick is kith-auth's own text, which names people by id.
    if let Some(outcome) = data["outcome"].as_str().and_then(|o| o.split_once(" (")).map(|(o, _)| o.to_owned()) {
        data["outcome"] = outcome.into();
    }
}

/// A line of a bot's chat: whose bot wrote or started it is told by their key, and the thread's tag names them as
/// everyone does.
pub fn bot_lines(store: &Store, data: &mut Value) {
    if let Some(owner) = data["sender"]["owner"].as_str().map(str::to_owned) {
        data["sender"]["owner"] = store.person_key(&[owner]).into();
    }
    let origin = &data["thread"]["originBot"];
    let Some(owner) = origin["owner"].as_str().map(str::to_owned) else { return };
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let label =
        crate::api::botguests::origin_label(&text(&origin["provider"]), &name(store, &owner), &text(&origin["name"]));
    // The line that opened the thread is its tag.
    if data["text"] == data["thread"]["originLabel"] {
        data["text"] = label.as_str().into();
    }
    data["thread"]["originLabel"] = label.into();
    data["thread"]["originBot"]["owner"] = store.person_key(&[owner]).into();
}

/// A Schedule card says whom its job runs as: their key. An app reads only that it names someone.
pub fn schedule_card(store: &Store, data: &mut Value) {
    let said = data.pointer_mut("/richCard/snapshot/person");
    if let Some(person) = said
        && let Some(id) = person.as_str().filter(|p| !p.is_empty())
    {
        let ids = [id.to_owned()];
        *person = store.person_key(&ids).into();
    }
}

/// Lays the person's `words` over `data`, naming them as they are called `now`.
fn overlay(data: &mut Value, words: &Value, now: &str) {
    let old = words["personName"].as_str().unwrap_or_default();
    for key in WORDS {
        let Some(mut said) = words.get(key).cloned() else { continue };
        match &mut said {
            Value::Array(options) => {
                for option in options {
                    if let Some(v) = option.get_mut("name") {
                        names::rename_in(v, old, now);
                    }
                }
            }
            text => names::rename_in(text, old, now),
        }
        data[key] = said;
    }
}

/// Words for a card that has none of its own for the person. Only what named them is replaced: an access card and a
/// limit card are built around the name, an edge card (`data.edge`, `data.autoAllow`) carries it in its added line and
/// options. Any other card says the call itself, which names nobody.
fn neutral(store: &Store, entry_id: &str, data: &mut Value) {
    let access = store.card_by_entry(entry_id).is_some_and(|c| c.tool == super::access::TOOL);
    if data["limit"].is_object() {
        data["title"] = "A monthly limit was reached. The last message wasn't run.".into();
        return;
    }
    if !access && data["edge"].is_null() && data["autoAllow"].is_null() {
        return;
    }
    if access {
        let agent = data["agent"].as_str().unwrap_or("An agent").to_owned();
        data["title"] = format!("{agent} asks for access").into();
        if let Some(o) = data.as_object_mut() {
            o.remove("barTitle");
            o.remove("detail");
        }
    } else {
        data["detail"] = data["command"].as_str().unwrap_or_default().into();
    }
    for option in data.get_mut("options").and_then(Value::as_array_mut).into_iter().flatten() {
        let said = match option["kind"].as_str() {
            Some("allow_always") => "Always allow",
            Some("reject_once") => "Not now",
            _ => "Allow once",
        };
        *option = json!({"optionId": option["optionId"], "name": said, "kind": option["kind"]});
    }
}
