//! An approval card nobody answers, on a real actor: a kith agent (a stand-in kernel, `tests/fixtures/kernel_agents.py`)
//! whose ACP agent is a fixture (`tests/fixtures/expiry_agent.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::Cmd;
use crate::api::devices::Caller;
use crate::cards::Outcome;
use crate::hub::{BotStatus, Hub};
use crate::store::{BotConfig, Card, CardState, Lane, NewCard, Opened, Store, now_ms};
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const NOTICE: &str = "Nobody answered this request in time, so it was turned down. Ask again if you still need it.";

struct Rig {
    hub: Arc<Hub>,
    /// The bot's folder, where its agent process runs.
    home: PathBuf,
    dir: PathBuf,
    /// The stand-in kernel is the process's one (`hq::TEST_KERNEL_BIN`): held for the test.
    _one: tokio::sync::MutexGuard<'static, ()>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        drop(self.hub.send_cmd("bot", Cmd::Shutdown));
        drop(std::fs::remove_dir_all(&self.dir));
    }
}

impl Rig {
    fn new() -> Self {
        let rig = Self::cold();
        rig.hub.start().unwrap();
        rig
    }

    /// A hub that has not started: no actor runs.
    fn cold() -> Self {
        // Another test may hold the kernel (each test has its own runtime, so waiting on this thread is fine).
        let one = loop {
            match crate::remote::account::ONE_AT_A_TIME.try_lock() {
                Ok(guard) => break guard,
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        };
        *crate::agent::hq::TEST_KERNEL_BIN.lock().unwrap() =
            Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/kernel_agents.py"));
        let dir = std::env::temp_dir().join(format!("kith-expiry-{}", uuid::Uuid::new_v4()));
        let home = dir.join("bot");
        std::fs::create_dir_all(&home).unwrap();
        let store = Store::open(&dir.join("test.db")).unwrap();
        let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/expiry_agent.py");
        // The stand-in kernel puts an agent named `<test folder>.bot` in `<tmp>/<test folder>/bot`.
        let name = format!("{}.bot", dir.file_name().unwrap().to_string_lossy());
        let cfg: BotConfig = serde_json::from_value(json!({
            "id": "bot", "name": "bot", "backend": "fixture", "cwd": home, "tasks": false, "hqAgent": name,
            "command": crate::shell::python(&agent), "notify": false,
        }))
        .unwrap();
        store.save_bot(&cfg).unwrap();
        let identity = crate::remote::identity::Identity::load_or_create(&dir).unwrap();
        let hub = Hub::new(store, "expiry-test".into(), identity, "test-token".into(), 19224);
        Self { hub, home, dir, _one: one }
    }

    async fn send(&self, text: &str) {
        crate::api::dispatch(&self.hub, &Caller::Local, "send", json!({"botId": "bot", "text": text})).await.unwrap();
    }

    async fn until(&self, what: &str, ok: impl Fn(&Self) -> bool) {
        for _ in 0..600 {
            if ok(self) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("timed out waiting for {what}: {:?}", self.texts());
    }

    fn texts(&self) -> Vec<String> {
        let entries = self.hub.store.history("bot", i64::MAX, 100).unwrap();
        entries.iter().filter_map(|e| e.data["text"].as_str().map(str::to_owned)).collect()
    }

    fn said(&self, what: &str) -> bool {
        self.texts().iter().any(|t| t.contains(what))
    }

    fn notices(&self) -> usize {
        self.texts().iter().filter(|t| *t == NOTICE).count()
    }

    fn card(&self) -> Card {
        self.hub.store.cards_open(None).pop().expect("an open card")
    }

    fn state(&self, card: &Card) -> CardState {
        self.hub.store.card(&card.id).unwrap().state
    }

    fn status(&self, card: &Card) -> String {
        let entry = self.hub.store.entry(card.entry_id.as_ref().unwrap()).unwrap();
        entry.data["status"].as_str().unwrap().to_owned()
    }

    /// The agent has asked, and the host has shown the card.
    async fn asked(&self, text: &str) -> Card {
        self.send(text).await;
        self.until("the request", |r| r.said("asked.") && !r.hub.store.cards_open(None).is_empty()).await;
        self.card()
    }

    fn tap(&self, card: &Card, option: &str) -> Outcome {
        crate::cards::answer(&self.hub, card.entry_id.as_ref().unwrap(), Some(option), None).unwrap()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sweep_turns_down_a_live_request_and_the_turn_goes_on() {
    let r = Rig::new();
    let card = r.asked("ONE").await;
    r.send("PLAIN").await;
    crate::cards::expire(&r.hub, i64::MAX);
    r.until("the queued message", |r| r.said("plain reply")).await;
    assert!(r.said("heard no"), "{:?}", r.texts());
    assert_eq!((r.status(&card).as_str(), r.state(&card)), ("expired", CardState::Expired));
    assert_ne!(r.hub.bot_runtime("bot").status, BotStatus::NeedsInput);
    // A second sweep and a late tap change nothing.
    crate::cards::expire(&r.hub, i64::MAX);
    assert_eq!(r.tap(&card, "allow"), Outcome::Closed);
    assert_eq!(r.notices(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tap_after_the_deadline_turns_the_request_down() {
    let r = Rig::new();
    let card = r.asked("ONE").await;
    r.hub.store.card_lapse(&card.id);
    assert_eq!(r.tap(&card, "allow"), Outcome::Closed);
    r.until("the reply", |r| r.said("heard no")).await;
    crate::cards::expire(&r.hub, i64::MAX);
    assert_eq!((r.status(&card).as_str(), r.notices()), ("expired", 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_request_joined_to_the_card_is_answered() {
    let r = Rig::new();
    let card = r.asked("TWIN").await;
    crate::cards::expire(&r.hub, i64::MAX);
    r.until("the reply", |r| r.said("heard no,no")).await;
    assert_eq!((r.status(&card).as_str(), r.notices()), ("expired", 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_with_no_reject_option_is_cancelled() {
    let r = Rig::new();
    let card = r.asked("BARE").await;
    crate::cards::expire(&r.hub, i64::MAX);
    r.until("the reply", |r| r.said("heard cancelled")).await;
    assert_eq!((r.status(&card).as_str(), r.notices()), ("expired", 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_same_ask_after_the_deadline_turns_the_old_request_down() {
    let r = Rig::new();
    let old = r.asked("AGAIN").await;
    r.hub.store.card_lapse(&old.id);
    std::fs::write(r.home.join("again"), "").unwrap();
    r.until("the old request's notice", |r| r.notices() == 1).await;
    let new = r.card();
    assert_ne!(new.id, old.id);
    assert_eq!((r.status(&old).as_str(), r.status(&new).as_str()), ("expired", "pending"));
    crate::cards::expire(&r.hub, i64::MAX);
    r.until("the reply", |r| r.said("heard no,no")).await;
    assert_eq!(r.notices(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_yes_on_its_way_is_not_turned_into_a_no() {
    // `answer` records the card and then writes the entry: the sweep may come after both, or in between.
    for entry_written in [true, false] {
        let r = Rig::new();
        let card = r.asked("ONE").await;
        let entry_id = card.entry_id.clone().unwrap();
        // Approved and not yet spent, which the sweep returns past the deadline.
        r.hub.store.card_answer(&card.id, true, "allow", "owner", None, now_ms(), false).unwrap();
        if entry_written {
            let mut data = r.hub.store.entry(&entry_id).unwrap().data;
            data["status"] = "answered".into();
            r.hub.set_entry(&entry_id, &data);
        }
        crate::cards::expire(&r.hub, i64::MAX);
        r.hub.send_cmd("bot", Cmd::Permission { entry_id, option_id: Some("allow".into()) }).unwrap();
        r.until("the reply", |r| r.said("heard allow")).await;
        assert_eq!(r.notices(), 0, "entry written: {entry_written}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_just_before_the_sweep_is_the_one_outcome() {
    let r = Rig::new();
    let card = r.asked("ONE").await;
    assert_eq!(r.tap(&card, "allow"), Outcome::Recorded { forward: true });
    crate::cards::expire(&r.hub, i64::MAX);
    let entry_id = card.entry_id.clone().unwrap();
    r.hub.send_cmd("bot", Cmd::Permission { entry_id, option_id: Some("allow".into()) }).unwrap();
    r.until("the reply", |r| r.said("heard allow")).await;
    assert_eq!((r.status(&card).as_str(), r.notices()), ("answered", 0));
}

#[tokio::test]
async fn a_parked_card_expires_without_starting_an_actor() {
    let r = Rig::cold();
    let lane = Lane::main("bot");
    let entry = r
        .hub
        .add_entry(&lane, crate::store::EntryKind::Permission, 1, &json!({"status": "pending", "options": []}))
        .unwrap();
    let new = NewCard {
        session: "acp:bot:".into(),
        source: "acp",
        bot_id: Some("bot".into()),
        run_id: None,
        person: String::new(),
        agent: String::new(),
        answerable_by: None,
        in_grants: false,
        tool: "Bash".into(),
        input: "{}".into(),
        resource: "Bash:x".into(),
        shown: "x".into(),
        deadline: now_ms() + 60_000,
        reply_to: None,
        asked_by: None,
    };
    let Opened::New(card) = r.hub.store.card_open(&new, now_ms()).unwrap() else { panic!() };
    r.hub.store.card_live(&card.id, Some(&entry.id), None).unwrap();
    crate::cards::bot_exited(&r.hub, "bot");
    crate::cards::expire(&r.hub, i64::MAX);
    assert!(!r.hub.has_actor("bot"));
    let card = r.hub.store.card(&card.id).unwrap();
    assert_eq!((r.status(&card).as_str(), r.notices()), ("expired", 0));
}
