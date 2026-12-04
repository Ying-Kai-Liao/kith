//! The welcome an invited person is told on landing in a chat with a shared agent or in a room: levels from their own
//! grant, a Can ask agent's questions only, an agent taken away dropping out, nothing for the owner. Through the real
//! `dispatch` against a real kith-auth in a temp folder (the invitee-access property: no more than they were granted).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::Caller;
use super::dispatch;
use super::rig::Rig;
use crate::chat::room_people::FLAG;
use crate::remote::members::{self, Listed};
use serde_json::{Value, json};

async fn call(r: &Rig, who: &Caller, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, who, method, b).await
}

async fn person_with(r: &Rig, name: &str, agents: Value) {
    let made = call(r, &Caller::Local, "createInvite", json!({"name": name, "agents": agents})).await.unwrap();
    let id = name.to_lowercase();
    let listed = [Listed {
        membership_id: format!("mem_{id}"),
        user_id: format!("user_{id}"),
        invite_id: made["inviteId"].as_str().unwrap().to_owned(),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
}

/// Both rig agents share one folder (the rig's): its agent.md holds the starters.
fn with_starters(r: &Rig) {
    std::fs::write(r.dir.join("agent.md"), "---\nname: x\nstarters:\n  - Plan my week\n  - What can you do?\n---\n")
        .unwrap();
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_chat_welcome_has_the_level_of_her_grant_and_a_can_ask_agent_only_questions() {
    let r = Rig::new().await;
    with_starters(&r);
    r.auth(&["person", "kai", "name=Kai"]);
    person_with(&r, "Sam", json!({"house": "member", "money": "guest"})).await;
    let house = r.owner_bot("house");
    r.owner_bot("money");
    r.hub.update_bot(&json!({"id": house, "description": "Keeps the house\nmore"})).unwrap();
    let sam = r.device("sam-phone", Some("sam"));

    let work = call(&r, &sam, "startChat", json!({"agent": "house"})).await.unwrap()["bot"]["welcome"].clone();
    assert_eq!(work["ownerName"], "Kai");
    assert_eq!(work["items"][0]["level"], "work");
    assert_eq!(work["items"][0]["line"], "Keeps the house");
    assert_eq!(work["starters"], json!(["Plan my week", "What can you do?"]));

    let ask = call(&r, &sam, "startChat", json!({"agent": "money"})).await.unwrap()["bot"]["welcome"].clone();
    assert_eq!(ask["items"][0]["level"], "ask");
    assert_eq!(ask["starters"], json!(["What can you do?"]), "a Can ask agent shows only questions");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_agent_without_starters_shows_none_and_the_owner_is_told_no_welcome() {
    let r = Rig::new().await;
    r.auth(&["person", "kai", "name=Kai"]);
    person_with(&r, "Sam", json!({"house": "member"})).await;
    let house = r.owner_bot("house");
    let sam = r.device("sam-phone", Some("sam"));
    let w = call(&r, &sam, "startChat", json!({"agent": "house"})).await.unwrap()["bot"]["welcome"].clone();
    assert_eq!(w["starters"], json!([]));
    // The owner's own row of the bot, and a call that is not theirs, carry no welcome.
    assert!(r.hub.bot_json(&r.hub.store.bot(&house).unwrap().unwrap()).get("welcome").is_none());
    assert!(call(&r, &Caller::Local, "startChat", json!({"agent": "house"})).await.is_err());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_room_welcome_lists_only_the_agents_she_holds_at_her_level() {
    let r = Rig::new().await;
    with_starters(&r);
    r.hub.store.kv_set(FLAG, "on").unwrap();
    r.auth(&["person", "kai", "name=Kai"]);
    person_with(&r, "Sam", json!({"house": "member", "money": "guest"})).await;
    let members = [r.owner_bot("house"), r.owner_bot("money")];
    let cfg = serde_json::from_value(json!({"id": "", "kind": "group", "name": "Crew", "members": members})).unwrap();
    let room = r.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned();
    call(&r, &Caller::Local, "addRoomPerson", json!({"room": room, "person": "sam"})).await.unwrap();
    let sam = r.device("sam-phone", Some("sam"));

    let w = call(&r, &sam, "myRooms", json!({})).await.unwrap()["rooms"][0]["welcome"].clone();
    assert_eq!(w["ownerName"], "Kai");
    let items = w["items"].as_array().unwrap();
    assert_eq!(items[0]["kind"], "group");
    assert_eq!(items[0]["name"], "Crew");
    assert_eq!(items[0]["level"], "work");
    let level_of = |id: &str| items.iter().find(|i| i["kind"] == "agent" && i["id"] == id).map(|i| i["level"].clone());
    assert_eq!(level_of("house"), Some(json!("work")));
    assert_eq!(level_of("money"), Some(json!("ask")));
    assert_eq!(w["starters"], json!(["Plan my week", "What can you do?"]), "the first two across the room's agents");
}
