//! A person's scheduled run that did not work is told to them once, in their own chat, in plain words.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::person_failures::{EVERY_MS, due, since, tell};
use super::{Hub, Value, json};
use crate::LockExt;
use crate::remote::identity::Identity;
use crate::remote::push::SENT;
use crate::store::{BotConfig, Store};
use std::path::PathBuf;
use std::sync::Arc;

struct Rig {
    hub: Arc<Hub>,
    dir: PathBuf,
    own: String,
    rt: tokio::runtime::Runtime,
}

fn rig() -> Rig {
    let dir = std::env::temp_dir().join(format!("kith-person-failures-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir.join("db")).unwrap();
    let own = uuid::Uuid::new_v4().to_string();
    let cfg: BotConfig = serde_json::from_value(json!({
        "id": own, "name": "Echo", "backend": "claude", "cwd": dir.to_string_lossy(), "hqAgent": "echo", "kind": "agent",
    }))
    .unwrap();
    store.save_bot(&cfg).unwrap();
    store.kv_set("test_access", "echo sam").unwrap();
    let hub = Hub::new(store, "t".into(), Identity::load_or_create(&dir).unwrap(), "t".into(), 0);
    Rig { hub, dir, own, rt: tokio::runtime::Runtime::new().unwrap() }
}

fn ended(turn: i64, job: &str, state: &str, interrupted: bool) -> Value {
    json!({"turn": turn, "agent": "echo", "person": "sam", "job": job, "share": null, "state": state,
           "interrupted": interrupted})
}

/// [`ended`] of a job asked under share `share`.
fn of_share(turn: i64, share: i64) -> Value {
    let mut t = ended(turn, &format!("p{share}.news"), "failed", false);
    t["share"] = json!(share);
    t
}

#[test]
fn a_run_of_an_ended_share_is_not_told_then_or_later() {
    // Sam may still use the agent in both: shared again, or shared with everyone. Only share 8 stands, then none.
    for standing in ["echo sam 8", ""] {
        let r = rig();
        r.hub.store.kv_set("test_share", standing).unwrap();
        told(&r, &r.hub, &[of_share(31, 7)]);
        assert_eq!(chats_of_sam(&r.hub), Vec::<String>::new(), "{standing}: no chat made");
        r.hub.store.kv_set("test_share", "echo sam 7").unwrap();
        told(&r, &r.hub, &[of_share(31, 7)]);
        assert_eq!(chats_of_sam(&r.hub), Vec::<String>::new(), "{standing}: not brought up later");
        assert_eq!(said(&r.hub, &r.own), []);
    }
}

#[test]
fn a_share_that_cant_be_asked_or_told_is_left_for_later() {
    let r = rig();
    r.hub.store.kv_set("test_share", "?").unwrap();
    let mut untold = of_share(41, 7);
    untold.as_object_mut().unwrap().remove("share");
    let mut broken = of_share(42, 7);
    broken["share"] = json!("7");
    let turns = [of_share(40, 7), untold, broken];
    told(&r, &r.hub, &turns);
    assert_eq!(chats_of_sam(&r.hub), Vec::<String>::new());
    for turn in 40..=42 {
        assert_eq!(r.hub.store.kv_get(&format!("schedule_failed.turn.{turn}")), None, "{turn}");
    }
    r.hub.store.kv_set("test_share", "echo sam 7").unwrap();
    told(&r, &r.hub, &turns);
    told(&r, &r.hub, &turns);
    let chat = chats_of_sam(&r.hub)[0].clone();
    let got = said(&r.hub, &chat);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "schedule-failed-40");
}

fn told(r: &Rig, hub: &Hub, turns: &[Value]) {
    let _on = r.rt.enter();
    tell(hub, turns);
}

fn chats_of_sam(hub: &Hub) -> Vec<String> {
    hub.store
        .bots()
        .unwrap()
        .into_iter()
        .filter(|b| !b.deleted && b.config.person.as_deref() == Some("sam"))
        .map(|b| b.config.id)
        .collect()
}

fn said(hub: &Hub, chat: &str) -> Vec<(String, String, String)> {
    let mut all = hub.store.history(chat, i64::MAX, 100).unwrap();
    all.sort_by_key(|e| e.seq);
    all.into_iter().map(|e| (e.id, e.kind, e.data["text"].as_str().unwrap_or_default().to_owned())).collect()
}

/// How often a push was asked for with this body.
fn pushes(body: &str) -> usize {
    SENT.locked().iter().filter(|s| s.ends_with(&format!("\n{body}"))).count()
}

#[test]
fn each_way_a_run_did_not_work_is_one_plain_entry_and_one_push() {
    let r = rig();
    let job = format!("news-{}", uuid::Uuid::new_v4().simple());
    let turns = [
        ended(1, &job, "failed", false),
        ended(2, &job, "cancelled", true),
        ended(3, &job, "cancelled", false),
        ended(4, &job, "expired", false),
    ];
    told(&r, &r.hub, &turns);
    told(&r, &r.hub, &turns);

    let chats = chats_of_sam(&r.hub);
    assert_eq!(chats.len(), 1);
    let got = said(&r.hub, &chats[0]);
    let name = crate::rich_card::job_name(&job);
    let want = [
        ("schedule-failed-1", format!("{name} ran into a problem and didn't finish.")),
        ("schedule-failed-2", format!("{name} was interrupted and didn't finish.")),
        ("schedule-failed-3", format!("{name} didn't run this time.")),
        ("schedule-failed-4", format!("{name} didn't run this time.")),
    ];
    assert_eq!(got.len(), want.len(), "{got:?}");
    for ((id, kind, text), (want_id, want_text)) in got.iter().zip(&want) {
        assert_eq!((id.as_str(), kind.as_str(), text), (*want_id, "notice", want_text));
    }
    assert_eq!(pushes(&want[0].1), 1);
    assert_eq!(said(&r.hub, &r.own), [], "nothing for the owner");
    assert_eq!(r.hub.store.posts_page(None, 10).unwrap().len(), 0, "nor the Feed");
}

#[test]
fn a_persons_routine_is_named_as_they_named_it() {
    let r = rig();
    let name = format!("check-{}", uuid::Uuid::new_v4().simple());
    told(&r, &r.hub, &[ended(21, &format!("p12.{name}"), "expired", false)]);
    let chat = chats_of_sam(&r.hub)[0].clone();
    let want = format!("{} didn't run this time.", crate::rich_card::job_name(&name));
    assert_eq!(said(&r.hub, &chat)[0].2, want);
    assert_eq!(pushes(&want), 1);
}

#[test]
fn a_restart_between_the_runs_end_and_the_notice_loses_none_and_doubles_none() {
    let r = rig();
    // The first pass of this code, before the run ends.
    let first = since(&r.hub, 1_000_000);
    let reopen = || {
        Hub::new(
            Store::open(&r.dir.join("db")).unwrap(),
            "t".into(),
            Identity::load_or_create(&r.dir).unwrap(),
            "t".into(),
            0,
        )
    };
    let hub = reopen();
    assert_eq!(since(&hub, 5_000_000), first, "a turn that ended while the host was down is still read");
    let job = format!("weekly-{}", uuid::Uuid::new_v4().simple());
    let turns = [ended(9, &job, "failed", false)];
    told(&r, &hub, &turns);
    let hub = reopen();
    told(&r, &hub, &turns);
    let chat = chats_of_sam(&hub)[0].clone();
    assert_eq!(said(&hub, &chat).len(), 1);
    assert_eq!(pushes(&format!("{} ran into a problem and didn't finish.", crate::rich_card::job_name(&job))), 1);
}

#[test]
fn turns_that_ended_before_the_host_first_looked_or_long_ago_are_not_read() {
    let r = rig();
    let day = 24 * 3600 * 1000;
    assert_eq!(since(&r.hub, 100 * day), 100 * day, "nothing from before the upgrade");
    assert_eq!(since(&r.hub, 101 * day), 100 * day);
    assert_eq!(since(&r.hub, 130 * day), 123 * day, "and never more than a week back");
}

#[test]
fn a_share_that_is_gone_is_told_nothing_then_or_later() {
    let r = rig();
    r.hub.store.kv_set("test_access", "").unwrap();
    let turns = [ended(5, "news", "failed", false)];
    told(&r, &r.hub, &turns);
    assert_eq!(chats_of_sam(&r.hub), Vec::<String>::new());
    // Shared again: the old run is not brought up.
    r.hub.store.kv_set("test_access", "echo sam").unwrap();
    told(&r, &r.hub, &turns);
    assert_eq!(chats_of_sam(&r.hub), Vec::<String>::new());
    assert_eq!(said(&r.hub, &r.own), []);
}

#[test]
fn the_ended_runs_are_read_at_the_first_pull_and_then_at_most_every_half_minute() {
    let mut last = None;
    assert!(due(&mut last, 1_000_000), "the first pull after a start");
    assert!(!due(&mut last, 1_002_000));
    assert!(!due(&mut last, 1_000_000 + EVERY_MS - 1));
    assert!(due(&mut last, 1_000_000 + EVERY_MS));
    assert!(!due(&mut last, 1_000_000 + EVERY_MS + 2_000), "counted from the last read");
    assert!(due(&mut last, 500), "a clock set back does not stop it");
    assert_eq!(EVERY_MS, 30_000);
}
