//! The send record against a real hub and a scripted agent: a host stopped between `sent` and the write, or between the
//! save of `sending` and the first sign, shows the message with a retry and prompts the engine at most once.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::api::devices::Caller;
use crate::hub::Hub;
use crate::store::{BotConfig, EntryKind, Lane, Store, now_ms};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// A host with one kith agent `a` (a stand-in kernel, the scripted fixture agent), not started yet: the test leaves what a dead
/// host would have, then starts it.
struct Rig {
    _one: tokio::sync::MutexGuard<'static, ()>,
    store: Option<Store>,
    hub: Option<Arc<Hub>>,
    dir: PathBuf,
}

impl Rig {
    fn new() -> Self {
        let one = loop {
            match crate::remote::account::ONE_AT_A_TIME.try_lock() {
                Ok(guard) => break guard,
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        };
        *crate::agent::hq::TEST_KERNEL_BIN.lock().unwrap() =
            Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/kernel_agents.py"));
        let dir = std::env::temp_dir().join(format!("kith-sendrec-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("a")).unwrap();
        let store = Store::open(&dir.join("test.db")).unwrap();
        let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/team_agent.py");
        let name = format!("{}.a", dir.file_name().unwrap().to_string_lossy());
        let cfg: BotConfig = serde_json::from_value(json!({
            "id": "a", "name": "a", "backend": "fixture", "cwd": dir.join("a"), "tasks": false, "hqAgent": name,
            "command": crate::shell::python(&agent), "notify": false,
        }))
        .unwrap();
        store.save_bot(&cfg).unwrap();
        Self { _one: one, store: Some(store), hub: None, dir }
    }

    fn store(&self) -> &Store {
        self.hub.as_ref().map_or_else(|| self.store.as_ref().unwrap(), |h| &h.store)
    }

    /// What a dead host left: a message the person sent, marked `sent`, and a send record in `step`.
    fn cut_off(&self, step: &str, pid: Option<u32>) -> String {
        let start = pid.and_then(crate::terminal::proc_start);
        self.cut_off_started(step, pid, start.as_deref())
    }

    /// [`Self::cut_off`] with the engine process's start time as the record says it.
    fn cut_off_started(&self, step: &str, pid: Option<u32>, pid_start: Option<&str>) -> String {
        let lane = Lane::main("a");
        let data = json!({"text": "please do the thing", "status": "sent", "attachments": []});
        let id = {
            let hub_less = self.store();
            hub_less.insert_entry(&lane, EntryKind::User, 1, &data).unwrap().id
        };
        let record = json!({"step": step, "chat": "a", "thread": null, "turn": 1, "session": null, "pid": pid,
            "pid_start": pid_start, "entries": [id], "at": now_ms()});
        self.store().kv_set("sendrec.turn.a", &record.to_string()).unwrap();
        self.store().kv_set("turn.inflight.a", &now_ms().to_string()).unwrap();
        id
    }

    fn start(&mut self) -> Arc<Hub> {
        let store = self.store.take().unwrap();
        let hub = Hub::new(
            store,
            "test-host".into(),
            crate::remote::identity::Identity::load_or_create(&self.dir).unwrap(),
            "test-token".into(),
            19223,
        );
        hub.start().unwrap();
        self.hub = Some(hub.clone());
        hub
    }

    fn prompts(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.join("a/prompts.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str::<String>(l).unwrap())
            .collect()
    }

    async fn until(&self, what: &str, mut ok: impl FnMut() -> bool) {
        tokio::time::timeout(Duration::from_secs(20), async {
            while !ok() {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("never: {what}"));
    }

    async fn shutdown(mut self) {
        if let Some(hub) = self.hub.take() {
            hub.shutdown().await;
        }
        let _ = std::fs::remove_dir_all(&self.dir);
        *crate::agent::hq::TEST_KERNEL_BIN.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
}

fn entry_of(hub: &Hub, id: &str) -> Value {
    serde_json::to_value(hub.store.entry(id).unwrap().data).unwrap()
}

#[tokio::test]
async fn a_host_stopped_between_sent_and_the_write_shows_the_message_not_sent_and_prompts_nobody() {
    let mut rig = Rig::new();
    let id = rig.cut_off("starting", None);
    let hub = rig.start();
    let e = entry_of(&hub, &id);
    assert_eq!(e["status"], "failed", "a status every app knows");
    assert_eq!(e["send"], json!({"state": "notSent", "text": "This wasn't sent", "group": id}));
    assert_eq!(hub.store.kv_get("sendrec.turn.a"), None, "the live record became the held one");
    assert!(hub.store.kv_get(&format!("sendrec.held.{id}")).is_some());
    assert_eq!(
        hub.store.kv_get("turn.inflight.a").as_deref(),
        Some(""),
        "no hidden resume on top of the person's choice"
    );
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(rig.prompts(), Vec::<String>::new(), "nothing is resent by itself");
    rig.shutdown().await;
}

#[tokio::test]
async fn a_host_stopped_between_the_sending_save_and_the_first_sign_says_it_may_not_have_been_sent() {
    let mut rig = Rig::new();
    let id = rig.cut_off("sending", None);
    let hub = rig.start();
    let e = entry_of(&hub, &id);
    assert_eq!(e["status"], "failed");
    assert_eq!(e["send"]["state"], "maybeSent");
    assert_eq!(e["send"]["text"], "This may not have been sent");
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(rig.prompts(), Vec::<String>::new(), "no second prompt on an engine that may have the first");
    rig.shutdown().await;
}

#[tokio::test]
async fn a_host_stopped_after_the_first_sign_resumes_as_it_always_did() {
    let mut rig = Rig::new();
    let id = rig.cut_off("received", None);
    let mut record: Value = serde_json::from_str(&rig.store().kv_get("sendrec.turn.a").unwrap()).unwrap();
    record["session"] = "session".into();
    rig.store().kv_set("sendrec.turn.a", &record.to_string()).unwrap();
    rig.store().set_session("a", Some("session")).unwrap();
    let hub = rig.start();
    let e = entry_of(&hub, &id);
    assert_eq!((e["status"].as_str(), e["send"].is_null()), (Some("sent"), true), "the message is left alone");
    rig.until("the resume ends", || hub.store.kv_get("sendrec.turn.a").is_none()).await;
    let e = entry_of(&hub, &id);
    assert_eq!((e["status"].as_str(), e["send"].is_null()), (Some("sent"), true), "answered: no mark");
    assert!(hub.store.kv_get(&format!("sendrec.held.{id}")).is_none());
    rig.shutdown().await;
}

#[tokio::test]
async fn a_retry_sends_the_message_as_one_new_turn_and_two_retries_at_once_make_one() {
    let mut rig = Rig::new();
    let id = rig.cut_off("sending", None);
    let hub = rig.start();
    let call = || {
        let hub = hub.clone();
        let body = json!({"botId": "a", "entryId": id});
        async move { crate::api::dispatch(&hub, &Caller::Local, "retrySend", body).await }
    };
    let (one, two) = tokio::join!(call(), call());
    one.unwrap();
    two.unwrap();
    rig.until("the retried message is answered", || {
        hub.store.messages_after(&Lane::main("a"), 0, 50).unwrap().iter().any(|e| e.kind == "agent")
    })
    .await;
    let prompts = rig.prompts();
    assert_eq!(prompts.iter().filter(|p| p.contains("please do the thing")).count(), 1, "{prompts:?}");
    let e = entry_of(&hub, &id);
    assert!(e["send"].is_null(), "no longer shown as lost: {e}");
    // A retry after the engine answered is a no-op, not a third prompt.
    call().await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(rig.prompts().len(), prompts.len());
    rig.shutdown().await;
}

#[tokio::test]
async fn a_retry_waits_until_the_old_engine_process_is_gone() {
    let mut rig = Rig::new();
    let mut old = std::process::Command::new("sleep").arg("2").spawn().unwrap();
    let id = rig.cut_off("sending", Some(old.id()));
    let hub = rig.start();
    let started = std::time::Instant::now();
    let h = hub.clone();
    let body = json!({"botId": "a", "entryId": id});
    let task = tokio::spawn(async move { crate::api::dispatch(&h, &Caller::Local, "retrySend", body).await });
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(entry_of(&hub, &id)["status"], "failed", "still waiting for the old engine");
    assert!(!task.is_finished());
    // Reaped here (the test is the old engine's parent), as a dead process is.
    let _ = old.wait();
    task.await.unwrap().unwrap();
    assert!(started.elapsed() >= Duration::from_secs(1), "it did wait");
    rig.until("the message is queued again", || entry_of(&hub, &id)["status"] != "failed").await;
    rig.shutdown().await;
}

#[tokio::test]
async fn a_record_follows_a_live_turn_and_goes_with_its_end() {
    let mut rig = Rig::new();
    let hub = rig.start();
    let sent = crate::api::dispatch(
        &hub,
        &Caller::Local,
        "send",
        json!({"botId": "a", "text": "BLOCK hold on", "clientNonce": "n1"}),
    )
    .await
    .unwrap();
    let id = sent["entry"]["id"].as_str().unwrap().to_owned();
    let step = || {
        hub.store
            .kv_get("sendrec.turn.a")
            .and_then(|v| serde_json::from_str::<Value>(&v).ok())
            .map(|r| (r["step"].as_str().unwrap().to_owned(), r["entries"].clone()))
    };
    // The agent has the prompt (it logged it) but has said nothing yet: written, no sign.
    rig.until("the agent has the prompt", || !rig.prompts().is_empty()).await;
    assert_eq!(step(), Some(("sending".into(), json!([id]))));
    assert_eq!(entry_of(&hub, &id)["status"], "sent");
    std::fs::write(rig.dir.join("a/release"), "").unwrap();
    rig.until("the turn ends", || step().is_none()).await;
    rig.shutdown().await;
}

#[tokio::test]
async fn the_engine_asking_for_permission_is_the_first_sign() {
    let mut rig = Rig::new();
    let hub = rig.start();
    crate::api::dispatch(
        &hub,
        &Caller::Local,
        "send",
        json!({"botId": "a", "text": "PERMISSION BLOCK", "clientNonce": "n2"}),
    )
    .await
    .unwrap();
    rig.until("the record says received", || {
        hub.store.kv_get("sendrec.turn.a").is_some_and(|v| v.contains("\"received\""))
    })
    .await;
    std::fs::write(rig.dir.join("a/release"), "").unwrap();
    rig.shutdown().await;
}

#[tokio::test]
async fn a_routine_cut_off_before_its_prompt_was_written_is_lost_and_one_that_may_have_been_written_resumes() {
    // The last two are a follow-up's: nothing to mark, so it keeps its running mark and the resume says what became of it.
    for (step, routine, lost, inflight) in [
        ("starting", true, true, Some("")),
        ("sending", true, false, None),
        ("starting", false, false, None),
        ("sending", false, false, None),
    ] {
        let mut rig = Rig::new();
        let record = json!({"step": step, "chat": "a", "thread": null, "turn": 1, "session": null, "pid": null,
            "entries": [], "routine": routine, "at": now_ms()});
        rig.store().kv_set("sendrec.turn.a", &record.to_string()).unwrap();
        rig.store().kv_set("turn.inflight.a", "1").unwrap();
        // `recover` alone: the actor would read (and take) the lost mark on its start.
        crate::agent::bot::recover_sends(&Hub::new(
            rig.store.take().unwrap(),
            "test-host".into(),
            crate::remote::identity::Identity::load_or_create(&rig.dir).unwrap(),
            "test-token".into(),
            19224,
        ));
        let again = Store::open(&rig.dir.join("test.db")).unwrap();
        assert_eq!(again.kv_get("sendrec.lost.a").is_some(), lost, "{step}");
        assert_eq!(again.kv_get("sendrec.turn.a"), None, "{step}");
        assert_eq!(again.kv_get("turn.inflight.a").as_deref().filter(|v| v.is_empty()), inflight, "{step}");
        rig.store = Some(again);
        rig.shutdown().await;
    }
}

/// A retry whose request is dropped while it waits for the old engine changes nothing: the message is still held and a
/// later retry works (before this, the held record was taken first and a stop in the wait lost it).
#[tokio::test]
async fn a_retry_dropped_while_it_waits_leaves_the_message_held() {
    let mut rig = Rig::new();
    let mut old = std::process::Command::new("sleep").arg("3").spawn().unwrap();
    let id = rig.cut_off("sending", Some(old.id()));
    let hub = rig.start();
    let (h, body) = (hub.clone(), json!({"botId": "a", "entryId": id}));
    let task = tokio::spawn(async move { crate::api::dispatch(&h, &Caller::Local, "retrySend", body).await });
    tokio::time::sleep(Duration::from_millis(700)).await;
    task.abort();
    let _ = task.await;
    let e = entry_of(&hub, &id);
    assert_eq!((e["status"].as_str(), e["send"]["state"].as_str()), (Some("failed"), Some("maybeSent")));
    assert!(hub.store.kv_get(&format!("sendrec.held.{id}")).is_some(), "the held record is still there");
    let _ = old.wait();
    crate::api::dispatch(&hub, &Caller::Local, "retrySend", json!({"botId": "a", "entryId": id})).await.unwrap();
    rig.until("answered", || rig.prompts().iter().any(|p| p.contains("please do the thing"))).await;
    rig.shutdown().await;
}

/// A host that stops after a retry queued the message but before an actor took it: `expire_pending` fails queued messages
/// at start, and the message comes back as not sent with a retry that works.
#[tokio::test]
async fn a_host_stopped_after_a_retry_queued_the_message_shows_it_not_sent_with_a_retry() {
    let mut rig = Rig::new();
    let id = rig.cut_off("starting", None);
    // What the retry's one write left: the message queued, no held record, a pending one.
    let mut data = rig.store().entry(&id).unwrap().data;
    data["status"] = "queued".into();
    rig.store().update_entry(&id, &data).unwrap();
    let pending = rig.store().kv_get("sendrec.turn.a").unwrap();
    rig.store().kv_delete("sendrec.turn.a").unwrap();
    rig.store().kv_set("turn.inflight.a", "").unwrap();
    rig.store().kv_set(&format!("sendrec.pending.{id}"), &pending).unwrap();
    let hub = rig.start();
    let e = entry_of(&hub, &id);
    assert_eq!((e["status"].as_str(), e["send"]["state"].as_str()), (Some("failed"), Some("notSent")), "{e}");
    assert!(hub.store.kv_get(&format!("sendrec.held.{id}")).is_some());
    assert!(hub.store.kv_get(&format!("sendrec.pending.{id}")).is_none());
    crate::api::dispatch(&hub, &Caller::Local, "retrySend", json!({"botId": "a", "entryId": id})).await.unwrap();
    rig.until("answered", || rig.prompts().iter().any(|p| p.contains("please do the thing"))).await;
    rig.shutdown().await;
}

/// What a retry's one write leaves when the host stops before an actor takes it: `ids` queued, one pending record.
fn leave_pending(rig: &Rig, ids: &[String]) {
    let rec = rig.store().kv_get("sendrec.turn.a").unwrap();
    let mut rec: Value = serde_json::from_str(&rec).unwrap();
    rec["entries"] = json!(ids);
    rig.store().kv_delete("sendrec.turn.a").unwrap();
    rig.store().kv_set("turn.inflight.a", "").unwrap();
    rig.store().kv_set(&format!("sendrec.pending.{}", ids[0]), &rec.to_string()).unwrap();
    for id in ids {
        let mut data = rig.store().entry(id).unwrap().data;
        data["status"] = "queued".into();
        rig.store().update_entry(id, &data).unwrap();
    }
}

/// A message cancelled while its retry waited stays cancelled after a restart: no record, no retry.
#[tokio::test]
async fn a_message_cancelled_while_its_retry_waited_stays_cancelled_after_a_restart() {
    let mut rig = Rig::new();
    let id = rig.cut_off("starting", None);
    leave_pending(&rig, std::slice::from_ref(&id));
    let mut data = rig.store().entry(&id).unwrap().data;
    data["status"] = "cancelled".into();
    rig.store().update_entry(&id, &data).unwrap();
    let hub = rig.start();
    let e = entry_of(&hub, &id);
    assert_eq!(e["status"], "cancelled", "{e}");
    assert!(e["send"].is_null(), "no retry is offered: {e}");
    assert!(hub.store.kv_get(&format!("sendrec.pending.{id}")).is_none());
    assert!(hub.store.kv_get(&format!("sendrec.held.{id}")).is_none());
    rig.shutdown().await;
}

/// Of a retried group with one message cancelled, only the other comes back, and its retry works.
#[tokio::test]
async fn of_a_retried_group_with_one_cancelled_only_the_other_comes_back() {
    let mut rig = Rig::new();
    let first = rig.cut_off("starting", None);
    let data = json!({"text": "second part", "status": "sent", "attachments": []});
    let second = rig.store().insert_entry(&Lane::main("a"), EntryKind::User, 2, &data).unwrap().id;
    leave_pending(&rig, &[first.clone(), second.clone()]);
    let mut data = rig.store().entry(&first).unwrap().data;
    data["status"] = "cancelled".into();
    rig.store().update_entry(&first, &data).unwrap();
    let hub = rig.start();
    let a = entry_of(&hub, &first);
    assert_eq!(a["status"], "cancelled", "{a}");
    assert!(a["send"].is_null(), "{a}");
    let b = entry_of(&hub, &second);
    assert_eq!((b["status"].as_str(), b["send"]["state"].as_str()), (Some("failed"), Some("notSent")), "{b}");
    assert_eq!(b["send"]["group"], second.as_str());
    assert!(hub.store.kv_get(&format!("sendrec.held.{second}")).is_some());
    assert!(hub.store.kv_get(&format!("sendrec.pending.{first}")).is_none());
    crate::api::dispatch(&hub, &Caller::Local, "retrySend", json!({"botId": "a", "entryId": second})).await.unwrap();
    rig.until("answered", || rig.prompts().iter().any(|p| p.contains("second part"))).await;
    assert!(!rig.prompts().iter().any(|p| p.contains("please do the thing")), "the cancelled one is not sent");
    rig.shutdown().await;
}

/// A pid that is another process now (a reboot reused it) must not block a retry; one that is the engine does.
#[tokio::test]
async fn only_a_pid_that_began_when_the_record_says_blocks_a_retry() {
    let mut old = std::process::Command::new("sleep").arg("5").spawn().unwrap();
    let real = crate::terminal::proc_start(old.id());
    assert!(real.is_some(), "the start time of a live process can be read");
    let mut rec = super::sendrec::SendRec {
        step: super::sendrec::Step::Sending,
        chat: "a".into(),
        thread: None,
        turn: 1,
        session: None,
        pid: Some(old.id()),
        pid_start: real.clone(),
        entries: vec![],
        routine: false,
        resume_turn: None,
        at: 0,
    };
    assert!(super::sendrec::old_engine_runs(&rec), "the same process");
    rec.pid_start = Some("another time".into());
    assert!(!super::sendrec::old_engine_runs(&rec), "a live pid that began at another time is not the engine");
    rec.pid_start = None;
    assert!(!super::sendrec::old_engine_runs(&rec), "an older record with no start time never blocks");
    let _ = old.kill();
    let _ = old.wait();
}

#[path = "unfinished_tests.rs"]
mod unfinished;
