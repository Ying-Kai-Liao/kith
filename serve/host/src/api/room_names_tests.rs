//! What a person in a group is called (`person_names`): their account's name once any pull brings it, the owner's typed
//! name for the owner alone until then, and never an id. Through the real `dispatch`, against a real kith-auth.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::Caller;
use super::dispatch;
use super::rig::Rig;
use crate::chat::room_people::FLAG;
use crate::remote::members::{self, Listed};
use serde_json::{Value, json};

async fn call(r: &Rig, who: &Caller, method: &str, b: Value) -> Value {
    dispatch(&r.hub, who, method, b).await.unwrap()
}

/// One pull of the cloud's list with the one member of `invite`, whose account is named `name`.
async fn pull(r: &Rig, invite: &str, name: Option<&str>) {
    let listed = [Listed {
        membership_id: "mem_new".into(),
        user_id: "user_new".into(),
        invite_id: invite.to_owned(),
        name: name.map(str::to_owned),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
}

/// Someone invited without a name and joined before their account had one, seated in a room: the rig, the room, their
/// phone, their id and the invite.
async fn nameless() -> (Rig, String, Caller, String, String) {
    let r = Rig::new().await;
    r.hub.store.kv_set(FLAG, "on").unwrap();
    let made = call(&r, &Caller::Local, "createInvite", json!({"agents": {"house": "member"}})).await;
    let (invite, person) =
        (made["inviteId"].as_str().unwrap().to_owned(), made["personId"].as_str().unwrap().to_owned());
    pull(&r, &invite, None).await;
    let members = vec![r.owner_bot("house")];
    let cfg = serde_json::from_value(json!({"id": "", "kind": "group", "name": "Crew", "members": members})).unwrap();
    let room = r.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned();
    call(&r, &Caller::Local, "addRoomPerson", json!({"room": room, "person": person})).await;
    let phone = r.device("new-phone", Some(&person));
    (r, room, phone, person, invite)
}

/// The name `myRooms` gives the reader themselves.
async fn own_name(r: &Rig, phone: &Caller) -> String {
    let v = call(r, phone, "myRooms", json!({})).await;
    let members = v["rooms"][0]["members"].as_array().unwrap();
    members.iter().find(|m| m["you"] == true).unwrap()["name"].as_str().unwrap().to_owned()
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_name_that_reaches_the_host_on_a_later_pull_names_someone_invited_without_one() {
    let (r, _room, phone, person, invite) = nameless().await;
    pull(&r, &invite, Some("Robin")).await;
    assert_eq!(own_name(&r, &phone).await, "Robin");
    let listed = call(&r, &Caller::Local, "people", json!({})).await;
    let row = listed["people"].as_array().unwrap().iter().find(|p| p["personId"] == person.as_str()).unwrap();
    assert_eq!(row["name"], "Robin", "{row}");
}
