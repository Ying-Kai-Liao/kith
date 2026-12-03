//! The "waiting for the owner" pointer of a room turn's card (rooms with people, design 2026-11-12, rule 7).
//!
//! A room turn's card opens in the owner's own chat with the agent (`cards::approver_of`), so the people in the room
//! would see their question just sit there. The turn writes a notice into the room beside it: `notice:
//! "roomCardWaiting"`, the card's entry id (`card`), the agent's name and a `state`. It carries the turn's start gen
//! like every line of the turn, so a person sees it only if they were seated when the turn began (rule R1), and it is
//! never part of a room turn's input (`room_post::seen_by` knows only messages).
//!
//! A person is shown the pointer cut to `{notice, author, agent, state}`: no card id, no title, no command, no owner
//! name (the apps build the line with the owner's name from `myRooms`). Two rules decide whether it is shown:
//! a read (history, thread) shows it only while the card row is open (`SEEN_ROWS_SQL`, so a pointer that raced its
//! card's close, or outlived a crash, is never shown); a live event shows it in any state, so the app hears `closed`.
//! The stored `state` only feeds that event, never visibility on a read.
//!
//! Every way a card leaves `pending` writes its entry through `Hub::set_entry`, which calls [`after_set`] here.

use crate::hub::Hub;
use crate::store::{CardState, Entry, EntryKind};
use serde_json::{Value, json};

/// `data.notice` of the pointer.
pub const NOTICE: &str = "roomCardWaiting";

/// The rows of a room's `entries` a person may be shown on a read: messages, and the pointer of a card still open.
pub const SEEN_ROWS_SQL: &str = "(kind IN ('user', 'agent')
    OR (kind = 'notice' AND json_extract(entries.data, '$.notice') = 'roomCardWaiting'
        AND (EXISTS (SELECT 1 FROM cards WHERE cards.entry_id = json_extract(entries.data, '$.card')
                     AND cards.state IN ('pending', 'live', 'parked'))
             OR EXISTS (SELECT 1 FROM entries h WHERE h.id = json_extract(entries.data, '$.card')
                        AND (json_extract(h.data, '$.roomAllow') IS NOT NULL
                             OR json_extract(h.data, '$.roomInvite') IS NOT NULL)
                        AND json_extract(h.data, '$.status') = 'pending'))))";

/// Whether the entry of `kind` with `data` is a pointer.
pub fn is_pointer(kind: &str, data: &Value) -> bool {
    kind == EntryKind::Notice.as_str() && data["notice"] == NOTICE
}

/// The pointer's `data` as `viewer` is shown it: who it waits on (`waitingOn`: a person's id, or `owner`) and the owner's
/// name, and, only when it waits on the viewer, the card to answer and what it asks. Nobody else gets a card id.
pub fn person_copy(data: &Value, viewer: &str) -> Value {
    let state = if data["state"] == "closed" { "closed" } else { "waiting" };
    let on = data["waitingOn"].as_str().unwrap_or("owner");
    let mut out =
        json!({"notice": NOTICE, "author": data["author"], "agent": data["agent"], "state": state, "waitingOn": on});
    if let Some(name) = data.get("ownerName").filter(|n| n.is_string()) {
        out["ownerName"] = name.clone();
    }
    // A proposal to let someone in says who asked and who for, to everyone in the room (the prototype's pointer line).
    for k in ["kind", "proposer", "invitee"] {
        if let Some(v) = data.get(k).filter(|v| v.is_string()) {
            out[k] = v.clone();
        }
    }
    if on == viewer && on != "owner" {
        out["card"] = data["card"].clone();
        out["ask"] = data["ask"].clone();
    }
    out
}

/// The pointer's `data` for the card entry `card`, written by the agent named `name`, waiting on the owner.
#[cfg(test)]
pub fn data_for(card: &str, name: &str) -> Value {
    data_waiting(card, name, "owner", None, &Value::Null)
}

/// [`data_for`] for a card that waits on `waiting_on` (a person's id, or `owner`, whose display name is `owner_name`). `ask`
/// is what the person is asked, kept for the one it waits on.
pub fn data_waiting(card: &str, name: &str, waiting_on: &str, owner_name: Option<&str>, ask: &Value) -> Value {
    let who = if waiting_on == "owner" { "the owner" } else { "someone in the room" };
    let mut data = json!({
        "text": format!("{name} is waiting for {who} to answer a card."), "style": "info",
        "notice": NOTICE, "card": card, "agent": name, "state": "waiting", "waitingOn": waiting_on, "ask": ask,
    });
    if let Some(n) = owner_name {
        data["ownerName"] = n.into();
    }
    data
}

/// The card entry `card_entry` (raised by a room turn) has left `pending` with `status`: its pointers close. The
/// owner's copy keeps how it ended (`ended`); a person is only told `closed`. Idempotent.
pub fn card_closed(hub: &Hub, card_entry: &str, status: &str) {
    for mut p in hub.store.room_pointers_of(card_entry) {
        if p.data["state"] == "closed" {
            continue;
        }
        p.data["state"] = "closed".into();
        p.data["ended"] = status.into();
        hub.set_entry(&p.id, &p.data);
    }
}

/// The hook of `Hub::set_entry`: `e` was just written; a room turn's card that is no longer `pending` closes its pointers.
pub fn after_set(hub: &Hub, e: &Entry) {
    if e.kind == EntryKind::Permission.as_str() && e.data["room"].is_string() && e.data["status"] != "pending" {
        card_closed(hub, &e.id, e.data["status"].as_str().unwrap_or("cancelled"));
    }
}

/// At start: the restart sweep (`Store::expire_pending`) closes the card entries of a previous run without `set_entry`, so
/// the pointers left `waiting` for a card that is no longer open close here, with the status its entry was given.
pub fn sweep(hub: &Hub) {
    for p in hub.store.waiting_room_pointers() {
        let Some(card) = p.data["card"].as_str() else { continue };
        let open = hub
            .store
            .card_by_entry(card)
            .is_some_and(|c| matches!(c.state, CardState::Pending | CardState::Live | CardState::Parked))
            || hub.store.entry(card).is_some_and(|e| {
                (e.data["roomAllow"].is_object() || e.data["roomInvite"].is_object()) && e.data["status"] == "pending"
            });
        if !open {
            let status = hub.store.entry(card).and_then(|e| e.data["status"].as_str().map(str::to_owned));
            card_closed(hub, card, status.as_deref().filter(|s| *s != "pending").unwrap_or("expired"));
        }
    }
}
