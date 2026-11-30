//! A person seated in a group room with an agent they lack: the room grant, the agent's group setting, and what `resolve
//! --room` answers (access/rules/room.rs). A suspension drops the grant by refusing first and an undo gives it back.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};

use super::writes::Rig;

fn world() -> Value {
    json!({
        "people": {
            "kai": {"owner": true},
            "jas": {"name": "Jasmine"},
            "sam": {},
            "bot-a": {"bot_of": "sam"},
        },
        "members": {
            "house": {"sam": {"preset": "member"}},
        },
    })
}

fn room(rig: &mut Rig, agent: &str, person: &str) -> Value {
    rig.call(
        "people.resolve",
        &json!({"agent": agent, "person": person, "room": "grp1"}),
    )
    .unwrap()
}

fn grant(rig: &mut Rig, person: &str, remove: bool) -> Result<Vec<String>, String> {
    rig.lines(
        "people.roomGrant",
        &json!({"agent": "coder", "person": person, "room": "grp1", "remove": remove}),
    )
}

#[test]
fn without_a_grant_she_is_refused_and_the_reader_answer_is_offered() {
    let mut rig = Rig::new(&world());
    let a = room(&mut rig, "coder", "jas");
    assert_eq!(a["allowed"], json!(false));
    assert_eq!(a["room"]["granted"], json!(false));
    assert_eq!(a["room"]["drop"], json!(false));
    assert_eq!(a["room"]["reader"]["mode"], json!("default"));
    assert_eq!(a["room"]["reader"]["access"]["read"], json!([]));
    // without --room nothing changes
    let plain = rig
        .call(
            "people.resolve",
            &json!({"agent": "coder", "person": "jas"}),
        )
        .unwrap();
    assert!(plain.get("room").is_none() && plain["allowed"] == json!(false));
    // a member is answered as before, with no room object
    let sam = room(&mut rig, "house", "sam");
    assert!(sam["allowed"] == json!(true) && sam.get("room").is_none());
}

#[test]
fn a_grant_makes_her_the_reader_in_that_room_only() {
    let mut rig = Rig::new(&world());
    grant(&mut rig, "jas", false).unwrap();
    // idempotent
    let once = rig.tables()["room_grants"].clone();
    grant(&mut rig, "jas", false).unwrap();
    assert_eq!(rig.tables()["room_grants"], once);
    let a = room(&mut rig, "coder", "jas");
    assert_eq!(a["allowed"], json!(true));
    assert_eq!(a["room"]["granted"], json!(true));
    assert_eq!(
        (
            &a["mode"],
            &a["trusted"],
            &a["helpers"],
            &a["doors"],
            &a["jobs"]
        ),
        (
            &json!("default"),
            &json!(false),
            &json!([]),
            &json!([]),
            &json!([])
        )
    );
    // not in another room, not for another agent, and no `may`
    let other = rig
        .call(
            "people.resolve",
            &json!({"agent": "coder", "person": "jas", "room": "grp2"}),
        )
        .unwrap();
    assert_eq!(other["allowed"], json!(false));
    assert_eq!(room(&mut rig, "scout", "jas")["allowed"], json!(false));
    let may = rig
        .call("people.may", &json!({"agent": "coder", "person": "jas"}))
        .unwrap();
    assert_eq!(may["allowed"], json!(false));
    // removing it (and removing what is not there)
    grant(&mut rig, "jas", true).unwrap();
    grant(&mut rig, "jas", true).unwrap();
    assert_eq!(room(&mut rig, "coder", "jas")["allowed"], json!(false));
    assert!(rig.tables().get("room_grants").is_none());
}

#[test]
fn the_owner_and_bots_are_refused_a_grant() {
    let mut rig = Rig::new(&world());
    assert!(grant(&mut rig, "kai", false).is_err());
    assert!(grant(&mut rig, "bot-a", false).is_err());
    assert!(grant(&mut rig, "nobody", false).is_err());
}

#[test]
fn a_revoke_ends_the_grant_first_and_an_undo_restores_it_exactly() {
    let mut rig = Rig::new(&world());
    grant(&mut rig, "jas", false).unwrap();
    let before = rig.tables()["room_grants"].clone();
    rig.lines("people.suspend", &json!({"id": "jas"})).unwrap();
    let a = room(&mut rig, "coder", "jas");
    assert_eq!(a["allowed"], json!(false));
    assert!(
        a.get("room").is_none(),
        "a revoked person gets no room answer"
    );
    rig.lines("people.undo", &json!({"id": "jas"})).unwrap();
    assert_eq!(rig.tables()["room_grants"], before);
    assert_eq!(room(&mut rig, "coder", "jas")["allowed"], json!(true));
}

#[test]
fn a_rename_leaves_the_grant_where_it_is_and_a_removal_forgets_it() {
    let mut rig = Rig::new(&world());
    grant(&mut rig, "jas", false).unwrap();
    rig.lines(
        "people.renamePerson",
        &json!({"id": "jas", "to": "jasmine"}),
    )
    .unwrap();
    assert_eq!(room(&mut rig, "coder", "jas")["allowed"], json!(true));
    assert!(rig.tables()["room_grants"]["coder"]["grp1"]["jas"].is_object());
    rig.lines("people.removePerson", &json!({"id": "jasmine"}))
        .unwrap();
    assert!(rig.tables().get("room_grants").is_none());
}

#[test]
fn the_agent_setting_defaults_to_keep_and_is_read_and_set() {
    let mut rig = Rig::new(&world());
    let get = |rig: &mut Rig| {
        rig.call("people.agentGroups", &json!({"agent": "coder"}))
            .unwrap()["value"]
            .clone()
    };
    assert_eq!(get(&mut rig), json!("keep"));
    rig.call(
        "people.agentGroups",
        &json!({"agent": "coder", "value": "drop"}),
    )
    .unwrap();
    assert_eq!(get(&mut rig), json!("drop"));
    assert_eq!(room(&mut rig, "coder", "jas")["room"]["drop"], json!(true));
    rig.call(
        "people.agentGroups",
        &json!({"agent": "coder", "value": "keep"}),
    )
    .unwrap();
    assert!(rig.tables().get("agent_groups").is_none());
    assert!(
        rig.call(
            "people.agentGroups",
            &json!({"agent": "coder", "value": "maybe"})
        )
        .is_err()
    );
}

#[test]
fn her_spending_is_held_to_the_limit_given_with_the_grant_and_to_nothing_without_one() {
    let mut rig = Rig::new(&world());
    grant(&mut rig, "jas", false).unwrap();
    let a = room(&mut rig, "coder", "jas");
    assert_eq!(
        (&a["budget"], &a["budget_agent"]),
        (&json!("0"), &json!("coder"))
    );
    rig.lines(
        "people.roomGrant",
        &json!({"agent": "coder", "person": "jas", "room": "grp1", "budget": "5"}),
    )
    .unwrap();
    assert_eq!(room(&mut rig, "coder", "jas")["budget"], json!("5"));
    assert!(
        rig.lines(
            "people.roomGrant",
            &json!({"agent": "coder", "person": "jas", "room": "grp1", "budget": "lots"}),
        )
        .is_err()
    );
}
