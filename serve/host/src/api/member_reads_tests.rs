//! What an invited person reads of the owner's Kith (`memberFeed`, `agentCard`, `myUsage`), through the real `dispatch`
//! against a real kith-auth in a temp folder: only their own rooms' posts, the asks that name them, the agents they hold
//! or meet in a room, their own use. A foreign room, a foreign agent, another person's usage, an agent taken from them
//! and a revoke each leave nothing.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::{Caller, NotAllowed};
use super::dispatch;
use super::rig::Rig;
use crate::chat::room_people::FLAG;
use crate::feed::{By, Fold, PostSource, PostWrite, put_post};
use crate::remote::members::{self, Listed};
use crate::store::{Entry, EntryKind, Lane, NewCard, Opened, now_ms};
use serde_json::{Value, json};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt as _;

async fn call(r: &Rig, who: &Caller, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, who, method, b).await
}

/// Sam, let in with `agents` (agent -> role).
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

fn room_of(r: &Rig, agents: &[&str]) -> String {
    let members: Vec<String> = agents.iter().map(|a| r.owner_bot(a)).collect();
    let cfg = serde_json::from_value(json!({"id": "", "kind": "group", "name": "Crew", "members": members})).unwrap();
    r.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned()
}

/// Sam holds `house` as a member, `money` is the owner's alone; a room of `house` he is not yet in.
async fn rig() -> (Rig, String, Caller) {
    let r = Rig::new().await;
    r.hub.store.kv_set(FLAG, "on").unwrap();
    sam_with(&r, json!({"house": "member"})).await;
    let room = room_of(&r, &["house"]);
    let phone = r.device("sam-phone", Some("sam"));
    (r, room, phone)
}

async fn add(r: &Rig, room: &str) -> i64 {
    let v = call(r, &Caller::Local, "addRoomPerson", json!({"room": room, "person": "sam"})).await.unwrap();
    v["gen"].as_i64().unwrap()
}

/// A line of `room` stamped with `gen`.
fn line(r: &Rig, room: &str, origin: i64) -> Entry {
    let data = json!({"text": "x", "final": true});
    r.hub.store.insert_entry_from_gen(&Lane::main(room), EntryKind::Agent, 1, &data, 1, origin).unwrap()
}

/// A post of `agent` about `chat` (and the line `entry` of it), the owner's way (`put_post`).
fn post(r: &Rig, name: &str, chat: &str, entry: Option<&Entry>) -> String {
    let w = PostWrite {
        fold: Fold::Tool { fold: Some(name.into()) },
        agent: "house".into(),
        kind: "file".into(),
        title: name.into(),
        line: "a line".into(),
        attachment: Some(json!({"type": "file", "file": {"path": "/secret/report.md"}})),
        source: PostSource { chat: chat.into(), thread: None, entry: entry.map(|e| e.id.clone()) },
        by: By::Agent,
        fact_at: 1,
        fact_id: name.into(),
    };
    put_post(&r.hub, &w).unwrap().unwrap().id
}

fn ids(v: &Value, key: &str) -> Vec<String> {
    v[key].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap().to_owned()).collect()
}

fn denied(e: &anyhow::Error) -> bool {
    e.is::<NotAllowed>()
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_feed_has_only_what_her_rooms_posted_from_her_stay_on() {
    let (r, room, phone) = rig().await;
    let before = line(&r, &room, 0);
    let joined = add(&r, &room).await;
    let seen = line(&r, &room, joined);
    // The owner's other rooms and chats, and a room of an agent Sam doesn't hold.
    let other = room_of(&r, &["money"]);
    let theirs = line(&r, &other, 1);
    let owner_chat = r.owner_bot("house");
    let mine = post(&r, "in-her-room", &room, Some(&seen));
    post(&r, "before-her-stay", &room, Some(&before));
    post(&r, "no-line", &room, None);
    post(&r, "foreign-room", &other, Some(&theirs));
    post(&r, "owners-chat", &owner_chat, None);
    // A tool line she is never shown, and a merges card (one row for every chat's PRs of the day).
    let thought = r
        .hub
        .store
        .insert_entry_from_gen(&Lane::main(&room), EntryKind::Thought, 1, &json!({"text": "t"}), 1, joined)
        .unwrap();
    post(&r, "from-a-tool-line", &room, Some(&thought));
    let merged = PostWrite {
        fold: Fold::Merges { pr: "a/b#1".into(), title: "A change".into() },
        agent: "house".into(),
        kind: "merges".into(),
        title: String::new(),
        line: String::new(),
        attachment: None,
        source: PostSource { chat: room.clone(), thread: None, entry: Some(seen.id.clone()) },
        by: By::Host,
        fact_at: now_ms(),
        fact_id: "a/b#1".into(),
    };
    put_post(&r.hub, &merged).unwrap().unwrap();

    let v = call(&r, &phone, "memberFeed", json!({})).await.unwrap();
    assert_eq!(ids(&v, "posts"), std::slice::from_ref(&mine));
    let p = &v["posts"][0];
    assert_eq!((p["title"].as_str(), p["source"]["chat"].as_str()), (Some("in-her-room"), Some(room.as_str())));
    for key in ["attachment", "liked", "hidden", "items", "by", "streak"] {
        assert!(p.get(key).is_none(), "{key} stays with the owner: {p}");
    }
    assert!(!v.to_string().contains("/secret"), "{v}");
    // The owner's own feed is the same posts, whole.
    let owner = call(&r, &Caller::Local, "feed", json!({})).await.unwrap();
    assert_eq!(owner["posts"].as_array().unwrap().len(), 7);

    // Leaving the room takes its posts with it.
    call(&r, &phone, "leaveRoom", json!({"room": room})).await.unwrap();
    let after = call(&r, &phone, "memberFeed", json!({})).await.unwrap();
    assert_eq!(after["posts"], json!([]));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_feed_pages_by_the_owners_cursor_and_ends_without_one() {
    let (r, room, phone) = rig().await;
    let joined = add(&r, &room).await;
    let mut all = vec![];
    for n in 0..3 {
        let e = line(&r, &room, joined);
        all.push(post(&r, &format!("p{n}"), &room, Some(&e)));
        tokio::time::sleep(std::time::Duration::from_millis(3)).await;
    }
    let first = call(&r, &phone, "memberFeed", json!({"limit": 2})).await.unwrap();
    assert_eq!(ids(&first, "posts"), [all[2].clone(), all[1].clone()]);
    let next = first["next"].as_i64().expect("another page follows");
    let second = call(&r, &phone, "memberFeed", json!({"limit": 2, "before": next})).await.unwrap();
    assert_eq!(ids(&second, "posts"), [all[0].clone()]);
    assert!(second.get("next").is_none(), "{second}");
}

/// The open ask of Sam's own chat with `house`, naming `by` to answer.
fn ask(r: &Rig, chat: &str, by: Option<&str>) -> String {
    let entry = r
        .hub
        .add_entry(
            &Lane::main(chat),
            EntryKind::Permission,
            1,
            &json!({"status": "pending", "options": [{"optionId": "allow", "kind": "allow_once"}]}),
        )
        .unwrap();
    let new = NewCard {
        session: format!("acp:{chat}:{}", entry.id),
        source: "acp",
        bot_id: Some(chat.to_owned()),
        run_id: None,
        person: String::new(),
        agent: "house".into(),
        answerable_by: by.map(str::to_owned),
        in_grants: false,
        tool: "Read".into(),
        input: "{}".into(),
        resource: format!("Read:{}", entry.id),
        shown: "x".into(),
        deadline: now_ms() + 60_000,
        reply_to: None,
        asked_by: None,
    };
    let Opened::New(card) = r.hub.store.card_open(&new, now_ms()).unwrap() else { panic!("a new card") };
    r.hub.store.card_live(&card.id, Some(&entry.id), None).unwrap();
    entry.id
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn asks_that_name_her_come_first_and_nobody_elses_are_there() {
    let (r, _room, phone) = rig().await;
    let chat = call(&r, &phone, "startChat", json!({"agent": "house"})).await.unwrap()["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let hers = ask(&r, &chat, Some("sam"));
    ask(&r, &chat, Some("ann"));
    ask(&r, &chat, None);
    let v = call(&r, &phone, "memberFeed", json!({})).await.unwrap();
    assert_eq!(ids(&v, "asks"), std::slice::from_ref(&hers));
    assert_eq!(v["asks"][0]["data"]["canAnswer"], true);
    // The owner's list is unchanged: only the ask that waits on the owner, never one that names a person.
    let owner = call(&r, &Caller::Local, "feedAsks", json!({})).await.unwrap();
    assert_eq!(ids(&owner, "asks").len(), 1);
    assert!(!ids(&owner, "asks").contains(&hers));

    // The agent taken from her: the ask is not hers any more.
    sam_with_money(&r).await;
    let after = call(&r, &phone, "memberFeed", json!({})).await.unwrap();
    assert_eq!(after["asks"], json!([]));
}

/// Sam's grants replaced by `money` alone (`house` taken from him).
async fn sam_with_money(r: &Rig) {
    call(r, &Caller::Local, "setPersonAccess", json!({"personId": "sam", "agents": {"money": "member"}}))
        .await
        .unwrap();
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_agent_card_is_for_an_agent_she_holds_or_meets_in_a_room_and_for_none_else() {
    let (r, room, phone) = rig().await;
    r.owner_bot("money");
    let card = call(&r, &phone, "agentCard", json!({"agent": "house"})).await.unwrap();
    assert_eq!((card["shared"].as_str(), card["name"].as_str()), (Some("work"), Some("house")));
    assert_eq!(card["where"], json!([]));
    let mut keys: Vec<_> = card.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert!(
        keys.iter().all(|k| ["agent", "name", "avatar", "ownerName", "shared", "where"].contains(&k.as_str())),
        "only what a person is told: {keys:?}"
    );
    // In a room she is in, it says where; the room's bot id opens the same card.
    add(&r, &room).await;
    let card = call(&r, &phone, "agentCard", json!({"agent": "house"})).await.unwrap();
    assert_eq!(card["where"], json!([{"kind": "room", "id": room, "name": "Crew"}]));
    let bot = r.hub.store.bot(&room).unwrap().unwrap().config.members[0].clone();
    assert_eq!(call(&r, &phone, "agentCard", json!({"agent": bot})).await.unwrap(), card);

    // The owner's agent she holds nothing of, one in a room she is not in, and one that is not there: one answer.
    let other = room_of(&r, &["money"]);
    let money_bot = r.hub.store.bot(&other).unwrap().unwrap().config.members[0].clone();
    let nowhere = call(&r, &phone, "agentCard", json!({"agent": "nothing-here"})).await.unwrap_err();
    assert!(denied(&nowhere));
    for id in ["money", money_bot.as_str(), other.as_str(), room.as_str()] {
        let e = call(&r, &phone, "agentCard", json!({"agent": id})).await.unwrap_err();
        assert!(denied(&e), "{id}: {e:#}");
        assert_eq!(e.to_string(), nowhere.to_string(), "{id} is told apart from an agent that isn't there");
    }

    // Taken from her, its card is gone.
    sam_with_money(&r).await;
    assert!(denied(&call(&r, &phone, "agentCard", json!({"agent": "house"})).await.unwrap_err()));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_guest_preset_reads_as_ask() {
    let r = Rig::new().await;
    sam_with(&r, json!({"house": "guest"})).await;
    r.owner_bot("house");
    let phone = r.device("sam-phone", Some("sam"));
    let card = call(&r, &phone, "agentCard", json!({"agent": "house"})).await.unwrap();
    assert_eq!(card["shared"], "ask");
}

/// A kernel that answers `cost members house` as the ledger would: Sam's row and other people's.
#[cfg(unix)]
fn ledger() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("kith-ledger-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("kith");
    let body = r#"{"agent":"house","month":"2026-12","people":{"sam":3.5,"ann":99.25,"owner":400.0},"budgets":{"sam":20.0,"ann":5.0}}"#;
    std::fs::write(&file, format!("#!/bin/sh\necho '{body}'\n")).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    file
}

#[cfg(unix)] // its stand-in kernel is a shell script
#[tokio::test]
async fn her_use_is_her_own_row_against_her_own_limit() {
    let (r, _room, phone) = rig().await;
    *crate::agent::hq::TEST_KERNEL_BIN.lock().unwrap() = Some(ledger());
    let v = call(&r, &phone, "myUsage", json!({})).await;
    *crate::agent::hq::TEST_KERNEL_BIN.lock().unwrap() = None;
    let v = v.unwrap();
    assert_eq!(
        v,
        json!({"month": "2026-12", "agents": [{"agent": "house", "name": "house", "spentCents": 350, "limitCents": 2000}]})
    );
    let text = v.to_string();
    for other in ["ann", "owner", "9925", "40000"] {
        assert!(!text.contains(other), "{other} is not hers: {text}");
    }
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn with_no_ledger_her_agents_are_listed_without_numbers() {
    let (r, _room, phone) = rig().await;
    let v = call(&r, &phone, "myUsage", json!({})).await.unwrap();
    assert_eq!(v, json!({"agents": [{"agent": "house", "name": "house"}]}));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn nobody_but_a_proven_person_reads_and_a_revoke_cuts_all_three() {
    let (r, room, phone) = rig().await;
    add(&r, &room).await;
    let methods = [("memberFeed", json!({})), ("agentCard", json!({"agent": "house"})), ("myUsage", json!({}))];
    for (m, b) in &methods {
        call(&r, &phone, m, b.clone()).await.unwrap_or_else(|e| panic!("{m}: {e:#}"));
    }
    let unproven = r.unproven_device("sam-new", Some("sam"));
    for (m, b) in &methods {
        assert!(call(&r, &unproven, m, b.clone()).await.is_err(), "{m} before the invite is shown");
    }
    call(&r, &Caller::Local, "revokePerson", json!({"personId": "sam"})).await.unwrap();
    for (m, b) in &methods {
        assert!(call(&r, &phone, m, b.clone()).await.is_err(), "{m} after a revoke");
    }
    call(&r, &Caller::Local, "unrevokePerson", json!({"personId": "sam"})).await.unwrap();
    for (m, b) in &methods {
        call(&r, &phone, m, b.clone()).await.unwrap_or_else(|e| panic!("{m} after the undo: {e:#}"));
    }
}
