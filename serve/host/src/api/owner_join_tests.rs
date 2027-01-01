//! Which account this Mac joins by itself (decisions 2027-01-01): after the first account is deleted, a second one signed in
//! on the same Mac takes it only by a press, also after a host restart. The rule is the host's (`claimSign`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::Caller;
use super::dispatch;
use super::rig::Rig;
use crate::hub::Hub;
use crate::remote::cloud;
use crate::remote::identity::Identity;
use crate::store::Store;
use serde_json::{Value, json};
use std::sync::Arc;

async fn sign(hub: &Arc<Hub>, user: &str, pressed: Option<bool>) -> anyhow::Result<Value> {
    let mut b = json!({"claimId": "clm_1", "nonce": "n", "userId": user});
    if let Some(pressed) = pressed {
        b["pressed"] = json!(pressed);
    }
    dispatch(hub, &Caller::Local, "claimSign", b).await
}

async fn pull(r: &Rig, hub: &Arc<Hub>, owner: Option<&str>) {
    r.set_cloud_state(json!({"owner": owner.map(|o| json!({"userId": o})), "requests": [], "grants": []}));
    cloud::pull(hub, &cloud::url(&hub.store).unwrap()).await.unwrap();
}

/// The host as it is after a restart: the same store, nothing pulled yet.
fn restarted(r: &Rig) -> Arc<Hub> {
    let store = Store::open(&r.dir.join("t.db")).unwrap();
    let hub = Hub::new(store, "host".into(), Identity::load_or_create(&r.dir).unwrap(), "token".into(), 0);
    assert!(hub.cloud.status().owner.is_none(), "no pull yet: the status names nobody");
    hub
}

#[tokio::test]
async fn deleting_the_first_account_does_not_hand_the_mac_to_the_second_also_after_a_restart() {
    let r = Rig::new().await;
    assert!(sign(&r.hub, "user_first", None).await.is_ok(), "a Mac nobody owned joins by itself");
    pull(&r, &r.hub, Some("user_first")).await;

    // The first account is deleted. The change is held, and the app may ask before it heard of it.
    pull(&r, &r.hub, None).await;
    let said = sign(&r.hub, "user_second", Some(false)).await.unwrap_err();
    assert!(said.is::<super::UserError>() && said.to_string().contains("Add to account"), "{said}");
    let hub = restarted(&r);
    assert!(sign(&hub, "user_second", None).await.is_err(), "restarted, before its first pull");

    // Someone here accepts that the Mac left: still no one's by itself, and still after a restart.
    cloud::confirm_owner(&r.hub, None).await.unwrap();
    assert_eq!(r.hub.cloud.status().last_owner.as_deref(), Some("user_first"), "the app is told");
    assert!(sign(&r.hub, "user_second", None).await.is_err());
    assert!(sign(&restarted(&r), "user_second", None).await.is_err());

    // A refused join signed nothing: the cloud naming the second account is a change to confirm, not an agreed claim.
    pull(&r, &r.hub, Some("user_second")).await;
    assert!(r.hub.cloud.status().owner.is_none() && r.hub.cloud.status().owner_change.is_some());

    // A press takes it.
    sign(&r.hub, "user_second", Some(true)).await.unwrap();
    pull(&r, &r.hub, Some("user_second")).await;
    assert_eq!(r.hub.cloud.status().owner.unwrap().user_id, "user_second");
}

#[tokio::test]
async fn the_same_account_comes_back_by_itself() {
    let r = Rig::new().await;
    sign(&r.hub, "user_first", None).await.unwrap();
    pull(&r, &r.hub, Some("user_first")).await;
    r.set_cloud_state(json!({"owner": null, "requests": [], "grants": []}));
    cloud::unclaim(&r.hub).await.unwrap();
    assert!(sign(&r.hub, "user_second", None).await.is_err());
    assert!(sign(&r.hub, "user_first", None).await.is_ok());
}
