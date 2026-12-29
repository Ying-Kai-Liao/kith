//! What a row previews as (`lastMessage`): who it says wrote the newest line.

#![allow(clippy::unwrap_used, clippy::needless_pass_by_value)]

use crate::hub::Hub;
use crate::remote::identity::Identity;
use crate::store::{EntryKind, Lane, Store};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

struct Rows {
    hub: Arc<Hub>,
    dir: std::path::PathBuf,
}

impl Drop for Rows {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A group `g` of the agent `d`, and `d`'s own chat.
fn rows() -> Rows {
    let dir = std::env::temp_dir().join(format!("kith-row-preview-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(Path::new(":memory:")).unwrap();
    let hub = Hub::new(store, "row-test".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
    for cfg in [
        json!({"id": "d", "name": "designer", "backend": "claude", "cwd": "/tmp", "permission": "default"}),
        json!({"id": "g", "name": "Crew", "kind": "group", "members": ["d"]}),
    ] {
        hub.store.save_bot(&serde_json::from_value(cfg).unwrap()).unwrap();
    }
    Rows { hub, dir }
}

impl Rows {
    /// The row's preview once `data` is the chat's newest line.
    fn after(&self, chat: &str, kind: EntryKind, data: Value) -> String {
        self.hub.store.insert_entry(&Lane::main(chat), kind, 1, &data).unwrap();
        self.hub.bot_value_for_test(chat)["lastMessage"].as_str().unwrap().to_owned()
    }

    fn user(&self, chat: &str, data: Value) -> String {
        self.after(chat, EntryKind::User, data)
    }
}

fn from_person(text: &str, name: &str) -> Value {
    json!({"text": text, "status": "sent", "sender": {"person": "guest-1a2b3c", "name": name}, "attachments": []})
}

#[tokio::test]
async fn a_group_row_names_who_wrote() {
    let r = rows();
    assert_eq!(r.user("g", from_person("@designer", "Robin Park")), "Robin Park: @designer");
    assert_eq!(r.user("g", json!({"text": "thanks"})), "You: thanks");
    assert_eq!(r.after("g", EntryKind::Agent, json!({"text": "done", "final": true, "author": "d"})), "designer: done");
    let outside = json!({"text": "hello", "sender": {"botId": "bg-77", "name": "Sketchbot"}});
    assert_eq!(r.user("g", outside), "Sketchbot: hello");
    let mut photo = from_person("", "Robin Park");
    photo["attachments"] = json!([{"name": "beach.jpg"}]);
    assert_eq!(r.user("g", photo), "Robin Park: beach.jpg");
}

#[tokio::test]
async fn a_group_row_never_shows_an_id() {
    let r = rows();
    for name in ["", "guest-1a2b3c"] {
        assert_eq!(r.user("g", from_person("hi", name)), "A guest: hi");
        assert_eq!(r.user("g", json!({"text": "hi", "sender": {"botId": "bg-77", "name": name}})), "Bot: hi");
    }
    assert_eq!(r.user("g", json!({"text": "hi", "sender": {"botId": "bg-77", "name": "bg-77"}})), "Bot: hi");
    r.hub.store.put_person("guest-1a2b3c", "Robin Park").unwrap();
    for name in ["", "guest-1a2b3c"] {
        assert_eq!(r.user("g", from_person("hi", name)), "Robin Park: hi");
    }
}

#[tokio::test]
async fn an_unsent_message_is_not_credited_to_the_owner() {
    let r = rows();
    let mut gone = from_person("", "Robin Park");
    gone["status"] = "unsent".into();
    assert_eq!(r.user("g", gone), "Robin Park: Message unsent");
    // The owner's stays the empty "You: " the apps already read as unsent.
    assert_eq!(r.user("g", json!({"text": "", "status": "unsent"})), "You: ");
}

#[tokio::test]
async fn a_chat_that_is_not_a_group_previews_as_before() {
    let r = rows();
    assert_eq!(r.user("d", json!({"text": "hi"})), "You: hi");
    assert_eq!(r.user("d", from_person("hi", "Robin Park")), "You: hi");
    assert_eq!(r.user("d", json!({"text": "hi", "sender": {"botId": "bg-77", "name": "Sketchbot"}})), "You: hi");
    assert_eq!(r.after("d", EntryKind::Agent, json!({"text": "yo", "final": true})), "yo");
}

/// `registerActivity` takes a message with no agent author for one still waiting for its answer (`api/remote.rs`): that
/// holds whoever wrote it.
#[tokio::test]
async fn a_persons_message_has_no_agent_author() {
    let r = rows();
    r.user("g", from_person("@designer", "Robin Park"));
    assert!(r.hub.store.last_message("g").unwrap().author.is_none());
}
