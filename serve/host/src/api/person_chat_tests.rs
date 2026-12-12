//! The Mac's person chats (designs/2026-11-24-app-to-design/phase4a-build §4.4, §4.5), against a temp store and a fake
//! cloud: a collected batch is committed before the cloud is told, a message that doesn't open is kept and acked, one that
//! can't be judged yet stays queued, a send is sealed to the contact's directory, and the owner's methods answer from the
//! history. The messages are made up for the test.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::Caller;
use super::dispatch;
use super::rig::Rig;
use crate::remote::{cloud, person_chat};
use ed25519_dalek::SigningKey;
use kith_wire::crypto::{b64, x25519_pub};
use kith_wire::pc::{self, SealTo};
use serde_json::{Value, json};
use x25519_dalek::StaticSecret;

const CONTACT: &str = "ct_sam";
const MSG: &str = "pm_AAAAAAAAAAAAAAAAAAAAAA";
const MSG2: &str = "pm_BBBBBBBBBBBBBBBBBBBBBB";

async fn call(r: &Rig, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, &Caller::Local, method, b).await
}

/// Sam's phone: a sign key, a box key, and the device's signature over it, as the cloud's directory lists it.
struct Phone {
    sign: SigningKey,
    box_pub: [u8; 32],
}

impl Phone {
    fn new() -> Self {
        Self { sign: SigningKey::from_bytes(&[7u8; 32]), box_pub: x25519_pub(&StaticSecret::from([9u8; 32])) }
    }

    fn key(&self) -> String {
        b64(self.sign.verifying_key().as_bytes())
    }

    fn listed(&self, added_at: i64) -> Value {
        json!({"userId": "user_sam", "key": self.key(), "boxKey": b64(&self.box_pub),
            "boxSig": b64(&pc::make_box_sig(&self.sign, "user_sam", &self.box_pub)), "platform": "ios",
            "name": "Sam's iPhone", "addedAt": added_at})
    }
}

/// The directory of the contact: Sam's phone (and `extra` devices of hers) and this computer.
fn directory(r: &Rig, phone: &Phone, extra: &[Value]) -> Value {
    let mut devices = vec![phone.listed(100)];
    devices.extend(extra.iter().cloned());
    json!({"devices": devices, "computers": [{"userId": "user_owner", "computerId": r.hub.identity.computer_id(),
        "signKey": r.hub.identity.sign_pub_b64(), "boxKey": r.hub.identity.box_pub_b64()}]})
}

fn state(contact: &Value) -> Value {
    json!({"owner": {"userId": "user_owner"}, "requests": [], "grants": [], "revoked": [], "memberships": [],
        "contacts": [contact]})
}

fn contact(r: &Rig, phone: &Phone, live: bool, extra: &[Value]) -> Value {
    json!({"userId": "user_sam", "contactId": CONTACT, "epoch": 2, "base": 1, "live": live, "pgen": 0, "mine": true,
        "endedBy": if live { Value::Null } else { json!("owner:user_owner") },
        "directory": if live { directory(r, phone, extra) } else { Value::Null }})
}

async fn with_a_contact(extra: &[Value]) -> (Rig, Phone) {
    let r = Rig::new().await;
    let phone = Phone::new();
    r.set_cloud_state(state(&contact(&r, &phone, true, extra)));
    cloud::pull(&r.hub, &cloud::url(&r.hub.store).unwrap()).await.unwrap();
    (r, phone)
}

/// An inbox row the way the cloud lists one for this computer: sealed by `phone` (as Sam) with `text`.
fn inbox_row(r: &Rig, phone: &Phone, msg_id: &str, text: &str) -> Value {
    let me = format!("computer:{}", r.hub.identity.computer_id());
    let body = json!({"v": 1, "text": text, "ts": 1000}).to_string();
    let env = pc::seal(
        &phone.sign,
        CONTACT,
        2,
        msg_id,
        body.as_bytes(),
        &[SealTo { r: &me, box_pub: r.hub.identity.box_pub() }],
        None,
    )
    .unwrap();
    let mine = &env.recipients[0];
    json!({"msgId": msg_id, "contactId": CONTACT, "epoch": 2, "senderUserId": "user_sam", "senderKey": env.sender_key,
        "ct": b64(&env.ct), "sig": b64(&env.sig), "epk": b64(&mine.epk), "wrap": b64(&mine.wrap),
        "recipientsHash": b64(&env.rhash), "createdAt": 5000})
}

fn queue(r: &Rig, rows: &[Value]) {
    r.fake.answers.lock().unwrap().insert("/v1/host/pc/inbox".into(), json!({"messages": rows, "next": null}));
}

fn acks(r: &Rig) -> Vec<Value> {
    r.posts().into_iter().filter(|(p, _)| p == "/v1/host/pc/ack").map(|(_, b)| b).collect()
}

#[tokio::test]
async fn a_collected_message_is_kept_then_acked_and_announced_once() {
    let (r, phone) = with_a_contact(&[]).await;
    let mut events = r.hub.events.subscribe();
    queue(&r, &[inbox_row(&r, &phone, MSG, "hello")]);
    assert_eq!(person_chat::collect(&r.hub).await.unwrap(), 1);
    let kept = r.hub.store.pc_message(MSG).unwrap().unwrap();
    assert_eq!((kept.state.as_str(), kept.sender_user_id.as_str()), ("ok", "user_sam"));
    assert_eq!(kept.sender_device.as_deref(), Some("Sam's iPhone"));
    assert_eq!(acks(&r), [json!({"msgIds": [MSG]})]);
    let heard = events.try_recv().unwrap();
    assert_eq!(heard, json!({"type": "personChat", "contactId": CONTACT, "msgId": MSG}));
    // Collected again (a crash between commit and ack): kept once, acked again, announced no more.
    assert_eq!(person_chat::collect(&r.hub).await.unwrap(), 0);
    assert_eq!(acks(&r).len(), 2);
    assert!(events.try_recv().is_err());
    let page = call(&r, "personChatHistory", json!({"contactId": CONTACT})).await.unwrap();
    assert_eq!(page["messages"][0]["text"], "hello");
    assert_eq!(page["messages"][0]["mine"], false);
}

#[tokio::test]
async fn nothing_is_acked_when_the_batch_could_not_be_kept() {
    let (r, phone) = with_a_contact(&[]).await;
    queue(&r, &[inbox_row(&r, &phone, MSG, "hello")]);
    rusqlite::Connection::open(r.dir.join("t.db")).unwrap().execute_batch("DROP TABLE pc_messages;").unwrap();
    assert!(person_chat::collect(&r.hub).await.is_err());
    assert!(acks(&r).is_empty(), "the cloud keeps what this computer could not make durable");
}

#[tokio::test]
async fn a_message_that_does_not_open_is_kept_as_bad_with_its_envelope_and_acked() {
    let (r, phone) = with_a_contact(&[]).await;
    let mut row = inbox_row(&r, &phone, MSG, "hello");
    row["ct"] = json!(b64(&[1u8; 40]));
    queue(&r, &[row, inbox_row(&r, &phone, MSG2, "after it")]);
    assert_eq!(person_chat::collect(&r.hub).await.unwrap(), 2);
    let bad = r.hub.store.pc_message(MSG).unwrap().unwrap();
    assert_eq!(bad.state, "bad");
    assert_eq!(serde_json::from_str::<Value>(&bad.plaintext).unwrap()["msgId"], MSG, "the envelope is what is kept");
    assert_eq!(r.hub.store.pc_message(MSG2).unwrap().unwrap().state, "ok", "one bad row never blocks the queue");
    assert_eq!(acks(&r), [json!({"msgIds": [MSG, MSG2]})]);
    let page = call(&r, "personChatHistory", json!({"contactId": CONTACT})).await.unwrap();
    assert_eq!(page["messages"][0]["text"], Value::Null);
    assert_eq!(page["messages"][0]["state"], "bad");
}

#[tokio::test]
async fn a_sender_outside_the_directory_is_bad_and_a_contact_not_pulled_yet_stays_queued() {
    let (r, phone) = with_a_contact(&[]).await;
    // A device the directory doesn't list (the refresh the Mac makes finds none either).
    let stranger = Phone { sign: SigningKey::from_bytes(&[8u8; 32]), box_pub: phone.box_pub };
    let mut elsewhere = inbox_row(&r, &phone, MSG2, "who");
    elsewhere["contactId"] = json!("ct_unknown");
    queue(&r, &[inbox_row(&r, &stranger, MSG, "hi"), elsewhere]);
    r.set_cloud_state(state(&contact(&r, &phone, true, &[])));
    assert_eq!(person_chat::collect(&r.hub).await.unwrap(), 1);
    assert_eq!(r.hub.store.pc_message(MSG).unwrap().unwrap().state, "bad");
    assert!(r.hub.store.pc_message(MSG2).unwrap().is_none());
    assert_eq!(acks(&r), [json!({"msgIds": [MSG]})], "the one it can't judge yet is not acked");
}

#[tokio::test]
async fn a_device_added_since_the_last_pull_is_found_by_the_refresh() {
    let (r, phone) = with_a_contact(&[]).await;
    let newer = Phone { sign: SigningKey::from_bytes(&[8u8; 32]), box_pub: phone.box_pub };
    let mut listed = newer.listed(9000);
    listed["name"] = json!("Sam's iPad");
    queue(&r, &[inbox_row(&r, &newer, MSG, "from my new one")]);
    // The cloud now lists the new device; this Mac's last pull did not have it.
    r.set_cloud_state(state(&contact(&r, &phone, true, &[listed])));
    assert_eq!(person_chat::collect(&r.hub).await.unwrap(), 1);
    let m = r.hub.store.pc_message(MSG).unwrap().unwrap();
    assert_eq!((m.state.as_str(), m.sender_device.as_deref()), ("ok", Some("Sam's iPad")));
    // She has a device added after the chat began: the list says so.
    let chats = call(&r, "personChats", json!({})).await.unwrap();
    assert_eq!(chats["contacts"][0]["devicesAdded"][0]["name"], "Sam's iPad");
}

#[tokio::test]
async fn a_send_is_sealed_to_every_device_and_kept_once_the_cloud_has_it() {
    let (r, phone) = with_a_contact(&[]).await;
    r.fake
        .answers
        .lock()
        .unwrap()
        .insert("/v1/host/contacts/ct_sam/messages".into(), json!({"status": "ok", "msgId": MSG}));
    let sent = call(&r, "personChatSend", json!({"contactId": CONTACT, "text": "hi Sam", "msgId": MSG})).await.unwrap();
    assert_eq!(sent["status"], "ok");
    let (_, body) = r.posts().into_iter().find(|(p, _)| p == "/v1/host/contacts/ct_sam/messages").unwrap();
    assert_eq!((body["msgId"].as_str(), body["epoch"].as_i64()), (Some(MSG), Some(2)));
    let mut keys: Vec<&str> =
        body["recipients"].as_array().unwrap().iter().map(|x| x["key"].as_str().unwrap()).collect();
    keys.sort_unstable();
    let mut want = vec![phone.key(), format!("computer:{}", r.hub.identity.computer_id())];
    want.sort_unstable();
    assert_eq!(keys, want, "her phone and this computer, as the directory lists them");
    let page = call(&r, "personChatHistory", json!({"contactId": CONTACT})).await.unwrap();
    assert_eq!(
        (page["messages"][0]["text"].as_str(), page["messages"][0]["mine"].as_bool()),
        (Some("hi Sam"), Some(true))
    );
    // A retry with the same msgId is answered from the history; nothing more is sent.
    let again =
        call(&r, "personChatSend", json!({"contactId": CONTACT, "text": "hi Sam", "msgId": MSG})).await.unwrap();
    assert_eq!(again["status"], "duplicate");
    assert_eq!(r.posts().iter().filter(|(p, _)| p == "/v1/host/contacts/ct_sam/messages").count(), 1);
    // The copy of it this computer collects from its own inbox finds the row and leaves it.
    let again_in = r.hub.store.store_collected(&[r.hub.store.pc_message(MSG).unwrap().unwrap()]).unwrap();
    assert_eq!(again_in.len(), 0);
}

#[tokio::test]
async fn a_send_to_an_ended_chat_is_refused_and_remembered() {
    let (r, _) = with_a_contact(&[]).await;
    r.fake
        .answers
        .lock()
        .unwrap()
        .insert("/v1/host/contacts/ct_sam/messages".into(), json!({"status": "contactEnded"}));
    let e = call(&r, "personChatSend", json!({"contactId": CONTACT, "text": "hi", "msgId": MSG})).await.unwrap_err();
    assert!(format!("{e:#}").contains("ended"), "{e:#}");
    assert!(!r.hub.store.contact_by_id(CONTACT).unwrap().live);
    let e = call(&r, "personChatSend", json!({"contactId": CONTACT, "text": "hi", "msgId": MSG2})).await.unwrap_err();
    assert!(format!("{e:#}").contains("ended"), "no second request for an ended chat");
    assert_eq!(r.posts().iter().filter(|(p, _)| p == "/v1/host/contacts/ct_sam/messages").count(), 1);
}

fn sends_to(r: &Rig) -> Vec<Value> {
    r.posts().into_iter().filter(|(p, _)| p == "/v1/host/contacts/ct_sam/messages").map(|(_, b)| b).collect()
}

#[tokio::test]
async fn a_send_seals_again_to_the_directory_the_cloud_gives_when_the_devices_changed() {
    let (r, phone) = with_a_contact(&[]).await;
    let mut newer = Phone { sign: SigningKey::from_bytes(&[8u8; 32]), box_pub: phone.box_pub }.listed(9000);
    newer["name"] = json!("Sam's iPad");
    r.fake.answers.lock().unwrap().insert(
        "/v1/host/contacts/ct_sam/messages".into(),
        json!({"status": "recipientsChanged", "msgId": MSG, "directory": directory(&r, &phone, &[newer])}),
    );
    // The fake keeps saying so: the send gives up after its tries, having sealed to the new directory each time after
    // the first.
    let e = call(&r, "personChatSend", json!({"contactId": CONTACT, "text": "hi", "msgId": MSG})).await.unwrap_err();
    assert!(format!("{e:#}").contains("kept changing"), "{e:#}");
    let sent = sends_to(&r);
    assert_eq!(sent.len(), 4);
    assert_eq!(sent[0]["recipients"].as_array().unwrap().len(), 2);
    assert_eq!(sent[1]["recipients"].as_array().unwrap().len(), 3, "the new device is sealed to");
    assert!(r.hub.store.pc_message(MSG).unwrap().is_none(), "nothing is kept as sent that the cloud did not take");
}

#[tokio::test]
async fn a_send_composes_again_under_the_epoch_the_cloud_names_when_it_moved_on() {
    let (r, _) = with_a_contact(&[]).await;
    r.fake
        .answers
        .lock()
        .unwrap()
        .insert("/v1/host/contacts/ct_sam/messages".into(), json!({"status": "staleEpoch", "msgId": MSG, "epoch": 3}));
    call(&r, "personChatSend", json!({"contactId": CONTACT, "text": "hi", "msgId": MSG})).await.unwrap_err();
    let sent = sends_to(&r);
    assert_eq!((sent[0]["epoch"].as_i64(), sent[1]["epoch"].as_i64()), (Some(2), Some(3)));
    assert_eq!(r.hub.store.contact_by_id(CONTACT).unwrap().epoch, 3);
}

#[tokio::test]
async fn the_owners_methods_list_page_and_mark_the_chats_read() {
    let (r, phone) = with_a_contact(&[]).await;
    queue(&r, &[inbox_row(&r, &phone, MSG, "one"), inbox_row(&r, &phone, MSG2, "two")]);
    person_chat::collect(&r.hub).await.unwrap();
    let chats = call(&r, "personChats", json!({})).await.unwrap();
    let c = &chats["contacts"][0];
    assert_eq!(
        (c["contactId"].as_str(), c["live"].as_bool(), c["unread"].as_i64()),
        (Some(CONTACT), Some(true), Some(2))
    );
    assert_eq!(c["devicesAdded"], json!([]));
    assert!(c["lastMessage"]["msgId"].is_string());
    let read = call(&r, "personChatRead", json!({"contactId": CONTACT, "through": 5000})).await.unwrap();
    assert_eq!(read["readThrough"], 5000);
    let c = &call(&r, "personChats", json!({})).await.unwrap()["contacts"][0].clone();
    assert_eq!(c["unread"], 0);
    let first = call(&r, "personChatHistory", json!({"contactId": CONTACT, "limit": 1})).await.unwrap();
    assert_eq!(first["messages"].as_array().unwrap().len(), 1);
    assert_eq!(first["more"], true);
    assert!(call(&r, "personChatHistory", json!({"contactId": "ct_nobody"})).await.is_err());
}

/// A stored message of the chat whose sealed body is `body`, as the history keeps it.
fn stored(id: &str, at: i64, from: &str, body: &Value) -> crate::store::PcMessage {
    crate::store::PcMessage {
        msg_id: id.into(),
        contact_id: CONTACT.into(),
        epoch: 2,
        sender_user_id: from.into(),
        sender_key: "key".into(),
        sender_device: None,
        plaintext: body.to_string(),
        sent_at: at,
        received_at: at,
        state: "ok".into(),
    }
}

/// The phone decodes `system` as the agentJoined shape and fails the whole chat list on any other, so a share event (or
/// anything unknown) must never be there: share events are in `share`, and both answers conform to the contract.
#[tokio::test]
async fn a_share_event_is_in_share_and_never_in_system_so_every_answer_conforms_to_the_contract() {
    use kith_wire::check::Mode::Consumer;
    let (r, _phone) = with_a_contact(&[]).await;
    let shared = json!({"event": "agentShared", "ofUser": "user_owner", "card": "sc_a", "computerId": "c1",
        "agents": [{"agent": "house", "name": "House", "level": "ask"}], "inviteId": "inv_1", "token": "t", "expiresAt": 9});
    let joined = json!({"event": "agentJoined", "agent": "house", "name": "House", "by": "owner", "level": "ask",
        "ofUser": "user_owner"});
    let opened = json!({"event": "shareOpened", "ofUser": "user_sam", "card": "sc_a"});
    let forged = json!({"event": "shareOpened", "ofUser": "user_owner", "card": "sc_a"});
    let unknown = json!({"event": "somethingNew", "ofUser": "user_owner", "x": 1});
    let half = json!({"event": "agentJoined", "agent": "house", "ofUser": "user_owner"});
    let rows = [
        stored("pm_1", 10, "user_owner", &json!({"v": 1, "text": "shared", "system": shared})),
        stored("pm_2", 20, "user_owner", &json!({"v": 1, "text": "joined", "system": joined})),
        stored("pm_3", 30, "user_sam", &json!({"v": 1, "text": "forged", "system": forged})),
        stored("pm_4", 40, "user_owner", &json!({"v": 1, "text": "new", "system": unknown})),
        stored("pm_5", 50, "user_owner", &json!({"v": 1, "text": "half", "system": half})),
        stored("pm_6", 60, "user_sam", &json!({"v": 1, "text": "opened", "system": opened})),
    ];
    r.hub.store.store_collected(&rows).unwrap();
    let chats = call(&r, "personChats", json!({})).await.unwrap();
    let page = call(&r, "personChatHistory", json!({"contactId": CONTACT})).await.unwrap();
    assert_eq!(kith_wire::rpc::SCHEMA.check("PersonChats", &chats, Consumer), Vec::<String>::new());
    assert_eq!(kith_wire::rpc::SCHEMA.check("PersonChatPage", &page, Consumer), Vec::<String>::new());
    // Nothing but a whole agentJoined is ever in `system`.
    let msgs = page["messages"].as_array().unwrap();
    for m in msgs {
        assert!(m["system"].is_null() || m["system"]["event"] == "agentJoined", "{m}");
    }
    let by = |id: &str| msgs.iter().find(|m| m["msgId"] == id).unwrap();
    assert_eq!(by("pm_1")["share"]["event"], "agentShared");
    assert_eq!(by("pm_1")["share"]["token"], "t", "the owner still reads the card");
    assert_eq!(by("pm_2")["system"]["event"], "agentJoined");
    assert!(by("pm_3")["share"].is_null(), "a sender's claim for the other account is dropped");
    assert!(by("pm_4")["share"].is_null() && by("pm_4")["system"].is_null(), "an unknown shape is dropped");
    assert!(by("pm_5")["system"].is_null() && by("pm_5")["share"].is_null(), "a half agentJoined is dropped");
    assert_eq!(by("pm_6")["share"]["event"], "shareOpened");
    assert_eq!(chats["contacts"][0]["lastMessage"]["share"]["event"], "shareOpened");
}

/// Every `ShareEvent` the contract has reaches `share`: a new event added to the contract is not dropped by the Mac.
#[tokio::test]
async fn every_share_event_in_the_contract_reaches_share() {
    let (r, _phone) = with_a_contact(&[]).await;
    let names = kith_wire::rpc::SCHEMA.enum_schema("ShareEvent").unwrap().values;
    assert_ne!(names.len(), 0);
    let rows: Vec<_> = names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            // The wire enum reads each name as itself, not as unknown.
            let parsed: kith_wire::rpc::ShareEvent = serde_json::from_value(json!(name)).unwrap();
            assert_eq!(parsed.as_str(), *name);
            let system = json!({"event": name, "ofUser": "user_owner"});
            stored(
                &format!("pm_{i}"),
                i64::try_from(i).unwrap(),
                "user_owner",
                &json!({"v": 1, "text": name, "system": system}),
            )
        })
        .collect();
    r.hub.store.store_collected(&rows).unwrap();
    let page = call(&r, "personChatHistory", json!({"contactId": CONTACT})).await.unwrap();
    let msgs = page["messages"].as_array().unwrap();
    for name in names {
        let m = msgs.iter().find(|m| m["text"] == *name).unwrap();
        assert_eq!(m["share"]["event"], *name, "{m}");
    }
}
