//! A person in a room asks the owner to let someone in (`proposeRoomInvite`, multi-agent people, host half): one card in the room
//! and the owner's Feed, never in an agent's chat; only the owner's answer makes an invite (this room only, the proposer's agents
//! as guest); a repeat joins the open card; the cap; a leave, a removal and a revoke close it; the answer asks again what the
//! proposal assumed. `proposeRoomInvite` is on `MEMBER_METHODS` only (a live seat and at least one room agent given, so a person
//! in through an allow alone cannot propose) and on no bot list; the invite link is never stored on the card or the pointer; an
//! invite already made stays the owner's to revoke (`drop_left`, `drop_person` close only open cards).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::access_core_tests::Core;
use super::devices::{Caller, NotAllowed};
use super::dispatch;
use super::rig::{Rig, rechecked};
use super::roles;
use crate::chat::room_access::{self, Standing};
use crate::chat::room_invite::CAP;
use crate::chat::room_people::FLAG;
use crate::remote::members::{self, Listed};
use crate::store::Entry;
use serde_json::{Value, json};

async fn call(r: &Rig, who: &Caller, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, who, method, b).await
}

/// Sam holds `house` and sits in a room of `house` and `coder` (not given to him), with the setting on.
async fn rig() -> (Rig, String, Caller) {
    let r = Rig::new().await;
    r.hub.store.kv_set(FLAG, "on").unwrap();
    let made =
        call(&r, &Caller::Local, "createInvite", json!({"name": "Sam", "agents": {"house": "member"}})).await.unwrap();
    let listed = [Listed {
        membership_id: "mem_sam".into(),
        user_id: "user_sam".into(),
        invite_id: made["inviteId"].as_str().unwrap().to_owned(),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
    let members: Vec<String> = ["house", "coder"].iter().map(|a| r.owner_bot(a)).collect();
    let cfg =
        serde_json::from_value(json!({"id": "", "kind": "group", "name": "5 Dec demo", "members": members})).unwrap();
    let room = r.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned();
    call(&r, &Caller::Local, "addRoomPerson", json!({"room": room, "person": "sam"})).await.unwrap();
    let phone = r.device("sam-phone", Some("sam"));
    (r, room, phone)
}

fn open(r: &Rig) -> Vec<Entry> {
    r.hub.store.pending_room_invites()
}

async fn propose(r: &Rig, phone: &Caller, room: &str, name: &str) -> anyhow::Result<Value> {
    call(r, phone, "proposeRoomInvite", json!({"room": room, "name": name, "contact": "x@y.io"})).await
}

fn answer(card: &Entry, option: &str) -> Value {
    json!({"entryId": card.id, "optionId": option})
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn one_card_in_the_room_and_the_feed_and_a_repeat_joins_it() {
    let (r, room, phone) = rig().await;
    let v = propose(&r, &phone, &room, "Ben").await.unwrap();
    assert_eq!(v, json!({"proposed": true, "repeat": false}));
    let again = propose(&r, &phone, &room, " ben ").await.unwrap();
    assert_eq!(again["repeat"], true, "a double submit joins the open card");
    let cards = open(&r);
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].bot_id, room, "stored in the room, never in an agent's chat");
    assert_eq!(cards[0].data["approver"], "owner");
    assert_eq!(cards[0].data["roomInvite"]["agents"], json!(["house"]), "only what she was given, not coder");
    let asks = call(&r, &Caller::Local, "feedAsks", json!({})).await.unwrap();
    assert_eq!(asks["asks"].as_array().unwrap().len(), 1, "Your turn shows it");
    // The room shows a pointer that waits on the owner, with no buttons for her.
    let h = call(&r, &phone, "history", json!({"botId": room})).await.unwrap();
    let pointers: Vec<&Value> =
        h["entries"].as_array().unwrap().iter().filter(|e| e["data"]["notice"] == "roomCardWaiting").collect();
    assert_eq!(pointers.len(), 1);
    let d = &pointers[0]["data"];
    assert_eq!(
        (d["waitingOn"].as_str(), d["invitee"].as_str(), d["proposer"].as_str()),
        (Some("owner"), Some("Ben"), Some("A guest"))
    );
    assert!(d.get("card").is_none(), "no buttons for her: {d}");
    assert!(d.get("reason").is_none() && d["kind"] == "roomInvite", "a proposal says kind, not reason: {d}");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_person_not_seated_or_the_owner_cannot_propose() {
    let (r, room, phone) = rig().await;
    call(&r, &Caller::Local, "removeRoomPerson", json!({"room": room, "person": "sam"})).await.unwrap();
    let e = propose(&r, &phone, &room, "Ben").await.unwrap_err();
    assert!(e.is::<NotAllowed>(), "{e:#}");
    let e = propose(&r, &Caller::Local, &room, "Ben").await.unwrap_err();
    assert!(e.is::<NotAllowed>(), "the owner has his own invite sheet: {e:#}");
    assert!(open(&r).is_empty());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_cap_and_the_blank_name() {
    let (r, room, phone) = rig().await;
    assert!(propose(&r, &phone, &room, "  ").await.is_err());
    for i in 0..CAP {
        propose(&r, &phone, &room, &format!("Guest {i}")).await.unwrap();
    }
    let e = propose(&r, &phone, &room, "One too many").await.unwrap_err();
    assert!(e.is::<NotAllowed>(), "{e:#}");
    assert_eq!(open(&r).len(), CAP);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_member_can_never_answer_it_and_not_now_closes_once_and_the_room_is_told() {
    let (r, room, phone) = rig().await;
    propose(&r, &phone, &room, "Ben").await.unwrap();
    let card = open(&r).remove(0);
    let e = call(&r, &phone, "respondPermission", answer(&card, "allow")).await.unwrap_err();
    assert!(e.is::<NotAllowed>(), "{e:#}");
    assert_eq!(open(&r).len(), 1, "still waiting on the owner");
    assert_eq!(r.hub.store.invite_rooms_todo().len(), 0, "nothing was invited");
    call(&r, &Caller::Local, "respondPermission", answer(&card, "notnow")).await.unwrap();
    call(&r, &Caller::Local, "respondPermission", answer(&card, "notnow")).await.unwrap();
    assert!(open(&r).is_empty());
    assert_eq!(r.hub.store.entry(&card.id).unwrap().data["selected"], "notnow");
    let h = call(&r, &phone, "history", json!({"botId": room})).await.unwrap();
    let texts: Vec<&str> = h["entries"].as_array().unwrap().iter().filter_map(|e| e["data"]["text"].as_str()).collect();
    assert!(texts.iter().any(|t| t.contains("said not now to inviting Ben")), "{texts:?}");
    assert!(h["entries"].as_array().unwrap().iter().all(|e| e["kind"] != "notice"), "the pointer closed");
    // Asked again after the answer, it is a new card.
    propose(&r, &phone, &room, "Ben").await.unwrap();
    assert_eq!(open(&r).len(), 1);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn let_them_in_gives_room_only_access_and_nothing_outside_the_room_and_keeps_no_link() {
    let (r, room, phone) = rig().await;
    let _core = Core::start_stepped(&r);
    propose(&r, &phone, &room, "Ben").await.unwrap();
    let card = open(&r).remove(0);
    let said = card.data["detail"].as_str().unwrap();
    assert!(said.contains("can use house here, up to $10 a month"), "the card names exactly what they get: {said}");
    assert!(!said.contains("coder"), "never an agent she was not given: {said}");
    let made = call(&r, &Caller::Local, "respondPermission", answer(&card, "allow")).await.unwrap();
    let invite = made["inviteId"].as_str().unwrap().to_owned();
    let ben = made["personId"].as_str().unwrap().to_owned();
    assert_eq!(r.hub.store.invite_rooms(&invite), vec![room.clone()], "this room only");
    assert!(r.hub.store.invite(&invite).unwrap().agents.is_empty(), "the invite itself gives no agent");
    // No grant outside the room: neither agent is theirs as a given one, and the one allow is this room's.
    for agent in ["house", "coder"] {
        assert!(!roles::may_use(&ben, agent).await, "{agent}: no grant of their own");
    }
    assert_eq!(room_access::standing(&ben, "house", &room).await, Some(Standing::Allowed));
    let elsewhere = room_access::standing(&ben, "house", "some-other-room").await;
    assert!(!elsewhere.is_some_and(Standing::may_run), "another room: at most a reader, never a turn: {elsewhere:?}");
    let allows = room_access::list(&r.hub.store);
    assert_eq!(allows.len(), 1, "{allows:?}");
    assert_eq!((allows[0]["room"].as_str(), allows[0]["agent"].as_str()), (Some(room.as_str()), Some("house")));
    assert!(made["link"].is_string() && made["contact"] == "x@y.io", "the owner's answer carries the link to share");
    let stored = r.hub.store.entry(&card.id).unwrap().data;
    assert_eq!(stored["status"], "answered");
    assert_eq!(stored["roomInvite"]["inviteId"], invite);
    let link = made["link"].as_str().unwrap();
    let token = link.rsplit("t=").next().unwrap();
    assert!(token.len() > 16 && !stored.to_string().contains(token), "the link is a password: the card never keeps it");
    // Once their device proves the invite, they sit in the room (the allow counts as the seat).
    let listed = [Listed {
        membership_id: "mem_ben".into(),
        user_id: "user_ben".into(),
        invite_id: invite.clone(),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
    let device = r.unproven_device("ben-phone", Some(&ben));
    call(&r, &device, "proveInvite", json!({"inviteId": invite, "token": token})).await.unwrap();
    crate::chat::invite_rooms::reconcile(r.hub.clone()).await;
    assert!(r.hub.store.room_open_people(&room).contains(&ben), "seated by the allow");
    // Answered twice: nothing more is made.
    let again = call(&r, &Caller::Local, "respondPermission", answer(&card, "allow")).await.unwrap();
    assert_eq!(again, json!({"closed": true}));
    assert_eq!(room_access::list(&r.hub.store).len(), 1);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn without_the_core_let_them_in_is_refused_and_the_card_waits() {
    let (r, room, phone) = rig().await;
    propose(&r, &phone, &room, "Ben").await.unwrap();
    let card = open(&r).remove(0);
    let e = call(&r, &Caller::Local, "respondPermission", answer(&card, "allow")).await.unwrap_err();
    assert!(format!("{e:#}").contains("needs the Kith core"), "{e:#}");
    assert_eq!(open(&r).len(), 1, "still waiting; nothing was made");
    assert!(r.hub.store.invites().unwrap().iter().all(|i| i.person_id == "sam"), "no invite for Ben");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_name_the_owner_knows_is_seated_not_invited_again() {
    let (r, room, phone) = rig().await;
    call(&r, &Caller::Local, "createInvite", json!({"name": "Ben", "agents": {"house": "member"}})).await.unwrap();
    propose(&r, &phone, &room, "ben").await.unwrap();
    let card = open(&r).remove(0);
    assert_eq!(card.data["roomInvite"]["known"], "ben", "the card says it is one of his people");
    let done = call(&r, &Caller::Local, "respondPermission", answer(&card, "allow")).await.unwrap();
    assert_eq!(done["seated"], true);
    assert!(done.get("inviteId").is_none(), "no second invite");
    assert!(r.hub.store.room_open_people(&room).contains(&"ben".to_owned()));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn leaving_a_removal_and_a_revoke_close_her_proposals() {
    let (r, room, phone) = rig().await;
    propose(&r, &phone, &room, "Ben").await.unwrap();
    call(&r, &phone, "leaveRoom", json!({"room": room})).await.unwrap();
    assert!(open(&r).is_empty(), "left");
    call(&r, &Caller::Local, "addRoomPerson", json!({"room": room, "person": "sam"})).await.unwrap();
    propose(&r, &phone, &room, "Ben").await.unwrap();
    call(&r, &Caller::Local, "removeRoomPerson", json!({"room": room, "person": "sam"})).await.unwrap();
    assert!(open(&r).is_empty(), "removed by the owner");
    call(&r, &Caller::Local, "addRoomPerson", json!({"room": room, "person": "sam"})).await.unwrap();
    propose(&r, &phone, &room, "Ben").await.unwrap();
    crate::api::people::cut_off(&r.hub, "sam").await;
    assert!(open(&r).is_empty(), "revoked");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_answer_asks_again_when_her_agent_was_taken_away_while_it_waited() {
    let (r, room, phone) = rig().await;
    propose(&r, &phone, &room, "Ben").await.unwrap();
    let card = open(&r).remove(0);
    call(&r, &Caller::Local, "setPersonAccess", json!({"personId": "sam", "agents": {}})).await.unwrap();
    let v = call(&r, &Caller::Local, "respondPermission", answer(&card, "allow")).await.unwrap();
    assert_eq!(v, json!({"closed": true}));
    assert_eq!(r.hub.store.entry(&card.id).unwrap().data["status"], "cancelled");
    assert!(r.hub.store.invite_rooms_todo().is_empty(), "no invite for someone who can no longer vouch");
}

/// Nobody is given anything: what [`crate::chat::room_post::seat_now`] then sees is the room allow alone.
struct NoneGiven;

impl crate::api::authority::Authority for NoneGiven {
    fn granted(&self, _person: &str, _agent: &str) -> bool {
        false
    }
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_seat_by_an_allow_goes_when_the_allowed_agent_leaves_the_room() {
    let (r, room, phone) = rig().await;
    let _core = Core::start_stepped(&r);
    propose(&r, &phone, &room, "Ben").await.unwrap();
    let card = open(&r).remove(0);
    let made = call(&r, &Caller::Local, "respondPermission", answer(&card, "allow")).await.unwrap();
    let ben = made["personId"].as_str().unwrap().to_owned();
    call(&r, &Caller::Local, "addRoomPerson", json!({"room": room, "person": ben})).await.unwrap();
    let ids = vec![ben.clone()];
    let seat = crate::chat::room_people::live_seat(&r.hub.store, &ben, &room).await;
    assert!(seat.is_some(), "seated by the allow on house");
    assert!(crate::chat::room_post::seat_now(&NoneGiven, &r.hub.store, &ben, &ids, &room).is_some());
    // The owner takes house out of the room: the allow was for house here, so nothing seats Ben any more.
    call(&r, &Caller::Local, "updateBot", json!({"id": room, "members": [r.owner_bot("coder")]})).await.unwrap();
    assert!(crate::chat::room_people::live_seat(&r.hub.store, &ben, &room).await.is_none(), "the seat outlived house");
    assert!(crate::chat::room_post::seat_now(&NoneGiven, &r.hub.store, &ben, &ids, &room).is_none());
    assert!(!crate::chat::room_people::room_member_may(&r.hub.store, &ben, &room).await);
    // house back in the room: the core still has the allow, so the seat is back.
    let both = json!([r.owner_bot("house"), r.owner_bot("coder")]);
    call(&r, &Caller::Local, "updateBot", json!({"id": room, "members": both})).await.unwrap();
    assert!(crate::chat::room_people::live_seat(&r.hub.store, &ben, &room).await.is_some());
    // A live check that read the core before the owner takes the allow back can't write it back (its epoch moved).
    let taken = room_access::epoch(&room);
    let remove = json!({"room": room, "person": ben, "agent": "house", "remove": true});
    let mut bens = r.tapped_bot(&ben);
    call(&r, &Caller::Local, "roomGrants", remove).await.unwrap();
    assert!(rechecked(&mut bens), "taking the allow back ends what runs in the room's project");
    assert!(crate::chat::room_post::seat_now(&NoneGiven, &r.hub.store, &ben, &ids, &room).is_none(), "taken back");
    let house: std::collections::BTreeSet<String> = ["house".to_owned()].into();
    room_access::note_allowed(&room, &ids, &house, taken);
    let agents = vec!["house".to_owned(), "coder".to_owned()];
    assert!(!room_access::allowed_now(&ids, &room, &agents), "a stale check wrote the allow back");
    assert!(crate::chat::room_post::seat_now(&NoneGiven, &r.hub.store, &ben, &ids, &room).is_none());
}
