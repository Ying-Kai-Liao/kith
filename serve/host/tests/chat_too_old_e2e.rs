//! A person's 1:1 chat with more posted files than one launch names, through the real actor path: the prompt the agent
//! gets says older files are too old to open, so it can tell the person why.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::host::Host;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The host's `ROOM_FILES_MAX`: this binary crate has no library to take it from, and the two turns below sit on either
/// side of it, so a changed limit fails here.
const LIMIT: usize = 500;

/// Part of `chat::group::too_old_note`.
const NOTE: &str = "older ones can't";

/// A message of the person's in `chat` with `n` uploads of their own, written while the host is stopped.
fn post_files(home: &Path, chat: &str, n: usize) {
    let files: Vec<Value> = (0..n)
        .map(|_| {
            let id = uuid::Uuid::new_v4().to_string();
            std::fs::create_dir_all(home.join("bots").join(chat).join("uploads").join(&id)).unwrap();
            json!({"id": id, "name": "old.txt", "size": 1})
        })
        .collect();
    let data = json!({"text": "t", "attachments": files}).to_string();
    let db = Connection::open(home.join("serve.db")).unwrap();
    db.execute(
        "INSERT INTO entries(id, bot_id, rev, kind, turn, data, created_at, updated_at)
         VALUES (?1, ?2, 1, 'user', 1, ?3, 1, 1)",
        params![uuid::Uuid::new_v4().to_string(), chat, data],
    )
    .unwrap();
}

/// The agent's final replies in `chat`, oldest first.
fn replies(home: &Path, chat: &str) -> Vec<String> {
    let db = Connection::open(home.join("serve.db")).unwrap();
    let mut st = db.prepare("SELECT data FROM entries WHERE bot_id = ?1 AND kind = 'agent' ORDER BY seq").unwrap();
    st.query_map([chat], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|data| serde_json::from_str::<Value>(&data.unwrap()).unwrap())
        .filter(|data| data["final"] == true)
        .map(|data| data["text"].as_str().unwrap().to_owned())
        .collect()
}

/// Sends a message with one new file and returns the prompt the agent got for it (the agent echoes it).
async fn turn_with_a_file(host: &Host, chat: &str, name: &str) -> String {
    let before = replies(&host.home, chat).len();
    let id = uuid::Uuid::new_v4().to_string();
    host.call(
        "upload",
        json!({"botId": chat, "uploadId": id, "name": name, "data": "eA==", "offset": 0, "done": true}),
    )
    .await;
    host.call("send", json!({"botId": chat, "text": "look", "attachments": [id], "clientNonce": name})).await;
    for _ in 0..300 {
        if let Some(reply) = replies(&host.home, chat).get(before) {
            assert!(reply.contains(name), "the turn's own file is in its prompt: {reply}");
            return reply.clone();
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("no reply for {name}{}", host.log_tail());
}

#[tokio::test]
async fn a_persons_own_chat_is_told_when_older_files_are_too_old_to_open() {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let home = std::env::temp_dir().join(format!("kith-too-old-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&home).unwrap();
    let acp = common::python_agent(&fixtures.join("echo_agent.py"));
    let mut host = Host::start_env(&[
        ("KITH_KERNEL_BIN", &fixtures.join("stub_hq.py").to_string_lossy()),
        ("STUB_HQ_HOME", &home.to_string_lossy()),
        ("KITH_SERVE_HQ_ACP_COMMAND", &acp),
        // Never this Mac's kith-auth, state or agents.
        ("KITH_AUTH", &home.join("auth.json").to_string_lossy()),
        ("KITH_STATE", &home.join("state").to_string_lossy()),
        ("KITH_HOME", &home.join("kith-home").to_string_lossy()),
    ])
    .await;
    for _ in 0..200 {
        if host.roster().await.iter().any(|b| b["hqAgent"] == "house") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    // The roster's `house` bot becomes sam's chat, one file short of the limit: the turn's own file fills it.
    let mut chat = String::new();
    host.restart(|dir| {
        let db = Connection::open(dir.join("serve.db")).unwrap();
        let n = db.execute("UPDATE bots SET config = json_set(config, '$.person', 'sam')", []).unwrap();
        assert_eq!(n, 1, "one bot, the house");
        chat = db.query_row("SELECT id FROM bots", [], |r| r.get(0)).unwrap();
        post_files(dir, &chat, LIMIT - 1);
    })
    .await;
    let prompt = turn_with_a_file(&host, &chat, "full.txt").await;
    assert!(!prompt.contains(NOTE), "every file can be opened: {prompt}");

    // One more file and the oldest is left out.
    let prompt = turn_with_a_file(&host, &chat, "over.txt").await;
    assert_eq!(prompt.matches(NOTE).count(), 1, "{prompt}");
    assert!(prompt.contains("say \"that file is too old to open here\""), "{prompt}");

    // The same chat as the owner's: the owner's run is not boxed, so nothing is left out and nothing is said.
    host.restart(|dir| {
        let db = Connection::open(dir.join("serve.db")).unwrap();
        db.execute("UPDATE bots SET config = json_remove(config, '$.person')", []).unwrap();
    })
    .await;
    let prompt = turn_with_a_file(&host, &chat, "owner.txt").await;
    assert!(!prompt.contains(NOTE), "the owner's chat: {prompt}");
    let _ = std::fs::remove_dir_all(&home);
}
