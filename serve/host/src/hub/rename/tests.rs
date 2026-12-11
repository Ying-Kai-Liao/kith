//! The host follows a rename the way the sync runs it: records first, then the roster (design 2026-12-01-agent-rename).

#![allow(clippy::unwrap_used)]

use super::*;
use crate::remote::identity::Identity;
use crate::store::{BotRow, EntryKind, Lane, Store};

const OWNER_OLD: &str = "c8c53b7b";
const TOMMY_OLD: &str = "25a266bc";
const OWNER_FRESH: &str = "5ca4abbe";
const VERALYN: &str = "a43b056f";
const GROUP: &str = "c88e2d4a";

fn hub() -> (Arc<Hub>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("kith-hq-rename-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(Path::new(":memory:")).unwrap();
    let hub = Hub::new(store, "rename-test".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
    (hub, dir)
}

fn agent(dir: &Path, name: &str) -> HqAgent {
    let home = dir.join(name);
    std::fs::create_dir_all(&home).unwrap();
    HqAgent {
        name: name.into(),
        home: home.to_string_lossy().into_owned(),
        harness: Some(crate::agent::hq::Harness::Claude),
        ..HqAgent::default()
    }
}

fn bot(hub: &Hub, id: &str, agent: Option<&str>, person: Option<&str>, extra: &Value, dir: &Path) {
    let mut v = json!({"id": id, "name": agent.unwrap_or(id), "backend": "claude", "cwd": dir.join(agent.unwrap_or("x")),
        "createdAt": 1, "tasks": true});
    if let Some(a) = agent {
        v["hqAgent"] = a.into();
    }
    if let Some(p) = person {
        v["person"] = p.into();
    }
    for (k, x) in extra.as_object().unwrap() {
        v[k] = x.clone();
    }
    hub.store.save_bot(&serde_json::from_value(v).unwrap()).unwrap();
}

/// Kai's Mac: the owner's and tommy's bots on the dead name, the fresh owner bot and veralyn's on the new one, a group.
fn kai(hub: &Hub, dir: &Path) {
    bot(hub, OWNER_OLD, Some("ask-kai"), None, &json!({"hidden": true}), dir);
    bot(hub, TOMMY_OLD, Some("ask-kai"), Some("tommy"), &json!({"createdAt": 2}), dir);
    bot(hub, OWNER_FRESH, Some("whos-kai"), None, &json!({"createdAt": 3}), dir);
    bot(hub, VERALYN, Some("whos-kai"), Some("veralyn"), &json!({"createdAt": 4}), dir);
    bot(hub, GROUP, None, None, &json!({"kind": "group", "name": "ask-kai", "members": [OWNER_OLD]}), dir);
    hub.store.kv_set(&super::super::hq::gone_key(OWNER_OLD), "1").unwrap();
    hub.store.kv_set(&super::super::hq::gone_key(TOMMY_OLD), "1").unwrap();
    for (bot, text) in [(OWNER_OLD, "old"), (OWNER_FRESH, "fresh")] {
        hub.store.insert_entry_at(&Lane::main(bot), EntryKind::User, 1, &json!({"text": text}), 10).unwrap();
    }
}

fn record(seq: i64, state: &str, hand_moved: bool) -> Value {
    json!({"seq": seq, "old": "ask-kai", "new": "whos-kai", "at": 1, "state": state, "steps": [], "handMoved": hand_moved})
}

fn live(hub: &Hub, agent: &str) -> Vec<BotRow> {
    hub.store
        .bots()
        .unwrap()
        .into_iter()
        .filter(|r| r.is_hq_live() && r.config.hq_agent.as_deref() == Some(agent))
        .collect()
}

#[tokio::test]
async fn a_moving_record_waits_and_a_done_one_moves_the_bots_before_the_roster_looks() {
    let (hub, dir) = hub();
    kai(&hub, &dir);
    let listed = [agent(&dir, "whos-kai")];

    let out = hub.follow_records(&[record(1, "moving", true)], &listed).await.unwrap();
    assert_eq!((out.applied.len(), out.waiting), (0, true));
    assert_eq!(hub.store.renames_seen(), 0);
    assert_eq!(live(&hub, "ask-kai").len(), 2, "nothing moved yet");

    let out = hub.follow_records(&[record(1, "done", true)], &listed).await.unwrap();
    assert_eq!(out.applied, [1]);
    // The folder follows: the owner's bot lives in the new home now.
    let owner = hub.store.bot(OWNER_OLD).unwrap().unwrap();
    assert_eq!(owner.config.hq_agent.as_deref(), Some("whos-kai"));
    assert!(!owner.config.hidden);

    // The roster sync that follows makes no second bot and hides none.
    let done = hub.apply_hq_agents(&listed).unwrap();
    assert!(done.created.is_empty() && done.hidden.is_empty(), "{done:?}");
    let mut ids: Vec<_> = live(&hub, "whos-kai").into_iter().map(|r| r.config.id).collect();
    ids.sort();
    let mut want: Vec<String> = [TOMMY_OLD, VERALYN, OWNER_OLD].map(String::from).to_vec();
    want.sort();
    assert_eq!(ids, want, "the owner's, tommy's and veralyn's, and no bot that was made fresh");
    // The same records again: nothing happens twice.
    let again = hub.follow_records(&[record(1, "done", true)], &listed).await.unwrap();
    assert!(again.applied.is_empty() && !again.waiting);
}

#[tokio::test]
async fn a_record_after_one_that_waits_is_not_applied_ahead_of_it() {
    let (hub, dir) = hub();
    kai(&hub, &dir);
    let other = json!({"seq": 2, "old": "x", "new": "y", "state": "done"});
    let out = hub.follow_records(&[other, record(1, "moving", false)], &[]).await.unwrap();
    assert_eq!((out.applied.len(), out.waiting), (0, true));
    assert_eq!(hub.store.renames_seen(), 0, "the cursor never passes a record that waits");
}

#[tokio::test]
async fn a_new_agent_with_the_old_name_gets_a_new_owner_bot_and_tommy_none() {
    let (hub, dir) = hub();
    kai(&hub, &dir);
    let listed = [agent(&dir, "whos-kai")];
    hub.follow_records(&[record(1, "done", true)], &listed).await.unwrap();

    let both = [agent(&dir, "whos-kai"), agent(&dir, "ask-kai")];
    let done = hub.apply_hq_agents(&both).unwrap();
    assert_eq!(done.created, ["ask-kai"]);
    let on_old_name = live(&hub, "ask-kai");
    assert_eq!(on_old_name.len(), 1, "one bot, the owner's");
    assert!(on_old_name[0].config.person.is_none());
    assert!(![OWNER_OLD, TOMMY_OLD, OWNER_FRESH, VERALYN].contains(&on_old_name[0].config.id.as_str()));
    assert!(
        hub.store
            .bots()
            .unwrap()
            .iter()
            .all(|r| r.config.person.as_deref() != Some("tommy") || r.config.hq_agent.as_deref() != Some("ask-kai"))
    );
}

#[tokio::test]
async fn the_apps_see_the_folded_bot_as_gone_and_the_owners_as_one_chat() {
    let (hub, dir) = hub();
    kai(&hub, &dir);
    hub.follow_records(&[record(1, "done", true)], &[agent(&dir, "whos-kai")]).await.unwrap();
    let rows = hub.bots_json(0).unwrap();
    let state = |id: &str| rows.iter().find(|b| b["id"] == id).unwrap().clone();
    assert_eq!(state(OWNER_FRESH)["deleted"], true, "never a second chat");
    assert_eq!(state(OWNER_FRESH)["mergedInto"], OWNER_OLD);
    assert_eq!(state(OWNER_OLD)["deleted"], false);
    assert_eq!(state(OWNER_OLD)["hqAgent"], "whos-kai");
    // An app can't bring it back.
    // (No actor runs in this rig, so the call may fail after it saved; the row is what counts.)
    drop(hub.update_bot(&json!({"id": OWNER_FRESH, "hidden": false, "mergedInto": null})));
    let folded = hub.store.bot(OWNER_FRESH).unwrap().unwrap();
    assert!(folded.config.hidden && folded.config.merged_into.as_deref() == Some(OWNER_OLD));
}

#[tokio::test]
async fn a_fresh_bot_busy_with_a_turn_holds_the_whole_rename_back() {
    let (hub, dir) = hub();
    kai(&hub, &dir);
    // The fresh bot is working in its main chat.
    hub.set_runtime(OWNER_FRESH, |rt| {
        rt.status = crate::hub::BotStatus::Working;
        rt.lane = Some(Lane::main(OWNER_FRESH));
    });
    let out = hub.follow_records(&[record(1, "done", true)], &[agent(&dir, "whos-kai")]).await.unwrap();
    assert!(out.waiting && out.applied.is_empty());
    assert_eq!(hub.store.renames_seen(), 0);
    assert_eq!(hub.store.bot(OWNER_OLD).unwrap().unwrap().config.hq_agent.as_deref(), Some("ask-kai"));
}

#[tokio::test]
async fn a_leftover_secret_card_being_written_holds_the_rename_back() {
    let (hub, dir) = hub();
    kai(&hub, &dir);
    let card = "c-hub-rename-secret";
    hub.store.exec_for_test(&format!(
        "INSERT INTO cards(id, session, source, approver, tool, input, agent, state, resource, created_at, deadline) \
         VALUES('{card}', 's-1', 'run', 'owner', '{}', '{{}}', 'whos-kai', 'pending', 'secret:github', 1000, 101000);",
        crate::cards::secret::TOOL
    ));
    let writing = crate::cards::secret::hold_for_test(card);
    let listed = [agent(&dir, "whos-kai")];
    let out = hub.follow_records(&[record(1, "done", false)], &listed).await.unwrap();
    assert!(out.waiting && out.applied.is_empty());
    assert_eq!(hub.store.card(card).unwrap().state, crate::store::CardState::Pending);
    drop(writing);
    let out = hub.follow_records(&[record(1, "done", false)], &listed).await.unwrap();
    assert_eq!((out.applied, out.waiting), (vec![1], false));
    assert_eq!(hub.store.card(card).unwrap().state, crate::store::CardState::Withdrawn);
}

#[tokio::test]
async fn an_unswitched_host_follows_the_records_the_core_answers() {
    let (hub, dir) = hub();
    kai(&hub, &dir);
    let listed = [agent(&dir, "whos-kai")];
    assert!(!crate::api::authority::switched(), "authority is still on kith-auth");
    TEST_RENAMES.with(|p| *p.borrow_mut() = Some(vec![record(1, "done", true)]));
    let out = hub.follow_renames(&listed).await.unwrap();
    TEST_RENAMES.with(|p| *p.borrow_mut() = None);
    assert_eq!(out.applied, [1]);
    assert_eq!(hub.store.bot(OWNER_OLD).unwrap().unwrap().config.hq_agent.as_deref(), Some("whos-kai"));
}
