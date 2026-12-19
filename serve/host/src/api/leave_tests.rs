//! A member who left, host side (design 2026-12-07-leave, L-B): the first step of the pull forgets the person whole in one
//! locked hold, before anyone is un-revoked, records `people_left`, acks the cloud after, writes the sharer's Feed line
//! once, and the contact answer reads "left" until a new binding hides it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::rig::Rig;
use super::share_tests::{Phone, SAM, call, house_ask, pull, sam_is_in, share, state, with_sam};
use crate::remote::members;
use serde_json::{Value, json};

const ACK: &str = "/v1/host/left/ack";
const LEFT_AT: i64 = 1_700_000_000_000;

/// The cloud's state as it stands once Sam left: the membership is no longer listed, and `left` lists it until acked.
fn left_state(r: &Rig, phone: &Phone, revoked: &[&str], invite: &str) -> Value {
    let mut s = state(r, phone, true, 1, revoked);
    s["memberships"] = json!([]);
    s["left"] = json!([{"membershipId": "mem_sam", "userId": SAM, "inviteId": invite, "leftAt": LEFT_AT}]);
    s
}

fn acks(r: &Rig) -> Vec<Value> {
    r.posts().into_iter().filter(|(p, _)| p == ACK).map(|(_, b)| b).collect()
}

fn left_posts(r: &Rig) -> Vec<crate::store::Post> {
    r.hub.store.posts_page(None, 50).unwrap().into_iter().filter(|p| p.kind == "left").collect()
}

async fn gone(r: &Rig, person: &str) -> bool {
    members::auth_person(&r.bin, person).await.unwrap().is_none()
        && r.hub.store.person(person).is_none()
        && !r.hub.store.is_suspended(person)
        && r.hub.store.memberships().unwrap().iter().all(|m| m.person_id != person)
        && !r.allowed(person, "house")
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_member_who_left_is_forgotten_whole_acked_and_shown_once_in_the_feed() {
    let (r, phone) = with_sam().await;
    let (person, invite) = sam_is_in(&r).await;
    let device = r.device("sam-phone", Some(&person));
    assert!(r.allowed(&person, "house") && matches!(device, super::devices::Caller::Device { .. }));
    // Sam is in a group room.
    let house =
        r.hub.store.bots().unwrap().into_iter().find(|b| b.config.hq_agent.as_deref() == Some("house")).unwrap();
    let room: crate::store::BotConfig =
        serde_json::from_value(json!({"id": "", "name": "Crew", "kind": "group", "members": [house.config.id]}))
            .unwrap();
    let room = r.hub.create_bot(room).unwrap()["id"].as_str().unwrap().to_owned();
    r.hub.store.join_room_person(&room, &person, &json!({"text": "Sam joined", "notice": "personJoined"})).unwrap();
    assert_eq!(r.hub.store.room_open_people(&room), std::slice::from_ref(&person));

    r.set_cloud_state(left_state(&r, &phone, &[], &invite));
    pull(&r).await;

    assert!(gone(&r, &person).await, "nothing of the membership serves (L1) and no lend does (L2)");
    assert!(r.hub.store.devices().unwrap().iter().all(|d| d.person_id.as_deref() != Some(person.as_str())));
    assert!(r.hub.store.room_open_people(&room).is_empty(), "their seat ended");
    assert!(r.hub.store.room_stays(&room).iter().all(|s| s.left_gen.is_some()), "so the room reads that they left");
    assert_eq!(acks(&r), [json!({"membershipIds": ["mem_sam"]})]);
    let kept = r.hub.store.left_of_user(SAM).unwrap();
    assert_eq!((kept.membership_id.as_str(), kept.left_at, kept.name.as_str()), ("mem_sam", LEFT_AT, "Sam"));
    let lines = left_posts(&r);
    assert_eq!(lines.len(), 1, "one informational line, no card");
    assert_eq!(
        (lines[0].title.as_str(), lines[0].fact_at, lines[0].by.as_str()),
        ("Sam left your agents · house", LEFT_AT, "host")
    );
    assert!(!lines[0].title.contains('@'));
    // The contact and its chat stay; with no person bound, the answer says they left.
    let chats = call(&r, "personChats", json!({})).await.unwrap();
    let contact = &chats["contacts"][0];
    assert_eq!(contact["live"], true);
    assert_eq!(contact["left"], json!({"at": LEFT_AT, "agents": ["house"]}));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_repeat_pull_forgets_nobody_again_and_writes_no_second_line() {
    let (r, phone) = with_sam().await;
    let (old, invite) = sam_is_in(&r).await;
    r.set_cloud_state(left_state(&r, &phone, &[], &invite));
    pull(&r).await;
    // Kai shares again: a new person with a fresh id (never one derived from the account).
    let again = share(&r, "req-2", house_ask()).await;
    let new = again["personId"].as_str().unwrap().to_owned();
    assert_ne!(new, old);
    // The cloud still lists the row (its ack did not land, say): the second pull only acks.
    r.set_cloud_state(left_state(&r, &phone, &[], &invite));
    pull(&r).await;
    assert!(r.allowed(&new, "house"), "the new person was not forgotten by the old row");
    assert_eq!(left_posts(&r).len(), 1);
    // The share pulled too (it checks the contact first), and the cloud still listed the row: every pull acks it again.
    assert!(acks(&r).len() >= 2, "acked again");
    assert_eq!(r.hub.store.left_of_user(SAM).unwrap().membership_id, "mem_sam");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_failed_ack_is_retried_alone_at_the_next_pull() {
    let (r, phone) = with_sam().await;
    let (person, invite) = sam_is_in(&r).await;
    r.fake.fail_posts.lock().unwrap().insert(ACK.into());
    r.set_cloud_state(left_state(&r, &phone, &[], &invite));
    pull(&r).await;
    assert!(gone(&r, &person).await, "the forget does not wait for the ack");
    assert!(r.hub.store.people_left_has("mem_sam").unwrap());
    r.fake.fail_posts.lock().unwrap().clear();
    pull(&r).await;
    let sent = acks(&r);
    assert_eq!(sent.len(), 2);
    assert!(sent.iter().all(|b| *b == json!({"membershipIds": ["mem_sam"]})));
    assert_eq!(left_posts(&r).len(), 1);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_paused_person_is_forgotten_before_any_un_revoke() {
    let (r, phone) = with_sam().await;
    let (person, invite) = sam_is_in(&r).await;
    // The owner paused Sam: revoked, and their rows are set aside for an undo.
    r.set_cloud_state(state(&r, &phone, true, 1, &[SAM]));
    pull(&r).await;
    assert!(r.hub.store.is_suspended(&person));
    // Sam leaves; the same pull no longer lists the pause (the owner undid it elsewhere).
    r.set_cloud_state(left_state(&r, &phone, &[], &invite));
    pull(&r).await;
    assert!(gone(&r, &person).await, "no un-revoke gave anything back, and nothing is left for an owner's undo");
    // An owner's undo afterwards finds no one.
    pull(&r).await;
    assert!(gone(&r, &person).await);
    assert_eq!(r.hub.store.people().unwrap().len(), 0);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_left_row_is_applied_while_the_owner_change_is_held() {
    let (r, phone) = with_sam().await;
    let (person, invite) = sam_is_in(&r).await;
    let mut s = left_state(&r, &phone, &[], &invite);
    s["owner"] = json!({"userId": "user_mallory"});
    r.set_cloud_state(s);
    pull(&r).await;
    assert!(r.hub.cloud.status().owner_change.is_some(), "the owner the cloud names is held");
    assert!(gone(&r, &person).await, "a leave only narrows, so it applies while held");
    assert_eq!(acks(&r).len(), 1);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_person_who_holds_another_live_membership_is_kept_and_the_row_only_recorded_and_acked() {
    let (r, phone) = with_sam().await;
    let (person, invite) = sam_is_in(&r).await;
    // A later membership of the same person under another id (the late copy of an older leave).
    r.hub
        .store
        .add_membership(&crate::store::Membership {
            membership_id: "mem_sam_later".into(),
            user_id: "user_sam_later".into(),
            person_id: person.clone(),
            invite_id: "inv_later".into(),
            created_at: 1,
        })
        .unwrap();
    r.set_cloud_state(left_state(&r, &phone, &[], &invite));
    pull(&r).await;
    assert!(r.allowed(&person, "house"), "the person was not forgotten");
    assert!(r.hub.store.person(&person).is_some());
    assert!(r.hub.store.people_left_has("mem_sam").unwrap());
    assert_eq!(acks(&r).len(), 1);
    assert!(left_posts(&r).is_empty(), "nobody left, so no line");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_late_copy_keeps_a_person_whose_newer_membership_is_paused() {
    let (r, phone) = with_sam().await;
    let (person, invite) = sam_is_in(&r).await;
    r.hub
        .store
        .add_membership(&crate::store::Membership {
            membership_id: "mem_sam_later".into(),
            user_id: "user_sam_later".into(),
            person_id: person.clone(),
            invite_id: "inv_later".into(),
            created_at: 1,
        })
        .unwrap();
    // The owner pauses Sam: both memberships are set aside, so `memberships` holds none of theirs.
    r.set_cloud_state(state(&r, &phone, true, 1, &[SAM]));
    pull(&r).await;
    assert!(r.hub.store.is_suspended(&person));
    assert!(r.hub.store.memberships().unwrap().iter().all(|m| m.person_id != person));
    // A late copy of the older leave arrives while the pause stands.
    r.set_cloud_state(left_state(&r, &phone, &[SAM], &invite));
    pull(&r).await;
    assert!(r.hub.store.person(&person).is_some(), "the paused newer share is kept for the owner's resume");
    assert!(r.hub.store.is_suspended(&person));
    assert!(r.hub.store.people_left_has("mem_sam").unwrap());
    assert_eq!(acks(&r).len(), 1);
    assert!(left_posts(&r).is_empty(), "nobody left, so no line");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_person_forgotten_already_is_only_recorded_and_acked() {
    let (r, phone) = with_sam().await;
    let (person, invite) = sam_is_in(&r).await;
    {
        let _w = crate::api::people::AUTH_WRITES.lock().await;
        crate::remote::forget::forget_whole(&r.hub, &r.bin, &person).await.unwrap();
    }
    r.set_cloud_state(left_state(&r, &phone, &[], &invite));
    pull(&r).await;
    assert!(r.hub.store.people_left_has("mem_sam").unwrap());
    assert_eq!(acks(&r).len(), 1);
    assert!(left_posts(&r).is_empty(), "nothing is known of them, so no line");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_cloud_without_a_left_list_keeps_todays_behaviour() {
    let (r, _phone) = with_sam().await;
    let (person, _) = sam_is_in(&r).await;
    pull(&r).await;
    assert!(r.allowed(&person, "house"));
    assert_eq!(acks(&r).len(), 0);
    assert!(r.hub.store.left_of_user(SAM).is_none());
    let chats = call(&r, "personChats", json!({})).await.unwrap();
    assert!(chats["contacts"][0].get("left").is_none(), "no `left` on a contact that did not leave");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_new_binding_hides_the_left_reading() {
    let (r, phone) = with_sam().await;
    let (_, invite) = sam_is_in(&r).await;
    r.set_cloud_state(left_state(&r, &phone, &[], &invite));
    pull(&r).await;
    // Kai shares again and Sam opens the card: a new person, a new membership, bound to the account.
    let again = share(&r, "req-2", house_ask()).await;
    let new = again["personId"].as_str().unwrap().to_owned();
    r.hub
        .store
        .add_membership(&crate::store::Membership {
            membership_id: "mem_sam_2".into(),
            user_id: SAM.into(),
            person_id: new,
            invite_id: "inv_2".into(),
            created_at: 2,
        })
        .unwrap();
    let chats = call(&r, "personChats", json!({})).await.unwrap();
    assert!(chats["contacts"][0].get("left").is_none(), "a live binding hides it; the row is kept");
    assert!(r.hub.store.left_of_user(SAM).is_some());
}
