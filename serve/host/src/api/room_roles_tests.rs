//! Roles and group routines are the owner's alone: no member, bot guest or paired computer may call them (default-deny), and
//! the owner's calls reach the handlers. Against a real kith-auth in a temp folder, as `room_people_tests`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::{Caller, NotAllowed};
use super::dispatch;
use super::rig::Rig;
use super::roles;
use crate::remote::members::{self, Listed};
use kith_wire::rpc::{BOT_METHODS, BOT_PENDING_METHODS, OWNER_METHODS, PEER_METHODS};
use serde_json::{Value, json};

const METHODS: [&str; 6] =
    ["setRoomRole", "roomRoles", "roomRoutines", "roomRoutineSave", "roomRoutine", "roomRoutineRuns"];

async fn call(r: &Rig, who: &Caller, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, who, method, b).await
}

fn room_of(r: &Rig, agents: &[&str]) -> String {
    let members: Vec<String> = agents.iter().map(|a| r.owner_bot(a)).collect();
    let cfg = serde_json::from_value(json!({"id": "", "kind": "group", "name": "Crew", "members": members})).unwrap();
    r.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned()
}

#[test]
fn no_list_but_the_owners_names_a_role_or_group_routine_method() {
    for m in METHODS {
        assert!(OWNER_METHODS.contains(&m), "{m} is the owner's");
        assert!(!roles::member_may(m), "{m} is not a member's");
        assert!(!roles::UNPROVEN_METHODS.contains(&m), "{m}");
        assert!(!BOT_METHODS.contains(&m) && !BOT_PENDING_METHODS.contains(&m), "{m} is not a bot guest's");
        assert!(!PEER_METHODS.contains(&m), "{m} is not another computer's");
    }
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_member_is_refused_every_one_and_the_owner_reaches_them() {
    let r = Rig::new().await;
    let made =
        call(&r, &Caller::Local, "createInvite", json!({"name": "Sam", "agents": {"house": "member"}})).await.unwrap();
    let listed = [Listed {
        membership_id: "mem_sam".into(),
        user_id: "user_sam".into(),
        invite_id: made["inviteId"].as_str().unwrap().to_owned(),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
    let sam = r.device("sam-phone", Some("sam"));
    let room = room_of(&r, &["house"]);
    let body = json!({"room": room, "role": "writer", "agent": "house", "id": "x", "name": "n", "task": "t", "op": "run",
        "schedule": {"cron": "0 9 * * *"}});
    for m in METHODS {
        let e = call(&r, &sam, m, body.clone()).await.unwrap_err();
        assert!(e.is::<NotAllowed>(), "{m}: {e:#}");
    }
    assert!(r.hub.store.room_roles(&room).is_empty(), "the refused call changed nothing");

    // The owner sets and reads a role, and makes, reads and removes a routine for it.
    let set = call(&r, &Caller::Local, "setRoomRole", json!({"room": room, "role": "Writer", "agent": "house"}))
        .await
        .unwrap();
    let read = call(&r, &Caller::Local, "roomRoles", json!({"room": room})).await.unwrap();
    assert_eq!(set, read);
    assert_eq!(read["roles"][0]["id"], "writer");
    let mut save = body.clone();
    save["id"] = Value::Null;
    let saved = call(&r, &Caller::Local, "roomRoutineSave", save).await.unwrap()["routine"].clone();
    let house = r.hub.store.bot(&room).unwrap().unwrap().config.members[0].clone();
    assert_eq!((saved["role"].as_str(), saved["holder"].as_str()), (Some("writer"), Some(house.as_str())));
    let listed = call(&r, &Caller::Local, "roomRoutines", json!({"room": room})).await.unwrap();
    assert_eq!(listed["routines"][0], saved);
    let id = saved["id"].clone();
    let runs = call(&r, &Caller::Local, "roomRoutineRuns", json!({"room": room, "id": id})).await.unwrap();
    assert_eq!(runs["runs"], json!([]));
    let gone = call(&r, &Caller::Local, "roomRoutine", json!({"room": room, "id": id, "op": "remove"})).await.unwrap();
    assert_eq!(gone["routine"], Value::Null);
}
