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
    assert!(deny_of(&r, "house").contains(&"mcp__kithpermit__ask_helper".to_owned()), "no helper run at ask");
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
    assert_eq!(r.hub.store.pc_agents_of(CONTACT).unwrap(), []);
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

fn replies(r: &Rig) -> usize {
    r.posts().iter().filter(|(p, _)| p == "/v1/host/contacts/ct_sam/messages").count()
}

/// A run of `house` for `msg` as the host turn `turn` of the agent's chat `chat`, written the way `start_run` does, so a
/// test ends it by hand and not through a model.
fn running(r: &Rig, msg: &str, chat: &str, turn: i64) {
    r.hub.store.pc_agent_join(CONTACT, "house", "ask", 1).unwrap();
    assert!(r.hub.store.pc_run_claim(msg, "house", CONTACT, 2).unwrap());
    r.hub.store.pc_run_started(msg, "house", chat, turn).unwrap();
}

#[tokio::test]
async fn a_finished_turn_posts_one_reply_authored_by_the_agent_and_a_repeat_posts_nothing() {
    let r = rig().await;
    running(&r, MSG, "chat_house", 7);
    let lane = crate::store::Lane::main("chat_house");
    // Not this run's turn: nothing.
    person_agents::turn_done(&r.hub, &lane, Some(8), Some("not mine"));
    person_agents::turn_done(&r.hub, &lane, Some(7), Some("It is about two weeks of work."));
    assert!(until(|| replies(&r) == 1).await, "one reply went out");
    assert!(until(|| r.hub.store.pc_run(MSG, "house").is_some_and(|x| x.state == "done")).await);
    let page = call(&r, "personChatHistory", json!({"contactId": CONTACT})).await.unwrap();
    let m = page["messages"].as_array().unwrap().iter().find(|m| m["author"]["agent"] == "house").unwrap();
    assert_eq!(m["text"], "It is about two weeks of work.");
    assert_eq!((m["mine"].as_bool(), m["author"]["ofUser"].as_str()), (Some(true), Some("user_owner")));
    assert!(m["author"]["name"].is_string());
    // The turn ends again (a repeat): the run is closed, so nothing more is sent.
    person_agents::turn_done(&r.hub, &lane, Some(7), Some("It is about two weeks of work."));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(replies(&r), 1);
}

#[tokio::test]
async fn a_reply_to_a_chat_that_moved_to_a_new_epoch_is_dropped() {
    let r = rig().await;
    running(&r, MSG, "chat_house", 7);
    r.fake
        .answers
        .lock()
        .unwrap()
        .insert("/v1/host/contacts/ct_sam/messages".into(), json!({"status": "staleEpoch", "epoch": 3}));
    person_agents::turn_done(&r.hub, &crate::store::Lane::main("chat_house"), Some(7), Some("late"));
    assert!(until(|| r.hub.store.pc_run(MSG, "house").is_some_and(|x| x.state == "failed")).await);
    assert_eq!(replies(&r), 1, "tried once under the old epoch and not again under the new");
    let page = call(&r, "personChatHistory", json!({"contactId": CONTACT})).await.unwrap();
    assert!(page["messages"].as_array().unwrap().iter().all(|m| m["author"].is_null()), "nothing was kept");
}

#[tokio::test]
async fn a_work_level_runs_permission_asks_are_the_owners_alone() {
    let r = rig().await;
    call(&r, "personChatSend", json!({"contactId": CONTACT, "text": "@house build it", "msgId": MSG})).await.unwrap();
    assert!(until(|| started(&r, MSG, "house")).await);
    call(&r, "personChatAgentLevel", json!({"contactId": CONTACT, "agent": "house", "level": "work"})).await.unwrap();
    call(&r, "personChatSend", json!({"contactId": CONTACT, "text": "@house go on", "msgId": MSG2})).await.unwrap();
    assert!(until(|| started(&r, MSG2, "house")).await);
    let principal = principal_of(CONTACT);
    for in_grants in [true, false] {
        let req = crate::access::Request {
            person: &principal,
            agent: "house",
            owner_run: false,
            ask: crate::access::Ask::Tool { in_grants },
        };
        let by = crate::access::approver(&r.hub.store, &req).await;
        assert_eq!(by, None, "the owner alone answers (in_grants={in_grants})");
    }
    // Not the invitee either, though she is a member of the agent: the chat's person is a guest, never a member.
    r.auth(&["member", "house", "sam", "preset=member"]);
    let req = crate::access::Request {
        person: &principal,
        agent: "house",
        owner_run: false,
        ask: crate::access::Ask::Tool { in_grants: true },
    };
    assert_eq!(crate::access::approver(&r.hub.store, &req).await, None);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn her_work_lists_the_topic_of_a_run_in_her_chat_from_the_agents_reply() {
    let r = rig().await;
    call(&r, "personChatSend", json!({"contactId": CONTACT, "text": "@house how big is this?", "msgId": MSG}))
        .await
        .unwrap();
    assert!(until(|| started(&r, MSG, "house")).await, "the run started");
    let run = r.hub.store.pc_run(MSG, "house").unwrap();
    let lane = crate::store::Lane::main(run.chat_id.as_deref().unwrap());
    person_agents::turn_done(&r.hub, &lane, run.turn, Some("Small. About a day with tests."));
    assert!(until(|| r.hub.store.pc_topic_messages(CONTACT, 2).unwrap().len() == 2).await, "filed under the topic");
    // The read itself: the rig's cloud pulls drop a made-up device, so the dispatch is covered by `member_work_tests`.
    let v = super::member_work::member_work(&r.hub, "sam").await.unwrap();
    let t = &v["topics"][0];
    assert_eq!(v["topics"].as_array().unwrap().len(), 1, "{v}");
    assert_eq!(
        (t["title"].as_str(), t["line"].as_str()),
        (crate::store::agent_title("Small. About a day with tests.").as_deref(), Some("Small."))
    );
    assert_eq!(t["open"], json!({"kind": "chat", "id": CONTACT}));
    assert_eq!(t["agents"], json!(["house"]));
    // An ended chat lists nothing.
    r.set_cloud_state(state(&contact(&r, false)));
    cloud::pull(&r.hub, &cloud::url(&r.hub.store).unwrap()).await.unwrap();
    assert_eq!(super::member_work::member_work(&r.hub, "sam").await.unwrap(), json!({"topics": []}));
}
