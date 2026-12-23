//! Push registration: the owner's phone and a guest's or member's own phone, and who may write what.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::{Caller, Forbidden, NotAllowed};
use super::dispatch;
use super::rig::Rig;
use crate::remote::members::{self, Listed};
use anyhow::Result;
use serde_json::{Value, json};

async fn rpc(r: &Rig, caller: &Caller, method: &str, b: Value) -> Result<Value> {
    dispatch(&r.hub, caller, method, b).await
}

/// `sam`, invited to `house`, with a proven phone.
async fn sam(r: &Rig) -> Caller {
    let made =
        rpc(r, &Caller::Local, "createInvite", json!({"name": "Sam", "agents": {"house": "member"}})).await.unwrap();
    let listed = [Listed {
        membership_id: "mem_sam".into(),
        user_id: "user_sam".into(),
        invite_id: made["inviteId"].as_str().unwrap().into(),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
    r.device("sam-phone", Some("sam"))
}

fn register(ticket: &str) -> Value {
    json!({"ticket": ticket, "voipTicket": format!("{ticket}-voip"), "name": "Phone", "ctx": "c1",
           "relay": "https://relay.example/"})
}

/// Every stored push row as (device, ticket, voip ticket).
fn rows(r: &Rig) -> Vec<(String, String, Option<String>)> {
    r.hub.store.push_tickets().into_iter().map(|t| (t.device_key, t.ticket, t.voip_ticket)).collect()
}

fn row(device: &str, ticket: &str) -> (String, String, Option<String>) {
    (device.into(), ticket.into(), Some(format!("{ticket}-voip")))
}

fn refused(e: &anyhow::Error) -> bool {
    e.is::<NotAllowed>() || e.is::<Forbidden>()
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_member_registers_and_unregisters_their_own_phone_without_writing_the_relay() {
    let r = Rig::new().await;
    let phone = sam(&r).await;
    rpc(&r, &phone, "registerDevice", register("s1")).await.unwrap();
    assert_eq!(rows(&r), [row("sam-phone", "s1")]);
    assert_eq!(r.hub.store.kv_get("relay_url"), None, "a member never says where pushes go");

    // Again with its own tickets, then a new alert ticket and no voip one: the stored one stays.
    rpc(&r, &phone, "registerDevice", register("s1")).await.unwrap();
    rpc(&r, &phone, "registerDevice", json!({"ticket": "s2", "voipTicket": ""})).await.unwrap();
    assert_eq!(rows(&r), [("sam-phone".into(), "s2".into(), Some("s1-voip".into()))]);

    let owner = r.device("own-phone", None);
    rpc(&r, &owner, "registerDevice", register("o1")).await.unwrap();
    rpc(&r, &phone, "unregisterDevice", json!({})).await.unwrap();
    assert_eq!(rows(&r), [row("own-phone", "o1")], "only their own row goes");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_owners_phone_still_writes_the_relay() {
    let r = Rig::new().await;
    let owner = r.device("own-phone", None);
    rpc(&r, &owner, "registerDevice", register("o1")).await.unwrap();
    assert_eq!(rows(&r), [row("own-phone", "o1")]);
    assert_eq!(r.hub.store.kv_get("relay_url").as_deref(), Some("https://relay.example"));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_member_cannot_take_another_devices_ticket() {
    let r = Rig::new().await;
    let phone = sam(&r).await;
    let owner = r.device("own-phone", None);
    rpc(&r, &owner, "registerDevice", register("o1")).await.unwrap();
    r.hub.store.add_activity_ticket("o-activity", &r.owner_bot("house"), "own-phone").unwrap();
    rpc(&r, &phone, "registerDevice", register("s1")).await.unwrap();

    // The owner's alert, voip or activity ticket, offered as either of the member's two.
    for theirs in ["o1", "o1-voip", "o-activity"] {
        for b in [json!({"ticket": theirs}), json!({"ticket": "s2", "voipTicket": theirs})] {
            let e = rpc(&r, &phone, "registerDevice", b.clone()).await.unwrap_err();
            assert!(refused(&e), "{b}: {e:#}");
            assert_eq!(rows(&r), [row("own-phone", "o1"), row("sam-phone", "s1")], "{b}: no row changes");
        }
    }
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_unproven_phone_is_refused() {
    let r = Rig::new().await;
    sam(&r).await;
    let other = r.unproven_device("sam-new", Some("sam"));
    for (method, b) in [("registerDevice", register("s1")), ("unregisterDevice", json!({}))] {
        let e = rpc(&r, &other, method, b).await.unwrap_err();
        assert!(refused(&e), "{method}: {e:#}");
    }
    assert_eq!(rows(&r).len(), 0);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_device_removed_before_the_store_call_gets_no_row() {
    let r = Rig::new().await;
    sam(&r).await;
    let add = || r.hub.store.add_member_push_ticket("sam", "s1", Some("s1-voip"), "sam-phone", None, None, "Phone");
    assert!(add().unwrap());
    r.hub.store.remove_device("sam-phone").unwrap();
    assert!(!add().unwrap());
    assert_eq!(rows(&r).len(), 0);
    // Nor for a device that is someone else's by now.
    r.device("sam-phone", None);
    assert!(!add().unwrap());
    assert_eq!(rows(&r).len(), 0);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn suspending_or_forgetting_a_person_drops_their_tickets() {
    let r = Rig::new().await;
    let phone = sam(&r).await;
    rpc(&r, &phone, "registerDevice", register("s1")).await.unwrap();
    r.hub.store.suspend_person("sam").unwrap();
    assert_eq!(rows(&r).len(), 0);

    // After an undo the phone registers again.
    r.hub.store.restore_person("sam").unwrap();
    let phone = r.device("sam-phone", Some("sam"));
    rpc(&r, &phone, "registerDevice", register("s2")).await.unwrap();
    assert_eq!(rows(&r), [row("sam-phone", "s2")]);
    {
        let _w = crate::api::people::AUTH_WRITES.lock().await;
        crate::remote::forget::forget_whole(&r.hub, &r.bin, "sam").await.unwrap();
    }
    assert_eq!(rows(&r).len(), 0);
}
