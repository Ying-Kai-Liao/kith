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

/// Why a pointer waits: her @ of an agent she isn't given (`hold`), or an agent's question (`ask`). A proposal to let
/// someone in says so with its `kind`.
pub const REASONS: [&str; 2] = ["hold", "ask"];
/// How a closed pointer's card ended, as a person is told. Only the live event carries it: a read never shows a closed one.
pub const OUTCOMES: [&str; 4] = ["allowed", "declined", "expired", "closed"];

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
    // Why it waits (`hold`, `ask`) and, once closed, how it ended: fixed words made by the host from the card's state,
    // never text the owner or an agent wrote. Pointers written before them have neither. What a person who was asked
    // answered is told only to her; to the rest of the room it is `closed`.
    if let Some(reason) = data["reason"].as_str().filter(|r| REASONS.contains(r)) {
        out["reason"] = reason.into();
    }
    if state == "closed"
        && let Some(outcome) = data["outcome"].as_str().filter(|o| OUTCOMES.contains(o))
    {
        let private = on != "owner" && on != viewer && matches!(outcome, "allowed" | "declined");
        out["outcome"] = if private { "closed" } else { outcome }.into();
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

/// How the card (entry data `card`) ended, in the few words a person is told: only its status and the option chosen
/// decide, never any text on it. A hold's or an invite's own options are all of kind `roomAllow`, so they are told by the
/// id `allow`; an agent's card by `cards::allows`. Anything cut short (turn ended, room changed, revoke, leave, owner
/// cancel) is `closed`: its status can't tell those apart, and telling them would say that somebody lost access.
fn outcome_of(card: &Value, status: &str) -> &'static str {
    match status {
        "answered" => {
            let chosen = card["selected"].as_str();
            let own = card["roomAllow"].is_object() || card["roomInvite"].is_object();
            if (own && chosen == Some("allow")) || (!own && crate::cards::allows(card, chosen)) {
                "allowed"
            } else {
                "declined"
            }
        }
        "expired" => "expired",
        _ => "closed",
    }
}

/// The pointer of an agent's own question (`reason: "ask"`), written by a room turn: [`data_waiting`] for the card `card`.
pub fn data_ask(card: &str, name: &str, waiting_on: &str, owner_name: Option<&str>, ask: &Value) -> Value {
    let mut data = data_waiting(card, name, waiting_on, owner_name, ask);
    data["reason"] = "ask".into();
    data
}

/// The card entry `card_entry` (raised by a room turn) has left `pending` with `status`: its pointers close. The
/// owner's copy keeps how it ended (`ended`); a person is only told `closed`. Idempotent.
pub fn card_closed(hub: &Hub, card_entry: &str, status: &str, card: &Value) {
    for mut p in hub.store.room_pointers_of(card_entry) {
        if p.data["state"] == "closed" {
            continue;
        }
        p.data["state"] = "closed".into();
        p.data["ended"] = status.into();
        p.data["outcome"] = outcome_of(card, status).into();
        hub.set_entry(&p.id, &p.data);
    }
}

/// The hook of `Hub::set_entry`: `e` was just written; a room turn's card that is no longer `pending` closes its pointers.
pub fn after_set(hub: &Hub, e: &Entry) {
    if e.kind == EntryKind::Permission.as_str() && e.data["room"].is_string() && e.data["status"] != "pending" {
        card_closed(hub, &e.id, e.data["status"].as_str().unwrap_or("cancelled"), &e.data);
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
            let data = hub.store.entry(card).map_or(Value::Null, |e| e.data);
            let status = data["status"].as_str().filter(|s| *s != "pending").unwrap_or("expired");
            card_closed(hub, card, status, &data);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn closed(on: &str, outcome: &str) -> Value {
        let mut d = data_waiting("c1", "coder", on, Some("Kai"), &json!({"title": "Deploy /srv/prod?"}));
        d["reason"] = "ask".into();
        d["state"] = "closed".into();
        d["outcome"] = outcome.into();
        d
    }

    #[test]
    fn an_agents_question_says_ask_and_what_a_person_answered_stays_hers() {
        let mut p = data_ask("c1", "coder", "sam", Some("Kai"), &json!({"title": "Deploy /srv?"}));
        assert_eq!(person_copy(&p, "ann")["reason"], "ask");
        p["state"] = "closed".into();
        p["outcome"] = "allowed".into();
        assert_eq!(person_copy(&p, "sam")["outcome"], "allowed");
        let other = person_copy(&p, "ann");
        assert_eq!(other["outcome"], "closed", "another member never learns her answer: {other}");
        assert!(other.get("card").is_none() && other.get("ask").is_none());
        // A pointer written without a reason (a proposal says `kind` instead) shows none.
        assert!(person_copy(&data_for("c2", "coder"), "ann").get("reason").is_none());
    }

    #[test]
    fn an_old_pointer_has_neither_reason_nor_outcome() {
        let old = json!({"notice": NOTICE, "author": "a", "agent": "coder", "state": "closed", "waitingOn": "owner"});
        let v = person_copy(&old, "sam");
        assert!(v.get("reason").is_none() && v.get("outcome").is_none(), "{v}");
        // And one still waiting never says how it ended, whatever is stored on it.
        let mut waiting = closed("owner", "allowed");
        waiting["state"] = "waiting".into();
        assert!(person_copy(&waiting, "sam").get("outcome").is_none());
    }

    #[test]
    fn only_fixed_words_leave_and_never_the_asks_text() {
        let mut d = closed("owner", "allowed");
        d["reason"] = "rm -rf /srv".into();
        let v = person_copy(&d, "sam");
        assert!(v.get("reason").is_none(), "a reason that is not one of ours is dropped: {v}");
        d["outcome"] = "They no longer have access.".into();
        assert!(person_copy(&d, "sam").get("outcome").is_none());
        let text = person_copy(&closed("owner", "declined"), "sam").to_string();
        assert!(!text.contains("Deploy") && !text.contains("/srv"), "{text}");
    }

    #[test]
    fn what_a_person_answered_is_told_to_her_alone() {
        assert_eq!(person_copy(&closed("sam", "allowed"), "sam")["outcome"], "allowed");
        assert_eq!(person_copy(&closed("sam", "declined"), "sam")["outcome"], "declined");
        assert_eq!(person_copy(&closed("sam", "allowed"), "ann")["outcome"], "closed");
        assert_eq!(person_copy(&closed("sam", "expired"), "ann")["outcome"], "expired");
        assert_eq!(
            person_copy(&closed("owner", "allowed"), "ann")["outcome"],
            "allowed",
            "the owner's answer is the room's"
        );
    }

    #[test]
    fn an_outcome_comes_from_the_status_and_the_option_alone() {
        let hold = json!({"roomAllow": {}, "status": "answered", "selected": "allow", "title": "x", "outcome": "no"});
        assert_eq!(outcome_of(&hold, "answered"), "allowed");
        let no = json!({"roomInvite": {}, "selected": "notnow"});
        assert_eq!(outcome_of(&no, "answered"), "declined");
        let agent = json!({"selected": "ok", "options": [{"optionId": "ok", "kind": "allow_once"}]});
        assert_eq!(outcome_of(&agent, "answered"), "allowed");
        // A card of ours whose option merely has the id `allow` is not an allow of an agent's card.
        let odd = json!({"selected": "allow", "options": [{"optionId": "allow", "kind": "reject_once"}]});
        assert_eq!(outcome_of(&odd, "answered"), "declined");
        assert_eq!(outcome_of(&hold, "cancelled"), "closed");
        assert_eq!(outcome_of(&hold, "expired"), "expired");
    }
}
