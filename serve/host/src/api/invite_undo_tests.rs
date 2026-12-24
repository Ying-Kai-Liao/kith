//! Cancelling an unused invite takes back what it gave: the grants the person did not have and the person it made, and
//! nothing they had before, rely on elsewhere, joined with, or the owner set since.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::access_core_tests::Core;
use super::devices::Caller;
use super::dispatch;
use super::invite_undo::{finish_cancelled, start, sweep_expired};
use super::rig::Rig;
use crate::remote::members::{self, Listed};
use crate::store::now_ms;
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

const DAY: i64 = 24 * 60 * 60 * 1000;

/// Moves the invite's end to `ago` milliseconds back.
fn ran_out(r: &Rig, id: &str, ago: i64) {
    let mut row = r.hub.store.invite(id).unwrap();
    row.expires_at = now_ms() - ago;
    let made = r.hub.store.invite_made(id).unwrap().unwrap();
    r.hub.store.delete_invite(id).unwrap();
    r.hub.store.put_invite(&row).unwrap();
    r.hub.store.put_invite_made(&made).unwrap();
}

/// What the cloud says of the invite.
fn cloud_says(r: &Rig, id: &str, state: &str) {
    let path = format!("/v1/invites/{}/{id}/preview", r.hub.identity.computer_id());
    r.fake.answers.lock().unwrap().insert(path, json!({"state": state, "preview": null}));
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
    ran_out(&r, &id, DAY);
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
    let id = invite(&r, ben(&["house", "money"])).await;
    let set = json!({"personId": "ben", "agents": {"house": "member", "money": "guest"}});
    call(&r, "setPersonAccess", set).await.unwrap();
    cancel(&r, &id).await;
    assert!(r.allowed("ben", "house"), "the owner's own decision");
    assert!(!r.allowed("ben", "money"), "sent unchanged: still the invite's");
    assert!(r.hub.store.person("ben").is_some());
}

/// Sharing an agent to a project sends the person's agents again with the projects.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn agents_sent_again_unchanged_are_still_the_invites() {
    let r = Rig::new().await;
    let cancelled = invite(&r, ben(&["house"])).await;
    let expired = invite(&r, json!({"name": "Mia", "agents": {"house": "guest"}})).await;
    for person in ["ben", "mia"] {
        let set = json!({"personId": person, "agents": {"house": "guest"}, "projects": ["p1"]});
        call(&r, "setPersonAccess", set.clone()).await.unwrap();
        call(&r, "setPersonAccess", set).await.unwrap();
    }
    cancel(&r, &cancelled).await;
    assert!(!r.allowed("ben", "house"));
    assert!(r.hub.store.person("ben").is_some(), "the project keeps them");
    ran_out(&r, &expired, DAY);
    cloud_says(&r, &expired, "expired");
    sweep_expired(&r.hub).await;
    assert!(!r.allowed("mia", "house"));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_agent_taken_away_loses_its_claim_and_the_one_left_keeps_it() {
    let r = Rig::new().await;
    let id = invite(&r, ben(&["house", "money"])).await;
    call(&r, "setPersonAccess", json!({"personId": "ben", "agents": {"house": "guest"}})).await.unwrap();
    // Given back by hand, with no word to the host.
    r.auth(&["member", "money", "ben"]);
    cancel(&r, &id).await;
    assert!(!r.allowed("ben", "house"));
    assert!(r.allowed("ben", "money"));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_agent_added_by_the_owner_is_not_taken_with_the_invites() {
    let r = Rig::new().await;
    let id = invite(&r, ben(&["house"])).await;
    let set = json!({"personId": "ben", "agents": {"house": "guest", "money": "guest"}});
    call(&r, "setPersonAccess", set).await.unwrap();
    cancel(&r, &id).await;
    assert!(!r.allowed("ben", "house"));
    assert!(r.allowed("ben", "money"));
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

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_invite_that_ran_out_unused_takes_back_and_still_reads_as_expired() {
    let r = Rig::new().await;
    let id = invite(&r, ben(&["house"])).await;
    ran_out(&r, &id, DAY);
    cloud_says(&r, &id, "expired");
    let posts = r.posts().len();
    sweep_expired(&r.hub).await;
    assert!(!r.allowed("ben", "house"));
    assert!(!exists(&r, "ben").await);
    assert_eq!(r.hub.store.invite(&id).unwrap().revoked_at, None, "expired, not cancelled");
    assert_eq!(r.posts().len(), posts, "nothing is revoked in the cloud");
    assert_eq!(r.hub.store.invite_made(&id).unwrap(), None);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_expired_invite_the_cloud_accepted_keeps_the_grants() {
    let r = Rig::new().await;
    let id = invite(&r, ben(&["house"])).await;
    ran_out(&r, &id, DAY);
    cloud_says(&r, &id, "used");
    sweep_expired(&r.hub).await;
    assert!(r.allowed("ben", "house"));
    assert!(r.hub.store.person("ben").is_some());
    assert_eq!(r.hub.store.invite_made(&id).unwrap(), None, "not asked again");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_expired_invite_waits_for_the_margin_and_for_a_clear_answer() {
    let r = Rig::new().await;
    let id = invite(&r, ben(&["house"])).await;
    ran_out(&r, &id, 60 * 1000);
    cloud_says(&r, &id, "expired");
    sweep_expired(&r.hub).await;
    assert!(r.allowed("ben", "house"), "only just ran out");

    ran_out(&r, &id, DAY);
    // No answer, then a cloud whose clock is behind.
    r.fake.answers.lock().unwrap().clear();
    sweep_expired(&r.hub).await;
    cloud_says(&r, &id, "live");
    sweep_expired(&r.hub).await;
    assert!(r.allowed("ben", "house"));
    cloud_says(&r, &id, "expired");
    sweep_expired(&r.hub).await;
    assert!(!r.allowed("ben", "house"));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_expired_invite_keeps_what_another_invite_a_join_or_the_owner_holds() {
    let r = Rig::new().await;
    // Another open invite offers the agent: it goes when that one runs out too.
    let first = invite(&r, ben(&["house"])).await;
    let second = invite(&r, json!({"personId": "ben", "agents": {"house": "guest"}})).await;
    ran_out(&r, &first, DAY);
    cloud_says(&r, &first, "expired");
    sweep_expired(&r.hub).await;
    assert!(r.allowed("ben", "house"), "the open invite relies on it");
    ran_out(&r, &second, DAY);
    cloud_says(&r, &second, "expired");
    sweep_expired(&r.hub).await;
    assert!(!r.allowed("ben", "house"));

    // The owner's own later grant.
    let owners = invite(&r, json!({"name": "Mia", "agents": {"house": "guest"}})).await;
    call(&r, "setPersonAccess", json!({"personId": "mia", "agents": {"house": "member"}})).await.unwrap();
    ran_out(&r, &owners, DAY);
    cloud_says(&r, &owners, "expired");
    sweep_expired(&r.hub).await;
    assert!(r.allowed("mia", "house"));

    // A person who joined under another invite.
    let joins = invite(&r, json!({"name": "Ann", "agents": {"house": "guest"}})).await;
    let extra = invite(&r, json!({"personId": "ann", "agents": {"money": "guest"}})).await;
    let listed = [Listed {
        membership_id: "mem_ann".into(),
        user_id: "user_ann".into(),
        invite_id: joins,
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
    ran_out(&r, &extra, DAY);
    cloud_says(&r, &extra, "expired");
    sweep_expired(&r.hub).await;
    assert!(r.allowed("ann", "money"));
}

/// A host start and the state pull both run the sweep, beside themselves.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_host_start_and_the_state_pull_sweep_expired_invites() {
    let r = Rig::new().await;
    for (name, by_pull) in [("Ben", false), ("Mia", true)] {
        let id = invite(&r, json!({"name": name, "agents": {"house": "guest"}})).await;
        ran_out(&r, &id, DAY);
        cloud_says(&r, &id, "expired");
        if by_pull {
            members::sync(&r.hub, None, None).await.unwrap();
        } else {
            start(&r.hub);
        }
        let done = async {
            while r.hub.store.invite_made(&id).unwrap().is_some() {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        };
        tokio::time::timeout(std::time::Duration::from_secs(20), done).await.expect("swept");
        assert!(!r.allowed(&name.to_lowercase(), "house"), "{name}");
    }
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
