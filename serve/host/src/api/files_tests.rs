//! `readFile` serves a page post's picture, and only that post's current one.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::files;
use crate::feed::{By, Fold, PostSource, PostWrite};
use crate::hub::Hub;
use crate::remote::identity::Identity;
use crate::store::{BotConfig, EntryKind, Lane, Store};
use serde_json::{Value, json};
use std::sync::Arc;

fn hub() -> Arc<Hub> {
    let dir = std::env::temp_dir().join(format!("kith-files-api-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    let hub = Hub::new(store, "files-test".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
    for id in ["chat-a", "chat-b"] {
        let config: BotConfig = serde_json::from_value(
            json!({"id": id, "name": id, "backend": "fixture", "cwd": dir, "hqAgent": "ops", "person": null}),
        )
        .unwrap();
        hub.store.save_bot(&config).unwrap();
    }
    hub
}

fn entry(hub: &Hub, chat: &str) -> String {
    let data = json!({"final": true, "author": chat, "text": "here", "files": []});
    hub.store.insert_entry(&Lane::main(chat), EntryKind::Agent, 1, &data).unwrap().id
}

/// A file under the chat's files folder, as the picture maker leaves it; the meta the post carries.
fn shot(chat: &str, bytes: &[u8]) -> Value {
    let id = uuid::Uuid::new_v4().to_string();
    let root = crate::chat::files::root(chat);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(&id), bytes).unwrap();
    json!({"id": id, "name": "shot.png", "size": bytes.len(), "sha256": "x"})
}

fn post(hub: &Hub, chat: &str, entry: &str, fold: &str, attachment: Value) {
    let w = PostWrite {
        fold: Fold::Tool { fold: Some(fold.into()) },
        agent: "ops".into(),
        kind: "file".into(),
        title: "t".into(),
        line: String::new(),
        attachment: Some(attachment),
        source: PostSource { chat: chat.into(), thread: None, entry: Some(entry.into()) },
        by: By::Agent,
        fact_at: 1,
        fact_id: fold.into(),
        basis: None,
        until: None,
    };
    hub.store.put_post(&w).unwrap().unwrap();
}

async fn read(hub: &Arc<Hub>, entry: &str, file: &str, offset: u64) -> anyhow::Result<Value> {
    files::read(hub, &json!({"entryId": entry, "fileId": file, "offset": offset})).await
}

#[tokio::test]
async fn a_page_posts_picture_reads_through_its_entry() {
    let hub = hub();
    let bytes: Vec<u8> = (0..=255u8).collect();
    let (shot_a, shot_b) = (shot("chat-a", &bytes), shot("chat-a", b"other"));
    let (e1, e2) = (entry(&hub, "chat-a"), entry(&hub, "chat-a"));
    let page = |s: &Value| json!({"type": "page", "version": "v1", "file": {}, "shot": s});
    post(&hub, "chat-a", &e1, "one", page(&shot_a));
    post(&hub, "chat-a", &e2, "two", page(&shot_b));
    let id = shot_a["id"].as_str().unwrap();

    let got = read(&hub, &e1, id, 0).await.unwrap();
    assert_eq!(got["size"], 256);
    let data =
        base64::Engine::decode(&base64::engine::general_purpose::STANDARD, got["data"].as_str().unwrap()).unwrap();
    assert_eq!(data, bytes);
    assert_eq!(read(&hub, &e1, id, 256).await.unwrap()["data"], "");

    // Another entry's post, an unknown id and an entry with no post all refuse.
    assert!(read(&hub, &e2, id, 0).await.is_err());
    assert!(read(&hub, &e1, &uuid::Uuid::new_v4().to_string(), 0).await.is_err());
    assert!(read(&hub, &entry(&hub, "chat-a"), id, 0).await.is_err());
}

#[tokio::test]
async fn a_shot_of_another_chat_or_a_non_page_post_is_refused() {
    let hub = hub();
    let (s, t) = (shot("chat-a", b"png"), shot("chat-a", b"file"));
    let (a, b) = (entry(&hub, "chat-a"), entry(&hub, "chat-b"));
    post(&hub, "chat-a", &a, "page", json!({"type": "page", "version": "v1", "file": {}, "shot": s}));
    // A post of chat-a naming chat-b's entry is not a post of that entry's chat.
    post(&hub, "chat-a", &b, "cross", json!({"type": "page", "version": "v1", "file": {}, "shot": s}));
    post(&hub, "chat-a", &a, "doc", json!({"type": "file", "file": {}, "shot": t}));
    assert!(read(&hub, &a, s["id"].as_str().unwrap(), 0).await.is_ok());
    assert!(read(&hub, &b, s["id"].as_str().unwrap(), 0).await.is_err());
    assert!(read(&hub, &a, t["id"].as_str().unwrap(), 0).await.is_err());
}
