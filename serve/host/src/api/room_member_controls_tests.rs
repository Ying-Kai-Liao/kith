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
    let top = r.hub.add_entry(&Lane::main(&room), EntryKind::User, 1, &json!({"text": "top"})).unwrap();
    let thread = Lane::in_thread(&room, &top.id);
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
    // One already taken back stays taken back, however often it is asked and however old (it never was sent).
    let d = json!({"text": "never went", "status": "cancelled", "sender": {"person": "sam"}});
    let old = stamped(&r, &room, EntryKind::User, &d, stay);
    r.hub.store.exec_for_test(&format!("UPDATE entries SET created_at = 1 WHERE id = '{old}'"));
    for _ in 0..2 {
        let v = call(&r, &phone, "unsend", json!({"botId": room, "entryId": old})).await.unwrap();
        assert_eq!(v["entry"]["data"]["status"], "cancelled");
    }
    // The owner's message, another person's, one with no sender and an agent's line are not theirs.
    let sent = |sender: Value| {
        let mut d = json!({"text": "x", "status": "sent"});
        if !sender.is_null() {
            d["sender"] = sender;
        }
        r.hub.add_entry(&Lane::main(&room), EntryKind::User, 1, &d).unwrap().id
    };
    for id in [sent(Value::Null), sent(json!({"person": "tom"}))] {
        let e = call(&r, &phone, "unsend", json!({"botId": room, "entryId": id})).await.unwrap_err();
        assert!(denied(&e), "{e}");
    }
    let agent = r.hub.add_entry(&Lane::main(&room), EntryKind::Agent, 1, &json!({"text": "hi"})).unwrap();
    assert!(denied(&call(&r, &phone, "unsend", json!({"botId": room, "entryId": agent.id})).await.unwrap_err()));
    let e = call(&r, &phone, "unsend", json!({"botId": room, "entryId": "nope"})).await.unwrap_err();
    assert!(denied(&e), "{e}");
    assert_eq!(r.hub.store.entry(&mine).unwrap().data["status"], "sent", "none of that touched their own message");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_sent_room_message_is_unsent_for_everyone_within_ten_minutes_and_never_after() {
    let (r, room, sam, stay) = rig().await;
    let tom = tom_joins(&r, &room).await;
    let said =
        sam_says(&r, &sam, &room, stay, "secret plan", json!({"pasted": ["secret plan"], "clientNonce": "n1"})).await;
    let id = said["entry"]["id"].as_str().unwrap().to_owned();
    let reply = json!({"text": "ok", "status": "sent", "sender": {"person": "tom"}});
    let under = r.hub.add_entry(&Lane::in_thread(&room, &id), EntryKind::User, 1, &reply).unwrap().id;
    let v = call(&r, &sam, "unsend", json!({"botId": room, "entryId": id})).await.unwrap();
    assert_eq!(v["entry"]["data"]["status"], "unsent");
    assert_eq!(v["entry"]["data"]["text"], "");
    let key = r.hub.store.person_key(&["sam".to_owned()]);
    assert_eq!(v["entry"]["data"]["sender"]["person"], key.as_str(), "the sender stays on the tombstone");
    // The stored row lost its content; the thread reply stays.
    let stored = r.hub.store.entry(&id).unwrap();
    assert!(stored.data.get("pasted").is_none() && stored.data["text"] == "");
    assert!(r.hub.store.entry(&under).is_some());
    // Everyone is served the tombstone: the owner's history and each member's.
    for who in [&Caller::Local, &tom, &sam] {
        let h = call(&r, who, "history", json!({"botId": room})).await.unwrap();
        let row = h["entries"].as_array().unwrap().iter().find(|e| e["id"] == id).unwrap();
        assert_eq!(row["data"]["status"], "unsent");
        assert!(!row.to_string().contains("secret plan"));
    }
    // A repeat is the same tombstone.
    let again = call(&r, &sam, "unsend", json!({"botId": room, "entryId": id})).await.unwrap();
    assert_eq!(again["entry"]["data"]["status"], "unsent");
    // An agent that reads the room next is told no more than that something was unsent.
    let cfg = r.hub.store.bot(&room).unwrap().unwrap().config;
    let entry = r.hub.store.entry(&id).unwrap();
    let line = crate::chat::group::line(&r.hub, &cfg, &entry, &cfg, &std::collections::HashSet::default(), None);
    assert!(!line.contains("secret plan") && line.contains("unsent"), "{line}");

    // Past the window it is refused, and the message stays as it was.
    let late = sam_says(&r, &sam, &room, stay, "too late", json!({})).await["entry"]["id"].as_str().unwrap().to_owned();
    let past = crate::store::now_ms() - (crate::api::bots::ROOM_UNSEND_WINDOW_SECS + 1) * 1000;
    r.hub.store.exec_for_test(&format!("UPDATE entries SET created_at = {past} WHERE id = '{late}'"));
    let e = call(&r, &sam, "unsend", json!({"botId": room, "entryId": late})).await.unwrap_err();
    assert!(e.to_string().contains("too late"), "{e}");
    assert_eq!(r.hub.store.entry(&late).unwrap().data["text"], "too late");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_owner_unsends_their_own_room_message_for_ten_minutes_but_not_anyone_elses() {
    let (r, room, _sam, stay) = rig().await;
    let own = |text: &str| {
        let d = json!({"text": text, "status": "sent"});
        r.hub.add_entry(&Lane::main(&room), EntryKind::User, 1, &d).unwrap().id
    };
    let fresh = own("fresh");
    let v = call(&r, &Caller::Local, "unsend", json!({"botId": room, "entryId": fresh})).await.unwrap();
    assert_eq!(v["entry"]["data"]["status"], "unsent");
    assert_eq!(v["entry"]["data"]["text"], "");
    let old = own("old");
    r.hub.store.exec_for_test(&format!("UPDATE entries SET created_at = 1 WHERE id = '{old}'"));
    let e = call(&r, &Caller::Local, "unsend", json!({"botId": room, "entryId": old})).await.unwrap_err();
    assert!(e.to_string().contains("too late"), "{e}");
    let d = json!({"text": "hi", "status": "sent", "sender": {"person": "sam"}});
    let sams = stamped(&r, &room, EntryKind::User, &d, stay);
    assert!(call(&r, &Caller::Local, "unsend", json!({"botId": room, "entryId": sams})).await.is_err());
    assert_eq!(r.hub.store.entry(&sams).unwrap().data["text"], "hi");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_one_to_one_owner_unsend_stays_queued_only_at_any_age() {
    let r = Rig::new().await;
    let lane = Lane::main("house");
    let sent = r.hub.add_entry(&lane, EntryKind::User, 1, &json!({"text": "hi", "status": "sent"})).unwrap();
    let e = call(&r, &Caller::Local, "unsend", json!({"botId": "house", "entryId": sent.id})).await.unwrap_err();
    assert!(e.to_string().contains("already went"), "{e}");
    let gone = r.hub.add_entry(&lane, EntryKind::User, 1, &json!({"text": "hi", "status": "cancelled"})).unwrap();
    r.hub.store.exec_for_test(&format!("UPDATE entries SET created_at = 1 WHERE id = '{}'", gone.id));
    let v = call(&r, &Caller::Local, "unsend", json!({"botId": "house", "entryId": gone.id})).await.unwrap();
    assert_eq!(v["entry"]["data"]["status"], "cancelled");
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
    let top =
        sam_says(&r, &phone, &room, stay, "start here", json!({})).await["entry"]["id"].as_str().unwrap().to_owned();
    let reply = sam_says(&r, &phone, &room, stay, "in the thread", json!({"threadId": top})).await;
    let id = reply["entry"]["id"].as_str().unwrap().to_owned();
    assert_eq!(r.hub.store.entry(&id).unwrap().thread_id.as_deref(), Some(top.as_str()));
    let conv = r.hub.store.newest_conversation(&Lane::in_thread(&room, &top)).unwrap();
    assert_eq!(conv.opened_by, "sam");
    let seen = call(&r, &phone, "thread", json!({"botId": room, "rootId": top})).await.unwrap();
    assert_eq!(seen["entries"].as_array().unwrap().len(), 1);

    let long = "look: a long block";
    let pasted = sam_says(&r, &phone, &room, stay, long, json!({"pasted": ["a long block", "nope"]})).await;
    let stored = r.hub.store.entry(pasted["entry"]["id"].as_str().unwrap()).unwrap();
    assert_eq!(stored.data["pasted"], json!(["a long block"]));
    let task = sam_says(&r, &phone, &room, stay, "a task", json!({"newTask": true})).await;
    let stored = r.hub.store.entry(task["entry"]["id"].as_str().unwrap()).unwrap();
    assert!(stored.thread_id.is_none(), "a room has no tasks: it is a plain post");

    // A thread root they are not shown, one that is a reply itself and one that is not a message of this room are refused.
    let hidden = r.hub.add_entry(&Lane::main(&room), EntryKind::User, 1, &json!({"text": "unstamped"})).unwrap();
    for top in [hidden.id.as_str(), id.as_str(), "nope"] {
        let b = json!({"botId": room, "text": "x", "stay": stay, "threadId": top});
        assert!(denied(&call(&r, &phone, "send", b).await.unwrap_err()), "{top}");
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

/// Tom, a second person let into the room with the same agent (a real seat, not a name written on a row).
async fn tom_joins(r: &Rig, room: &str) -> Caller {
    let sam_invite = r.hub.store.invites().unwrap().remove(0).invite_id;
    let made =
        call(r, &Caller::Local, "createInvite", json!({"name": "Tom", "agents": {"house": "member"}})).await.unwrap();
    // The list is the whole membership: leaving Sam out would revoke him.
    let listed = [
        Listed {
            membership_id: "mem_sam".into(),
            user_id: "user_sam".into(),
            invite_id: sam_invite,
            ..Default::default()
        },
        Listed {
            membership_id: "mem_tom".into(),
            user_id: "user_tom".into(),
            invite_id: made["inviteId"].as_str().unwrap().to_owned(),
            ..Default::default()
        },
    ];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
    let phone = r.device("tom-phone", Some("tom"));
    call(r, &Caller::Local, "addRoomPerson", json!({"room": room, "person": "tom"})).await.unwrap();
    phone
}

/// The join and leave lines of `who`'s copy of the history, one page of at most `limit` before `before`.
async fn moves(r: &Rig, who: &Caller, room: &str, before: i64, limit: i64) -> Vec<Value> {
    let v = call(r, who, "history", json!({"botId": room, "beforeSeq": before, "limit": limit})).await.unwrap();
    let lines = v["entries"].as_array().unwrap().iter();
    lines.filter(|e| e["data"]["notice"].as_str().is_some_and(|n| n.starts_with("person"))).cloned().collect()
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_member_is_shown_who_joins_and_leaves_after_them_and_nothing_stored() {
    let (r, room, sam, _stay) = rig().await;
    let mut events = r.hub.events.subscribe();
    let tom = tom_joins(&r, &room).await;
    call(&r, &Caller::Local, "removeRoomPerson", json!({"room": room, "person": "tom"})).await.unwrap();
    call(&r, &Caller::Local, "addRoomPerson", json!({"room": room, "person": "tom"})).await.unwrap();

    let shown = moves(&r, &sam, &room, i64::MAX, 100).await;
    let key = r.hub.store.person_key(&["tom".to_owned()]);
    // Tom's account has no name, and "Tom" is what the owner typed. Sam's own join is not among them.
    let said: Vec<&str> = shown.iter().map(|e| e["data"]["text"].as_str().unwrap()).collect();
    assert_eq!(
        said,
        ["A guest joined · sees this room from now on", "A guest left", "A guest joined · sees this room from now on"]
    );
    for e in &shown {
        let data = e["data"].as_object().unwrap();
        let mut keys: Vec<&str> = data.keys().map(String::as_str).collect();
        keys.sort_unstable();
        // `thread: null` is what every entry a member is answered with carries (`roles::hide_foreign_summary`), as the
        // contract fixtures record.
        assert_eq!(keys, ["notice", "person", "text", "thread"], "{e}");
        assert!(data["thread"].is_null(), "{e}");
        assert_eq!(e["data"]["person"]["id"], key.as_str(), "their key, never their id");
        assert!(!e.to_string().contains("tom") && !e.to_string().contains("Tom"), "{e}");
    }
    // A page at a time gives the same lines.
    let last = moves(&r, &sam, &room, i64::MAX, 1).await;
    assert_eq!(last, shown[2..]);
    assert_eq!(moves(&r, &sam, &room, last[0]["seq"].as_i64().unwrap(), 2).await, shown[..2]);
    // Live events agree with them.
    let mut live = vec![];
    while let Ok(v) = events.try_recv() {
        if let Some(v) = crate::api::roles::event_for(&r.hub.store, Some("sam"), v)
            && v["entry"]["data"]["notice"].as_str().is_some_and(|n| n.starts_with("person"))
        {
            live.push(v["entry"]["data"].clone());
        }
    }
    // A live room line never passes `hide_foreign_summary`, so it has no such null.
    let paged = shown.iter().map(|e| {
        let mut data = e["data"].clone();
        data.as_object_mut().unwrap().remove("thread");
        data
    });
    assert_eq!(live, paged.collect::<Vec<_>>());
    // Tom sees nothing from before his own latest join, and none of it counts as unread.
    assert_eq!(moves(&r, &tom, &room, i64::MAX, 100).await, [] as [Value; 0]);
    let rooms = call(&r, &sam, "myRooms", json!({})).await.unwrap();
    assert_eq!(rooms["rooms"][0]["unread"], 0);
}

fn stamped(r: &Rig, room: &str, kind: EntryKind, data: &Value, from_gen: i64) -> String {
    r.hub.store.insert_entry_from_gen(&Lane::main(room), kind, 1, data, 1, from_gen).unwrap().id
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn another_seated_member_can_not_stop_unsend_or_mark_read_for_them() {
    let (r, room, sam, stay) = rig().await;
    let tom = tom_joins(&r, &room).await;
    // Sam's turn is open in the main chat, and he has a message that can be taken back.
    let sams_turn = r.hub.store.open_conversation(&Lane::main(&room), 10, "sam").unwrap().id;
    let note = json!({"text": "mine", "status": "cancelled", "sender": {"person": "sam", "name": "Sam"}});
    let mine = stamped(&r, &room, EntryKind::User, &note, stay);

    call(&r, &tom, "stop", json!({"botId": room})).await.unwrap();
    assert_eq!(state(&r, &sams_turn), ConvState::Open, "Tom's stop is not Sam's");
    let e = call(&r, &tom, "unsend", json!({"botId": room, "entryId": mine})).await.unwrap_err();
    assert!(denied(&e), "{e}");
    call(&r, &sam, "unsend", json!({"botId": room, "entryId": mine})).await.unwrap();

    let first = stamped(&r, &room, EntryKind::Agent, &json!({"text": "one", "final": true}), stay);
    call(&r, &sam, "markRead", json!({"botId": room})).await.unwrap();
    let sams = r.hub.store.room_read_through(&room, "sam");
    assert_eq!(sams, r.hub.store.entry(&first).unwrap().seq);
    // A line Tom is shown: his seat opened after Sam's stay, and a person sees nothing from before it.
    let toms_seat = r.hub.store.room_open_seat(&room, "tom").unwrap();
    let second = stamped(&r, &room, EntryKind::Agent, &json!({"text": "two", "final": true}), toms_seat);
    call(&r, &tom, "markRead", json!({"botId": room})).await.unwrap();
    assert_eq!(r.hub.store.room_read_through(&room, "sam"), sams, "Tom's mark is his own");
    assert_eq!(r.hub.store.room_read_through(&room, "tom"), r.hub.store.entry(&second).unwrap().seq);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn my_rooms_counts_what_a_member_has_not_read_and_a_leave_drops_the_marker() {
    let (r, room, phone, stay) = rig().await;
    let unread = |v: &Value| v["rooms"][0]["unread"].as_i64().unwrap();
    stamped(&r, &room, EntryKind::Agent, &json!({"text": "a", "final": true}), stay);
    // From before their stay: never theirs to count.
    stamped(&r, &room, EntryKind::Agent, &json!({"text": "old", "final": true}), stay - 1);
    assert_eq!(unread(&call(&r, &phone, "myRooms", json!({})).await.unwrap()), 1);
    call(&r, &phone, "markRead", json!({"botId": room})).await.unwrap();
    assert_eq!(unread(&call(&r, &phone, "myRooms", json!({})).await.unwrap()), 0);
    call(&r, &phone, "leaveRoom", json!({"room": room})).await.unwrap();
    assert_eq!(r.hub.store.room_read_through(&room, "sam"), 0, "a leave drops the marker");
}

/// An owner's conversation can carry a person as the author of its turns (`room_author::author_of`: the latest person
/// line shown, or whom the agent's session was marked with). A member's stop must still leave it alone.
#[test]
fn a_member_stop_covers_their_conversations_and_held_turns_not_an_owners_turn_authored_by_them() {
    use crate::chat::group::{GroupTurn, OwnTurns};
    let turn = |conversation: Option<&str>, author: &str| {
        let (reply, _answer) = tokio::sync::oneshot::channel();
        GroupTurn {
            lane: Lane::main("room"),
            prompt: String::new(),
            epoch: 1,
            conversation: conversation.map(str::to_owned),
            basis: None,
            author: author.to_owned(),
            reply,
            routine: None,
        }
    };
    let own = OwnTurns { conversations: vec!["sams".into()], held_by: vec!["sam".into()], routines: vec![] };
    assert!(own.covers(&turn(Some("sams"), "sam")), "a turn of their own conversation");
    assert!(!own.covers(&turn(Some("owners"), "sam")), "the owner's conversation, authored by Sam");
    assert!(!own.covers(&turn(Some("toms"), "tom")));
    assert!(own.covers(&turn(None, "sam")), "a turn held for them");
    assert!(!own.covers(&turn(None, "tom")), "a turn held for someone else");
    assert!(!own.covers(&turn(None, "owner")));
}
