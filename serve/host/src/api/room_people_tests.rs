//! People in a group room (rooms with people, slice A), against a real kith-auth in a temp folder: the owner's three
//! methods, the gen each step takes, the live `room_member_may`, and a revoke that writes no room row.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::access_core_tests::Core;
use super::devices::Caller;
use super::dispatch;
use super::rig::Rig;
use crate::chat::room_people::{self, FLAG};
use crate::remote::members::{self, Listed};
use serde_json::{Value, json};

async fn call(r: &Rig, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, &Caller::Local, method, b).await
}

/// Sam, let in with `agents` (agent -> role).
async fn sam_with(r: &Rig, agents: Value) {
    let made = call(r, "createInvite", json!({"name": "Sam", "agents": agents})).await.unwrap();
    let listed = [Listed {
        membership_id: "mem_sam".into(),
        user_id: "user_sam".into(),
        invite_id: made["inviteId"].as_str().unwrap().to_owned(),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
}

/// A group room of the owner's bots of `agents`.
fn room_of(r: &Rig, agents: &[&str]) -> String {
    let members: Vec<String> = agents.iter().map(|a| r.owner_bot(a)).collect();
    let cfg = serde_json::from_value(json!({"id": "", "kind": "group", "name": "Crew", "members": members})).unwrap();
    r.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned()
}

fn flag_on(r: &Rig) {
    r.hub.store.kv_set(FLAG, "on").unwrap();
}

async fn add(r: &Rig, room: &str, person: &str) -> anyhow::Result<Value> {
    call(r, "addRoomPerson", json!({"room": room, "person": person})).await
}

async fn remove(r: &Rig, room: &str, person: &str) -> anyhow::Result<Value> {
    call(r, "removeRoomPerson", json!({"room": room, "person": person})).await
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn adding_is_refused_while_the_setting_is_off_and_taking_out_is_not() {
    let r = Rig::new().await;
    r.hub.store.kv_set(FLAG, "off").unwrap();
    sam_with(&r, json!({"house": "member"})).await;
    let room = room_of(&r, &["house"]);
    let e = add(&r, &room, "sam").await.unwrap_err();
    assert!(format!("{e:#}").contains("aren't turned on"), "{e:#}");
    assert_eq!(r.hub.store.room_stays(&room), vec![]);
    assert_eq!(remove(&r, &room, "sam").await.unwrap()["changed"], false, "nobody to take out, still fine");
    let listed = call(&r, "roomPeople", json!({"room": room})).await.unwrap();
    assert_eq!(listed, json!({"enabled": false, "gen": 0, "people": []}));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_setting_is_on_unless_it_is_set_off() {
    let r = Rig::new().await;
    assert!(room_people::enabled(&r.hub.store), "on by default");
    r.hub.store.kv_set(FLAG, "off").unwrap();
    assert!(!room_people::enabled(&r.hub.store));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_add_and_a_remove_each_take_one_gen_and_a_re_add_opens_a_new_stay() {
    let r = Rig::new().await;
    flag_on(&r);
    sam_with(&r, json!({"house": "member"})).await;
    let room = room_of(&r, &["house"]);

    let first = add(&r, &room, "sam").await.unwrap();
    assert_eq!(first["changed"], true);
    let g1 = first["gen"].as_i64().unwrap();
    let line = r.hub.store.entries_since(0, 100).unwrap().into_iter().find(|e| e.seq == g1).unwrap();
    assert_eq!(line.data["notice"], "personJoined", "the gen is the seq of the join line in the room");
    assert_eq!(line.bot_id, room);

    let repeat = add(&r, &room, "sam").await.unwrap();
    assert_eq!(repeat, json!({"gen": g1, "changed": false}), "a repeat takes no second gen");

    let left = remove(&r, &room, "sam").await.unwrap();
    let g2 = left["gen"].as_i64().unwrap();
    assert!(left["changed"] == true && g2 > g1);
    assert_eq!(remove(&r, &room, "sam").await.unwrap(), json!({"gen": g2, "changed": false}), "no second leave");

    let again = add(&r, &room, "sam").await.unwrap();
    let g3 = again["gen"].as_i64().unwrap();
    assert!(g3 > g2);
    let listed = call(&r, "roomPeople", json!({"room": room})).await.unwrap();
    assert_eq!(listed["gen"], g3);
    assert_eq!(
        listed["people"],
        json!([
            {"person": "sam", "joinedGen": g1, "leftGen": g2},
            {"person": "sam", "joinedGen": g3, "leftGen": null},
        ])
    );
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_person_not_granted_any_agent_of_the_room_is_refused_and_so_is_the_owner() {
    let r = Rig::new().await;
    flag_on(&r);
    sam_with(&r, json!({"house": "member"})).await;
    let none = room_of(&r, &["money"]);
    let e = add(&r, &none, "sam").await.unwrap_err();
    assert!(format!("{e:#}").contains("isn't granted any agent"), "{e:#}");
    // One agent of the room is enough: the other is met in the room as its reader.
    let both = room_of(&r, &["house", "money"]);
    add(&r, &both, "sam").await.unwrap();
    remove(&r, &both, "sam").await.unwrap();
    for who in ["kai", "owner", "", "room-abc", "nobody"] {
        assert!(add(&r, &both, who).await.is_err(), "{who:?} must not become a room person");
    }
    assert!(r.hub.store.room_stays(&none).is_empty(), "nothing was written");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_room_takes_people_only_with_kith_agents_in_it() {
    let r = Rig::new().await;
    flag_on(&r);
    sam_with(&r, json!({"house": "member"})).await;
    // Not a group at all.
    let bot = r.owner_bot("house");
    assert!(add(&r, &bot, "sam").await.is_err());
    // A group of plain bots: no Kith agent, so nothing for a revoke to fail in `room_member_may`.
    let plain_ids: Vec<String> = ["a", "b"]
        .iter()
        .map(|id| {
            let cfg =
                serde_json::from_value(json!({"id": "", "name": id, "backend": "claude", "cwd": "/tmp"})).unwrap();
            r.hub.create_native_row(cfg).unwrap()["id"].as_str().unwrap().to_owned()
        })
        .collect();
    let plain = r
        .hub
        .create_bot(
            serde_json::from_value(json!({"id": "", "kind": "group", "name": "P", "members": plain_ids})).unwrap(),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let e = add(&r, &plain, "sam").await.unwrap_err();
    assert!(format!("{e:#}").contains("takes only Kith agents"), "{e:#}");
    // A Kith agent beside a plain bot is no better.
    let mixed = r
        .hub
        .create_bot(
            serde_json::from_value(
                json!({"id": "", "kind": "group", "name": "M", "members": [plain_ids[0].clone(), bot]}),
            )
            .unwrap(),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(add(&r, &mixed, "sam").await.is_err());
    assert!(!room_people::room_member_may(&r.hub.store, "sam", &plain).await);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_agent_may_join_a_room_with_people_that_one_of_them_lacks() {
    let r = Rig::new().await;
    flag_on(&r);
    sam_with(&r, json!({"house": "member"})).await;
    let room = room_of(&r, &["house"]);
    let money = r.owner_bot("money");
    let house_bot = r.hub.store.bot(&room).unwrap().unwrap().config.members[0].clone();
    add(&r, &room, "sam").await.unwrap();

    // Sam lacks money: it joins, and he meets it as its reader (`room_access`).
    call(&r, "updateBot", json!({"id": room, "members": [house_bot.clone(), money.clone()]})).await.unwrap();
    assert_eq!(r.hub.store.bot(&room).unwrap().unwrap().config.members.len(), 2);
    call(&r, "updateBot", json!({"id": room, "members": [house_bot.clone()]})).await.unwrap();

    // The same edit through a path that checked nothing is refused too.
    let e = r.hub.update_bot(&json!({"id": room, "members": [house_bot, money]})).unwrap_err();
    assert!(format!("{e:#}").contains("check again"), "{e:#}");

    // Once Sam holds money, the agent may join; and an edit that adds nothing never needed a check.
    call(&r, "setPersonAccess", json!({"personId": "sam", "agents": {"house": "member", "money": "member"}}))
        .await
        .unwrap();
    call(&r, "updateBot", json!({"id": room, "members": [house_bot, money]})).await.unwrap();
    assert_eq!(r.hub.store.bot(&room).unwrap().unwrap().config.members.len(), 2);
    call(&r, "updateBot", json!({"id": room, "name": "Crew 2"})).await.unwrap();
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_revoke_writes_no_room_row_and_its_undo_gives_back_exactly_what_was_there() {
    let r = Rig::new().await;
    flag_on(&r);
    sam_with(&r, json!({"house": "member"})).await;
    let room = room_of(&r, &["house"]);
    add(&r, &room, "sam").await.unwrap();
    remove(&r, &room, "sam").await.unwrap();
    add(&r, &room, "sam").await.unwrap();
    let before = (r.hub.store.room_stays(&room), r.hub.store.room_gen(&room));
    assert!(room_people::room_member_may(&r.hub.store, "sam", &room).await);

    call(&r, "revokePerson", json!({"personId": "sam"})).await.unwrap();
    assert_eq!((r.hub.store.room_stays(&room), r.hub.store.room_gen(&room)), before, "a revoke writes no room row");
    assert!(!room_people::room_member_may(&r.hub.store, "sam", &room).await, "revoked: no longer may, live");

    call(&r, "unrevokePerson", json!({"personId": "sam"})).await.unwrap();
    assert_eq!((r.hub.store.room_stays(&room), r.hub.store.room_gen(&room)), before, "undo leaves them as they were");
    assert!(room_people::room_member_may(&r.hub.store, "sam", &room).await, "undone: may again");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn room_member_may_needs_an_open_stay_and_one_agent_live() {
    let r = Rig::new().await;
    flag_on(&r);
    sam_with(&r, json!({"house": "member", "money": "member"})).await;
    let room = room_of(&r, &["house", "money"]);
    assert!(!room_people::room_member_may(&r.hub.store, "sam", &room).await, "granted, but never let in");
    add(&r, &room, "sam").await.unwrap();
    assert!(room_people::room_member_may(&r.hub.store, "sam", &room).await);
    // A grant taken away later closes it for them (the row stays), and putting it back opens it again.
    call(&r, "setPersonAccess", json!({"personId": "sam", "agents": {"house": "member"}})).await.unwrap();
    assert!(room_people::room_member_may(&r.hub.store, "sam", &room).await, "lost money, still holds house");
    call(&r, "setPersonAccess", json!({"personId": "sam", "agents": {}})).await.unwrap();
    assert!(!room_people::room_member_may(&r.hub.store, "sam", &room).await, "lost every agent");
    assert_eq!(r.hub.store.room_open_people(&room), ["sam"], "the stay itself is untouched");
    call(&r, "setPersonAccess", json!({"personId": "sam", "agents": {"house": "member", "money": "member"}}))
        .await
        .unwrap();
    assert!(room_people::room_member_may(&r.hub.store, "sam", &room).await);
    remove(&r, &room, "sam").await.unwrap();
    assert!(!room_people::room_member_may(&r.hub.store, "sam", &room).await, "taken out");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_deleted_room_takes_its_people_with_it() {
    let r = Rig::new().await;
    flag_on(&r);
    sam_with(&r, json!({"house": "member"})).await;
    let room = room_of(&r, &["house"]);
    add(&r, &room, "sam").await.unwrap();
    call(&r, "deleteBot", json!({"botId": room})).await.unwrap();
    assert_eq!(r.hub.store.room_stays(&room), vec![]);
    assert_eq!(r.hub.store.room_gen(&room), 0);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_invited_person_cannot_call_the_methods_not_even_for_themselves() {
    let r = Rig::new().await;
    flag_on(&r);
    sam_with(&r, json!({"house": "member"})).await;
    let room = room_of(&r, &["house"]);
    let phone = r.device("sam-phone", Some("sam"));
    for method in ["addRoomPerson", "removeRoomPerson"] {
        let e = dispatch(&r.hub, &phone, method, json!({"room": room, "person": "sam"})).await.unwrap_err();
        assert!(e.is::<super::devices::NotAllowed>(), "{method}: {e:#}");
    }
    assert!(dispatch(&r.hub, &phone, "roomPeople", json!({"room": room})).await.is_err());
    assert_eq!(r.hub.store.room_stays(&room), vec![]);
}

// MARK: a group made with people (`createBot` with a `requestId`)

/// `createBot` of a group of the bots `members` (ids: `owner_bot` makes a new bot each time it is called).
async fn create(r: &Rig, members: &[&str], name: &str, request: Option<&str>) -> anyhow::Result<Value> {
    let mut b = json!({"kind": "group", "name": name, "members": members});
    if let Some(request) = request {
        b["requestId"] = request.into();
    }
    Ok(call(r, "createBot", b).await?["bot"].clone())
}

fn groups(r: &Rig) -> usize {
    r.hub.store.bots().unwrap().iter().filter(|b| !b.deleted && b.config.is_group()).count()
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_group_made_with_a_request_id_is_new_and_the_same_id_answers_it_again() {
    let r = Rig::new().await;
    let house = r.owner_bot("house");
    let house = house.as_str();
    let old = create(&r, &[house], "Old", None).await.unwrap();
    // The same agents, with an id: a group of its own, its name kept.
    let new = create(&r, &[house], "Launch", Some("req-1")).await.unwrap();
    assert_ne!(new["id"], old["id"], "never a group that was there before");
    assert_eq!(new["name"], "Launch");
    // The answer was lost and Create pressed again.
    assert_eq!(create(&r, &[house], "Launch", Some("req-1")).await.unwrap()["id"], new["id"]);
    assert_eq!(groups(&r), 2);
    assert_ne!(create(&r, &[house], "Launch", Some("req-2")).await.unwrap()["id"], new["id"], "another id, another");
    // Without an id the same agents still open a group they share.
    let reopened = create(&r, &[house], "Typed", None).await.unwrap();
    assert_ne!(reopened["name"], "Typed", "no new group: one with these agents is opened");
    assert_eq!(groups(&r), 3);
    // A deleted group is not made again by its old id, and is not answered as if it were there.
    call(&r, "deleteBot", json!({"botId": new["id"]})).await.unwrap();
    assert!(create(&r, &[house], "Launch", Some("req-1")).await.is_err());
    assert_eq!(groups(&r), 2);
    for bad in ["", "a b", &"x".repeat(65)] {
        assert!(create(&r, &[house], "Launch", Some(bad)).await.is_err(), "{bad:?}");
    }
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_request_id_sent_many_times_at_once_makes_one_group() {
    let r = Rig::new().await;
    let house = r.owner_bot("house");
    let cfg: crate::store::BotConfig =
        serde_json::from_value(json!({"id": "", "kind": "group", "name": "Launch", "members": [house]})).unwrap();
    let tries: Vec<_> = (0..8)
        .map(|_| {
            let (hub, cfg) = (r.hub.clone(), cfg.clone());
            tokio::task::spawn_blocking(move || hub.create_requested_group(cfg, "req-1").unwrap()["id"].clone())
        })
        .collect();
    let mut ids = Vec::new();
    for t in tries {
        ids.push(t.await.unwrap());
    }
    ids.dedup();
    assert_eq!((ids.len(), groups(&r)), (1, 1));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn hello_offers_people_in_a_new_group_to_the_owner_while_the_setting_is_on() {
    let r = Rig::new().await;
    assert_eq!(call(&r, "hello", json!({})).await.unwrap()["newGroupPeople"], true);
    r.hub.store.kv_set(FLAG, "off").unwrap();
    assert_eq!(call(&r, "hello", json!({})).await.unwrap()["newGroupPeople"], false);
}

// MARK: who an agent answers while somebody in the group lacks it

/// Whether `agent` starts a turn in `room` for `author` while sam is seated.
async fn answers(r: &Rig, room: &str, author: &str, agent: &str) -> bool {
    crate::agent::bot::live_check(&r.hub, "turn", &["sam".into()], author, agent, room).await.is_ok()
}

/// The apps say "can't use money" about sam and nothing above the owner's box: on the Kith core money still answers the owner,
/// whoever is seated without it, and a paused person stops every agent.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_agent_somebody_in_the_group_lacks_still_answers_the_owner() {
    let r = Rig::new().await;
    flag_on(&r);
    sam_with(&r, json!({"house": "member"})).await;
    let room = room_of(&r, &["house", "money"]);
    add(&r, &room, "sam").await.unwrap();
    assert!(!answers(&r, &room, "owner", "money").await, "before the core: kith-auth's file knows no reader");

    let _core = Core::start_stepped(&r);
    assert!(answers(&r, &room, "owner", "money").await, "sam lacks money, and it answers the owner");
    assert!(!answers(&r, &room, "sam", "money").await, "sam can't use it");
    assert!(answers(&r, &room, "sam", "house").await);
    call(&r, "setPersonAccess", json!({"personId": "sam", "agents": {}})).await.unwrap();
    assert!(answers(&r, &room, "owner", "money").await, "sam has none of the agents");
    assert!(!room_people::room_member_may(&r.hub.store, "sam", &room).await, "and can't open the group");
    call(&r, "revokePerson", json!({"personId": "sam"})).await.unwrap();
    assert!(!answers(&r, &room, "owner", "house").await, "paused: no agent answers");
}
