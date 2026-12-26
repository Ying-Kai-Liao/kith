//! Removing a person, against a real kith-auth in a temp folder: what the host holds goes even when kith-auth refuses.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::Caller;
use super::dispatch;
use super::rig::Rig;
use crate::remote::members::{self, Listed};
use crate::store::now_ms;
use futures::StreamExt;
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
    assert!(r.hub.store.invites().unwrap().iter().all(|i| !i.open(now_ms())));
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
async fn an_address_sent_to_create_invite_is_ignored_and_a_nameless_invite_makes_a_guest() {
    let r = Rig::new().await;
    let agents = json!({"house": "member"});
    // An address, even a bad one, is ignored: the cloud gets no hash.
    let made =
        call(&r, "createInvite", json!({"name": "Ben", "agents": agents, "address": "not an address"})).await.unwrap();
    let id = made["inviteId"].as_str().unwrap();
    let posts = r.fake.posts.lock().unwrap().clone();
    let (_, body) = posts.iter().find(|(p, _)| p.contains("invites")).unwrap();
    assert!(body.get("addrHash").is_none(), "no address, no hash: {body}");
    assert!(r.hub.store.invite(id).unwrap().expires_at - now_ms() > 6 * 24 * 3600 * 1000, "an invite lasts 7 days");
    // No name: the person is guest-<6 hex>, named when the membership lands.
    let nameless = call(&r, "createInvite", json!({"agents": agents})).await.unwrap();
    let person = nameless["personId"].as_str().unwrap();
    assert!(person.starts_with("guest-") && person.len() == "guest-".len() + 6, "{person}");
    assert_eq!(r.hub.store.person(person).unwrap().name, person);
    assert!(r.hub.store.invite_bound(nameless["inviteId"].as_str().unwrap()).for_user.is_none(), "still a bearer link");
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

/// Starts `createInvite` with the cloud's invite post held; returns the task, once the post has arrived, and the release.
async fn invite_held(
    r: &Rig,
    b: Value,
) -> (tokio::task::JoinHandle<anyhow::Result<Value>>, std::sync::Arc<tokio::sync::Notify>) {
    let (arrived, release) =
        (std::sync::Arc::new(tokio::sync::Notify::new()), std::sync::Arc::new(tokio::sync::Notify::new()));
    *r.fake.stall_invites.lock().unwrap() = Some((arrived.clone(), release.clone()));
    let hub = r.hub.clone();
    let task = tokio::spawn(async move { dispatch(&hub, &Caller::Local, "createInvite", b).await });
    tokio::time::timeout(std::time::Duration::from_secs(20), arrived.notified()).await.expect("the post arrived");
    (task, release)
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_refused_invite_post_puts_back_the_person_grants_and_invite() {
    let r = Rig::new().await;
    r.fake.refuse_invites.store(true, std::sync::atomic::Ordering::Relaxed);
    let e = call(&r, "createInvite", json!({"name": "Ben", "agents": {"house": "member"}})).await.unwrap_err();
    assert!(format!("{e:#}").contains("didn't take the invite"), "{e:#}");
    assert!(r.hub.store.invites().unwrap().is_empty(), "no invite row");
    assert!(r.hub.store.people().unwrap().is_empty(), "no person");
    assert!(!r.allowed("ben", "house"), "no grant");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_auth_write_completes_while_an_invites_cloud_post_is_held() {
    let r = Rig::new().await;
    let (task, release) = invite_held(&r, json!({"name": "Ben", "agents": {"house": "member"}})).await;
    let other = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        call(&r, "setPersonAccess", json!({"personId": "ben", "agents": {"house": "member", "money": "member"}})),
    )
    .await
    .expect("not stalled behind the invite's cloud post");
    other.unwrap();
    release.notify_one();
    let out = task.await.unwrap().unwrap();
    *r.fake.stall_invites.lock().unwrap() = None;
    assert_eq!(out["personId"], "ben");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_revoke_during_the_invite_post_leaves_no_live_invite() {
    let r = Rig::new().await;
    let (task, release) = invite_held(&r, json!({"name": "Ben", "agents": {"house": "member"}})).await;
    let id = r.hub.store.invites().unwrap().remove(0).invite_id;
    call(&r, "revokeInvite", json!({"inviteId": id})).await.unwrap();
    release.notify_one();
    let e = task.await.unwrap().unwrap_err();
    *r.fake.stall_invites.lock().unwrap() = None;
    assert!(format!("{e:#}").contains("Try again in a moment"), "{e:#}");
    assert!(r.hub.store.invites().unwrap().iter().all(|i| !i.open(now_ms())), "no open invite");
    let posts = r.fake.posts.lock().unwrap().clone();
    assert!(posts.iter().filter(|(p, _)| p.contains(&id)).count() >= 1, "the cloud's copy was revoked");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn removing_the_person_during_the_invite_post_leaves_no_live_invite() {
    let r = Rig::new().await;
    let (task, release) = invite_held(&r, json!({"name": "Ben", "agents": {"house": "member"}})).await;
    call(&r, "revokePerson", json!({"personId": "ben"})).await.unwrap();
    release.notify_one();
    let e = task.await.unwrap().unwrap_err();
    *r.fake.stall_invites.lock().unwrap() = None;
    assert!(format!("{e:#}").contains("Try again in a moment"), "{e:#}");
    assert!(r.hub.store.invites().unwrap().iter().all(|i| !i.open(now_ms())), "no open invite");
    assert!(!r.allowed("ben", "house"));
}

/// S7: invite A's undo runs after invite B for the same person came to rely on what A made (B found the grant already
/// there, so B's own undo would not list it). A's undo keeps B's grant and the person.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_failed_invites_undo_keeps_what_another_live_invite_relies_on() {
    let r = Rig::new().await;
    let (a, release) = invite_held(&r, json!({"name": "Ben", "agents": {"house": "member"}})).await;
    // A waits on the cloud with the auth lock let go; B goes through meanwhile.
    *r.fake.stall_invites.lock().unwrap() = None;
    let b = call(&r, "createInvite", json!({"personId": "ben", "agents": {"house": "member"}})).await.unwrap();
    r.fake.refuse_invites.store(true, std::sync::atomic::Ordering::Relaxed);
    release.notify_one();
    let e = a.await.unwrap().unwrap_err();
    assert!(format!("{e:#}").contains("didn't take the invite"), "{e:#}");
    assert!(r.hub.store.invite(b["inviteId"].as_str().unwrap()).unwrap().open(now_ms()), "B is still open");
    assert!(r.allowed("ben", "house"), "B's role was kept");
    assert!(r.hub.store.person("ben").is_some(), "B's person was kept");
}

/// S7: a used invite's row keeps the agents it offered after the owner takes one away, so it must not keep a grant that
/// a later, failed invite made fresh.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_failed_invites_undo_does_not_keep_a_grant_only_a_used_invite_once_offered() {
    let r = Rig::new().await;
    let u = call(&r, "createInvite", json!({"name": "Ben", "agents": {"house": "member"}})).await.unwrap();
    assert!(r.hub.store.use_invite(u["inviteId"].as_str().unwrap(), now_ms()).unwrap());
    call(&r, "setPersonAccess", json!({"personId": "ben", "agents": {"money": "member"}})).await.unwrap();
    assert!(!r.allowed("ben", "house"), "the owner took house away");
    r.fake.refuse_invites.store(true, std::sync::atomic::Ordering::Relaxed);
    let e = call(&r, "createInvite", json!({"personId": "ben", "agents": {"house": "member"}})).await.unwrap_err();
    assert!(format!("{e:#}").contains("didn't take the invite"), "{e:#}");
    assert!(!r.allowed("ben", "house"), "the failed invite's fresh grant was undone");
    assert!(r.allowed("ben", "money"), "access the owner set stays");
    assert!(r.hub.store.person("ben").is_some(), "the person with a used invite stays");
}

/// S7: kith-auth already holds a held invite's grant, so a refresh during the cloud post copies it into the mirror. The
/// failed invite's undo must not read that copy as the owner's grant: it removes it and brings the mirror back in step.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_failed_invites_undo_removes_its_grant_a_mid_post_mirror_refresh_copied() {
    let r = Rig::new().await;
    r.auth(&["person", "sam"]);
    r.auth(&["member", "house", "sam"]);
    r.hub.store.put_person("sam", "Sam").unwrap();
    let sam = r.device("sam-phone", Some("sam"));
    let (a, release) = invite_held(&r, json!({"name": "Ben", "agents": {"house": "member"}})).await;
    members::refresh_mirror(&r.hub).await;
    assert!(
        r.hub.store.person("ben").is_some_and(|p| p.agents.contains_key("house")),
        "the refresh mirrored the pending grant"
    );
    // A change of somebody else that only the undo's mirror gets to see.
    r.auth(&["member", "house", "sam", "--rm"]);
    let heard = super::events_stream(&r.hub, 0, None, &sam).unwrap();
    r.fake.refuse_invites.store(true, std::sync::atomic::Ordering::Relaxed);
    release.notify_one();
    let e = a.await.unwrap().unwrap_err();
    assert!(format!("{e:#}").contains("didn't take the invite"), "{e:#}");
    assert!(!r.allowed("ben", "house"), "the failed invite's grant was removed");
    assert!(r.hub.store.person("ben").is_none_or(|p| !p.agents.contains_key("house")), "the mirror no longer lists it");
    let quiet = tokio::time::sleep(std::time::Duration::from_millis(300));
    let heard: Vec<Value> = Box::pin(heard).take_until(quiet).collect().await;
    assert_eq!(heard.iter().filter(|v| v["type"] == "resync").count(), 1, "the undo told sam");
}
