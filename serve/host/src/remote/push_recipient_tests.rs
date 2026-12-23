//! A chat alert is held and sent by who it is for: `bot.person`, `None` being the owner.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::LockExt;
use crate::hub::Hub;
use crate::remote::identity::Identity;
use crate::remote::push::{AlertKind, PUSHED, notify};
use crate::store::{BotConfig, Device, DeviceSource, Scope, Store, now_ms};
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;

struct Host {
    dir: PathBuf,
    hub: Arc<Hub>,
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The owner's paired phone and local app, and Sam's phone, each with a push ticket.
fn host() -> Host {
    let dir = std::env::temp_dir().join(format!("kith-push-to-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    let hub = Hub::new(store, "test".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
    // Without a relay `notify` stops before it picks devices. Nothing listens there.
    hub.store.kv_set("relay_url", "https://127.0.0.1:9").unwrap();
    for (key, person) in [("owner-phone", None), ("sam-phone", Some("sam"))] {
        hub.store
            .put_device(&Device {
                key: key.into(),
                name: "Phone".into(),
                platform: "ios".into(),
                source: DeviceSource::Account,
                grant_id: None,
                scopes: vec![Scope::Control],
                lease_until: None,
                created_at: now_ms(),
                last_seen_at: None,
                person_id: person.map(str::to_owned),
            })
            .unwrap();
    }
    for key in ["owner-phone", "local", "sam-phone"] {
        hub.store.add_push_ticket(&format!("t-{key}"), key, None, None, "Phone").unwrap();
    }
    Host { dir, hub }
}

/// A chat id of its own: the recorder and the throttle are shared with every other test.
fn new_chat() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn alert(hub: &Hub, chat: &str, person: Option<&str>) {
    let bot: BotConfig =
        serde_json::from_value(json!({"id": chat, "name": "house", "createdAt": 0, "person": person})).unwrap();
    notify(hub, &bot, None, "house needs you", "Run ls", AlertKind::NeedsInput);
}

fn pushed_to(chat: &str) -> Vec<String> {
    let mut keys: Vec<String> = PUSHED.locked().iter().filter(|(c, _)| c == chat).map(|(_, k)| k.clone()).collect();
    keys.sort();
    keys
}

const OWNERS: [&str; 2] = ["local", "owner-phone"];
const SAMS: [&str; 1] = ["sam-phone"];

#[tokio::test]
async fn an_alert_reaches_only_its_persons_devices() {
    let h = host();
    let (mine, theirs) = (new_chat(), new_chat());
    alert(&h.hub, &mine, None);
    alert(&h.hub, &theirs, Some("sam"));
    assert_eq!(pushed_to(&mine), OWNERS);
    assert_eq!(pushed_to(&theirs), SAMS);
}

#[tokio::test]
async fn only_the_recipients_own_open_app_holds_an_alert() {
    let h = host();
    h.hub.phone_joined(None);
    let (mine, theirs) = (new_chat(), new_chat());
    alert(&h.hub, &theirs, Some("sam"));
    alert(&h.hub, &mine, None);
    assert_eq!(pushed_to(&theirs), SAMS, "the owner's open app doesn't hold Sam's alert");
    assert!(pushed_to(&mine).is_empty(), "the owner's own open app does");
    h.hub.phone_left(None);

    h.hub.phone_joined(Some("sam"));
    let (mine, theirs) = (new_chat(), new_chat());
    alert(&h.hub, &mine, None);
    alert(&h.hub, &theirs, Some("sam"));
    assert_eq!(pushed_to(&mine), OWNERS, "Sam's open app doesn't hold the owner's alert");
    assert!(pushed_to(&theirs).is_empty(), "Sam's own open app does");
}

#[tokio::test]
async fn a_ticket_whose_device_has_no_row_gets_nothing() {
    let h = host();
    // What a revoke that left its ticket behind looks like: it must not read as the owner's.
    h.hub.store.add_push_ticket("t-gone", "gone-phone", None, None, "Phone").unwrap();
    let (mine, theirs) = (new_chat(), new_chat());
    alert(&h.hub, &mine, None);
    alert(&h.hub, &theirs, Some("sam"));
    assert_eq!(pushed_to(&mine), OWNERS);
    assert_eq!(pushed_to(&theirs), SAMS);
}

#[tokio::test]
async fn two_recipients_of_one_chat_do_not_throttle_each_other() {
    let h = host();
    let chat = new_chat();
    // The owner is asked about Sam's chat, then Sam is told in it.
    alert(&h.hub, &chat, None);
    alert(&h.hub, &chat, Some("sam"));
    assert_eq!(pushed_to(&chat), ["local", "owner-phone", "sam-phone"]);
    // A repeat for one recipient within the gap is still one.
    alert(&h.hub, &chat, None);
    alert(&h.hub, &chat, Some("sam"));
    assert_eq!(pushed_to(&chat), ["local", "owner-phone", "sam-phone"]);
}
