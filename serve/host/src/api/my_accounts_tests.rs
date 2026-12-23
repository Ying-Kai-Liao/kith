//! A guest's own accounts through the router (`api/my_accounts.rs`): who may call, what each refuses, what the owner never
//! sees, and what a guest's host-made calls reach. The tables are an auth.json written by hand, as in
//! `connector_access_tests`; the core's own rules are the core's tests (`authority/tests/own_accounts.rs`) and the order of
//! the steps is `market/composio/guest_tests.rs`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::authority::{TEST_AUTH_FILE, TEST_VIEW};
use super::devices::{Caller, NotAllowed};
use super::dispatch;
use super::rig::Rig;
use super::roles;
use serde_json::{Value, json};

const CONNECTOR: &str = "composio-googledrive";
const PROFILE: &str = "composio-googledrive/g-1";

/// `members` and `grants` as given; kai the owner, sam a guest (who, after a rename, `ben-now` answers to `sam`).
fn tables(members: &Value, grants: &Value, renamed: bool) -> Value {
    let sam = if renamed { json!({"was": ["sam"]}) } else { json!({}) };
    let who = if renamed { "ben-now" } else { "sam" };
    json!({
        "people": {"kai": {"owner": true}, who: sam, "bot": {"bot_of": who}},
        "members": members, "grants": grants, "presets": {}, "env": {},
        "profiles": {PROFILE: {"person": who, "by_person": true}},
        "profile_incs": {PROFILE: "0123456789abcdef"},
    })
}

/// The same with no account of theirs made yet.
fn bare(mut auth: Value) -> Value {
    auth["profiles"] = json!({});
    auth["profile_incs"] = json!({});
    auth
}

struct Pinned(Rig);

impl Pinned {
    async fn new(auth: &Value) -> Self {
        let r = Rig::new().await;
        let file = r.dir.join("auth.json");
        std::fs::write(&file, auth.to_string()).unwrap();
        *TEST_AUTH_FILE.lock().unwrap() = Some(file);
        Self(r)
    }

    async fn as_owner(&self, method: &str, b: Value) -> anyhow::Result<Value> {
        dispatch(&self.0.hub, &Caller::Local, method, b).await
    }

    async fn as_sam(&self, method: &str, b: Value) -> anyhow::Result<Value> {
        let phone = self.0.device("sam-phone", Some("sam"));
        dispatch(&self.0.hub, &phone, method, b).await
    }
}

impl Drop for Pinned {
    fn drop(&mut self) {
        *TEST_AUTH_FILE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        *TEST_VIEW.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
}

fn shared(on: bool) -> Value {
    json!({"designer": {"sam": if on { json!({"own_accounts": true}) } else { json!({}) }}})
}

#[tokio::test]
async fn only_a_person_calls_the_member_methods_and_only_the_owner_the_owner_ones() {
    let p = Pinned::new(&tables(&shared(true), &json!({}), false)).await;
    for (m, b) in [
        ("myAccounts", json!({})),
        ("myAccountConnect", json!({"connector": CONNECTOR})),
        ("myAccountUse", json!({"agent": "designer", "connector": CONNECTOR, "on": true})),
        ("myAccountDisconnect", json!({"connector": CONNECTOR})),
    ] {
        assert!(roles::member_may(m), "{m}");
        assert!(!roles::bot_may(m), "{m}: a bot never uses a guest's accounts");
        let e = p.as_owner(m, b).await.unwrap_err();
        assert!(e.is::<NotAllowed>(), "{m}: the owner's own accounts are not this method: {e:#}");
    }
    for m in ["guestAccounts", "setGuestAccounts"] {
        assert!(!roles::member_may(m) && !roles::bot_may(m), "{m} is the owner's");
        let e = p.as_sam(m, json!({"agent": "designer", "person": "sam", "on": true})).await.unwrap_err();
        assert!(e.is::<NotAllowed>(), "{m}: {e:#}");
    }
}

#[tokio::test]
async fn own_accounts_stay_hidden_until_the_owner_allows_them_and_show_turned_off_after() {
    let off = Pinned::new(&bare(tables(&shared(false), &json!({}), false))).await;
    let seen = off.as_sam("myAccounts", json!({})).await.unwrap();
    assert_eq!(seen, json!({"accounts": [], "agents": []}), "nothing to show before Kai allows it");
    drop(off);
    let on = Pinned::new(&bare(tables(&shared(true), &json!({}), false))).await;
    let seen = on.as_sam("myAccounts", json!({})).await.unwrap();
    assert_eq!(seen["agents"], json!([{"agent": "designer", "allowed": true}]));
    drop(on);
    // an account they already hold keeps the agent listed, with the switch as it is
    let held = Pinned::new(&tables(&shared(false), &json!({}), false)).await;
    let seen = held.as_sam("myAccounts", json!({})).await.unwrap();
    assert_eq!(seen["agents"], json!([{"agent": "designer", "allowed": false}]));
    assert_eq!(seen["accounts"][0]["connector"], CONNECTOR);
    assert!(seen["accounts"][0].get("email").is_none(), "no email unless Composio told it to their own reply");
}

#[tokio::test]
async fn connecting_is_refused_without_the_switch_and_for_an_app_with_no_read_only_scope() {
    let p = Pinned::new(&tables(&shared(false), &json!({}), false)).await;
    let e = p.as_sam("myAccountConnect", json!({"connector": CONNECTOR})).await.unwrap_err().to_string();
    assert!(e.contains("hasn't allowed"), "{e}");
    let e = p.as_sam("myAccountConnect", json!({"connector": "composio-gmail"})).await.unwrap_err().to_string();
    assert!(e.contains("read only"), "{e}");
    let e = p.as_sam("myAccountConnect", json!({"connector": "linear"})).await.unwrap_err().to_string();
    assert!(e.contains("isn't an app a guest can connect"), "{e}");
    drop(p);
    // allowed on one share, but Composio isn't set up here: said plainly, nothing started
    let on = Pinned::new(&tables(&shared(true), &json!({}), false)).await;
    let e = on.as_sam("myAccountConnect", json!({"connector": CONNECTOR})).await.unwrap_err().to_string();
    assert_eq!(e, "The owner needs to set this up first.");
}

#[tokio::test]
async fn use_and_disconnect_take_no_person_and_refuse_what_is_not_theirs() {
    let p = Pinned::new(&tables(&json!({"designer": {"pat": {"own_accounts": true}}}), &json!({}), false)).await;
    // an agent name that is not a word, and an account of theirs they never made
    for agent in ["a@b", "", "x y"] {
        assert!(p.as_sam("myAccountUse", json!({"agent": agent, "connector": CONNECTOR, "on": true})).await.is_err());
    }
    // the profile is theirs by the tables, not by anything they name: this view has it under `sam`, so a use finds it, but
    // the core (not switched here) is the one that writes, and it is never reached for a person the share doesn't name
    assert!(
        p.as_sam("myAccountUse", json!({"agent": "designer", "connector": "composio-notion", "on": true}))
            .await
            .is_err()
    );
    // disconnect of an app they never connected is done, and names nothing of anyone else's
    let said = p.as_sam("myAccountDisconnect", json!({"connector": "composio-notion"})).await;
    assert!(said.is_err() || said.unwrap() == json!({"ok": true}));
}

#[tokio::test]
async fn a_guests_host_made_calls_never_reach_the_owners_environment_or_account() {
    for renamed in [false, true] {
        // a rename moves the row key with the person (core person_rename)
        let key = if renamed { "designer@ben-now" } else { "designer@sam" };
        let grants = json!({key: {CONNECTOR: PROFILE}});
        let p = Pinned::new(&tables(&shared(true), &grants, renamed)).await;
        let who = json!({"id": CONNECTOR, "agent": "designer", "person": "sam"});
        let e = p.as_owner("connectorRuntime", who).await.unwrap_err().to_string();
        assert!(e.contains("guest's own account"), "renamed {renamed}: {e}");
        // no sign-in beside the profile on this computer: refused, not run as the computer's account
        let call =
            json!({"connector": CONNECTOR, "name": "execute", "agent": "designer", "person": "sam", "arguments": {}});
        let e = p.as_owner("composioCall", call).await.unwrap_err().to_string();
        assert!(e.contains("no sign-in on this computer"), "renamed {renamed}: {e}");
        // the owner's run of the same agent holds nothing of the guest's
        let own = json!({"connector": CONNECTOR, "name": "execute", "agent": "designer", "arguments": {}});
        let e = p.as_owner("composioCall", own).await.unwrap_err().to_string();
        assert!(e.contains("no longer has"), "{e}");
    }
}

#[test]
fn the_owner_sees_the_switch_and_the_services_and_never_an_email() {
    let mut auth = tables(
        &json!({"designer": {"sam": {"own_accounts": true}, "kai": {}, "bot": {}}, "coder": {"sam": {}}}),
        &json!({"designer@sam": {CONNECTOR: PROFILE, "linear": "linear/host"}}),
        false,
    );
    auth["profiles"][PROFILE]["email"] = json!("leak@example.test");
    let all = super::my_accounts::guest_accounts(&auth, None, None);
    let shares = all["shares"].as_array().unwrap();
    assert_eq!(shares.len(), 2, "the owner and a bot are not shares of a guest");
    let designer = shares.iter().find(|s| s["agent"] == "designer").unwrap();
    assert_eq!(designer, &json!({"agent": "designer", "person": "sam", "ownAccounts": true, "services": [CONNECTOR]}));
    assert!(!all.to_string().contains("example.test"));
    let coder = shares.iter().find(|s| s["agent"] == "coder").unwrap();
    assert_eq!((coder["ownAccounts"].as_bool(), coder["services"].as_array().unwrap().len()), (Some(false), 0));
    assert_eq!(super::my_accounts::guest_accounts(&auth, Some("coder"), None)["shares"].as_array().unwrap().len(), 1);
    assert_eq!(super::my_accounts::guest_accounts(&auth, None, Some("nobody"))["shares"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn a_disconnect_drops_an_unfinished_sign_in_and_owes_its_account_a_delete() {
    use crate::market::composio::guest::{self, Pending};
    let p = Pinned::new(&bare(tables(&shared(true), &json!({}), false))).await;
    let open = Pending {
        first: "sam".into(),
        connector: CONNECTOR.into(),
        profile: PROFILE.into(),
        inc: "0123456789abcdef".into(),
        user_id: "kith-guest-sam".into(),
        account_id: "ca_sam".into(),
        started_at: crate::store::now_ms(),
        key_fp: String::new(),
    };
    p.0.hub.store.kv_set(&guest::pending_key("sam", CONNECTOR), &serde_json::to_string(&open).unwrap()).unwrap();
    let said = p.as_sam("myAccountDisconnect", json!({"connector": CONNECTOR})).await.unwrap();
    assert_eq!(said, json!({"ok": true}));
    assert_eq!(guest::pendings_of(&p.0.hub.store, "sam"), Vec::<Pending>::new());
    // Composio isn't set up in this rig, so the delete could not be made: it is owed, not forgotten
    assert_eq!(guest::owed(&p.0.hub.store), ["ca_sam"]);
}

/// A sign-in for sam that is past waiting for: Composio still says it is open, or (with no key here) can't be asked.
fn open_sign_in(store: &crate::store::Store) {
    use crate::market::composio::guest::{self, Pending};
    let open = Pending {
        first: "sam".into(),
        connector: CONNECTOR.into(),
        profile: PROFILE.into(),
        inc: "0123456789abcdef".into(),
        user_id: "kith-guest-sam".into(),
        account_id: "ca_sam".into(),
        started_at: crate::store::now_ms(),
        key_fp: String::new(),
    };
    store.kv_set(&guest::pending_key("sam", CONNECTOR), &serde_json::to_string(&open).unwrap()).unwrap();
}

#[tokio::test]
async fn a_sign_in_that_ended_without_an_account_reads_failed_until_something_newer() {
    use crate::market::composio::guest;
    let p = Pinned::new(&bare(tables(&shared(true), &json!({}), false))).await;
    let store = &p.0.hub.store;
    guest::mark_failed(store, "sam", CONNECTOR).unwrap();
    let failed = json!([{"connector": CONNECTOR, "name": "Googledrive", "state": "failed", "usedBy": []}]);
    // every poll, from any device of theirs, says the same
    for _ in 0..2 {
        assert_eq!(p.as_sam("myAccounts", json!({})).await.unwrap()["accounts"], failed);
    }
    // a sign-in that is really open wins over an old failure
    open_sign_in(store);
    assert_eq!(p.as_sam("myAccounts", json!({})).await.unwrap()["accounts"][0]["state"], "connecting");
    // disconnecting forgets it
    p.as_sam("myAccountDisconnect", json!({"connector": CONNECTOR})).await.unwrap();
    assert_eq!(p.as_sam("myAccounts", json!({})).await.unwrap()["accounts"], json!([]));
}

#[tokio::test]
async fn a_person_who_is_removed_leaves_no_failed_sign_in_behind() {
    use crate::market::composio::guest;
    let p = Pinned::new(&bare(tables(&shared(true), &json!({}), false))).await;
    let store = &p.0.hub.store;
    guest::mark_failed(store, "sam", CONNECTOR).unwrap();
    guest::mark_failed(store, "samuel", CONNECTOR).unwrap();
    store.forget_person_rows("sam").unwrap();
    assert_eq!(guest::failed_of(store, "sam"), Vec::<String>::new());
    assert_eq!(guest::failed_of(store, "samuel"), [CONNECTOR], "another id that starts the same keeps its own");
}

#[tokio::test]
async fn what_a_guest_reads_of_a_failed_connect_or_disconnect_is_plain() {
    let p = Pinned::new(&tables(&shared(true), &json!({}), false)).await;
    // a core that can't be asked: its words are for the log, not the guest
    *TEST_VIEW.lock().unwrap() = Some(Err("Composio request failed (500): Reconnect in Extensions".to_owned()));
    for method in ["myAccountConnect", "myAccountDisconnect"] {
        let e = p.as_sam(method, json!({"connector": CONNECTOR})).await.unwrap_err().to_string();
        for leak in ["request failed", "Extensions", "500"] {
            assert!(!e.contains(leak), "{method}: {e}");
        }
    }
}

#[test]
fn what_the_core_refuses_is_said_without_the_persons_id() {
    use super::authority::CoreRefused;
    use super::my_accounts::use_said;
    for (core, said) in [
        (
            "the owner has not allowed p-7f3a to use their own accounts on designer",
            "The owner has turned off using your own accounts on designer.",
        ),
        (
            "p-7f3a is revoked or suspended: nothing is granted to designer@p-7f3a",
            "That couldn't be changed just now. Try again in a moment.",
        ),
        ("designer is not shared with p-7f3a", "That couldn't be changed just now. Try again in a moment."),
    ] {
        let e = use_said(anyhow::Error::new(CoreRefused(core.to_owned())), "designer");
        assert_eq!(format!("{e:#}"), said);
        assert!(!format!("{e:#}").contains("p-7f3a"));
    }
    // what isn't the core's refusal is left as it was
    let ours = "connect your account first, then turn it on for designer";
    assert_eq!(use_said(anyhow::anyhow!(ours), "designer").to_string(), ours);
}

#[test]
fn a_sign_in_that_just_landed_never_reads_failed_when_composio_cannot_be_asked() {
    use super::my_accounts::row_state;
    use crate::market::composio::guest::Seen;
    let unasked = || Err(anyhow::anyhow!("Composio request failed"));
    assert_eq!(row_state(&unasked(), true), "connected");
    assert_eq!(row_state(&unasked(), false), "failed");
    let expired = Seen { status: "expired".into(), email: None, read_only: true };
    assert_eq!(row_state(&Ok(Some(expired)), true), "signedOut", "what Composio says still counts");
    assert_eq!(row_state(&Ok(None), true), "failed");
}
