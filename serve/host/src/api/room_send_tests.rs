//! `send` with `from` (designs/2026-12-01-clean-main-chat, the room's message box): the owner's message in a room starts
//! a task of its own in the topic of a thread the room shows, kept out of the main chat when that thread is. The topic is
//! the host's own fact, never a client's.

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

fn bot_of(r: &Rig, agent: &str, extra: &Value) -> String {
    let mut cfg = json!({
        "id": "", "name": agent, "backend": "claude", "cwd": r.dir.to_string_lossy(),
        "hqAgent": agent, "permission": "default", "connectors": [], "skills": [],
    });
    for (k, v) in extra.as_object().into_iter().flatten() {
        cfg[k] = v.clone();
    }
    let cfg: BotConfig = serde_json::from_value(cfg).unwrap();
    r.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned()
}

/// A root in `bot`'s chat stamped by `prompter` ("manager": aside, "app": Kai's own), with a topic.
fn root(r: &Rig, bot: &str, prompter: &str) -> crate::store::Entry {
    let data = json!({"text": "fix the build", "task": true, "prompter": {"kind": prompter, "name": "pm"}});
    r.hub.add_entry(&Lane::main(bot), EntryKind::User, 1, &data).unwrap()
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_send_from_a_room_starts_a_task_in_its_topic_aside_as_the_room_is_and_replies_inherit() {
    let r = Rig::new().await;
    let (house, money) = (bot_of(&r, "house", &json!({})), bot_of(&r, "money", &json!({})));
    let asked = root(&r, &house, "manager");
    assert!(asked.aside);
    let topic = asked.topic_id.clone().unwrap();

    // Another agent than the thread's is told, in the same topic.
    let sent = call(
        &r,
        &Caller::Local,
        "send",
        json!({"botId": money, "text": "and you?", "from": {"botId": house, "rootId": asked.id}}),
    )
    .await
    .unwrap();
    let e = &sent["entry"];
    assert_eq!(e["botId"], money.as_str());
    assert!(e["threadId"].is_null(), "a new root");
    assert_eq!(e["topicId"], topic.as_str());
    assert_eq!(e["aside"], true);
    assert_eq!(e["data"]["task"], true);
    let new_root = e["id"].as_str().unwrap().to_owned();
    assert_eq!(r.hub.store.thread_topic(&money, &new_root), Some(topic.clone()));

    // A reply in that thread takes its topic and its aside mark.
    let more =
        call(&r, &Caller::Local, "send", json!({"botId": money, "text": "more", "threadId": new_root})).await.unwrap();
    assert_eq!(more["entry"]["topicId"], topic.as_str());
    assert_eq!(more["entry"]["aside"], true);

    // Again from the same thread: always a new task, not the one still going.
    let again = call(
        &r,
        &Caller::Local,
        "send",
        json!({"botId": money, "text": "again", "from": {"botId": house, "rootId": asked.id}}),
    )
    .await
    .unwrap();
    assert!(again["entry"]["threadId"].is_null());
    assert_ne!(again["entry"]["id"], json!(new_root));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_room_of_kais_own_threads_stays_in_the_main_chat_and_a_merged_topic_resolves() {
    let r = Rig::new().await;
    let house = bot_of(&r, "house", &json!({}));
    let own = root(&r, &house, "app");
    assert!(!own.aside);
    let topic = own.topic_id.clone().unwrap();
    let sent = call(
        &r,
        &Caller::Local,
        "send",
        json!({"botId": house, "text": "next", "from": {"botId": house, "rootId": own.id}}),
    )
    .await
    .unwrap();
    assert_eq!(sent["entry"]["topicId"], topic.as_str());
    assert!(sent["entry"].get("aside").is_none(), "Kai's own room is not aside");

    // The thread's topic merged into another: the new root takes the one it stands for now.
    let other = r.hub.store.job_topic("house", "daily", "daily").unwrap();
    let theirs = root(&r, &house, "manager");
    r.hub.store.merge_topics(&theirs.topic_id.clone().unwrap(), &other).unwrap_or(());
    let merged = call(
        &r,
        &Caller::Local,
        "send",
        json!({"botId": house, "text": "x", "from": {"botId": house, "rootId": theirs.id}}),
    )
    .await
    .unwrap();
    let want = r.hub.store.topic_root(&theirs.topic_id.unwrap());
    assert_eq!(merged["entry"]["topicId"], want.as_str());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_bad_from_is_refused_and_saves_nothing() {
    let r = Rig::new().await;
    let house = bot_of(&r, "house", &json!({}));
    let person_chat = bot_of(&r, "money", &json!({"person": "sam"}));
    let good = root(&r, &house, "manager");
    // A reply (not a root), a line with no topic, a person's chat, a missing line and another chat's root.
    let reply = r.hub.add_entry(&Lane::in_thread(&house, &good.id), EntryKind::User, 1, &json!({"text": "r"})).unwrap();
    let bare = r.hub.add_entry(&Lane::main(&house), EntryKind::User, 1, &json!({"text": "no prompter"})).unwrap();
    assert_eq!(bare.topic_id, None);
    let theirs = r.hub.add_entry(&Lane::main(&person_chat), EntryKind::User, 1, &json!({"text": "hi"})).unwrap();
    let before = r.hub.store.max_turn(&house);
    for (bot, root) in [
        (&house, reply.id.as_str()),
        (&house, bare.id.as_str()),
        (&person_chat, theirs.id.as_str()),
        (&house, "nope"),
        (&person_chat, good.id.as_str()),
    ] {
        let sent = call(
            &r,
            &Caller::Local,
            "send",
            json!({"botId": house, "text": "x", "from": {"botId": bot, "rootId": root}}),
        )
        .await;
        assert!(sent.is_err(), "from {bot}/{root} was let through");
    }
    // A person's chat is no target; a thread to reply in and a from together are two things.
    let to_person = call(
        &r,
        &Caller::Local,
        "send",
        json!({"botId": person_chat, "text": "x", "from": {"botId": house, "rootId": good.id}}),
    )
    .await;
    assert!(to_person.is_err());
    let both = call(
        &r,
        &Caller::Local,
        "send",
        json!({"botId": house, "text": "x", "threadId": good.id, "from": {"botId": house, "rootId": good.id}}),
    )
    .await;
    assert!(both.is_err());
    assert_eq!(r.hub.store.max_turn(&house), before, "nothing was saved");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_member_cannot_send_from_a_room() {
    let r = Rig::new().await;
    let house = bot_of(&r, "house", &json!({}));
    let good = root(&r, &house, "manager");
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
    for target in [&chat, &house] {
        let sent =
            call(&r, &sam, "send", json!({"botId": target, "text": "x", "from": {"botId": house, "rootId": good.id}}))
                .await;
        assert!(sent.is_err(), "a member sent from a room into {target}");
    }
    // Their plain send is as before.
    assert!(call(&r, &sam, "send", json!({"botId": chat, "text": "hi"})).await.is_ok());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_next_plain_message_never_continues_an_aside_thread() {
    let r = Rig::new().await;
    let house = bot_of(&r, "house", &json!({}));
    let asked = root(&r, &house, "manager");
    assert!(asked.aside);
    let first = call(&r, &Caller::Local, "send", json!({"botId": house, "text": "hello"})).await.unwrap();
    assert!(first["entry"]["threadId"].is_null(), "a new task, not the room's thread");
    assert_eq!(first["entry"]["data"]["task"], true);
    // The one after goes on with Kai's own task, as before.
    let next = call(&r, &Caller::Local, "send", json!({"botId": house, "text": "and"})).await.unwrap();
    assert_eq!(next["entry"]["threadId"], first["entry"]["id"]);
}
