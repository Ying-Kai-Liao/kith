//! What a guest reads when an upload is refused (`upload` through `dispatch`): the limits and names in plain words, and
//! nothing about paths or internals, which stay `Hidden`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::Caller;
use super::dispatch;
use super::rig::Rig;
use super::{Hidden, UserError};
use crate::chat::room_people::FLAG;
use crate::chat::uploads::{self, GUEST_QUOTA, MAX_FILE, Uploader};
use crate::remote::members::{self, Listed};
use base64::Engine as _;
use serde_json::{Value, json};

async fn call(r: &Rig, who: &Caller, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, who, method, b).await
}

/// A room with an invited person (Sam) in it, and Sam's phone.
async fn rig() -> (Rig, String, Caller) {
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
    call(&r, &Caller::Local, "addRoomPerson", json!({"room": room, "person": "sam"})).await.unwrap();
    (r, room, phone)
}

fn room_of(r: &Rig, name: &str) -> String {
    let members = vec![r.owner_bot("house")];
    let cfg = serde_json::from_value(json!({"id": "", "kind": "group", "name": name, "members": members})).unwrap();
    r.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned()
}

fn root(r: &Rig, room: &str) -> std::path::PathBuf {
    uploads::root(&r.hub.store.bot(room).unwrap().unwrap().config)
}

async fn chunk(
    r: &Rig,
    phone: &Caller,
    room: &str,
    id: &str,
    name: &str,
    offset: u64,
    bytes: &[u8],
) -> anyhow::Result<Value> {
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    let b = json!({"botId": room, "uploadId": id, "name": name, "data": data, "offset": offset, "done": true});
    call(r, phone, "upload", b).await
}

/// The text a guest is shown for a refusal, or None when the refusal was hidden.
fn shown(e: &anyhow::Error) -> Option<String> {
    e.downcast_ref::<UserError>().map(|u| u.0.clone())
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_guest_is_told_why_a_file_name_is_refused() {
    let (r, room, phone) = rig().await;
    let long = format!("{}.txt", "a".repeat(200));
    let id = uuid::Uuid::new_v4().to_string();
    let err = chunk(&r, &phone, &room, &id, &long, 0, b"x").await.unwrap_err();
    assert_eq!(
        shown(&err).as_deref(),
        Some("That file's name is too long. Shorten it and send the file again."),
        "{err:#}"
    );
    for name in [".env", ""] {
        let id = uuid::Uuid::new_v4().to_string();
        let err = chunk(&r, &phone, &room, &id, name, 0, b"x").await.unwrap_err();
        assert_eq!(
            shown(&err).as_deref(),
            Some("A file with that name can't be sent here. Rename it and send it again."),
            "{name:?}: {err:#}"
        );
    }
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_guest_is_told_a_file_is_too_big() {
    let (r, room, phone) = rig().await;
    let id = uuid::Uuid::new_v4().to_string();
    let err = chunk(&r, &phone, &room, &id, "a.txt", MAX_FILE, b"x").await.unwrap_err();
    assert_eq!(shown(&err).as_deref(), Some("That file is too big. The most is 100 MB."), "{err:#}");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_guest_is_told_the_upload_limit_is_reached() {
    let (r, room, phone) = rig().await;
    let id = uuid::Uuid::new_v4().to_string();
    chunk(&r, &phone, &room, &id, "big.bin", 0, b"x").await.unwrap();
    // Fill Sam's quota with a sparse file, as if a past upload had kept that much.
    let f = std::fs::OpenOptions::new().write(true).open(root(&r, &room).join(&id).join("big.bin")).unwrap();
    f.set_len(GUEST_QUOTA).unwrap();
    let more = uuid::Uuid::new_v4().to_string();
    let err = chunk(&r, &phone, &room, &more, "a.txt", 0, b"hi").await.unwrap_err();
    assert_eq!(
        shown(&err).as_deref(),
        Some("Upload limit reached: you can keep up to 1024 MB of files here."),
        "{err:#}"
    );
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_guest_is_told_an_upload_is_not_theirs() {
    let (r, room, phone) = rig().await;
    let ann = uuid::Uuid::new_v4().to_string();
    uploads::append(&root(&r, &room), &ann, "t.txt", 0, b"t", true, Uploader::Guest("ann")).unwrap();
    let err = chunk(&r, &phone, &room, &ann, "t.txt", 1, b"x").await.unwrap_err();
    assert_eq!(shown(&err).as_deref(), Some("That file isn't yours to add to."), "{err:#}");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_internal_upload_error_stays_hidden_from_a_guest() {
    let (r, room, phone) = rig().await;
    let id = uuid::Uuid::new_v4().to_string();
    // A chunk past the end of the file is out of order: an internal refusal, not one written for the guest.
    let err = chunk(&r, &phone, &room, &id, "a.txt", 5, b"x").await.unwrap_err();
    assert!(err.is::<Hidden>(), "{err:#}");
    assert!(shown(&err).is_none(), "{err:#}");
}
