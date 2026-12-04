//! `proveInvite` with an address proof, and the owner's card for one that doesn't match (guest onboarding D2), against
//! model/InviteWait.tla: P1 no seat while revoked or after Not now, P2 a member only by a proof, the owner's yes for THAT
//! device, or token; P3 after Not now no device seats; P4 undo seats nobody and opens no card; P5 an open card names a
//! waiting device and none is open while revoked; P6 one open card per person. Signed with a throwaway key.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::{Caller, Forbidden, NotAllowed};
use super::dispatch;
use super::proof_jwt::test_keys::{ISSUER, Signer, good};
use super::proof_jwt::{self};
use super::rig::Rig;
use crate::remote::members::{self, Listed};
use crate::store::Entry;
use serde_json::{Value, json};

async fn call(r: &Rig, who: &Caller, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, who, method, b).await
}

struct Ben {
    r: Rig,
    signer: Signer,
    invite: String,
    token: String,
    person: String,
}

/// Ben, invited with `address`, has joined (the cloud lists his membership). `matched`: this host takes a matched proof.
async fn ben(address: Option<&str>, matched: bool) -> Ben {
    let r = Rig::new().await;
    super::invite_proof::forget_attempts();
    r.owner_bot("house");
    let signer = Signer::new("ins_1");
    r.hub.store.kv_set("test_clerk_issuer", ISSUER).unwrap();
    if matched {
        r.hub.store.kv_set("test_matched_proof", "1").unwrap();
    }
    proof_jwt::seed_for_test(ISSUER, signer.jwks());
    let mut body = json!({"name": "Ben", "agents": {"house": "member"}});
    if let Some(a) = address {
        body["address"] = a.into();
    }
    let made = call(&r, &Caller::Local, "createInvite", body).await.unwrap();
    let invite = made["inviteId"].as_str().unwrap().to_owned();
    let token = made["link"].as_str().unwrap().rsplit("t=").next().unwrap().to_owned();
    let person = made["personId"].as_str().unwrap().to_owned();
    let listed = [Listed {
        membership_id: "mem_ben".into(),
        user_id: "user_ben".into(),
        invite_id: invite.clone(),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
    Ben { r, signer, invite, token, person }
}

impl Ben {
    fn phone(&self, key: &str) -> Caller {
        self.r.unproven_device(key, Some(&self.person))
    }

    fn id_token(&self, sub: &str, email: &str) -> String {
        self.signer.sign(&good(sub, email))
    }

    async fn prove_with(&self, who: &Caller, id_token: &str) -> anyhow::Result<Value> {
        call(&self.r, who, "proveInvite", json!({"inviteId": self.invite, "idToken": id_token})).await
    }

    async fn prove(&self, who: &Caller, email: &str) -> anyhow::Result<Value> {
        self.prove_with(who, &self.id_token("user_ben", email)).await
    }

    fn cards(&self) -> Vec<Entry> {
        self.r.hub.store.pending_invite_waits()
    }

    fn proven(&self, key: &str) -> bool {
        self.r.hub.store.device_proven(key)
    }

    async fn answer(&self, card: &Entry, option: &str) -> anyhow::Result<Value> {
        call(&self.r, &Caller::Local, "respondPermission", json!({"entryId": card.id, "optionId": option})).await
    }
}

fn denied(e: &anyhow::Error) -> bool {
    e.is::<NotAllowed>() || e.is::<Forbidden>()
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_matched_proof_seats_the_device_at_once() {
    let b = ben(Some("Ben@Example.com"), true).await;
    let phone = b.phone("ben-phone");
    let said = b.prove(&phone, "ben@example.com").await.unwrap();
    assert_eq!(said, json!({"proven": true}));
    assert!(b.proven("ben-phone"));
    assert!(b.cards().is_empty(), "no card for someone who proved the address");
    let again = b.prove(&phone, "ben@example.com").await.unwrap_err();
    assert!(format!("{again:#}").contains("already shown its invite"), "{again:#}");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn with_the_switch_off_even_a_matching_address_goes_through_the_card() {
    let b = ben(Some("ben@example.com"), false).await;
    let phone = b.phone("ben-phone");
    let said = b.prove(&phone, "ben@example.com").await.unwrap();
    assert_eq!(said, json!({"proven": false, "waiting": true}));
    assert!(!b.proven("ben-phone"));
    assert_eq!(b.cards().len(), 1);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn another_address_a_phone_invite_or_no_address_waits_for_the_owner_with_the_tokens_email_on_the_card() {
    for (address, signed_in) in [
        (Some("ben@example.com"), "ben.other@gmail.com"),
        (Some("+61412345678"), "ben@example.com"),
        (Some("ben@example.com"), "abc123@privaterelay.appleid.com"),
        (None, "ben@example.com"),
    ] {
        let b = ben(address, true).await;
        let phone = b.phone("ben-phone");
        let mut claims = good("user_ben", signed_in);
        claims["provider"] = "google".into();
        let said = b.prove_with(&phone, &b.signer.sign(&claims)).await.unwrap();
        assert_eq!(said, json!({"proven": false, "waiting": true}), "{address:?} {signed_in}");
        assert!(!b.proven("ben-phone"));
        let cards = b.cards();
        assert_eq!(cards.len(), 1);
        let d = &cards[0].data;
        assert_eq!(d["title"], "Ben used your invite");
        assert!(d["detail"].as_str().unwrap().contains(&format!("Signed in as {signed_in} · Google")), "{d}");
        assert_eq!(d["inviteWait"]["device"], "ben-phone");
        let names: Vec<_> = d["options"].as_array().unwrap().iter().map(|o| o["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Let Ben in", "Not now"]);
        // Unproven still reaches nothing else.
        assert!(call(&b.r, &phone, "history", json!({})).await.is_err());
    }
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_unverified_email_never_matches() {
    let b = ben(Some("ben@example.com"), true).await;
    let phone = b.phone("ben-phone");
    let mut claims = good("user_ben", "ben@example.com");
    claims["email_verified"] = false.into();
    let said = b.prove_with(&phone, &b.signer.sign(&claims)).await.unwrap();
    assert_eq!(said["proven"], false);
    assert!(!b.proven("ben-phone"));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_token_that_does_not_hold_up_is_refused_and_leaves_no_card() {
    let b = ben(Some("ben@example.com"), true).await;
    let phone = b.phone("ben-phone");
    let now = crate::store::now_ms() / 1000;
    let mut expired = good("user_ben", "ben@example.com");
    expired["exp"] = (now - 120).into();
    let mut aud = good("user_ben", "ben@example.com");
    aud["aud"] = "something-else".into();
    let mut azp = good("user_ben", "ben@example.com");
    azp["azp"] = "https://evil.example".into();
    let stranger = Signer::new("ins_1");
    let bad = [
        ("expired", b.signer.sign(&expired)),
        ("wrong audience", b.signer.sign(&aud)),
        ("wrong azp", b.signer.sign(&azp)),
        ("bad signature", stranger.sign(&good("user_ben", "ben@example.com"))),
        ("another account", b.id_token("user_someone_else", "ben@example.com")),
        ("not a token", "abc".to_owned()),
    ];
    for (why, token) in bad {
        let e = b.prove_with(&phone, &token).await.unwrap_err();
        assert!(e.is::<NotAllowed>(), "{why}: {e:#}");
        assert!(!b.proven("ben-phone"), "{why}");
        assert!(b.cards().is_empty(), "{why}");
        assert!(b.r.hub.store.wait_of("ben-phone").is_none(), "{why}");
    }
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_token_still_proves_and_a_wrong_one_does_not() {
    let b = ben(None, false).await;
    let phone = b.phone("ben-phone");
    let e = call(&b.r, &phone, "proveInvite", json!({"inviteId": b.invite, "token": "wrong"})).await.unwrap_err();
    assert!(e.is::<NotAllowed>());
    call(&b.r, &phone, "proveInvite", json!({"inviteId": b.invite, "token": b.token})).await.unwrap();
    assert!(b.proven("ben-phone"));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn one_card_per_person_and_the_yes_seats_only_the_device_it_names() {
    let b = ben(None, false).await;
    let (d1, d2) = (b.phone("ben-phone"), b.phone("ben-ipad"));
    b.prove(&d1, "ben@example.com").await.unwrap();
    b.prove(&d2, "ben@example.com").await.unwrap();
    let cards = b.cards();
    assert_eq!(cards.len(), 1, "two waiting devices, one card");
    assert_eq!(cards[0].data["inviteWait"]["device"], "ben-phone");
    b.answer(&cards[0], "allow").await.unwrap();
    assert!(b.proven("ben-phone"));
    assert!(!b.proven("ben-ipad"), "the iPad was never shown to the owner");
    assert!(b.cards().is_empty());
    // The iPad asks again when it next connects and gets a card of its own.
    b.prove(&d2, "ben@example.com").await.unwrap();
    assert_eq!(b.cards().len(), 1);
    assert_eq!(b.cards()[0].data["inviteWait"]["device"], "ben-ipad");
    // Answered once however often it is sent.
    assert_eq!(b.answer(&cards[0], "allow").await.unwrap(), json!({"closed": true}));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_yes_rechecks_so_a_revoke_or_a_removed_device_beats_a_stale_card() {
    // A revoke between the card and the tap: the card was withdrawn, and a tap on it seats nobody.
    {
        let b = ben(None, false).await;
        let phone = b.phone("ben-phone");
        b.prove(&phone, "ben@example.com").await.unwrap();
        let card = b.cards().remove(0);
        call(&b.r, &Caller::Local, "revokePerson", json!({"personId": b.person})).await.unwrap();
        assert!(b.cards().is_empty(), "the revoke withdrew the card");
        let said = b.answer(&card, "allow").await.unwrap();
        assert_eq!(said, json!({"closed": true}));
        assert!(!b.proven("ben-phone"));
    }

    // The device was set aside meanwhile (its row gone): the yes finds nobody waiting.
    let b = ben(None, false).await;
    let phone = b.phone("ben-phone");
    b.prove(&phone, "ben@example.com").await.unwrap();
    let card = b.cards().remove(0);
    b.r.hub.store.remove_device("ben-phone").unwrap();
    assert_eq!(b.answer(&card, "allow").await.unwrap(), json!({"closed": true}));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn not_now_removes_the_membership_here_and_in_the_cloud_and_nothing_seats_after() {
    let b = ben(Some("ben@example.com"), true).await;
    let phone = b.phone("ben-phone");
    // A first device the address does not match: Not now.
    b.prove(&phone, "someone.else@example.com").await.unwrap();
    let card = b.cards().remove(0);
    b.answer(&card, "notnow").await.unwrap();
    assert!(b.r.hub.store.memberships().unwrap().is_empty(), "the host's own record is clear at once");
    assert!(b.cards().is_empty());
    assert!(
        b.r.posts().iter().any(|(p, _)| p.ends_with("mem_ben/revoke") || p.contains("mem_ben")),
        "the cloud is told the membership ended: {:?}",
        b.r.posts()
    );
    // The cloud has not caught up yet and still lists the membership; the device is approved again, and now even a
    // matching proof must not seat it, nor a new card open.
    let listed = [Listed {
        membership_id: "mem_ben".into(),
        user_id: "user_ben".into(),
        invite_id: b.invite.clone(),
        ..Default::default()
    }];
    members::apply(&b.r.hub, Some(&b.r.bin), &listed, Some("user_owner")).await.unwrap();
    assert!(b.r.hub.store.memberships().unwrap().is_empty(), "a used invite takes no membership twice");
    let phone = b.phone("ben-phone");
    let e = b.prove(&phone, "ben@example.com").await.unwrap_err();
    assert!(denied(&e), "{e:#}");
    assert!(!b.proven("ben-phone"));
    assert!(b.cards().is_empty());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_revoke_withdraws_the_card_and_an_undo_seats_nobody_and_opens_no_card() {
    let b = ben(None, false).await;
    let phone = b.phone("ben-phone");
    b.prove(&phone, "ben@example.com").await.unwrap();
    let card = b.cards().remove(0);
    call(&b.r, &Caller::Local, "revokePerson", json!({"personId": b.person})).await.unwrap();
    assert!(b.cards().is_empty());
    assert_eq!(b.r.hub.store.entry(&card.id).unwrap().data["status"], "cancelled");
    assert!(b.r.hub.store.wait_of("ben-phone").is_none(), "waiting is cleared");
    call(&b.r, &Caller::Local, "unrevokePerson", json!({"personId": b.person})).await.unwrap();
    assert!(b.cards().is_empty(), "an undo opens no card");
    assert!(b.r.hub.store.device("ben-phone").is_some(), "his device comes back");
    assert!(!b.proven("ben-phone"), "unproven, never a member by the undo");
    assert!(b.r.hub.store.wait_of("ben-phone").is_none());
    // His next connect proves again, and the owner is asked again.
    b.prove(&phone, "ben@example.com").await.unwrap();
    assert_eq!(b.cards().len(), 1);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn nothing_is_proved_while_the_person_is_set_aside() {
    let b = ben(Some("ben@example.com"), true).await;
    // A revoke, then a device of theirs that shows up anyway (it is approved again before the undo).
    call(&b.r, &Caller::Local, "revokePerson", json!({"personId": b.person})).await.unwrap();
    let phone = b.phone("late-phone");
    let e = b.prove(&phone, "ben@example.com").await.unwrap_err();
    assert!(e.is::<NotAllowed>(), "{e:#}");
    let e = call(&b.r, &phone, "proveInvite", json!({"inviteId": b.invite, "token": b.token})).await.unwrap_err();
    assert!(e.is::<NotAllowed>(), "the token too: {e:#}");
    assert!(!b.proven("late-phone"));
    assert!(b.cards().is_empty());
    assert!(b.r.hub.store.wait_of("late-phone").is_none());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_pull_that_sees_the_membership_cut_leaves_cut_devices_cut_and_only_a_removal_clears_them() {
    let b = ben(None, false).await;
    let phone = b.phone("ben-phone");
    b.prove(&phone, "ben@example.com").await.unwrap();
    call(&b.r, &Caller::Local, "revokePerson", json!({"personId": b.person})).await.unwrap();
    // The cloud still lists him (or no longer does, as a revoke elsewhere would show): the cut devices stay cut.
    for listed in [
        vec![],
        vec![Listed {
            membership_id: "mem_ben".into(),
            user_id: "user_ben".into(),
            invite_id: b.invite.clone(),
            ..Default::default()
        }],
    ] {
        members::apply(&b.r.hub, Some(&b.r.bin), &listed, Some("user_owner")).await.unwrap();
        assert_eq!(b.r.hub.store.suspended_of(&b.person).unwrap().devices, 1, "{} listed", listed.len());
    }
    call(&b.r, &Caller::Local, "unrevokePerson", json!({"personId": b.person})).await.unwrap();
    assert!(b.r.hub.store.device("ben-phone").is_some(), "undo restores exactly what he had");
    // A removal (the membership gone from the cloud while he is live) does clear his devices.
    members::apply(&b.r.hub, Some(&b.r.bin), &[], Some("user_owner")).await.unwrap();
    assert!(b.r.hub.store.device("ben-phone").is_none());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn not_now_on_a_new_device_of_a_seated_member_removes_only_that_device() {
    let b = ben(None, false).await;
    let (d1, d2) = (b.phone("ben-phone"), b.phone("ben-ipad"));
    call(&b.r, &d1, "proveInvite", json!({"inviteId": b.invite, "token": b.token})).await.unwrap();
    b.prove(&d2, "ben@example.com").await.unwrap();
    let card = b.cards().remove(0);
    assert_eq!(card.data["title"], "Ben signed in on a new device");
    assert_eq!(card.data["options"][0]["name"], "Let this device in");
    b.answer(&card, "notnow").await.unwrap();
    assert!(b.r.hub.store.device("ben-ipad").is_none(), "the new device is gone");
    assert!(b.proven("ben-phone"), "his seated device stays");
    assert_eq!(b.r.hub.store.memberships().unwrap().len(), 1, "and he stays a member");
    assert!(b.cards().is_empty());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_card_closes_when_its_device_stops_waiting() {
    let b = ben(None, false).await;
    let phone = b.phone("ben-phone");
    b.prove(&phone, "ben@example.com").await.unwrap();
    assert_eq!(b.cards().len(), 1);
    b.r.hub.store.remove_device("ben-phone").unwrap();
    crate::cards::invite_wait::sweep(&b.r.hub);
    assert!(b.cards().is_empty(), "no card for a device that is gone");
    // And a membership that ends withdraws it at once.
    let phone = b.phone("ben-phone");
    b.prove(&phone, "ben@example.com").await.unwrap();
    assert_eq!(b.cards().len(), 1);
    b.r.hub.store.remove_membership("mem_ben").unwrap();
    members::end_access(&b.r.hub, Some(&b.r.bin), &b.person).await.unwrap();
    assert!(b.cards().is_empty());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_sweep_never_closes_a_card_an_answer_closed_or_one_whose_lock_is_taken() {
    let b = ben(None, false).await;
    let phone = b.phone("ben-phone");
    b.prove(&phone, "ben@example.com").await.unwrap();
    let card = b.cards().remove(0);
    // An answer is in flight (it holds the lock): the sweep leaves everything for the next tick.
    b.r.hub.store.remove_device("ben-phone").unwrap();
    {
        let _held = crate::cards::invite_wait::hold_for_test().await;
        crate::cards::invite_wait::sweep(&b.r.hub);
        assert_eq!(b.cards().len(), 1, "skipped while the lock is busy");
    }
    // A card the answer closed stays as the answer left it, whatever a sweep thinks of its row.
    let mut data = b.r.hub.store.entry(&card.id).unwrap().data;
    data["status"] = "answered".into();
    data["selected"] = "allow".into();
    b.r.hub.set_entry(&card.id, &data);
    crate::cards::invite_wait::sweep(&b.r.hub);
    crate::cards::invite_wait::withdraw_person(&b.r.hub, &b.person);
    let after = b.r.hub.store.entry(&card.id).unwrap().data;
    assert_eq!((after["status"].as_str(), after["selected"].as_str()), (Some("answered"), Some("allow")));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn not_now_for_a_second_account_of_the_same_person_keeps_the_first_ones_membership() {
    let b = ben(None, false).await;
    let d1 = b.phone("ben-phone");
    call(&b.r, &d1, "proveInvite", json!({"inviteId": b.invite, "token": b.token})).await.unwrap();
    let made = call(&b.r, &Caller::Local, "createInvite", json!({"personId": b.person, "agents": {"house": "member"}}))
        .await
        .unwrap();
    let second = made["inviteId"].as_str().unwrap().to_owned();
    let listed = [
        Listed {
            membership_id: "mem_ben".into(),
            user_id: "user_ben".into(),
            invite_id: b.invite.clone(),
            ..Default::default()
        },
        Listed {
            membership_id: "mem_ben2".into(),
            user_id: "user_ben2".into(),
            invite_id: second.clone(),
            ..Default::default()
        },
    ];
    members::apply(&b.r.hub, Some(&b.r.bin), &listed, Some("user_owner")).await.unwrap();
    let d2 = b.phone("ben-ipad");
    let token = b.signer.sign(&good("user_ben2", "other@example.com"));
    let said = call(&b.r, &d2, "proveInvite", json!({"inviteId": second, "idToken": token})).await.unwrap();
    assert_eq!(said["waiting"], true);
    let card = b.cards().remove(0);
    assert_eq!(card.data["inviteWait"]["seated"], false, "the second membership never had a device that proved");
    b.answer(&card, "notnow").await.unwrap();
    let left: Vec<String> = b.r.hub.store.memberships().unwrap().into_iter().map(|m| m.membership_id).collect();
    assert_eq!(left, ["mem_ben"], "only the second account's membership went");
    assert!(b.proven("ben-phone"));
    assert!(b.r.hub.store.device("ben-ipad").is_none());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_repaired_device_of_a_seated_member_does_not_make_them_a_first_time_invitee() {
    let b = ben(None, false).await;
    let d1 = b.phone("ben-phone");
    call(&b.r, &d1, "proveInvite", json!({"inviteId": b.invite, "token": b.token})).await.unwrap();
    // The device is paired again: unproven for a moment, with only a sign-in to show.
    let d1 = b.phone("ben-phone");
    assert!(!b.proven("ben-phone"));
    b.prove(&d1, "someone.else@example.com").await.unwrap();
    let card = b.cards().remove(0);
    assert_eq!(card.data["title"], "Ben signed in on a new device", "the membership was seated before");
    b.answer(&card, "notnow").await.unwrap();
    assert_eq!(b.r.hub.store.memberships().unwrap().len(), 1, "he stays a member");
    assert!(b.r.hub.store.device("ben-phone").is_none());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_card_made_for_one_case_is_not_acted_on_in_the_other() {
    let b = ben(None, false).await;
    let phone = b.phone("ben-phone");
    b.prove(&phone, "ben@example.com").await.unwrap();
    let card = b.cards().remove(0);
    assert_eq!(card.data["inviteWait"]["seated"], false);
    // Another device of his proves with the token meanwhile: the membership is seated, the card's words are wrong.
    let other = b.phone("ben-ipad");
    call(&b.r, &other, "proveInvite", json!({"inviteId": b.invite, "token": b.token})).await.unwrap();
    let said = b.answer(&card, "notnow").await.unwrap();
    assert_eq!(said, json!({"closed": true}));
    assert!(b.proven("ben-ipad") && b.r.hub.store.memberships().unwrap().len() == 1, "nothing was acted on");
    assert_eq!(b.r.hub.store.entry(&card.id).unwrap().data["status"], "cancelled");
}
