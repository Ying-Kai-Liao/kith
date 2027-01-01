//! A person's @ of an agent they were not given, held for the owner (multi-agent people, host half): the card is in the room
//! and the owner's Feed, never in the agent's chat; only the owner answers it; a second @ joins it; the room shows who it waits
//! on and no buttons; a join or a revoke closes it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::Caller;
use super::dispatch;
use super::rig::Rig;
use crate::agent::hq;
use crate::chat::room_people::FLAG;
use crate::chat::room_turn::RoomBasis;
use crate::chat::uploads::{self, Uploader};
use crate::chat::{group, room_hold};
use crate::remote::members::{self, Listed};
use crate::store::{BotConfig, Entry, EntryKind, Lane};
use serde_json::{Value, json};

async fn call(r: &Rig, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, &Caller::Local, method, b).await
}

/// Sam holds `house` and sits in a room with it; `coder` is in the room too and was not given to him.
async fn rig() -> (Rig, BotConfig, BotConfig, i64) {
    let r = Rig::new().await;
    r.hub.store.kv_set(FLAG, "on").unwrap();
    let made = call(&r, "createInvite", json!({"name": "Sam", "agents": {"house": "member"}})).await.unwrap();
    let listed = [Listed {
        membership_id: "mem_sam".into(),
        user_id: "user_sam".into(),
        invite_id: made["inviteId"].as_str().unwrap().to_owned(),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
    let (house, coder) = (r.owner_bot("house"), r.owner_bot("coder"));
    let cfg: BotConfig = serde_json::from_value(
        json!({"id": "", "kind": "group", "name": "5 Dec demo", "members": [house, coder.clone()]}),
    )
    .unwrap();
    let room = r.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned();
    let added = call(&r, "addRoomPerson", json!({"room": room, "person": "sam"})).await.unwrap();
    let rgen = added["gen"].as_i64().unwrap();
    let (room_cfg, coder_cfg) = {
        let cfg = |id: &str| r.hub.store.bot(id).unwrap().unwrap().config;
        (cfg(&room), cfg(&coder))
    };
    (r, room_cfg, coder_cfg, rgen)
}

fn said(r: &Rig, room: &BotConfig, text: &str) -> String {
    r.hub
        .add_entry(&Lane::main(&room.id), EntryKind::User, 5, &json!({"text": text, "sender": {"person": "sam"}}))
        .unwrap()
        .id
}

fn holds(r: &Rig) -> Vec<Entry> {
    r.hub.store.pending_room_holds()
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_card_is_in_the_room_and_the_owners_feed_never_in_the_agents_chat() {
    let (r, room, coder, rgen) = rig().await;
    let m = said(&r, &room, "@coder can the PDF carry our logo?");
    room_hold::hold(&r.hub, &room, &coder, "sam", std::slice::from_ref(&m), rgen).await;
    let all = holds(&r);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].bot_id, room.id, "stored under the room");
    assert!(
        r.hub.store.messages_after(&Lane::main(&coder.id), 0, 50).unwrap().is_empty(),
        "nothing in the agent's chat"
    );
    assert_eq!(all[0].data["approver"], "owner");
    assert!(all[0].data["detail"].as_str().unwrap().contains("$10 a month"), "the amount is on the card");
    let asks = call(&r, "feedAsks", json!({})).await.unwrap();
    assert_eq!(asks["asks"].as_array().unwrap().len(), 1, "Your turn shows it");
    assert!(room_hold::held_for(&r.hub.store.entry(&m).unwrap(), &coder.id), "the agent never shows the message");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_double_at_makes_one_card_and_a_member_cannot_answer_it() {
    let (r, room, coder, rgen) = rig().await;
    let (a, b) = (said(&r, &room, "@coder one"), said(&r, &room, "@coder two"));
    room_hold::hold(&r.hub, &room, &coder, "sam", std::slice::from_ref(&a), rgen).await;
    room_hold::hold(&r.hub, &room, &coder, "sam", std::slice::from_ref(&b), rgen).await;
    let all = holds(&r);
    assert_eq!(all.len(), 1, "one hold per room, person and agent");
    assert_eq!(all[0].data["roomAllow"]["entryIds"], json!([a, b]), "both lines ride on it");
    let sam = r.device("sam-phone", Some("sam"));
    let e = dispatch(&r.hub, &sam, "respondPermission", json!({"entryId": all[0].id, "optionId": "allow"}))
        .await
        .unwrap_err();
    assert!(e.is::<super::devices::NotAllowed>(), "{e:#}");
    assert_eq!(holds(&r).len(), 1, "still waiting on the owner");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_room_shows_who_it_waits_on_and_no_buttons() {
    let (r, room, coder, rgen) = rig().await;
    let m = said(&r, &room, "@coder hi");
    room_hold::hold(&r.hub, &room, &coder, "sam", &[m], rgen).await;
    let v = dispatch(&r.hub, &r.device("sam-phone", Some("sam")), "history", json!({"botId": room.id})).await.unwrap();
    let pointers: Vec<&Value> =
        v["entries"].as_array().unwrap().iter().filter(|e| e["data"]["notice"] == "roomCardWaiting").collect();
    assert_eq!(pointers.len(), 1, "visible while its card is pending");
    let data = &pointers[0]["data"];
    assert_eq!(data["waitingOn"], "owner");
    assert!(data.get("card").is_none() && data["ask"].is_null(), "no buttons for her: {data}");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_pointer_says_hold_and_the_owners_no_reaches_her_as_declined() {
    let (r, room, coder, rgen) = rig().await;
    let m = said(&r, &room, "@coder hi");
    room_hold::hold(&r.hub, &room, &coder, "sam", &[m], rgen).await;
    let pointer = r.hub.store.room_pointers_of(&holds(&r)[0].id).remove(0);
    let ev = |p: &Entry| json!({"type": "entry", "rev": p.rev, "entry": p});
    let shown = crate::api::roles::event_for(&r.hub.store, Some("sam"), ev(&pointer)).unwrap();
    assert_eq!(shown["entry"]["data"]["reason"], "hold", "{shown}");
    assert!(shown["entry"]["data"].get("outcome").is_none(), "still waiting");
    call(&r, "respondPermission", json!({"entryId": holds(&r)[0].id, "optionId": "notnow"})).await.unwrap();
    let closed = r.hub.store.entry(&pointer.id).unwrap();
    let shown = crate::api::roles::event_for(&r.hub.store, Some("sam"), ev(&closed)).unwrap();
    assert_eq!(shown["entry"]["data"]["outcome"], "declined", "{shown}");
    assert_eq!(shown["entry"]["data"]["reason"], "hold");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn not_now_closes_the_hold_once_and_the_room_is_told() {
    let (r, room, coder, rgen) = rig().await;
    let m = said(&r, &room, "@coder hi");
    room_hold::hold(&r.hub, &room, &coder, "sam", std::slice::from_ref(&m), rgen).await;
    let hold = holds(&r).remove(0);
    let said_no = json!({"entryId": hold.id, "optionId": "notnow"});
    call(&r, "respondPermission", said_no.clone()).await.unwrap();
    // The same answer from a second device changes nothing.
    call(&r, "respondPermission", said_no).await.unwrap();
    assert!(holds(&r).is_empty());
    assert_eq!(r.hub.store.entry(&hold.id).unwrap().data["selected"], "notnow");
    assert!(room_hold::held_for(&r.hub.store.entry(&m).unwrap(), &coder.id), "the agent never sees it");
    // A new @ after the answer may be held again.
    let n = said(&r, &room, "@coder again");
    room_hold::hold(&r.hub, &room, &coder, "sam", &[n], rgen).await;
    assert_eq!(holds(&r).len(), 1);
}

/// A new upload folder in `room`.
fn put(room: &BotConfig) -> String {
    let id = uuid::Uuid::new_v4().to_string();
    uploads::append(&uploads::root(room), &id, "a.txt", 0, b"x", true, Uploader::Owner).unwrap();
    id
}

/// A message of Sam's, stamped `rgen`, with the attachments `ids`.
fn attached(r: &Rig, room: &BotConfig, ids: &[&str], rgen: i64) -> String {
    let files: Vec<Value> = ids.iter().map(|id| json!({"id": id, "name": "a.txt", "size": 1})).collect();
    let data = json!({"text": "@coder see this", "attachments": files, "sender": {"person": "sam"}});
    r.hub.store.insert_entry_from_gen(&Lane::main(&room.id), EntryKind::User, 5, &data, 5, rgen).unwrap().id
}

/// The upload folders (by id, sorted) a room turn of `agent` is launched with.
fn given(r: &Rig, room: &BotConfig, agent: &str) -> Vec<String> {
    let basis = RoomBasis::read(&r.hub.store, &room.id);
    let mut ids: Vec<String> = hq::room_files(&r.hub.store, Some(&basis), agent)
        .iter()
        .map(|d| d.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    ids.sort();
    ids
}

fn sorted(ids: &[&String]) -> Vec<String> {
    let mut ids: Vec<String> = ids.iter().map(|id| (*id).clone()).collect();
    ids.sort();
    ids
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_held_messages_files_open_for_the_agent_only_once_the_owner_allows() {
    let (r, room, coder, rgen) = rig().await;
    // The other agent of the room.
    let house = room.members.iter().find(|m| **m != coder.id).unwrap().clone();
    let (only_held, again, both) = (put(&room), put(&room), put(&room));
    attached(&r, &room, &[&both], rgen);
    let (a, b) = (attached(&r, &room, &[&only_held, &both], rgen), attached(&r, &room, &[&again], rgen));
    room_hold::hold(&r.hub, &room, &coder, "sam", std::slice::from_ref(&a), rgen).await;
    room_hold::hold(&r.hub, &room, &coder, "sam", std::slice::from_ref(&b), rgen).await;

    assert_eq!(given(&r, &room, &coder.id), sorted(&[&both]), "also on a line it may read");
    assert_eq!(given(&r, &room, &house), sorted(&[&only_held, &again, &both]), "not held from the other agent");
    // Held from the agent, not from the person who is in the room.
    assert!(r.hub.store.seen_attachment(&room.id, &only_held, rgen));

    // What the owner's Allow runs: the marks are off before the turn is sent.
    assert!(group::run_held(&r.hub, &room.id, &coder.id, "sam", &["sam".into()], rgen, &[a, b]).unwrap());
    assert_eq!(given(&r, &room, &coder.id), sorted(&[&only_held, &again, &both]));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_held_messages_files_stay_closed_after_not_now() {
    let (r, room, coder, rgen) = rig().await;
    let file = put(&room);
    let m = attached(&r, &room, &[&file], rgen);
    room_hold::hold(&r.hub, &room, &coder, "sam", &[m], rgen).await;
    call(&r, "respondPermission", json!({"entryId": holds(&r)[0].id, "optionId": "notnow"})).await.unwrap();
    assert_eq!(given(&r, &room, &coder.id), [] as [String; 0]);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_join_in_between_closes_the_card_with_room_changed() {
    let (r, room, coder, rgen) = rig().await;
    let m = said(&r, &room, "@coder hi");
    room_hold::hold(&r.hub, &room, &coder, "sam", std::slice::from_ref(&m), rgen).await;
    let hold = holds(&r).remove(0);
    room_hold::room_changed(&r.hub, &room.id, rgen + 1);
    assert!(holds(&r).is_empty());
    let closed = r.hub.store.entry(&hold.id).unwrap().data;
    assert_eq!(closed["status"], "cancelled");
    assert!(closed["outcome"].as_str().unwrap().contains("ask again"));
    assert!(!room_hold::held_for(&r.hub.store.entry(&m).unwrap(), &coder.id), "free to be asked again");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_revoke_drops_her_holds() {
    let (r, room, coder, rgen) = rig().await;
    let m = said(&r, &room, "@coder hi");
    room_hold::hold(&r.hub, &room, &coder, "sam", &[m], rgen).await;
    assert_eq!(holds(&r).len(), 1);
    crate::api::people::cut_off(&r.hub, "sam").await;
    assert!(holds(&r).is_empty(), "held messages vanish on revoke");
}
