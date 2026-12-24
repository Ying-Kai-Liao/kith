//! Roles in a room (`roles.rs`): who may be seated, the lead as the reserved role, and that a role leaves with its holder.

#![allow(clippy::unwrap_used)]

use super::roles::{read, set};
use super::tests::{ROOM, hub};
use serde_json::{Value, json};

fn roles(hub: &crate::hub::Hub) -> Vec<(String, Option<String>)> {
    let v = read(&hub.store, ROOM).unwrap();
    v["roles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["id"].as_str().unwrap().to_owned(), r["holder"].as_str().map(str::to_owned)))
        .collect()
}

fn pair(id: &str, holder: &str) -> (String, Option<String>) {
    (id.to_owned(), Some(holder.to_owned()))
}

#[test]
fn a_room_with_a_lead_offers_it_as_the_role_lead_and_no_other() {
    let hub = hub();
    assert_eq!(roles(&hub), [pair("lead", "b-pm")]);
    let v = read(&hub.store, ROOM).unwrap();
    assert_eq!(v["roles"][0], json!({"id": "lead", "name": "Lead", "holder": "b-pm", "reserved": true}));
    assert!(read(&hub.store, "b-pm").is_err(), "an agent's chat has no roles");
    assert!(read(&hub.store, "nope").is_err());
}

#[test]
fn a_role_has_one_holder_an_agent_may_hold_several_and_null_clears() {
    let hub = hub();
    set(&hub, ROOM, "  Reporter ", Some("coder")).unwrap();
    set(&hub, ROOM, "Reviewer", Some("b-coder")).unwrap();
    assert_eq!(roles(&hub), [pair("lead", "b-pm"), pair("reporter", "b-coder"), pair("reviewer", "b-coder")]);
    // Same again is the same; another holder replaces the first; the spelling of the last write shows.
    set(&hub, ROOM, "reporter", Some("coder")).unwrap();
    let v = set(&hub, ROOM, "REPORTER", Some("designer")).unwrap();
    assert_eq!(v["roles"][1], json!({"id": "reporter", "name": "REPORTER", "holder": "b-designer", "reserved": false}));
    set(&hub, ROOM, "reviewer", None).unwrap();
    set(&hub, ROOM, "reviewer", None).unwrap();
    assert_eq!(roles(&hub), [pair("lead", "b-pm"), pair("reporter", "b-designer")]);
}

#[test]
fn only_a_seated_kith_agent_holds_a_role_and_a_name_is_one_to_forty_characters() {
    let hub = hub();
    for bad in ["", "   ", &"x".repeat(41), "a\nb"] {
        assert!(set(&hub, ROOM, bad, Some("coder")).is_err(), "{bad:?}");
    }
    set(&hub, ROOM, &"x".repeat(40), Some("coder")).unwrap();
    assert!(set(&hub, ROOM, "writer", Some("nobody")).is_err(), "not in the room");
    assert!(set(&hub, ROOM, "writer", Some("b-nobody")).is_err());
    assert!(set(&hub, "b-pm", "writer", Some("coder")).is_err(), "an agent's chat is no room");
    assert!(set(&hub, "nope", "writer", Some("coder")).is_err());
    // An agent that exists but is not in this room.
    hub.store.save_bot(&super::tests::agent_bot("b-out", "outsider")).unwrap();
    assert!(set(&hub, ROOM, "writer", Some("outsider")).is_err());
    assert!(set(&hub, ROOM, "writer", Some("b-out")).is_err());
}

#[test]
fn the_role_lead_is_the_rooms_lead_with_its_refusals() {
    let hub = hub();
    let lead = || hub.store.bot(ROOM).unwrap().unwrap().config.lead;
    let v = set(&hub, ROOM, " Lead ", Some("b-coder")).unwrap();
    assert_eq!(lead().as_deref(), Some("coder"), "stored once, as the lead");
    assert_eq!(v["roles"], json!([{"id": "lead", "name": "Lead", "holder": "b-coder", "reserved": true}]));
    assert_eq!(hub.store.room_roles(ROOM), vec![], "no second copy in room_roles");
    assert!(set(&hub, ROOM, "lead", Some("nobody")).is_err());
    assert_eq!(set(&hub, ROOM, "lead", None).unwrap()["roles"], json!([]));
    assert_eq!(lead(), None);
}

#[tokio::test]
async fn the_role_lead_is_refused_while_a_goal_is_live() {
    let (hub, asks) = (hub(), std::sync::Arc::new(super::tests::FakeAsks::default()));
    super::tests::open(&hub, &asks).await;
    assert!(set(&hub, ROOM, "lead", Some("coder")).is_err());
    assert!(set(&hub, ROOM, "lead", None).is_err());
    // Other roles are not the goal's business.
    set(&hub, ROOM, "writer", Some("coder")).unwrap();
}

#[test]
fn an_edit_of_the_room_keeps_the_roles_and_taking_the_holder_out_clears_them() {
    let hub = hub();
    set(&hub, ROOM, "writer", Some("coder")).unwrap();
    set(&hub, ROOM, "editor", Some("designer")).unwrap();
    hub.update_bot(&json!({"id": ROOM, "name": "Build 2", "roles": [], "members": ["b-pm", "b-coder", "b-designer"]}))
        .unwrap();
    assert_eq!(roles(&hub), [pair("lead", "b-pm"), pair("writer", "b-coder"), pair("editor", "b-designer")]);
    hub.update_bot(&json!({"id": ROOM, "members": ["b-pm", "b-designer"]})).unwrap();
    assert_eq!(roles(&hub), [pair("lead", "b-pm"), pair("editor", "b-designer")], "the writer left with its role");
    // Put back in, it holds nothing it held before.
    hub.update_bot(&json!({"id": ROOM, "members": ["b-pm", "b-designer", "b-coder"]})).unwrap();
    assert_eq!(roles(&hub), [pair("lead", "b-pm"), pair("editor", "b-designer")]);
}

#[tokio::test]
async fn deleting_the_agent_or_the_room_drops_its_roles() {
    let hub = hub();
    set(&hub, ROOM, "writer", Some("coder")).unwrap();
    set(&hub, ROOM, "editor", Some("designer")).unwrap();
    hub.delete_bot("b-coder").unwrap();
    assert_eq!(roles(&hub), [pair("lead", "b-pm"), pair("editor", "b-designer")]);
    hub.delete_bot(ROOM).unwrap();
    assert_eq!(hub.store.room_roles(ROOM), vec![]);
}

#[tokio::test]
async fn deleting_the_leads_agent_clears_the_lead() {
    let hub = hub();
    hub.delete_bot("b-pm").unwrap();
    assert_eq!(hub.store.bot(ROOM).unwrap().unwrap().config.lead, None, "the stale name is gone");
    let v: Value = read(&hub.store, ROOM).unwrap();
    assert_eq!(v["roles"], json!([]));
}

#[tokio::test]
async fn a_lead_with_a_live_goal_is_left_when_its_agent_is_deleted() {
    let (hub, asks) = (hub(), std::sync::Arc::new(super::tests::FakeAsks::default()));
    super::tests::open(&hub, &asks).await;
    hub.delete_bot("b-pm").unwrap();
    assert_eq!(hub.store.bot(ROOM).unwrap().unwrap().config.lead.as_deref(), Some("pm"));
}
