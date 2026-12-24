//! Cancelling an unused invite takes back what it gave: the grants the person did not have and the person it made, and
//! nothing they had before, rely on elsewhere, joined with, or the owner set since.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::access_core_tests::Core;
use super::devices::Caller;
use super::dispatch;
use super::invite_undo::finish_cancelled;
use super::rig::Rig;
use crate::remote::members::{self, Listed};
use serde_json::{Value, json};

async fn call(r: &Rig, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, &Caller::Local, method, b).await
}

async fn invite(r: &Rig, b: Value) -> String {
    call(r, "createInvite", b).await.unwrap()["inviteId"].as_str().unwrap().to_owned()
}

async fn cancel(r: &Rig, id: &str) -> Value {
    call(r, "revokeInvite", json!({"inviteId": id})).await.unwrap()
}

fn ben(agents: &[&str]) -> Value {
    let agents: serde_json::Map<String, Value> = agents.iter().map(|a| ((*a).to_owned(), "guest".into())).collect();
    json!({"name": "Ben", "agents": agents})
}

async fn exists(r: &Rig, person: &str) -> bool {
    super::people::person_exists(&r.bin, person).await
}

fn refused_path(id: &str) -> String {
    format!("/v1/host/invites/{id}/revoke")
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn cancelling_a_new_persons_invite_takes_the_person_and_the_grant_and_a_repeat_does_nothing() {
    let r = Rig::new().await;
    let id = invite(&r, ben(&["house"])).await;
    assert!(r.allowed("ben", "house"));
    let out = cancel(&r, &id).await;
    assert_eq!(out, json!({"revoked": true, "cloud": true}));
    assert!(!r.allowed("ben", "house"), "the grant is gone");
    assert!(!exists(&r, "ben").await, "and the person");
    assert!(r.hub.store.person("ben").is_none());
    let listed = call(&r, "people", json!({})).await.unwrap();
    assert!(listed["people"].as_array().unwrap().iter().all(|p| p["personId"] != "ben"), "{listed}");
    let posts = r.posts().len();
    // The owner gives them access by hand: a repeat of the cancel leaves it alone.
    r.auth(&["person", "ben"]);
    r.auth(&["member", "house", "ben"]);
    assert_eq!(cancel(&r, &id).await, json!({"revoked": false, "cloud": false}));
    assert!(r.allowed("ben", "house"));
    assert_eq!(r.posts().len(), posts, "nothing is posted again");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn what_the_person_had_before_the_invite_stays() {
    let r = Rig::new().await;
    r.auth(&["person", "ben", "name=Ben"]);
    r.auth(&["member", "house", "ben"]);
    r.hub.store.put_person("ben", "Ben").unwrap();
    let id = invite(&r, ben(&["house", "money"])).await;
    cancel(&r, &id).await;
    assert!(r.allowed("ben", "house"), "had it before");
    assert!(!r.allowed("ben", "money"));
    assert!(exists(&r, "ben").await, "the invite didn't make them");
    let mirror = r.hub.store.person("ben").unwrap().agents;
    assert!(mirror.contains_key("house") && !mirror.contains_key("money"), "{mirror:?}");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_grant_another_open_invite_offers_goes_with_the_last_of_them_in_either_order() {
    for first_first in [true, false] {
        let r = Rig::new().await;
        let a = invite(&r, ben(&["house"])).await;
        let b = invite(&r, json!({"personId": "ben", "agents": {"house": "guest"}})).await;
        let (one, two) = if first_first { (&a, &b) } else { (&b, &a) };
        cancel(&r, one).await;
        assert!(r.allowed("ben", "house"), "the other invite relies on it ({first_first})");
        assert!(r.hub.store.person("ben").is_some());
        cancel(&r, two).await;
        assert!(!r.allowed("ben", "house"), "nothing relies on it now ({first_first})");
        assert!(!exists(&r, "ben").await, "{first_first}");
    }
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn two_cancels_at_once_take_back_once() {
    let r = Rig::new().await;
    let id = invite(&r, ben(&["house"])).await;
    let (x, y) = tokio::join!(cancel(&r, &id), cancel(&r, &id));
    assert_ne!(x["revoked"], y["revoked"]);
    assert!(!exists(&r, "ben").await);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_expired_unused_invite_takes_back_when_cancelled() {
    let r = Rig::new().await;
    let id = invite(&r, ben(&["house"])).await;
    let mut row = r.hub.store.invite(&id).unwrap();
    row.expires_at = 1;
    let made = r.hub.store.invite_made(&id).unwrap().unwrap();
    r.hub.store.delete_invite(&id).unwrap();
    r.hub.store.put_invite(&row).unwrap();
    r.hub.store.put_invite_made(&made).unwrap();
    assert!(r.allowed("ben", "house"), "expiry alone keeps the grant");
    cancel(&r, &id).await;
    assert!(!r.allowed("ben", "house"));
    assert!(!exists(&r, "ben").await);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn nothing_is_taken_from_a_person_who_joined() {
    let r = Rig::new().await;
    let a = invite(&r, ben(&["house"])).await;
    let b = invite(&r, json!({"personId": "ben", "agents": {"money": "guest"}})).await;
    let listed = [Listed {
        membership_id: "mem_ben".into(),
        user_id: "user_ben".into(),
        invite_id: a.clone(),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
    assert_eq!(cancel(&r, &a).await["revoked"], false, "used");
    assert_eq!(cancel(&r, &b).await["revoked"], true);
    assert!(r.allowed("ben", "house") && r.allowed("ben", "money"));
    assert!(r.hub.store.person("ben").is_some());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn access_the_owner_set_after_the_invite_stays() {
    let r = Rig::new().await;
    let id = invite(&r, ben(&["house"])).await;
    call(&r, "setPersonAccess", json!({"personId": "ben", "agents": {"house": "member"}})).await.unwrap();
    cancel(&r, &id).await;
    assert!(r.allowed("ben", "house"), "the owner's own decision");
    assert!(r.hub.store.person("ben").is_some());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_agent_set_from_the_terminal_stays() {
    let r = Rig::new().await;
    let id = invite(&r, ben(&["house", "money"])).await;
    call(&r, "enforcePersonAccess", json!({"personId": "ben", "lost": false, "agents": ["house"]})).await.unwrap();
    cancel(&r, &id).await;
    assert!(r.allowed("ben", "house"));
    assert!(!r.allowed("ben", "money"));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_person_with_a_project_stays_without_the_invites_grant() {
    let r = Rig::new().await;
    let id = invite(&r, ben(&["house"])).await;
    call(&r, "setPersonAccess", json!({"personId": "ben", "projects": ["p1"]})).await.unwrap();
    cancel(&r, &id).await;
    assert!(!r.allowed("ben", "house"));
    assert!(exists(&r, "ben").await);
    assert!(r.hub.store.person("ben").is_some(), "they stay in both");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_invite_with_no_record_takes_nothing_back() {
    let r = Rig::new().await;
    let id = invite(&r, ben(&["house"])).await;
    r.hub.store.delete_invite_made(&id).unwrap();
    assert_eq!(cancel(&r, &id).await["revoked"], true);
    assert!(r.allowed("ben", "house"));
    assert!(r.hub.store.person("ben").is_some());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_invite_already_accepted_in_the_cloud_leaves_the_grants_and_an_unreachable_cloud_does_not() {
    let r = Rig::new().await;
    let accepted = invite(&r, ben(&["house"])).await;
    r.fake.conflict_posts.lock().unwrap().insert(refused_path(&accepted));
    assert_eq!(cancel(&r, &accepted).await, json!({"revoked": true, "cloud": false}));
    assert!(r.allowed("ben", "house"));
    assert_eq!(r.hub.store.unfinished_cancels().unwrap(), Vec::<String>::new(), "nothing is left to do");

    let failed = invite(&r, json!({"name": "Mia", "agents": {"house": "guest"}})).await;
    r.fake.fail_posts.lock().unwrap().insert(refused_path(&failed));
    cancel(&r, &failed).await;
    assert!(!r.allowed("mia", "house"), "this host won't honour it, so it is taken back");
}

/// The host stopped between the store's mark and the take-back: a start of the host, or the next cancel, finishes it.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_half_done_cancel_is_finished_by_a_start_or_the_next_cancel() {
    let r = Rig::new().await;
    let a = invite(&r, ben(&["house"])).await;
    assert!(r.hub.store.revoke_invite(&a).unwrap());
    finish_cancelled(&r.hub).await;
    assert!(!exists(&r, "ben").await);
    assert_eq!(r.hub.store.unfinished_cancels().unwrap(), Vec::<String>::new());

    let b = invite(&r, json!({"name": "Mia", "agents": {"house": "guest"}})).await;
    assert!(r.hub.store.revoke_invite(&b).unwrap());
    assert_eq!(cancel(&r, &b).await, json!({"revoked": false, "cloud": false}));
    assert!(!exists(&r, "mia").await);
}

/// With the core as the authority the grants and the person are the core's.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_switched_host_takes_back_in_the_core() {
    let r = Rig::new().await;
    r.auth(&["person", "sam"]);
    r.auth(&["member", "house", "sam"]);
    r.hub.store.put_person("sam", "Sam").unwrap();
    let core = Core::start_stepped(&r);
    let new = invite(&r, ben(&["house"])).await;
    let old = invite(&r, json!({"personId": "sam", "agents": {"house": "guest", "money": "guest"}})).await;
    assert!(super::roles::may_use("ben", "house").await && super::roles::may_use("sam", "money").await);
    cancel(&r, &new).await;
    cancel(&r, &old).await;
    assert!(!super::roles::may_use("ben", "house").await);
    assert!(!super::roles::may_use("sam", "money").await);
    assert!(super::roles::may_use("sam", "house").await, "had it before");
    let people = core.ask("people.listPeople", json!({})).unwrap();
    let ids: Vec<&str> = people["rows"].as_array().unwrap().iter().filter_map(|p| p["id"].as_str()).collect();
    assert!(!ids.contains(&"ben") && ids.contains(&"sam"), "{ids:?}");
    core.off();
}
