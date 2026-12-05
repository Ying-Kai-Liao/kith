//! Removing a person, against a real kith-auth in a temp folder: what the host holds goes even when kith-auth refuses.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::Caller;
use super::dispatch;
use super::rig::Rig;
use crate::remote::members::{self, Listed};
use serde_json::{Value, json};

async fn call(r: &Rig, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, &Caller::Local, method, b).await
}

async fn joined(r: &Rig) {
    let made = call(r, "createInvite", json!({"name": "Sam", "agents": {"house": "member", "money": "member"}}))
        .await
        .unwrap();
    let listed = [Listed {
        membership_id: "mem_sam".into(),
        user_id: "user_sam".into(),
        invite_id: made["inviteId"].as_str().unwrap().to_owned(),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
    // A second, still open invite for the same person.
    call(r, "createInvite", json!({"personId": "sam", "agents": {"house": "member"}})).await.unwrap();
}

fn lose_agent_folder(r: &Rig, agent: &str) {
    std::fs::remove_dir_all(r.dir.join("home").join("agents").join(agent)).unwrap();
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn revoking_a_person_whose_agent_folder_is_gone_still_removes_their_devices_and_invites() {
    let r = Rig::new().await;
    joined(&r).await;
    let _phone = r.device("sam-phone", Some("sam"));
    lose_agent_folder(&r, "house");

    let out = call(&r, "revokePerson", json!({"personId": "sam"})).await.unwrap();
    assert_eq!(out["revoked"], true);
    assert!(r.hub.store.devices_of("sam").unwrap().is_empty());
    assert_eq!(r.hub.store.memberships().unwrap(), []);
    assert!(r.hub.store.invites().unwrap().iter().all(|i| !i.open(crate::store::now_ms())));
    assert!(!r.allowed("sam", "money"), "revoked in kith-auth, rows or not");
    // Twice is fine.
    assert_eq!(call(&r, "revokePerson", json!({"personId": "sam"})).await.unwrap()["revoked"], true);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn changing_access_survives_a_lost_agent_folder() {
    let r = Rig::new().await;
    joined(&r).await;
    lose_agent_folder(&r, "house");
    let out = call(&r, "setPersonAccess", json!({"personId": "sam", "agents": {"money": "member"}})).await.unwrap();
    // Taking access away needs no folder: house goes, and a recreated folder would not bring it back.
    assert_eq!(out["person"]["agents"], json!({"money": "member"}));
    assert!(
        out["warnings"].as_array().is_none_or(|w| w.iter().all(|w| !w.as_str().unwrap().contains("house"))),
        "{out}"
    );
    assert!(!r.allowed("sam", "house"));
    assert!(r.allowed("sam", "money"));
}

/// An agent rename folds a fresh bot into the older one of the same principal: no lookup of a bot by its agent finds the
/// folded one, whichever of the two is older.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_bot_folded_by_an_agent_rename_is_never_the_chat_of_its_agent() {
    let r = Rig::new().await;
    let save = |id: &str, person: Option<&str>, folded: bool, at: i64| {
        let mut v = json!({"id": id, "name": "house", "backend": "claude", "cwd": r.dir, "hqAgent": "house",
            "createdAt": at, "tasks": false});
        if let Some(p) = person {
            v["person"] = p.into();
        }
        if folded {
            v["mergedInto"] = "o-live".into();
            v["hidden"] = true.into();
        }
        r.hub.store.save_bot(&serde_json::from_value(v).unwrap()).unwrap();
    };
    // Folded bots sort first on purpose: a scan that forgot the mark would take them.
    save("a-folded-owner", None, true, 1);
    save("o-live", None, false, 2);
    save("a-folded-sam", Some("sam"), true, 1);
    save("s-live", Some("sam"), false, 2);

    assert_eq!(super::people::chat_with(&r.hub, "sam", "house").await.unwrap()["id"], "s-live");
    assert_eq!(crate::calls::chat_of(&r.hub, "house", None).as_deref(), Some("o-live"));
    assert_eq!(crate::calls::chat_of(&r.hub, "house", Some("sam")).as_deref(), Some("s-live"));
    assert_eq!(crate::cards::chat_for(&r.hub, "", "house").id, "o-live");
    assert_eq!(crate::cards::chat_for(&r.hub, "sam", "house").id, "s-live");
    // With only the folded one of a person, a new chat is made: it is never handed back.
    r.hub.store.delete_bot("s-live").unwrap();
    let made = super::people::chat_with(&r.hub, "sam", "house").await.unwrap();
    assert_ne!(made["id"], "a-folded-sam");
    assert_ne!(made["id"], "s-live");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_invite_address_is_kept_on_the_mac_and_the_cloud_gets_only_its_hash() {
    let r = Rig::new().await;
    let agents = json!({"house": "member"});
    let e = call(&r, "createInvite", json!({"name": "Ben", "agents": agents, "address": "not an address"}))
        .await
        .unwrap_err();
    assert!(format!("{e:#}").contains("email address or a phone number"), "{e:#}");
    assert!(r.hub.store.invites().unwrap().is_empty(), "a refused address makes nothing");

    let made = call(&r, "createInvite", json!({"name": "Ben", "agents": agents, "address": "  Ben@Example.COM "}))
        .await
        .unwrap();
    let id = made["inviteId"].as_str().unwrap();
    assert_eq!(r.hub.store.invite_address(id), Some(("email".into(), "ben@example.com".into())));
    let posts = r.fake.posts.lock().unwrap().clone();
    let (_, body) = posts.iter().find(|(p, _)| p.contains("invites")).unwrap();
    assert_eq!(body["addrHash"], "0008ced2ecd13885fefab39b7ef1850756999b952f912e5910754b026cc8cf51");
    assert!(!body.to_string().contains("example.com"), "the plain address never leaves: {body}");

    let phone =
        call(&r, "createInvite", json!({"name": "Cy", "agents": agents, "address": "+61 412 345 678"})).await.unwrap();
    assert_eq!(
        r.hub.store.invite_address(phone["inviteId"].as_str().unwrap()),
        Some(("phone".into(), "+61412345678".into()))
    );

    let old = call(&r, "createInvite", json!({"name": "Di", "agents": agents})).await.unwrap();
    assert_eq!(r.hub.store.invite_address(old["inviteId"].as_str().unwrap()), None);
    let posts = r.fake.posts.lock().unwrap().clone();
    assert!(posts.last().unwrap().1.get("addrHash").is_none(), "no address, no hash");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_invite_posts_a_preview_only_its_link_opens_and_the_note_stays_out_of_the_clear() {
    let r = Rig::new().await;
    let agents = json!({"house": "member"});
    let e = call(&r, "createInvite", json!({"name": "Ben", "agents": agents, "note": "a\nb"})).await.unwrap_err();
    assert!(format!("{e:#}").contains("control characters"), "{e:#}");
    assert!(r.hub.store.invites().unwrap().is_empty(), "a refused note makes nothing");

    let made =
        call(&r, "createInvite", json!({"name": "Ben", "agents": agents, "note": "  Come and see  "})).await.unwrap();
    let id = made["inviteId"].as_str().unwrap();
    let token = made["appLink"].as_str().unwrap().rsplit("&t=").next().unwrap();
    let posts = r.fake.posts.lock().unwrap().clone();
    let (_, body) = posts.iter().find(|(p, _)| p.contains("invites")).unwrap();
    assert!(!body.to_string().contains("Come and see"), "no plaintext note in the post: {body}");
    let sealed: kith_wire::cloud::InviteSealed = serde_json::from_value(body["preview"].clone()).unwrap();
    let cid = r.hub.identity.computer_id();
    assert!(super::invite_preview::open("wrong", id, &cid, &sealed).is_none());
    let plain = super::invite_preview::open(token, id, &cid, &sealed).expect("the link's token opens it");
    let got: kith_wire::cloud::InvitePreviewContent = serde_json::from_slice(&plain).unwrap();
    assert_eq!(got.v, 1);
    assert_eq!(got.note.as_deref(), Some("Come and see"));
    assert_eq!(got.expires_at, made["expiresAt"].as_i64().unwrap());
    let text = String::from_utf8(plain).unwrap();
    assert!(!text.contains("\"ben\"") && !text.contains(id), "no person id or invite id inside: {text}");
}
