//! People share, host side (design 2026-12-06-people-share 4, 5.2): `shareAgent` to a contact, its retries and the invite it
//! reuses, a person already in, `shareReopen`'s conditions, Stop sharing, the bound-invite rules (C1) of `members::apply`
//! and `proveInvite`, C2's fresh start (forget before un-revoke), and the owner's own revocation row.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::{Caller, NotAllowed};
use super::dispatch;
use super::rig::Rig;
use crate::remote::members::{self, Listed};
use crate::remote::{cloud, forget};
use ed25519_dalek::SigningKey;
use kith_wire::crypto::{b64, x25519_pub};
use kith_wire::pc;
use serde_json::{Value, json};
use x25519_dalek::StaticSecret;

pub(super) const CONTACT: &str = "ct_sam";
pub(super) const SAM: &str = "user_sam";
const MESSAGES: &str = "/v1/host/contacts/ct_sam/messages";

pub(super) async fn call(r: &Rig, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, &Caller::Local, method, b).await
}

pub(super) struct Phone {
    sign: SigningKey,
    box_pub: [u8; 32],
}

impl Phone {
    pub(super) fn new() -> Self {
        Self { sign: SigningKey::from_bytes(&[7u8; 32]), box_pub: x25519_pub(&StaticSecret::from([9u8; 32])) }
    }

    fn listed(&self) -> Value {
        json!({"userId": SAM, "key": b64(self.sign.verifying_key().as_bytes()), "boxKey": b64(&self.box_pub),
            "boxSig": b64(&pc::make_box_sig(&self.sign, SAM, &self.box_pub)), "platform": "ios",
            "name": "Sam's iPhone", "addedAt": 100})
    }
}

/// The cloud's state with Sam's contact: `live`, at `base`, and the account ids the owner holds revoked.
pub(super) fn state(r: &Rig, phone: &Phone, live: bool, base: i64, revoked: &[&str]) -> Value {
    let directory = json!({"devices": [phone.listed()], "computers": [{"userId": "user_owner",
        "computerId": r.hub.identity.computer_id(), "signKey": r.hub.identity.sign_pub_b64(),
        "boxKey": r.hub.identity.box_pub_b64()}]});
    let contact = json!({"userId": SAM, "contactId": CONTACT, "epoch": base, "base": base, "live": live, "pgen": 0,
        "mine": true, "endedBy": if live { Value::Null } else { json!("owner:user_owner") },
        "ender": if live { Value::Null } else { json!("owner") },
        "directory": if live { directory } else { Value::Null }});
    // The cloud lists the accounts this Mac has bound, as it does until something cuts them.
    let members: Vec<Value> = r
        .hub
        .store
        .memberships()
        .unwrap()
        .iter()
        .map(|m| json!({"membershipId": m.membership_id, "userId": m.user_id, "inviteId": m.invite_id}))
        .collect();
    json!({"owner": {"userId": "user_owner"}, "requests": [], "grants": [], "revoked": revoked,
        "memberships": members, "contacts": [contact]})
}

pub(super) async fn pull(r: &Rig) {
    cloud::pull(&r.hub, &cloud::url(&r.hub.store).unwrap()).await.unwrap();
}

/// A computer whose owner has Sam as a live contact (base 1) and two agents.
pub(super) async fn with_sam() -> (Rig, Phone) {
    let r = Rig::new().await;
    r.owner_bot("house");
    r.owner_bot("money");
    let phone = Phone::new();
    r.set_cloud_state(state(&r, &phone, true, 1, &[]));
    r.fake.answers.lock().unwrap().insert(MESSAGES.into(), json!({"status": "ok"}));
    pull(&r).await;
    (r, phone)
}

#[allow(clippy::needless_pass_by_value, reason = "callers pass a fresh json! literal")]
fn share_args(request: &str, agents: Value) -> Value {
    json!({"userId": SAM, "requestId": request, "agents": agents})
}

pub(super) fn house_ask() -> Value {
    json!([{"agent": "house", "level": "ask"}])
}

fn sends(r: &Rig) -> usize {
    r.posts().iter().filter(|(p, _)| p == MESSAGES).count()
}

/// The share event of the chat's message number `n` (oldest first), as the owner's app reads it (`share`, not `system`).
async fn system_of(r: &Rig, n: usize) -> Value {
    let page = call(r, "personChatHistory", json!({"contactId": CONTACT})).await.unwrap();
    page["messages"].as_array().unwrap()[n]["share"].clone()
}

pub(super) async fn share(r: &Rig, request: &str, agents: Value) -> Value {
    call(r, "shareAgent", share_args(request, agents)).await.unwrap()
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_share_to_a_contact_grants_each_agent_at_its_level_and_sends_one_card_with_a_bound_invite() {
    let (r, _phone) = with_sam().await;
    let out =
        share(&r, "req-1", json!([{"agent": "house", "level": "ask"}, {"agent": "money", "level": "work"}])).await;
    assert_eq!(out["sent"], true);
    let card = out["card"].as_str().unwrap();
    assert!(card.starts_with("sc_") && card.len() == 25, "{card}");
    let person = out["personId"].as_str().unwrap();
    assert!(person.starts_with("guest-"), "{person}");
    assert!(r.allowed(person, "house") && r.allowed(person, "money"));
    // A person a share makes has one finite monthly limit over all their agents, and no per-agent budget.
    let cap: Value = serde_json::from_str(&r.auth(&["person-cap", person, "--json"])).unwrap();
    assert_eq!((cap["cap"].as_f64(), cap["off"].as_bool()), (Some(20.0), Some(false)));
    let house: Value = serde_json::from_str(&r.auth(&["resolve", "house", "--person", person])).unwrap();
    assert_eq!(house["budget"].as_str(), Some(""));
    let row = r.hub.store.person(person).unwrap();
    assert_eq!(row.agents.get("house").map(String::as_str), Some("guest"));
    assert_eq!(row.agents.get("money").map(String::as_str), Some("member"));
    assert_eq!(r.hub.store.person_binding(person), (Some(SAM.to_owned()), Some(1)));
    // The card: from the owner's account, with the invite and its token, for this computer.
    let system = system_of(&r, 0).await;
    assert_eq!((system["event"].as_str(), system["card"].as_str()), (Some("agentShared"), Some(card)));
    assert_eq!(system["ofUser"], "user_owner");
    assert_eq!(system["computerId"], r.hub.identity.computer_id());
    assert_eq!(system["agents"].as_array().unwrap().len(), 2);
    let invite = system["inviteId"].as_str().unwrap();
    let bound = r.hub.store.invite_bound(invite);
    assert_eq!((bound.for_user.as_deref(), bound.made_base), (Some(SAM), Some(1)));
    assert_eq!(bound.token.as_deref(), system["token"].as_str());
    // The cloud was told the invite is for Sam, in this start.
    let (_, posted) = r.posts().into_iter().find(|(p, _)| p == "/v1/host/invites").unwrap();
    assert_eq!((posted["forUser"].as_str(), posted["madeBase"].as_i64()), (Some(SAM), Some(1)));
    assert!(posted.get("addrHash").is_none());
    let stored = r.hub.store.invite(invite).unwrap();
    assert!(stored.expires_at - stored.created_at >= 29 * 24 * 3600 * 1000, "a bound invite lasts 30 days");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_retry_with_the_same_request_id_is_the_same_share_and_sends_once() {
    let (r, _phone) = with_sam().await;
    let first = share(&r, "req-1", house_ask()).await;
    let again = share(&r, "req-1", house_ask()).await;
    assert_eq!((first["card"].clone(), first["personId"].clone()), (again["card"].clone(), again["personId"].clone()));
    assert_eq!(again["sent"], true, "a duplicate is not an error");
    assert_eq!(sends(&r), 1, "the retry is the cloud's duplicate: nothing more went out");
    assert_eq!(r.hub.store.invites().unwrap().len(), 1, "no second invite");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_persons_open_bound_invite_is_reused_for_another_share() {
    let (r, _phone) = with_sam().await;
    let one = share(&r, "req-1", house_ask()).await;
    let two = share(&r, "req-2", json!([{"agent": "money", "level": "ask"}])).await;
    assert_eq!(one["personId"], two["personId"], "the pending person is the person");
    assert_ne!(one["card"], two["card"]);
    assert_eq!(system_of(&r, 0).await["inviteId"], system_of(&r, 1).await["inviteId"]);
    assert_eq!(system_of(&r, 0).await["token"], system_of(&r, 1).await["token"]);
    assert_eq!(r.hub.store.invites().unwrap().len(), 1);
    assert_eq!(r.posts().iter().filter(|(p, _)| p == "/v1/host/invites").count(), 1);
}

/// Sam has accepted the bound invite of a first share: bound, in.
pub(super) async fn sam_is_in(r: &Rig) -> (String, String) {
    let out = share(r, "req-1", house_ask()).await;
    let invite = system_of(r, 0).await["inviteId"].as_str().unwrap().to_owned();
    let listed = [Listed {
        membership_id: "mem_sam".into(),
        user_id: SAM.into(),
        invite_id: invite.clone(),
        name: Some("Sam".into()),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
    // The cloud keeps listing the membership from now on.
    r.set_cloud_state(state(r, &Phone::new(), true, 1, &[]));
    (out["personId"].as_str().unwrap().to_owned(), invite)
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_person_already_bound_gets_a_grant_and_a_card_with_no_token() {
    let (r, _phone) = with_sam().await;
    let (person, _) = sam_is_in(&r).await;
    assert!(r.hub.store.membership_of_user(SAM).is_some());
    let two = share(&r, "req-2", json!([{"agent": "money", "level": "work"}])).await;
    assert_eq!(two["personId"], person.as_str());
    assert!(r.allowed(&person, "money"));
    let system = system_of(&r, 1).await;
    assert_eq!(system["card"], two["card"]);
    assert!(system["token"].is_null() && system["inviteId"].is_null() && system["expiresAt"].is_null(), "{system}");
    assert_eq!(r.hub.store.invites().unwrap().len(), 1, "no invite was made for someone already in");
    // The invite that seated them kept no token.
    let used = r.hub.store.invites().unwrap().remove(0);
    assert!(used.used_at.is_some() && r.hub.store.invite_bound(&used.invite_id).token.is_none());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_share_needs_a_live_contact_and_grants_nothing_otherwise() {
    let (r, phone) = with_sam().await;
    let e = call(&r, "shareAgent", json!({"userId": "user_nobody", "requestId": "x", "agents": house_ask()}))
        .await
        .unwrap_err();
    assert!(format!("{e:#}").contains("isn't in your people"), "{e:#}");
    r.set_cloud_state(state(&r, &phone, false, 1, &[]));
    let e = call(&r, "shareAgent", share_args("req-1", house_ask())).await.unwrap_err();
    assert!(format!("{e:#}").contains("isn't in your people"), "{e:#}");
    assert!(r.hub.store.people().unwrap().is_empty() && r.hub.store.invites().unwrap().is_empty());
    assert_eq!(sends(&r), 0);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_member_or_unproven_device_cannot_share() {
    let (r, _phone) = with_sam().await;
    let (person, _) = sam_is_in(&r).await;
    let member = r.device("sam-phone", Some(&person));
    let e = dispatch(&r.hub, &member, "shareAgent", share_args("req-9", house_ask())).await.unwrap_err();
    assert!(e.is::<NotAllowed>(), "{e:#}");
    let unproven = r.unproven_device("sam-new", Some(&person));
    let e = dispatch(&r.hub, &unproven, "shareAgent", share_args("req-9", house_ask())).await.unwrap_err();
    assert!(e.is::<NotAllowed>(), "{e:#}");
    assert!(!super::roles::member_may("shareAgent") && !super::roles::bot_may("shareAgent"));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn stop_sharing_tells_the_chat_and_revokes_the_open_bound_invite() {
    let (r, _phone) = with_sam().await;
    let out = share(&r, "req-1", house_ask()).await;
    let person = out["personId"].as_str().unwrap();
    let invite = system_of(&r, 0).await["inviteId"].as_str().unwrap().to_owned();
    // A level change first: the card hears shareChanged.
    call(&r, "setPersonAccess", json!({"personId": person, "agents": {"house": "member"}})).await.unwrap();
    let changed = system_of(&r, 1).await;
    assert_eq!((changed["event"].as_str(), changed["card"].as_str()), (Some("shareChanged"), out["card"].as_str()));
    assert_eq!(changed["agents"][0]["level"], "work");
    assert!(r.hub.store.invite(&invite).unwrap().revoked_at.is_none(), "still shared: the invite stands");
    // Stop sharing: nothing of the card is left and nobody is in.
    call(&r, "setPersonAccess", json!({"personId": person, "agents": {}})).await.unwrap();
    let stopped = system_of(&r, 2).await;
    assert_eq!((stopped["event"].as_str(), stopped["card"].as_str()), (Some("shareStopped"), out["card"].as_str()));
    assert!(r.hub.store.invite(&invite).unwrap().revoked_at.is_some());
    assert!(r.hub.store.invite_bound(&invite).token.is_none(), "a dead invite keeps no secret");
    assert!(r.posts().iter().any(|(p, _)| *p == format!("/v1/host/invites/{invite}/revoke")));
}

/// A reopen of `card` from `from`; the number of messages the Mac sent after it.
async fn reopen(r: &Rig, from: &str, card: &str) -> usize {
    super::share::reopen(&r.hub, CONTACT, from, card).await.unwrap();
    sends(r)
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_reopen_sends_the_card_again_once_a_minute_and_each_broken_condition_refuses_it() {
    // The good case: the same card again, with the same open invite, and then not again inside the minute.
    let (r, _phone) = with_sam().await;
    let out = share(&r, "req-1", house_ask()).await;
    let card = out["card"].as_str().unwrap().to_owned();
    assert_eq!(reopen(&r, SAM, &card).await, 2);
    let again = system_of(&r, 1).await;
    assert_eq!((again["event"].as_str(), again["card"].as_str()), (Some("agentShared"), Some(card.as_str())));
    assert_eq!(again["inviteId"], system_of(&r, 0).await["inviteId"]);
    assert_eq!(reopen(&r, SAM, &card).await, 2, "at most once a minute per card");

    drop(r);
    // Another account asks for Sam's card.
    let (r, _phone) = with_sam().await;
    let card = share(&r, "req-1", house_ask()).await["card"].as_str().unwrap().to_owned();
    assert_eq!(reopen(&r, "user_eve", &card).await, 1);
    assert_eq!(reopen(&r, SAM, "sc_unknown").await, 1, "a card this Mac never made");

    drop(r);
    // The contact has ended.
    let (r, phone) = with_sam().await;
    let card = share(&r, "req-1", house_ask()).await["card"].as_str().unwrap().to_owned();
    r.set_cloud_state(state(&r, &phone, false, 1, &[]));
    pull(&r).await;
    assert_eq!(reopen(&r, SAM, &card).await, 1);

    drop(r);
    // The grants no longer stand.
    let (r, _phone) = with_sam().await;
    let out = share(&r, "req-1", house_ask()).await;
    let card = out["card"].as_str().unwrap().to_owned();
    r.auth(&["member", "house", out["personId"].as_str().unwrap(), "--rm"]);
    assert_eq!(reopen(&r, SAM, &card).await, 1);

    drop(r);
    // The person is set aside.
    let (r, _phone) = with_sam().await;
    let out = share(&r, "req-1", house_ask()).await;
    let card = out["card"].as_str().unwrap().to_owned();
    r.hub.store.suspend_person(out["personId"].as_str().unwrap()).unwrap();
    assert_eq!(reopen(&r, SAM, &card).await, 1);

    drop(r);
    // The contact is in another start than the card's person.
    let (r, phone) = with_sam().await;
    let card = share(&r, "req-1", house_ask()).await["card"].as_str().unwrap().to_owned();
    let moved = state(&r, &phone, true, 5, &[]);
    put_contacts(&r, &moved);
    assert_eq!(reopen(&r, SAM, &card).await, 1);
}

/// A bound invite is in the store for Sam; `apply` of a membership for `user` of it, in the contact's state as it stands.
async fn apply_for(r: &Rig, user: &str, invite: &str) -> bool {
    let listed = [Listed {
        membership_id: format!("mem_{user}"),
        user_id: user.to_owned(),
        invite_id: invite.to_owned(),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
    r.hub.store.membership_of_user(user).is_some()
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_membership_of_a_bound_invite_is_ignored_for_another_account_a_stale_start_or_an_ended_contact() {
    let (r, phone) = with_sam().await;
    share(&r, "req-1", house_ask()).await;
    let invite = system_of(&r, 0).await["inviteId"].as_str().unwrap().to_owned();
    assert!(!apply_for(&r, "user_eve", &invite).await, "another account");
    // The contact moves to a fresh start without this Mac pulling it person-first: the invite is of the old one.
    let moved = state(&r, &phone, true, 4, &[]);
    put_contacts(&r, &moved);
    assert!(!apply_for(&r, SAM, &invite).await, "an earlier start");
    let ended = state(&r, &phone, false, 1, &[]);
    put_contacts(&r, &ended);
    assert!(!apply_for(&r, SAM, &invite).await, "an ended contact");
    // The way it should go: the right account, the contact live in the start the invite was made in.
    let live = state(&r, &phone, true, 1, &[]);
    put_contacts(&r, &live);
    assert!(apply_for(&r, SAM, &invite).await);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn proving_a_bound_invite_checks_account_start_and_contact_inside_the_seat() {
    let (r, phone) = with_sam().await;
    let (person, invite) = sam_is_in(&r).await;
    let key = "sam-new-phone";
    r.unproven_device(key, Some(&person));
    r.hub.store.set_device_account(key, Some(SAM)).unwrap();
    // A stale start: the seat itself refuses, whatever checked before it.
    let moved = state(&r, &phone, true, 4, &[]);
    put_contacts(&r, &moved);
    assert!(!r.hub.store.seat_device(key, &person, &invite, SAM).unwrap(), "a stale start");
    put_contacts(&r, &state(&r, &phone, false, 1, &[]));
    assert!(!r.hub.store.seat_device(key, &person, &invite, SAM).unwrap(), "an ended contact");
    // A membership of Sam's under an invite that is bound to another account: the seat refuses it.
    put_contacts(&r, &state(&r, &phone, true, 1, &[]));
    r.hub.store.exec_for_test(&format!("UPDATE invites SET for_user = 'user_eve' WHERE invite_id = '{invite}'"));
    assert!(!r.hub.store.seat_device(key, &person, &invite, SAM).unwrap(), "another account's bound invite");
    r.hub.store.exec_for_test(&format!("UPDATE invites SET for_user = '{SAM}' WHERE invite_id = '{invite}'"));
    assert!(r.hub.store.seat_device(key, &person, &invite, SAM).unwrap(), "the account, the start, a live contact");
}

fn put_contacts(r: &Rig, s: &Value) {
    r.hub
        .store
        .put_contacts(&serde_json::from_value::<Vec<kith_wire::cloud::HostContact>>(s["contacts"].clone()).unwrap())
        .unwrap();
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_fresh_start_forgets_the_old_lend_before_anyone_is_unrevoked() {
    let (r, phone) = with_sam().await;
    let (person, _) = sam_is_in(&r).await;
    assert!(r.allowed(&person, "house"));
    // The owner pauses Sam: the cloud lists the row, the Mac sets them aside.
    r.set_cloud_state(state(&r, &phone, true, 1, &[SAM]));
    pull(&r).await;
    assert!(r.hub.store.is_suspended(&person));
    // Then a fresh start: the cloud drops the row and the base moves. Un-revoking first would give every old lend back.
    r.set_cloud_state(state(&r, &phone, true, 4, &[]));
    pull(&r).await;
    assert!(members::auth_person(&r.bin, &person).await.unwrap().is_none(), "the person is gone from kith-auth");
    assert!(!r.allowed(&person, "house"), "no lend came back");
    assert!(r.hub.store.person(&person).is_none() && r.hub.store.memberships().unwrap().is_empty());
    assert!(!r.hub.store.is_suspended(&person) && r.hub.store.invites().unwrap().is_empty());
    // A share after it is a new person, never the retired id.
    r.fake.answers.lock().unwrap().insert(MESSAGES.into(), json!({"status": "ok"}));
    let again = share(&r, "req-2", house_ask()).await;
    assert_ne!(again["personId"], person.as_str());
    assert_eq!(r.hub.store.person_binding(again["personId"].as_str().unwrap()), (Some(SAM.to_owned()), Some(4)));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn undo_restores_exactly_what_a_revoke_set_aside_bound_invite_and_token_too() {
    let (r, phone) = with_sam().await;
    let out = share(&r, "req-1", house_ask()).await;
    let person = out["personId"].as_str().unwrap().to_owned();
    let invite = system_of(&r, 0).await["inviteId"].as_str().unwrap().to_owned();
    // kith-auth knows Sam's account (the cloud's revoke list names accounts), as it does once they are bound.
    r.auth(&["handle", &person, "kith", SAM]);
    let before = (r.hub.store.invite_bound(&invite), r.hub.store.invite(&invite).unwrap());
    // Revoked by the cloud's list: the open bound invite is kept aside, not in `invites`.
    r.set_cloud_state(state(&r, &phone, true, 1, &[SAM]));
    pull(&r).await;
    assert!(r.hub.store.is_suspended(&person) && r.hub.store.invite(&invite).is_none());
    // Undone in the same start: it comes back exactly, token and binding included.
    r.set_cloud_state(state(&r, &phone, true, 1, &[]));
    pull(&r).await;
    assert!(!r.hub.store.is_suspended(&person));
    assert_eq!((r.hub.store.invite_bound(&invite), r.hub.store.invite(&invite).unwrap()), before);
    assert!(r.allowed(&person, "house"));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_owners_own_row_refuses_a_share_until_they_lift_it_and_the_others_undo_never_lifts_it() {
    let (r, phone) = with_sam().await;
    let out = share(&r, "req-1", house_ask()).await;
    let person = out["personId"].as_str().unwrap().to_owned();
    r.auth(&["handle", &person, "kith", SAM]);
    // The owner removed Sam, Sam ended it too, then Sam re-added fresh: the row stays and the contact is live again.
    r.set_cloud_state(state(&r, &phone, true, 1, &[SAM]));
    pull(&r).await;
    let e = call(&r, "shareAgent", share_args("req-2", house_ask())).await.unwrap_err();
    assert!(format!("{e:#}").contains("You removed"), "{e:#}");
    assert!(format!("{e:#}").contains("Undo to share again"), "{e:#}");
    // The contact moving on with the row still listed does not un-revoke anyone here.
    let mut moved = state(&r, &phone, true, 1, &[SAM]);
    moved["contacts"][0]["epoch"] = json!(3);
    r.set_cloud_state(moved);
    pull(&r).await;
    assert!(members::auth_person(&r.bin, &person).await.unwrap().unwrap().revoked_at.is_some());
    // Lifting is its own act: by account, with the cloud answering.
    r.fake.answers.lock().unwrap().insert("/v1/host/people/unrevoke".into(), json!({"ok": true}));
    r.set_cloud_state(state(&r, &phone, true, 1, &[]));
    call(&r, "unrevokePerson", json!({"userId": SAM})).await.unwrap();
    let (_, posted) = r.posts().into_iter().find(|(p, _)| p == "/v1/host/people/unrevoke").unwrap();
    assert_eq!(posted["userId"], SAM);
    assert_eq!(posted["mode"], "pause");
    let again = share(&r, "req-3", house_ask()).await;
    assert_eq!(again["personId"], person.as_str(), "the same pending person, once the row is gone");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn forgetting_a_person_whole_is_idempotent_and_removes_every_row_of_theirs() {
    let (r, _phone) = with_sam().await;
    let (person, _) = sam_is_in(&r).await;
    // A set-aside person (paused) is forgotten too.
    r.hub.store.suspend_person(&person).unwrap();
    let w = crate::api::people::AUTH_WRITES.lock().await;
    forget::forget_whole(&r.hub, &r.bin, &person).await.unwrap();
    // A second run, and a rerun after the core's removal, finish without error.
    forget::forget_whole(&r.hub, &r.bin, &person).await.unwrap();
    drop(w);
    assert!(members::auth_person(&r.bin, &person).await.unwrap().is_none());
    assert!(r.hub.store.person(&person).is_none());
    assert!(!r.hub.store.is_suspended(&person) && r.hub.store.held_people().unwrap().is_empty());
    assert!(r.hub.store.invites().unwrap().is_empty() && r.hub.store.memberships().unwrap().is_empty());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_co_remove_stays_revoked_when_the_other_side_undoes_and_a_fresh_re_add_forgets_the_old_start() {
    let (r, phone) = with_sam().await;
    let (person, _) = sam_is_in(&r).await;
    // The person ended, the owner removed too (the row), the person undid: the contact is live again, the row stays.
    r.set_cloud_state(state(&r, &phone, true, 1, &[SAM]));
    pull(&r).await;
    let mut undone = state(&r, &phone, true, 1, &[SAM]);
    undone["contacts"][0]["epoch"] = json!(4);
    r.set_cloud_state(undone);
    pull(&r).await;
    assert!(
        members::auth_person(&r.bin, &person).await.unwrap().unwrap().revoked_at.is_some(),
        "only the owner's lift clears it"
    );
    assert!(!r.allowed(&person, "house"));
    // The person re-adds fresh instead: the base moves, the row stays. The old start is forgotten and a share is refused.
    r.set_cloud_state(state(&r, &phone, true, 6, &[SAM]));
    pull(&r).await;
    assert!(members::auth_person(&r.bin, &person).await.unwrap().is_none(), "the old start's person is gone");
    let e = call(&r, "shareAgent", share_args("req-7", house_ask())).await.unwrap_err();
    assert!(format!("{e:#}").contains("Undo to share again"), "{e:#}");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_core_removal_that_fails_is_retried_by_the_next_pull_until_the_person_is_gone() {
    let (r, phone) = with_sam().await;
    let (person, _) = sam_is_in(&r).await;
    // kith-auth refuses the first `--rm`, after the host's rows are already gone.
    let failed = r.dir.join("rm-failed");
    let once = r.dir.join("kith-auth-once");
    std::fs::write(
        &once,
        format!(
            "#!/bin/sh\ncase \" $* \" in *' --rm '*) [ -e '{f}' ] || {{ : > '{f}'; exit 1; }};; esac\nexec '{b}' \"$@\"\n",
            f = failed.display(),
            b = r.bin.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&once, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let real = crate::remote::account::TEST_BIN.lock().unwrap().replace(once);
    r.set_cloud_state(state(&r, &phone, true, 6, &[]));
    assert!(cloud::pull(&r.hub, &cloud::url(&r.hub.store).unwrap()).await.is_err(), "the failed forget fails the pull");
    assert!(failed.exists() && r.hub.store.person(&person).is_none(), "the host's rows went first");
    assert!(members::auth_person(&r.bin, &person).await.unwrap().is_some(), "the core still names them");
    // Nothing of theirs is left below the base for the pull to see, but the next pull still finishes the forget.
    pull(&r).await;
    *crate::remote::account::TEST_BIN.lock().unwrap() = real;
    assert!(members::auth_person(&r.bin, &person).await.unwrap().is_none(), "the core's removal was retried");
    assert!(!r.allowed(&person, "house"));
    assert!(r.hub.store.people_to_forget().unwrap().is_empty(), "the mark is cleared once the core removed them");
}

/// A contact as the cloud really lists an end: `ended_by` and `ender` are different things (a Mac's Remove is
/// `computer:<id>` by the owner; either side's app Remove is `owner:<uid>`, and `ender` says whose it was).
fn ended(r: &Rig, phone: &Phone, ended_by: &str, ender: &str, mine: bool) {
    let mut s = state(r, phone, false, 1, &[]);
    s["contacts"][0]["endedBy"] = json!(ended_by);
    s["contacts"][0]["ender"] = json!(ender);
    s["contacts"][0]["mine"] = json!(mine);
    put_contacts(r, &s);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_undo_names_the_ended_epoch_only_for_what_the_owner_ended() {
    use kith_wire::cloud::PersonRevokeMode;
    let (r, phone) = with_sam().await;
    // A Mac's Remove: endedBy is computer:<id>, the ender is the owner. The owner's undo names the epoch.
    ended(&r, &phone, "computer:cmp_x", "owner", true);
    let req = super::people::contact_request(&r.hub, SAM, false, PersonRevokeMode::Pause);
    assert_eq!((req.mode, req.epoch), (Some(PersonRevokeMode::Remove), Some(1)));
    // The other side's app Remove reads owner:<uid> too, but the ender is the other: a plain request.
    ended(&r, &phone, "owner:user_sam", "other", false);
    let req = super::people::contact_request(&r.hub, SAM, false, PersonRevokeMode::Pause);
    assert_eq!((req.mode, req.epoch), (None, None));
    // The owner can still remove a contact the other side ended (either side ends it).
    let req = super::people::contact_request(&r.hub, SAM, true, PersonRevokeMode::Remove);
    assert_eq!((req.mode, req.epoch), (Some(PersonRevokeMode::Remove), Some(1)));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_share_forgets_the_earlier_start_under_its_own_lock_before_it_picks_a_person() {
    let (r, phone) = with_sam().await;
    let old = share(&r, "req-1", house_ask()).await["personId"].as_str().unwrap().to_owned();
    // The base moved after the pull wrote the contacts and before the share took the lock: nothing forgot the person yet.
    put_contacts(&r, &state(&r, &phone, true, 2, &[]));
    assert_eq!(r.hub.store.people_to_forget().unwrap(), std::slice::from_ref(&old));
    {
        let _w = crate::api::people::AUTH_WRITES.lock().await;
        forget::forget_stale_held(&r.hub, &r.bin).await.unwrap();
    }
    assert!(r.hub.store.person(&old).is_none() && members::auth_person(&r.bin, &old).await.unwrap().is_none());
    // And a share after it is a new person of the new start.
    let again = share(&r, "req-2", house_ask()).await;
    assert_ne!(again["personId"], old.as_str());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_base_that_moves_after_the_forget_refuses_the_share_instead_of_losing_it() {
    let (r, phone) = with_sam().await;
    let moved = state(&r, &phone, true, 2, &[]);
    *super::share::AFTER_FORGET.lock().unwrap() = Some(Box::new(move |hub| {
        hub.store
            .put_contacts(
                &serde_json::from_value::<Vec<kith_wire::cloud::HostContact>>(moved["contacts"].clone()).unwrap(),
            )
            .unwrap();
    }));
    let e = call(&r, "shareAgent", share_args("req-1", house_ask())).await.unwrap_err();
    *super::share::AFTER_FORGET.lock().unwrap() = None;
    assert!(format!("{e:#}").contains("Try again in a moment"), "{e:#}");
    assert!(r.hub.store.people().unwrap().is_empty() && sends(&r) == 0, "nothing was granted or sent");
}

/// Starts `shareAgent` with the cloud's invite post held; returns the task, once the post has arrived, and the release.
async fn share_held(
    r: &Rig,
    request: &str,
) -> (tokio::task::JoinHandle<anyhow::Result<Value>>, std::sync::Arc<tokio::sync::Notify>) {
    let (arrived, release) =
        (std::sync::Arc::new(tokio::sync::Notify::new()), std::sync::Arc::new(tokio::sync::Notify::new()));
    *r.fake.stall_invites.lock().unwrap() = Some((arrived.clone(), release.clone()));
    let (hub, args) = (r.hub.clone(), share_args(request, house_ask()));
    let task = tokio::spawn(async move { dispatch(&hub, &Caller::Local, "shareAgent", args).await });
    tokio::time::timeout(std::time::Duration::from_secs(20), arrived.notified()).await.expect("the post arrived");
    (task, release)
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_auth_write_completes_while_a_shares_cloud_post_is_held() {
    let (r, _phone) = with_sam().await;
    let (task, release) = share_held(&r, "req-1").await;
    // The share has granted and is waiting on the cloud: other auth writes are not stalled behind it.
    let person = r.hub.store.people().unwrap().remove(0).person_id;
    let other = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        call(&r, "setPersonAccess", json!({"personId": person, "agents": {"house": "member"}})),
    )
    .await
    .expect("not stalled behind the share's cloud post");
    other.unwrap();
    release.notify_one();
    let out = task.await.unwrap().unwrap();
    *r.fake.stall_invites.lock().unwrap() = None;
    assert_eq!(out["sent"], true);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_revoke_between_the_grant_and_the_card_means_no_card_goes_out() {
    let (r, _phone) = with_sam().await;
    let (task, release) = share_held(&r, "req-1").await;
    let person = r.hub.store.people().unwrap().remove(0).person_id;
    call(&r, "revokePerson", json!({"personId": person})).await.unwrap();
    release.notify_one();
    let e = task.await.unwrap().unwrap_err();
    *r.fake.stall_invites.lock().unwrap() = None;
    assert!(format!("{e:#}").contains("Try again in a moment"), "{e:#}");
    assert_eq!(sends(&r), 0, "no card went out");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_retry_after_a_failed_invite_post_completes_the_share_once() {
    let (r, _phone) = with_sam().await;
    r.fake.refuse_invites.store(true, std::sync::atomic::Ordering::Relaxed);
    let e = call(&r, "shareAgent", share_args("req-1", house_ask())).await.unwrap_err();
    assert!(format!("{e:#}").contains("didn't take the invite"), "{e:#}");
    assert!(r.hub.store.invites().unwrap().is_empty() && sends(&r) == 0, "no half-made invite, no card");
    r.fake.refuse_invites.store(false, std::sync::atomic::Ordering::Relaxed);
    let out = share(&r, "req-1", house_ask()).await;
    assert_eq!(out["sent"], true);
    let again = share(&r, "req-1", house_ask()).await;
    assert_eq!(again["card"], out["card"]);
    assert_eq!(sends(&r), 1);
    assert_eq!(r.hub.store.invites().unwrap().len(), 1, "one invite");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_invite_reserved_but_never_posted_is_not_reused_for_a_card() {
    let (r, _phone) = with_sam().await;
    // The share dies between reserving the invite and the cloud taking it (a restart looks the same).
    let (task, _release) = share_held(&r, "req-1").await;
    task.abort();
    let _ = task.await;
    *r.fake.stall_invites.lock().unwrap() = None;
    let stale = r.hub.store.invites().unwrap().remove(0).invite_id;
    assert!(r.hub.store.invite_bound(&stale).token.is_none(), "no token before the cloud has it");
    share(&r, "req-2", house_ask()).await;
    let system = system_of(&r, 0).await;
    assert_ne!(system["inviteId"].as_str().unwrap(), stale, "the card carries a fresh invite");
    assert!(r.hub.store.invite_bound(system["inviteId"].as_str().unwrap()).token.is_some());
}
