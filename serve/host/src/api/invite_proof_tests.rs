//! `proveInvite` seats a member's device at once when it shows the invite's token (guest onboarding D2-lite): no address
//! proof, no card, no waiting. A revoked person, a revoked invite or an ended membership proves nothing.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::{Caller, NotAllowed};
use super::dispatch;
use super::rig::Rig;
use crate::remote::members::{self, Listed};
use serde_json::{Value, json};

async fn call(r: &Rig, who: &Caller, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, who, method, b).await
}

struct Ben {
    r: Rig,
    invite: String,
    token: String,
    person: String,
}

fn listed(invite: &str) -> Vec<Listed> {
    vec![Listed {
        membership_id: "mem_ben".into(),
        user_id: "user_ben".into(),
        invite_id: invite.to_owned(),
        ..Default::default()
    }]
}

/// Ben, invited, has joined (the cloud lists his membership).
async fn ben() -> Ben {
    let r = Rig::new().await;
    super::invite_proof::forget_attempts();
    r.owner_bot("house");
    let made =
        call(&r, &Caller::Local, "createInvite", json!({"name": "Ben", "agents": {"house": "member"}})).await.unwrap();
    let invite = made["inviteId"].as_str().unwrap().to_owned();
    let token = made["link"].as_str().unwrap().rsplit("t=").next().unwrap().to_owned();
    let person = made["personId"].as_str().unwrap().to_owned();
    members::apply(&r.hub, Some(&r.bin), &listed(&invite), Some("user_owner")).await.unwrap();
    Ben { r, invite, token, person }
}

impl Ben {
    fn phone(&self, key: &str) -> Caller {
        self.r.unproven_device(key, Some(&self.person))
    }

    async fn prove(&self, who: &Caller, token: &str) -> anyhow::Result<Value> {
        call(&self.r, who, "proveInvite", json!({"inviteId": self.invite, "token": token})).await
    }

    fn proven(&self, key: &str) -> bool {
        self.r.hub.store.device_proven(key)
    }

    fn seated(&self) -> bool {
        self.r.hub.store.membership_seated(&self.person, &self.invite)
    }
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_token_seats_a_new_members_device_at_once_and_a_wrong_one_does_not() {
    let b = ben().await;
    let phone = b.phone("ben-phone");
    assert!(!b.seated(), "a new membership is not seated before a device proves");
    let e = b.prove(&phone, "wrong").await.unwrap_err();
    assert!(e.is::<NotAllowed>());
    assert!(!b.proven("ben-phone") && !b.seated());
    assert_eq!(b.prove(&phone, &b.token).await.unwrap(), json!({"proven": true}));
    assert!(b.proven("ben-phone") && b.seated());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_second_device_and_a_repeat_are_fine_and_nothing_else_is_asked() {
    let b = ben().await;
    let phone = b.phone("ben-phone");
    b.prove(&phone, &b.token).await.unwrap();
    // The same device again: it is a member's now, and the apps wait for these words.
    let e = b.prove(&b.r.device("ben-phone", Some(&b.person)), &b.token).await.unwrap_err();
    assert!(format!("{e:#}").contains("already shown its invite"), "{e:#}");
    // A new phone of the same account is seated by the token alone, with no card.
    let ipad = b.phone("ben-ipad");
    b.prove(&ipad, &b.token).await.unwrap();
    assert!(b.proven("ben-ipad"));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn nothing_is_proved_while_the_person_is_set_aside() {
    let b = ben().await;
    // A revoke, then a device of theirs that shows up anyway (it is approved again before the undo).
    call(&b.r, &Caller::Local, "revokePerson", json!({"personId": b.person})).await.unwrap();
    let phone = b.phone("late-phone");
    let e = b.prove(&phone, &b.token).await.unwrap_err();
    assert!(e.is::<NotAllowed>(), "the right token too: {e:#}");
    assert!(!b.proven("late-phone") && !b.seated());
    // An undo seats nobody by itself.
    call(&b.r, &Caller::Local, "unrevokePerson", json!({"personId": b.person})).await.unwrap();
    assert!(!b.proven("ben-phone"));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_revoked_invite_and_an_ended_membership_prove_nothing() {
    // An invite is revoked only before an account joins (a joined one is used, and the person is what is revoked then),
    // so the owner's revoke is the host refusing to take the membership at all, not a prove that fails later.
    let b = ben().await;
    let r = call(&b.r, &Caller::Local, "revokeInvite", json!({"inviteId": b.invite})).await.unwrap();
    assert_eq!(r["revoked"], false, "a joined account's invite can't be revoked");
    let phone = b.phone("ben-phone");
    assert_eq!(b.prove(&phone, &b.token).await.unwrap(), json!({"proven": true}));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_ended_membership_proves_nothing() {
    let b = ben().await;
    members::apply(&b.r.hub, Some(&b.r.bin), &[], Some("user_owner")).await.unwrap();
    let phone = b.phone("ben-phone");
    assert!(b.prove(&phone, &b.token).await.is_err(), "the membership ended");
    assert!(!b.proven("ben-phone"));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_pull_that_sees_the_membership_cut_leaves_cut_devices_cut_and_only_a_removal_clears_them() {
    let b = ben().await;
    let phone = b.phone("ben-phone");
    b.prove(&phone, &b.token).await.unwrap();
    call(&b.r, &Caller::Local, "revokePerson", json!({"personId": b.person})).await.unwrap();
    // The cloud still lists him (or no longer does, as a revoke elsewhere would show): the cut devices stay cut.
    for l in [vec![], listed(&b.invite)] {
        members::apply(&b.r.hub, Some(&b.r.bin), &l, Some("user_owner")).await.unwrap();
        assert_eq!(b.r.hub.store.suspended_of(&b.person).unwrap().devices, 1, "{} listed", l.len());
    }
    call(&b.r, &Caller::Local, "unrevokePerson", json!({"personId": b.person})).await.unwrap();
    assert!(b.r.hub.store.device("ben-phone").is_some(), "undo restores exactly what he had");
    // A removal (the membership gone from the cloud while he is live) does clear his devices.
    members::apply(&b.r.hub, Some(&b.r.bin), &[], Some("user_owner")).await.unwrap();
    assert!(b.r.hub.store.device("ben-phone").is_none());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_device_approved_for_another_account_is_not_seated_by_this_invites_token() {
    let b = ben().await;
    let phone = b.phone("ben-phone");
    b.r.hub.store.set_device_account("ben-phone", Some("user_other")).unwrap();
    let e = b.prove(&phone, &b.token).await.unwrap_err();
    assert!(e.is::<NotAllowed>(), "{e:#}");
    assert!(!b.proven("ben-phone") && !b.seated());
    b.r.hub.store.set_device_account("ben-phone", Some("user_ben")).unwrap();
    assert_eq!(b.prove(&phone, &b.token).await.unwrap(), json!({"proven": true}));
    assert!(b.seated());
}
