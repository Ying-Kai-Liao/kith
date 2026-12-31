//! `roomPhoto` and the `photo` of `myRooms` and `people`, through real pulls against the fake cloud and the real
//! `dispatch`: who is given a face, and what each thing that happens to a person or the owner does to the copy kept.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::{Caller, NotAllowed};
use super::dispatch;
use super::rig::Rig;
use crate::chat::files::digest_hex;
use crate::chat::room_people::FLAG;
use crate::remote::cloud;
use crate::remote::crypto::{b64, sha256};
use crate::store::PHOTO_OWNER;
use serde_json::{Value, json};
use std::collections::BTreeMap;

async fn call(r: &Rig, who: &Caller, method: &str, b: Value) -> Value {
    dispatch(&r.hub, who, method, b).await.unwrap()
}

fn picture(label: &str) -> Vec<u8> {
    [&[0xff, 0xd8, 0xff, 0xe0][..], label.as_bytes()].concat()
}

fn hash(label: &str) -> String {
    digest_hex(&sha256(&[&picture(label)]))
}

/// The cloud's side of one computer: the owner and its members, as the next pull lists them.
struct Cloud {
    owner: Value,
    members: BTreeMap<&'static str, Value>,
}

impl Cloud {
    fn has(r: &Rig, label: &str) {
        let answer = json!({"type": "image/jpeg", "data": b64(&picture(label))});
        r.fake.answers.lock().unwrap().insert(format!("/v1/host/photos/{}", hash(label)), answer);
    }

    fn lost(r: &Rig, label: &str) {
        r.fake.answers.lock().unwrap().remove(&format!("/v1/host/photos/{}", hash(label)));
    }

    /// Pulls, and waits for what the pull set going.
    async fn pull(&self, r: &Rig) {
        let members: Vec<&Value> = self.members.values().collect();
        // The phones stay listed: a pull removes a device the cloud no longer grants.
        let grants: Vec<Value> = r
            .hub
            .store
            .devices()
            .unwrap()
            .into_iter()
            .filter_map(|d| {
                let person = d.person_id?;
                Some(json!({"grantId": d.grant_id, "deviceKey": d.key, "userId": format!("user_{person}")}))
            })
            .collect();
        r.set_cloud_state(json!({"owner": self.owner, "memberships": members, "grants": grants, "requests": []}));
        let base = cloud::url(&r.hub.store).unwrap();
        cloud::pull(&r.hub, &base).await.unwrap();
        settle(r).await;
    }

    async fn join(&mut self, r: &Rig, name: &'static str, photo: &str) {
        let made = call(r, &Caller::Local, "createInvite", json!({"name": name, "agents": {"house": "member"}})).await;
        let id = name.to_lowercase();
        Self::has(r, photo);
        self.members.insert(
            name,
            json!({"membershipId": format!("mem_{id}"), "userId": format!("user_{id}"),
                "inviteId": made["inviteId"], "name": name, "photo": hash(photo)}),
        );
        self.pull(r).await;
    }
}

async fn settle(r: &Rig) {
    crate::remote::photos::fetch(&r.hub, &cloud::url(&r.hub.store).unwrap(), false).await;
}

fn room_of(r: &Rig) -> String {
    let members = [r.owner_bot("house")];
    let cfg = serde_json::from_value(json!({"id": "", "kind": "group", "name": "Crew", "members": members})).unwrap();
    r.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned()
}

async fn seat(r: &Rig, room: &str, person: &str) {
    call(r, &Caller::Local, "addRoomPerson", json!({"room": room, "person": person})).await;
}

fn key(r: &Rig, person: &str) -> String {
    r.hub.store.person_key(&[person.to_owned()])
}

/// The bytes `who` is given, or None for the one refusal.
async fn face(r: &Rig, who: &Caller, room: &str, person: Option<&str>) -> Option<Vec<u8>> {
    let mut b = json!({"room": room});
    if let Some(person) = person {
        b["key"] = key(r, person).into();
    }
    match dispatch(&r.hub, who, "roomPhoto", b).await {
        Ok(v) => {
            assert_eq!(v["type"], "image/jpeg");
            Some(crate::remote::crypto::unb64(v["data"].as_str().unwrap()).unwrap())
        }
        Err(e) => {
            assert!(e.is::<NotAllowed>(), "{e:#}");
            assert_eq!(e.to_string(), "There is no photo to show.", "every refusal reads the same");
            None
        }
    }
}

/// A computer with the owner (photo `kai`), Sam and Ann (photos `sam`, `ann`) in one room, and Sam's phone.
async fn seated() -> (Rig, Cloud, String, Caller) {
    let r = Rig::new().await;
    r.hub.store.kv_set(FLAG, "on").unwrap();
    r.auth(&["person", "kai", "name=Kai"]);
    Cloud::has(&r, "kai");
    let mut c = Cloud { owner: json!({"userId": "user_owner", "photo": hash("kai")}), members: BTreeMap::new() };
    c.join(&r, "Sam", "sam").await;
    c.join(&r, "Ann", "ann").await;
    let room = room_of(&r);
    seat(&r, &room, "sam").await;
    seat(&r, &room, "ann").await;
    let phone = r.device("sam-phone", Some("sam"));
    (r, c, room, phone)
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_owner_and_those_seated_see_each_others_faces() {
    let (r, _c, room, phone) = seated().await;
    for who in [&phone, &Caller::Local] {
        assert_eq!(face(&r, who, &room, None).await, Some(picture("kai")));
        assert_eq!(face(&r, who, &room, Some("ann")).await, Some(picture("ann")));
        assert_eq!(face(&r, who, &room, Some("sam")).await, Some(picture("sam")));
    }
    let members = call(&r, &phone, "myRooms", json!({})).await["rooms"][0]["members"].clone();
    assert_eq!(
        members,
        json!([
            {"name": "Kai", "owner": true, "you": false, "photo": hash("kai"), "sky": 2},
            {"name": "Ann", "owner": false, "you": false, "key": key(&r, "ann"), "photo": hash("ann"), "sky": 6},
            {"name": "Sam", "owner": false, "you": true, "key": key(&r, "sam"), "photo": hash("sam"), "sky": 6},
        ])
    );
    let people = call(&r, &Caller::Local, "people", json!({})).await;
    let ann = people["people"].as_array().unwrap().iter().find(|p| p["personId"] == "ann").unwrap();
    assert_eq!((&ann["key"], &ann["photo"]), (&json!(key(&r, "ann")), &json!(hash("ann"))));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_owners_own_photo_and_every_key_reach_the_people_list_when_no_member_has_a_photo() {
    let (r, mut c, _room, _sam) = seated().await;
    for name in ["Sam", "Ann"] {
        c.members.get_mut(name).unwrap()["photo"] = Value::Null;
    }
    c.pull(&r).await;
    assert_eq!(r.hub.store.photo_people(), [] as [String; 0]);
    let listed = call(&r, &Caller::Local, "people", json!({})).await;
    assert_eq!(listed["ownerPhoto"], hash("kai").as_str());
    for row in listed["people"].as_array().unwrap() {
        assert_eq!(row["key"], key(&r, row["personId"].as_str().unwrap()).as_str(), "{row}");
        assert!(row.get("photo").is_none(), "{row}");
    }
    c.owner["photo"] = Value::Null;
    c.pull(&r).await;
    assert!(call(&r, &Caller::Local, "people", json!({})).await.get("ownerPhoto").is_none());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_next_call_after_a_pause_a_removal_or_leaving_the_room_is_given_nothing() {
    for lost in ["paused", "removed", "out of the room"] {
        let (r, mut c, room, sam) = seated().await;
        assert_eq!(face(&r, &sam, &room, Some("ann")).await, Some(picture("ann")), "{lost}");
        match lost {
            "paused" => drop(call(&r, &Caller::Local, "revokePerson", json!({"personId": "sam"})).await),
            "removed" => {
                c.members.remove("Sam");
                c.pull(&r).await;
            }
            _ => drop(call(&r, &Caller::Local, "removeRoomPerson", json!({"room": room, "person": "sam"})).await),
        }
        // Whichever gate answers first.
        for b in [json!({"room": room}), json!({"room": room, "key": key(&r, "ann")})] {
            assert!(dispatch(&r.hub, &sam, "roomPhoto", b).await.is_err(), "{lost}");
        }
    }
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn one_person_has_one_drawn_picture_in_members_people_and_their_messages_even_after_leaving() {
    let (r, mut c, room, sam) = seated().await;
    c.join(&r, "Ines", "ines").await;
    seat(&r, &room, "ines").await;
    let ines = r.device("ines-phone", Some("ines"));
    let stay = call(&r, &ines, "myRooms", json!({})).await["rooms"][0]["stay"].clone();
    let sent = call(&r, &ines, "send", json!({"botId": room, "text": "hello", "stay": stay})).await;
    assert_eq!(sent["entry"]["data"]["sender"]["sky"], 0, "user_ines");
    let members = call(&r, &sam, "myRooms", json!({})).await["rooms"][0]["members"].clone();
    let listed = members.as_array().unwrap().iter().find(|m| m["key"] == key(&r, "ines").as_str()).unwrap();
    assert_eq!(listed["sky"], 0);
    let people = call(&r, &Caller::Local, "people", json!({})).await;
    let row = people["people"].as_array().unwrap().iter().find(|p| p["personId"] == "ines").unwrap();
    assert_eq!((&row["sky"], &people["ownerSky"]), (&json!(0), &json!(2)));
    // Gone from the room, and so from members: their line still says it.
    call(&r, &Caller::Local, "removeRoomPerson", json!({"room": room, "person": "ines"})).await;
    let history = call(&r, &sam, "history", json!({"botId": room})).await;
    let line = history["entries"].as_array().unwrap().iter().find(|e| e["data"]["text"] == "hello").unwrap();
    assert_eq!(line["data"]["sender"]["sky"], 0, "{line}");
    assert!(!line.to_string().contains("user_ines"), "{line}");
}

/// The `photos` flag as a seated member reads it and as a new invite's sealed preview carries it, which must agree.
async fn flag(r: &Rig, member: &Caller) -> bool {
    let room = call(r, member, "myRooms", json!({})).await["rooms"][0].clone();
    assert!(room.get("photos").is_none_or(|v| v == true), "left out unless true: {room}");
    assert_eq!(room.get("photos").is_some(), previewed(r).await, "{room}");
    room.get("photos").is_some()
}

/// Whether the preview of a new invite, opened with its link's token, says photos work.
async fn previewed(r: &Rig) -> bool {
    let made = call(r, &Caller::Local, "createInvite", json!({"agents": {"house": "member"}})).await;
    let id = made["inviteId"].as_str().unwrap();
    let token = made["appLink"].as_str().unwrap().rsplit("&t=").next().unwrap();
    let posts = r.fake.posts.lock().unwrap().clone();
    let (_, body) = posts.iter().rev().find(|(p, _)| p == "/v1/host/invites").unwrap();
    let sealed = serde_json::from_value(body["preview"].clone()).unwrap();
    let plain = super::invite_preview::open(token, id, &r.hub.identity.computer_id(), &sealed).unwrap();
    let got: Value = serde_json::from_slice(&plain).unwrap();
    assert!(got.get("photos").is_none_or(|v| v == true) && got["v"] == 1, "{got}");
    got.get("photos").is_some()
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_apps_are_told_photos_work_only_while_the_last_pull_carried_them() {
    let (r, mut c, _room, sam) = seated().await;
    assert!(flag(&r, &sam).await);
    let silent = |c: &mut Cloud| {
        c.owner = json!({"userId": "user_owner"});
        for m in c.members.values_mut() {
            m.as_object_mut().unwrap().remove("photo");
        }
    };
    silent(&mut c);
    c.pull(&r).await;
    assert!(!flag(&r, &sam).await, "an older cloud");
    c.owner["photo"] = Value::Null;
    c.pull(&r).await;
    assert!(flag(&r, &sam).await, "no photo is still a cloud that knows of them");
    silent(&mut c);
    c.pull(&r).await;
    assert!(!flag(&r, &sam).await);
    // A held owner change: the answer's own field counts, never the stored owner's photo.
    c.owner = json!({"userId": "user_owner", "photo": hash("kai")});
    c.pull(&r).await;
    c.owner = json!({"userId": "user_other"});
    c.pull(&r).await;
    assert!(r.hub.cloud.status().owner.unwrap().photo.is_some(), "the stored owner still carries one");
    assert!(!flag(&r, &sam).await);
    c.owner["photo"] = Value::Null;
    c.pull(&r).await;
    assert!(flag(&r, &sam).await);
    // Nobody listed and no owner says nothing either way.
    c.owner = Value::Null;
    c.members.clear();
    c.pull(&r).await;
    assert!(previewed(&r).await);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn nobody_without_a_seat_sees_a_face_and_no_refusal_says_why() {
    let (r, mut c, room, sam) = seated().await;
    c.join(&r, "Eve", "eve").await;
    let other = room_of(&r);
    seat(&r, &other, "eve").await;
    let eve = r.device("eve-phone", Some("eve"));
    let stranger = {
        c.join(&r, "Max", "max").await;
        r.device("max-phone", Some("max"))
    };
    // Someone with no seat at all, and someone seated elsewhere.
    for who in [&stranger, &eve] {
        for target in [None, Some("ann")] {
            assert_eq!(face(&r, who, &room, target).await, None);
        }
    }
    // A face of someone who isn't in this room, of nobody, in no room.
    for who in [&sam, &Caller::Local] {
        assert_eq!(face(&r, who, &room, Some("eve")).await, None);
        assert_eq!(face(&r, who, "no-such-room", None).await, None);
        assert!(dispatch(&r.hub, who, "roomPhoto", json!({"room": room, "key": "p_0"})).await.is_err());
        assert!(dispatch(&r.hub, who, "roomPhoto", json!({"room": room, "key": 7})).await.is_err());
    }
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_changed_photo_replaces_the_old_one_null_deletes_and_silence_keeps() {
    let (r, mut c, room, sam) = seated().await;
    // Changed, and the new bytes not to be had yet: the old ones are gone already.
    c.members.get_mut("Ann").unwrap()["photo"] = hash("ann2").into();
    let mut events = r.hub.events.subscribe();
    c.pull(&r).await;
    assert_eq!(face(&r, &sam, &room, Some("ann")).await, None);
    let resyncs = std::iter::from_fn(|| events.try_recv().ok()).filter(|e| e["type"] == "resync").count();
    assert!(resyncs > 0, "the apps are told a photo went");
    let listed = call(&r, &sam, "myRooms", json!({})).await;
    assert!(listed["rooms"][0]["members"][1].get("photo").is_none(), "{listed}");
    // It arrives on a later pull.
    Cloud::has(&r, "ann2");
    c.pull(&r).await;
    assert_eq!(face(&r, &sam, &room, Some("ann")).await, Some(picture("ann2")));
    // An older cloud says nothing of photos: nothing changes.
    Cloud::lost(&r, "ann2");
    c.members.get_mut("Ann").unwrap().as_object_mut().unwrap().remove("photo");
    c.owner = json!({"userId": "user_owner"});
    c.pull(&r).await;
    assert_eq!(face(&r, &sam, &room, Some("ann")).await, Some(picture("ann2")));
    assert_eq!(face(&r, &sam, &room, None).await, Some(picture("kai")));
    // null: no photo.
    c.members.get_mut("Ann").unwrap()["photo"] = Value::Null;
    c.owner["photo"] = Value::Null;
    c.pull(&r).await;
    assert_eq!(face(&r, &sam, &room, Some("ann")).await, None);
    assert_eq!(face(&r, &sam, &room, None).await, None);
    assert_eq!(r.hub.store.photo_people(), ["sam"]);
    assert_eq!(r.hub.store.photo_owner_account(), None);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn leaving_a_room_ends_it_there_alone_and_a_pause_deletes_the_photo_until_the_undo() {
    let (r, mut c, room, sam) = seated().await;
    let other = room_of(&r);
    seat(&r, &other, "sam").await;
    seat(&r, &other, "ann").await;
    call(&r, &Caller::Local, "removeRoomPerson", json!({"room": room, "person": "ann"})).await;
    assert_eq!(face(&r, &sam, &room, Some("ann")).await, None);
    assert_eq!(face(&r, &sam, &other, Some("ann")).await, Some(picture("ann")));

    // Paused: her copy goes with the pause, before any pull.
    call(&r, &Caller::Local, "revokePerson", json!({"personId": "ann"})).await;
    assert_eq!(r.hub.store.photo_people(), ["sam"]);
    let ann = c.members.remove("Ann").unwrap();
    c.pull(&r).await;
    assert_eq!(face(&r, &sam, &other, Some("ann")).await, None);
    assert_eq!(face(&r, &Caller::Local, &other, Some("ann")).await, None);
    assert_eq!(r.hub.store.photo_people(), ["sam"]);
    let people = call(&r, &Caller::Local, "people", json!({})).await;
    let row = people["people"].as_array().unwrap().iter().find(|p| p["personId"] == "ann").unwrap();
    assert!(row.get("photo").is_none() && row["key"] == key(&r, "ann").as_str(), "{row}");
    // Undone: the first pull fetches it again.
    call(&r, &Caller::Local, "unrevokePerson", json!({"personId": "ann"})).await;
    c.members.insert("Ann", ann);
    c.pull(&r).await;
    assert_eq!(face(&r, &sam, &other, Some("ann")).await, Some(picture("ann")));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn someone_gone_from_the_computer_takes_their_photo_with_them() {
    let (r, mut c, room, sam) = seated().await;
    // Removed, left, or their account deleted: the cloud no longer lists the membership.
    c.members.remove("Ann");
    c.pull(&r).await;
    assert_eq!(r.hub.store.photo_people(), ["sam"]);
    assert_eq!(face(&r, &sam, &room, Some("ann")).await, None);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn another_owners_photo_waits_for_the_confirmation_that_deletes_the_old_one() {
    let (r, mut c, room, sam) = seated().await;
    Cloud::has(&r, "mallory");
    c.owner = json!({"userId": "user_other", "photo": hash("mallory")});
    c.pull(&r).await;
    assert_eq!(face(&r, &sam, &room, None).await, Some(picture("kai")), "held: the pinned owner's stays");
    assert!(r.hub.store.photo_by_hash(&hash("mallory")).is_none(), "and the other's is never taken");

    cloud::confirm_owner(&r.hub, Some("user_other")).await.unwrap();
    settle(&r).await;
    assert!(r.hub.store.photo_by_hash(&hash("kai")).is_none());
    assert_eq!(face(&r, &sam, &room, None).await, Some(picture("mallory")));

    // Unregistered: the owner's photo goes, even though the pull after it finds no owner.
    c.owner = Value::Null;
    r.set_cloud_state(json!({"grants": [], "requests": [], "memberships": []}));
    cloud::unclaim(&r.hub).await.unwrap();
    assert_eq!(r.hub.store.photo_owner_account(), None);
    assert!(r.hub.store.photo_by_hash(&hash("mallory")).is_none());
    assert!(!r.hub.store.photo_drop(PHOTO_OWNER).unwrap());
}
