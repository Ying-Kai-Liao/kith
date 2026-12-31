#![allow(clippy::unwrap_used)]

use super::*;
use serde_json::json;

fn ids(all: &[&str]) -> Vec<String> {
    all.iter().map(|i| (*i).to_owned()).collect()
}

fn temp_store() -> Store {
    Store::open(std::path::Path::new(":memory:")).unwrap()
}

#[test]
fn the_typed_name_is_the_owners_alone_and_the_account_name_is_everyones() {
    let s = temp_store();
    s.put_person("guest-1a2b3c", "Label").unwrap();
    let who = ids(&["guest-1a2b3c"]);
    assert_eq!(shown_name(&s, &who, Stored::NONE, View::Owner), "Label");
    assert_eq!(shown_name(&s, &who, Stored::on(&json!({}), "Label"), View::Room), GUEST);
    assert!(s.set_account_name("guest-1a2b3c", "Robin").unwrap());
    assert!(!s.set_account_name("guest-1a2b3c", "Robin").unwrap(), "a repeat changes nothing");
    assert_eq!(shown_name(&s, &who, Stored::NONE, View::Owner), "Robin");
    assert_eq!(shown_name(&s, &who, Stored::NONE, View::Room), "Robin");
    assert_eq!(listed(&s, "guest-1a2b3c", "Label"), ("Robin".to_owned(), Some("Label".to_owned())));
}

#[test]
fn an_id_and_an_address_are_never_a_name() {
    let s = temp_store();
    s.put_person("guest-1a2b3c", "guest-1a2b3c").unwrap();
    s.put_person("kim", "kim@example.com").unwrap();
    for view in [View::Owner, View::Room] {
        assert_eq!(name_of(&s, "guest-1a2b3c", view), GUEST);
        assert_eq!(name_of(&s, "kim", view), GUEST);
        // A person forgotten here keeps the line's name, unless that is the id.
        let mut marked = json!({});
        mark_room(&mut marked);
        assert_eq!(shown_name(&s, &ids(&["gone"]), Stored::on(&marked, "Ann"), view), "Ann");
        assert_eq!(shown_name(&s, &ids(&["gone"]), Stored::on(&marked, "gone"), view), GUEST);
    }
    assert_eq!(clean("kim@example.com"), None);
    assert_eq!(clean(" Ro\u{202e}bin\nLee "), Some("Robin Lee".to_owned()));
}

#[test]
fn a_forgotten_persons_unmarked_name_is_the_owners_alone() {
    let s = temp_store();
    // A line from before the mark may hold the name the owner typed, which nothing on it can tell apart.
    let old = json!({"sender": {"person": "gone", "name": "Label"}});
    assert_eq!(shown_name(&s, &ids(&["gone"]), Stored::on(&old, "Label"), View::Room), GUEST);
    assert_eq!(shown_name(&s, &ids(&["gone"]), Stored::on(&old, "Label"), View::Owner), "Label");
    let mut line = old.clone();
    for_owner(&s, &mut line);
    assert_eq!(line["sender"]["name"], "Label");
}

#[test]
fn a_person_keeps_one_key_under_every_id_and_two_people_never_share_one() {
    let s = temp_store();
    let first = s.person_key(&ids(&["sam"]));
    assert!(first.starts_with("p_") && !first.contains("sam"), "{first}");
    assert_eq!(s.person_key(&ids(&["samuel", "sam"])), first);
    assert_eq!(s.person_key(&ids(&["samuel"])), first);
    assert_ne!(s.person_key(&ids(&["kim"])), first);
}

#[test]
fn an_old_join_line_and_card_are_named_again_for_the_owner() {
    let s = temp_store();
    s.put_person("guest-1a2b3c", "Label").unwrap();
    let mut line =
        json!({"notice": "personJoined", "person": {"id": "guest-1a2b3c", "name": "guest-1a2b3c"}, "text": "x"});
    for_owner(&s, &mut line);
    assert_eq!(line["text"], "Label joined · sees this room from now on");
    let mut card =
        json!({"roomAllow": {}, "person": "guest-1a2b3c", "personName": "Al", "title": "Al asks: Allow Al?"});
    for_owner(&s, &mut card);
    assert_eq!(card["title"], "Label asks: Allow Label?");
}
