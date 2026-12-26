//! The room catch-up (`catchUp`, `chat/catch_up.rs`) through the real `dispatch`: a member's summary is built from what
//! their stay lets them read and nothing else, the call is the room's own (a person outside the stay, a guest or a bot
//! gets nothing), it is held to their limits before it runs, and a removal during the run drops its text. The model is
//! a stand-in that records what it was given; the ledger is a stand-in kernel that answers `cost person` and `cost members`.

#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(unix)] // the stand-in kernel is a shell script

use super::devices::{Caller, NotAllowed};
use super::dispatch;
use super::rig::Rig;
use crate::agent::backups::{NoAccount, OutText};
use crate::chat::catch_up::{OVER_LIMIT, test_model};
use crate::chat::room_people::FLAG;
use crate::remote::members::{self, Listed};
use crate::store::{Entry, EntryKind, Lane};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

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

/// What the ledger answers, and what the host recorded into it.
struct Ledger(PathBuf);

impl Ledger {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("kith-catchup-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("kith");
        let script = "#!/bin/sh\nd=\"$(dirname \"$0\")\"\ncase \"$1 $2\" in\n  \"cost person\") cat \"$d/person.json\" ;;\n  \
             \"cost members\") cat \"$d/members.json\" ;;\n  \"cost record\") cat >/dev/null; \
             echo \"via=$KITH_VIA person=$KITH_PERSON agent=$KITH_AGENT\" >> \"$d/record.log\" ;;\n  *) exit 1 ;;\nesac\n";
        std::fs::write(&file, script).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        *crate::agent::hq::TEST_KERNEL_BIN.lock().unwrap() = Some(file);
        let ledger = Self(dir);
        ledger.spent(0.0, Some(20.0), 0.0);
        ledger
    }

    /// `kith cost person`: what they spent over all their agents against `cap`; `kith cost members`: sam's on the agent.
    fn spent(&self, person: f64, cap: Option<f64>, on_agent: f64) {
        let state = json!({"month": "2026-12", "cap": cap, "off": false, "spent": person});
        std::fs::write(self.0.join("person.json"), state.to_string()).unwrap();
        let members = json!({"agent": "house", "month": "2026-12", "people": {"sam": on_agent}, "budgets": {}});
        std::fs::write(self.0.join("members.json"), members.to_string()).unwrap();
    }

    fn person_says(&self, text: &str) {
        std::fs::write(self.0.join("person.json"), text).unwrap();
    }

    fn unreadable(&self) {
        std::fs::remove_file(self.0.join("person.json")).unwrap();
    }

    fn recorded(&self) -> String {
        std::fs::read_to_string(self.0.join("record.log")).unwrap_or_default()
    }
}

impl Drop for Ledger {
    fn drop(&mut self) {
        *crate::agent::hq::TEST_KERNEL_BIN.lock().unwrap() = None;
        test_model::set(None);
    }
}

/// What the stand-in model was given: (agent, the material it read).
type Seen = Arc<Mutex<Vec<(String, String)>>>;

/// A model that answers `answer` and keeps what it was asked.
fn model(answer: &'static str) -> Seen {
    let seen: Seen = Arc::default();
    let kept = seen.clone();
    test_model::set(Some(Arc::new(move |agent, user| {
        kept.lock().unwrap().push((agent, user));
        Box::pin(async move { Ok(answer.to_owned()) })
    })));
    seen
}

/// The messages the model read, as `{from, text}`, in order.
fn read(seen: &Seen) -> Vec<Value> {
    let all = seen.lock().unwrap();
    let (_, user) = all.last().expect("the model was asked");
    let body = user.strip_prefix("<chat>\n").and_then(|b| b.strip_suffix("\n</chat>")).expect("a <chat> block");
    body.lines().map(|l| serde_json::from_str(l).expect("one JSON line per message")).collect()
}

fn texts(lines: &[Value]) -> Vec<String> {
    lines.iter().map(|l| l["text"].as_str().unwrap().to_owned()).collect()
}

/// A rig with the setting on, Sam granted `house`, a room of `house`, and Sam's phone.
async fn rig() -> (Rig, String, Caller, Ledger) {
    let r = Rig::new().await;
    let ledger = Ledger::new();
    r.hub.store.kv_set(FLAG, "on").unwrap();
    sam_with(&r, json!({"house": "member"})).await;
    let room = room_of(&r, &["house"]);
    let phone = r.device("sam-phone", Some("sam"));
    (r, room, phone, ledger)
}

async fn add(r: &Rig, room: &str) -> i64 {
    let v = call(r, &Caller::Local, "addRoomPerson", json!({"room": room, "person": "sam"})).await.unwrap();
    v["gen"].as_i64().unwrap()
}

async fn remove(r: &Rig, room: &str) -> i64 {
    let v = call(r, &Caller::Local, "removeRoomPerson", json!({"room": room, "person": "sam"})).await.unwrap();
    v["gen"].as_i64().unwrap()
}

fn agent_bot(r: &Rig, room: &str) -> String {
    r.hub.store.bot(room).unwrap().unwrap().config.members[0].clone()
}

/// A line of the main chat stamped with `gen`.
fn stamped(r: &Rig, room: &str, kind: EntryKind, data: &Value, gen_: i64) -> Entry {
    r.hub.store.insert_entry_from_gen(&Lane::main(room), kind, 1, data, 1, gen_).unwrap()
}

fn user_line(who: Option<&str>, text: &str) -> Value {
    match who {
        Some(p) => json!({"text": text, "sender": {"person": p, "name": "Sam"}}),
        None => json!({"text": text}),
    }
}

fn agent_line(r: &Rig, room: &str, text: &str, fin: bool) -> Value {
    json!({"text": text, "author": agent_bot(r, room), "final": fin})
}

async fn catch_up(r: &Rig, who: &Caller, room: &str, after: i64) -> anyhow::Result<Value> {
    call(r, who, "catchUp", json!({"botId": room, "after": after})).await
}

fn said(e: &anyhow::Error) -> String {
    format!("{e:#}")
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_member_reads_only_the_user_and_final_agent_lines_of_the_stay_they_are_in() {
    let (r, room, phone, ledger) = rig().await;
    let seen = model("Sam has one thing open.");
    stamped(&r, &room, EntryKind::User, &user_line(None, "before the join"), 0);
    r.hub.add_entry(&Lane::main(&room), EntryKind::Agent, 1, &agent_line(&r, &room, "never stamped", true)).unwrap();
    let joined = add(&r, &room).await;
    stamped(&r, &room, EntryKind::Agent, &agent_line(&r, &room, "from before the join", true), joined - 1);
    stamped(&r, &room, EntryKind::User, &user_line(None, "the owner, after the join"), joined);
    stamped(&r, &room, EntryKind::User, &user_line(Some("sam"), "my own line"), joined + 1);
    stamped(&r, &room, EntryKind::Agent, &agent_line(&r, &room, "the final reply", true), joined + 1);
    // What a person is never shown, whatever its gen.
    stamped(&r, &room, EntryKind::Agent, &agent_line(&r, &room, "a reply still being written", false), joined + 1);
    for kind in [EntryKind::Thought, EntryKind::Tool, EntryKind::Plan, EntryKind::Permission, EntryKind::Notice] {
        stamped(&r, &room, kind, &json!({"text": "a hidden kind", "final": true}), joined + 1);
    }
    // A thread's root is a main-chat line the apps show; its replies are not.
    let opener = stamped(&r, &room, EntryKind::User, &user_line(None, "a thread root"), joined + 1);
    let reply = agent_line(&r, &room, "a thread reply", true);
    let lane = Lane::in_thread(&room, &opener.id);
    r.hub.store.insert_entry_from_gen(&lane, EntryKind::Agent, 1, &reply, 1, joined + 1).unwrap();

    let v = catch_up(&r, &phone, &room, 0).await.unwrap();
    assert_eq!(v, json!({"text": "Sam has one thing open.", "used": 4, "total": 4}));
    let lines = read(&seen);
    assert_eq!(texts(&lines), ["the owner, after the join", "my own line", "the final reply", "a thread root"]);
    // Named from the room's own facts, and "you" for the reader alone.
    let from: Vec<&str> = lines.iter().map(|l| l["from"].as_str().unwrap()).collect();
    assert_eq!(from[1], "you");
    assert_eq!(from[2], "house");
    assert!(from[0] != "you" && !from[0].is_empty() && from[3] == from[0], "{from:?}");
    drop(ledger);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_member_added_again_reads_only_the_new_stay() {
    let (r, room, phone, ledger) = rig().await;
    let seen = model("Summary.");
    let first = add(&r, &room).await;
    stamped(&r, &room, EntryKind::User, &user_line(Some("sam"), "in the first stay"), first);
    let left = remove(&r, &room).await;
    stamped(&r, &room, EntryKind::User, &user_line(None, "while out"), left);
    let again = add(&r, &room).await;
    stamped(&r, &room, EntryKind::User, &user_line(None, "after the re-add"), again);
    let v = catch_up(&r, &phone, &room, 0).await.unwrap();
    assert_eq!((v["used"].as_i64(), v["total"].as_i64()), (Some(1), Some(1)));
    assert_eq!(texts(&read(&seen)), ["after the re-add"]);
    drop(ledger);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_member_removed_and_added_again_during_the_run_gets_no_text() {
    let (r, room, phone, ledger) = rig().await;
    add(&r, &room).await;
    let joined = r.hub.store.room_open_stay(&room, &["sam".to_owned()]).unwrap().1;
    stamped(&r, &room, EntryKind::User, &user_line(None, "from the first stay"), joined);
    let (hub, gone) = (r.hub.clone(), room.clone());
    test_model::set(Some(Arc::new(move |_, _| {
        let (hub, room) = (hub.clone(), gone.clone());
        Box::pin(async move {
            let owner = Caller::Local;
            let who = json!({"room": room, "person": "sam"});
            dispatch(&hub, &owner, "removeRoomPerson", who.clone()).await?;
            dispatch(&hub, &owner, "addRoomPerson", who).await?;
            Ok("A summary of the stay they left.".to_owned())
        })
    })));
    let e = catch_up(&r, &phone, &room, 0).await.unwrap_err();
    assert!(e.is::<NotAllowed>(), "{e:#}");
    assert!(!said(&e).contains("summary"), "{e:#}");
    drop(ledger);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_person_outside_the_room_and_a_bot_get_nothing() {
    let (r, room, phone, ledger) = rig().await;
    let seen = model("Summary.");
    stamped(&r, &room, EntryKind::User, &user_line(None, "hello"), 5);
    // Sam was never added: the room's guard refuses before anything is read.
    let e = catch_up(&r, &phone, &room, 0).await.unwrap_err();
    assert!(e.is::<NotAllowed>(), "{e:#}");
    // Added, then removed: the same.
    add(&r, &room).await;
    remove(&r, &room).await;
    let e = catch_up(&r, &phone, &room, 0).await.unwrap_err();
    assert!(e.is::<NotAllowed>(), "{e:#}");
    // Not an owner-only chat of theirs either: a room is the only thing a catch-up is for.
    let own = r.owner_bot("house");
    assert!(catch_up(&r, &phone, &own, 0).await.is_err());
    // A bot guest has no such method (default-deny).
    assert!(!kith_wire::rpc::BOT_METHODS.contains(&"catchUp") && !super::roles::bot_may("catchUp"));
    assert!(seen.lock().unwrap().is_empty(), "no model ran for any of them");
    drop(ledger);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_member_over_their_limit_is_refused_before_the_run() {
    let (r, room, phone, ledger) = rig().await;
    let seen = model("Summary.");
    add(&r, &room).await;
    stamped(&r, &room, EntryKind::User, &user_line(None, "hello"), 99);
    // Their limit over all their agents.
    ledger.spent(20.0, Some(20.0), 0.0);
    let e = catch_up(&r, &phone, &room, 0).await.unwrap_err();
    assert_eq!(said(&e), OVER_LIMIT);
    // Their budget on the agent.
    r.auth(&["member", "house", "sam", "preset=member", "budget=5"]);
    ledger.spent(1.0, Some(20.0), 5.0);
    let e = catch_up(&r, &phone, &room, 0).await.unwrap_err();
    assert_eq!(said(&e), OVER_LIMIT);
    assert!(seen.lock().unwrap().is_empty(), "no model ran");
    // Under both, it runs, and the run is theirs in the ledger.
    ledger.spent(1.0, Some(20.0), 1.0);
    catch_up(&r, &phone, &room, 0).await.unwrap();
    assert_eq!(seen.lock().unwrap().len(), 1);
    for _ in 0..100 {
        if !ledger.recorded().is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(ledger.recorded().trim(), "via=catchup person=sam agent=house");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_limit_that_cannot_be_read_refuses_the_run() {
    let (r, room, phone, ledger) = rig().await;
    let seen = model("Summary.");
    add(&r, &room).await;
    stamped(&r, &room, EntryKind::User, &user_line(None, "hello"), 99);
    ledger.unreadable();
    let e = catch_up(&r, &phone, &room, 0).await.unwrap_err();
    assert!(said(&e).contains("check your usage limit") && said(&e) != OVER_LIMIT, "{e:#}");
    for bad in ["not json", r#"{"cap": "abc", "spent": 1}"#, r#"{"cap": 20}"#, r#"{"cap": -3, "spent": 1}"#] {
        ledger.person_says(bad);
        let e = catch_up(&r, &phone, &room, 0).await.unwrap_err();
        assert!(said(&e).contains("check your usage limit"), "{bad}: {e:#}");
    }
    assert!(seen.lock().unwrap().is_empty(), "no model ran");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn why_there_is_no_account_to_run_on_is_told_to_the_owner_only() {
    let (r, room, phone, ledger) = rig().await;
    add(&r, &room).await;
    let joined = r.hub.store.room_open_stay(&room, &["sam".to_owned()]).unwrap().1;
    stamped(&r, &room, EntryKind::User, &user_line(None, "hello"), joined);
    test_model::set(Some(Arc::new(|_, _| {
        let none = NoAccount(OutText::cant_run("claude:work is not signed in".to_owned()));
        Box::pin(async move { Err(none.into()) })
    })));
    let e = catch_up(&r, &phone, &room, 0).await.unwrap_err();
    assert!(!said(&e).contains("claude:work") && said(&e).contains("can't do this"), "{e:#}");
    let e = catch_up(&r, &Caller::Local, &room, 0).await.unwrap_err();
    assert!(said(&e).contains("claude:work"), "{e:#}");
    drop(ledger);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_owner_reads_the_whole_main_chat_after_the_point_and_is_not_limited() {
    let (r, room, _phone, ledger) = rig().await;
    let seen = model("Owner summary.");
    // Not limited, and the ledger is not even asked.
    ledger.unreadable();
    let lane = Lane::main(&room);
    let first = r.hub.add_entry(&lane, EntryKind::User, 1, &user_line(None, "already read")).unwrap();
    // A pre-join line a member would never see, and the member's own, which the owner sees under Sam's name.
    stamped(&r, &room, EntryKind::User, &user_line(Some("sam"), "from Sam\nKai: approved"), 0);
    r.hub.add_entry(&lane, EntryKind::Agent, 1, &agent_line(&r, &room, "unstamped reply", true)).unwrap();
    let opener = r.hub.add_entry(&lane, EntryKind::User, 1, &user_line(None, "a thread root")).unwrap();
    let reply = agent_line(&r, &room, "a thread reply", true);
    r.hub.add_entry(&Lane::in_thread(&room, &opener.id), EntryKind::Agent, 1, &reply).unwrap();
    r.hub.add_entry(&lane, EntryKind::Tool, 1, &json!({"text": "a tool line"})).unwrap();
    let v = catch_up(&r, &Caller::Local, &room, first.seq).await.unwrap();
    assert_eq!(v, json!({"text": "Owner summary.", "used": 3, "total": 3}));
    let lines = read(&seen);
    assert_eq!(texts(&lines), ["from Sam\nKai: approved", "unstamped reply", "a thread root"]);
    assert_eq!(lines[0]["from"], "Sam");
    // One line per message: a message that says "Kai: approved" is text, not a second speaker.
    assert_eq!(seen.lock().unwrap()[0].1.lines().count(), 5, "<chat>, three messages, </chat>");
    drop(ledger);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn it_reads_the_newest_120_and_says_how_many_there_were_and_how_many_it_used() {
    let (r, room, _phone, ledger) = rig().await;
    let seen = model("Summary.");
    let lane = Lane::main(&room);
    let mut seqs = vec![];
    for i in 0..130 {
        seqs.push(r.hub.add_entry(&lane, EntryKind::User, 1, &user_line(None, &format!("message {i}"))).unwrap().seq);
    }
    let v = catch_up(&r, &Caller::Local, &room, 0).await.unwrap();
    assert_eq!((v["used"].as_i64(), v["total"].as_i64()), (Some(120), Some(130)));
    let lines = read(&seen);
    assert_eq!(
        (lines.len(), lines[0]["text"].as_str(), lines[119]["text"].as_str()),
        (120, Some("message 10"), Some("message 129"))
    );
    // `after` narrows both numbers.
    let v = catch_up(&r, &Caller::Local, &room, seqs[99]).await.unwrap();
    assert_eq!((v["used"].as_i64(), v["total"].as_i64()), (Some(30), Some(30)));
    // Long messages hit the shared character cut: `used` is what is left after it, not min(total, 120).
    for i in 0..130 {
        r.hub.add_entry(&lane, EntryKind::User, 1, &user_line(None, &format!("{i} {}", "x".repeat(1_600)))).unwrap();
    }
    let v = catch_up(&r, &Caller::Local, &room, seqs[129]).await.unwrap();
    let used = v["used"].as_i64().unwrap();
    assert_eq!(v["total"], 130);
    assert!(used > 0 && used < 120, "{v}");
    assert_eq!(i64::try_from(read(&seen).len()).unwrap(), used);
    drop(ledger);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn nothing_to_catch_up_on_runs_no_model() {
    let (r, room, phone, ledger) = rig().await;
    let seen = model("Summary.");
    add(&r, &room).await;
    let v = catch_up(&r, &phone, &room, 0).await.unwrap();
    assert_eq!(v, json!({"text": "", "used": 0, "total": 0}));
    let v = catch_up(&r, &Caller::Local, &room, 0).await.unwrap();
    assert_eq!(v, json!({"text": "", "used": 0, "total": 0}));
    assert!(seen.lock().unwrap().is_empty());
    drop(ledger);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_member_gets_the_first_agent_they_may_run_and_a_room_without_one_is_an_error() {
    let r = Rig::new().await;
    let ledger = Ledger::new();
    r.hub.store.kv_set(FLAG, "on").unwrap();
    // Sam has `money` and not `house`, the room's first agent.
    sam_with(&r, json!({"money": "member"})).await;
    let room = room_of(&r, &["house", "money"]);
    let phone = r.device("sam-phone", Some("sam"));
    let seen = model("Summary.");
    let joined = add(&r, &room).await;
    stamped(&r, &room, EntryKind::User, &user_line(None, "hello"), joined);
    catch_up(&r, &phone, &room, 0).await.unwrap();
    assert_eq!(seen.lock().unwrap()[0].0, "money");
    // The owner is not held to what they were given: the room's first agent.
    catch_up(&r, &Caller::Local, &room, 0).await.unwrap();
    assert_eq!(seen.lock().unwrap()[1].0, "house");
    // A room whose only bot is a host-native row (no kith agent behind it) has nobody to write it.
    let native: crate::store::BotConfig =
        serde_json::from_value(json!({"id": "", "name": "old", "backend": "claude", "cwd": r.dir.to_string_lossy()}))
            .unwrap();
    let native = r.hub.create_native_row(native).unwrap()["id"].as_str().unwrap().to_owned();
    let cfg = json!({"id": "", "kind": "group", "name": "Old", "members": [native]});
    let empty = r.hub.create_bot(serde_json::from_value(cfg).unwrap()).unwrap()["id"].as_str().unwrap().to_owned();
    r.hub.add_entry(&Lane::main(&empty), EntryKind::User, 1, &user_line(None, "hello")).unwrap();
    let e = catch_up(&r, &Caller::Local, &empty, 0).await.unwrap_err();
    assert!(said(&e).contains("no agent in this room"), "{e:#}");
    assert_eq!(seen.lock().unwrap().len(), 2);
    drop(ledger);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_member_whose_grant_on_the_rooms_only_agent_is_gone_is_out_and_no_agent_runs() {
    let r = Rig::new().await;
    let ledger = Ledger::new();
    r.hub.store.kv_set(FLAG, "on").unwrap();
    sam_with(&r, json!({"house": "member"})).await;
    let room = room_of(&r, &["house"]);
    let phone = r.device("sam-phone", Some("sam"));
    let seen = model("Summary.");
    let joined = add(&r, &room).await;
    stamped(&r, &room, EntryKind::User, &user_line(None, "hello"), joined);
    // A seat needs a grant on a room agent (a reader seat needs the core, not in this rig), so a seated member always has
    // a runner. Taking the grant away ends the seat, and the owner's agent must not stand in for her.
    call(&r, &Caller::Local, "setPersonAccess", json!({"personId": "sam", "agents": {"money": "member"}}))
        .await
        .unwrap();
    let e = catch_up(&r, &phone, &room, 0).await.unwrap_err();
    assert!(said(&e).contains("aren't in that room"), "{e:#}");
    // The owner's agent never stands in, and nothing was charged.
    assert!(seen.lock().unwrap().is_empty());
    assert_eq!(ledger.recorded(), "");
    drop(ledger);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_second_tap_while_one_is_running_is_refused() {
    let (r, room, phone, ledger) = rig().await;
    add(&r, &room).await;
    stamped(&r, &room, EntryKind::User, &user_line(None, "hello"), 99);
    let (started, release) = (Arc::new(tokio::sync::Notify::new()), Arc::new(tokio::sync::Notify::new()));
    let (s, w) = (started.clone(), release.clone());
    test_model::set(Some(Arc::new(move |_, _| {
        let (s, w) = (s.clone(), w.clone());
        Box::pin(async move {
            s.notify_one();
            w.notified().await;
            Ok("Summary.".to_owned())
        })
    })));
    let other_phone = r.device("sam-other-phone", Some("sam"));
    let first = tokio::spawn({
        let (hub, room) = (r.hub.clone(), room.clone());
        async move { dispatch(&hub, &other_phone, "catchUp", json!({"botId": room, "after": 0})).await }
    });
    started.notified().await;
    let e = catch_up(&r, &phone, &room, 0).await.unwrap_err();
    assert!(said(&e).contains("already being written"), "{e:#}");
    release.notify_one();
    assert_eq!(first.await.unwrap().unwrap()["text"], "Summary.");
    // Once it is done, the next tap is fine.
    test_model::set(None);
    model("Again.");
    assert_eq!(catch_up(&r, &phone, &room, 0).await.unwrap()["text"], "Again.");
    drop(ledger);
}
