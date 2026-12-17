//! `readFile` serves a page post's page and picture, and only that post's current ones.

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

#[tokio::test]
async fn a_page_made_in_a_live_turn_reads_through_the_reply_the_post_then_points_at() {
    let hub = hub();
    let (html, png) = (shot("chat-a", b"<html>concept</html>"), shot("chat-a", b"png"));
    let (other_html, other_png) = (shot("chat-a", b"<html>other</html>"), shot("chat-a", b"png2"));
    let attachment = |file: &Value, shot: &Value| json!({"type": "page", "version": "v1", "file": file, "shot": shot});
    // feed_post during the turn: the post is made before the reply exists, so it names the message that began the turn.
    let started = entry(&hub, "chat-a");
    post(&hub, "chat-a", &started, "concept", attachment(&html, &png));
    post(&hub, "chat-a", &started, "other", attachment(&other_html, &other_png));
    let ids: Vec<String> = hub.store.posts_page(None, 10).unwrap().into_iter().map(|p| p.id).collect();
    for id in &ids {
        hub.post_fills.add("chat-a", None, id, 1);
    }
    // The turn ends: the plain-text reply carries no files, and the posts point at it.
    let reply = entry(&hub, "chat-a");
    crate::feed::point_at_reply(&hub, "chat-a", None, 0, Some(&reply));
    assert!(hub.store.posts_page(None, 10).unwrap().iter().all(|p| p.source_entry.as_deref() == Some(&reply)));

    // Both ids of the page post read through the reply (the page and its picture) ...
    let got = read(&hub, &reply, html["id"].as_str().unwrap(), 0).await.unwrap();
    assert_eq!(got["size"], 20);
    assert!(read(&hub, &reply, png["id"].as_str().unwrap(), 0).await.is_ok());
    // ... another entry, an unknown id and a file of another chat still refuse.
    assert!(read(&hub, &started, html["id"].as_str().unwrap(), 0).await.is_err());
    assert!(read(&hub, &reply, &uuid::Uuid::new_v4().to_string(), 0).await.is_err());
    let elsewhere = entry(&hub, "chat-b");
    assert!(read(&hub, &elsewhere, html["id"].as_str().unwrap(), 0).await.is_err());
}

#[tokio::test]
async fn a_file_post_or_a_page_post_of_another_entry_gives_no_file() {
    let hub = hub();
    let (page, doc) = (shot("chat-a", b"<html></html>"), shot("chat-a", b"doc"));
    let (a, b) = (entry(&hub, "chat-a"), entry(&hub, "chat-a"));
    post(&hub, "chat-a", &a, "page", json!({"type": "page", "version": "v1", "file": page, "shot": null}));
    post(&hub, "chat-a", &b, "doc", json!({"type": "file", "file": doc}));
    assert!(read(&hub, &a, page["id"].as_str().unwrap(), 0).await.is_ok());
    // A page of another message, and a plain file post (its file reads through the message's own list only).
    assert!(read(&hub, &b, page["id"].as_str().unwrap(), 0).await.is_err());
    assert!(read(&hub, &b, doc["id"].as_str().unwrap(), 0).await.is_err());
    assert!(read(&hub, &a, doc["id"].as_str().unwrap(), 0).await.is_err());
}
