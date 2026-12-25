//! `readFile` for an invited person: a file the agent sent in their own chat opens, judged by the message's chat, and
//! nothing else does.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::{Caller, NotAllowed};
use super::dispatch;
use super::rig::Rig;
use crate::chat::files::CHUNK_SIZE;
use crate::feed::{By, Fold, PostSource, PostWrite};
use crate::remote::members::{self, Listed};
use crate::store::{EntryKind, Lane};
use base64::Engine as _;
use serde_json::{Value, json};

async fn call(r: &Rig, who: &Caller, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, who, method, b).await
}

/// `id` invited with `house` as a member, on one phone, and their own chat with it.
async fn person(r: &Rig, id: &str, name: &str) -> (Caller, String) {
    let made =
        call(r, &Caller::Local, "createInvite", json!({"name": name, "agents": {"house": "member"}})).await.unwrap();
    let listed = [Listed {
        membership_id: format!("mem_{id}"),
        user_id: format!("user_{id}"),
        invite_id: made["inviteId"].as_str().unwrap().to_owned(),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
    let phone = r.device(&format!("{id}-phone"), Some(id));
    let started = call(r, &phone, "startChat", json!({"agent": "house"})).await.unwrap();
    let chat = started["bot"]["id"].as_str().unwrap().to_owned();
    (phone, chat)
}

/// A file under the chat's files folder, as `send_file` leaves it; the meta a message carries.
fn shot(chat: &str, name: &str, bytes: &[u8]) -> Value {
    let id = uuid::Uuid::new_v4().to_string();
    let root = crate::chat::files::root(chat);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(&id), bytes).unwrap();
    json!({"id": id, "name": name, "size": bytes.len(), "sha256": "x"})
}

/// A finished message of the chat's agent that sent `files`.
fn sent(r: &Rig, chat: &str, files: &[Value]) -> String {
    let data = json!({"final": true, "author": chat, "text": "here", "files": files});
    r.hub.add_entry(&Lane::main(chat), EntryKind::Agent, 1, &data).unwrap().id
}

async fn read(r: &Rig, who: &Caller, bot: &str, entry: &str, file: &Value, offset: usize) -> anyhow::Result<Value> {
    let body = json!({"botId": bot, "entryId": entry, "fileId": file["id"], "offset": offset});
    call(r, who, "readFile", body).await
}

/// The whole file, one chunk per call.
async fn open(r: &Rig, who: &Caller, entry: &str, file: &Value) -> Vec<u8> {
    let mut got = Vec::new();
    loop {
        let body = json!({"entryId": entry, "fileId": file["id"], "offset": got.len()});
        let answer = call(r, who, "readFile", body).await.unwrap_or_else(|e| panic!("{}: {e:#}", file["name"]));
        got.extend(base64::engine::general_purpose::STANDARD.decode(answer["data"].as_str().unwrap()).unwrap());
        if got.len() as u64 >= answer["size"].as_u64().unwrap() {
            return got;
        }
    }
}

fn refused(got: anyhow::Result<Value>, why: &str) {
    let e = got.expect_err(why);
    assert!(e.is::<NotAllowed>(), "{e:#}");
    assert_eq!(e.to_string(), why);
}

#[tokio::test]
async fn a_person_opens_the_files_their_agent_sent_in_their_chat() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let (sam, chat) = person(&r, "sam", "Sam").await;
    let long: Vec<u8> = (0..CHUNK_SIZE + 13).map(|i| u8::try_from(i % 251).unwrap()).collect();
    let bytes: [(&str, &[u8]); 3] =
        [("report.txt", &long), ("picture.png", b"\x89PNG\r\n\x1a\n"), ("page.html", b"<!doctype html><p>hi</p>")];
    let files: Vec<Value> = bytes.iter().map(|(name, b)| shot(&chat, name, b)).collect();
    let entry = sent(&r, &chat, &files);
    for (file, (name, want)) in files.iter().zip(bytes) {
        assert_eq!(open(&r, &sam, &entry, file).await, want, "{name}");
    }
}

#[tokio::test]
async fn a_persons_own_chat_id_opens_nothing_of_another_chat() {
    let r = Rig::new().await;
    let house = r.owner_bot("house");
    let (sam, chat) = person(&r, "sam", "Sam").await;
    // Written straight to the store: a second invite's listing would replace Sam's and unpair their phone.
    let config = json!({"id": "bens-chat", "name": "house", "backend": "claude", "cwd": r.dir, "hqAgent": "house",
        "person": "ben", "permission": "default", "tasks": false, "connectors": [], "skills": []});
    r.hub.store.save_bot(&serde_json::from_value(config).unwrap()).unwrap();
    let bens = "bens-chat".to_owned();
    for other in [bens, house] {
        let file = shot(&other, "plan.txt", b"theirs");
        let entry = sent(&r, &other, std::slice::from_ref(&file));
        refused(read(&r, &sam, &chat, &entry, &file, 0).await, "That chat isn't yours.");
    }
    // The same words for a message that does not exist, so nothing says one does.
    let file = shot(&chat, "plan.txt", b"mine");
    refused(read(&r, &sam, &chat, "no-such-entry", &file, 0).await, "That chat isn't yours.");
}

#[tokio::test]
async fn a_person_opens_only_the_files_that_message_lists() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let (sam, chat) = person(&r, "sam", "Sam").await;
    let (mine, elsewhere) = (shot(&chat, "a.txt", b"a"), shot(&chat, "b.txt", b"b"));
    let entry = sent(&r, &chat, std::slice::from_ref(&mine));
    sent(&r, &chat, std::slice::from_ref(&elsewhere));
    // A snapshot no message lists.
    let loose = shot(&chat, "loose.txt", b"loose");
    let (page, picture) = (shot(&chat, "page.html", b"<p>post</p>"), shot(&chat, "shot.png", b"png"));
    let post = PostWrite {
        fold: Fold::Tool { fold: Some("page".into()) },
        agent: "house".into(),
        kind: "file".into(),
        title: "t".into(),
        line: String::new(),
        attachment: Some(json!({"type": "page", "version": "v1", "file": page, "shot": picture})),
        source: PostSource { chat: chat.clone(), thread: None, entry: Some(entry.clone()) },
        by: By::Agent,
        fact_at: 1,
        fact_id: "page".into(),
        basis: None,
        until: None,
    };
    // No post may name an invited person's chat (`put_post`), so the chat is the owner's while this one is written:
    // the worst an old or damaged store could hold.
    let mut config = r.hub.store.bot(&chat).unwrap().unwrap().config;
    let whose = config.person.take();
    r.hub.store.save_bot(&config).unwrap();
    r.hub.store.put_post(&post).unwrap().unwrap();
    config.person = whose;
    r.hub.store.save_bot(&config).unwrap();
    let not_sent = "That file wasn't sent in this message.";
    for file in [&elsewhere, &loose, &page, &picture, &json!({"id": "../../serve.db", "name": "x"})] {
        refused(read(&r, &sam, &chat, &entry, file, 0).await, not_sent);
    }
    // A reply still being written has not sent its files yet, and a person's own line sends none this way.
    let lane = Lane::main(&chat);
    let data = json!({"author": chat, "text": "…", "files": [mine]});
    let writing = r.hub.add_entry(&lane, EntryKind::Agent, 2, &data).unwrap().id;
    let data = json!({"final": true, "author": chat, "text": "hi", "files": [mine]});
    let typed = r.hub.add_entry(&lane, EntryKind::User, 3, &data).unwrap().id;
    for id in [writing, typed] {
        refused(read(&r, &sam, &chat, &id, &mine, 0).await, not_sent);
    }
    // The owner still opens the post's own page through the message.
    assert!(read(&r, &Caller::Local, &chat, &entry, &page, 0).await.is_ok());
}

/// Sam, their chat, and one sent file of two chunks, its first chunk already read.
async fn halfway(r: &Rig) -> (Caller, String, String, Value) {
    r.owner_bot("house");
    let (sam, chat) = person(r, "sam", "Sam").await;
    let file = shot(&chat, "long.txt", &vec![b'a'; CHUNK_SIZE + 1]);
    let entry = sent(r, &chat, std::slice::from_ref(&file));
    read(r, &sam, &chat, &entry, &file, 0).await.unwrap();
    (sam, chat, entry, file)
}

#[tokio::test]
async fn access_taken_away_stops_the_next_chunk() {
    let r = Rig::new().await;
    let (sam, chat, entry, file) = halfway(&r).await;
    call(&r, &Caller::Local, "setPersonAccess", json!({"personId": "sam", "agents": {}})).await.unwrap();
    let next = read(&r, &sam, &chat, &entry, &file, CHUNK_SIZE).await;
    refused(next, "You no longer have access to that agent.");
}

#[tokio::test]
async fn a_deleted_chat_opens_nothing() {
    let r = Rig::new().await;
    let (sam, chat, entry, file) = halfway(&r).await;
    call(&r, &Caller::Local, "deleteBot", json!({"botId": chat})).await.unwrap();
    refused(read(&r, &sam, &chat, &entry, &file, CHUNK_SIZE).await, "That chat isn't yours.");
}

/// A bot guest is refused by the method list (`bot_guests_tests`: `every_router_method_is_denied_to_bots_unless_listed`).
#[tokio::test]
async fn a_persons_device_that_has_not_shown_its_invite_opens_nothing() {
    let r = Rig::new().await;
    let (_, chat, entry, file) = halfway(&r).await;
    let other = r.unproven_device("sam-laptop", Some("sam"));
    refused(read(&r, &other, &chat, &entry, &file, 0).await, "This device hasn't shown its invite yet.");
}

#[cfg(unix)]
#[tokio::test]
async fn a_stored_file_swapped_for_a_link_is_never_followed() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let (sam, chat) = person(&r, "sam", "Sam").await;
    let file = shot(&chat, "a.txt", b"mine");
    let entry = sent(&r, &chat, std::slice::from_ref(&file));
    // The same size, so only the link itself can be what refuses it.
    let target = r.dir.join("target.txt");
    std::fs::write(&target, b"else").unwrap();
    let stored = crate::chat::files::root(&chat).join(file["id"].as_str().unwrap());
    std::fs::remove_file(&stored).unwrap();
    std::os::unix::fs::symlink(&target, &stored).unwrap();
    let e = read(&r, &sam, &chat, &entry, &file, 0).await.expect_err("a link was followed");
    assert!(e.is::<super::Hidden>(), "{e:#}");
}

#[tokio::test]
async fn a_file_gone_or_changed_on_disk_is_said_in_plain_words() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let (sam, chat) = person(&r, "sam", "Sam").await;
    let (gone, changed) = (shot(&chat, "gone.txt", b"gone"), shot(&chat, "changed.txt", b"before"));
    let entry = sent(&r, &chat, &[gone.clone(), changed.clone()]);
    let root = crate::chat::files::root(&chat);
    std::fs::remove_file(root.join(gone["id"].as_str().unwrap())).unwrap();
    std::fs::write(root.join(changed["id"].as_str().unwrap()), b"after, and longer").unwrap();
    for file in [&gone, &changed] {
        for who in [&sam, &Caller::Local] {
            let e = read(&r, who, &chat, &entry, file, 0).await.expect_err("a lost file opened");
            assert!(e.is::<super::UserError>(), "{}: {e:#}", file["name"]);
            assert_eq!(e.to_string(), "That file is no longer on the host computer.");
        }
    }
}
