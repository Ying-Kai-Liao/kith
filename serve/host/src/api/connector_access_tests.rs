//! Every host-made connector call checks the grant and the person (O4, plan section 7.3, invariant I8; model
//! `AccountGrants.tla` rules checkedOld and incRefs), through the router as the proxies call it. The tables are an
//! auth.json written by hand; the person and the agent are the ones the proxy says it runs for.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::authority::{TEST_AUTH_FILE, TEST_VIEW};
use super::devices::Caller;
use super::dispatch;
use super::rig::Rig;
use serde_json::{Value, json};

fn tables(grants: &Value, people: &Value) -> Value {
    json!({"people": people, "grants": grants, "members": {}, "presets": {}, "profiles": {}, "env": {}})
}

/// A rig whose host reads `auth` as auth.json; the pins are let go when the rig is.
struct Pinned(Rig);

impl Pinned {
    async fn new(auth: &Value) -> Self {
        let r = Rig::new().await;
        let file = r.dir.join("auth.json");
        std::fs::write(&file, auth.to_string()).unwrap();
        *TEST_AUTH_FILE.lock().unwrap() = Some(file);
        Self(r)
    }

    fn set(&self, auth: &Value) {
        std::fs::write(self.0.dir.join("auth.json"), auth.to_string()).unwrap();
    }

    async fn call(&self, method: &str, b: Value) -> anyhow::Result<Value> {
        dispatch(&self.0.hub, &Caller::Local, method, b).await
    }

    async fn refused(&self, method: &str, b: Value) -> String {
        self.call(method, b).await.expect_err("the call must be refused").to_string()
    }
}

impl Drop for Pinned {
    fn drop(&mut self) {
        *TEST_AUTH_FILE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        *TEST_VIEW.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
}

fn people() -> Value {
    json!({"kai": {"owner": true}, "sam": {}, "gone": {"revoked": true}})
}

#[tokio::test]
async fn a_disconnected_agents_next_target_and_composio_call_are_refused() {
    // `scout` held both; the owner disconnected it, so its row is gone.
    let p = Pinned::new(&tables(&json!({"other": {"linear": "linear/host"}}), &people())).await;
    let said = p.refused("connectorTarget", json!({"id": "linear", "agent": "scout"})).await;
    assert!(said.contains("no longer has linear"), "{said}");
    let said = p.refused("composioCall", json!({"connector": "composio-gmail", "name": "x", "agent": "scout"})).await;
    assert!(said.contains("no longer has composio-gmail"), "{said}");
    let said = p.refused("connectorRuntime", json!({"id": "linear", "agent": "scout"})).await;
    assert!(said.contains("no longer has linear"), "{said}");
}

#[tokio::test]
async fn a_held_connector_passes_the_check_and_goes_on_to_its_own_work() {
    let p = Pinned::new(&tables(&json!({"scout": {"linear": "linear/host"}}), &people())).await;
    // Not installed here: the answer is the connector's own, so the grant check let the call through.
    let said = p.refused("connectorTarget", json!({"id": "linear", "agent": "scout"})).await;
    assert_eq!(said, "unknown connector");
    // The owner's own terminal sends nothing and holds no grant to read.
    let said = p.refused("connectorTarget", json!({"id": "linear"})).await;
    assert_eq!(said, "unknown connector");
}

#[tokio::test]
async fn a_revoked_persons_agent_call_is_refused_even_with_the_row() {
    let grants = json!({"scout": {"linear": "linear/host"}, "scout@gone": {"linear": "linear/host"}});
    let p = Pinned::new(&tables(&grants, &people())).await;
    let said = p.refused("connectorTarget", json!({"id": "linear", "agent": "scout", "person": "gone"})).await;
    assert!(said.contains("access was removed"), "{said}");
    let said = p.refused("connectorRuntime", json!({"id": "linear", "agent": "scout", "person": "gone"})).await;
    assert!(said.contains("access was removed"), "{said}");
}

#[tokio::test]
async fn a_person_revoked_in_the_core_and_a_bot_of_theirs_under_an_old_id_are_refused() {
    // A switched Mac asks the core (`people.secretsView`), which writes a revoke or a suspend as `{"at": <when>}`.
    let grants = json!({"scout@sam": {"linear": "linear/sam"}, "scout@sambot": {"linear": "linear/sambot"}});
    let mut view = tables(
        &grants,
        &json!({"kai": {"owner": true}, "sam": {"was": ["s1"], "revoked": {"at": 1_765_000_000}}, "sambot": {"bot_of": "s1"}}),
    );
    view["profiles"] = json!({"linear/sam": {"person": "sam"}, "linear/sambot": {"person": "sambot"}});
    let p = Pinned::new(&tables(&json!({}), &people())).await;
    *TEST_VIEW.lock().unwrap() = Some(Ok(view));
    for person in ["sam", "s1", "sambot"] {
        let said = p.refused("connectorTarget", json!({"id": "linear", "agent": "scout", "person": person})).await;
        assert!(said.contains("access was removed"), "{person}: {said}");
        let said = p.refused("connectorRuntime", json!({"id": "linear", "agent": "scout", "person": person})).await;
        assert!(said.contains("access was removed"), "{person}: {said}");
    }
}

#[tokio::test]
async fn a_guest_run_without_an_owner_made_row_is_refused_though_the_agent_holds_it() {
    let p = Pinned::new(&tables(&json!({"scout": {"linear": "linear/host"}}), &people())).await;
    let said = p.refused("connectorTarget", json!({"id": "linear", "agent": "scout", "person": "sam"})).await;
    assert!(said.contains("scout for sam no longer has linear"), "{said}");
    let said = p
        .refused("composioCall", json!({"connector": "composio-gmail", "name": "x", "agent": "scout", "person": "sam"}))
        .await;
    assert!(said.contains("no longer has composio-gmail"), "{said}");
    // With the owner's row for them it goes on.
    let grants = json!({"scout": {"linear": "linear/host"}, "scout@sam": {"linear": "linear/sam"}});
    // The same rig: the tables are read afresh on every call.
    let mut t = tables(&grants, &people());
    // The row's account is the guest's own (guest-own-connectors G1): a profile that is not theirs is refused.
    p.set(&t);
    let said = p.refused("connectorTarget", json!({"id": "linear", "agent": "scout", "person": "sam"})).await;
    assert!(said.contains("not sam's own"), "{said}");
    t["profiles"] = json!({"linear/sam": {"person": "sam"}, "linear/host": {"person": "sam"}});
    p.set(&t);
    let said = p.refused("connectorTarget", json!({"id": "linear", "agent": "scout", "person": "sam"})).await;
    assert_eq!(said, "unknown connector");
    // And the owner's run never takes a profile that is a guest's.
    let said = p.refused("connectorTarget", json!({"id": "linear", "agent": "scout"})).await;
    assert!(said.contains("not the owner's"), "{said}");
}

#[tokio::test]
async fn a_person_with_no_agent_and_a_server_on_another_account_are_refused() {
    let p = Pinned::new(&tables(&json!({"scout": {"linear": "linear/work"}}), &people())).await;
    let said = p.refused("connectorTarget", json!({"id": "linear", "person": "sam"})).await;
    assert!(said.contains("named no agent"), "{said}");
    let said = p.refused("connectorTarget", json!({"id": "linear", "agent": "scout", "profile": "linear/home"})).await;
    assert!(said.contains("another account"), "{said}");
}

#[tokio::test]
async fn a_core_that_does_not_answer_refuses_and_never_allows() {
    let p = Pinned::new(&tables(&json!({"scout": {"linear": "linear/host"}}), &people())).await;
    *TEST_VIEW.lock().unwrap() = Some(Err("the core is not running".to_owned()));
    let said = p.refused("connectorTarget", json!({"id": "linear", "agent": "scout"})).await;
    assert!(said.contains("can't check whether this agent still has linear"), "{said}");
    // The owner's own terminal needs no grant, so it does not wait on the core.
    let said = p.refused("connectorTarget", json!({"id": "linear"})).await;
    assert_eq!(said, "unknown connector");
}

/// revoke-person R7 for connectors (the model's `ConnGate`): the cloud has recorded a revoke of Sam that this host has
/// not pulled, so the tables still let her through; her agent's call is refused until the pull lands, and refused for
/// the revoke after it. The owner's calls don't wait on the cloud.
#[tokio::test]
async fn a_guest_call_waits_for_the_pull_and_a_revoke_not_yet_pulled_lets_nothing_through() {
    use crate::remote::sync_lease;
    let grants = json!({"scout": {"linear": "linear/host"}, "scout@sam": {"linear": "linear/sam"}});
    let mut t = tables(&grants, &people());
    t["profiles"] = json!({"linear/sam": {"person": "sam"}});
    let p = Pinned::new(&t).await;
    let sam = json!({"id": "linear", "agent": "scout", "person": "sam"});
    assert_eq!(p.refused("connectorTarget", sam.clone()).await, "unknown connector", "in sync, Sam's call goes on");

    sync_lease::changed(&p.0.hub);
    for method in ["connectorTarget", "connectorRuntime"] {
        let said = p.refused(method, sam.clone()).await;
        assert!(said.contains("catching up with the Kith cloud"), "{method}: {said}");
    }
    let said =
        p.refused("composioCall", json!({"connector": "linear", "name": "x", "agent": "scout", "person": "sam"})).await;
    assert!(said.contains("catching up with the Kith cloud"), "{said}");
    let said = p.refused("connectorTarget", json!({"id": "linear", "agent": "scout"})).await;
    assert_eq!(said, "unknown connector", "the owner's run doesn't wait on the cloud");

    // The pull lands while a call waits: the call reads the tables it applied.
    let mark = sync_lease::mark(&p.0.hub);
    t["people"]["sam"]["revoked"] = json!({"at": 1_765_000_000});
    p.set(&t);
    let hub = p.0.hub.clone();
    let landed = tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        sync_lease::pulled(&hub, mark);
    });
    let said = p.refused("connectorTarget", sam.clone()).await;
    assert!(said.contains("access was removed"), "{said}");
    landed.await.unwrap();
}
