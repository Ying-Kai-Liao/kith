//! A group room's project is the project of everyone seated in it (`agent::project_access`): derived live, never stored.
//! The union with the person's own shares, the cut when the seat goes (leave, pause), a project two groups share, who
//! never gets one (room persons, the owner), and what `people` lists as `groupProjects`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::Caller;
use super::dispatch;
use super::rig::{Rig, rechecked};
use crate::agent::project_access::{self, Via};
use crate::chat::room_people::FLAG;
use crate::remote::members::{self, Listed};
use serde_json::{Value, json};

async fn call(r: &Rig, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, &Caller::Local, method, b).await
}

/// A room of `house` named `name` with `project`, which seats sam.
async fn room_with(r: &Rig, name: &str, project: Option<&str>) -> String {
    let members = vec![r.owner_bot("house")];
    let cfg = serde_json::from_value(json!({"id": "", "kind": "group", "name": name, "members": members})).unwrap();
    let room = r.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned();
    set_project(r, &room, project);
    call(r, "addRoomPerson", json!({"room": room, "person": "sam"})).await.unwrap();
    room
}

fn set_project(r: &Rig, room: &str, project: Option<&str>) {
    let mut cfg = r.hub.store.bot(room).unwrap().unwrap().config;
    cfg.project = project.map(str::to_owned);
    r.hub.store.save_bot(&cfg).unwrap();
}

/// Sam holds `house`.
async fn rig() -> Rig {
    let r = Rig::new().await;
    r.hub.store.kv_set(FLAG, "on").unwrap();
    let made = call(&r, "createInvite", json!({"name": "Sam", "agents": {"house": "member"}})).await.unwrap();
    let listed = [Listed {
        membership_id: "mem_sam".into(),
        user_id: "user_sam".into(),
        invite_id: made["inviteId"].as_str().unwrap().to_owned(),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
    r
}

async fn ids(r: &Rig, person: &str) -> Vec<String> {
    project_access::allowed(&r.hub.store, person).await
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_member_has_the_projects_of_the_groups_they_are_in_until_they_leave() {
    let r = rig().await;
    let room = room_with(&r, "Trip", Some("alpha")).await;
    assert_eq!(ids(&r, "sam").await, ["alpha"], "no share of their own, and the room's project is theirs");
    let via = project_access::projects_of(&r.hub.store, "sam").await;
    assert_eq!(via, [("alpha".to_owned(), Via::Group { room: room.clone(), name: "Trip".to_owned() })]);
    assert!(r.hub.store.person("sam").unwrap().projects.is_empty(), "nothing is stored for them");

    call(&r, "removeRoomPerson", json!({"room": room, "person": "sam"})).await.unwrap();
    assert!(ids(&r, "sam").await.is_empty(), "out of the room, out of its project");
    call(&r, "addRoomPerson", json!({"room": room, "person": "sam"})).await.unwrap();
    assert_eq!(ids(&r, "sam").await, ["alpha"], "back in, back in the project");

    set_project(&r, &room, None);
    assert!(ids(&r, "sam").await.is_empty(), "a room cleared of its project gives none");
    set_project(&r, &room, Some("beta"));
    assert_eq!(ids(&r, "sam").await, ["beta"], "a changed project is the new one");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_individual_share_survives_every_group_cut_and_two_groups_on_one_project_keep_it() {
    let r = rig().await;
    r.hub.store.set_person_projects("sam", &["alpha".to_owned()]).unwrap();
    let one = room_with(&r, "One", Some("beta")).await;
    let two = room_with(&r, "Two", Some("beta")).await;
    assert_eq!(ids(&r, "sam").await, ["alpha", "beta"], "each project once, however many ways they have it");
    call(&r, "removeRoomPerson", json!({"room": one, "person": "sam"})).await.unwrap();
    assert_eq!(ids(&r, "sam").await, ["alpha", "beta"], "the other group still has it");
    call(&r, "removeRoomPerson", json!({"room": two, "person": "sam"})).await.unwrap();
    assert_eq!(ids(&r, "sam").await, ["alpha"], "the share of their own is never touched by a group");
    assert_eq!(r.hub.store.person("sam").unwrap().projects, ["alpha"]);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_paused_person_has_no_group_project_and_an_undo_gives_it_back() {
    let r = rig().await;
    room_with(&r, "Trip", Some("alpha")).await;
    r.hub.store.suspend_person("sam").unwrap();
    assert!(ids(&r, "sam").await.is_empty(), "paused: no seat, no project");
    r.hub.store.restore_person("sam").unwrap();
    assert_eq!(ids(&r, "sam").await, ["alpha"], "the undo needs nothing more");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_owner_a_room_person_and_a_person_with_no_row_get_no_group_project() {
    let r = rig().await;
    room_with(&r, "Trip", Some("alpha")).await;
    for who in ["owner", "room-abc", "nobody"] {
        assert!(ids(&r, who).await.is_empty(), "{who}");
    }
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_people_list_names_group_projects_apart_and_set_person_access_never_stores_them() {
    let r = rig().await;
    let room = room_with(&r, "Trip", Some("alpha")).await;
    let listed = call(&r, "people", json!({})).await.unwrap();
    let sam = listed["people"].as_array().unwrap().iter().find(|p| p["personId"] == "sam").unwrap().clone();
    assert_eq!(sam["groupProjects"], json!([{"project": "alpha", "room": room, "roomName": "Trip"}]));
    assert_eq!(sam["projects"], json!([]), "their own shares only");
    call(&r, "setPersonAccess", json!({"personId": "sam", "projects": sam["projects"]})).await.unwrap();
    assert!(r.hub.store.person("sam").unwrap().projects.is_empty(), "what the client wrote back is what they own");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn deleting_the_room_ends_what_runs_in_its_project() {
    let r = rig().await;
    let room = room_with(&r, "Trip", Some("alpha")).await;
    let mut sams = r.tapped_bot("sam");
    r.hub.delete_bot(&room).unwrap();
    assert!(ids(&r, "sam").await.is_empty(), "no room, no project");
    assert!(rechecked(&mut sams), "their running turn is told");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn deleting_the_agent_that_seated_them_ends_what_runs_in_the_rooms_project() {
    let r = rig().await;
    let room = room_with(&r, "Trip", Some("alpha")).await;
    let house = r.hub.store.bot(&room).unwrap().unwrap().config.members[0].clone();
    let mut sams = r.tapped_bot("sam");
    r.hub.delete_bot(&house).unwrap();
    assert!(ids(&r, "sam").await.is_empty(), "no agent of theirs left, no seat, no project");
    assert!(rechecked(&mut sams), "their running turn is told");
}
