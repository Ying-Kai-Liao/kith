//! Work items on the owner's send (designs/2026-11-29-work-topics): the routing choice, the topic id on entries, the turn
//! that carries it, and an invited person who can never set one.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::Caller;
use super::dispatch;
use super::rig::Rig;
use crate::remote::members::{self, Listed};
use crate::store::{BotConfig, EntryKind, Lane};
use serde_json::{Value, json};

async fn call(r: &Rig, caller: &Caller, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, caller, method, b).await
}

async fn send(r: &Rig, bot: &str, extra: Value) -> anyhow::Result<Value> {
    let mut b = json!({"botId": bot, "text": "hi"});
    for (k, v) in extra.as_object().unwrap() {
        b[k] = v.clone();
    }
    call(r, &Caller::Local, "send", b).await
}

/// An owner's bot of `agent` that works in project `project`.
fn bot_in(r: &Rig, agent: &str, project: Option<&str>) -> String {
    let cfg: BotConfig = serde_json::from_value(json!({
        "id": "", "name": agent, "backend": "claude", "cwd": r.dir.to_string_lossy(),
        "hqAgent": agent, "permission": "default", "tasks": false, "connectors": [], "skills": [],
        "project": project,
    }))
    .unwrap();
    r.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned()
}

fn topic_of(r: &Rig, entry: &Value) -> Option<String> {
    r.hub.store.entry(entry["entry"]["id"].as_str().unwrap()).unwrap().topic_id
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_message_with_no_topic_is_plain_chat() {
    let r = Rig::new().await;
    let bot = bot_in(&r, "house", None);
    let sent = send(&r, &bot, json!({})).await.unwrap();
    assert_eq!(topic_of(&r, &sent), None);
    assert!(sent["entry"].get("topicId").is_none(), "omitted when null");
    let nulled = send(&r, &bot, json!({"topic": null})).await.unwrap();
    assert_eq!(topic_of(&r, &nulled), None);
    assert!(r.hub.store.current_topic(&bot).is_none());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_new_topic_makes_the_item_with_the_agent_in_it_and_the_agents_project() {
    let r = Rig::new().await;
    let bot = bot_in(&r, "house", Some("site"));
    let sent = send(&r, &bot, json!({"topic": {"new": "  Order sync  "}})).await.unwrap();
    let id = topic_of(&r, &sent).expect("the message carries the new item");
    assert_eq!(sent["entry"]["topicId"], id.as_str());
    let item = r.hub.store.work_item(&id).unwrap();
    assert_eq!((item.title.as_str(), item.status.as_str()), ("Order sync", "open"));
    assert_eq!(item.project_id.as_deref(), Some("site"), "the agent's project, set once");
    assert_eq!(r.hub.store.work_members(&id), std::slice::from_ref(&bot));

    // An agent with no project makes an item with none; an empty title makes nothing.
    let plain = bot_in(&r, "money", None);
    let sent = send(&r, &plain, json!({"topic": {"new": "Taxes"}})).await.unwrap();
    let item = r.hub.store.work_item(&topic_of(&r, &sent).unwrap()).unwrap();
    assert_eq!(item.project_id, None);
    assert!(send(&r, &plain, json!({"topic": {"new": "   "}})).await.is_err());
    assert!(send(&r, &plain, json!({"topic": {"title": "x"}})).await.is_err());
    assert!(send(&r, &plain, json!({"topic": 7})).await.is_err());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_long_title_is_cut_and_the_same_send_twice_makes_one_item() {
    let r = Rig::new().await;
    let bot = bot_in(&r, "house", None);
    let long = "x".repeat(200);
    let sent = send(&r, &bot, json!({"topic": {"new": long}, "clientNonce": "n1"})).await.unwrap();
    let id = topic_of(&r, &sent).unwrap();
    assert_eq!(r.hub.store.work_item(&id).unwrap().title.chars().count(), 80);
    // A retry with the same nonce returns the saved entry and makes no second item.
    let again = send(&r, &bot, json!({"topic": {"new": long}, "clientNonce": "n1"})).await.unwrap();
    assert_eq!(again["entry"]["id"], sent["entry"]["id"]);
    assert_eq!(r.hub.store.work_items_by_ids(&[id.as_str()]).len(), 1);
    let all: i64 = r.hub.store.work_item_count_for_test();
    assert_eq!(all, 1);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn sending_to_an_item_adds_the_agent_and_reopens_a_closed_one() {
    let r = Rig::new().await;
    let (house, money) = (bot_in(&r, "house", None), bot_in(&r, "money", None));
    let first = send(&r, &house, json!({"topic": {"new": "Launch"}})).await.unwrap();
    let id = topic_of(&r, &first).unwrap();

    // Another agent's chat joins it.
    let second = send(&r, &money, json!({"topic": id})).await.unwrap();
    assert_eq!(topic_of(&r, &second).as_deref(), Some(id.as_str()));
    assert_eq!(r.hub.store.work_members(&id), [house.clone(), money.clone()]);
    // Again: still one membership each.
    send(&r, &money, json!({"topic": id})).await.unwrap();
    assert_eq!(r.hub.store.work_members(&id).len(), 2);

    // The owner writing into a done item takes it back.
    r.hub.store.exec_for_test(&format!(
        "UPDATE work_items SET status = 'done', done_at = 5, done_word = 'Posted' WHERE id = '{id}'"
    ));
    send(&r, &house, json!({"topic": id})).await.unwrap();
    let item = r.hub.store.work_item(&id).unwrap();
    assert_eq!((item.status.as_str(), item.done_at, item.done_word), ("open", None, None));

    // An id nobody made is refused, and nothing is saved.
    let before = r.hub.store.history(&house, i64::MAX, 100).unwrap().len();
    let e = send(&r, &house, json!({"topic": "nope"})).await.unwrap_err();
    assert!(format!("{e:#}").contains("unknown topic"), "{e:#}");
    assert_eq!(r.hub.store.history(&house, i64::MAX, 100).unwrap().len(), before);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn what_the_agent_writes_in_a_turn_takes_the_turns_topic_and_only_while_it_runs() {
    let r = Rig::new().await;
    let bot = bot_in(&r, "house", None);
    let lane = Lane::main(&bot);
    let sent = send(&r, &bot, json!({"topic": {"new": "Launch"}})).await.unwrap();
    let id = topic_of(&r, &sent).unwrap();
    // The turn starts: its replies and cards are written under the item; a person's own line and a plain-chat lane aren't.
    r.hub.set_turn_topic(&lane, Some(id.clone()));
    let reply = r.hub.add_entry(&lane, EntryKind::Agent, 2, &json!({"text": "on it"})).unwrap();
    let card = r.hub.add_entry(&lane, EntryKind::Permission, 2, &json!({"text": "may I?"})).unwrap();
    let user = r.hub.add_entry(&lane, EntryKind::User, 3, &json!({"text": "and also"})).unwrap();
    let other = r.hub.add_entry(&Lane::in_thread(&bot, &reply.id), EntryKind::Agent, 2, &json!({"text": "t"})).unwrap();
    assert_eq!(reply.topic_id.as_deref(), Some(id.as_str()));
    assert_eq!(card.topic_id.as_deref(), Some(id.as_str()));
    assert_eq!(user.topic_id, None, "a person's line names its own topic");
    assert_eq!(other.topic_id, None, "another lane's turn is not this one");
    // Moving the prompt later never rewrites what was written: the column is set on insert only.
    r.hub.set_turn_topic(&lane, None);
    let later = r.hub.add_entry(&lane, EntryKind::Agent, 3, &json!({"text": "later"})).unwrap();
    assert_eq!(later.topic_id, None);
    assert_eq!(r.hub.store.entry(&reply.id).unwrap().topic_id.as_deref(), Some(id.as_str()));
    // The reply is the topic the agent last spoke in; plain chat after it doesn't break that.
    assert_eq!(r.hub.store.current_topic(&bot).as_deref(), Some(id.as_str()));
    let payload = r.hub.bot_json(&r.hub.store.bot(&bot).unwrap().unwrap());
    assert_eq!(payload["currentTopic"], json!({"id": id, "title": "Launch"}));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_invited_person_cannot_set_a_topic() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let made =
        call(&r, &Caller::Local, "createInvite", json!({"name": "Sam", "agents": {"house": "member"}})).await.unwrap();
    let listed = [Listed {
        membership_id: "mem_sam".into(),
        user_id: "user_sam".into(),
        invite_id: made["inviteId"].as_str().unwrap().to_owned(),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
    let sam = r.device("sam-phone", Some("sam"));
    let started = call(&r, &sam, "startChat", json!({"agent": "house"})).await.unwrap_or_else(|e| panic!("{e:#?}"));
    let chat = started["bot"]["id"].as_str().unwrap().to_owned();

    let theirs = call(&r, &sam, "send", json!({"botId": chat, "text": "hi", "topic": {"new": "Mine"}})).await.unwrap();
    assert_eq!(theirs["entry"].get("topicId"), None);
    assert_eq!(r.hub.store.entry(theirs["entry"]["id"].as_str().unwrap()).unwrap().topic_id, None);
    assert_eq!(r.hub.store.work_item_count_for_test(), 0, "their word made no item");
    // Nor can the owner put a topic on a person's chat: Work leaves invitee chats out.
    let e = send(&r, &chat, json!({"topic": {"new": "x"}})).await.unwrap_err();
    assert!(format!("{e:#}").contains("only for your own agents"), "{e:#}");
    // And an entry that carries one is never shown to a person: history, and the events they are sent.
    let own = bot_in(&r, "money", None);
    let item = send(&r, &own, json!({"topic": {"new": "Taxes"}})).await.unwrap();
    let mut shown = json!({"entries": [serde_json::to_value(r.hub.store.entry(item["entry"]["id"].as_str().unwrap()))
        .unwrap()], "folder": null});
    assert!(shown["entries"][0]["topicId"].is_string());
    shown = super::roles::shape(&r.hub, "sam", "history", shown);
    assert!(shown["entries"][0].get("topicId").is_none(), "{shown}");
}
