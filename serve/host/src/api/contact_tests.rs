//! Person-chat contacts and the access they carry (designs/2026-11-24-app-to-design/phase4a-build §2.4, §2.6, §4.1), against
//! a real kith-auth, a temp store and a fake cloud: an ended contact is a revoke the pull applies before it returns (so
//! before the sync lease renews), a binding carries the contact epoch it was made under, and a revoke or its undo names the
//! mode and generation this Mac last pulled.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::Caller;
use super::dispatch;
use super::rig::Rig;
use crate::remote::cloud;
use crate::remote::members::{self, Listed};
use serde_json::{Value, json};

async fn call(r: &Rig, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, &Caller::Local, method, b).await
}

/// `sam`, invited to house and money, bound to `user_sam` with no contact epoch (a binding as before contacts), with a phone.
async fn joined(r: &Rig) {
    let made =
        call(r, "createInvite", json!({"name": "Sam", "agents": {"house": "member", "money": "guest"}})).await.unwrap();
    let listed = [Listed {
        membership_id: "mem_sam".into(),
        user_id: "user_sam".into(),
        invite_id: made["inviteId"].as_str().unwrap().to_owned(),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
    r.device("sam-phone", Some("sam"));
}

fn contact(epoch: i64, base: i64, live: bool, pgen: i64) -> Value {
    json!({"userId": "user_sam", "contactId": "ct_sam", "epoch": epoch, "base": base, "live": live, "pgen": pgen,
        "endedBy": if live { Value::Null } else { json!("owner:user_owner") }})
}

/// The cloud's state with sam's membership (when `member`) and device grant, the accounts listed as revoked, and
/// `contacts` (None: a cloud that predates them, which leaves the key out).
fn state(r: &Rig, member: bool, revoked: &[&str], contacts: Option<Vec<Value>>) -> Value {
    // The invite stays in the store, used, while the person is revoked and their binding waits aside.
    let invite_id =
        r.hub.store.invites().ok().and_then(|i| i.into_iter().find(|i| i.person_id == "sam")).map(|i| i.invite_id);
    let mut v = json!({"owner": {"userId": "user_owner"}, "requests": [], "revoked": revoked,
    "grants": [{"grantId": "grt_sam-phone", "deviceKey": "sam-phone", "userId": "user_sam"}],
    "memberships": if member {
        json!([{"membershipId": "mem_sam", "userId": "user_sam", "inviteId": invite_id}])
    } else {
        json!([])
    }});
    if let Some(c) = contacts {
        v["contacts"] = json!(c);
    }
    v
}

async fn pull(r: &Rig, v: Value) -> anyhow::Result<()> {
    r.set_cloud_state(v);
    cloud::pull(&r.hub, &cloud::url(&r.hub.store).unwrap()).await
}

fn revoke_post(r: &Rig) -> Value {
    r.posts().iter().rev().find(|(p, _)| p == "/v1/host/people/revoke").expect("the cloud was told").1.clone()
}

fn unrevoke_post(r: &Rig) -> Value {
    r.posts().iter().rev().find(|(p, _)| p == "/v1/host/people/unrevoke").expect("the cloud was told").1.clone()
}

/// A rig with sam joined and one pull of a live contact (epoch 2, base 1, pgen 4) behind it.
async fn with_a_live_contact() -> Rig {
    let r = Rig::new().await;
    joined(&r).await;
    pull(&r, state(&r, true, &[], Some(vec![contact(2, 1, true, 4)]))).await.unwrap();
    assert!(r.allowed("sam", "house"));
    r
}

#[tokio::test]
async fn a_pull_with_an_ended_contact_revokes_before_it_returns_even_when_the_revoked_list_is_empty() {
    let r = Rig::new().await;
    joined(&r).await;
    // The cloud's revoke list is empty (it would not be, C-R, but the union is what keeps this Mac right): the ended
    // contact alone is the revoke, and it is applied by the time the pull returns Ok, which is when the lease renews.
    pull(&r, state(&r, false, &[], Some(vec![contact(2, 1, false, 1)]))).await.unwrap();
    assert_eq!(r.who("user_sam")["revoked"], true);
    assert!(!r.allowed("sam", "house") && !r.allowed("sam", "money"));
    assert!(r.hub.store.devices_of("sam").unwrap().is_empty());
    assert_eq!(r.hub.store.suspended_of("sam").unwrap().memberships, 1, "set aside for the undo, not deleted");
    let c = r.hub.store.contact_of_user("user_sam").unwrap();
    assert!(!c.live && c.epoch == 2);
    // Pulling again changes nothing.
    pull(&r, state(&r, false, &[], Some(vec![contact(2, 1, false, 1)]))).await.unwrap();
    assert_eq!(r.who("user_sam")["revoked"], true);
}

#[tokio::test]
async fn a_pull_that_cannot_apply_the_contacts_fails_and_applies_nothing() {
    let r = Rig::new().await;
    joined(&r).await;
    // The mirror cannot be written: the pull fails, so the relay does not renew the lease and the host stays out of sync.
    rusqlite::Connection::open(r.dir.join("t.db")).unwrap().execute_batch("DROP TABLE pc_contacts;").unwrap();
    let e = pull(&r, state(&r, false, &[], Some(vec![contact(2, 1, false, 1)]))).await.unwrap_err();
    assert!(format!("{e:#}").contains("contacts"), "{e:#}");
    // Nothing was served as applied: the person is as they were, and the next pull that works applies the end.
    assert_eq!(r.who("user_sam")["revoked"], false);
}

#[test]
fn the_effective_revoked_is_the_clouds_list_plus_every_ended_contact() {
    let ended = serde_json::from_value(contact(2, 1, false, 1)).unwrap();
    let live: kith_wire::cloud::HostContact = serde_json::from_value(
        json!({"userId": "user_live", "contactId": "ct_l", "epoch": 1, "base": 1, "live": true}),
    )
    .unwrap();
    let listed = vec!["user_paused".to_owned(), "user_sam".to_owned()];
    assert_eq!(
        members::effective_revoked(Some(&listed), Some(&[ended, live])),
        Some(vec!["user_paused".to_owned(), "user_sam".to_owned()]),
        "a paused person stays revoked, an ended contact already listed is not doubled, a live one adds nothing"
    );
    let ended: kith_wire::cloud::HostContact = serde_json::from_value(contact(2, 1, false, 1)).unwrap();
    assert_eq!(members::effective_revoked(Some(&[]), Some(&[ended])), Some(vec!["user_sam".to_owned()]));
    assert_eq!(members::effective_revoked(Some(&listed), None), Some(listed.clone()), "an older cloud: its list");
    assert_eq!(members::effective_revoked(None, None), None, "a cloud that predates revoking changes nothing");
}

#[tokio::test]
async fn a_binding_is_stamped_with_the_contact_epoch_new_or_from_before_contacts() {
    let r = Rig::new().await;
    // New: the invite is accepted and the contact is listed in the same pull.
    let made = call(&r, "createInvite", json!({"name": "Sam", "agents": {"house": "member"}})).await.unwrap();
    let member = json!([{"membershipId": "mem_sam", "userId": "user_sam", "inviteId": made["inviteId"]}]);
    let mut v = state(&r, false, &[], Some(vec![contact(3, 1, true, 0)]));
    v["memberships"] = member;
    pull(&r, v).await.unwrap();
    assert_eq!(r.hub.store.memberships().unwrap().len(), 1, "the invited account joined");
    assert_eq!(r.hub.store.membership_epoch("mem_sam").unwrap(), Some(3), "stamped with the contact's current epoch");

    // From before contacts: bound with no epoch, taken as current at its first sync with a contact, and not ended.
    // The first rig holds the one-at-a-time guard: a second would wait for it for ever.
    drop(r);
    let r = Rig::new().await;
    joined(&r).await;
    assert_eq!(r.hub.store.membership_epoch("mem_sam").unwrap(), None);
    pull(&r, state(&r, true, &[], Some(vec![contact(5, 1, true, 0)]))).await.unwrap();
    assert_eq!(r.hub.store.membership_epoch("mem_sam").unwrap(), Some(5));
    assert!(r.allowed("sam", "house"), "a binding without a stamp is not ended for lacking one");
}

#[tokio::test]
async fn a_binding_made_before_the_base_of_its_live_contact_ends() {
    let r = with_a_live_contact().await;
    assert_eq!(r.hub.store.membership_epoch("mem_sam").unwrap(), Some(2));
    // A fresh start of the contact: the base moves past the epoch the binding was made under.
    pull(&r, state(&r, true, &[], Some(vec![contact(4, 4, true, 0)]))).await.unwrap();
    assert!(r.hub.store.memberships().unwrap().is_empty(), "the old lend ended");
    assert!(r.hub.store.devices_of("sam").unwrap().is_empty());
    assert!(r.who("user_sam")["person"].is_null(), "and the account is no longer bound");
}

#[tokio::test]
async fn an_undo_keeps_the_base_so_the_binding_made_before_the_remove_stays_good() {
    let r = with_a_live_contact().await;
    // Removed: the contact ends at epoch 3, the cloud lists the revoke and cut the membership.
    pull(&r, state(&r, false, &["user_sam"], Some(vec![contact(3, 1, false, 5)]))).await.unwrap();
    assert!(!r.allowed("sam", "house"));
    assert_eq!(r.hub.store.suspended_of("sam").unwrap().memberships, 1);
    // Undone: a new epoch, the same base. What she had comes back, still under the epoch it was made.
    pull(&r, state(&r, true, &[], Some(vec![contact(4, 1, true, 6)]))).await.unwrap();
    assert!(r.allowed("sam", "house") && r.allowed("sam", "money"), "undo restores the agents she had");
    assert_eq!(r.hub.store.memberships().unwrap().len(), 1);
    assert_eq!(r.hub.store.membership_epoch("mem_sam").unwrap(), Some(2), "the stamp came back with the binding");
    assert_eq!(r.hub.store.devices_of("sam").unwrap().len(), 1);
}

#[tokio::test]
async fn an_older_cloud_with_no_contacts_changes_nothing() {
    let r = Rig::new().await;
    joined(&r).await;
    pull(&r, state(&r, true, &[], None)).await.unwrap();
    assert_eq!(r.hub.store.contacts().unwrap(), vec![]);
    assert_eq!(r.hub.store.membership_epoch("mem_sam").unwrap(), None, "no contact row: no stamp");
    assert!(r.allowed("sam", "house"));
    // A revoke is asked as before 4a, with no mode, which the cloud reads as a pause that can't end a contact.
    call(&r, "revokePerson", json!({"personId": "sam", "mode": "remove"})).await.unwrap();
    assert_eq!(revoke_post(&r), json!({"userId": "user_sam"}));
    assert!(!r.allowed("sam", "house"), "the local revoke is the same");
    call(&r, "unrevokePerson", json!({"personId": "sam"})).await.unwrap();
    assert_eq!(unrevoke_post(&r), json!({"userId": "user_sam"}));
    assert!(call(&r, "people", json!({})).await.unwrap()["people"][0]["contact"].is_null());
}

#[tokio::test]
async fn a_pause_names_the_pause_generation_and_keeps_the_contact_live() {
    let r = with_a_live_contact().await;
    r.fake.answers.lock().unwrap().insert(
        "/v1/host/people/revoke".into(),
        json!({"ok": true, "status": "ok", "epoch": 2, "live": true, "pgen": 5}),
    );
    // No mode is a pause.
    call(&r, "revokePerson", json!({"personId": "sam"})).await.unwrap();
    assert_eq!(revoke_post(&r), json!({"userId": "user_sam", "mode": "pause", "pgen": 4}));
    assert!(!r.allowed("sam", "house"), "the agents are cut");
    let sam = call(&r, "people", json!({})).await.unwrap()["people"][0].clone();
    assert_eq!(
        sam["contact"],
        json!({"userId": "user_sam", "contactId": "ct_sam", "live": true, "epoch": 2, "pgen": 5, "paused": true, "removed": false})
    );

    // The resume names the generation the pause left.
    r.fake.answers.lock().unwrap().insert(
        "/v1/host/people/unrevoke".into(),
        json!({"ok": true, "status": "ok", "epoch": 2, "live": true, "pgen": 6}),
    );
    call(&r, "unrevokePerson", json!({"personId": "sam"})).await.unwrap();
    assert_eq!(unrevoke_post(&r), json!({"userId": "user_sam", "mode": "pause", "pgen": 5}));
    assert!(r.allowed("sam", "house"));
    let sam = call(&r, "people", json!({})).await.unwrap()["people"][0].clone();
    assert_eq!(
        sam["contact"],
        json!({"userId": "user_sam", "contactId": "ct_sam", "live": true, "epoch": 2, "pgen": 6, "paused": false, "removed": false})
    );
}

#[tokio::test]
async fn a_remove_names_the_epoch_and_its_undo_names_the_ended_one() {
    let r = with_a_live_contact().await;
    r.fake.answers.lock().unwrap().insert(
        "/v1/host/people/revoke".into(),
        json!({"ok": true, "status": "ok", "epoch": 2, "live": false, "pgen": 5}),
    );
    call(&r, "revokePerson", json!({"personId": "sam", "mode": "remove"})).await.unwrap();
    assert_eq!(revoke_post(&r), json!({"userId": "user_sam", "mode": "remove", "epoch": 2}));
    assert!(!r.allowed("sam", "house"));
    let sam = call(&r, "people", json!({})).await.unwrap()["people"][0].clone();
    assert_eq!(
        sam["contact"],
        json!({"userId": "user_sam", "contactId": "ct_sam", "live": false, "epoch": 2, "pgen": 5, "paused": false, "removed": true})
    );

    // The synced contact is ended, so the undo is the remove's undo, not a resume.
    r.fake.answers.lock().unwrap().insert(
        "/v1/host/people/unrevoke".into(),
        json!({"ok": true, "status": "ok", "epoch": 3, "live": true, "pgen": 6}),
    );
    call(&r, "unrevokePerson", json!({"personId": "sam"})).await.unwrap();
    assert_eq!(unrevoke_post(&r), json!({"userId": "user_sam", "mode": "remove", "epoch": 2}));
    assert!(r.allowed("sam", "house"), "undo brings back what she had");
}

#[tokio::test]
async fn a_remove_the_cloud_already_made_counts_as_done() {
    let r = with_a_live_contact().await;
    r.fake.answers.lock().unwrap().insert(
        "/v1/host/people/revoke".into(),
        json!({"ok": true, "status": "alreadyEnded", "epoch": 2, "live": false, "pgen": 5}),
    );
    call(&r, "revokePerson", json!({"personId": "sam", "mode": "remove"})).await.unwrap();
    assert!(!r.allowed("sam", "house"), "a double tap, or a remove from the phone first, is a success");
    // A second tap is the same request again.
    call(&r, "revokePerson", json!({"personId": "sam", "mode": "remove"})).await.unwrap();
    assert_eq!(revoke_post(&r), json!({"userId": "user_sam", "mode": "remove", "epoch": 2}));
}

#[tokio::test]
async fn a_stale_epoch_pulls_says_so_and_changes_nothing_here() {
    let r = with_a_live_contact().await;
    // The phone undid and removed again meanwhile: the cloud's contact is at epoch 5.
    r.set_cloud_state(state(&r, true, &[], Some(vec![contact(5, 1, true, 4)])));
    r.fake.answers.lock().unwrap().insert(
        "/v1/host/people/revoke".into(),
        json!({"ok": false, "status": "staleEpoch", "epoch": 5, "live": true}),
    );
    let e = call(&r, "revokePerson", json!({"personId": "sam", "mode": "remove"})).await.unwrap_err();
    assert!(format!("{e:#}").contains("Something changed, try again"), "{e:#}");
    assert!(r.allowed("sam", "house"), "the local change was not made");
    assert_eq!(r.who("user_sam")["revoked"], false);
    assert_eq!(r.hub.store.devices_of("sam").unwrap().len(), 1);
    assert_eq!(r.hub.store.memberships().unwrap().len(), 1);
    assert_eq!(r.hub.store.contact_of_user("user_sam").unwrap().epoch, 5, "it pulled, so the retry names epoch 5");

    // The retry names the epoch it pulled.
    r.fake.answers.lock().unwrap().insert(
        "/v1/host/people/revoke".into(),
        json!({"ok": true, "status": "ok", "epoch": 5, "live": false, "pgen": 5}),
    );
    call(&r, "revokePerson", json!({"personId": "sam", "mode": "remove"})).await.unwrap();
    assert_eq!(revoke_post(&r), json!({"userId": "user_sam", "mode": "remove", "epoch": 5}));
    assert!(!r.allowed("sam", "house"));
}

#[tokio::test]
async fn a_stale_pause_or_a_pause_of_a_removed_contact_changes_nothing_here() {
    for status in ["stalePause", "removed"] {
        let r = with_a_live_contact().await;
        r.fake.answers.lock().unwrap().insert(
            "/v1/host/people/revoke".into(),
            json!({"ok": false, "status": status, "epoch": 2, "live": true, "pgen": 9}),
        );
        let e = call(&r, "revokePerson", json!({"personId": "sam"})).await.unwrap_err();
        assert!(format!("{e:#}").contains("Something changed, try again"), "{status}: {e:#}");
        assert!(r.allowed("sam", "house"), "{status}: nothing was cut");
        assert_eq!(r.hub.store.devices_of("sam").unwrap().len(), 1);
    }
}

#[tokio::test]
async fn an_undo_the_cloud_says_is_already_live_is_not_run_here_and_follows_what_the_pull_applies() {
    let r = with_a_live_contact().await;
    // Removed (epoch 2 ended, listed revoked): this Mac applied it.
    pull(&r, state(&r, false, &["user_sam"], Some(vec![contact(2, 1, false, 5)]))).await.unwrap();
    assert!(!r.allowed("sam", "house"));
    // The undo was made elsewhere and a pause followed: the cloud says alreadyLive but still lists her revoked.
    r.fake.answers.lock().unwrap().insert(
        "/v1/host/people/unrevoke".into(),
        json!({"ok": true, "status": "alreadyLive", "epoch": 3, "live": true, "pgen": 7}),
    );
    r.set_cloud_state(state(&r, false, &["user_sam"], Some(vec![contact(3, 1, true, 7)])));
    let e = call(&r, "unrevokePerson", json!({"personId": "sam"})).await.unwrap_err();
    assert!(format!("{e:#}").contains("Something changed, try again"), "{e:#}");
    assert_eq!(r.who("user_sam")["revoked"], true, "she stays revoked: the undo was not run here");
    assert!(!r.allowed("sam", "house"));

    // Had the cloud no longer listed her as revoked, the pull restores her and that is the answer.
    r.set_cloud_state(state(&r, true, &[], Some(vec![contact(3, 1, true, 8)])));
    let out = call(&r, "unrevokePerson", json!({"personId": "sam"})).await.unwrap();
    assert_eq!(out["revoked"], false);
    assert!(r.allowed("sam", "house"));
}

#[tokio::test]
async fn a_pause_of_a_contact_this_mac_knows_is_ended_is_a_remove_of_that_epoch_and_counts_when_already_ended() {
    let r = with_a_live_contact().await;
    pull(&r, state(&r, false, &["user_sam"], Some(vec![contact(3, 1, false, 5)]))).await.unwrap();
    r.fake.answers.lock().unwrap().insert(
        "/v1/host/people/revoke".into(),
        json!({"ok": true, "status": "alreadyEnded", "epoch": 3, "live": false, "pgen": 5}),
    );
    call(&r, "revokePerson", json!({"personId": "sam"})).await.unwrap();
    assert_eq!(revoke_post(&r), json!({"userId": "user_sam", "mode": "remove", "epoch": 3}));
}

#[tokio::test]
async fn a_failed_contacts_write_leaves_the_lease_out_of_sync() {
    use crate::remote::sync_lease;
    let r = Rig::new().await;
    joined(&r).await;
    // What the relay does around a pull: the lease is out when the cloud says it changed and renews only on an Ok pull.
    sync_lease::changed(&r.hub);
    rusqlite::Connection::open(r.dir.join("t.db")).unwrap().execute_batch("DROP TABLE pc_contacts;").unwrap();
    let failed = pull(&r, state(&r, false, &[], Some(vec![contact(2, 1, false, 1)]))).await;
    assert!(failed.is_err(), "the relay renews the lease only on Ok, so none is renewed");
    assert!(
        !sync_lease::wait(&r.hub, std::time::Duration::from_millis(150)).await,
        "a failed pull leaves it out of sync"
    );
    assert_eq!(r.who("user_sam")["revoked"], false);
}

#[tokio::test]
async fn by_the_time_the_pull_returns_ok_the_ended_contact_is_a_revoke() {
    use crate::remote::sync_lease;
    let r = Rig::new().await;
    joined(&r).await;
    sync_lease::changed(&r.hub);
    let mark = sync_lease::mark(&r.hub);
    pull(&r, state(&r, false, &[], Some(vec![contact(2, 1, false, 1)]))).await.unwrap();
    assert_eq!(r.who("user_sam")["revoked"], true, "already applied when the pull returns");
    sync_lease::pulled(&r.hub, mark);
    assert!(sync_lease::wait(&r.hub, std::time::Duration::ZERO).await, "and only now may the lease renew");
}

/// `contact`, but the other person invited the owner (the cloud's `mine: false`).
fn theirs(epoch: i64, base: i64, live: bool, pgen: i64) -> Value {
    let mut c = contact(epoch, base, live, pgen);
    c["mine"] = json!(false);
    c
}

#[test]
fn a_contact_the_other_person_made_adds_nothing_to_the_effective_revoked() {
    let hers: kith_wire::cloud::HostContact = serde_json::from_value(theirs(2, 1, false, 1)).unwrap();
    let mine: kith_wire::cloud::HostContact = serde_json::from_value(contact(2, 1, false, 1)).unwrap();
    assert_eq!(
        members::effective_revoked(Some(&[]), Some(std::slice::from_ref(&hers))),
        Some(vec![]),
        "her end is hers"
    );
    assert_eq!(
        members::effective_revoked(Some(&[]), Some(&[mine, hers])),
        Some(vec!["user_sam".to_owned()]),
        "a cloud that doesn't say whose it is (no `mine`) is the owner's, as before"
    );
}

#[tokio::test]
async fn a_contact_the_other_person_ended_never_revokes_them_here() {
    let r = Rig::new().await;
    joined(&r).await;
    // She invited the owner and ended it. The cloud's revoke list is empty, so the union is all there is to revoke on.
    pull(&r, state(&r, true, &[], Some(vec![theirs(2, 1, false, 1)]))).await.unwrap();
    assert_eq!(r.who("user_sam")["revoked"], false);
    assert!(r.allowed("sam", "house") && r.allowed("sam", "money"), "her agents are as they were");
    assert!(!r.hub.store.contact_of_user("user_sam").unwrap().mine);
    // The same contact from a cloud that predates `mine` is the owner's, and does revoke (#1346).
    pull(&r, state(&r, true, &[], Some(vec![contact(2, 1, false, 1)]))).await.unwrap();
    assert_eq!(r.who("user_sam")["revoked"], true);
    assert!(r.hub.store.contact_of_user("user_sam").unwrap().mine);
}

#[tokio::test]
async fn a_remove_of_a_person_who_invited_the_owner_is_sent_as_a_remove_and_its_undo_with_no_mode() {
    let r = Rig::new().await;
    joined(&r).await;
    pull(&r, state(&r, true, &[], Some(vec![theirs(2, 1, true, 4)]))).await.unwrap();
    call(&r, "revokePerson", json!({"personId": "sam", "mode": "remove"})).await.unwrap();
    // People share: either side ends a contact, so a remove names the epoch whoever made the contact.
    assert_eq!(revoke_post(&r), json!({"userId": "user_sam", "mode": "remove", "epoch": 2}));
    assert!(!r.allowed("sam", "house"), "her agents are cut all the same");
    call(&r, "unrevokePerson", json!({"personId": "sam"})).await.unwrap();
    assert_eq!(unrevoke_post(&r), json!({"userId": "user_sam"}));
    assert!(r.allowed("sam", "house"));
}
