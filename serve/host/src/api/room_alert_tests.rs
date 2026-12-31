//! Who is told when somebody writes in a group with people (the owner, invited people, one agent): the unread count of
//! everyone but the writer, and the phone push `chat::room_alerts` picks. The `control_` tests prove the same rig can
//! raise a count and reach a phone, so that a missing one means something.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::Caller;
use super::dispatch;
use super::rig::Rig;
use crate::LockExt;
use crate::chat::room_people::FLAG;
use crate::remote::members::{self, Listed};
use crate::remote::push::{AlertKind, PUSHED, SENT, message, notify};
use crate::store::{ConvState, EntryKind, Lane, ReadScope};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Duration;

/// A room of `house` with Sam (and Tom, when asked for) seated, a phone with a push ticket for each and for the owner.
/// No phone is connected, so nothing holds a push back. The room is new per test, and so is its push throttle.
struct Room {
    /// Set when `house` runs for real. Declared before `r`, so it is cleared while the rig's lock is still held.
    _kernel: Option<StandInKernel>,
    r: Rig,
    id: String,
    sam: (Caller, i64),
    tom: Option<(Caller, i64)>,
}

async fn call(r: &Rig, who: &Caller, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, who, method, b).await
}

/// Lets `names` in as members of `house`, all in one list: a person left out of it would be revoked.
async fn let_in(r: &Rig, names: &[&str]) {
    let mut listed = vec![];
    for name in names {
        let made = call(r, &Caller::Local, "createInvite", json!({"name": name, "agents": {"house": "member"}}))
            .await
            .unwrap();
        let low = name.to_lowercase();
        listed.push(Listed {
            membership_id: format!("mem_{low}"),
            user_id: format!("user_{low}"),
            invite_id: made["inviteId"].as_str().unwrap().to_owned(),
            ..Default::default()
        });
    }
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
}

fn ticket(r: &Rig, device: &str) {
    r.hub.store.add_push_ticket(&format!("t-{device}"), device, None, None, "Phone").unwrap();
}

async fn seat(r: &Rig, room: &str, person: &str) -> (Caller, i64) {
    let key = format!("{person}-phone");
    let phone = r.device(&key, Some(person));
    ticket(r, &key);
    let v = call(r, &Caller::Local, "addRoomPerson", json!({"room": room, "person": person})).await.unwrap();
    (phone, v["gen"].as_i64().unwrap())
}

/// The stand-in `kith` that launches `house`, found through the process-wide `TEST_KERNEL_BIN`.
struct StandInKernel;

impl Drop for StandInKernel {
    fn drop(&mut self) {
        *crate::agent::hq::TEST_KERNEL_BIN.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
}

/// `house` as a bot on a scripted ACP agent, so a mention starts a real turn. Everything stays in the rig's folder.
fn running_house(r: &Rig) -> (StandInKernel, String) {
    use std::os::unix::fs::PermissionsExt;
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    // The stand-in kernel puts agent `house` in `$TMPDIR/house`.
    let cwd = r.dir.join("house");
    std::fs::create_dir_all(&cwd).unwrap();
    let bin = r.dir.join("kith");
    let script = format!(
        "#!/bin/sh\nTMPDIR='{}' exec python3 '{}' \"$@\"\n",
        r.dir.display(),
        fixtures.join("kernel_agents.py").display()
    );
    std::fs::write(&bin, script).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    *crate::agent::hq::TEST_KERNEL_BIN.lock().unwrap() = Some(bin);
    let cfg = serde_json::from_value(json!({
        "id": "", "name": "house", "backend": "fixture", "cwd": cwd, "hqAgent": "house", "tasks": false,
        "command": crate::shell::python(&fixtures.join("team_agent.py")), "connectors": [], "skills": [],
    }))
    .unwrap();
    let id = r.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned();
    (StandInKernel, id)
}

async fn room(with_tom: bool) -> Room {
    build(with_tom, false).await
}

async fn build(with_tom: bool, running: bool) -> Room {
    let r = Rig::new().await;
    r.hub.store.kv_set(FLAG, "on").unwrap();
    // Without a relay `notify` stops before it picks devices. Nothing listens there.
    r.hub.store.kv_set("relay_url", "https://127.0.0.1:9").unwrap();
    let_in(&r, if with_tom { &["Sam", "Tom"] } else { &["Sam"] }).await;
    let (kernel, house) = if running {
        let (kernel, house) = running_house(&r);
        (Some(kernel), house)
    } else {
        (None, r.owner_bot("house"))
    };
    let members = vec![house];
    let cfg = serde_json::from_value(json!({"id": "", "kind": "group", "name": "Crew", "members": members})).unwrap();
    let id = r.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned();
    r.device("owner-phone", None);
    ticket(&r, "owner-phone");
    let sam = seat(&r, &id, "sam").await;
    let tom = if with_tom { Some(seat(&r, &id, "tom").await) } else { None };
    // Every other reason `notify` would stay silent, ruled out.
    let config = r.hub.store.bot(&id).unwrap().unwrap().config;
    assert!(config.notify != Some(false) && !config.hidden, "the room's alerts are on");
    for person in [None, Some("sam"), Some("tom")] {
        assert!(!r.hub.phone_connected_for(person), "no phone is connected: {person:?}");
    }
    Room { _kernel: kernel, r, id, sam, tom }
}

impl Room {
    async fn owner_posts(&self, text: &str) {
        let v = call(&self.r, &Caller::Local, "send", json!({"botId": self.id, "text": text})).await.unwrap();
        self.written(&v);
    }

    async fn person_posts(&self, who: &(Caller, i64), text: &str) {
        let b = json!({"botId": self.id, "text": text, "stay": who.1, "clientNonce": text});
        let v = call(&self.r, &who.0, "send", b).await.unwrap();
        self.written(&v);
    }

    /// The post is in the room, so what follows is about a message that exists.
    fn written(&self, sent: &Value) {
        let entry = self.r.hub.store.entry(sent["entry"]["id"].as_str().unwrap()).unwrap();
        assert_eq!(entry.bot_id, self.id);
    }

    fn owner_unread(&self) -> i64 {
        self.r.hub.bot_value_for_test(&self.id)["unread"].as_i64().unwrap()
    }

    async fn unread_of(&self, who: &(Caller, i64)) -> i64 {
        let v = call(&self.r, &who.0, "myRooms", json!({})).await.unwrap();
        v["rooms"][0]["unread"].as_i64().unwrap()
    }

    /// The owner mentions `house`, which answers once (a budget of one turn). Returns when the turn's conversation has
    /// closed, which is just before the alert for it goes out.
    async fn agent_replies(&self) {
        let b = json!({"botId": self.id, "text": "@house CHATTY", "budget": 1});
        let v = call(&self.r, &Caller::Local, "send", b).await.unwrap();
        self.written(&v);
        for _ in 0..1200 {
            let lines = self.r.hub.store.history(&self.id, i64::MAX, 50).unwrap();
            let replied = lines.iter().any(|e| e.kind == "agent" && e.data["final"] == true);
            let conversations = self.r.hub.store.conversations_of(&self.id).unwrap();
            if replied && conversations.last().is_some_and(|c| c.state != ConvState::Open) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let lines: Vec<String> = self
            .r
            .hub
            .store
            .history(&self.id, i64::MAX, 50)
            .unwrap()
            .iter()
            .map(|e| format!("{} {}", e.kind, e.data))
            .collect();
        panic!("house never replied; the room holds: {lines:#?}");
    }

    fn pushed(&self) -> Vec<String> {
        let mut keys: Vec<String> =
            PUSHED.locked().iter().filter(|(c, _)| c == &self.id).map(|(_, k)| k.clone()).collect();
        keys.sort();
        keys
    }

    fn pushes_to(&self, device: &str) -> usize {
        self.pushed().iter().filter(|k| *k == device).count()
    }

    async fn mute(&self, on: bool) {
        call(&self.r, &self.sam.0, "muteRoom", json!({"room": self.id, "on": on})).await.unwrap();
    }

    /// Fails unless `device` is pushed to for this room, waiting a little for a push sent off the call's own task.
    async fn expect_push(&self, device: &str) {
        for _ in 0..1500 {
            if self.pushed().iter().any(|k| k == device) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("no push to {device}; pushed for this room: {:?}", self.pushed());
    }
}

/// What was said in the pushes that name `body`, as `title\nbody`.
fn said(body: &str) -> Vec<String> {
    SENT.locked().iter().filter(|s| s.contains(body)).cloned().collect()
}

fn muted(v: &Value) -> bool {
    v["rooms"][0]["muted"].as_bool().expect("a host that can mute always says")
}

#[tokio::test]
async fn control_a_push_for_this_room_reaches_the_owners_ticket_and_sams() {
    let t = room(false).await;
    let config = t.r.hub.store.bot(&t.id).unwrap().unwrap().config;
    notify(&t.r.hub, &config, None, "Crew", "hello", AlertKind::Done);
    let mut sams = config.clone();
    sams.person = Some("sam".into());
    notify(&t.r.hub, &sams, None, "Crew", "hello", AlertKind::Done);
    assert_eq!(t.pushed(), ["owner-phone", "sam-phone"]);
}

#[tokio::test]
async fn control_an_agent_line_raises_the_owners_unread_and_sams() {
    let t = room(false).await;
    let (owner, sam) = (t.owner_unread(), t.unread_of(&t.sam).await);
    let data = json!({"text": "an agent's line", "final": true});
    t.r.hub.store.insert_entry_from_gen(&Lane::main(&t.id), EntryKind::Agent, 1, &data, 1, t.sam.1).unwrap();
    assert_eq!(t.owner_unread(), owner + 1);
    assert_eq!(t.unread_of(&t.sam).await, sam + 1);
}

#[tokio::test]
async fn case_1_sams_post_raises_the_owners_unread() {
    let t = room(false).await;
    let before = t.owner_unread();
    t.person_posts(&t.sam, "are we still on for friday").await;
    assert!(t.owner_unread() > before, "the owner's unread stayed at {before}");
}

#[tokio::test]
async fn case_2a_the_owners_post_raises_sams_unread() {
    let t = room(false).await;
    let before = t.unread_of(&t.sam).await;
    t.owner_posts("friday works").await;
    let after = t.unread_of(&t.sam).await;
    assert!(after > before, "Sam's unread stayed at {before}");
}

#[tokio::test]
async fn case_2b_toms_post_raises_sams_unread() {
    let t = room(true).await;
    let before = t.unread_of(&t.sam).await;
    t.person_posts(t.tom.as_ref().unwrap(), "i can bring the chairs").await;
    let after = t.unread_of(&t.sam).await;
    assert!(after > before, "Sam's unread stayed at {before}");
}

#[tokio::test]
async fn case_3a_sams_post_pushes_the_owners_phone() {
    let t = room(false).await;
    t.person_posts(&t.sam, "running ten minutes late").await;
    t.expect_push("owner-phone").await;
}

#[tokio::test]
async fn case_3b_the_owners_post_pushes_sams_phone() {
    let t = room(false).await;
    t.owner_posts("see you there").await;
    t.expect_push("sam-phone").await;
}

#[tokio::test]
async fn control_an_agents_reply_raises_the_owners_unread_and_pushes_their_phone() {
    let t = build(false, true).await;
    let before = t.owner_unread();
    t.agent_replies().await;
    t.expect_push("owner-phone").await;
    assert!(t.owner_unread() > before, "the owner's unread stayed at {before}");
    t.r.hub.shutdown().await;
}

/// Only whoever asked is pushed for an answer: here the owner did, so Sam gets the unread count alone.
#[tokio::test]
async fn case_4a_an_agents_reply_to_the_owner_does_not_push_sam() {
    let t = build(false, true).await;
    t.agent_replies().await;
    t.expect_push("owner-phone").await;
    settle().await;
    // The owner's question is a message and was pushed to Sam; the answer is not (only the owner's "task complete").
    assert_eq!(said("CHATTY ok").len(), 1, "{:?}", said("CHATTY ok"));
    assert_eq!(t.pushes_to("sam-phone"), 1, "{:?}", t.pushed());
    assert!(t.unread_of(&t.sam).await >= 2, "the question and the answer");
    t.r.hub.shutdown().await;
}

#[tokio::test]
async fn an_agents_reply_pushes_sam_who_asked() {
    let t = build(false, true).await;
    t.person_posts(&t.sam, "@house CHATTY please").await;
    t.expect_push("sam-phone").await;
    assert!(said("CHATTY ok").iter().any(|s| s.starts_with("house in Crew\n")), "{:?}", said("CHATTY ok"));
    t.r.hub.shutdown().await;
}

/// Sam's question is still being answered when the owner writes: the answer lands in a conversation that is over.
#[tokio::test]
async fn a_reply_that_lands_after_a_newer_post_still_pushes_who_asked() {
    let t = build(false, true).await;
    t.person_posts(&t.sam, "@house CHATTY BLOCK").await;
    // The turn is running (the script waits for `release`) once it has its prompt.
    let prompts = t.r.dir.join("house").join("prompts.jsonl");
    for _ in 0..600 {
        if prompts.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(prompts.exists(), "house never got the question");
    t.owner_posts("ok").await;
    settle().await;
    assert_eq!(t.pushes_to("sam-phone"), 1, "the owner's ok: {:?}", t.pushed());
    std::fs::write(t.r.dir.join("house").join("release"), "").unwrap();
    for _ in 0..1500 {
        if t.pushes_to("sam-phone") > 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(t.pushes_to("sam-phone"), 2, "the late answer: {:?}", t.pushed());
    t.r.hub.shutdown().await;
}

#[tokio::test]
async fn case_4b_an_agents_reply_raises_sams_unread() {
    let t = build(false, true).await;
    let before = t.unread_of(&t.sam).await;
    t.agent_replies().await;
    let after = t.unread_of(&t.sam).await;
    assert!(after > before, "Sam's unread stayed at {before}");
    t.r.hub.shutdown().await;
}

#[tokio::test]
async fn control_a_writer_gets_no_unread_or_push_for_their_own_post() {
    let t = room(false).await;
    let sam = t.unread_of(&t.sam).await;
    t.person_posts(&t.sam, "my own line").await;
    settle().await;
    assert_eq!(t.unread_of(&t.sam).await, sam, "Sam's own post");
    assert!(!t.pushed().iter().any(|k| k == "sam-phone"), "{:?}", t.pushed());

    t.owner_posts("and mine").await;
    assert_eq!(t.owner_unread(), 0, "the owner's own post");
    // A new room, so this is not about the push Sam's post may have sent the owner.
    drop(t);
    let t = room(false).await;
    t.owner_posts("mine again").await;
    settle().await;
    assert!(!t.pushed().iter().any(|k| k == "owner-phone"), "{:?}", t.pushed());
}

/// Past the wait, so a push that was coming has gone.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(3600)).await;
}

#[tokio::test]
async fn two_posts_inside_the_wait_make_one_push_with_the_newest_line() {
    let t = room(false).await;
    t.person_posts(&t.sam, "first of two").await;
    t.person_posts(&t.sam, "second of two").await;
    t.expect_push("owner-phone").await;
    settle().await;
    assert_eq!(t.pushes_to("owner-phone"), 1);
    assert_eq!(said("of two"), ["Sam in Crew\nsecond of two"]);
}

#[tokio::test]
async fn a_retried_send_alerts_once() {
    let t = room(false).await;
    t.person_posts(&t.sam, "only once").await;
    t.person_posts(&t.sam, "only once").await;
    t.expect_push("owner-phone").await;
    settle().await;
    assert_eq!(said("only once"), ["Sam in Crew\nonly once"]);
    assert_eq!(t.owner_unread(), 1);
}

#[tokio::test]
async fn reading_inside_the_wait_stops_the_push() {
    let t = room(false).await;
    t.owner_posts("seen at once by sam").await;
    call(&t.r, &t.sam.0, "markRead", json!({"botId": t.id})).await.unwrap();
    t.person_posts(&t.sam, "seen at once by the owner").await;
    call(&t.r, &Caller::Local, "markRead", json!({"botId": t.id})).await.unwrap();
    settle().await;
    assert!(t.pushed().is_empty(), "{:?}", t.pushed());
    assert_eq!((t.owner_unread(), t.unread_of(&t.sam).await), (0, 0));
}

#[tokio::test]
async fn an_unsent_message_neither_pushes_nor_counts() {
    let t = room(false).await;
    let b = json!({"botId": t.id, "text": "take that back", "stay": t.sam.1, "clientNonce": "u1"});
    let sent = call(&t.r, &t.sam.0, "send", b).await.unwrap();
    assert_eq!(t.owner_unread(), 1);
    call(&t.r, &t.sam.0, "unsend", json!({"botId": t.id, "entryId": sent["entry"]["id"]})).await.unwrap();
    assert_eq!(t.owner_unread(), 0);
    t.owner_posts("and mine back").await;
    let lines = t.r.hub.store.history(&t.id, i64::MAX, 50).unwrap();
    let mine = lines.iter().rfind(|e| e.kind == "user").unwrap();
    call(&t.r, &Caller::Local, "unsend", json!({"botId": t.id, "entryId": mine.id})).await.unwrap();
    assert_eq!(t.unread_of(&t.sam).await, 0);
    settle().await;
    assert!(t.pushed().is_empty(), "{:?}", t.pushed());
}

#[tokio::test]
async fn a_muted_person_still_counts_and_is_not_pushed_until_they_unmute() {
    let t = room(true).await;
    let listed = call(&t.r, &t.sam.0, "myRooms", json!({})).await.unwrap();
    assert!(!muted(&listed), "{listed}");
    t.mute(true).await;
    let listed = call(&t.r, &t.sam.0, "myRooms", json!({})).await.unwrap();
    assert!(muted(&listed), "{listed}");
    t.owner_posts("quiet for sam").await;
    t.expect_push("tom-phone").await;
    settle().await;
    assert_eq!(t.pushes_to("sam-phone"), 0, "{:?}", t.pushed());
    assert_eq!(t.unread_of(&t.sam).await, 1);
    t.mute(false).await;
    t.owner_posts("loud again").await;
    t.expect_push("sam-phone").await;
}

/// Mute covers the answer to their own question too.
#[tokio::test]
async fn a_muted_asker_is_not_pushed_the_answer() {
    let t = build(false, true).await;
    t.mute(true).await;
    t.person_posts(&t.sam, "@house CHATTY quietly").await;
    t.expect_push("owner-phone").await;
    for _ in 0..1500 {
        if t.r.hub.store.conversations_of(&t.id).unwrap().last().is_some_and(|c| c.state != ConvState::Open) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    settle().await;
    assert_eq!(t.pushes_to("sam-phone"), 0, "{:?}", t.pushed());
    t.r.hub.shutdown().await;
}

#[tokio::test]
async fn leaving_clears_the_mute_and_a_new_stay_has_no_old_unread() {
    let t = room(false).await;
    t.mute(true).await;
    t.owner_posts("before they left").await;
    call(&t.r, &t.sam.0, "leaveRoom", json!({"room": t.id})).await.unwrap();
    assert!(call(&t.r, &t.sam.0, "muteRoom", json!({"room": t.id, "on": true})).await.is_err(), "no open stay");
    call(&t.r, &Caller::Local, "addRoomPerson", json!({"room": t.id, "person": "sam"})).await.unwrap();
    let listed = call(&t.r, &t.sam.0, "myRooms", json!({})).await.unwrap();
    assert!(!muted(&listed), "{listed}");
    assert_eq!(listed["rooms"][0]["unread"], 0);
}

#[tokio::test]
async fn nobody_removed_left_or_paused_inside_the_wait_is_pushed() {
    for how in ["removeRoomPerson", "revokePerson", "leaveRoom"] {
        let t = room(false).await;
        t.owner_posts("gone before it was sent").await;
        match how {
            "removeRoomPerson" => call(&t.r, &Caller::Local, how, json!({"room": t.id, "person": "sam"})).await,
            "revokePerson" => call(&t.r, &Caller::Local, how, json!({"personId": "sam"})).await,
            _ => call(&t.r, &t.sam.0, how, json!({"room": t.id})).await,
        }
        .unwrap();
        settle().await;
        assert!(t.pushed().is_empty(), "{how}: {:?}", t.pushed());
    }
}

#[tokio::test]
async fn the_groups_notify_flag_silences_the_owner_alone() {
    let t = room(false).await;
    call(&t.r, &Caller::Local, "updateBot", json!({"id": t.id, "notify": false})).await.unwrap();
    t.owner_posts("for sam").await;
    t.expect_push("sam-phone").await;
    t.person_posts(&t.sam, "for the owner").await;
    settle().await;
    assert_eq!(t.pushes_to("owner-phone"), 0, "{:?}", t.pushed());
    assert_eq!(t.owner_unread(), 1);
}

/// Join and leave lines are notices: nobody's unread, nobody's push.
#[tokio::test]
async fn joining_and_leaving_count_and_push_for_nobody() {
    let t = room(true).await;
    call(&t.r, &t.tom.as_ref().unwrap().0, "leaveRoom", json!({"room": t.id})).await.unwrap();
    settle().await;
    assert_eq!((t.owner_unread(), t.unread_of(&t.sam).await), (0, 0));
    assert!(t.pushed().is_empty(), "{:?}", t.pushed());
}

#[tokio::test]
async fn a_message_reaches_a_device_still_held_under_a_former_id() {
    let t = room(false).await;
    t.r.device("old-phone", Some("sam-before"));
    ticket(&t.r, "old-phone");
    let config = t.r.hub.store.bot(&t.id).unwrap().unwrap().config;
    let ids = ["sam".to_owned(), "sam-before".to_owned()];
    message(&t.r.hub, &config, None, "Ines in Crew", "both phones", "e1", Some(&ids));
    assert_eq!(t.pushed(), ["old-phone", "sam-phone"]);
}

#[tokio::test]
async fn in_a_thread_only_the_owner_and_the_asker_are_pushed() {
    let t = build(true, true).await;
    let b = json!({"botId": t.id, "text": "plans", "budget": 1, "clientNonce": "root"});
    let root = call(&t.r, &Caller::Local, "send", b).await.unwrap()["entry"]["id"].as_str().unwrap().to_owned();
    settle().await;
    let tom = |t: &Room| t.pushes_to("tom-phone");
    let (owner_before, tom_before) = (t.pushes_to("owner-phone"), tom(&t));
    let b = json!({"botId": t.id, "text": "@house CHATTY in the thread", "threadId": root, "stay": t.sam.1,
        "clientNonce": "reply"});
    call(&t.r, &t.sam.0, "send", b).await.unwrap();
    let sam_before = t.pushes_to("sam-phone");
    for _ in 0..1500 {
        if t.pushes_to("sam-phone") > sam_before {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(t.pushes_to("sam-phone") > sam_before, "the answer in the thread: {:?}", t.pushed());
    assert!(t.pushes_to("owner-phone") > owner_before, "{:?}", t.pushed());
    assert_eq!(tom(&t), tom_before, "{:?}", t.pushed());
    t.r.hub.shutdown().await;
}

/// `unread` stays the total; `unreadPeople` is the people's part of it, on the owner's row and in `myRooms`.
#[tokio::test]
async fn people_are_counted_apart_from_agents() {
    let t = room(false).await;
    let data = json!({"text": "an agent's line", "final": true});
    t.r.hub.store.insert_entry_from_gen(&Lane::main(&t.id), EntryKind::Agent, 1, &data, 1, t.sam.1).unwrap();
    let row = t.r.hub.bot_value_for_test(&t.id);
    assert_eq!((&row["unread"], &row["unreadPeople"]), (&json!(1), &json!(0)));
    t.person_posts(&t.sam, "from sam").await;
    let row = t.r.hub.bot_value_for_test(&t.id);
    assert_eq!((&row["unread"], &row["unreadPeople"]), (&json!(2), &json!(1)));
    t.owner_posts("from the owner").await;
    let v = call(&t.r, &t.sam.0, "myRooms", json!({})).await.unwrap();
    let room = &v["rooms"][0];
    assert_eq!((&room["unread"], &room["unreadPeople"]), (&json!(2), &json!(1)), "{v}");
}

impl Room {
    /// Writes as `who` (a reply in `thread` when given) and answers the line's id.
    async fn line_from(&self, who: &(Caller, i64), text: &str, thread: Option<&str>) -> String {
        let b = json!({"botId": self.id, "text": text, "stay": who.1, "clientNonce": text, "threadId": thread});
        let v = call(&self.r, &who.0, "send", b).await.unwrap();
        v["entry"]["id"].as_str().unwrap().to_owned()
    }

    async fn react(&self, who: &Caller, entry: &str, emoji: &str) {
        call(&self.r, who, "react", json!({"botId": self.id, "entryId": entry, "emoji": emoji})).await.unwrap();
    }

    async fn owner_reads(&self, b: Value) {
        let mut b = b;
        b["botId"] = json!(self.id);
        call(&self.r, &Caller::Local, "markRead", b).await.unwrap();
    }

    fn thread_unread(&self, root: &str) -> i64 {
        let read_rev = self.r.hub.store.bot(&self.id).unwrap().unwrap().read_rev;
        self.r.hub.store.unread(&self.id, read_rev, ReadScope::Thread(root))
    }

    fn agent_line(&self, text: &str) -> String {
        let data = json!({"text": text, "final": true});
        let lane = Lane::main(&self.id);
        self.r.hub.store.insert_entry_from_gen(&lane, EntryKind::Agent, 1, &data, 1, self.sam.1).unwrap().id
    }
}

#[tokio::test]
async fn another_persons_reaction_or_reply_leaves_the_owners_unread() {
    let t = room(true).await;
    let tom = t.tom.as_ref().unwrap();
    let root = t.line_from(&t.sam, "shall we", None).await;
    t.react(&tom.0, &root, "👍").await;
    assert_eq!(t.owner_unread(), 1, "a reaction");
    t.line_from(tom, "yes", Some(&root)).await;
    assert_eq!((t.owner_unread(), t.thread_unread(&root)), (2, 1), "the line still counts beside its reply");
    // Reading the chat doesn't read its threads.
    t.owner_reads(json!({})).await;
    assert_eq!((t.owner_unread(), t.thread_unread(&root)), (1, 1));
    t.owner_reads(json!({"all": true})).await;
    assert_eq!(t.owner_unread(), 0);
    t.react(&tom.0, &root, "🎉").await;
    assert_eq!(t.owner_unread(), 0, "read stays read");
}

#[tokio::test]
async fn a_reaction_in_a_thread_leaves_the_owners_thread_count() {
    let t = room(true).await;
    let tom = t.tom.as_ref().unwrap();
    let root = t.line_from(&t.sam, "the plan", None).await;
    t.owner_reads(json!({})).await;
    let reply = t.line_from(tom, "one question", Some(&root)).await;
    t.react(&t.sam.0, &reply, "👍").await;
    assert_eq!((t.owner_unread(), t.thread_unread(&root)), (1, 1));
    t.owner_reads(json!({"threadId": root})).await;
    assert_eq!((t.owner_unread(), t.thread_unread(&root)), (0, 0));
    t.react(&t.sam.0, &reply, "🎉").await;
    assert_eq!((t.owner_unread(), t.thread_unread(&root)), (0, 0));
}

#[tokio::test]
async fn the_owners_own_reaction_reads_a_persons_line() {
    let t = room(false).await;
    let root = t.line_from(&t.sam, "look at this", None).await;
    t.react(&Caller::Local, &root, "👍").await;
    assert_eq!(t.owner_unread(), 0);
    let reply = t.line_from(&t.sam, "and this", Some(&root)).await;
    assert_eq!(t.thread_unread(&root), 1);
    t.react(&Caller::Local, &reply, "👍").await;
    assert_eq!((t.owner_unread(), t.thread_unread(&root)), (0, 0));
}

#[tokio::test]
async fn a_read_line_that_gets_a_reaction_inside_the_wait_pushes_the_owner_nothing() {
    let t = room(true).await;
    let line = t.line_from(&t.sam, "seen already", None).await;
    t.owner_reads(json!({})).await;
    t.react(&t.tom.as_ref().unwrap().0, &line, "👍").await;
    settle().await;
    assert_eq!(t.pushes_to("owner-phone"), 0, "{:?}", t.pushed());
}

/// The mute is for the group's messages: a question waiting for the person goes out by `notify`, which reads none.
#[tokio::test]
async fn a_muted_member_is_still_pushed_a_question_that_waits_for_them() {
    let t = room(false).await;
    t.mute(true).await;
    t.owner_posts("an ordinary message").await;
    settle().await;
    assert_eq!(t.pushes_to("sam-phone"), 0, "{:?}", t.pushed());
    let mut asked = t.r.hub.store.bot(&t.id).unwrap().unwrap().config;
    asked.person = Some("sam".into());
    notify(&t.r.hub, &asked, None, "Crew needs you", "may I?", AlertKind::NeedsInput);
    assert_eq!(t.pushes_to("sam-phone"), 1, "{:?}", t.pushed());
}

#[tokio::test]
async fn an_agents_line_is_still_read_by_a_reaction_or_a_reply() {
    let t = room(false).await;
    let (first, second) = (t.agent_line("one"), t.agent_line("two"));
    assert_eq!(t.owner_unread(), 2);
    // The owner's reaction takes that line alone, as before; it reads nothing else.
    t.react(&Caller::Local, &first, "👍").await;
    assert_eq!(t.owner_unread(), 1);
    t.react(&t.sam.0, &second, "👍").await;
    assert_eq!(t.owner_unread(), 0);
    let third = t.agent_line("three");
    t.line_from(&t.sam, "about three", Some(&third)).await;
    assert_eq!((t.owner_unread(), t.thread_unread(&third)), (1, 1), "the reply counts, the agent's root no more");
}

#[tokio::test]
async fn a_persons_reply_in_a_thread_is_not_counted_or_pushed_for_the_other_members() {
    let t = room(true).await;
    let root = t.line_from(&t.sam, "a root", None).await;
    settle().await;
    let tom = t.tom.as_ref().unwrap();
    let (unread, pushes) = (t.unread_of(tom).await, t.pushes_to("tom-phone"));
    t.line_from(&t.sam, "a reply", Some(&root)).await;
    settle().await;
    assert_eq!((t.unread_of(tom).await, t.pushes_to("tom-phone")), (unread, pushes));
}
