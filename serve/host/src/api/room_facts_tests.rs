//! What `myRooms` tells an invited person of who sits in her room and which agents she added herself (the facts her
//! group header and + sheet need), through the real `dispatch` against a real kith-auth in a temp folder. The property
//! of `invitee-access`: nothing of another person (an id, a contact, a grant) and nothing of the owner's leaves, and an
//! agent the owner removed and put back is never hers to take back.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::{Caller, NotAllowed};
use super::dispatch;
use super::rig::Rig;
use crate::chat::room_people::FLAG;
use crate::remote::members::{self, Listed};
use serde_json::{Value, json};

async fn call(r: &Rig, who: &Caller, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, who, method, b).await
}

/// `name` (lower-case is her person id), let in with `agents` (agent -> role).
async fn person_with(r: &Rig, name: &str, agents: Value) {
    let made = call(r, &Caller::Local, "createInvite", json!({"name": name, "agents": agents})).await.unwrap();
    let id = name.to_lowercase();
    let listed = [Listed {
        membership_id: format!("mem_{id}"),
        user_id: format!("user_{id}"),
        invite_id: made["inviteId"].as_str().unwrap().to_owned(),
        // The room is told the account's name, never the one the owner typed.
        name: Some(name.to_owned()),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
}

fn room_of(r: &Rig, agents: &[&str]) -> String {
    let members: Vec<String> = agents.iter().map(|a| r.owner_bot(a)).collect();
    let cfg = serde_json::from_value(json!({"id": "", "kind": "group", "name": "Crew", "members": members})).unwrap();
    r.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned()
}

async fn seat(r: &Rig, room: &str, person: &str) {
    call(r, &Caller::Local, "addRoomPerson", json!({"room": room, "person": person})).await.unwrap();
}

async fn rooms_of(r: &Rig, phone: &Caller) -> Value {
    call(r, phone, "myRooms", json!({})).await.unwrap()["rooms"][0].clone()
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn she_is_told_who_sits_in_the_room_by_name_and_nothing_else_of_them() {
    let r = Rig::new().await;
    r.hub.store.kv_set(FLAG, "on").unwrap();
    r.auth(&["person", "kai", "name=Kai"]);
    person_with(&r, "Sam", json!({"house": "member"})).await;
    person_with(&r, "Ann", json!({"house": "member"})).await;
    let room = room_of(&r, &["house"]);
    seat(&r, &room, "sam").await;
    let phone = r.device("sam-phone", Some("sam"));
    // Alone with the owner.
    let one = rooms_of(&r, &phone).await;
    let key = r.hub.store.person_key(&["sam".to_owned()]);
    assert_eq!(
        one["members"],
        json!([{"name": "Kai", "owner": true, "you": false}, {"name": "Sam", "owner": false, "you": true, "key": key}])
    );
    // Ann comes: she is listed at the next read, by name; and nothing that names her otherwise.
    seat(&r, &room, "ann").await;
    let two = rooms_of(&r, &phone).await;
    let names: Vec<_> = two["members"].as_array().unwrap().iter().map(|m| m["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Kai", "Ann", "Sam"]);
    for m in two["members"].as_array().unwrap() {
        let keys: std::collections::BTreeSet<_> = m.as_object().unwrap().keys().cloned().collect();
        // Ann's list replaced Sam's membership in the cloud's, so no account of his is known here: no `sky`.
        let want: &[&str] = match m["name"].as_str().unwrap() {
            "Kai" => &["name", "owner", "you"],
            "Ann" => &["key", "name", "owner", "sky", "you"],
            _ => &["key", "name", "owner", "you"],
        };
        assert_eq!(keys, want.iter().map(|k| (*k).to_owned()).collect(), "{m}");
    }
    assert_eq!(two["members"][1]["you"], false, "Ann is not her");
    let text = two.to_string();
    for leak in ["user_ann", "mem_ann", "invite", "contact", "\"ann\""] {
        assert!(!text.contains(leak), "{leak} in {text}");
    }
    // She leaves: nobody is listed to her any more.
    call(&r, &Caller::Local, "removeRoomPerson", json!({"room": room, "person": "ann"})).await.unwrap();
    assert_eq!(rooms_of(&r, &phone).await["members"].as_array().unwrap().len(), 2);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_agent_she_added_says_so_to_her_alone_and_an_owner_re_add_is_not_hers_to_take_back() {
    let r = Rig::new().await;
    r.hub.store.kv_set(FLAG, "on").unwrap();
    person_with(&r, "Sam", json!({"house": "member", "money": "member"})).await;
    person_with(&r, "Ann", json!({"house": "member", "money": "member"})).await;
    let room = room_of(&r, &["house"]);
    seat(&r, &room, "sam").await;
    seat(&r, &room, "ann").await;
    let sam = r.device("sam-phone", Some("sam"));
    let ann = r.device("ann-phone", Some("ann"));

    // The owner has set the agent up on this computer (an owner bot of it exists); a room only lists it by that bot.
    r.owner_bot("money");
    call(&r, &sam, "addRoomAgent", json!({"room": room, "agent": "money"})).await.unwrap();
    let mine = rooms_of(&r, &sam).await;
    // `owner_bot` makes a bot each call, so the ids are read back from what she is shown.
    let id_of = |v: &Value, name: &str| {
        v["agentList"].as_array().unwrap().iter().find(|a| a["name"] == name).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let (house, money) = (id_of(&mine, "house"), id_of(&mine, "money"));
    let by_id =
        |v: &Value, id: &str| v["agentList"].as_array().unwrap().iter().find(|a| a["id"] == id).cloned().unwrap();
    assert_eq!(by_id(&mine, &money)["addedBy"], "you");
    assert!(by_id(&mine, &house).get("addedBy").is_none(), "the owner's own agent is nobody's to take back");
    // Ann sees the agent in the room, but never who added it.
    let hers = rooms_of(&r, &ann).await;
    assert!(by_id(&hers, &money).get("addedBy").is_none(), "{hers}");
    assert!(!hers.to_string().contains("sam"), "{hers}");
    assert!(call(&r, &ann, "removeRoomAgent", json!({"room": room, "agent": "money"})).await.is_err());

    // The owner takes it out by his own edit, then puts it back: it is his now, not hers.
    r.hub.update_bot(&json!({"id": room, "members": [house.clone()]})).unwrap();
    // A room with people takes a member only after the live check of everyone in it, as the owner's own edit does.
    let patch = json!({"id": room, "members": [house.clone(), money.clone()]});
    let verified = crate::chat::room_people::verify_adds(&r.hub, &patch).await.unwrap();
    r.hub.update_bot_checked(&patch, verified.as_ref()).unwrap();
    let again = rooms_of(&r, &sam).await;
    assert!(by_id(&again, &money).get("addedBy").is_none(), "a stale mark would call the owner's add hers: {again}");
    let e = call(&r, &sam, "removeRoomAgent", json!({"room": room, "agent": "money"})).await.unwrap_err();
    assert!(e.is::<NotAllowed>(), "{e:#}");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_bot_guest_and_the_owner_are_given_none_of_it() {
    let r = Rig::new().await;
    r.hub.store.kv_set(FLAG, "on").unwrap();
    // Both methods stay on the member list alone: a bot guest's list names neither.
    assert!(!super::roles::bot_may("myRooms"));
    assert!(!super::roles::bot_may("memberWork"));
    let e = call(&r, &Caller::Local, "myRooms", json!({})).await.unwrap_err();
    assert!(e.is::<NotAllowed>() || !e.to_string().is_empty());
}
