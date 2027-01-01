//! A pause survives a change of owner (decisions 2026-12-31 and 2027-01-01): only an undo from the account that made it, or
//! the owner's press on this Mac, gives a paused person back. Real kith-auth, a temp store and a fake cloud.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::Caller;
use super::dispatch;
use super::rig::Rig;
use crate::remote::cloud;
use crate::remote::members::{self, Listed};
use crate::store::Store;
use serde_json::{Value, json};

const KAI: Option<&str> = Some("user_owner");
const SECOND: Option<&str> = Some("user_second");

async fn call(r: &Rig, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, &Caller::Local, method, b).await
}

/// One pull of a cloud that names `owner` and lists `revoked` as the accounts that owner paused. Sam's membership is the
/// first account's, and a pause cuts it there.
async fn pull(r: &Rig, owner: Option<&str>, revoked: &[&str]) {
    let invite = r.hub.store.invites().unwrap().into_iter().find(|i| i.person_id == "sam").map(|i| i.invite_id);
    let member = json!({"membershipId": "mem_sam", "userId": "user_sam", "inviteId": invite});
    r.set_cloud_state(json!({
        "owner": owner.map(|o| json!({"userId": o})), "requests": [], "grants": [], "contacts": [], "revoked": revoked,
        "memberships": if owner == KAI && revoked.is_empty() { json!([member]) } else { json!([]) },
    }));
    cloud::pull(&r.hub, &cloud::url(&r.hub.store).unwrap()).await.unwrap();
}

/// `sam`, with a Kith account and a Telegram link, on a Mac of `user_owner`; not paused.
async fn with_sam() -> Rig {
    let r = Rig::new().await;
    let made = call(&r, "createInvite", json!({"name": "Sam", "agents": {"house": "member"}})).await.unwrap();
    let listed = [Listed {
        membership_id: "mem_sam".into(),
        user_id: "user_sam".into(),
        invite_id: made["inviteId"].as_str().unwrap().to_owned(),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, KAI).await.unwrap();
    r.auth(&["handle", "sam", "telegram", "4242"]);
    assert!(r.allowed("sam", "house"));
    r
}

/// The same, paused from the People page.
async fn paused() -> Rig {
    let r = with_sam().await;
    call(&r, "revokePerson", json!({"personId": "sam"})).await.unwrap();
    pull(&r, KAI, &["user_sam"]).await;
    still_paused(&r, "paused");
    r
}

fn still_paused(r: &Rig, when: &str) {
    assert!(!r.allowed("sam", "house"), "sam reaches an agent: {when}");
    let telegram: Value = serde_json::from_str(&r.auth(&["who", "telegram", "4242"])).unwrap();
    assert_eq!(telegram["revoked"], true, "sam's Telegram link works: {when}");
}

#[tokio::test]
async fn a_paused_person_stays_paused_when_the_owners_account_is_deleted() {
    let r = paused().await;
    pull(&r, None, &[]).await;
    still_paused(&r, "the cloud names no owner");
    cloud::confirm_owner(&r.hub, None).await.unwrap();
    still_paused(&r, "someone here accepted that");
    pull(&r, None, &[]).await;
    still_paused(&r, "and on the next pull");
}

#[tokio::test]
async fn a_paused_person_stays_paused_when_the_mac_leaves_the_account() {
    let r = paused().await;
    r.set_cloud_state(json!({"owner": null, "requests": [], "grants": [], "memberships": [], "revoked": []}));
    cloud::unclaim(&r.hub).await.unwrap();
    still_paused(&r, "the Mac left");
}

#[tokio::test]
async fn a_paused_person_stays_paused_when_a_second_account_takes_the_mac() {
    let r = paused().await;
    // Held first, then signed for here: the second account is then the pinned owner, and its list doesn't name sam.
    pull(&r, SECOND, &[]).await;
    still_paused(&r, "the change is held");
    crate::remote::owner::signed_for(&r.hub.store, "user_second").unwrap();
    pull(&r, SECOND, &[]).await;
    assert_eq!(crate::remote::owner::pinned_id(&r.hub.store).as_deref(), SECOND);
    still_paused(&r, "the second account owns the Mac");

    // The second account's own pause and its undo on another Mac end that pause only.
    pull(&r, SECOND, &["user_sam"]).await;
    pull(&r, SECOND, &[]).await;
    still_paused(&r, "the second account undid its own pause");

    // Back with the account that made it: still listed, then undone from its other Mac.
    crate::remote::owner::signed_for(&r.hub.store, "user_owner").unwrap();
    pull(&r, KAI, &["user_sam"]).await;
    still_paused(&r, "the first account still holds it");
    pull(&r, KAI, &[]).await;
    assert!(r.allowed("sam", "house"), "undone by the account that made it");
}

#[tokio::test]
async fn a_held_owner_change_gives_nobody_back_even_its_own_pause() {
    let r = with_sam().await;
    pull(&r, KAI, &[]).await;
    pull(&r, SECOND, &["user_sam"]).await;
    still_paused(&r, "a held owner's pause narrows, so it applies");
    pull(&r, SECOND, &[]).await;
    still_paused(&r, "its undo waits for the confirmation");
    cloud::confirm_owner(&r.hub, SECOND).await.unwrap();
    assert!(r.allowed("sam", "house"), "confirmed: the account that made the pause undid it");
}

#[tokio::test]
async fn an_undo_on_another_mac_still_lifts_a_pause_made_here_before_this_mac_pulled_it() {
    let r = with_sam().await;
    pull(&r, KAI, &[]).await;
    call(&r, "revokePerson", json!({"personId": "sam"})).await.unwrap();
    still_paused(&r, "paused here");
    pull(&r, KAI, &[]).await;
    assert!(r.allowed("sam", "house"), "one owner all along: as before");
}

#[tokio::test]
async fn a_press_on_this_mac_lifts_a_pause_of_an_account_that_is_gone_and_makes_one_with_no_account() {
    let r = paused().await;
    pull(&r, None, &[]).await;
    cloud::confirm_owner(&r.hub, None).await.unwrap();
    let posts = r.posts().len();
    // No account to ask: the cloud refuses a computer with no owner, so the change is this Mac's alone.
    let out = call(&r, "unrevokePerson", json!({"personId": "sam"})).await.unwrap();
    assert_eq!((&out["revoked"], &out["everywhere"]), (&json!(false), &json!(false)));
    assert!(r.allowed("sam", "house"));
    call(&r, "revokePerson", json!({"personId": "sam"})).await.unwrap();
    assert!(r.posts()[posts..].iter().all(|(p, _)| !p.starts_with("/v1/host/people/")), "the cloud wasn't asked");

    // A pause made here with no account is no account's to undo: an owner who claims the Mac later doesn't lift it.
    crate::remote::owner::signed_for(&r.hub.store, "user_owner").unwrap();
    pull(&r, KAI, &[]).await;
    still_paused(&r, "the Mac was claimed");
    pull(&r, KAI, &["user_sam"]).await;
    pull(&r, KAI, &[]).await;
    still_paused(&r, "the new owner undid its own pause elsewhere");
    call(&r, "unrevokePerson", json!({"personId": "sam"})).await.unwrap();
    assert!(r.allowed("sam", "house"), "a press here lifts it");
    pull(&r, KAI, &[]).await;
    assert!(r.allowed("sam", "house"), "and it stays lifted");
}

#[tokio::test]
async fn the_second_owners_undo_by_account_lifts_the_first_owners_pause_here() {
    let r = paused().await;
    crate::remote::owner::signed_for(&r.hub.store, "user_second").unwrap();
    pull(&r, SECOND, &[]).await;
    still_paused(&r, "the second account owns the Mac");
    call(&r, "unrevokePerson", json!({"userId": "user_sam"})).await.unwrap();
    assert!(r.allowed("sam", "house"));
}

/// A store from before the pauses' accounts were kept: the pauses the cloud last listed are the pinned owner's.
#[tokio::test]
async fn an_upgrade_keeps_the_pinned_owner_as_the_maker_of_the_pauses_it_listed() {
    let r = paused().await;
    let db = r.dir.join("t.db");
    r.hub.store.exec_for_test("DROP TABLE pause_makers; UPDATE kv SET v = '43' WHERE k = 'schema';");
    drop(Store::open(&db).unwrap());
    assert_eq!(r.hub.store.pause_makers("user_sam").unwrap(), ["user_owner"]);
    crate::remote::owner::signed_for(&r.hub.store, "user_second").unwrap();
    pull(&r, SECOND, &[]).await;
    still_paused(&r, "the first pull after the upgrade names a second account");
    // Seeded once: a later open must not put the row back.
    call(&r, "unrevokePerson", json!({"personId": "sam"})).await.unwrap();
    drop(Store::open(&db).unwrap());
    assert_eq!(r.hub.store.pause_makers("user_sam").unwrap(), Vec::<String>::new());
}

/// An undo pressed while a pull that read the cloud before it is at work. The undo's hold is played here, so the order is
/// forced: the pull writes its row, the undo gives sam back and takes the rows, and the pull pauses sam again.
#[tokio::test]
async fn an_undo_that_crosses_a_pull_leaves_nobody_paused_for_good() {
    let r = paused().await;
    let w = super::people::AUTH_WRITES.lock().await;
    r.auth(&["person", "sam", "--unrevoke", "--local"]);
    r.hub.store.pause_lifted(&w, "user_sam").unwrap();
    let late = tokio::spawn({
        let (hub, bin) = (r.hub.clone(), r.bin.clone());
        let by = members::By { owner: KAI, held: false };
        async move { members::apply_revoked(&hub, Some(&bin), Some(&["user_sam".to_owned()]), by).await.map(|o| o.cut) }
    });
    while r.hub.store.pause_makers("user_sam").unwrap().is_empty() {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    r.hub.store.pause_lifted(&w, "user_sam").unwrap();
    drop(w);
    assert_eq!(late.await.unwrap().unwrap(), ["sam"], "the late pull paused sam again");
    assert_eq!(r.hub.store.pause_makers("user_sam").unwrap(), ["user_owner"], "and says whose pause it is");
    pull(&r, KAI, &[]).await;
    assert!(r.allowed("sam", "house"), "the next pull reads the undo");
}

/// The other way round: a pause pressed here after a pull read the cloud keeps its row, so an undo from another Mac lifts it.
#[tokio::test]
async fn a_pull_that_missed_a_pause_pressed_here_leaves_its_maker() {
    let r = paused().await;
    members::forget_undone(&r.hub, &r.bin, "user_owner", &[]).await.unwrap();
    assert_eq!(r.hub.store.pause_makers("user_sam").unwrap(), ["user_owner"]);
    r.hub.store.pause_made("user_sam", "user_second").unwrap();
    members::forget_undone(&r.hub, &r.bin, "user_second", &[]).await.unwrap();
    assert_eq!(r.hub.store.pause_makers("user_sam").unwrap(), ["user_owner"], "another account's undone pause goes");
    pull(&r, KAI, &[]).await;
    assert!(r.allowed("sam", "house"));
    assert_eq!(
        r.hub.store.pause_makers("user_sam").unwrap(),
        Vec::<String>::new(),
        "the pause and its row go together"
    );
}
