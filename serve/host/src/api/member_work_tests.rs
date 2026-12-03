//! An invited person's Work (`memberWork`) through the real `dispatch` against a real kith-auth in a temp folder: only the
//! topics of a room she is seated in, only when every message of the topic is one she is shown, nothing of the owner's other
//! chats, and nothing at all after she leaves. The property of `invitee-access`: a field of an answer comes only from a line
//! she is shown.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::{Caller, NotAllowed};
use super::dispatch;
use super::rig::Rig;
use crate::chat::room_people::FLAG;
use crate::chat::room_pointer;
use crate::remote::members::{self, Listed};
use crate::store::{Entry, EntryKind, Lane, agent_title};
use serde_json::{Value, json};

async fn call(r: &Rig, who: &Caller, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, who, method, b).await
}

async fn sam_with(r: &Rig, agents: Value) {
    let made = call(r, &Caller::Local, "createInvite", json!({"name": "Sam", "agents": agents})).await.unwrap();
    let listed = [Listed {
        membership_id: "mem_sam".into(),
        user_id: "user_sam".into(),
        invite_id: made["inviteId"].as_str().unwrap().to_owned(),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
}

/// A room of `agents`, with the bot id of each.
fn room_of(r: &Rig, agents: &[&str]) -> (String, Vec<String>) {
    let members: Vec<String> = agents.iter().map(|a| r.owner_bot(a)).collect();
    let cfg = serde_json::from_value(json!({"id": "", "kind": "group", "name": "Crew", "members": members})).unwrap();
    (r.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned(), members)
}

/// Sam holds `house`; a room of `house`, not yet joined.
async fn rig() -> (Rig, String, String, Caller) {
    let r = Rig::new().await;
    r.hub.store.kv_set(FLAG, "on").unwrap();
    sam_with(&r, json!({"house": "member"})).await;
    let (room, bots) = room_of(&r, &["house"]);
    let phone = r.device("sam-phone", Some("sam"));
    (r, room, bots[0].clone(), phone)
}

async fn add(r: &Rig, room: &str) -> i64 {
    let v = call(r, &Caller::Local, "addRoomPerson", json!({"room": room, "person": "sam"})).await.unwrap();
    v["gen"].as_i64().unwrap()
}

fn said(r: &Rig, room: &str, text: &str, origin: i64, at: i64) -> Entry {
    let data = json!({"text": text, "prompter": {"kind": "person", "name": "Sam"}, "sender": {"person": "sam", "name": "Sam"}});
    r.hub.store.insert_entry_from_gen(&Lane::main(room), EntryKind::User, 1, &data, at, origin).unwrap()
}

fn replied(r: &Rig, room: &str, author: &str, text: &str, origin: i64, at: i64) -> Entry {
    let data = json!({"text": text, "final": true, "author": author});
    r.hub.store.insert_entry_from_gen(&Lane::main(room), EntryKind::Agent, 1, &data, at, origin).unwrap()
}

fn titles(v: &Value) -> Vec<&str> {
    v["topics"].as_array().unwrap().iter().map(|t| t["title"].as_str().unwrap()).collect()
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn her_work_is_the_topics_of_her_room_from_her_stay_on_and_only_those() {
    let (r, room, house, phone) = rig().await;
    // Before she came: a topic she is never listed in, whatever it is called.
    said(&r, &room, "secret plan for the launch", 0, 1);
    replied(&r, &room, &house, "Launch secrets. Do not tell.", 0, 2);
    let joined = add(&r, &room).await;
    // After: she asks, the agent answers in the same topic, and a later line in it continues.
    said(&r, &room, "can you cut the film to 30 s?", joined, 3);
    replied(&r, &room, &house, "Here is a 30 s cut. It ends on the report.", joined, 4);
    let after = said(&r, &room, "thanks", joined, 5);
    // The owner's other chat with the same agent has topics of its own that she never reads.
    let owner_chat = Lane::main(&r.owner_bot("house"));
    let own = json!({"text": "do my taxes", "task": true, "prompter": {"kind": "app"}});
    r.hub.store.insert_entry_from_gen(&owner_chat, EntryKind::User, 1, &own, 6, 0).unwrap();

    let v = call(&r, &phone, "memberWork", json!({})).await.unwrap();
    assert_eq!(titles(&v), [agent_title("Here is a 30 s cut. It ends on the report.").unwrap().as_str()], "{v}");
    let t = &v["topics"][0];
    assert_eq!(t["line"], "Here is a 30 s cut.");
    assert_eq!(t["open"], json!({"kind": "room", "id": room}));
    assert_eq!(t["updatedAt"], after.created_at);
    assert_eq!(t["lastLineId"], after.id, "the newest line she is shown, never one from before her stay");
    assert_eq!(t["agents"], json!(["house"]));
    assert!(t.get("waitingOn").is_none());
    let text = v.to_string();
    for leak in ["secret plan", "Launch secrets", "taxes", "topicId", "cwd", "project"] {
        assert!(!text.contains(leak), "{leak} in {text}");
    }
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_topic_that_began_before_she_joined_is_not_continued_into() {
    let (r, room, house, phone) = rig().await;
    let first = said(&r, &room, "first talk", 0, 1);
    let joined = add(&r, &room).await;
    // A minute later: within the idle time, but someone joined, so it is a topic of its own.
    let second = said(&r, &room, "second talk", joined, 60_000);
    assert_ne!(first.topic_id, second.topic_id);
    replied(&r, &room, &house, "Second answer.", joined, 60_001);
    let v = call(&r, &phone, "memberWork", json!({})).await.unwrap();
    assert_eq!(titles(&v), [agent_title("Second answer.").unwrap().as_str()]);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_pointer_that_waits_on_her_flags_the_topic_and_one_on_the_owner_names_him() {
    let (r, room, house, phone) = rig().await;
    let joined = add(&r, &room).await;
    said(&r, &room, "cut it", joined, 1);
    replied(&r, &room, &house, "Subtitles in Chinese only, or both?", joined, 2);
    // The card the pointer points at stays pending (a hold the owner has not answered).
    let card = r
        .hub
        .store
        .insert_entry_from_gen(
            &Lane::main(&room),
            EntryKind::Notice,
            1,
            &json!({"roomAllow": {}, "status": "pending"}),
            3,
            joined,
        )
        .unwrap();
    let pointer = room_pointer::data_waiting(&card.id, "house", "sam", Some("Kai"), &json!({"question": "Subtitles?"}));
    r.hub.store.insert_entry_from_gen(&Lane::main(&room), EntryKind::Notice, 1, &pointer, 4, joined).unwrap();
    let v = call(&r, &phone, "memberWork", json!({})).await.unwrap();
    assert_eq!(v["topics"][0]["waitingOn"], "you", "{v}");
    assert!(v["topics"][0].get("ownerName").is_none());
    assert!(!v.to_string().contains("question"), "no card body: {v}");

    let other = room_pointer::data_waiting(&card.id, "coder", "owner", Some("Kai"), &Value::Null);
    r.hub.store.insert_entry_from_gen(&Lane::main(&room), EntryKind::Notice, 1, &other, 5, joined).unwrap();
    let v = call(&r, &phone, "memberWork", json!({})).await.unwrap();
    assert_eq!(v["topics"][0]["waitingOn"], "you", "hers outranks the owner's");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn leaving_the_room_empties_her_work_and_a_room_she_is_not_in_never_lists() {
    let (r, room, house, phone) = rig().await;
    let joined = add(&r, &room).await;
    said(&r, &room, "cut it", joined, 1);
    replied(&r, &room, &house, "Done.", joined, 2);
    // A room of an agent she holds nothing of has topics too.
    let (other, bots) = room_of(&r, &["money"]);
    said(&r, &other, "owner only", 0, 3);
    replied(&r, &other, &bots[0], "Owner reply.", 0, 4);
    let v = call(&r, &phone, "memberWork", json!({})).await.unwrap();
    assert_eq!(titles(&v), [agent_title("Done.").unwrap().as_str()]);
    call(&r, &phone, "leaveRoom", json!({"room": room})).await.unwrap();
    let v = call(&r, &phone, "memberWork", json!({})).await.unwrap();
    assert_eq!(v, json!({"topics": []}));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn it_is_a_member_read_only_and_the_owners_work_is_unchanged() {
    let (r, room, house, phone) = rig().await;
    let joined = add(&r, &room).await;
    said(&r, &room, "cut it", joined, 1);
    replied(&r, &room, &house, "Done.", joined, 2);
    // The owner is no member; a bot guest has the method on no list.
    let e = call(&r, &Caller::Local, "memberWork", json!({})).await.unwrap_err();
    assert!(e.is::<NotAllowed>(), "{e:#}");
    assert!(!super::roles::bot_may("memberWork"));
    // Kai's Work lists no room topic yet.
    let read = r.hub.store.work_read(0).unwrap();
    assert!(read.topics.is_empty(), "{:?}", read.topics);
    let _ = phone;
}
