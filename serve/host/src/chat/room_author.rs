//! Whose turn a room turn is (multi-agent people, host half). The launch holds a room turn to the level of its author: the
//! owner's own turn keeps the owner's level, a person's is narrowed to what they were given. So the author is decided here,
//! from what the turn will be shown, never from who opened the conversation alone:
//!
//! - a turn is the owner's only when every person message its prompt shows is the owner's own;
//! - a mixed batch is never the owner's: the author is the person whose message opened it, else the newest other person in it;
//! - a room session that has carried a line from a person keeps carrying it (the agent resumes it), so every later turn on
//!   it is that person's ([`mark`]); the mark is made when the turn is sent, never for a held message the agent never saw.

use crate::store::{Entry, EntryKind, Store};

/// The author of the owner's own turns, as the launch spells it (`KITH_ROOM_AUTHOR` unset).
pub const OWNER: &str = "owner";

/// The person who wrote `e`, `None` for the owner, an agent or an outside bot.
pub fn person_of(e: &Entry) -> Option<&str> {
    (e.kind == EntryKind::User.as_str()).then(|| e.data["sender"]["person"].as_str()).flatten()
}

/// The author of a turn that shows `lines`, opened by `opened_by` (`owner` or a person), on a session `marked` for a person.
pub fn author_of(lines: &[Entry], opened_by: &str, marked: Option<&str>) -> String {
    if opened_by != OWNER {
        return opened_by.to_owned();
    }
    if let Some(p) = lines.iter().rev().find_map(person_of) {
        return p.to_owned();
    }
    marked.map_or_else(|| OWNER.to_owned(), str::to_owned)
}

fn key(bot: &str, room_person: &str) -> String {
    format!("room.session.{bot}.{room_person}")
}

/// The person a session already carried a line from, if any.
pub fn marked(store: &Store, bot: &str, room_person: &str) -> Option<String> {
    store.kv_get(&key(bot, room_person)).filter(|p| !p.is_empty())
}

/// The session of `bot` as `room_person` has now carried a line of `person`.
pub fn mark(store: &Store, bot: &str, room_person: &str, person: &str) {
    if person != OWNER && marked(store, bot, room_person).is_none() {
        let _ = store.kv_set(&key(bot, room_person), person);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn said(person: Option<&str>) -> Entry {
        let data = match person {
            Some(p) => json!({"text": "hi", "sender": {"person": p}}),
            None => json!({"text": "hi"}),
        };
        Entry {
            id: "e".into(),
            seq: 1,
            bot_id: "r".into(),
            thread_id: None,
            rev: 1,
            kind: "user".into(),
            turn: 1,
            data,
            created_at: 0,
            updated_at: 0,
            topic_id: None,
            aside: false,
        }
    }

    #[test]
    fn a_turn_is_the_owners_only_when_every_message_it_answers_is() {
        assert_eq!(author_of(&[said(None), said(None)], "owner", None), "owner");
        assert_eq!(
            author_of(&[said(Some("jas")), said(None)], "owner", None),
            "jas",
            "a mixed batch is never the owners"
        );
        assert_eq!(author_of(&[said(None)], "jas", None), "jas", "the person who opened it");
        assert_eq!(author_of(&[], "owner", None), "owner");
    }

    #[test]
    fn a_session_that_carried_her_line_keeps_her_as_author() {
        let s = Store::open(std::path::Path::new(":memory:")).unwrap();
        assert_eq!(marked(&s, "b", "room-r-3"), None);
        mark(&s, "b", "room-r-3", OWNER);
        assert_eq!(marked(&s, "b", "room-r-3"), None, "the owner marks nothing");
        mark(&s, "b", "room-r-3", "jas");
        let m = marked(&s, "b", "room-r-3");
        assert_eq!(author_of(&[said(None)], "owner", m.as_deref()), "jas");
        assert_eq!(marked(&s, "b", "room-r-4"), None, "a new join is a new session");
    }
}
