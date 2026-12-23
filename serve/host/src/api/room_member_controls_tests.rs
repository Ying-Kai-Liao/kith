//! What a seated person may do about their own turns and messages in a group room: stop the turn their message started,
//! take back their own message, mark the room read for themselves, reply in a thread, paste and ask for a new task. Each
//! is theirs alone: the owner's turns, other people's messages and the owner's read state stay as they were, and a new
//! session (which resets the room for everyone) stays the owner's.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::{Caller, NotAllowed};
use super::dispatch;
use super::rig::Rig;
use crate::chat::room_people::FLAG;
use crate::remote::members::{self, Listed};
use crate::store::{ConvState, EntryKind, Lane};
use serde_json::{Value, json};

async fn call(r: &Rig, who: &Caller, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, who, method, b).await
}

async fn rig() -> (Rig, String, Caller, i64) {
    let r = Rig::new().await;
    r.hub.store.kv_set(FLAG, "on").unwrap();
    let made =
        call(&r, &Caller::Local, "createInvite", json!({"name": "Sam", "agents": {"house": "member"}})).await.unwrap();
    let listed = [Listed {
        membership_id: "mem_sam".into(),
        user_id: "user_sam".into(),
        invite_id: made["inviteId"].as_str().unwrap().to_owned(),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
    let members = vec![r.owner_bot("house")];
    let cfg = serde_json::from_value(json!({"id": "", "kind": "group", "name": "Crew", "members": members})).unwrap();
    let room = r.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned();
    let phone = r.device("sam-phone", Some("sam"));
    let v = call(&r, &Caller::Local, "addRoomPerson", json!({"room": room, "person": "sam"})).await.unwrap();
    (r, room, phone, v["gen"].as_i64().unwrap())
}

fn denied(e: &anyhow::Error) -> bool {
    e.is::<NotAllowed>()
}

fn state(r: &Rig, id: &str) -> ConvState {
    r.hub.store.conversation(id).unwrap().state
}

async fn sam_says(r: &Rig, phone: &Caller, room: &str, stay: i64, text: &str, extra: Value) -> Value {
    let mut b = json!({"botId": room, "text": text, "stay": stay, "clientNonce": text});
    b.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    call(r, phone, "send", b).await.unwrap()
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_member_stops_the_turn_their_message_started_and_nobody_elses() {
    let (r, room, phone, _stay) = rig().await;
    // The owner's turn runs in a thread, Sam's in the main chat (one open conversation per lane).
    let root = r.hub.add_entry(&Lane::main(&room), EntryKind::User, 1, &json!({"text": "root"})).unwrap();
    let thread = Lane::in_thread(&room, &root.id);
    // Conversations are opened in the store (no agent is @-mentioned, so a started one would end at once, unmoved by stop).
    let theirs = r.hub.store.open_conversation(&thread, 10, "owner").unwrap().id;
    let mine = r.hub.store.open_conversation(&Lane::main(&room), 10, "sam").unwrap();

    call(&r, &phone, "stop", json!({"botId": room})).await.unwrap();
    assert_eq!(state(&r, &mine.id), ConvState::Stopped, "their own turn stops");
    assert_eq!(state(&r, &theirs), ConvState::Open, "the owner's turn goes on");
    // Twice, and with nothing running, is fine.
    call(&r, &phone, "stop", json!({"botId": room})).await.unwrap();
    assert_eq!(state(&r, &theirs), ConvState::Open);

    // A turn the owner started in the same lane is not theirs either.
    let owners = r.hub.store.open_conversation(&Lane::main(&room), 10, "owner").unwrap().id;
    assert_eq!(state(&r, &mine.id), ConvState::Stopped);
    call(&r, &phone, "stop", json!({"botId": room})).await.unwrap();
    assert_eq!(state(&r, &owners), ConvState::Open);

    // The owner's stop still ends the whole room.
    call(&r, &Caller::Local, "stop", json!({"botId": room})).await.unwrap();
    assert_eq!(state(&r, &owners), ConvState::Stopped);
    assert_eq!(state(&r, &theirs), ConvState::Stopped);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_member_unsends_only_their_own_message() {
    let (r, room, phone, stay) = rig().await;
    let mine = sam_says(&r, &phone, &room, stay, "oops", json!({})).await["entry"]["id"].as_str().unwrap().to_owned();
    // A message of a room goes out at once ("sent"): nothing of it waits, so it is refused like the owner's own.
    assert!(call(&r, &phone, "unsend", json!({"botId": room, "entryId": mine})).await.is_err());
    // One already taken back stays taken back, however often it is asked.
    let mut data = r.hub.store.entry(&mine).unwrap().data;
    data["status"] = "cancelled".into();
    r.hub.store.update_entry(&mine, &data).unwrap();
    for _ in 0..2 {
        let v = call(&r, &phone, "unsend", json!({"botId": room, "entryId": mine})).await.unwrap();
        assert_eq!(v["entry"]["data"]["status"], "cancelled");
    }
    // The owner's message, another person's, one with no sender and an agent's line are not theirs.
    let cancelled = |sender: Value| {
        let mut d = json!({"text": "x", "status": "cancelled"});
        if !sender.is_null() {
            d["sender"] = sender;
        }
        r.hub.add_entry(&Lane::main(&room), EntryKind::User, 1, &d).unwrap().id
    };
    for id in [cancelled(Value::Null), cancelled(json!({"person": "tom"}))] {
        let e = call(&r, &phone, "unsend", json!({"botId": room, "entryId": id})).await.unwrap_err();
        assert!(denied(&e), "{e}");
    }
    let agent = r.hub.add_entry(&Lane::main(&room), EntryKind::Agent, 1, &json!({"text": "hi"})).unwrap();
    assert!(denied(&call(&r, &phone, "unsend", json!({"botId": room, "entryId": agent.id})).await.unwrap_err()));
    let e = call(&r, &phone, "unsend", json!({"botId": room, "entryId": "nope"})).await.unwrap_err();
    assert!(denied(&e), "{e}");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_members_mark_read_moves_only_their_own_marker() {
    let (r, room, phone, stay) = rig().await;
    let before = r.hub.store.bot(&room).unwrap().unwrap().read_rev;
    let sent = sam_says(&r, &phone, &room, stay, "hello", json!({})).await;
    let seq = sent["entry"]["seq"].as_i64().unwrap();
    assert_eq!(r.hub.store.room_read_through(&room, "sam"), 0);
    call(&r, &phone, "markRead", json!({"botId": room, "all": true})).await.unwrap();
    assert_eq!(r.hub.store.room_read_through(&room, "sam"), seq);
    assert_eq!(r.hub.store.bot(&room).unwrap().unwrap().read_rev, before, "the owner's read state is untouched");
    // The owner's own mark read moves the owner's state and not Sam's.
    stamped_later(&r, &room);
    call(&r, &Caller::Local, "markRead", json!({"botId": room})).await.unwrap();
    assert_eq!(r.hub.store.room_read_through(&room, "sam"), seq);
}

/// A line after Sam's mark, so the owner's own mark has something to move past.
fn stamped_later(r: &Rig, room: &str) {
    r.hub.add_entry(&Lane::main(room), EntryKind::Agent, 1, &json!({"text": "later", "final": true})).unwrap();
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_member_replies_in_a_thread_pastes_and_asks_for_a_task_like_any_post() {
    let (r, room, phone, stay) = rig().await;
    let root =
        sam_says(&r, &phone, &room, stay, "start here", json!({})).await["entry"]["id"].as_str().unwrap().to_owned();
    let reply = sam_says(&r, &phone, &room, stay, "in the thread", json!({"threadId": root})).await;
    let id = reply["entry"]["id"].as_str().unwrap().to_owned();
    assert_eq!(r.hub.store.entry(&id).unwrap().thread_id.as_deref(), Some(root.as_str()));
    let conv = r.hub.store.newest_conversation(&Lane::in_thread(&room, &root)).unwrap();
    assert_eq!(conv.opened_by, "sam");
    let seen = call(&r, &phone, "thread", json!({"botId": room, "rootId": root})).await.unwrap();
    assert_eq!(seen["entries"].as_array().unwrap().len(), 1);

    let long = "look: a long block";
    let pasted = sam_says(&r, &phone, &room, stay, long, json!({"pasted": ["a long block", "nope"]})).await;
    let stored = r.hub.store.entry(pasted["entry"]["id"].as_str().unwrap()).unwrap();
    assert_eq!(stored.data["pasted"], json!(["a long block"]));
    let task = sam_says(&r, &phone, &room, stay, "a task", json!({"newTask": true})).await;
    let stored = r.hub.store.entry(task["entry"]["id"].as_str().unwrap()).unwrap();
    assert!(stored.thread_id.is_none(), "a room has no tasks: it is a plain post");

    // A root they are not shown, one that is a reply itself and one that is not a message of this room are refused.
    let hidden = r.hub.add_entry(&Lane::main(&room), EntryKind::User, 1, &json!({"text": "unstamped"})).unwrap();
    for root in [hidden.id.as_str(), id.as_str(), "nope"] {
        let b = json!({"botId": room, "text": "x", "stay": stay, "threadId": root});
        assert!(denied(&call(&r, &phone, "send", b).await.unwrap_err()), "{root}");
    }
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_new_session_in_a_room_stays_the_owners_and_an_unseated_person_gets_none_of_it() {
    let (r, room, phone, stay) = rig().await;
    let e = call(&r, &phone, "newSession", json!({"botId": room})).await.unwrap_err();
    assert!(denied(&e), "{e}");
    let mine = sam_says(&r, &phone, &room, stay, "hi", json!({})).await["entry"]["id"].as_str().unwrap().to_owned();
    call(&r, &Caller::Local, "removeRoomPerson", json!({"room": room, "person": "sam"})).await.unwrap();
    for (m, b) in [
        ("stop", json!({"botId": room})),
        ("unsend", json!({"botId": room, "entryId": mine})),
        ("markRead", json!({"botId": room})),
        ("newSession", json!({"botId": room})),
        ("send", json!({"botId": room, "text": "x", "stay": stay, "threadId": mine})),
    ] {
        let e = call(&r, &phone, m, b).await.unwrap_err();
        assert!(denied(&e), "{m} after removal: {e}");
    }
    // The owner's calls are unchanged.
    call(&r, &Caller::Local, "stop", json!({"botId": room})).await.unwrap();
    call(&r, &Caller::Local, "markRead", json!({"botId": room})).await.unwrap();
}
