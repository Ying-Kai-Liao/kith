//! Files in a group room for an invited person (`upload`, `send` with `attachments`, `readUpload`): theirs to add and to open
//! while they are in the room, and to open what is attached to a message they are shown, nothing else.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::{Caller, NotAllowed};
use super::dispatch;
use super::rig::Rig;
use crate::agent::hq;
use crate::chat::room_people::FLAG;
use crate::chat::room_turn::RoomBasis;
use crate::chat::uploads::{self, Uploader};
use crate::remote::members::{self, Listed};
use crate::store::{Entry, EntryKind, Lane};
use base64::Engine as _;
use serde_json::{Value, json};

async fn call(r: &Rig, who: &Caller, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, who, method, b).await
}

async fn rig() -> (Rig, String, Caller, i64) {
    let r = Rig::new().await;
    r.hub.store.kv_set(FLAG, "on").unwrap();
    let made =
        call(&r, &Caller::Local, "createInvite", json!({"name": "Sam", "agents": {"house": "member"}})).await.unwrap();
    let listed = [Listed {
        membership_id: "mem_sam".into(),
        user_id: "user_sam".into(),
        invite_id: made["inviteId"].as_str().unwrap().to_owned(),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
    let room = room_of(&r, "Crew");
    let phone = r.device("sam-phone", Some("sam"));
    let v = call(&r, &Caller::Local, "addRoomPerson", json!({"room": room, "person": "sam"})).await.unwrap();
    let joined = v["gen"].as_i64().unwrap();
    (r, room, phone, joined)
}

fn room_of(r: &Rig, name: &str) -> String {
    let members = vec![r.owner_bot("house")];
    let cfg = serde_json::from_value(json!({"id": "", "kind": "group", "name": name, "members": members})).unwrap();
    r.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned()
}

fn root(r: &Rig, room: &str) -> std::path::PathBuf {
    uploads::root(&r.hub.store.bot(room).unwrap().unwrap().config)
}

/// A file the owner put in the room (no mark) and the message that shows it, stamped `origin`.
fn owner_file(r: &Rig, room: &str, bytes: &[u8], origin: i64) -> (String, Entry) {
    let id = uuid::Uuid::new_v4().to_string();
    uploads::append(&root(r, room), &id, "plan.txt", 0, bytes, true, Uploader::Owner).unwrap();
    let meta = uploads::resolve(&root(r, room), &id).unwrap().1;
    let data = json!({"text": "see this", "attachments": [meta]});
    let e = r.hub.store.insert_entry_from_gen(&Lane::main(room), EntryKind::User, 1, &data, 1, origin).unwrap();
    (id, e)
}

async fn upload(r: &Rig, phone: &Caller, room: &str, id: &str, bytes: &[u8]) -> anyhow::Result<Value> {
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    let b = json!({"botId": room, "uploadId": id, "name": "a.txt", "data": data, "offset": 0, "done": true});
    call(r, phone, "upload", b).await
}

async fn open(r: &Rig, phone: &Caller, room: &str, id: &str) -> anyhow::Result<Vec<u8>> {
    let v = call(r, phone, "readUpload", json!({"botId": room, "uploadId": id})).await?;
    Ok(base64::engine::general_purpose::STANDARD.decode(v["data"].as_str().unwrap()).unwrap())
}

fn denied(e: &anyhow::Error) -> bool {
    e.is::<NotAllowed>()
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_person_uploads_sends_and_opens_their_own_file_and_is_shown_it_without_a_path() {
    let (r, room, phone, joined) = rig().await;
    let id = uuid::Uuid::new_v4().to_string();
    let done = upload(&r, &phone, &room, &id, b"hello").await.unwrap();
    assert_eq!(done["attachment"]["size"], 5);
    assert_eq!(open(&r, &phone, &room, &id).await.unwrap(), b"hello", "their pending file previews");
    // The upload folder says whose it is, so it counts against their quota.
    assert_eq!(uploads::uploaded_by(&root(&r, &room), &id).as_deref(), Some("sam"));

    // A file alone is a message; the id may come in capitals (an app's UUID) and twice.
    let upper = id.to_uppercase();
    let sent = call(&r, &phone, "send", json!({"botId": room, "text": "", "stay": joined, "attachments": [upper, id]}))
        .await
        .unwrap();
    assert_eq!(sent["entry"]["data"]["attachments"], json!([{"id": upper, "name": "a.txt", "size": 5}]));
    let history = call(&r, &phone, "history", json!({"botId": room})).await.unwrap();
    let folder = root(&r, &room).to_string_lossy().into_owned();
    assert!(!history.to_string().contains(&folder), "no host path: {history}");
    assert_eq!(open(&r, &phone, &room, &upper).await.unwrap(), b"hello", "attached to a message they see");
    // The owner's view shows the same file.
    let owner = call(&r, &Caller::Local, "history", json!({"botId": room})).await.unwrap();
    let theirs = owner["entries"].as_array().unwrap().iter().find(|e| e["data"]["attachments"].is_array());
    assert_eq!(theirs.expect("their message")["data"]["attachments"][0]["name"], "a.txt", "{owner}");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_person_opens_what_the_owner_attached_to_a_message_they_are_shown_and_nothing_else() {
    let (r, room, phone, joined) = rig().await;
    let (seen, _) = owner_file(&r, &room, b"for sam", joined);
    let (older, _) = owner_file(&r, &room, b"before the join", joined - 1);
    // A message nobody stamped is shown to no one.
    let unstamped = uuid::Uuid::new_v4().to_string();
    uploads::append(&root(&r, &room), &unstamped, "x.txt", 0, b"x", true, Uploader::Owner).unwrap();
    let meta = uploads::resolve(&root(&r, &room), &unstamped).unwrap().1;
    r.hub.add_entry(&Lane::main(&room), EntryKind::User, 1, &json!({"text": "t", "attachments": [meta]})).unwrap();
    // Sitting in the room's folder but on no message at all.
    let loose = uuid::Uuid::new_v4().to_string();
    uploads::append(&root(&r, &room), &loose, "loose.txt", 0, b"loose", true, Uploader::Owner).unwrap();

    assert_eq!(open(&r, &phone, &room, &seen).await.unwrap(), b"for sam");
    for (what, id) in [("older than the stay", &older), ("never stamped", &unstamped), ("on no message", &loose)] {
        assert!(denied(&open(&r, &phone, &room, id).await.unwrap_err()), "{what}");
    }
    // The shown entry carries id, name and size.
    let v = call(&r, &phone, "history", json!({"botId": room})).await.unwrap();
    assert_eq!(v["entries"][0]["data"]["attachments"], json!([{"id": seen, "name": "plan.txt", "size": 7}]));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_file_that_is_not_theirs_cannot_be_attached_and_another_rooms_files_stay_closed() {
    let (r, room, phone, joined) = rig().await;
    let (owners, _) = owner_file(&r, &room, b"kai's", joined);
    let other = room_of(&r, "Other");
    let (elsewhere, _) = owner_file(&r, &other, b"not here", 1);
    // The owner's file, one in another room and one that doesn't exist: none may be attached.
    let missing = uuid::Uuid::new_v4().to_string();
    for id in [&owners, &elsewhere, &missing] {
        let b = json!({"botId": room, "text": "hi", "stay": joined, "attachments": [id]});
        let err = call(&r, &phone, "send", b).await.unwrap_err();
        assert!(denied(&err), "{err}");
    }
    // Another person's upload in this room is not theirs either.
    let theirs = uuid::Uuid::new_v4().to_string();
    uploads::append(&root(&r, &room), &theirs, "t.txt", 0, b"t", true, Uploader::Guest("ann")).unwrap();
    let b = json!({"botId": room, "text": "hi", "stay": joined, "attachments": [theirs]});
    assert!(denied(&call(&r, &phone, "send", b).await.unwrap_err()));
    assert!(denied(&open(&r, &phone, &room, &theirs).await.unwrap_err()), "nor opened");
    // Their ids are no way in: a chunk added to the owner's upload or to another person's is refused, and nothing changes.
    for (id, at) in [(&owners, 5), (&theirs, 1)] {
        let data = base64::engine::general_purpose::STANDARD.encode(b"x");
        let b = json!({"botId": room, "uploadId": id, "name": "a.txt", "data": data, "offset": at, "done": true});
        assert!(call(&r, &phone, "upload", b).await.is_err(), "appended to {id}");
    }
    assert_eq!(std::fs::read(uploads::resolve(&root(&r, &room), &owners).unwrap().0).unwrap(), b"kai's");
    // Another room, which they are not in, is closed whole.
    assert!(denied(&upload(&r, &phone, &other, &uuid::Uuid::new_v4().to_string(), b"x").await.unwrap_err()));
    assert!(denied(&open(&r, &phone, &other, &elsewhere).await.unwrap_err()));
    let v = call(&r, &phone, "history", json!({"botId": room})).await.unwrap();
    assert_eq!(v["entries"].as_array().unwrap().len(), 1, "nothing was posted: {v}");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn leaving_or_a_revoke_closes_uploads_and_files_at_once() {
    let (r, room, phone, joined) = rig().await;
    let (seen, _) = owner_file(&r, &room, b"for sam", joined);
    let mine = uuid::Uuid::new_v4().to_string();
    upload(&r, &phone, &room, &mine, b"mine").await.unwrap();
    let send = json!({"botId": room, "text": "", "stay": joined, "attachments": [mine]});

    call(&r, &Caller::Local, "revokePerson", json!({"personId": "sam"})).await.unwrap();
    assert!(upload(&r, &phone, &room, &uuid::Uuid::new_v4().to_string(), b"x").await.is_err(), "paused: upload");
    assert!(open(&r, &phone, &room, &seen).await.is_err(), "paused: read");
    assert!(call(&r, &phone, "send", send.clone()).await.is_err(), "paused: send");
    call(&r, &Caller::Local, "unrevokePerson", json!({"personId": "sam"})).await.unwrap();
    assert_eq!(open(&r, &phone, &room, &seen).await.unwrap(), b"for sam");

    call(&r, &phone, "leaveRoom", json!({"room": room})).await.unwrap();
    let fresh = uuid::Uuid::new_v4().to_string();
    assert!(denied(&upload(&r, &phone, &room, &fresh, b"x").await.unwrap_err()), "left: upload");
    assert!(denied(&open(&r, &phone, &room, &seen).await.unwrap_err()), "left: the owner's file");
    assert!(denied(&open(&r, &phone, &room, &mine).await.unwrap_err()), "left: their own");
    assert!(denied(&call(&r, &phone, "send", send).await.unwrap_err()), "left: send");
}

/// The upload folders a launch names for a room turn of Sam's room whose newest join is `floor` and whose gen is `upto`.
fn launch_folders(r: &Rig, room: &str, floor: i64, upto: i64) -> Vec<std::path::PathBuf> {
    let basis = RoomBasis { room: room.to_owned(), people: vec!["sam".into()], room_gen: upto, join_gen: floor, floor };
    hq::room_files(&r.hub.store, Some(&basis), "house")
}

/// A message of the owner's in `room`, stamped `origin`, with the attachments `ids`.
fn owner_message(r: &Rig, room: &str, ids: &[&str], origin: i64) {
    let files: Vec<Value> = ids.iter().map(|id| json!({"id": id, "name": "a.txt", "size": 1})).collect();
    let data = json!({"text": "t", "attachments": files});
    r.hub.store.insert_entry_from_gen(&Lane::main(room), EntryKind::User, 1, &data, 1, origin).unwrap();
}

/// An upload folder in `room` on no message yet.
fn put(r: &Rig, room: &str) -> String {
    let id = uuid::Uuid::new_v4().to_string();
    uploads::append(&root(r, room), &id, "a.txt", 0, b"x", true, Uploader::Owner).unwrap();
    id
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_launch_names_only_the_folders_every_person_of_the_turn_may_read() {
    let (r, room, _, joined) = rig().await;
    // The newest join of the turn: a line before it is not one everybody there was shown.
    let floor = joined + 1;
    let upto = floor + 1;
    let (older, shown, last, later, unstamped, loose) =
        (put(&r, &room), put(&r, &room), put(&r, &room), put(&r, &room), put(&r, &room), put(&r, &room));
    owner_message(&r, &room, &[&older], floor - 1);
    // An app may name an id in capitals; the folder is lowercase.
    owner_message(&r, &room, &[&shown.to_uppercase()], floor);
    // In a thread of the room, and attached twice.
    let thread = Lane { chat: room.clone(), thread: Some("root".into()) };
    let data = json!({"text": "t", "attachments": [{"id": last, "name": "a.txt"}, {"id": last, "name": "a.txt"}]});
    r.hub.store.insert_entry_from_gen(&thread, EntryKind::Agent, 2, &data, 2, upto).unwrap();
    owner_message(&r, &room, &[&later], upto + 1);
    let data = json!({"text": "t", "attachments": [{"id": unstamped, "name": "a.txt"}]});
    r.hub.add_entry(&Lane::main(&room), EntryKind::User, 1, &data).unwrap();
    let other = room_of(&r, "Other");
    let elsewhere = put(&r, &other);
    owner_message(&r, &other, &[&elsewhere], floor);
    // Named on a message with no folder, or with no UUID: nothing to open.
    owner_message(&r, &room, &[&uuid::Uuid::new_v4().to_string(), "..", "."], floor);

    let folder = |id: &str| root(&r, &room).join(id);
    assert_eq!(launch_folders(&r, &room, floor, upto), vec![folder(&last), folder(&shown)], "newest first; {loose}");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_launch_names_no_link_at_most_the_newest_folders_and_nothing_without_a_room_basis() {
    let (r, room, _, joined) = rig().await;
    let ids: Vec<String> = (0..=hq::ROOM_FILES_MAX).map(|_| put(&r, &room)).collect();
    for id in &ids {
        owner_message(&r, &room, &[id], joined);
    }
    #[cfg(unix)]
    {
        let link = uuid::Uuid::new_v4().to_string();
        std::os::unix::fs::symlink(root(&r, &room).join(&ids[0]), root(&r, &room).join(&link)).unwrap();
        owner_message(&r, &room, &[&link], joined);
    }
    let named = launch_folders(&r, &room, joined, joined);
    let want: Vec<_> = ids.iter().rev().take(hq::ROOM_FILES_MAX).map(|id| root(&r, &room).join(id)).collect();
    assert_eq!(named, want);

    assert!(hq::room_files(&r.hub.store, None, "house").is_empty(), "no basis");
    let owner_level = RoomBasis::of(&room, vec![], joined, &[]);
    assert!(hq::room_files(&r.hub.store, Some(&owner_level), "house").is_empty(), "nobody in the room");
    // The basis the turn itself reads.
    let basis = RoomBasis::read(&r.hub.store, &room);
    assert_eq!(hq::room_files(&r.hub.store, Some(&basis), "house"), want);

    // The oldest file's message is held from `coder`: it is not named to it as too old either.
    let lines = r.hub.store.messages_after(&Lane::main(&room), 0, 1000).unwrap();
    let mut oldest = lines.into_iter().find(|e| e.data["attachments"][0]["id"] == ids[0].as_str()).unwrap();
    oldest.data["heldFor"] = json!(["coder"]);
    r.hub.set_entry(&oldest.id, &oldest.data);
    assert_eq!(hq::split_room_files(&r.hub.store, Some(&basis), "coder").too_old, [] as [std::path::PathBuf; 0]);
    assert_eq!(hq::split_room_files(&r.hub.store, Some(&basis), "house").too_old, vec![root(&r, &room).join(&ids[0])]);
}

/// A message in `lane` with the attachments `ids` and no gen, as a 1:1's entries are.
fn chat_message(r: &Rig, lane: &Lane, kind: EntryKind, ids: &[&str]) {
    let files: Vec<Value> = ids.iter().map(|id| json!({"id": id, "name": "a.txt", "size": 1})).collect();
    r.hub.add_entry(lane, kind, 1, &json!({"text": "t", "attachments": files})).unwrap();
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_launch_in_a_persons_own_chat_names_only_what_was_attached_to_their_messages_there() {
    let (r, room, phone, _) = rig().await;
    let started = call(&r, &phone, "startChat", json!({"agent": "house"})).await.unwrap();
    let chat = started["bot"]["id"].as_str().unwrap().to_owned();
    let main = Lane::main(&chat);
    let thread = Lane { chat: chat.clone(), thread: Some("root".into()) };
    let folder = |id: &str| root(&r, &chat).join(id);

    let (first, threaded, loose, gone, agents) =
        (put(&r, &chat), put(&r, &chat), put(&r, &chat), put(&r, &chat), put(&r, &chat));
    // An app may name an id in capitals; the folder is lowercase.
    chat_message(&r, &main, EntryKind::User, &[&first.to_uppercase()]);
    chat_message(&r, &main, EntryKind::User, &[&gone]);
    std::fs::remove_dir_all(folder(&gone)).unwrap();
    chat_message(&r, &main, EntryKind::Agent, &[&agents]);
    // In a thread, and attached twice.
    chat_message(&r, &thread, EntryKind::User, &[&threaded, &threaded]);
    #[cfg(unix)]
    {
        let link = uuid::Uuid::new_v4().to_string();
        std::os::unix::fs::symlink(folder(&first), folder(&link)).unwrap();
        chat_message(&r, &main, EntryKind::User, &[&link]);
    }
    // The owner's chat and a group room.
    let owners = r.owner_bot("house");
    for other in [&owners, &room] {
        let id = put(&r, other);
        chat_message(&r, &Lane::main(other), EntryKind::User, &[&id]);
    }
    // Another person's chat with the same agent.
    let cfg = json!({"id": "", "name": "house", "backend": "claude", "cwd": r.dir.to_string_lossy(),
        "hqAgent": "house", "person": "ann"});
    let anns = r.hub.create_bot(serde_json::from_value(cfg).unwrap()).unwrap()["id"].as_str().unwrap().to_owned();
    let id = put(&r, &anns);
    chat_message(&r, &Lane::main(&anns), EntryKind::User, &[&id]);

    let named = hq::chat_files(&r.hub.store, &chat, "sam");
    assert_eq!(named, vec![folder(&threaded), folder(&first)], "newest first; {loose} is on no message");
    assert!(hq::chat_files(&r.hub.store, &chat, "ann").is_empty(), "not her chat");
    assert!(hq::chat_files(&r.hub.store, &anns, "sam").is_empty(), "not their chat");
    assert!(hq::chat_files(&r.hub.store, &owners, "sam").is_empty(), "the owner's chat");
    assert!(hq::chat_files(&r.hub.store, &room, "sam").is_empty(), "a group room");
    // A bot guest of Sam's with a chat of its own with the same agent and a file posted there.
    #[cfg(unix)]
    {
        let bot = super::roles_props::bot_guest("rex", "bot-rex", Some("sam".into()));
        r.hub.store.put_bot_guest(&bot).unwrap();
        let cfg = json!({"id": "", "name": "house", "backend": "claude", "cwd": r.dir.to_string_lossy(),
            "hqAgent": "house", "person": "bot-rex"});
        let made = r.hub.create_bot(serde_json::from_value(cfg).unwrap()).unwrap();
        let bots = made["id"].as_str().unwrap().to_owned();
        let id = put(&r, &bots);
        chat_message(&r, &Lane::main(&bots), EntryKind::User, &[&id]);
        assert!(hq::chat_files(&r.hub.store, &bots, "bot-rex").is_empty(), "a bot guest gets none");
        assert!(hq::chat_files(&r.hub.store, &chat, "bot-rex").is_empty(), "nor its owner's chat's files");
        assert!(hq::split_chat_files(&r.hub.store, &bots, "bot-rex").too_old.is_empty(), "so no note either");
    }
    r.hub.delete_bot(&chat).unwrap();
    assert!(hq::chat_files(&r.hub.store, &chat, "sam").is_empty(), "a deleted chat");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_newest_files_of_a_persons_own_chat_are_the_ones_named() {
    let (r, _, phone, _) = rig().await;
    let started = call(&r, &phone, "startChat", json!({"agent": "house"})).await.unwrap();
    let chat = started["bot"]["id"].as_str().unwrap().to_owned();
    let main = Lane::main(&chat);
    let ids: Vec<String> = (0..=hq::ROOM_FILES_MAX).map(|_| put(&r, &chat)).collect();
    for id in &ids {
        chat_message(&r, &main, EntryKind::User, &[id]);
    }
    let named = hq::chat_files(&r.hub.store, &chat, "sam");
    let want: Vec<_> = ids.iter().rev().take(hq::ROOM_FILES_MAX).map(|id| root(&r, &chat).join(id)).collect();
    assert_eq!(named, want, "the file just sent is named, the oldest is not");
    let left = hq::split_chat_files(&r.hub.store, &chat, "sam").too_old;
    assert_eq!(left, vec![root(&r, &chat).join(&ids[0])]);
}

/// `agent`'s file message in `room`, as `send_file` leaves it, stamped `origin` (never when `None`): the entry and the file.
fn agent_file(r: &Rig, room: &str, agent: &str, origin: Option<i64>, last: bool) -> (Entry, String) {
    let id = uuid::Uuid::new_v4().to_string();
    let folder = crate::chat::files::root(room);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(&id), b"drawn").unwrap();
    let meta = json!({"id": id, "name": "art.png", "size": 5, "sha256": "abc", "path": "/private/art.png"});
    let data = json!({"text": "art.png (5 bytes)", "author": agent, "final": last, "files": [meta]});
    let lane = Lane::main(room);
    let entry = match origin {
        Some(origin) => r.hub.store.insert_entry_from_gen(&lane, EntryKind::Agent, 1, &data, 1, origin).unwrap(),
        None => r.hub.add_entry(&lane, EntryKind::Agent, 1, &data).unwrap(),
    };
    (entry, id)
}

async fn read_file(r: &Rig, who: &Caller, entry: &str, file: &str) -> anyhow::Result<Vec<u8>> {
    let v = call(r, who, "readFile", json!({"entryId": entry, "fileId": file, "offset": 0})).await?;
    Ok(base64::engine::general_purpose::STANDARD.decode(v["data"].as_str().unwrap())?)
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_agents_room_file_opens_for_the_owner_and_for_a_person_only_while_its_message_is_shown_to_them() {
    let (r, room, phone, joined) = rig().await;
    let house = r.owner_bot("house");
    let (seen, id) = agent_file(&r, &room, &house, Some(joined), true);
    assert_eq!(read_file(&r, &Caller::Local, &seen.id, &id).await.unwrap(), b"drawn");
    assert_eq!(read_file(&r, &phone, &seen.id, &id).await.unwrap(), b"drawn");
    // Their copy names the file in four fields and no path.
    let v = call(&r, &phone, "history", json!({"botId": room})).await.unwrap();
    let four = json!([{"id": id, "name": "art.png", "size": 5, "sha256": "abc"}]);
    assert_eq!(v["entries"][0]["data"]["files"], four, "{v}");

    let (before, before_id) = agent_file(&r, &room, &house, Some(joined - 1), true);
    let (unstamped, unstamped_id) = agent_file(&r, &room, &house, None, true);
    let (open_ended, open_id) = agent_file(&r, &room, &house, Some(joined), false);
    let other = room_of(&r, "Other");
    let (elsewhere, elsewhere_id) = agent_file(&r, &other, &house, Some(joined), true);
    let unlisted = uuid::Uuid::new_v4().to_string();
    std::fs::write(crate::chat::files::root(&room).join(&unlisted), b"page!").unwrap();
    let meta = json!({"id": unlisted, "name": "page.html", "size": 5, "sha256": "x"});
    let post = crate::feed::PostWrite {
        fold: crate::feed::Fold::Tool { fold: Some("p".into()) },
        agent: "house".into(),
        kind: "page".into(),
        title: "t".into(),
        line: String::new(),
        attachment: Some(json!({"type": "page", "version": "v", "file": meta, "shot": null})),
        source: crate::feed::PostSource { chat: room.clone(), thread: None, entry: Some(seen.id.clone()) },
        by: crate::feed::By::Agent,
        fact_at: 1,
        fact_id: "p".into(),
        basis: None,
        until: None,
    };
    r.hub.store.put_post(&post).unwrap().unwrap();
    assert_eq!(read_file(&r, &Caller::Local, &seen.id, &unlisted).await.unwrap(), b"page!", "the owner's Feed");

    let mut words = vec![];
    for (what, entry, file) in [
        ("before the join", before.id.as_str(), before_id.as_str()),
        ("never stamped", &unstamped.id, &unstamped_id),
        ("not final", &open_ended.id, &open_id),
        ("another room", &elsewhere.id, &elsewhere_id),
        ("unlisted", &seen.id, &before_id),
        ("a page post's file", &seen.id, &unlisted),
        ("no such message", "nope", &id),
    ] {
        let e = read_file(&r, &phone, entry, file).await.expect_err(what);
        assert!(denied(&e), "{what}: {e}");
        words.push(e.to_string());
    }
    // The owner sees every stamp, but not a message still being written or a file it does not list.
    assert!(read_file(&r, &Caller::Local, &before.id, &before_id).await.is_ok());
    assert!(read_file(&r, &Caller::Local, &unstamped.id, &unstamped_id).await.is_ok());
    assert!(read_file(&r, &Caller::Local, &open_ended.id, &open_id).await.is_err());
    assert!(read_file(&r, &Caller::Local, &seen.id, &before_id).await.is_err());

    call(&r, &Caller::Local, "revokePerson", json!({"personId": "sam"})).await.unwrap();
    assert!(read_file(&r, &phone, &seen.id, &id).await.is_err(), "revoked");
    call(&r, &Caller::Local, "unrevokePerson", json!({"personId": "sam"})).await.unwrap();
    assert!(read_file(&r, &phone, &seen.id, &id).await.is_ok());
    call(&r, &phone, "leaveRoom", json!({"room": room})).await.unwrap();
    words.push(read_file(&r, &phone, &seen.id, &id).await.expect_err("left").to_string());
    // Back in: only what comes after.
    call(&r, &Caller::Local, "addRoomPerson", json!({"room": room, "person": "sam"})).await.unwrap();
    words.push(read_file(&r, &phone, &seen.id, &id).await.expect_err("from the stay before").to_string());
    assert!(words.iter().all(|w| w == &words[0]), "{words:?}");

    r.hub.delete_bot(&room).unwrap();
    assert!(read_file(&r, &Caller::Local, &seen.id, &id).await.is_err(), "a deleted room");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_room_file_still_opens_after_the_agent_that_sent_it_is_deleted() {
    let (r, _, phone, _) = rig().await;
    let (house, money) = (r.owner_bot("house"), r.owner_bot("money"));
    let both = json!({"personId": "sam", "agents": {"house": "member", "money": "member"}});
    call(&r, &Caller::Local, "setPersonAccess", both).await.unwrap();
    let cfg = json!({"id": "", "kind": "group", "name": "Two", "members": [house, money]});
    let room = r.hub.create_bot(serde_json::from_value(cfg).unwrap()).unwrap()["id"].as_str().unwrap().to_owned();
    let v = call(&r, &Caller::Local, "addRoomPerson", json!({"room": room, "person": "sam"})).await.unwrap();
    let (entry, id) = agent_file(&r, &room, &money, v["gen"].as_i64(), true);
    r.hub.delete_bot(&money).unwrap();
    assert_eq!(read_file(&r, &Caller::Local, &entry.id, &id).await.unwrap(), b"drawn");
    assert_eq!(read_file(&r, &phone, &entry.id, &id).await.unwrap(), b"drawn");
}

/// `agent`'s file message in a lane of a room as `send_file` leaves it there, each file in a folder of its own, stamped
/// `origin` (never when `None`): the entry and the folders, in the order listed.
fn sent(
    r: &Rig,
    lane: &Lane,
    agent: &str,
    origin: Option<i64>,
    last: bool,
    count: usize,
) -> (Entry, Vec<std::path::PathBuf>) {
    let root = crate::chat::files::root(&lane.chat);
    let (mut metas, mut folders) = (vec![], vec![]);
    for _ in 0..count {
        let id = uuid::Uuid::new_v4().to_string();
        std::fs::create_dir_all(root.join(&id)).unwrap();
        std::fs::write(root.join(&id).join("art.png"), b"drawn").unwrap();
        metas.push(json!({"id": id, "name": "art.png", "size": 5, "sha256": "abc"}));
        folders.push(root.join(id));
    }
    let data = json!({"text": "art.png (5 bytes)", "author": agent, "final": last, "files": metas});
    let entry = match origin {
        Some(origin) => r.hub.store.insert_entry_from_gen(lane, EntryKind::Agent, 1, &data, 1, origin).unwrap(),
        None => r.hub.add_entry(lane, EntryKind::Agent, 1, &data).unwrap(),
    };
    (entry, folders)
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_launch_names_the_agent_files_every_person_of_the_turn_may_read_and_no_other() {
    let (r, room, phone, joined) = rig().await;
    let house = r.owner_bot("house");
    let main = Lane::main(&room);
    let thread = Lane { chat: room.clone(), thread: Some("root".into()) };
    let floor = joined + 1;
    let upto = floor + 1;

    let (first, one) = sent(&r, &main, &house, Some(floor), true, 1);
    let uploaded = put(&r, &room);
    owner_message(&r, &room, &[&uploaded], floor);
    let (_, threaded) = sent(&r, &thread, &house, Some(upto), true, 1);
    let (_, older) = sent(&r, &main, &house, Some(floor - 1), true, 1);
    let (_, later) = sent(&r, &main, &house, Some(upto + 1), true, 1);
    let (_, unstamped) = sent(&r, &main, &house, None, true, 1);
    let (_, open_ended) = sent(&r, &main, &house, Some(floor), false, 1);
    let other = room_of(&r, "Other");
    let (_, elsewhere) = sent(&r, &Lane::main(&other), &house, Some(floor), true, 1);
    // In the room's folder and on no message's list (a page post's file, say), and a flat one that is listed.
    let loose = crate::chat::files::root(&room).join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&loose).unwrap();
    agent_file(&r, &room, &house, Some(floor), true);

    let want = vec![threaded[0].clone(), root(&r, &room).join(&uploaded), one[0].clone()];
    let named = launch_folders(&r, &room, floor, upto);
    assert_eq!(named, want, "newest first");
    for closed in [&older[0], &later[0], &unstamped[0], &open_ended[0], &elsewhere[0], &loose] {
        assert!(!named.contains(closed), "{}", closed.display());
    }

    // The sender is gone: the file is the room's.
    r.hub.delete_bot(&house).unwrap();
    assert_eq!(launch_folders(&r, &room, floor, upto), want);
    assert_eq!(
        read_file(&r, &Caller::Local, &first.id, first.data["files"][0]["id"].as_str().unwrap()).await.unwrap(),
        b"drawn"
    );
    drop(phone);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn uploads_and_agent_files_share_one_limit_and_a_held_agent_file_stays_closed() {
    let (r, room, _, joined) = rig().await;
    let main = Lane::main(&room);
    let house = r.owner_bot("house");
    let uploaded = put(&r, &room);
    owner_message(&r, &room, &[&uploaded], joined);
    let (held, kept) = sent(&r, &main, &house, Some(joined), true, 1);
    let mut newer = vec![];
    for _ in 0..hq::ROOM_FILES_MAX / 10 {
        newer.extend(sent(&r, &main, &house, Some(joined), true, 10).1);
    }
    let basis = RoomBasis::read(&r.hub.store, &room);
    let split = hq::split_room_files(&r.hub.store, Some(&basis), "house");
    assert_eq!(split.open.len(), hq::ROOM_FILES_MAX);
    assert!(newer.iter().all(|f| split.open.contains(f)));
    assert_eq!(split.too_old, vec![kept[0].clone(), root(&r, &room).join(&uploaded)], "newest first");

    let mut held = held;
    held.data["heldFor"] = json!(["coder"]);
    r.hub.set_entry(&held.id, &held.data);
    let split = hq::split_room_files(&r.hub.store, Some(&basis), "coder");
    assert_eq!(split.too_old, vec![root(&r, &room).join(&uploaded)], "held from coder: not even named as too old");
}

/// A room person's run has the key of a room actor; whatever its tool server asks for, only files pass.
#[tokio::test]
async fn a_room_actor_is_refused_the_call_and_the_key_request() {
    let (r, room, _, joined) = rig().await;
    let house = r.owner_bot("house");
    let actor = crate::agent::bot::actor_key_as(
        &house,
        &Lane::main(&room),
        Some(&crate::chat::room_turn::room_person_id(&room, joined)),
    );
    for name in ["call_person", "request_secret"] {
        let b = json!({"botId": house, "actor": actor, "name": name, "arguments": {"reason": "hi", "service": "x", "purpose": "y"}});
        let e = call(&r, &Caller::Local, "chatCall", b).await.expect_err(name);
        assert!(format!("{e:#}").contains("only send_file"), "{e:#}");
    }
}
