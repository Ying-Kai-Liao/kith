//! Who is told when somebody writes in a group with people (the owner, invited people, one agent): the unread count and
//! the phone push of everyone but the writer. Each test says what a chat app should do, so a failure is a gap. The
//! `control_` tests prove the same rig can raise a count and reach a phone, so that a missing one means something.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::Caller;
use super::dispatch;
use super::rig::Rig;
use crate::LockExt;
use crate::chat::room_people::FLAG;
use crate::remote::members::{self, Listed};
use crate::remote::push::{AlertKind, PUSHED, notify};
use crate::store::{ConvState, EntryKind, Lane};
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

    /// Fails unless `device` is pushed to for this room, waiting a little for a push sent off the call's own task.
    async fn expect_push(&self, device: &str) {
        for _ in 0..100 {
            if self.pushed().iter().any(|k| k == device) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("no push to {device}; pushed for this room: {:?}", self.pushed());
    }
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

#[tokio::test]
async fn case_4a_an_agents_reply_pushes_sams_phone() {
    let t = build(false, true).await;
    t.agent_replies().await;
    // The reply's alert has gone out once the owner's phone has it, so a missing one for Sam is not just late.
    t.expect_push("owner-phone").await;
    t.expect_push("sam-phone").await;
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

/// Passes trivially while a person's post counts for nobody and pushes to nobody; it is what a fix has to keep.
#[tokio::test]
async fn control_a_writer_gets_no_unread_or_push_for_their_own_post() {
    let t = room(false).await;
    let sam = t.unread_of(&t.sam).await;
    t.person_posts(&t.sam, "my own line").await;
    assert_eq!(t.unread_of(&t.sam).await, sam, "Sam's own post");
    assert!(!t.pushed().iter().any(|k| k == "sam-phone"), "{:?}", t.pushed());

    let owner = t.owner_unread();
    t.owner_posts("and mine").await;
    assert_eq!(t.owner_unread(), owner, "the owner's own post");
    // A new room, so this is not about the push Sam's post may have sent the owner.
    drop(t);
    let t = room(false).await;
    t.owner_posts("mine again").await;
    assert!(!t.pushed().iter().any(|k| k == "owner-phone"), "{:?}", t.pushed());
}
