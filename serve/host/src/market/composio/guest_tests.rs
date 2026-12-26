//! A guest's own Composio account against a fake Composio and a stand-in core: the call runs as the guest's own user and
//! account, a sign-in is read-only and never Kai's config, a finish lands only in its own start, a disconnect goes core,
//! token, slot, drop, and a closing mark a crash left is paid.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::guest::{self, Pending, Slot};
use super::tests::{Fake, KEY, store_with};
use super::*;
use crate::api::authority::CoreRefused;
use crate::market::access::Held;
use crate::market::own_accounts::{self, Finish, OwnCore};
use std::sync::Mutex;

const CONNECTOR: &str = "composio-googledrive";
const READ_ONLY_A: &str = "https://www.googleapis.com/auth/drive.readonly";
const READ_ONLY_B: &str = "https://www.googleapis.com/auth/userinfo.email";

fn guest_held(inc: &str) -> Held {
    Held { profile: Some(format!("{CONNECTOR}/g-1")), inc: Some(inc.to_owned()), guest: true, person: "ben-now".into() }
}

/// The tables a guest call reads (`secrets_view`) pinned for the test, let go on drop.
/// Held with the rig lock, which the router tests hold for their whole run, so none of them lets the pin go meanwhile.
struct PinnedView(#[allow(dead_code)] tokio::sync::MutexGuard<'static, ()>);

impl PinnedView {
    async fn new(view: Value) -> Self {
        let held = crate::remote::account::ONE_AT_A_TIME.lock().await;
        *crate::api::authority::TEST_VIEW.lock().unwrap() = Some(Ok(view));
        Self(held)
    }
}

impl Drop for PinnedView {
    fn drop(&mut self) {
        *crate::api::authority::TEST_VIEW.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
}

fn slot() -> Slot {
    Slot {
        first: "ben".into(),
        toolkit: "googledrive".into(),
        user_id: "kith-guest-ben".into(),
        account_id: "ca_ben".into(),
        key_fp: guest::key_fp(KEY),
        at: 0,
    }
}

fn pending(first: &str) -> Pending {
    Pending {
        first: first.into(),
        connector: CONNECTOR.into(),
        profile: format!("{CONNECTOR}/g-1"),
        inc: "0123456789abcdef".into(),
        user_id: "kith-guest-ben".into(),
        account_id: "ca_ben".into(),
        started_at: crate::store::now_ms(),
        key_fp: guest::key_fp(KEY),
    }
}

fn drive_fake(status: &'static str) -> impl Fn(&str, &str, &Value) -> (u16, Value) + Send + Sync + 'static {
    move |method, path, _| match (method, path) {
        ("GET", "/tools/GOOGLEDRIVE_FIND") => {
            (200, json!({"slug": "GOOGLEDRIVE_FIND", "toolkit": {"slug": "googledrive"}}))
        }
        ("POST", "/tools/execute/GOOGLEDRIVE_FIND") => (200, json!({"successful": true, "data": {"n": 1}})),
        ("GET", "/connected_accounts/ca_ben") => (
            200,
            json!({"id": "ca_ben", "status": status, "data": {"email": "ben@example.test"}, "requested_scopes": [READ_ONLY_A, READ_ONLY_B]}),
        ),
        ("DELETE", "/connected_accounts/ca_ben") => (200, json!({})),
        _ => (404, json!({})),
    }
}

#[tokio::test]
async fn a_guest_call_runs_as_their_own_user_and_account_and_an_owner_call_is_unchanged() {
    let fake = Fake::start(drive_fake("ACTIVE")).await;
    let _view = PinnedView::new(view()).await;
    let store = store_with(vec![], crate::store::now_ms());
    let owners = Connection {
        id: "ca_kai".into(),
        toolkit: "googledrive".into(),
        name: "Drive".into(),
        logo: None,
        label: None,
        status: "active".into(),
    };
    let mut c = config(&store).unwrap();
    c.connections = vec![owners];
    save(&store, &c).unwrap();
    guest::write_slot(&store, &format!("{CONNECTOR}/g-1"), "0123456789abcdef", &slot()).unwrap();
    let args = json!({"slug": "GOOGLEDRIVE_FIND", "arguments": {}});

    call(&store, CONNECTOR, "execute", &args, &guest_held("0123456789abcdef")).await.unwrap();
    call(&store, CONNECTOR, "execute", &args, &Held::default()).await.unwrap();
    let posts: Vec<Value> = fake
        .seen
        .lock()
        .unwrap()
        .iter()
        .filter(|(m, p, _)| m == "POST" && p == "/tools/execute/GOOGLEDRIVE_FIND")
        .map(|(_, _, b)| b.clone())
        .collect();
    assert_eq!(
        (posts[0]["user_id"].as_str(), posts[0]["connected_account_id"].as_str()),
        (Some("kith-guest-ben"), Some("ca_ben"))
    );
    assert_eq!((posts[1]["user_id"].as_str(), posts[1]["connected_account_id"].as_str()), (Some("u1"), Some("ca_kai")));
}

#[tokio::test]
async fn a_guest_without_a_sign_in_of_their_own_never_falls_back_to_the_computers_account() {
    let fake = Fake::start(drive_fake("ACTIVE")).await;
    let _view = PinnedView::new(view()).await;
    let owners = Connection {
        id: "ca_kai".into(),
        toolkit: "googledrive".into(),
        name: "Drive".into(),
        logo: None,
        label: None,
        status: "active".into(),
    };
    let store = store_with(vec![owners], crate::store::now_ms());
    let args = json!({"slug": "GOOGLEDRIVE_FIND", "arguments": {}});
    // no slot; another incarnation's slot; a slot of another app; no incarnation at all
    guest::write_slot(&store, &format!("{CONNECTOR}/g-1"), "ffffffffffffffff", &slot()).unwrap();
    for held in [guest_held("0123456789abcdef"), Held { inc: None, ..guest_held("") }] {
        assert!(call(&store, CONNECTOR, "execute", &args, &held).await.is_err());
    }
    let other = Slot { toolkit: "gmail".into(), ..slot() };
    guest::write_slot(&store, &format!("{CONNECTOR}/g-1"), "0123456789abcdef", &other).unwrap();
    assert!(call(&store, CONNECTOR, "execute", &args, &guest_held("0123456789abcdef")).await.is_err());
    assert_eq!(fake.count("POST", "/tools/execute/GOOGLEDRIVE_FIND"), 0, "nothing ran as anyone");
}

const READ_ONLY: &str = "https://www.googleapis.com/auth/drive.readonly,https://www.googleapis.com/auth/userinfo.email";

fn config_fake(refuse_scopes: bool) -> impl Fn(&str, &str, &Value) -> (u16, Value) + Send + Sync + 'static {
    config_fake_with(refuse_scopes, READ_ONLY)
}

/// A Composio whose guest config reads back `held_scopes`.
fn config_fake_with(
    refuse_scopes: bool,
    held_scopes: &'static str,
) -> impl Fn(&str, &str, &Value) -> (u16, Value) + Send + Sync + 'static {
    move |method, path, body| match (method, path) {
        ("GET", "/auth_configs/ac_guest") => (200, json!({"id": "ac_guest", "credentials": {"scopes": held_scopes}})),
        ("GET", "/auth_configs") => (
            200,
            json!({"items": [{"id": "ac_kai", "name": "Kith googledrive", "status": "ENABLED", "is_composio_managed": true}]}),
        ),
        ("POST", "/auth_configs") if refuse_scopes => (400, json!({"error": {"message": "scope not allowed"}})),
        ("POST", "/auth_configs") => {
            assert_eq!(
                body["auth_config"]["credentials"]["scopes"].as_str().unwrap(),
                "https://www.googleapis.com/auth/drive.readonly,https://www.googleapis.com/auth/userinfo.email"
            );
            (200, json!({"auth_config": {"id": "ac_guest"}}))
        }
        ("POST", "/connected_accounts/link") => {
            (200, json!({"redirect_url": "https://sign-in.example.test/x", "connected_account_id": "ca_new"}))
        }
        ("DELETE", _) => (200, json!({})),
        _ => (404, json!({})),
    }
}

#[tokio::test]
async fn a_guest_signs_in_through_a_read_only_config_of_their_own_user_never_kais() {
    let fake = Fake::start(config_fake(false)).await;
    let store = store_with(vec![], crate::store::now_ms());
    let (p, url) = guest::start(&store, "ben", CONNECTOR).await.unwrap();
    assert_eq!(url, "https://sign-in.example.test/x");
    let link = fake.seen.lock().unwrap().iter().find(|(_, p, _)| p == "/connected_accounts/link").unwrap().2.clone();
    assert_eq!(link["auth_config_id"], "ac_guest", "the guest config, never Kai's");
    assert!(link["user_id"].as_str().unwrap().starts_with("kith-guest-"));
    assert_ne!(link["user_id"], "u1", "never the computer's user");
    assert!(p.profile.starts_with("composio-googledrive/g-") && p.inc.len() == 16);
    assert_eq!(guest::read_pending(&store, "ben", CONNECTOR).unwrap(), Some(p.clone()));
    // Connecting again replaces the pending one and deletes its unfinished account.
    let (p2, _) = guest::start(&store, "ben", CONNECTOR).await.unwrap();
    assert_ne!(p.profile, p2.profile);
    assert_eq!(guest::pendings_of(&store, "ben"), vec![p2]);
    assert_eq!(fake.count("DELETE", "/connected_accounts/ca_new"), 1);
}

#[tokio::test]
async fn kais_own_sign_in_never_picks_the_guest_config() {
    let list = json!({"items": [
        {"id": "ac_guest", "name": "Kith guests read only googledrive", "status": "ENABLED", "is_composio_managed": true},
        {"id": "ac_kai", "name": "Kith googledrive", "status": "ENABLED", "is_composio_managed": true},
    ]});
    let _fake = Fake::start(move |m, p, _| match (m, p) {
        ("GET", "/auth_configs") => (200, list.clone()),
        _ => (404, json!({})),
    })
    .await;
    assert_eq!(auth_config_for(KEY, "googledrive", true, "Google Drive").await.unwrap(), "ac_kai");
}

#[tokio::test]
async fn a_refused_read_only_scope_fails_the_connect_and_never_falls_back_to_full_scope() {
    let fake = Fake::start(config_fake(true)).await;
    let store = store_with(vec![], crate::store::now_ms());
    let e = guest::start(&store, "ben", CONNECTOR).await.unwrap_err().to_string();
    assert!(e.contains("nothing was connected"), "{e}");
    assert_eq!(fake.count("POST", "/connected_accounts/link"), 0);
    assert_eq!(guest::pendings_of(&store, "ben"), Vec::<Pending>::new());
    // an app with no read-only scope listed is refused before Composio is asked
    assert!(guest::start(&store, "ben", "composio-gmail").await.is_err());
}

// ---- the stand-in core ----

struct FakeCore {
    view: Mutex<Value>,
    writes: Mutex<Vec<(String, Value)>>,
    refuse: Mutex<Vec<&'static str>>,
    stale_once: Mutex<bool>,
    down: Mutex<bool>,
    view_down: Mutex<bool>,
}

impl FakeCore {
    fn new(view: Value) -> Self {
        Self {
            view: Mutex::new(view),
            writes: Mutex::default(),
            refuse: Mutex::default(),
            stale_once: Mutex::default(),
            down: Mutex::default(),
            view_down: Mutex::default(),
        }
    }

    fn methods(&self) -> Vec<String> {
        self.writes.lock().unwrap().iter().map(|(m, _)| m.clone()).collect()
    }
}

#[allow(clippy::unused_async_trait_impl)] // the stand-in has nothing to wait for
impl OwnCore for FakeCore {
    async fn view(&self) -> Result<Value> {
        if *self.view_down.lock().unwrap() {
            bail!("Kith's core isn't answering");
        }
        Ok(self.view.lock().unwrap().clone())
    }

    async fn write(&self, method: &'static str, params: Value) -> Result<Value> {
        if *self.down.lock().unwrap() {
            bail!("Kith's core isn't answering");
        }
        if self.refuse.lock().unwrap().contains(&method) {
            return Err(anyhow!(CoreRefused("refused".to_owned())));
        }
        if method == "people.ownAccountUse" && std::mem::take(&mut *self.stale_once.lock().unwrap()) {
            return Err(anyhow!(CoreRefused("the grant changed while this ran; look again and retry".to_owned())));
        }
        self.writes.lock().unwrap().push((method.to_owned(), params.clone()));
        let mut v = self.view.lock().unwrap();
        let profile = params["profile"].as_str().unwrap_or_default().to_owned();
        match method {
            "people.ownProfileCreate" => {
                v["profiles"][profile.as_str()] = json!({"person": "ben-now", "by_person": true});
                v["profile_incs"][profile.as_str()] = params["inc"].clone();
            }
            "people.ownAccountDisconnect" => {
                let inc = v["profile_incs"][profile.as_str()].clone();
                v["closing_profiles"][profile.as_str()] = inc;
                // as the core does: every row naming it goes with the mark
                for row in v["grants"].as_object_mut().into_iter().flatten().filter_map(|(_, r)| r.as_object_mut()) {
                    row.retain(|_, p| p.as_str() != Some(profile.as_str()));
                }
            }
            "people.ownAccountUse" => {
                let key = format!("{}@{}", params["agent"].as_str().unwrap(), params["person"].as_str().unwrap());
                v["grants"][key.as_str()][profile.split('/').next().unwrap()] = json!(profile);
            }
            "people.secretDrop" => {
                v["closing_profiles"].as_object_mut().unwrap().remove(&profile);
                v["profiles"].as_object_mut().unwrap().remove(&profile);
            }
            _ => {}
        }
        Ok(json!({"ok": true}))
    }
}

fn view() -> Value {
    json!({
        "people": {"kai": {"owner": true}, "ben-now": {"was": ["ben"]}},
        "members": {"designer": {"ben-now": {"own_accounts": true}}},
        "profiles": {}, "profile_incs": {}, "closing_profiles": {}, "grants": {}, "grant_revs": {},
    })
}

fn guest_store() -> Store {
    store_with(vec![], crate::store::now_ms())
}

fn set_pending(store: &Store, p: &Pending) {
    store.kv_set(&guest::pending_key(&p.first, &p.connector), &serde_json::to_string(p).unwrap()).unwrap();
}

#[tokio::test]
async fn a_finished_sign_in_makes_the_profile_under_the_start_once() {
    let fake = Fake::start(drive_fake("ACTIVE")).await;
    let (store, core, p) = (guest_store(), FakeCore::new(view()), pending("ben"));
    set_pending(&store, &p);
    assert_eq!(own_accounts::finish(&store, &core, &p).await.unwrap(), Finish::Done);
    let (m, params) = core.writes.lock().unwrap()[0].clone();
    assert_eq!(m, "people.ownProfileCreate");
    assert_eq!(
        (params["person"].as_str(), params["start"].as_str(), params["inc"].as_str()),
        (Some("ben"), Some("ben"), Some("0123456789abcdef"))
    );
    assert_eq!(guest::read_slot(&store, &p.profile, &p.inc).unwrap(), Some(Slot { at: p.started_at, ..slot() }));
    assert_eq!(guest::pendings_of(&store, "ben"), Vec::<Pending>::new());
    // polled twice: the second finds no pending row and writes nothing
    assert_eq!(own_accounts::finish(&store, &core, &p).await.unwrap(), Finish::Failed);
    assert_eq!(core.methods(), ["people.ownProfileCreate"]);
    assert_eq!(fake.count("DELETE", "/connected_accounts/ca_ben"), 0);
}

#[tokio::test]
async fn a_sign_in_still_open_writes_nothing() {
    let _fake = Fake::start(drive_fake("INITIATED")).await;
    let (store, core, p) = (guest_store(), FakeCore::new(view()), pending("ben"));
    set_pending(&store, &p);
    assert_eq!(own_accounts::finish(&store, &core, &p).await.unwrap(), Finish::Open);
    assert_eq!(core.methods(), Vec::<String>::new());
    assert_eq!(guest::pendings_of(&store, "ben").len(), 1);
}

#[tokio::test]
async fn a_sign_in_that_finishes_after_a_removal_lands_nowhere_and_its_account_is_deleted() {
    let fake = Fake::start(drive_fake("ACTIVE")).await;
    let (store, core, p) = (guest_store(), FakeCore::new(view()), pending("ben"));
    set_pending(&store, &p);
    core.refuse.lock().unwrap().push("people.ownProfileCreate");
    assert_eq!(own_accounts::finish(&store, &core, &p).await.unwrap(), Finish::Failed);
    assert!(guest::read_slot(&store, &p.profile, &p.inc).unwrap().is_none());
    assert_eq!(guest::pendings_of(&store, "ben"), Vec::<Pending>::new());
    assert_eq!(fake.count("DELETE", "/connected_accounts/ca_ben"), 1);
    // and the removal's own sweep of their rows takes a pending one with it
    set_pending(&store, &p);
    set_pending(&store, &Pending { first: "bend".into(), ..p.clone() });
    store.forget_person_rows("ben").unwrap();
    assert_eq!(guest::pendings_of(&store, "ben"), Vec::<Pending>::new());
    assert_eq!(guest::pendings_of(&store, "bend").len(), 1, "another person's id that starts the same is not touched");
}

#[tokio::test]
async fn a_core_that_cannot_be_asked_leaves_the_pending_row_for_the_next_poll() {
    let _fake = Fake::start(drive_fake("ACTIVE")).await;
    let (store, core, p) = (guest_store(), FakeCore::new(view()), pending("ben"));
    set_pending(&store, &p);
    *core.down.lock().unwrap() = true;
    assert!(own_accounts::finish(&store, &core, &p).await.is_err());
    assert_eq!(guest::pendings_of(&store, "ben").len(), 1);
    *core.down.lock().unwrap() = false;
    assert_eq!(own_accounts::finish(&store, &core, &p).await.unwrap(), Finish::Done);
}

#[tokio::test]
async fn a_replaced_sign_in_is_not_finished() {
    let _fake = Fake::start(drive_fake("ACTIVE")).await;
    let (store, core, old) = (guest_store(), FakeCore::new(view()), pending("ben"));
    set_pending(&store, &Pending { profile: format!("{CONNECTOR}/g-2"), ..old.clone() });
    assert_eq!(own_accounts::finish(&store, &core, &old).await.unwrap(), Finish::Failed);
    assert_eq!(core.methods(), Vec::<String>::new());
}

fn with_account(core: &FakeCore, store: &Store) -> (String, String) {
    let (profile, inc) = (format!("{CONNECTOR}/g-1"), "0123456789abcdef".to_owned());
    guest::write_slot(store, &profile, &inc, &slot()).unwrap();
    // joined, so the sweep's look for a guest with no membership leaves them be
    store
        .add_membership(&crate::store::Membership {
            membership_id: "m-ben".into(),
            user_id: "u-ben".into(),
            person_id: "ben-now".into(),
            invite_id: "i-ben".into(),
            created_at: 1,
        })
        .unwrap();
    let mut v = core.view.lock().unwrap();
    v["profiles"][profile.as_str()] = json!({"person": "ben-now", "by_person": true});
    v["profile_incs"][profile.as_str()] = json!(inc);
    (profile, inc)
}

#[tokio::test]
async fn a_disconnect_goes_core_then_token_then_slot_then_drop_and_a_repeat_is_done() {
    let fake = Fake::start(drive_fake("ACTIVE")).await;
    let (store, core) = (guest_store(), FakeCore::new(view()));
    let (profile, inc) = with_account(&core, &store);
    own_accounts::disconnect(&store, &core, "ben-now", &profile).await.unwrap();
    assert_eq!(core.methods(), ["people.ownAccountDisconnect", "people.secretDrop"]);
    assert_eq!(fake.count("DELETE", "/connected_accounts/ca_ben"), 1);
    assert!(guest::read_slot(&store, &profile, &inc).unwrap().is_none());
    core.refuse.lock().unwrap().push("people.ownAccountDisconnect");
    own_accounts::disconnect(&store, &core, "ben-now", &profile).await.expect("a repeat after the drop is done");
    assert_eq!(fake.count("DELETE", "/connected_accounts/ca_ben"), 1);
}

#[tokio::test]
async fn a_closing_mark_a_crash_left_is_paid_on_the_next_pass() {
    let fake = Fake::start(drive_fake("ACTIVE")).await;
    let (store, core) = (guest_store(), FakeCore::new(view()));
    let (profile, inc) = with_account(&core, &store);
    // the core marked it, then the host died before the token went
    core.view.lock().unwrap()["closing_profiles"][profile.as_str()] = json!(inc);
    own_accounts::settle_closing(&store, &core).await.unwrap();
    assert_eq!(fake.count("DELETE", "/connected_accounts/ca_ben"), 1);
    assert!(guest::read_slot(&store, &profile, &inc).unwrap().is_none());
    assert_eq!(core.methods(), ["people.secretDrop"]);
    own_accounts::settle_closing(&store, &core).await.unwrap();
    assert_eq!(core.methods().len(), 1, "nothing left to do");
}

#[tokio::test]
async fn use_reads_the_revision_under_the_current_id_and_retries_once_after_a_stale_one() {
    let (store, core) = (guest_store(), FakeCore::new(view()));
    let (profile, _) = with_account(&core, &store);
    core.view.lock().unwrap()["grant_revs"]["designer@ben-now"] = json!({CONNECTOR: 4});
    *core.stale_once.lock().unwrap() = true;
    // asked under the first id, as the guest's device says it
    own_accounts::use_account(&store, &core, "ben", "designer", CONNECTOR, true).await.unwrap();
    let (m, params) = core.writes.lock().unwrap()[0].clone();
    assert_eq!(m, "people.ownAccountUse");
    assert_eq!(params["person"], "ben-now");
    assert_eq!((params["profile"].as_str(), params["ifRev"].as_u64()), (Some(profile.as_str()), Some(4)));
    own_accounts::use_account(&store, &core, "ben", "designer", CONNECTOR, false).await.unwrap();
    assert_eq!(core.methods(), ["people.ownAccountUse", "people.ownAccountUnuse"]);
    // with no account of their own there is nothing to turn on
    let empty = FakeCore::new(view());
    assert!(own_accounts::use_account(&store, &empty, "ben", "designer", CONNECTOR, true).await.is_err());
    // a core that keeps saying "changed" is an error after the one retry
    *core.stale_once.lock().unwrap() = false;
    core.refuse.lock().unwrap().push("people.ownAccountUse");
    assert!(own_accounts::use_account(&store, &core, "ben", "designer", CONNECTOR, true).await.is_err());
}

#[tokio::test]
async fn a_sign_in_is_rate_limited_per_person_an_hour() {
    let _fake = Fake::start(config_fake(false)).await;
    let store = store_with(vec![], crate::store::now_ms());
    for _ in 0..5 {
        guest::start(&store, "ben", CONNECTOR).await.unwrap();
    }
    let e = guest::start(&store, "ben", CONNECTOR).await.unwrap_err().to_string();
    assert!(e.contains("Too many"), "{e}");
    guest::start(&store, "pat", CONNECTOR).await.expect("another person has their own hour");
    // a removal forgets the count with the person
    store.forget_person_rows("ben").unwrap();
    guest::start(&store, "ben", CONNECTOR).await.expect("a person added again starts fresh");
}

#[tokio::test]
async fn an_account_whose_delete_fails_is_owed_never_forgotten() {
    // Composio refuses every delete
    let _fake = Fake::start(move |m, p, b| match (m, p) {
        ("DELETE", _) => (500, json!({})),
        _ => drive_fake("ACTIVE")(m, p, b),
    })
    .await;
    let (store, core, p) = (guest_store(), FakeCore::new(view()), pending("ben"));
    // a finish the core refuses (the person was removed)
    set_pending(&store, &p);
    core.refuse.lock().unwrap().push("people.ownProfileCreate");
    assert_eq!(own_accounts::finish(&store, &core, &p).await.unwrap(), Finish::Failed);
    assert_eq!(guest::owed(&store), ["ca_ben"], "the pending row is gone but the account is owed");
}

#[tokio::test]
async fn an_abandoned_sign_in_whose_delete_fails_stays_owed_and_the_sweep_pays_it_without_the_guest() {
    let deletes_work = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let works = deletes_work.clone();
    let _fake = Fake::start(move |m, p, _| match (m, p) {
        ("GET", "/connected_accounts/ca_ben") => (200, json!({"status": "INITIATED"})),
        ("DELETE", "/connected_accounts/ca_ben") if works.load(std::sync::atomic::Ordering::SeqCst) => (200, json!({})),
        ("DELETE", _) => (500, json!({})),
        _ => (404, json!({})),
    })
    .await;
    let (store, core) = (guest_store(), FakeCore::new(view()));
    let old = Pending { started_at: 0, ..pending("ben") };
    set_pending(&store, &old);
    assert_eq!(own_accounts::finish(&store, &core, &old).await.unwrap(), Finish::Failed);
    assert_eq!(guest::owed(&store), ["ca_ben"]);
    // nobody calls in: the pass over every guest pays it once Composio lets the delete through
    assert!(own_accounts::settle_all(&store, &core).await.is_err());
    assert_eq!(guest::owed(&store), ["ca_ben"]);
    deletes_work.store(true, std::sync::atomic::Ordering::SeqCst);
    own_accounts::settle_all(&store, &core).await.unwrap();
    assert_eq!(guest::owed(&store), Vec::<String>::new());
}

#[tokio::test]
async fn replacing_a_sign_in_owes_the_old_account_until_it_is_deleted() {
    let fake = Fake::start(move |m, p, b| match (m, p) {
        ("DELETE", _) => (500, json!({})),
        _ => config_fake(false)(m, p, b),
    })
    .await;
    let store = store_with(vec![], crate::store::now_ms());
    guest::start(&store, "ben", CONNECTOR).await.unwrap();
    guest::start(&store, "ben", CONNECTOR).await.unwrap();
    assert_eq!(guest::owed(&store), ["ca_new"], "the replaced account's delete failed: owed, not forgotten");
    assert_eq!(fake.count("DELETE", "/connected_accounts/ca_new"), 1);
}

#[tokio::test]
async fn removing_a_person_turns_their_open_sign_ins_into_owed_deletes() {
    let (store, p) = (guest_store(), pending("ben"));
    set_pending(&store, &p);
    store.forget_person_rows("ben").unwrap();
    assert_eq!(guest::pendings_of(&store, "ben"), Vec::<Pending>::new());
    assert_eq!(guest::owed(&store), ["ca_ben"]);
}

#[tokio::test]
async fn the_pass_over_every_guest_finishes_what_a_removed_person_left_with_no_one_calling() {
    let fake = Fake::start(drive_fake("ACTIVE")).await;
    let (store, core) = (guest_store(), FakeCore::new(view()));
    // a closing mark the core set on removal, and an owed delete
    let (profile, inc) = with_account(&core, &store);
    core.view.lock().unwrap()["closing_profiles"][profile.as_str()] = json!(inc);
    guest::owe_delete(&store, "ca_other", "").unwrap();
    own_accounts::settle_all(&store, &core).await.unwrap();
    assert_eq!(core.methods(), ["people.secretDrop"]);
    assert_eq!(fake.count("DELETE", "/connected_accounts/ca_ben"), 1);
    assert_eq!(fake.count("DELETE", "/connected_accounts/ca_other"), 1);
    assert_eq!(guest::owed(&store), Vec::<String>::new());
}

#[tokio::test]
async fn closing_the_guests_first_marks_them_and_deletes_their_accounts() {
    let fake = Fake::start(drive_fake("ACTIVE")).await;
    let (store, core) = (guest_store(), FakeCore::new(view()));
    with_account(&core, &store);
    own_accounts::close_guests(&store, &core, Some("composio-gmail")).await;
    assert_eq!(core.methods(), Vec::<String>::new(), "another app's guests are not touched");
    own_accounts::close_guests(&store, &core, Some(CONNECTOR)).await;
    assert_eq!(core.methods(), ["people.ownAccountDisconnect", "people.secretDrop"]);
    assert_eq!(fake.count("DELETE", "/connected_accounts/ca_ben"), 1);
}

#[tokio::test]
async fn a_slot_made_by_another_person_is_refused_through_a_rename_it_is_not() {
    let _fake = Fake::start(drive_fake("ACTIVE")).await;
    let store = store_with(vec![], crate::store::now_ms());
    let args = json!({"slug": "GOOGLEDRIVE_FIND", "arguments": {}});
    guest::write_slot(&store, &format!("{CONNECTOR}/g-1"), "0123456789abcdef", &slot()).unwrap();
    {
        let _view = PinnedView::new(view()).await;
        call(&store, CONNECTOR, "execute", &args, &guest_held("0123456789abcdef")).await.expect("ben is ben-now");
    }
    let mut other = view();
    other["people"]["pat"] = json!({});
    let _view = PinnedView::new(other).await;
    let held = Held { person: "pat".into(), ..guest_held("0123456789abcdef") };
    let e = call(&store, CONNECTOR, "execute", &args, &held).await.unwrap_err().to_string();
    assert!(e.contains("not made by this person"), "{e}");
}

#[test]
fn a_connected_account_is_read_only_only_when_it_says_so() {
    let with = |scopes: Value| json!({"requested_scopes": scopes});
    assert!(guest::scopes_within(&with(json!([READ_ONLY_A, READ_ONLY_B, "openid"]))));
    assert!(guest::scopes_within(&with(json!(format!("{READ_ONLY_A},{READ_ONLY_B}")))));
    for bad in [
        with(json!(["https://www.googleapis.com/auth/drive"])),
        with(json!([READ_ONLY_A, "https://www.googleapis.com/auth/drive.file"])),
        with(json!([])),
        json!({}),
    ] {
        assert!(!guest::scopes_within(&bad), "{bad}");
    }
}

#[test]
fn only_clearly_read_only_drive_tools_run_for_a_guest() {
    for ok in [
        "GOOGLEDRIVE_FIND_FILE",
        "GOOGLEDRIVE_LIST_FILES",
        "GOOGLEDRIVE_GET_FILE_METADATA",
        "GOOGLEDRIVE_DOWNLOAD_FILE",
    ] {
        assert!(guest::read_only_tool(ok), "{ok}");
    }
    for bad in [
        "GOOGLEDRIVE_CREATE_FILE",
        "GOOGLEDRIVE_DELETE_FILE",
        "GOOGLEDRIVE_EDIT_FILE",
        "GOOGLEDRIVE_GET_AND_UPDATE_FILE",
        "GOOGLEDRIVE_SHARE_FILE",
        "GOOGLEDRIVE_MYSTERY",
        "GMAIL_FIND_EMAIL",
        "",
    ] {
        assert!(!guest::read_only_tool(bad), "{bad}");
    }
}

#[tokio::test]
async fn a_guest_write_tool_is_refused_before_composio_is_asked() {
    let fake = Fake::start(drive_fake("ACTIVE")).await;
    let _view = PinnedView::new(view()).await;
    let store = store_with(vec![], crate::store::now_ms());
    guest::write_slot(&store, &format!("{CONNECTOR}/g-1"), "0123456789abcdef", &slot()).unwrap();
    let args = json!({"slug": "GOOGLEDRIVE_DELETE_FILE", "arguments": {}});
    let e = call(&store, CONNECTOR, "execute", &args, &guest_held("0123456789abcdef")).await.unwrap_err().to_string();
    assert!(e.contains("read only"), "{e}");
    assert_eq!(fake.count("POST", "/tools/execute/GOOGLEDRIVE_DELETE_FILE"), 0);
}

#[tokio::test]
async fn an_active_account_that_asked_for_more_than_read_only_lands_nowhere_and_is_owed() {
    for scopes in [json!(["https://www.googleapis.com/auth/drive"]), Value::Null] {
        let fake = Fake::start(move |m, p, _| match (m, p) {
            ("GET", "/connected_accounts/ca_ben") => {
                (200, json!({"status": "ACTIVE", "requested_scopes": scopes.clone()}))
            }
            ("DELETE", "/connected_accounts/ca_ben") => (200, json!({})),
            _ => (404, json!({})),
        })
        .await;
        let (store, core, p) = (guest_store(), FakeCore::new(view()), pending("ben"));
        set_pending(&store, &p);
        assert_eq!(own_accounts::finish(&store, &core, &p).await.unwrap(), Finish::Failed);
        assert_eq!(core.methods(), Vec::<String>::new(), "no profile was made");
        assert_eq!(fake.count("DELETE", "/connected_accounts/ca_ben"), 1);
        assert_eq!(guest::owed(&store), Vec::<String>::new(), "deleted, so the debt is paid");
    }
}

#[tokio::test]
async fn a_finish_that_meets_a_replaced_sign_in_never_drops_the_new_row() {
    // The pass read A; the guest started again (B now holds the row, A is owed); Composio no longer has A.
    let _fake = Fake::start(|_, _, _| (404, json!({}))).await;
    let (store, core) = (guest_store(), FakeCore::new(view()));
    let a = pending("ben");
    let b = Pending { profile: format!("{CONNECTOR}/g-2"), account_id: "ca_b".into(), ..a.clone() };
    set_pending(&store, &b);
    assert_eq!(own_accounts::finish(&store, &core, &a).await.unwrap(), Finish::Failed);
    assert_eq!(guest::pendings_of(&store, "ben"), vec![b.clone()], "B is still tracked");
}

#[tokio::test]
async fn an_abandoned_sign_in_that_a_newer_one_replaced_leaves_the_new_row_and_owes_its_own_account() {
    let fake = Fake::start(|m, p, _| match (m, p) {
        ("GET", "/connected_accounts/ca_ben") => (200, json!({"status": "INITIATED"})),
        ("DELETE", "/connected_accounts/ca_ben") => (200, json!({})),
        _ => (404, json!({})),
    })
    .await;
    let (store, core) = (guest_store(), FakeCore::new(view()));
    let old = Pending { started_at: 0, ..pending("ben") };
    let b = Pending { profile: format!("{CONNECTOR}/g-2"), account_id: "ca_b".into(), ..old.clone() };
    set_pending(&store, &b);
    assert_eq!(own_accounts::finish(&store, &core, &old).await.unwrap(), Finish::Failed);
    assert_eq!(guest::pendings_of(&store, "ben"), vec![b], "B is still tracked");
    assert_eq!(fake.count("DELETE", "/connected_accounts/ca_ben"), 1);
}

#[tokio::test]
async fn two_starts_at_once_lose_no_account() {
    let n = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let ids = n.clone();
    let fake = Fake::start(move |m, p, b| match (m, p) {
        ("POST", "/connected_accounts/link") => {
            let i = ids.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            (200, json!({"redirect_url": "https://sign-in.example.test/x", "connected_account_id": format!("ca_{i}")}))
        }
        ("DELETE", _) => (500, json!({})),
        _ => config_fake(false)(m, p, b),
    })
    .await;
    let store = store_with(vec![], crate::store::now_ms());
    let (a, b) = tokio::join!(guest::start(&store, "ben", CONNECTOR), guest::start(&store, "ben", CONNECTOR));
    let (a, b) = (a.unwrap().0, b.unwrap().0);
    let held = guest::pendings_of(&store, "ben");
    assert_eq!(held.len(), 1);
    let (kept, lost) = if held[0].account_id == a.account_id { (a, b) } else { (b, a) };
    assert_eq!(held[0], kept);
    assert_eq!(guest::owed(&store), [lost.account_id], "the account that lost the row is owed, not forgotten");
    drop(fake);
}

#[tokio::test]
async fn a_key_change_pays_old_debts_with_the_old_key_and_a_404_under_the_new_key_clears_nothing() {
    let works = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let w = works.clone();
    let fake = Fake::start(move |m, p, b| match (m, p) {
        ("DELETE", _) if !w.load(std::sync::atomic::Ordering::SeqCst) => (500, json!({})),
        ("DELETE", "/connected_accounts/ca_ben" | "/connected_accounts/ca_open") => (200, json!({})),
        ("DELETE", _) => (404, json!({})),
        _ => drive_fake("ACTIVE")(m, p, b),
    })
    .await;
    let (store, core) = (guest_store(), FakeCore::new(view()));
    let (profile, inc) = with_account(&core, &store);
    let open = Pending { account_id: "ca_open".into(), ..pending("pat") };
    set_pending(&store, &open);
    assert!(guest::key_changes(&store, "ak_NEW"));
    assert!(!guest::key_changes(&store, KEY), "the same key again changes nothing");
    assert!(!guest::key_changes(&store, &format!("  {KEY} ")));

    // the owner swaps the key: the old one is kept, the new one saved, then the guests are closed and owed (every delete fails)
    guest::stash_current_key(&store).unwrap();
    let mut c = config(&store).unwrap();
    c.key = "ak_NEW".into();
    save(&store, &c).unwrap();
    own_accounts::retire_key(&store, &core).await;
    assert_eq!(guest::pendings_of(&store, "pat"), Vec::<Pending>::new(), "the open sign-in is owed too");
    let mut owed = guest::owed(&store);
    owed.sort();
    assert_eq!(owed, ["ca_open"], "the closing profile's slot still holds its account");

    works.store(true, std::sync::atomic::Ordering::SeqCst);
    own_accounts::settle_all(&store, &core).await.unwrap();
    assert_eq!(guest::owed(&store), Vec::<String>::new());
    assert!(guest::read_slot(&store, &profile, &inc).unwrap().is_none());
    for path in ["/connected_accounts/ca_ben", "/connected_accounts/ca_open"] {
        let keys = fake.keys_of("DELETE", path);
        assert!(keys.last().is_some_and(|k| k == KEY), "{path} was paid with the key it was made under: {keys:?}");
    }
    // the retired key goes once nothing is owed under it
    assert!(guest::key_for_test(&store, &guest::key_fp(KEY)).is_err());
}

#[tokio::test]
async fn a_debt_whose_key_is_gone_stays_owed_and_is_never_paid_with_another_key() {
    let fake = Fake::start(|_, _, _| (404, json!({}))).await;
    let store = guest_store();
    guest::owe_delete(&store, "ca_ben", "feedfacefeedface").unwrap();
    assert!(guest::settle_owed(&store).await.is_err());
    assert_eq!(guest::owed(&store), ["ca_ben"]);
    assert_eq!(fake.count("DELETE", "/connected_accounts/ca_ben"), 0, "no request was made with the wrong key");
}

#[tokio::test]
async fn a_sign_in_made_under_another_key_is_owed_not_landed() {
    let fake = Fake::start(drive_fake("ACTIVE")).await;
    let (store, core) = (guest_store(), FakeCore::new(view()));
    let p = Pending { key_fp: "feedfacefeedface".into(), ..pending("ben") };
    set_pending(&store, &p);
    assert_eq!(own_accounts::finish(&store, &core, &p).await.unwrap(), Finish::Failed);
    assert_eq!(core.methods(), Vec::<String>::new());
    assert_eq!(guest::owed(&store), ["ca_ben"], "its key is not here, so the delete waits for it");
    assert_eq!(fake.count("DELETE", "/connected_accounts/ca_ben"), 0);
}

#[tokio::test]
async fn removing_an_app_owes_its_open_sign_ins_and_leaves_other_apps_alone() {
    let _fake = Fake::start(|_, _, _| (500, json!({}))).await;
    let (store, core) = (guest_store(), FakeCore::new(view()));
    let p = pending("ben");
    set_pending(&store, &p);
    own_accounts::close_guests(&store, &core, Some("composio-gmail")).await;
    assert_eq!(guest::pendings_of(&store, "ben").len(), 1);
    own_accounts::close_guests(&store, &core, Some(CONNECTOR)).await;
    assert_eq!(guest::pendings_of(&store, "ben"), Vec::<Pending>::new());
    assert_eq!(guest::owed(&store), ["ca_ben"]);
}

#[tokio::test]
async fn passes_do_not_overlap() {
    let fake = Fake::start(drive_fake("ACTIVE")).await;
    let (store, core) = (guest_store(), FakeCore::new(view()));
    guest::owe_delete(&store, "ca_ben", &guest::key_fp(KEY)).unwrap();
    let (a, b) = tokio::join!(own_accounts::settle_all(&store, &core), own_accounts::settle_all(&store, &core));
    a.unwrap();
    b.unwrap();
    assert_eq!(fake.count("DELETE", "/connected_accounts/ca_ben"), 1, "the second pass left it to the first");
}

#[tokio::test]
async fn a_key_change_with_the_core_down_keeps_the_old_key_until_a_later_pass_has_closed_and_paid_the_accounts() {
    let fake = Fake::start(drive_fake("ACTIVE")).await;
    let (store, core) = (guest_store(), FakeCore::new(view()));
    let (profile, inc) = with_account(&core, &store);
    // the key changes while the core cannot be asked: nothing could be closed
    guest::stash_current_key(&store).unwrap();
    let mut c = config(&store).unwrap();
    c.key = "ak_NEW".into();
    save(&store, &c).unwrap();
    *core.view_down.lock().unwrap() = true;
    own_accounts::retire_key(&store, &core).await;
    assert!(own_accounts::settle_all(&store, &core).await.is_err());
    assert!(
        guest::key_for_test(&store, &guest::key_fp(KEY)).is_ok(),
        "the old key is kept: a live account sits under it"
    );
    assert!(guest::read_slot(&store, &profile, &inc).unwrap().is_some());
    // the core is back: the sweep closes the account whose key is not the one in use and pays it with the old key
    *core.view_down.lock().unwrap() = false;
    own_accounts::settle_all(&store, &core).await.unwrap();
    assert_eq!(core.methods(), ["people.ownAccountDisconnect", "people.secretDrop"]);
    assert!(fake.keys_of("DELETE", "/connected_accounts/ca_ben").iter().all(|k| k == KEY));
    assert_eq!(fake.count("DELETE", "/connected_accounts/ca_ben"), 1);
    assert!(guest::read_slot(&store, &profile, &inc).unwrap().is_none());
    own_accounts::settle_all(&store, &core).await.unwrap();
    assert!(guest::key_for_test(&store, &guest::key_fp(KEY)).is_err(), "pruned once nothing names it");
}

#[test]
fn a_retired_key_stays_while_any_account_sign_in_or_debt_is_made_under_it() {
    let store = guest_store();
    let fp = guest::key_fp(KEY);
    let kept = |store: &Store| guest::key_for_test(store, &fp).is_ok();
    let reset = |store: &Store| {
        let mut c = config(store).unwrap();
        c.key = "ak_NEW".into();
        save(store, &c).unwrap();
    };
    guest::stash_current_key(&store).unwrap();
    reset(&store);
    guest::prune_retired(&store, &[slot()], &[]).unwrap();
    assert!(kept(&store), "a live account");
    guest::prune_retired(&store, &[], &[pending("ben")]).unwrap();
    assert!(kept(&store), "an open sign-in");
    guest::owe_delete(&store, "ca_x", &fp).unwrap();
    guest::prune_retired(&store, &[], &[]).unwrap();
    assert!(kept(&store), "a debt");
    store.kv_delete(&format!("{}ca_x", guest::OWED)).unwrap();
    guest::prune_retired(&store, &[], &[]).unwrap();
    assert!(!kept(&store), "nothing names it");
}

#[tokio::test]
async fn a_start_that_straddles_a_key_change_keeps_the_key_it_used_and_is_owed_with_it() {
    let store = std::sync::Arc::new(store_with(vec![], crate::store::now_ms()));
    let swapper = store.clone();
    let fake = Fake::start(move |m, p, b| {
        if (m, p) == ("POST", "/connected_accounts/link") {
            // the owner changes the key while this start waits on Composio
            let mut c = config(&swapper).unwrap();
            c.key = "ak_NEW".into();
            save(&swapper, &c).unwrap();
        }
        match (m, p) {
            ("DELETE", _) => (200, json!({})),
            _ => config_fake(false)(m, p, b),
        }
    })
    .await;
    let (pending, _) = guest::start(&store, "ben", CONNECTOR).await.unwrap();
    assert_eq!(pending.key_fp, guest::key_fp(KEY), "it read the old key");
    assert!(
        guest::key_for_test(&store, &pending.key_fp).is_ok(),
        "and that key is kept, though it is no longer the one in use"
    );
    // the next pass owes the sign-in (made under another key) and pays it with the key it was made under
    let core = FakeCore::new(view());
    own_accounts::settle_all(&store, &core).await.unwrap();
    assert_eq!(guest::pendings_of(&store, "ben"), Vec::<Pending>::new());
    assert_eq!(fake.keys_of("DELETE", "/connected_accounts/ca_new"), [KEY]);
}

#[tokio::test]
async fn a_failed_key_change_closes_nothing() {
    let fake = Fake::start(drive_fake("ACTIVE")).await;
    let (store, core) = (guest_store(), FakeCore::new(view()));
    with_account(&core, &store);
    set_pending(&store, &pending("pat"));
    let out = own_accounts::around_key_change(&store, &core, "ak_NEW", async {
        Err::<(), _>(anyhow!("Composio did not accept the key"))
    })
    .await;
    assert!(out.is_err());
    assert_eq!(core.methods(), Vec::<String>::new(), "no guest was closed");
    assert_eq!(guest::pendings_of(&store, "pat").len(), 1, "no sign-in was owed");
    assert_eq!(guest::owed(&store), Vec::<String>::new());
    assert_eq!(fake.count("DELETE", "/connected_accounts/ca_ben"), 0);
    // the same key again is not a change at all
    own_accounts::around_key_change(&store, &core, KEY, async { Ok(()) }).await.unwrap();
    assert_eq!(core.methods(), Vec::<String>::new());
}

#[tokio::test]
async fn a_prune_between_the_early_keep_and_the_change_does_not_lose_the_old_key_of_a_sign_in_started_meanwhile() {
    let store = std::sync::Arc::new(store_with(vec![], crate::store::now_ms()));
    let fake = Fake::start(move |m, p, b| match (m, p) {
        ("DELETE", _) => (200, json!({})),
        _ => config_fake(false)(m, p, b),
    })
    .await;
    let core = FakeCore::new(view());
    let changed = store.clone();
    own_accounts::around_key_change(&store, &core, "ak_NEW", async {
        // nothing names the early copy yet: a sweep drops it, then a guest starts a sign-in under the key still in use
        own_accounts::settle_all(&changed, &core).await?;
        assert!(guest::key_for_test(&changed, &guest::key_fp(KEY)).is_ok(), "in use, so no copy is needed");
        let (p, _) = guest::start(&changed, "ben", CONNECTOR).await?;
        assert_eq!(p.key_fp, guest::key_fp(KEY));
        let mut c = config(&changed)?;
        c.key = "ak_NEW".into();
        save(&changed, &c)
    })
    .await
    .unwrap();
    // after the swap its account is still paid with the key it was made under
    assert_eq!(guest::pendings_of(&store, "ben"), Vec::<Pending>::new());
    assert_eq!(guest::owed(&store), Vec::<String>::new());
    assert_eq!(fake.keys_of("DELETE", "/connected_accounts/ca_new"), [KEY]);
}

#[tokio::test]
async fn an_unreadable_row_keeps_every_kept_key_and_the_map_is_never_overwritten_blind() {
    let store = guest_store();
    guest::stash_current_key(&store).unwrap();
    let mut c = config(&store).unwrap();
    c.key = "ak_NEW".into();
    save(&store, &c).unwrap();
    // an unreadable debt row, an unreadable sign-in row
    store.kv_set(&format!("{}ca_x", guest::OWED), "not json").unwrap();
    assert!(guest::prune_retired(&store, &[], &[]).is_err());
    assert!(guest::key_for_test(&store, &guest::key_fp(KEY)).is_ok());
    store.kv_delete(&format!("{}ca_x", guest::OWED)).unwrap();
    store.kv_set(&guest::pending_key("ben", CONNECTOR), "not json").unwrap();
    assert!(guest::all_pendings_strict(&store).is_err());
    store.kv_delete(&guest::pending_key("ben", CONNECTOR)).unwrap();
    // a kept-key map that can't be read: stash refuses instead of writing over it
    crate::market::vault::write(&store, "composio-retired-keys", "not json").unwrap();
    assert!(guest::stash_key(&store, "ak_THIRD").is_err());
    assert!(guest::prune_retired(&store, &[], &[]).is_err());
}

#[tokio::test]
async fn a_change_that_fails_after_the_new_key_was_saved_still_keeps_the_old_key_and_closes_the_guests() {
    let fake = Fake::start(drive_fake("ACTIVE")).await;
    let (store, core) = (guest_store(), FakeCore::new(view()));
    let (profile, inc) = with_account(&core, &store);
    set_pending(&store, &pending("pat"));
    let out = own_accounts::around_key_change(&store, &core, "ak_NEW", async {
        // the key is saved, then the first read with it fails
        let mut c = config(&store)?;
        c.key = "ak_NEW".into();
        save(&store, &c)?;
        Err::<(), _>(anyhow!("Composio's answer had no list of connected apps. Try again."))
    })
    .await;
    assert!(out.unwrap_err().to_string().contains("no list of connected apps"), "the change's own error is returned");
    assert_eq!(core.methods(), ["people.ownAccountDisconnect", "people.secretDrop"], "the guests were closed");
    assert_eq!(guest::pendings_of(&store, "pat"), Vec::<Pending>::new(), "the open sign-in was owed and paid");
    assert_eq!(guest::owed(&store), Vec::<String>::new());
    assert!(guest::read_slot(&store, &profile, &inc).unwrap().is_none());
    let keys = fake.keys_of("DELETE", "/connected_accounts/ca_ben");
    assert!(!keys.is_empty() && keys.iter().all(|k| k == KEY), "paid with the old key: {keys:?}");
}

#[tokio::test]
async fn a_sign_in_that_finishes_between_the_hosts_forget_and_the_cores_removal_lands_nowhere() {
    // `forget_whole` deletes the host's rows first and removes the person from the core last; a failed core removal
    // leaves the person live in the core. The finish re-reads its pending row under the lock the forget holds, finds it
    // gone and writes nothing, so no account is made in that window; the owed delete is paid by the sweep.
    let fake = Fake::start(drive_fake("ACTIVE")).await;
    let (store, core, p) = (guest_store(), FakeCore::new(view()), pending("ben"));
    set_pending(&store, &p);
    store.forget_person_rows("ben").unwrap();
    assert_eq!(guest::owed(&store), ["ca_ben"]);
    assert_eq!(own_accounts::finish(&store, &core, &p).await.unwrap(), Finish::Failed);
    assert_eq!(core.methods(), Vec::<String>::new(), "nothing is made for a person who is being forgotten");
    assert!(guest::read_slot(&store, &p.profile, &p.inc).unwrap().is_none());
    own_accounts::settle_all(&store, &core).await.unwrap();
    assert_eq!(fake.count("DELETE", "/connected_accounts/ca_ben"), 1);
    assert_eq!(guest::owed(&store), Vec::<String>::new());
}

#[tokio::test]
async fn an_end_turns_the_switches_off_closes_every_account_under_any_id_and_the_sweep_deletes_the_tokens() {
    let fake = Fake::start(drive_fake("ACTIVE")).await;
    let (store, core) = (guest_store(), FakeCore::new(view()));
    with_account(&core, &store);
    // named by an id they went by: the core's person is `ben-now`
    own_accounts::end_marks(&core, "ben").await.unwrap();
    assert_eq!(core.methods(), ["people.ownAccounts", "people.ownAccountDisconnect"]);
    assert_eq!(fake.count("DELETE", "/connected_accounts/ca_ben"), 0, "the marks come first; the sweep deletes");
    // the marks are the core's: the sweep deletes the account whether or not anyone calls again
    own_accounts::settle_all(&store, &core).await.unwrap();
    assert_eq!(fake.count("DELETE", "/connected_accounts/ca_ben"), 1);
    assert_eq!(core.methods().last().map(String::as_str), Some("people.secretDrop"));
    // a repeat finds nothing to do
    let before = core.methods().len();
    own_accounts::end_marks(&core, "ben").await.unwrap();
    assert_eq!(core.methods().len(), before + 1, "only the switch write (already off in a real core: a no-op)");
}

#[tokio::test]
async fn an_end_that_cannot_reach_the_core_is_an_error_so_a_forget_changes_nothing() {
    let (store, core) = (guest_store(), FakeCore::new(view()));
    with_account(&core, &store);
    *core.down.lock().unwrap() = true;
    assert!(own_accounts::end_marks(&core, "ben-now").await.is_err());
    assert!(guest::read_slot(&store, &format!("{CONNECTOR}/g-1"), "0123456789abcdef").unwrap().is_some());
}

// ---- a sign-in that ends without an account is remembered ----

#[tokio::test]
async fn every_way_a_sign_in_ends_without_an_account_is_remembered() {
    let failed = |store: &Store| guest::failed_of(store, "ben");
    // abandoned after its time, and not read only, and gone at Composio
    for (status, scopes, code) in [("INITIATED", true, 200), ("ACTIVE", false, 200), ("", false, 404)] {
        let _fake = Fake::start(move |m, p, _| match (m, p) {
            ("GET", "/connected_accounts/ca_ben") => {
                let scopes = if scopes { json!([READ_ONLY_A]) } else { json!([]) };
                (code, json!({"status": status, "requested_scopes": scopes}))
            }
            ("DELETE", _) => (200, json!({})),
            _ => (404, json!({})),
        })
        .await;
        let (store, core) = (guest_store(), FakeCore::new(view()));
        let p = Pending { started_at: 0, ..pending("ben") };
        set_pending(&store, &p);
        assert_eq!(own_accounts::finish(&store, &core, &p).await.unwrap(), Finish::Failed);
        assert_eq!(failed(&store), [CONNECTOR], "{status} {code}");
        // the second look finds nothing of its own to end and changes nothing
        assert_eq!(own_accounts::finish(&store, &core, &p).await.unwrap(), Finish::Failed);
        assert_eq!(failed(&store), [CONNECTOR]);
    }
    let _fake = Fake::start(drive_fake("ACTIVE")).await;
    // refused by the core
    let (store, core, p) = (guest_store(), FakeCore::new(view()), pending("ben"));
    set_pending(&store, &p);
    core.refuse.lock().unwrap().push("people.ownProfileCreate");
    own_accounts::finish(&store, &core, &p).await.unwrap();
    assert_eq!(failed(&store), [CONNECTOR]);
    // made under an older key
    let (store, p) = (guest_store(), Pending { key_fp: "old".into(), ..pending("ben") });
    set_pending(&store, &p);
    own_accounts::finish(&store, &core, &p).await.unwrap();
    assert_eq!(failed(&store), [CONNECTOR]);
    // and a success forgets it
    core.refuse.lock().unwrap().clear();
    let p = pending("ben");
    set_pending(&store, &p);
    assert_eq!(own_accounts::finish(&store, &core, &p).await.unwrap(), Finish::Done);
    assert_eq!(failed(&store), Vec::<String>::new());
}

#[tokio::test]
async fn a_new_start_forgets_the_failure_and_a_replaced_sign_in_leaves_none() {
    let _fake = Fake::start(config_fake(false)).await;
    let store = store_with(vec![], crate::store::now_ms());
    guest::mark_failed(&store, "ben", CONNECTOR).unwrap();
    let (first, _) = guest::start(&store, "ben", CONNECTOR).await.unwrap();
    assert_eq!(guest::failed_of(&store, "ben"), Vec::<String>::new());
    guest::start(&store, "ben", CONNECTOR).await.unwrap();
    own_accounts::finish(&store, &FakeCore::new(view()), &first).await.unwrap();
    assert_eq!(guest::failed_of(&store, "ben"), Vec::<String>::new(), "the newer one is still open");
}

#[tokio::test]
async fn an_ended_person_has_no_failed_sign_in_left() {
    let (store, core) = (guest_store(), FakeCore::new(view()));
    guest::mark_failed(&store, "ben", CONNECTOR).unwrap();
    own_accounts::end_person(&store, &core, "ben-now").await.unwrap();
    assert_eq!(guest::failed_of(&store, "ben"), Vec::<String>::new());
}

// ---- a new sign-in replaces the older account ----

const OLD: &str = "composio-googledrive/g-9";
const NEW: &str = "composio-googledrive/g-1";

/// Two accounts of ben's, `designer` on the old one. The old one's name sorts last, so a pick by name would take it.
fn two_accounts(core: &FakeCore, store: &Store) {
    with_account(core, store);
    guest::write_slot(store, NEW, "0123456789abcdef", &Slot { account_id: "ca_new".into(), at: 2, ..slot() }).unwrap();
    guest::write_slot(store, OLD, "fedcba9876543210", &Slot { at: 1, ..slot() }).unwrap();
    let mut v = core.view.lock().unwrap();
    v["profiles"][OLD] = json!({"person": "ben-now", "by_person": true});
    v["profile_incs"][OLD] = json!("fedcba9876543210");
    v["grants"]["designer@ben-now"][CONNECTOR] = json!(OLD);
}

fn accounts_fake(
    old: &'static str,
    new: &'static str,
    emails: (&'static str, &'static str),
) -> impl Fn(&str, &str, &Value) -> (u16, Value) + Send + Sync + 'static {
    let account = |status: &str, email: &str| {
        (200, json!({"status": status, "data": {"email": email}, "requested_scopes": [READ_ONLY_A]}))
    };
    move |m, p, _| match (m, p) {
        ("GET", "/connected_accounts/ca_ben") => account(old, emails.0),
        ("GET", "/connected_accounts/ca_new") => account(new, emails.1),
        ("DELETE", _) => (200, json!({})),
        _ => (404, json!({})),
    }
}

fn revoked(fake: &Fake, account: &str) -> Vec<String> {
    let path = format!("/connected_accounts/{account}");
    fake.queries.lock().unwrap().iter().filter(|(m, p, _)| m == "DELETE" && *p == path).map(|q| q.2.clone()).collect()
}

#[tokio::test]
async fn a_newer_account_takes_the_agents_of_the_older_one_and_then_it_is_disconnected() {
    let fake = Fake::start(accounts_fake("ACTIVE", "ACTIVE", ("ben@example.test", "ben@example.test"))).await;
    let (store, core) = (guest_store(), FakeCore::new(view()));
    two_accounts(&core, &store);
    own_accounts::settle_all(&store, &core).await.unwrap();
    assert_eq!(core.methods(), ["people.ownAccountUse", "people.ownAccountDisconnect", "people.secretDrop"]);
    assert_eq!(core.view.lock().unwrap()["grants"]["designer@ben-now"][CONNECTOR], NEW);
    // the same Google account: revoking the old token would take the new one's consent with it
    assert_eq!(revoked(&fake, "ca_ben"), ["revoke_on_delete=false"]);
    assert_eq!(revoked(&fake, "ca_new"), Vec::<String>::new());
    own_accounts::settle_all(&store, &core).await.unwrap();
    assert_eq!(core.methods().len(), 3, "nothing left to do");
}

#[tokio::test]
async fn a_replaced_account_of_another_google_user_is_revoked() {
    let fake = Fake::start(accounts_fake("ACTIVE", "ACTIVE", ("old@example.test", "new@example.test"))).await;
    let (store, core) = (guest_store(), FakeCore::new(view()));
    two_accounts(&core, &store);
    own_accounts::settle_all(&store, &core).await.unwrap();
    assert_eq!(revoked(&fake, "ca_ben"), ["revoke_on_delete=true"]);
}

#[tokio::test]
async fn of_two_accounts_the_one_that_works_is_kept_even_when_older() {
    let _fake = Fake::start(accounts_fake("ACTIVE", "EXPIRED", ("", ""))).await;
    let (store, core) = (guest_store(), FakeCore::new(view()));
    two_accounts(&core, &store);
    own_accounts::settle_all(&store, &core).await.unwrap();
    let v = core.view.lock().unwrap().clone();
    assert_eq!(v["grants"]["designer@ben-now"][CONNECTOR], OLD);
    assert!(v["profiles"].get(NEW).is_none());
}

#[tokio::test]
async fn an_agent_that_cannot_be_moved_keeps_the_older_account_for_the_next_pass() {
    let fake = Fake::start(accounts_fake("ACTIVE", "ACTIVE", ("", ""))).await;
    let (store, core) = (guest_store(), FakeCore::new(view()));
    two_accounts(&core, &store);
    core.refuse.lock().unwrap().push("people.ownAccountUse");
    assert!(own_accounts::settle_all(&store, &core).await.is_err());
    assert_eq!(core.methods(), Vec::<String>::new());
    assert_eq!(fake.count("DELETE", "/connected_accounts/ca_ben"), 0);
    core.refuse.lock().unwrap().clear();
    // the move landed, then the host died before the older one was marked
    core.refuse.lock().unwrap().push("people.ownAccountDisconnect");
    assert!(own_accounts::settle_all(&store, &core).await.is_err());
    assert_eq!(core.view.lock().unwrap()["grants"]["designer@ben-now"][CONNECTOR], NEW);
    core.refuse.lock().unwrap().clear();
    own_accounts::settle_all(&store, &core).await.unwrap();
    assert!(core.view.lock().unwrap()["profiles"].get(OLD).is_none());
}

#[tokio::test]
async fn finishing_a_new_sign_in_replaces_the_account_at_once_and_use_picks_by_age_not_name() {
    let _fake = Fake::start(accounts_fake("ACTIVE", "ACTIVE", ("", ""))).await;
    let (store, core) = (guest_store(), FakeCore::new(view()));
    two_accounts(&core, &store);
    own_accounts::use_account(&store, &core, "ben", "coder", CONNECTOR, true).await.unwrap();
    assert_eq!(core.writes.lock().unwrap()[0].1["profile"], NEW);
    // NEW is the sign-in finishing now; its profile does not exist before the finish
    core.view.lock().unwrap()["profiles"].as_object_mut().unwrap().remove(NEW);
    let p = Pending { account_id: "ca_new".into(), ..pending("ben") };
    set_pending(&store, &p);
    assert_eq!(own_accounts::finish(&store, &core, &p).await.unwrap(), Finish::Done);
    let v = core.view.lock().unwrap().clone();
    assert!(v["profiles"].get(OLD).is_none());
    assert_eq!(v["grants"]["designer@ben-now"][CONNECTOR], NEW);
}

#[tokio::test]
async fn a_use_is_refused_unless_the_guests_next_run_could_get_the_server() {
    let fake = Fake::start(drive_fake("ACTIVE")).await;
    let store = guest_store();
    let mut tables = view();
    tables["profiles"][format!("{CONNECTOR}/g-1").as_str()] = json!({"person": "ben-now", "by_person": true});
    tables["profile_incs"][format!("{CONNECTOR}/g-1").as_str()] = json!("0123456789abcdef");
    let core = FakeCore::new(tables.clone());
    let ready = async |core: &FakeCore, agent: &str| {
        own_accounts::ready_for_use(&store, core, "ben", agent, CONNECTOR).await.map_err(|e| e.to_string())
    };
    // no sign-in beside the profile on this computer
    assert!(ready(&core, "designer").await.unwrap_err().contains("no longer works"));
    guest::write_slot(&store, &format!("{CONNECTOR}/g-1"), "0123456789abcdef", &slot()).unwrap();
    assert_eq!(ready(&core, "designer").await, Ok(()));
    assert_eq!(store.kv_get("composio.guest_apps").unwrap(), json!([CONNECTOR]).to_string());
    assert!(ready(&core, "coder").await.unwrap_err().contains("isn't shared with you"));
    let mut off = tables.clone();
    off["members"]["designer"]["ben-now"] = json!({});
    assert!(ready(&FakeCore::new(off), "designer").await.unwrap_err().contains("turned off"));
    assert!(ready(&FakeCore::new(view()), "designer").await.unwrap_err().contains("Connect your Google Drive first"));
    drop(fake);
    let _gone = Fake::start(drive_fake("EXPIRED")).await;
    assert!(ready(&core, "designer").await.unwrap_err().contains("signed out"));
}

#[tokio::test]
async fn the_app_stays_while_any_guest_holds_it_and_goes_with_the_last() {
    let store = guest_store();
    let mut tables = view();
    for (n, who) in [(1, "ben-now"), (2, "amy"), (3, "cat")] {
        let profile = format!("{CONNECTOR}/g-{n}");
        tables["profiles"][profile.as_str()] = json!({"person": who, "by_person": true});
        tables["profile_incs"][profile.as_str()] = json!("0123456789abcdef");
    }
    // cat was removed: their account is closing and counts no more
    tables["closing_profiles"][format!("{CONNECTOR}/g-3").as_str()] = json!("0123456789abcdef");
    let core = FakeCore::new(tables);
    let apps = || store.kv_get("composio.guest_apps").unwrap_or_default();
    let held = json!([CONNECTOR]).to_string();
    own_accounts::sync_apps(&store, &core).await.unwrap();
    assert_eq!(apps(), held);
    own_accounts::disconnect(&store, &core, "ben-now", &format!("{CONNECTOR}/g-1")).await.unwrap();
    assert_eq!(apps(), held, "amy still holds it");
    own_accounts::disconnect(&store, &core, "amy", &format!("{CONNECTOR}/g-2")).await.unwrap();
    assert_eq!(apps(), "[]", "only a closing account is left");
}

#[tokio::test]
async fn a_guest_with_two_accounts_is_ready_on_the_newer_and_keeps_the_app_while_the_older_goes() {
    let down = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let delete_down = down.clone();
    // the older one is signed out, so a check that looked at it would refuse
    let answer = accounts_fake("EXPIRED", "ACTIVE", ("", ""));
    let _fake = Fake::start(move |m, p, b| {
        if m == "DELETE" && delete_down.load(std::sync::atomic::Ordering::SeqCst) {
            return (500, json!({}));
        }
        answer(m, p, b)
    })
    .await;
    let (store, core) = (guest_store(), FakeCore::new(view()));
    two_accounts(&core, &store);
    let apps = || store.kv_get("composio.guest_apps").unwrap_or_default();
    let held = json!([CONNECTOR]).to_string();
    own_accounts::ready_for_use(&store, &core, "ben", "designer", CONNECTOR).await.unwrap();
    assert_eq!(apps(), held);

    // NEW is the sign-in finishing now; forget the list, so only the replace can write it back
    store.kv_set("composio.guest_apps", "[]").unwrap();
    core.view.lock().unwrap()["profiles"].as_object_mut().unwrap().remove(NEW);
    let p = Pending { account_id: "ca_new".into(), ..pending("ben") };
    set_pending(&store, &p);
    assert_eq!(own_accounts::finish(&store, &core, &p).await.unwrap(), Finish::Done);
    let v = core.view.lock().unwrap().clone();
    assert_eq!(v["grants"]["designer@ben-now"][CONNECTOR], NEW);
    assert!(v["closing_profiles"].get(OLD).is_some(), "Composio could not delete it yet");
    assert_eq!(apps(), held);

    down.store(false, std::sync::atomic::Ordering::SeqCst);
    own_accounts::settle_all(&store, &core).await.unwrap();
    assert!(core.view.lock().unwrap()["profiles"].get(OLD).is_none());
    assert_eq!(apps(), held);
}
