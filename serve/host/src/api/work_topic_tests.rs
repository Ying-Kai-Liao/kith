//! Topics through the real `send` (designs/2026-11-29-work-topics, v52): the owner's message and the agent's lines get
//! their topic by rule, nothing is chosen by the sender, and an invited person never has one. The rules themselves are
//! in `store::topic_assign_tests`.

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

/// An owner's bot of `agent` whose messages are tasks.
fn task_bot(r: &Rig, agent: &str) -> String {
    let cfg: BotConfig = serde_json::from_value(json!({
        "id": "", "name": agent, "backend": "claude", "cwd": r.dir.to_string_lossy(),
        "hqAgent": agent, "permission": "default", "connectors": [], "skills": [],
    }))
    .unwrap();
    r.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned()
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_task_the_owner_starts_is_a_topic_and_its_messages_stay_in_it() {
    let r = Rig::new().await;
    let bot = task_bot(&r, "house");
    let first = call(&r, &Caller::Local, "send", json!({"botId": bot, "text": "fix the build"})).await.unwrap();
    let topic = first["entry"]["topicId"].as_str().expect("a new task starts a topic").to_owned();
    let root = first["entry"]["id"].as_str().unwrap().to_owned();
    // A message to the task goes on in it; a second task is a second topic.
    let more = call(&r, &Caller::Local, "send", json!({"botId": bot, "text": "and the lint", "threadId": root}))
        .await
        .unwrap();
    assert_eq!(more["entry"]["topicId"], topic.as_str());
    let second =
        call(&r, &Caller::Local, "send", json!({"botId": bot, "text": "other", "newTask": true})).await.unwrap();
    assert_ne!(second["entry"]["topicId"], json!(topic));
    assert!(second["entry"]["topicId"].is_string());
    // Nothing is chosen by the sender: a `topic` in the body changes nothing.
    let sneaky =
        call(&r, &Caller::Local, "send", json!({"botId": bot, "text": "x", "threadId": root, "topic": "nope"}))
            .await
            .unwrap();
    assert_eq!(sneaky["entry"]["topicId"], topic.as_str());
    assert_eq!(r.hub.store.topic(&topic).unwrap().kind, "thread");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn what_the_agent_writes_in_a_turn_takes_the_turns_topic_only_while_it_runs() {
    let r = Rig::new().await;
    let bot = task_bot(&r, "house");
    let sent = call(&r, &Caller::Local, "send", json!({"botId": bot, "text": "go"})).await.unwrap();
    let (root, topic) =
        (sent["entry"]["id"].as_str().unwrap().to_owned(), sent["entry"]["topicId"].as_str().unwrap().to_owned());
    let job = r.hub.store.job_topic("house", "daily", "daily").unwrap();
    let lane = Lane::in_thread(&bot, &root);
    // A turn of the job runs in this lane: its reply, card and notice are the job's; a person's own line is not.
    r.hub.set_turn_topic(&lane, Some(job.clone()), false);
    let reply = r.hub.add_entry(&lane, EntryKind::Agent, 2, &json!({"text": "on it"})).unwrap();
    let card = r.hub.add_entry(&lane, EntryKind::Permission, 2, &json!({"text": "may I?"})).unwrap();
    assert_eq!((reply.topic_id.as_deref(), card.topic_id.as_deref()), (Some(job.as_str()), Some(job.as_str())));
    let own = r.hub.add_entry(&lane, EntryKind::User, 3, &json!({"text": "hm", "prompter": {"kind": "app"}})).unwrap();
    assert_eq!(own.topic_id.as_deref(), Some(topic.as_str()), "a prompt never takes the turn's topic");
    // The turn is over: the thread's topic again, and the old one never stamps a later line.
    r.hub.set_turn_topic(&lane, None, false);
    let later = r.hub.add_entry(&lane, EntryKind::Agent, 4, &json!({"text": "later"})).unwrap();
    assert_eq!(later.topic_id.as_deref(), Some(topic.as_str()));
    assert_eq!(r.hub.store.entry(&reply.id).unwrap().topic_id.as_deref(), Some(job.as_str()));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_invited_person_has_no_topic_and_is_never_shown_one() {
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
    let started = call(&r, &sam, "startChat", json!({"agent": "house"})).await.unwrap();
    let chat = started["bot"]["id"].as_str().unwrap().to_owned();

    let theirs = call(&r, &sam, "send", json!({"botId": chat, "text": "hi", "newTask": true})).await.unwrap();
    assert_eq!(theirs["entry"].get("topicId"), None);
    assert_eq!(r.hub.store.entry(theirs["entry"]["id"].as_str().unwrap()).unwrap().topic_id, None);
    assert_eq!(r.hub.store.topic_count_for_test(), 0, "their words made no topic");
    // An entry of the owner's that carries one is never shown to a person.
    let own = task_bot(&r, "money");
    let item = call(&r, &Caller::Local, "send", json!({"botId": own, "text": "taxes"})).await.unwrap();
    let mut shown = json!({"entries": [item["entry"].clone()], "folder": null});
    assert!(shown["entries"][0]["topicId"].is_string());
    shown = super::roles::shape(&r.hub, "sam", "history", shown);
    assert!(shown["entries"][0].get("topicId").is_none(), "{shown}");
}
