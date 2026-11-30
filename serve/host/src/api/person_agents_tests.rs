//! The owner's agents in a person chat (`person_agents`), against a temp store, a fake cloud and a real kith-auth: the
//! owner's @ runs the agent once with that chat's person as the principal, the other person's @ runs nothing, `ask` is the
//! guest with a deny list, a remove or an ended chat takes the grant away. The messages are made up for the test.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::Caller;
use super::dispatch;
use super::person_agents::{self, principal_of};
use super::rig::Rig;
use crate::remote::{cloud, person_chat};
use crate::store::Membership;
use ed25519_dalek::SigningKey;
use kith_wire::crypto::{b64, x25519_pub};
use kith_wire::pc::{self, SealTo};
use serde_json::{Value, json};
use std::time::Duration;
use x25519_dalek::StaticSecret;

const CONTACT: &str = "ct_sam";
const MSG: &str = "pm_AAAAAAAAAAAAAAAAAAAAAA";
const MSG2: &str = "pm_BBBBBBBBBBBBBBBBBBBBBB";
const MSG3: &str = "pm_CCCCCCCCCCCCCCCCCCCCCC";

async fn call(r: &Rig, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, &Caller::Local, method, b).await
}

fn sign() -> SigningKey {
    SigningKey::from_bytes(&[7u8; 32])
}

fn box_pub() -> [u8; 32] {
    x25519_pub(&StaticSecret::from([9u8; 32]))
}

fn contact(r: &Rig, live: bool) -> Value {
    let phone = json!({"userId": "user_sam", "key": b64(sign().verifying_key().as_bytes()), "boxKey": b64(&box_pub()),
        "boxSig": b64(&pc::make_box_sig(&sign(), "user_sam", &box_pub())), "platform": "ios", "name": "Sam's iPhone",
        "addedAt": 100});
    let directory = json!({"devices": [phone], "computers": [{"userId": "user_owner",
        "computerId": r.hub.identity.computer_id(), "signKey": r.hub.identity.sign_pub_b64(),
        "boxKey": r.hub.identity.box_pub_b64()}]});
    json!({"userId": "user_sam", "contactId": CONTACT, "epoch": 2, "base": 1, "live": live, "pgen": 0, "mine": true,
        "endedBy": if live { Value::Null } else { json!("owner:user_owner") },
        "directory": if live { directory } else { Value::Null }})
}

fn state(c: &Value) -> Value {
    json!({"owner": {"userId": "user_owner"}, "requests": [], "grants": [], "revoked": [], "memberships": [],
        "contacts": [c]})
}

/// A chat with Sam and the owner's agents `house` and `money` set up; the cloud takes every send.
async fn rig() -> Rig {
    let r = Rig::new().await;
    r.set_cloud_state(state(&contact(&r, true)));
    cloud::pull(&r.hub, &cloud::url(&r.hub.store).unwrap()).await.unwrap();
    r.fake.answers.lock().unwrap().insert("/v1/host/contacts/ct_sam/messages".into(), json!({"status": "ok"}));
    r.owner_bot("house");
    r.owner_bot("money");
    // Sam's account is bound to a person here, as accepting an invite does (a chat has runs only then).
    r.auth(&["person", "sam", "member"]);
    r.hub.store.put_person("sam", "Sam").unwrap();
    r.hub
        .store
        .add_membership(&Membership {
            membership_id: "mem_sam".into(),
            user_id: "user_sam".into(),
            person_id: "sam".into(),
            invite_id: "inv_sam".into(),
            created_at: 1,
        })
        .unwrap();
    r
}

async fn until<F: Fn() -> bool>(f: F) -> bool {
    for _ in 0..100 {
        if f() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    f()
}

fn started(r: &Rig, msg: &str, agent: &str) -> bool {
    r.hub.store.pc_run(msg, agent).is_some_and(|x| x.turn.is_some())
}

fn deny_of(r: &Rig, agent: &str) -> Vec<String> {
    let v: Value = serde_json::from_str(&r.auth(&["resolve", agent, "--person", &principal_of(CONTACT)])).unwrap();
    v["deny"].as_array().map(|a| a.iter().map(|x| x.as_str().unwrap().to_owned()).collect()).unwrap_or_default()
}

#[tokio::test]
async fn the_owners_at_runs_the_agent_once_at_ask_and_tells_the_chat_it_joined() {
    let r = rig().await;
    call(&r, "personChatSend", json!({"contactId": CONTACT, "text": "@house how big is this?", "msgId": MSG}))
        .await
        .unwrap();
    assert!(until(|| started(&r, MSG, "house")).await, "the run started");
    let agents = call(&r, "personChatAgents", json!({"contactId": CONTACT})).await.unwrap();
    assert_eq!(
        (agents["agents"][0]["agent"].as_str(), agents["agents"][0]["level"].as_str()),
        (Some("house"), Some("ask"))
    );
    // The grant: allowed for the chat's person, with the writing tools denied.
    assert!(r.allowed(&principal_of(CONTACT), "house"));
    assert!(deny_of(&r, "house").contains(&"Bash".to_owned()));
    assert!(!r.allowed(&principal_of(CONTACT), "money"), "an agent that wasn't asked in has nothing");
    // The join went to the chat as a system item of the owner's account.
    let page = call(&r, "personChatHistory", json!({"contactId": CONTACT})).await.unwrap();
    let joined = page["messages"].as_array().unwrap().iter().find(|m| m["system"]["event"] == "agentJoined").unwrap();
    assert_eq!((joined["system"]["agent"].as_str(), joined["system"]["level"].as_str()), (Some("house"), Some("ask")));
    // The same message again (a retry) starts no second run and no second join.
    person_agents::after_send(&r.hub, CONTACT, MSG, "@house how big is this?");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let page = call(&r, "personChatHistory", json!({"contactId": CONTACT})).await.unwrap();
    let joins = page["messages"].as_array().unwrap().iter().filter(|m| m["system"]["event"] == "agentJoined").count();
    assert_eq!(joins, 1);
}

#[tokio::test]
async fn two_agents_in_one_message_both_run_and_a_level_change_applies_to_the_next_run() {
    let r = rig().await;
    call(&r, "personChatSend", json!({"contactId": CONTACT, "text": "@house and @money look", "msgId": MSG}))
        .await
        .unwrap();
    assert!(until(|| started(&r, MSG, "house") && started(&r, MSG, "money")).await);
    call(&r, "personChatAgentLevel", json!({"contactId": CONTACT, "agent": "house", "level": "work"})).await.unwrap();
    assert!(deny_of(&r, "house").contains(&"Bash".to_owned()), "a run that is going keeps the level it began with");
    call(&r, "personChatSend", json!({"contactId": CONTACT, "text": "@house build it", "msgId": MSG2})).await.unwrap();
    assert!(until(|| started(&r, MSG2, "house")).await);
    assert!(!deny_of(&r, "house").contains(&"Bash".to_owned()), "work is the plain guest");
    let bad = json!({"contactId": CONTACT, "agent": "house", "level": "boss"});
    assert!(call(&r, "personChatAgentLevel", bad).await.is_err());
    let none = json!({"contactId": CONTACT, "agent": "nobody", "level": "ask"});
    assert!(call(&r, "personChatAgentLevel", none).await.is_err());
}

#[tokio::test]
async fn the_other_persons_at_runs_nothing() {
    let r = rig().await;
    let me = format!("computer:{}", r.hub.identity.computer_id());
    let body = json!({"v": 1, "text": "@house do things", "ts": 1000}).to_string();
    let env = pc::seal(
        &sign(),
        CONTACT,
        2,
        MSG,
        body.as_bytes(),
        &[SealTo { r: &me, box_pub: r.hub.identity.box_pub() }],
        None,
    )
    .unwrap();
    let mine = &env.recipients[0];
    let row = json!({"msgId": MSG, "contactId": CONTACT, "epoch": 2, "senderUserId": "user_sam",
        "senderKey": env.sender_key, "ct": b64(&env.ct), "sig": b64(&env.sig), "epk": b64(&mine.epk),
        "wrap": b64(&mine.wrap), "recipientsHash": b64(&env.rhash), "createdAt": 5000});
    r.fake.answers.lock().unwrap().insert("/v1/host/pc/inbox".into(), json!({"messages": [row], "next": null}));
    assert_eq!(person_chat::collect(&r.hub).await.unwrap(), 1);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(r.hub.store.pc_run(MSG, "house").is_none());
    assert!(r.hub.store.pc_agents_of(CONTACT).unwrap().is_empty());
    assert!(!r.allowed(&principal_of(CONTACT), "house"));
}

#[tokio::test]
async fn a_remove_takes_the_agent_and_its_grant_out_and_a_later_at_brings_it_in_new() {
    let r = rig().await;
    call(&r, "personChatSend", json!({"contactId": CONTACT, "text": "@house hi", "msgId": MSG})).await.unwrap();
    assert!(until(|| started(&r, MSG, "house")).await);
    let left = call(&r, "personChatAgentRemove", json!({"contactId": CONTACT, "agent": "house"})).await.unwrap();
    assert_eq!(left["agents"], json!([]));
    assert_eq!(r.hub.store.pc_run(MSG, "house").unwrap().state, "failed");
    assert!(!r.allowed(&principal_of(CONTACT), "house"));
    assert!(call(&r, "personChatAgentRemove", json!({"contactId": CONTACT, "agent": "house"})).await.is_err());
    call(&r, "personChatSend", json!({"contactId": CONTACT, "text": "@house again", "msgId": MSG2})).await.unwrap();
    assert!(until(|| started(&r, MSG2, "house")).await);
    assert_eq!(r.hub.store.pc_agent(CONTACT, "house").unwrap().unwrap().level, "ask");
}

#[tokio::test]
async fn an_ended_chat_gets_no_run_and_loses_its_grants() {
    let r = rig().await;
    call(&r, "personChatSend", json!({"contactId": CONTACT, "text": "@house hi", "msgId": MSG})).await.unwrap();
    assert!(until(|| started(&r, MSG, "house")).await);
    assert!(r.allowed(&principal_of(CONTACT), "house"));
    // The cloud says the chat ended: the next pull ends the agents with it.
    r.set_cloud_state(state(&contact(&r, false)));
    cloud::pull(&r.hub, &cloud::url(&r.hub.store).unwrap()).await.unwrap();
    assert!(!r.allowed(&principal_of(CONTACT), "house"), "no grant in an ended chat");
    assert_eq!(r.hub.store.pc_run(MSG, "house").unwrap().state, "failed");
    person_agents::after_send(&r.hub, CONTACT, MSG3, "@house still there?");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(r.hub.store.pc_run(MSG3, "house").is_none(), "an ended chat starts no run");
}
