//! Invited people against a real kith-auth in a temp folder, a temp store and a fake cloud: who a caller is, what is
//! denied by default, per-person filtering, inviting, binding memberships, revoking and the audit log.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::{Caller, NotAllowed, Principal, principal};
use super::rig::Rig;
use super::{dispatch, events_stream, roles};
use crate::remote::cloud;
use crate::remote::crypto::{self, b64};
use crate::remote::members::{self, Listed};
use crate::store::{Invite, Scope, now_ms};
use futures::StreamExt;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

async fn call(r: &Rig, caller: &Caller, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, caller, method, b).await
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |s, b| s + &format!("{b:02x}"))
}

fn denied(e: &anyhow::Error) -> bool {
    e.is::<NotAllowed>() || e.is::<super::devices::Forbidden>()
}

/// `sam` made by an invite, bound to `user_sam`, with `house` and one phone.
async fn joined(r: &Rig, roles: Value) -> (Caller, String) {
    let made = call(r, &Caller::Local, "createInvite", json!({"name": "Sam", "agents": roles})).await.unwrap();
    let invite = made["inviteId"].as_str().unwrap().to_owned();
    let listed = [Listed {
        membership_id: "mem_sam".into(),
        user_id: "user_sam".into(),
        invite_id: invite,
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
    (r.device("sam-phone", Some("sam")), "mem_sam".into())
}

async fn events(r: &Rig, caller: &Caller) -> Vec<Value> {
    let s = events_stream(&r.hub, 0, None, caller).unwrap();
    Box::pin(s).take_until(tokio::time::sleep(Duration::from_millis(300))).collect().await
}

/// The `resync`s a stream opened before `change` hears.
async fn resyncs(r: &Rig, caller: &Caller, change: (&str, Value)) -> Vec<Value> {
    let s = events_stream(&r.hub, 0, None, caller).unwrap();
    call(r, &Caller::Local, change.0, change.1).await.unwrap();
    let all: Vec<Value> = Box::pin(s).take_until(tokio::time::sleep(Duration::from_millis(300))).collect().await;
    all.into_iter().filter(|v| v["type"] == "resync").collect()
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_open_stream_is_told_when_the_owner_takes_an_agent_away() {
    let r = Rig::new().await;
    r.owner_bot("house");
    r.owner_bot("money");
    let (sam, _) = joined(&r, json!({"house": "member", "money": "guest"})).await;
    let change = ("setPersonAccess", json!({"personId": "sam", "agents": {"house": "member"}}));
    assert_eq!(resyncs(&r, &sam, change).await, [json!({"type": "resync"})]);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_resync_for_an_access_change_reaches_that_person_alone_and_only_when_something_changed() {
    let r = Rig::new().await;
    r.owner_bot("house");
    r.owner_bot("money");
    r.auth(&["person", "lee"]);
    let (sam, _) = joined(&r, json!({"house": "member"})).await;
    let lee = r.device("lee-phone", Some("lee"));
    let owner = r.device("owner-phone", None);
    let set = |agents: Value| ("setPersonAccess", json!({"personId": "sam", "agents": agents}));
    let one = [json!({"type": "resync"})];
    let none: [Value; 0] = [];
    // Given, then only its role changed, then asked for again as it is.
    assert_eq!(resyncs(&r, &sam, set(json!({"house": "member", "money": "member"}))).await, one);
    assert_eq!(resyncs(&r, &sam, set(json!({"house": "member", "money": "guest"}))).await, one);
    assert_eq!(resyncs(&r, &sam, set(json!({"house": "member", "money": "guest"}))).await, none);
    // Taken away: nobody else hears it.
    for other in [&lee, &owner, &Caller::Local] {
        assert_eq!(resyncs(&r, other, set(json!({"house": "member"}))).await, none);
        call(&r, &Caller::Local, "setPersonAccess", set(json!({"house": "member", "money": "guest"})).1).await.unwrap();
    }
    // `kith people grant|revoke`: the CLI writes, then asks the host, which cannot know what it was before.
    r.auth(&["member", "money", "sam", "--rm"]);
    let enforce = ("enforcePersonAccess", json!({"personId": "sam", "lost": true}));
    assert_eq!(resyncs(&r, &sam, enforce.clone()).await, one);
    assert_eq!(resyncs(&r, &lee, enforce).await, none);
}

/// The `resync`s each caller's stream, opened before `change`, hears.
async fn resyncs_each<const N: usize>(
    r: &Rig,
    callers: [&Caller; N],
    change: impl Future<Output = ()>,
) -> [Vec<Value>; N] {
    let streams = callers.map(|c| events_stream(&r.hub, 0, None, c).unwrap());
    change.await;
    let mut heard = Vec::new();
    for s in streams {
        let all: Vec<Value> = Box::pin(s).take_until(tokio::time::sleep(Duration::from_millis(300))).collect().await;
        heard.push(all.into_iter().filter(|v| v["type"] == "resync").collect::<Vec<_>>());
    }
    heard.try_into().unwrap()
}

/// A change made with `kith-auth member` reaches the host only through the mirror, which is what tells their apps:
/// by the 10 s look, or by whichever call mirrors first.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_change_made_outside_the_app_is_told_to_that_person_once_by_whoever_mirrors_it() {
    let r = Rig::new().await;
    r.owner_bot("house");
    r.owner_bot("money");
    r.auth(&["person", "lee"]);
    let (sam, _) = joined(&r, json!({"house": "member", "money": "guest"})).await;
    let lee = r.device("lee-phone", Some("lee"));
    let owner = r.device("owner-phone", None);
    let all = [&sam, &lee, &owner, &Caller::Local];
    let look = || members::refresh_mirror(&r.hub);
    let list = || {
        Box::pin(async {
            call(&r, &Caller::Local, "people", json!({})).await.unwrap();
        })
    };
    let one = vec![json!({"type": "resync"})];
    let none: Vec<Value> = Vec::new();
    let to_sam = [one.clone(), none.clone(), none.clone(), none.clone()];
    let to_nobody = [none.clone(), none.clone(), none.clone(), none.clone()];
    look().await;

    r.auth(&["member", "money", "sam", "--rm"]);
    assert_eq!(resyncs_each(&r, all, look()).await, to_sam);
    assert_eq!(resyncs_each(&r, all, look()).await, to_nobody);

    // The People list mirrors too: it uses the change up, so it has to tell them itself.
    r.auth(&["member", "money", "sam", "preset=guest"]);
    assert_eq!(resyncs_each(&r, all, list()).await, to_sam);
    assert_eq!(resyncs_each(&r, all, list()).await, to_nobody);
    assert_eq!(resyncs_each(&r, all, look()).await, to_nobody);

    // So does an access change of somebody else.
    r.auth(&["member", "money", "sam", "--rm"]);
    let enforce = || {
        Box::pin(async {
            call(&r, &Caller::Local, "enforcePersonAccess", json!({"personId": "lee"})).await.unwrap();
        })
    };
    assert_eq!(resyncs_each(&r, [&sam, &lee], enforce()).await, [one.clone(), one]);
}

/// A `setPersonAccess` that fails after its mirror ran still tells everyone that mirror found, the person it was for
/// included: no later look finds a difference. One that succeeds tells each of them once.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_access_change_tells_everyone_its_mirror_found_even_when_it_fails() {
    let r = Rig::new().await;
    r.owner_bot("house");
    r.owner_bot("money");
    let (sam, _) = joined(&r, json!({"house": "member", "money": "guest"})).await;
    call(&r, &Caller::Local, "createInvite", json!({"name": "Lee", "agents": {"house": "member"}})).await.unwrap();
    let lee = r.device("lee-phone", Some("lee"));
    let look = || members::refresh_mirror(&r.hub);
    let one = vec![json!({"type": "resync"})];
    let none: Vec<Value> = Vec::new();
    look().await;

    r.auth(&["member", "money", "sam", "--rm"]);
    let failing = Box::pin(async {
        let b = json!({"personId": "lee", "agents": {"house": "member", "money": "guest"}, "projects": "site"});
        let e = call(&r, &Caller::Local, "setPersonAccess", b).await.unwrap_err();
        assert!(format!("{e:#}").contains("`projects` is a list"), "{e:#}");
    });
    assert_eq!(resyncs_each(&r, [&sam, &lee], failing).await, [one.clone(), one.clone()]);
    assert_eq!(resyncs_each(&r, [&sam, &lee], look()).await, [none.clone(), none]);

    r.auth(&["member", "money", "sam", "preset=guest"]);
    let valid = Box::pin(async {
        let b = json!({"personId": "lee", "agents": {"house": "member"}});
        call(&r, &Caller::Local, "setPersonAccess", b).await.unwrap();
    });
    assert_eq!(resyncs_each(&r, [&sam, &lee], valid).await, [one.clone(), one]);
}

/// A stream reads its person's ids once, so one opened under a former id is still named; a bot's stream never is.
#[tokio::test]
async fn a_resync_naming_people_finds_a_former_id_and_never_a_bot() {
    let r = Rig::new().await;
    let store = &r.hub.store;
    let access = super::authority::HostData(store);
    let ids = ["sam".to_owned(), "sam-old".to_owned()];
    let named = json!({"type": "resync", "persons": ["sam-old"]});
    let plain = json!({"type": "resync"});
    let heard = |who, v| roles::event_for_held(&access, store, who, &ids, v);
    assert_eq!(heard(Some("sam"), named.clone()), Some(plain.clone()));
    assert_eq!(heard(None, named.clone()), None);
    assert_eq!(roles::event_for(store, Some("lee"), named.clone()), None);
    assert_eq!(roles::event_for_bot(store, "bot", named), None);
    assert_eq!(roles::event_for_bot(store, "bot", plain.clone()), Some(plain));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_caller_is_the_owner_or_a_person() {
    let r = Rig::new().await;
    r.auth(&["person", "sam"]);
    let owner = r.device("owner-phone", None);
    let sam = r.device("sam-phone", Some("sam"));
    let ghost = Caller::Device { key: "ghost".into(), scopes: vec![Scope::Control] };
    let store = &r.hub.store;
    assert_eq!(principal(store, &Caller::Local), Principal::Owner);
    assert_eq!(principal(store, &owner), Principal::Owner, "old rows and the owner's devices have no person");
    assert_eq!(principal(store, &sam), Principal::Member("sam".into()));
    assert_eq!(principal(store, &ghost), Principal::Nobody);
    assert_eq!(principal(store, &Caller::Pairing { key: "p".into() }), Principal::Nobody);

    // linkCode is for the caller's own person.
    let code_of = |v: &Value| v["code"].as_str().unwrap().to_owned();
    let sam_code = code_of(&call(&r, &sam, "linkCode", json!({})).await.unwrap());
    let code = code_of(&call(&r, &owner, "linkCode", json!({})).await.unwrap());
    let file: Value = serde_json::from_str(&std::fs::read_to_string(r.dir.join("auth.json")).unwrap()).unwrap();
    assert_eq!(file["invites"][sam_code]["person"], "sam", "an invitee's code is for their own person");
    assert_eq!(file["invites"][code]["person"], "kai", "the owner's code is the owner's");
    assert!(call(&r, &ghost, "hello", json!({})).await.is_err());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn schedule_messages_are_on_until_the_person_turns_their_own_off() {
    let r = Rig::new().await;
    r.auth(&["person", "sam"]);
    let owner = r.device("owner-phone", None);
    let sam = r.device("sam-phone", Some("sam"));
    let on = |v: anyhow::Result<Value>| v.unwrap()["on"].as_bool().unwrap();
    assert!(on(call(&r, &sam, "scheduleMessages", json!({})).await));
    assert!(!on(call(&r, &sam, "scheduleMessages", json!({"on": false})).await));
    assert!(!on(call(&r, &sam, "scheduleMessages", json!({})).await), "it stays off");
    assert!(on(call(&r, &owner, "scheduleMessages", json!({})).await), "sam's switch isn't the owner's");
    assert!(!crate::run_outbox::schedule_messages(&r.hub.store, Some("sam")));
    assert!(crate::run_outbox::schedule_messages(&r.hub.store, None));
    assert!(on(call(&r, &sam, "scheduleMessages", json!({"on": true})).await));
    let ghost = Caller::Device { key: "ghost".into(), scopes: vec![Scope::Control] };
    assert!(call(&r, &ghost, "scheduleMessages", json!({"on": false})).await.is_err());
}

/// Every method name the router has an arm for, read from the api sources.
pub(super) fn router_methods() -> BTreeSet<String> {
    let sources = [
        include_str!("bots.rs"),
        include_str!("calls.rs"),
        include_str!("cards.rs"),
        include_str!("member_reads.rs"),
        include_str!("member_work.rs"),
        include_str!("room_member.rs"),
        include_str!("room_people.rs"),
        include_str!("host.rs"),
        include_str!("folders.rs"),
        include_str!("backups.rs"),
        include_str!("kith_info.rs"),
        include_str!("kith_schedules.rs"),
        include_str!("kith_new.rs"),
        include_str!("native_export.rs"),
        include_str!("marketplace.rs"),
        include_str!("remote.rs"),
        include_str!("people.rs"),
        include_str!("botguests.rs"),
        include_str!("peers.rs"),
        include_str!("threads.rs"),
        include_str!("delegations.rs"),
        include_str!("kith_tools.rs"),
        include_str!("scratch.rs"),
        include_str!("feed.rs"),
        include_str!("work.rs"),
        include_str!("project_files.rs"),
        include_str!("person_chats.rs"),
        include_str!("my_accounts.rs"),
        include_str!("../chat/room_photo.rs"),
    ];
    let mut out = BTreeSet::new();
    for src in sources {
        let mut open = false;
        for line in src.lines().map(str::trim) {
            let starts = line.starts_with('"') || (open && line.starts_with("| \""));
            if !starts {
                open = false;
                continue;
            }
            let head = line.split("=>").next().unwrap_or(line);
            let arm = line.contains("=>");
            if !arm && !head.trim_end().ends_with('|') {
                open = false;
                continue;
            }
            out.extend(
                head.split('"')
                    .skip(1)
                    .step_by(2)
                    .filter(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric()))
                    .map(str::to_owned),
            );
            open = !arm;
        }
    }
    out.extend(crate::hqmem::HQ_METHODS.iter().map(|m| (*m).to_owned()));
    out.extend(crate::chat::topics::METHODS.iter().map(|m| (*m).to_owned()));
    out.insert("readFile".into());
    out
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_member_cannot_make_rename_or_unfold_a_topic() {
    let r = Rig::new().await;
    r.auth(&["person", "sam"]);
    let sam = r.device("sam-phone", Some("sam"));
    for m in crate::chat::topics::METHODS {
        let e = call(&r, &sam, m, json!({"botId": "house", "entryId": "e", "title": "t"})).await.unwrap_err();
        assert!(denied(&e), "{m}: {e:#}");
    }
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn every_router_method_is_denied_to_members_unless_listed() {
    let r = Rig::new().await;
    r.auth(&["person", "sam"]);
    let sam = r.device("sam-phone", Some("sam"));
    let known = router_methods();
    assert!(known.len() > 100, "the walk found {} methods: did the router's layout change?", known.len());
    for m in [
        "createBot",
        "updateBot",
        "deleteBot",
        "newKithAgent",
        "exportHostBot",
        "kernelStatus",
        "listDirs",
        "registerProject",
        "routines",
        "skills",
        "workItems",
        "topicEntries",
    ] {
        assert!(known.contains(m), "{m} is a router method");
    }
    for listed in roles::MEMBER_METHODS {
        assert!(known.contains(*listed), "{listed} is on the allow-list but the router has no such method");
    }
    let mut refused = 0;
    for m in &known {
        if roles::member_may(m) {
            continue;
        }
        let e = call(&r, &sam, m, json!({})).await.expect_err(m);
        assert!(denied(&e), "{m}: {e:#}");
        refused += 1;
    }
    for m in super::devices::LOCAL_ONLY {
        assert!(!roles::member_may(m), "{m} is local-only and must not be on the member list");
        assert!(call(&r, &sam, m, json!({})).await.is_err());
    }
    for m in [
        "createInvite",
        "invites",
        "revokeInvite",
        "people",
        "setPersonAccess",
        "enforcePersonAccess",
        "revokePerson",
        "shareAgent",
        "audit",
        "addGuestSite",
        "removeGrant",
    ] {
        assert!(!roles::member_may(m), "{m} is the owner's");
        assert!(call(&r, &sam, m, json!({})).await.unwrap_err().is::<NotAllowed>());
    }
    let rows = r.hub.store.audit_list(0, Some("sam")).unwrap();
    assert!(rows.len() >= refused && rows.iter().all(|row| !row.allowed || roles::member_may(&row.method)));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_invitee_sees_and_touches_only_their_own_chats() {
    let r = Rig::new().await;
    let owner_house = r.owner_bot("house");
    let owner_money = r.owner_bot("money");
    let (sam, _) = joined(&r, json!({"house": "member"})).await;

    let started = call(&r, &sam, "startChat", json!({"agent": "house"})).await.unwrap();
    let chat = started["bot"]["id"].as_str().unwrap().to_owned();
    // Told by their key, never their id.
    assert_eq!(started["bot"]["person"], r.hub.store.person_key(&["sam".to_owned()]).as_str());
    assert!(started["bot"]["cwd"].is_null(), "the agent's folder on this computer isn't shown");
    let again = call(&r, &sam, "startChat", json!({"agent": "house"})).await.unwrap();
    assert_eq!(again["bot"]["id"], chat.as_str(), "one chat per agent");
    let e = call(&r, &sam, "startChat", json!({"agent": "money"})).await.unwrap_err();
    assert!(e.is::<NotAllowed>(), "not granted: {e:#}");
    assert!(call(&r, &Caller::Local, "startChat", json!({"agent": "house"})).await.is_err());

    // Their chat works; the owner's chats and entries are not theirs.
    call(&r, &sam, "history", json!({"botId": chat})).await.unwrap();
    for bot in [&owner_house, &owner_money] {
        let e = call(&r, &sam, "history", json!({"botId": bot})).await.unwrap_err();
        assert!(e.is::<NotAllowed>(), "{e:#}");
        assert!(call(&r, &sam, "send", json!({"botId": bot, "text": "hi"})).await.is_err());
    }
    let entry = r
        .hub
        .add_entry(
            &crate::store::Lane::main(&owner_house),
            crate::store::EntryKind::Agent,
            1,
            &json!({"text": "secret"}),
        )
        .unwrap();
    assert!(call(&r, &sam, "react", json!({"entryId": entry.id, "emoji": "x"})).await.is_err());
    assert!(call(&r, &sam, "respondPermission", json!({"entryId": entry.id})).await.is_err());
    // Folders on this Mac, and projects nobody shared.
    let e = call(&r, &sam, "send", json!({"botId": chat, "text": "hi", "folder": "/etc"})).await.unwrap_err();
    assert!(e.is::<NotAllowed>());
    let e = call(&r, &sam, "send", json!({"botId": chat, "text": "hi", "project": "secret-site"})).await.unwrap_err();
    assert!(e.is::<NotAllowed>());

    // Lists: the owner never sees their chat, they never see the owner's.
    let seen = |evs: &[Value]| -> BTreeSet<String> {
        evs.iter().filter(|e| e["type"] == "bot").map(|e| e["bot"]["id"].as_str().unwrap().to_owned()).collect()
    };
    let owner_view = events(&r, &Caller::Local).await;
    assert_eq!(seen(&owner_view), BTreeSet::from([owner_house.clone(), owner_money.clone()]));
    let sam_view = events(&r, &sam).await;
    assert_eq!(seen(&sam_view), BTreeSet::from([chat.clone()]));
    assert!(sam_view.iter().all(|e| e["type"] != "entry" || e["entry"]["botId"] == chat.as_str()));
    assert!(sam_view[0]["usage"].is_null() && sam_view[0]["screen"].is_null(), "hello is trimmed");
    assert!(sam_view.iter().all(|e| e["type"] != "usage"));

    // Hello hides this computer's paths and addresses, but keeps the relay URL: a guest's phone reaches this Mac by it.
    let hello = call(&r, &sam, "hello", json!({})).await.unwrap();
    assert!(hello["home"].is_null() && hello["urls"].is_null() && hello["hostId"].is_string());
    let cloud = cloud::url(&r.hub.store).expect("the rig points the host at a fake cloud");
    assert_eq!(hello["cloud"], json!(cloud), "a guest's hello carries the relay base URL");
    // Only the agents they hold, with their role; `money` is set up here but not theirs.
    assert_eq!(hello["grantedAgents"], json!([{"agent": "house", "name": "house", "role": "member"}]));
    r.auth(&["member", "money", "sam", "preset=guest"]);
    let again = call(&r, &sam, "hello", json!({})).await.unwrap();
    assert_eq!(
        again["grantedAgents"],
        json!([{"agent": "house", "name": "house", "role": "member"}, {"agent": "money", "name": "money", "role": "guest"}])
    );
    r.auth(&["member", "money", "sam", "--rm"]);
    let owner_hello = call(&r, &Caller::Local, "hello", json!({})).await.unwrap();
    assert!(owner_hello["home"].is_string() || owner_hello["urls"].is_array());

    // Projects: only those shared with them.
    r.hub.store.set_person_projects("sam", &["site".to_owned()]).unwrap();
    let all = json!({"projects": [{"id": "site"}, {"id": "other"}], "error": "no hq at /Users/x"});
    let shaped = roles::shape(&r.hub, "sam", "projects", all);
    assert_eq!(shaped, json!({"projects": [{"id": "site", "name": "site"}]}));

    // Taking the agent away cuts the next request.
    r.auth(&["member", "house", "sam", "--rm"]);
    let e = call(&r, &sam, "history", json!({"botId": chat})).await.unwrap_err();
    assert!(e.is::<NotAllowed>(), "{e:#}");

    let audit = call(&r, &Caller::Local, "audit", json!({"personId": "sam"})).await.unwrap();
    let rows = audit["audit"].as_array().unwrap();
    assert!(rows.iter().any(|a| a["method"] == "history" && a["allowed"] == true && a["target"] == chat.as_str()));
    assert!(rows.iter().any(|a| a["method"] == "history" && a["allowed"] == false));
    assert!(rows.iter().all(|a| a["deviceKey"] == "sam-phone"));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn create_invite_makes_the_person_the_grants_and_the_cloud_record() {
    let r = Rig::new().await;
    let made = call(&r, &Caller::Local, "createInvite", json!({"name": "Sam Lee", "agents": {"house": "member"}}))
        .await
        .unwrap();
    assert_eq!(made["personId"], "sam-lee");
    let link = made["appLink"].as_str().unwrap();
    let scheme = crate::environment::URL_SCHEME;
    let query = link.strip_prefix(&format!("{scheme}://invite?")).unwrap();
    // The shared link is the cloud's page when there is one (it opens the installed app), else the web one, else the app link.
    let shared = [&made["pageLink"], &made["webLink"], &made["appLink"]].into_iter().find(|v| !v.is_null()).unwrap();
    assert_eq!(&made["link"], shared);
    if !made["pageLink"].is_null() {
        assert_eq!(made["link"], made["pageLink"], "with a cloud, the shared link is the page that opens the app");
    }
    match made["webLink"].as_str() {
        Some(web) => {
            let frag = web.split_once("/join#").unwrap().1;
            assert!(frag.contains("t=") && !frag.contains("r="), "{web}");
            assert!(!web.contains('?'), "secrets belong in the fragment: {web}");
        }
        None => assert!(crate::environment::web_origin().is_none()),
    }
    let part = |k: &str| query.split('&').find_map(|p| p.strip_prefix(&format!("{k}="))).unwrap().to_owned();
    assert_eq!(part("c"), r.hub.identity.computer_id());
    assert_eq!(part("i"), made["inviteId"].as_str().unwrap());
    let resolved: Value = serde_json::from_str(&r.auth(&["resolve", "house", "--person", "sam-lee"])).unwrap();
    assert_eq!(
        (resolved["allowed"] == true, resolved["preset"].as_str(), resolved["budget"].as_str()),
        (true, Some("member"), Some("")),
        "a grant carries no per-agent budget any more"
    );
    // The person has one finite limit over all their agents instead.
    let cap: Value = serde_json::from_str(&r.auth(&["person-cap", "sam-lee", "--json"])).unwrap();
    assert_eq!((cap["cap"].as_f64(), cap["off"].as_bool()), (Some(20.0), Some(false)));
    assert!(!r.allowed("sam-lee", "money"));
    // The cloud only gets the hash.
    let posted = r.posts().into_iter().find(|(p, _)| p == "/v1/host/invites").unwrap().1;
    assert_eq!(posted["inviteId"], made["inviteId"]);
    let proof = hex(&crypto::sha256(&[part("t").as_bytes()]));
    assert_eq!(
        posted["tokenHash"],
        hex(&crypto::sha256(&[proof.as_bytes()])).as_str(),
        "the cloud gets the hash of the proof"
    );
    assert_eq!(posted["expiresAt"], made["expiresAt"]);
    let stored = r.hub.store.invite(made["inviteId"].as_str().unwrap()).unwrap();
    assert!(stored.open(now_ms()) && stored.token_hash == proof, "the host keeps the proof the cloud never saw");
    assert!(
        !serde_json::to_string(&call(&r, &Caller::Local, "invites", json!({})).await.unwrap())
            .unwrap()
            .contains(&part("t"))
    );

    // The same name again: another invite for the same person. Someone else's id isn't taken over.
    let again = call(&r, &Caller::Local, "createInvite", json!({"name": "Sam Lee", "agents": {"money": "guest"}}))
        .await
        .unwrap();
    assert_eq!(again["personId"], "sam-lee");
    assert_ne!(again["inviteId"], made["inviteId"]);
    r.auth(&["person", "bob"]);
    let bob =
        call(&r, &Caller::Local, "createInvite", json!({"name": "Bob", "agents": {"house": "guest"}})).await.unwrap();
    assert_eq!(bob["personId"], "bob-2");
    let people = call(&r, &Caller::Local, "people", json!({})).await.unwrap();
    let ids: Vec<&str> = people["people"].as_array().unwrap().iter().map(|p| p["personId"].as_str().unwrap()).collect();
    // `bob` was made in kith-auth by hand and shows too: kith-auth is who a person is.
    assert_eq!(ids, ["bob", "bob-2", "sam-lee"]);
    assert_eq!(people["people"][2]["agents"], json!({"house": "member", "money": "guest"}));
}

/// `people` reads kith-auth: a person and a member row made there show with the agent and role; the host's own
/// facts join in by id; revoked shows; the owner never; a store-only person is left out; kith-auth unreadable is an
/// error, not an empty list.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn people_come_from_kith_auth() {
    let r = Rig::new().await;
    r.auth(&["person", "ann", "name=Ann Lee"]);
    r.auth(&["member", "house", "ann", "preset=member"]);
    let list = || async {
        let v = call(&r, &Caller::Local, "people", json!({})).await.unwrap();
        v["people"].as_array().unwrap().clone()
    };
    let ann = list().await.into_iter().find(|p| p["personId"] == "ann").expect("made only in kith-auth, it shows");
    assert_eq!(ann["name"], "Ann Lee");
    assert_eq!(ann["agents"], json!({"house": "member"}));
    assert_eq!((&ann["joined"], &ann["devices"], &ann["revoked"]), (&json!(false), &json!([]), &json!(false)));
    assert!(list().await.iter().all(|p| p["personId"] != "kai"), "the owner is not a row");

    // The host's mirror says something else: kith-auth wins. A person only the store knows isn't listed.
    r.hub.store.put_person("ann", "Ann Lee").unwrap();
    r.hub
        .store
        .set_person_agents("ann", &std::collections::BTreeMap::from([("money".to_owned(), "member".to_owned())]))
        .unwrap();
    r.hub.store.put_person("ghost", "Ghost").unwrap();
    let rows = list().await;
    assert_eq!(rows.iter().find(|p| p["personId"] == "ann").unwrap()["agents"], json!({"house": "member"}));
    assert!(rows.iter().all(|p| p["personId"] != "ghost"));

    r.auth(&["person", "ann", "--revoke", "--local"]);
    let ann = list().await.into_iter().find(|p| p["personId"] == "ann").unwrap();
    assert_eq!(ann["revoked"], true);
    assert_eq!(ann["agents"], json!({"house": "member"}), "rows as they stand, for the undo");

    *crate::remote::account::TEST_BIN.lock().unwrap() = Some(r.dir.join("no-such-kith-auth"));
    let broken = call(&r, &Caller::Local, "people", json!({})).await;
    *crate::remote::account::TEST_BIN.lock().unwrap() = Some(r.bin.clone());
    assert!(broken.is_err(), "unreadable kith-auth is an error, not nobody");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn create_invite_refuses_and_leaves_nothing_half_made() {
    let r = Rig::new().await;
    let invite = |name: &str, agents: Value| json!({"name": name, "agents": agents});
    // Unclaimed.
    cloud::update_status(&r.hub, |s| s.owner = None);
    let e = call(&r, &Caller::Local, "createInvite", invite("Kim", json!({"house": "guest"}))).await.unwrap_err();
    assert!(format!("{e:#}").contains("Sign in"), "{e:#}");
    cloud::update_status(&r.hub, |s| {
        s.owner = Some(cloud::Owner { user_id: "user_owner".into(), email: None, photo: None });
    });
    // Bad roles and unknown agents.
    assert!(call(&r, &Caller::Local, "createInvite", invite("Kim", json!({"house": "owner"}))).await.is_err());
    assert!(call(&r, &Caller::Local, "createInvite", invite("Kim", json!({"nope": "guest"}))).await.is_err());
    assert!(!r.auth_ok(&["people", "kim"]), "a failed grant takes the new person back");
    // The cloud says no.
    r.fake.refuse_invites.store(true, std::sync::atomic::Ordering::Relaxed);
    let e = call(&r, &Caller::Local, "createInvite", invite("Kim", json!({"house": "guest"}))).await.unwrap_err();
    assert!(format!("{e:#}").contains("cloud"), "{e:#}");
    assert!(!r.auth_ok(&["people", "kim"]));
    assert!(r.hub.store.invites().unwrap().is_empty() && r.hub.store.person("kim").is_none());
    assert!(!r.auth_ok(&["retired", "kim"]), "no link went out, so the id is free again");
    // An existing person keeps what they had when a new grant is rolled back.
    r.fake.refuse_invites.store(false, std::sync::atomic::Ordering::Relaxed);
    let made = call(&r, &Caller::Local, "createInvite", invite("Kim", json!({"house": "guest"}))).await.unwrap();
    assert_eq!(made["personId"], "kim");
    r.fake.refuse_invites.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(call(&r, &Caller::Local, "createInvite", invite("Kim", json!({"money": "member"}))).await.is_err());
    assert!(r.allowed("kim", "house") && !r.allowed("kim", "money"));
    assert_eq!(r.hub.store.person("kim").unwrap().agents.keys().collect::<Vec<_>>(), ["house"]);
    assert_eq!(r.hub.store.invites().unwrap().len(), 1);
    // No owner person in kith-auth.
    r.auth(&["person", "kai", "--rm"]);
    let e = call(&r, &Caller::Local, "createInvite", invite("Lee", json!({"house": "guest"}))).await.unwrap_err();
    assert!(format!("{e:#}").contains("owner"), "{e:#}");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_removed_persons_id_never_goes_to_a_new_invite_and_their_old_link_binds_nobody() {
    let r = Rig::new().await;
    let invite = |name: &str| json!({"name": name, "agents": {"house": "guest"}});
    let made = call(&r, &Caller::Local, "createInvite", invite("Sam")).await.unwrap();
    assert_eq!(made["personId"], "sam");
    r.auth(&["person", "sam", "--rm"]);
    // The same name again is someone new: another id, so none of sam's memory, files or logins.
    let again = call(&r, &Caller::Local, "createInvite", invite("Sam")).await.unwrap();
    assert_eq!(again["personId"], "sam-2");
    // Sam's link, accepted after the removal, binds nobody and doesn't bring sam back.
    let late = Listed {
        membership_id: "mem_late".into(),
        user_id: "user_late".into(),
        invite_id: made["inviteId"].as_str().unwrap().into(),
        ..Default::default()
    };
    members::apply(&r.hub, Some(r.bin.as_path()), &[late], Some("user_owner")).await.unwrap();
    assert!(r.who("user_late")["person"].is_null() && !r.auth_ok(&["people", "sam"]));
    assert_eq!(r.hub.store.memberships().unwrap(), []);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn memberships_bind_only_to_our_open_invites_and_leave_with_the_cloud() {
    let r = Rig::new().await;
    let made =
        call(&r, &Caller::Local, "createInvite", json!({"name": "Sam", "agents": {"house": "guest"}})).await.unwrap();
    let invite = made["inviteId"].as_str().unwrap().to_owned();
    let listed = |id: &str, user: &str, inv: &str| Listed {
        membership_id: id.into(),
        user_id: user.into(),
        invite_id: inv.into(),
        ..Default::default()
    };
    let bin = Some(r.bin.as_path());

    // An invite we never made, and one that has expired, bind nothing.
    let old = Invite {
        invite_id: "inv_old".into(),
        person_id: "sam".into(),
        token_hash: "h".into(),
        agents: std::collections::BTreeMap::default(),
        created_at: 1,
        expires_at: now_ms() - 1,
        used_at: None,
        revoked_at: None,
    };
    r.hub.store.put_invite(&old).unwrap();
    let strangers = [listed("mem_a", "user_a", "inv_unknown"), listed("mem_b", "user_b", "inv_old")];
    members::apply(&r.hub, bin, &strangers, Some("user_owner")).await.unwrap();
    // Nor does an account that isn't an account id, or the owner's own.
    let odd = [listed("mem_c", "not a user id", &invite), listed("mem_d", "user_owner", &invite)];
    members::apply(&r.hub, bin, &odd, Some("user_owner")).await.unwrap();
    assert_eq!(r.hub.store.memberships().unwrap(), []);
    assert!(r.who("user_a")["person"].is_null() && r.who("user_b")["person"].is_null());
    assert_eq!(r.hub.store.memberships().unwrap(), []);

    // Ours binds, once, and is the same on every pull.
    let sam = listed("mem_sam", "user_sam", &invite);
    members::apply(&r.hub, bin, std::slice::from_ref(&sam), Some("user_owner")).await.unwrap();
    members::apply(&r.hub, bin, std::slice::from_ref(&sam), Some("user_owner")).await.unwrap();
    assert_eq!(r.who("user_sam")["person"], "sam");
    assert_eq!(r.hub.store.memberships().unwrap().len(), 1);
    assert!(r.hub.store.invite(&invite).unwrap().used_at.is_some());
    // A second account can't ride the same invite.
    members::apply(&r.hub, bin, &[sam.clone(), listed("mem_x", "user_x", &invite)], Some("user_owner")).await.unwrap();
    assert!(r.who("user_x")["person"].is_null());

    // The membership disappears from the cloud: devices go, the person and their memory stay.
    let phone = r.device("sam-phone", Some("sam"));
    r.device("owner-phone", None);
    members::apply(&r.hub, bin, &[], Some("user_owner")).await.unwrap();
    assert!(r.hub.store.device("sam-phone").is_none() && r.hub.store.device("owner-phone").is_some());
    assert!(r.who("user_sam")["person"].is_null() && r.auth_ok(&["people", "sam"]));
    assert_eq!(r.hub.store.memberships().unwrap(), []);
    assert!(call(&r, &phone, "hello", json!({})).await.is_err(), "its channel is refused at once");
    members::apply(&r.hub, bin, &[], Some("user_owner")).await.unwrap();
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_pull_binds_the_member_and_their_device_is_approved_without_a_code_and_proven_by_the_token() {
    let r = Rig::new().await;
    let made =
        call(&r, &Caller::Local, "createInvite", json!({"name": "Sam", "agents": {"house": "member"}})).await.unwrap();
    let invite = made["inviteId"].as_str().unwrap().to_owned();
    let token = made["link"].as_str().unwrap().rsplit("t=").next().unwrap().to_owned();
    let base = cloud::url(&r.hub.store).unwrap();
    let (dk, nd): ([u8; 32], [u8; 32]) = (crypto::random(), crypto::random());
    let stranger_dk: [u8; 32] = crypto::random();
    let request = |id: &str, user: &str, host_nonce: Option<String>, device_nonce: Option<[u8; 32]>| {
        json!({"requestId": id, "deviceKey": b64(if user == "user_sam" { &dk } else { &stranger_dk }), "userId": user, "deviceName": "Sam's phone", "platform": "ios",
            "commit": b64(&crypto::sas_commit(crypto::Labels::Kith, if user == "user_sam" { &dk } else { &stranger_dk }, &nd)),
            "hostNonce": host_nonce, "deviceNonce": device_nonce.map(|n| b64(&n)), "createdAt": 1, "expiresAt": 2})
    };
    let memberships =
        json!([{"membershipId": "mem_sam", "userId": "user_sam", "inviteId": invite, "email": "s@example.com"}]);
    r.set_cloud_state(json!({"owner": {"userId": "user_owner"}, "memberships": memberships, "grants": [],
        "requests": [request("req_sam", "user_sam", None, None), request("req_x", "user_stranger", None, None)]}));
    cloud::pull(&r.hub, &base).await.unwrap();
    assert_eq!(r.who("user_sam")["person"], "sam");
    let posts = r.posts();
    assert!(
        posts.iter().any(|(p, b)| p.ends_with("req_x/decision") && b["decision"] == "deny"),
        "a stranger is denied"
    );
    let nonce =
        posts.iter().find(|(p, _)| p.ends_with("req_sam/nonce")).expect("the member's request is answered").1["nonce"]
            .as_str()
            .unwrap()
            .to_owned();
    assert_eq!(r.hub.cloud.requests_json()[0]["personId"], "sam");

    // Approval mode stays "code" for the owner's own devices; an invited person's is approved on the matching reveal alone
    // (D2-lite), but unproven: it reaches nothing until it shows the invite's token.
    assert_eq!(cloud::approval(&r.hub.store), cloud::Approval::Code);
    r.set_cloud_state(json!({"owner": {"userId": "user_owner"}, "memberships": memberships, "grants": [],
        "requests": [request("req_sam", "user_sam", Some(nonce), Some(nd))]}));
    cloud::pull(&r.hub, &base).await.unwrap();
    let device = r.hub.store.device(&b64(&dk)).expect("approved without the owner comparing a code");
    assert_eq!((device.person_id.as_deref(), device.grant_id.as_deref()), (Some("sam"), Some("grt_new")));
    let caller = Caller::Device { key: device.key.clone(), scopes: device.scopes.clone() };
    assert_eq!(principal(&r.hub.store, &caller), Principal::Unproven("sam".into()), "not a member until the token");
    let wrong = call(&r, &caller, "proveInvite", json!({"inviteId": invite, "token": "nope"})).await.unwrap_err();
    assert!(!format!("{wrong:#}").contains("already shown"));
    assert_eq!(principal(&r.hub.store, &caller), Principal::Unproven("sam".into()));
    call(&r, &caller, "proveInvite", json!({"inviteId": invite, "token": token})).await.unwrap();
    assert_eq!(principal(&r.hub.store, &caller), Principal::Member("sam".into()), "the invite's token proves it");
    let again = call(&r, &caller, "proveInvite", json!({"inviteId": invite, "token": "nope"})).await.unwrap_err();
    assert!(format!("{again:#}").contains("already shown its invite"));
    call(&r, &caller, "hello", json!({})).await.unwrap();

    // Grants: renewed for the bound account, removed for any other.
    let grant = |user: Option<&str>| kith_wire::cloud::HostGrant {
        grant_id: "grt_new".into(),
        device_key: device.key.clone(),
        user_id: user.map(str::to_owned),
        ..kith_wire::cloud::HostGrant::default()
    };
    cloud::apply_grants(&r.hub, &[grant(Some("user_sam"))], Some("user_owner")).unwrap();
    assert!(r.hub.store.device(&device.key).is_some());
    cloud::apply_grants(&r.hub, &[grant(Some("user_owner"))], Some("user_owner")).unwrap();
    assert!(r.hub.store.device(&device.key).is_none(), "a grant naming another account isn't honoured");
    // An owner's device needs the owner's account (or a cloud that doesn't say).
    let owner_phone = r.device("owner-phone", None);
    let og = |user: Option<&str>| kith_wire::cloud::HostGrant {
        grant_id: "grt_owner-phone".into(),
        device_key: "owner-phone".into(),
        user_id: user.map(str::to_owned),
        ..kith_wire::cloud::HostGrant::default()
    };
    cloud::apply_grants(&r.hub, &[og(None)], Some("user_owner")).unwrap();
    cloud::apply_grants(&r.hub, &[og(Some("user_owner"))], Some("user_owner")).unwrap();
    assert!(r.hub.store.device("owner-phone").is_some());
    cloud::apply_grants(&r.hub, &[og(Some("user_sam"))], Some("user_owner")).unwrap();
    assert!(r.hub.store.device("owner-phone").is_none());
    let _ = owner_phone;
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn changing_and_revoking_a_persons_access() {
    let r = Rig::new().await;
    let (sam, membership) = joined(&r, json!({"house": "guest"})).await;
    // More agents, a role change, a project.
    call(
        &r,
        &Caller::Local,
        "setPersonAccess",
        json!({"personId": "sam", "agents": {"house": "member", "money": "guest"}, "projects": ["site"]}),
    )
    .await
    .unwrap();
    let house: Value = serde_json::from_str(&r.auth(&["resolve", "house", "--person", "sam"])).unwrap();
    assert_eq!((house["preset"].as_str(), house["budget"].as_str()), (Some("member"), Some("")));
    let cap: Value = serde_json::from_str(&r.auth(&["person-cap", "sam", "--json"])).unwrap();
    assert_eq!(cap["cap"].as_f64(), Some(20.0), "set when the person was made, kept through a role change");
    assert!(r.allowed("sam", "money"));
    assert_eq!(r.hub.store.person("sam").unwrap().projects, ["site"]);
    call(&r, &Caller::Local, "setPersonAccess", json!({"personId": "sam", "agents": {"money": "guest"}}))
        .await
        .unwrap();
    assert!(!r.allowed("sam", "house") && r.allowed("sam", "money"));
    assert_eq!(r.hub.store.person("sam").unwrap().projects, ["site"], "left alone when not named");
    assert!(
        call(&r, &Caller::Local, "setPersonAccess", json!({"personId": "kai", "agents": {}})).await.is_err(),
        "not someone invited"
    );

    // An unused invite revokes locally and in the cloud; twice is fine.
    let made = call(&r, &Caller::Local, "createInvite", json!({"personId": "sam", "agents": {"money": "guest"}}))
        .await
        .unwrap();
    let id = made["inviteId"].as_str().unwrap();
    assert_eq!(call(&r, &Caller::Local, "revokeInvite", json!({"inviteId": id})).await.unwrap()["revoked"], true);
    assert_eq!(call(&r, &Caller::Local, "revokeInvite", json!({"inviteId": id})).await.unwrap()["revoked"], false);
    assert!(r.posts().iter().any(|(p, _)| p == &format!("/v1/host/invites/{id}/revoke")));

    // Revoking the person: their devices and membership stop granting anything (kept for the undo, the cloud cuts the
    // membership itself) and kith-auth refuses them; the person, their rows, their memory and their account handle
    // stay (the bridge tells them, and an undo finds them).
    let other = r.device("sam-tablet", Some("sam"));
    call(&r, &Caller::Local, "revokePerson", json!({"personId": "sam"})).await.unwrap();
    call(&r, &Caller::Local, "revokePerson", json!({"personId": "sam"})).await.unwrap();
    assert!(!r.allowed("sam", "money") && r.auth_ok(&["people", "sam"]));
    assert!(r.hub.store.devices_of("sam").unwrap().is_empty());
    assert_eq!(r.who("user_sam")["person"], "sam");
    assert_eq!(r.who("user_sam")["revoked"], true);
    assert_eq!(r.hub.store.memberships().unwrap(), []);
    assert_eq!(r.hub.store.suspended_of("sam").unwrap().memberships, 1, "kept for the undo");
    assert!(r.posts().iter().all(|(p, _)| p != &format!("/v1/host/memberships/{membership}/revoke")));
    assert!(call(&r, &sam, "hello", json!({})).await.is_err() && call(&r, &other, "hello", json!({})).await.is_err());
    assert!(call(&r, &Caller::Local, "revokePerson", json!({"personId": "nobody"})).await.is_err());
    // An invite that was open cannot be accepted meanwhile.
    assert!(r.hub.store.invites().unwrap().iter().all(|i| !i.open(now_ms())));
    let _ = Arc::strong_count(&r.hub);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_invitee_never_reaches_a_terminal_thread() {
    let r = Rig::new().await;
    let owner_house = r.owner_bot("house");
    let (sam, _) = joined(&r, json!({"house": "member"})).await;
    let started = call(&r, &sam, "startChat", json!({"agent": "house"})).await.unwrap();
    let theirs = started["bot"]["id"].as_str().unwrap().to_owned();

    // A terminal session of the owner's `house` agent becomes a thread in the owner's bot.
    let state = r.dir.join("term-state");
    let reg_dir = state.join("live").join("terminal");
    std::fs::create_dir_all(&reg_dir).unwrap();
    let transcript = r.dir.join("tsess-1.jsonl");
    let user = json!({"type": "user", "timestamp": "2026-10-23T01:00:00Z", "message": {"content": "terminal secret"}});
    std::fs::write(&transcript, format!("{user}\n")).unwrap();
    let reg = json!({
        "v": 1, "sessionId": "tsess-1", "agent": "house", "cwd": r.dir.to_string_lossy(),
        "transcriptPath": transcript.to_string_lossy(), "pid": 2_000_000_000u32, "project": null,
        "source": "startup", "resumedFrom": null, "startedAt": "2026-10-23T01:00:00Z",
    });
    std::fs::write(reg_dir.join("tsess-1.json"), reg.to_string()).unwrap();
    r.hub.terminal.set_env(crate::terminal::Env { state, sessions: Some(r.dir.join("sessions")) });
    crate::terminal::scan(&r.hub);
    let root = r.hub.store.history(&owner_house, i64::MAX, 10).unwrap().pop().expect("the terminal thread");
    assert_eq!(root.data["text"], "terminal secret");
    assert!(r.hub.store.history(&theirs, i64::MAX, 10).unwrap().is_empty(), "nothing lands in their chat");

    // The owner reaches it; the invitee reaches none of it.
    let seen = call(&r, &Caller::Local, "resolveThread", json!({"thread": root.id})).await.unwrap();
    assert_eq!(seen["sessionId"], "tsess-1");
    for (method, body) in [
        ("history", json!({"botId": owner_house})),
        ("thread", json!({"botId": owner_house, "rootId": root.id})),
        ("send", json!({"botId": owner_house, "threadId": root.id, "text": "hi"})),
        ("resolveThread", json!({"thread": root.id})),
        ("resolveThread", json!({"thread": "tsess-1"})),
        ("takeOverThread", json!({"botId": owner_house, "threadId": root.id})),
    ] {
        let e = call(&r, &sam, method, body.clone()).await.expect_err(method);
        assert!(denied(&e), "{method} {body}: {e:#}");
    }
    // Naming the owner's thread from their own chat reaches nothing either.
    let e = call(&r, &sam, "send", json!({"botId": theirs, "threadId": root.id, "text": "hi"})).await.unwrap_err();
    // A plain-string refusal is hidden from a guest; the owner's same call keeps the text.
    assert!(e.to_string().starts_with("Something went wrong on the host."), "{e:#}");
    let own = call(&r, &Caller::Local, "send", json!({"botId": theirs, "threadId": root.id, "text": "hi"}))
        .await
        .unwrap_err();
    assert!(own.to_string().contains("threads start from a message"), "{own:#}");
    assert!(!roles::member_may("resolveThread") && !roles::member_may("takeOverThread"));

    // No event of it reaches them; the owner's stream has it.
    let sam_view = events(&r, &sam).await;
    assert!(sam_view.iter().all(|e| e["type"] != "entry" || e["entry"]["botId"] == theirs.as_str()));
    assert!(!serde_json::to_string(&sam_view).unwrap().contains("terminal secret"));
    let entry_event = json!({"type": "entry", "rev": 1, "entry": root});
    assert!(roles::event_for(&r.hub.store, Some("sam"), entry_event.clone()).is_none());
    assert!(roles::event_for(&r.hub.store, None, entry_event).is_some());
    let owner_view = events(&r, &Caller::Local).await;
    assert!(serde_json::to_string(&owner_view).unwrap().contains("terminal secret"));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_thread_project_is_corrected_only_in_own_chats_and_to_shared_projects() {
    let r = Rig::new().await;
    let owner_house = r.owner_bot("house");
    let owner_money = r.owner_bot("money");
    let (sam, _) = joined(&r, json!({"house": "member"})).await;
    let started = call(&r, &sam, "startChat", json!({"agent": "house"})).await.unwrap();
    let chat = started["bot"]["id"].as_str().unwrap().to_owned();

    // Not the owner's chat; not a project nobody shared with them (checked before anything is looked up).
    let e = call(&r, &sam, "setThreadProjects", json!({"botId": owner_house, "projects": []})).await.unwrap_err();
    assert!(e.is::<NotAllowed>(), "{e:#}");
    let e = call(&r, &sam, "threadProjects", json!({"botId": owner_house})).await.unwrap_err();
    assert!(e.is::<NotAllowed>(), "{e:#}");
    let e = call(&r, &sam, "setThreadProjects", json!({"botId": chat, "projects": ["secret-site"]})).await.unwrap_err();
    assert!(e.is::<NotAllowed>(), "{e:#}");
    // Their own chat reads, and an empty correction is theirs to make.
    let got = call(&r, &sam, "threadProjects", json!({"botId": chat})).await.unwrap();
    assert_eq!((got["projects"].clone(), got["pinned"].clone()), (json!([]), json!(false)));
    let set = call(&r, &sam, "setThreadProjects", json!({"botId": chat, "projects": []})).await.unwrap();
    assert_eq!((set["by"].clone(), set["changed"].clone()), (json!("person"), json!(false)));

    // A thread root of another bot is no thread of this one.
    let lane = crate::store::Lane::main(&owner_house);
    let root = r.hub.add_entry(&lane, crate::store::EntryKind::User, 1, &json!({"text": "hi"})).unwrap();
    let e = call(&r, &Caller::Local, "threadProjects", json!({"botId": owner_money, "threadId": root.id}))
        .await
        .unwrap_err();
    assert!(format!("{e:#}").contains("unknown message"), "{e:#}");
}

fn recap(audience: &str) -> kith_mem::summary::Summary {
    kith_mem::summary::Summary {
        thread_id: "t".into(),
        room: "r".into(),
        agent: "house".into(),
        audience: audience.into(),
        projects: vec![],
        text: "Planned the move.".into(),
        links: vec![],
        covered_seq: 1,
        reason: kith_mem::summary::Reason::End,
        written_at: 77,
        cost_via: "summary".into(),
    }
}

/// A thread root in `bot`'s chat whose row carries a summary for `audience`.
fn root_with_summary(r: &Rig, bot: &str, audience: &str) -> crate::store::Entry {
    use crate::store::{EntryKind, Lane};
    let mut data = json!({"text": "hi", "thread": {"count": 1}});
    crate::hqmem::summary::set_row_summary(&mut data, &recap(audience));
    r.hub.store.insert_entry(&Lane::main(bot), EntryKind::User, 1, &data).unwrap()
}

async fn chat_of(r: &Rig, caller: &Caller) -> String {
    let started = call(r, caller, "startChat", json!({"agent": "house"})).await.unwrap();
    started["bot"]["id"].as_str().unwrap().to_owned()
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_thread_row_carries_its_summary_only_to_its_audience() {
    let r = Rig::new().await;
    let owner_house = r.owner_bot("house");
    let (sam, _) = joined(&r, json!({"house": "member"})).await;
    let theirs = chat_of(&r, &sam).await;
    let mine = root_with_summary(&r, &theirs, "person:sam");
    let shared = root_with_summary(&r, &theirs, "shared");
    let other = root_with_summary(&r, &theirs, "person:eve");
    let terminal = root_with_summary(&r, &theirs, "owner");

    let seen = call(&r, &sam, "history", json!({"botId": theirs})).await.unwrap();
    let row = |id: &str| {
        let all = seen["entries"].as_array().unwrap();
        all.iter().find(|e| e["id"] == id).unwrap()["data"]["thread"].clone()
    };
    assert_eq!(row(&mine.id)["summary"], json!({"text": "Planned the move.", "writtenAt": 77}));
    assert!(!row(&shared.id)["summary"].is_null());
    assert!(row(&other.id)["summary"].is_null(), "someone else's summary");
    assert!(row(&terminal.id)["summary"].is_null(), "terminal and group summaries are the owner's");
    assert!(!seen["entries"].to_string().contains("summaryAudience"), "the audience stays on the host");

    // The owner sees the summary on the row, in the same batch that carries the list.
    let all = root_with_summary(&r, &owner_house, "owner");
    let owner_seen = call(&r, &Caller::Local, "history", json!({"botId": owner_house})).await.unwrap();
    let got = owner_seen["entries"].as_array().unwrap().iter().find(|e| e["id"] == all.id).unwrap();
    assert_eq!(got["data"]["thread"]["summary"]["text"], "Planned the move.");
    assert!(!roles::may_see_summary(Some("sam"), "room:g1") && roles::may_see_summary(None, "room:g1"));
    // A row with no summary has no key at all.
    let plain = r.hub.store.insert_entry(
        &crate::store::Lane::main(&theirs),
        crate::store::EntryKind::User,
        2,
        &json!({"text": "x"}),
    );
    assert!(plain.unwrap().data["thread"].is_null());
}

/// Who prompted an entry (`data.prompter`) is the owner's to see: an invitee's history and a bot guest's entry have none.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn who_prompted_an_entry_is_not_shown_to_an_invitee_or_a_bot_guest() {
    let r = Rig::new().await;
    // The invitee's chat is made from the owner's bot of the agent, so that bot has to exist first.
    r.owner_bot("house");
    let (sam, _) = joined(&r, json!({"house": "member"})).await;
    let theirs = chat_of(&r, &sam).await;
    let data = json!({"text": "hi", "status": "sent", "prompter": {"kind": "app"}});
    let e = r.hub.store.insert_entry(&crate::store::Lane::main(&theirs), crate::store::EntryKind::User, 1, &data);
    let id = e.unwrap().id;
    let find = |v: &Value| v["entries"].as_array().unwrap().iter().find(|e| e["id"] == id).unwrap().clone();
    let theirs_seen = find(&call(&r, &sam, "history", json!({"botId": theirs})).await.unwrap());
    assert_eq!(theirs_seen["data"]["text"], "hi");
    assert!(theirs_seen["data"]["prompter"].is_null(), "{theirs_seen}");
    let owner_seen = find(&call(&r, &Caller::Local, "history", json!({"botId": theirs})).await.unwrap());
    assert_eq!(owner_seen["data"]["prompter"], json!({"kind": "app"}));
    // A bot guest's view is a whitelist.
    let entry = json!({"id": "e", "rev": 1, "turn": 1, "createdAt": 1, "kind": "user", "data": data});
    let seen = roles::bot_entry(&entry, "c", "the owner").unwrap();
    assert!(!seen.to_string().contains("prompter"), "{seen}");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn showing_the_summary_as_the_row_is_an_owner_setting_off_by_default() {
    let r = Rig::new().await;
    let bot = r.owner_bot("house");
    let shows = |r: &Rig| {
        let row = r.hub.store.bot(&bot).unwrap().unwrap();
        r.hub.bot_json(&row)["rowShowsSummary"].clone()
    };
    assert_eq!(shows(&r), json!(false), "bots without the setting show the first message");
    for on in [true, true, false, true, false] {
        call(&r, &Caller::Local, "updateBot", json!({"id": bot, "rowShowsSummary": on})).await.unwrap();
        assert_eq!(shows(&r), json!(on));
    }
    let (sam, _) = joined(&r, json!({"house": "member"})).await;
    let e = call(&r, &sam, "updateBot", json!({"id": bot, "rowShowsSummary": true})).await.unwrap_err();
    assert!(denied(&e), "{e:#}");
}

async fn set_labels(r: &Rig, room: &str, labels: Value) -> anyhow::Result<Value> {
    call(r, &Caller::Local, "updateBot", json!({"id": room, "labels": labels})).await
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_rooms_labels_are_the_owners_normalized_and_capped() {
    let r = Rig::new().await;
    let (a, b) = (r.owner_bot("house"), r.owner_bot("money"));
    let made = call(&r, &Caller::Local, "createBot", json!({"kind": "group", "name": "Crew", "members": [a, b]}))
        .await
        .unwrap();
    let room = made["bot"]["id"].as_str().unwrap().to_owned();
    assert!(made["bot"].get("labels").is_none(), "a room from before has none, and the key is left out");
    let got = set_labels(&r, &room, json!([" Launch ", "launch", "", "Q4  Plan"])).await.unwrap();
    assert_eq!(got["bot"]["labels"], json!(["launch", "q4 plan"]), "trimmed, lowercased, deduplicated");
    let again = call(&r, &Caller::Local, "updateBot", json!({"id": room, "name": "Crew 2"})).await.unwrap();
    assert_eq!(again["bot"]["labels"], json!(["launch", "q4 plan"]), "an edit that doesn't name them keeps them");
    assert!(set_labels(&r, &room, json!(["a", "b", "c", "d", "e", "f"])).await.is_err(), "at most five");
    assert!(set_labels(&r, &room, json!(["x".repeat(25)])).await.is_err(), "at most 24 characters");
    assert_eq!(set_labels(&r, &room, json!(null)).await.unwrap()["bot"].get("labels"), None, "null clears");
    // An agent's own chat is not a room.
    let e = call(&r, &Caller::Local, "updateBot", json!({"id": a, "labels": ["x"]})).await.unwrap_err();
    assert!(format!("{e:#}").contains("only a room"), "{e:#}");
    // Only the owner sets them.
    let (sam, _) = joined(&r, json!({"house": "member"})).await;
    let e = call(&r, &sam, "updateBot", json!({"id": room, "labels": ["x"]})).await.unwrap_err();
    assert!(denied(&e), "{e:#}");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_citation_opens_for_its_audience_and_is_not_shared_for_anyone_else() {
    let r = Rig::new().await;
    let owner_house = r.owner_bot("house");
    let (sam, _) = joined(&r, json!({"house": "member"})).await;
    let theirs = chat_of(&r, &sam).await;
    let mine = root_with_summary(&r, &theirs, "person:sam");
    let owners = root_with_summary(&r, &owner_house, "owner");
    let link = |id: &str| json!({"citation": format!("kith://thread/{id}#entry=1")});

    let ok = call(&r, &sam, "resolveCitation", link(&mine.id)).await.unwrap();
    assert_eq!(ok["thread"]["rootId"], mine.id.as_str());
    assert!(ok.get("error").is_none());
    let owner_ok = call(&r, &Caller::Local, "resolveCitation", link(&owners.id)).await.unwrap();
    assert_eq!(owner_ok["thread"]["botId"], owner_house.as_str());

    // Someone else's thread and a thread that doesn't exist look the same, whatever the client claims to be.
    let stranger = call(&r, &sam, "resolveCitation", link(&owners.id)).await.unwrap();
    let missing = call(&r, &sam, "resolveCitation", link("no-such-thread")).await.unwrap();
    assert_eq!(stranger, json!({"error": "not_shared"}));
    assert_eq!(missing, stranger);
    let forged = json!({"citation": link(&owners.id)["citation"], "asPerson": null});
    assert_eq!(call(&r, &sam, "resolveCitation", forged).await.unwrap(), stranger);
    let malformed = call(&r, &sam, "resolveCitation", json!({"citation": "nonsense"})).await.unwrap();
    assert_eq!(malformed, stranger);
    assert_eq!(call(&r, &Caller::Local, "resolveCitation", link("no-such-thread")).await.unwrap(), stranger);

    // A forgotten thread is not shared with its own audience either.
    r.hub.store.with_db(|c| kith_mem::summary::forget(c, &mine.id, 1)).unwrap();
    assert_eq!(call(&r, &sam, "resolveCitation", link(&mine.id)).await.unwrap(), stranger);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn resolving_a_main_chat_citation_hides_other_threads_summaries_from_a_member() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let (sam, _) = joined(&r, json!({"house": "member"})).await;
    let theirs = chat_of(&r, &sam).await;
    root_with_summary(&r, &theirs, "person:sam");
    root_with_summary(&r, &theirs, "person:eve");
    root_with_summary(&r, &theirs, "owner");
    let link = json!({"citation": format!("kith://thread/main:{theirs}")});

    let seen = call(&r, &sam, "resolveCitation", link.clone()).await.unwrap();
    let rows: Vec<&Value> =
        seen["entries"].as_array().unwrap().iter().filter(|e| e["data"]["thread"]["count"] == 1).collect();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows.iter().filter(|e| !e["data"]["thread"]["summary"].is_null()).count(), 1, "only sam's own");
    assert!(rows.iter().all(|e| e["data"]["thread"].get("summaryAudience").is_none()));
    // The owner still sees all of them.
    let owner = call(&r, &Caller::Local, "resolveCitation", link).await.unwrap();
    let all = owner["entries"].as_array().unwrap().iter().filter(|e| !e["data"]["thread"]["summary"].is_null()).count();
    assert_eq!(all, 3);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn forgetting_a_thread_takes_the_summary_off_its_row() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let (sam, _) = joined(&r, json!({"house": "member"})).await;
    let theirs = chat_of(&r, &sam).await;
    let mine = root_with_summary(&r, &theirs, "person:sam");
    let older = root_with_summary(&r, &theirs, "person:sam");
    let mut events = r.hub.events.subscribe();

    // A member can't forget; the owner can, twice.
    assert!(call(&r, &sam, "forgetThread", json!({"thread": mine.id})).await.is_err());
    for _ in 0..2 {
        call(&r, &Caller::Local, "forgetThread", json!({"thread": mine.id})).await.unwrap();
    }
    let row = r.hub.store.entry(&mine.id).unwrap();
    assert!(row.data["thread"].get("summary").is_none() && row.data["thread"].get("summaryAudience").is_none());
    assert_eq!(row.data["thread"]["count"], 1);
    assert!(events.try_recv().is_ok_and(|e| e["type"] == "entry" && e["entry"]["id"] == mine.id.as_str()));

    // A thread forgotten without its row cleaned (an older forget) is served without the summary.
    r.hub.store.with_db(|c| kith_mem::summary::forget(c, &older.id, 1)).unwrap();
    for who in [&sam, &Caller::Local] {
        let seen = call(&r, who, "history", json!({"botId": theirs})).await.unwrap();
        let row = seen["entries"].as_array().unwrap().iter().find(|e| e["id"] == older.id.as_str()).unwrap();
        assert!(row["data"]["thread"].get("summary").is_none());
    }
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_bots_row_summary_follows_the_same_audience_rule_as_its_thread_rows() {
    let r = Rig::new().await;
    let row = |bot: &str| r.hub.bot_json(&r.hub.store.bot(bot).unwrap().unwrap())["lastSummary"].clone();
    let owner_house = r.owner_bot("house");
    assert!(row(&owner_house).is_null(), "no summary yet");
    root_with_summary(&r, &owner_house, "owner");
    assert_eq!(row(&owner_house), json!("Planned the move."), "the owner sees every audience");

    let (sam, _) = joined(&r, json!({"house": "member"})).await;
    let theirs = chat_of(&r, &sam).await;
    // Each root is newer than the last, so the row follows the one just added.
    for (audience, shown) in [("owner", false), ("person:eve", false), ("room:g1", false), ("person:sam", true)] {
        root_with_summary(&r, &theirs, audience);
        assert_eq!(!row(&theirs).is_null(), shown, "{audience}");
    }
}

/// A membership changed with `kith-auth member` (not through the app) is what the host's access reads follow: the
/// own-chat events of a member, `startChat`, and what `setPersonAccess` takes away.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn memberships_changed_in_kith_auth_are_followed() {
    let r = Rig::new().await;
    r.owner_bot("house");
    r.owner_bot("money");
    let (sam, _) = joined(&r, json!({"house": "member"})).await;
    let started = call(&r, &sam, "startChat", json!({"agent": "house"})).await.unwrap();
    let chat = started["bot"]["id"].as_str().unwrap().to_owned();
    let hears = || roles::event_for(&r.hub.store, Some("sam"), json!({"type": "bot", "bot": {"id": chat}})).is_some();
    assert!(hears());

    // Removed with the CLI: startChat stops at once, their events at the next look at kith-auth.
    r.auth(&["member", "house", "sam", "--rm"]);
    assert!(call(&r, &sam, "startChat", json!({"agent": "house"})).await.unwrap_err().is::<NotAllowed>());
    members::refresh_mirror(&r.hub).await;
    assert!(!hears());

    // Added with the CLI: seen after the look, and the chat starts even though the copy never heard of it.
    r.auth(&["member", "house", "sam", "preset=member"]);
    r.auth(&["member", "money", "sam", "preset=guest"]);
    call(&r, &sam, "startChat", json!({"agent": "money"})).await.unwrap();
    assert!(!hears(), "not before the look");
    members::refresh_mirror(&r.hub).await;
    assert!(hears());
    assert_eq!(r.hub.store.person("sam").unwrap().agents.keys().collect::<Vec<_>>(), ["house", "money"]);

    // The copy lying about a grant never lets startChat through.
    let lie = std::collections::BTreeMap::from([("money".to_owned(), "member".to_owned())]);
    r.hub.store.set_person_agents("sam", &lie).unwrap();
    r.auth(&["member", "money", "sam", "--rm"]);
    assert!(call(&r, &sam, "startChat", json!({"agent": "money"})).await.unwrap_err().is::<NotAllowed>());

    // Unticking a row the CLI added removes it from kith-auth; the `*` row is left alone.
    r.auth(&["member", "money", "sam", "preset=guest"]);
    r.auth(&["member", "money", "*", "preset=guest"]);
    call(&r, &Caller::Local, "setPersonAccess", json!({"personId": "sam", "agents": {"house": "member"}}))
        .await
        .unwrap();
    let row = members::auth_person(&r.bin, "sam").await.unwrap().unwrap();
    let own: Vec<&str> = row.agents.iter().filter(|a| a.via == "own").map(|a| a.agent.as_str()).collect();
    assert_eq!(own, ["house"]);
    assert!(row.agents.iter().any(|a| a.via == "everyone" && a.agent == "money"));
    // The copy follows kith-auth's reach, the `*` row included (an untick never touched it).
    assert_eq!(r.hub.store.person("sam").unwrap().agents.keys().collect::<Vec<_>>(), ["house", "money"]);

    // kith-auth that can't be read stops the change before anything is done.
    *crate::remote::account::TEST_BIN.lock().unwrap() = Some(r.dir.join("no-such-kith-auth"));
    let broken =
        call(&r, &Caller::Local, "setPersonAccess", json!({"personId": "sam", "agents": {"money": "guest"}})).await;
    *crate::remote::account::TEST_BIN.lock().unwrap() = Some(r.bin.clone());
    assert!(broken.is_err());
}

/// An agent given to everyone (the `*` row) is one `startChat` lets a member into, so their own chat's events must
/// arrive too (F8): the copy `event_for` reads follows the `*` row. Taking the row away stops them.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_row_for_everyone_lets_the_members_chat_events_through() {
    let r = Rig::new().await;
    r.owner_bot("house");
    r.owner_bot("money");
    let (sam, _) = joined(&r, json!({"house": "member"})).await;
    r.auth(&["member", "money", "*", "preset=guest"]);
    let started = call(&r, &sam, "startChat", json!({"agent": "money"})).await.unwrap();
    let chat = started["bot"]["id"].as_str().unwrap().to_owned();
    let hears = || roles::event_for(&r.hub.store, Some("sam"), json!({"type": "bot", "bot": {"id": chat}})).is_some();
    assert!(!hears(), "not before the look");
    members::refresh_mirror(&r.hub).await;
    assert!(hears());
    r.auth(&["member", "money", "*", "--rm"]);
    members::refresh_mirror(&r.hub).await;
    assert!(!hears());
}

/// The 10 s mirror reads kith-auth and writes the copy under the lock `setPersonAccess` holds (F8): while an owner's
/// change holds it, the mirror waits, so its older read can't land over the change.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_mirror_waits_for_the_lock_of_an_access_change() {
    let r = Rig::new().await;
    let held = crate::api::people::AUTH_WRITES.lock().await;
    let hub = r.hub.clone();
    let mut mirror = tokio::spawn(async move { members::refresh_mirror(&hub).await });
    let early = tokio::time::timeout(Duration::from_millis(300), &mut mirror).await;
    assert!(early.is_err(), "the mirror must wait while a change holds the lock");
    drop(held);
    tokio::time::timeout(Duration::from_secs(10), mirror).await.unwrap().unwrap();
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_stdio_start_makes_no_registry_call() {
    use crate::market::{Connector, save_connectors};
    let r = Rig::new().await;
    let c = Connector {
        id: "github".into(),
        name: "GitHub".into(),
        description: String::new(),
        registry_name: Some("io.github.github/github-mcp-server".into()),
        command: Some("npx".into()),
        args: vec!["-y".into(), "github-mcp@1.0.0".into()],
        env: [("TOKEN".to_string(), "x".to_string())].into(),
        url: None,
        headers: std::collections::BTreeMap::default(),
        oauth: None,
        track: crate::market::Track::default(),
        secret_args: None,
        migrated: false,
        migrated_inc: None,
        optional_keys: BTreeSet::new(),
    };
    save_connectors(&r.hub.store, &[c]).unwrap();
    // A lookup now panics; the start must still answer, from the row alone.
    crate::market::registry_no_lookups(true);
    let out = call(&r, &Caller::Local, "connectorRuntime", json!({"id": "github"})).await;
    crate::market::registry_no_lookups(false);
    assert_eq!(out.unwrap()["args"], json!(["-y", "github-mcp@1.0.0"]));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_migrated_connector_is_not_served_its_values_by_the_old_path() {
    use crate::market::{Connector, save_connectors};
    let r = Rig::new().await;
    let row = |id: &str, local: bool| Connector {
        id: id.into(),
        name: id.to_uppercase(),
        description: String::new(),
        registry_name: None,
        command: local.then(|| "npx".to_owned()),
        args: vec!["-y".into(), "pkg@1.4.2".into()],
        env: [("TOKEN".to_string(), "ENVSECRET".to_string())].into(),
        url: (!local).then(|| "https://example.com/mcp".to_owned()),
        headers: [("Authorization".to_string(), "HEADERSECRET".to_string())].into(),
        oauth: None,
        track: crate::market::Track::default(),
        secret_args: Some(vec![]),
        migrated: false,
        migrated_inc: None,
        optional_keys: BTreeSet::new(),
    };
    let (mut stdio, mut remote) = (row("files", true), row("hosted", false));
    stdio.headers.clear();
    remote.env.clear();
    save_connectors(&r.hub.store, &[stdio.clone(), remote.clone()]).unwrap();
    // Not migrated: both serve as ever.
    let out = call(&r, &Caller::Local, "connectorRuntime", json!({"id": "files"})).await.unwrap();
    assert_eq!(out["env"]["TOKEN"], "ENVSECRET");
    let out = call(&r, &Caller::Local, "connectorTarget", json!({"id": "hosted"})).await.unwrap();
    assert_eq!(out["headers"]["Authorization"], "HEADERSECRET");
    // Migrated (O5, environment first): the old path names the launch and gives no value; the vault is served only to the
    // account the keys were copied to, which the owner's own terminal (no grant) is not.
    stdio.migrated = true;
    remote.migrated = true;
    save_connectors(&r.hub.store, &[stdio, remote]).unwrap();
    let out = call(&r, &Caller::Local, "connectorRuntime", json!({"id": "files"})).await.unwrap();
    assert_eq!(out["secrets"], json!(["TOKEN"]));
    assert_eq!(out["env"], json!({}));
    assert!(!out.to_string().contains("ENVSECRET"));
    let said = call(&r, &Caller::Local, "connectorRuntime", json!({"id": "files", "vault": true})).await.unwrap_err();
    assert!(
        format!("{said:#}").contains("only through an agent's account") && !format!("{said:#}").contains("ENVSECRET")
    );
    let out = call(&r, &Caller::Local, "connectorTarget", json!({"id": "hosted"})).await.unwrap();
    assert_eq!(out["url"], "https://example.com/mcp");
    assert!(out["headers"].as_object().unwrap().is_empty(), "{out}");
    assert_eq!(out["headerEnv"], json!({"Authorization": "HEADER_AUTHORIZATION"}));
    assert!(!out.to_string().contains("HEADERSECRET"));
}

#[test]
fn update_connector_is_the_owners_not_a_members_or_a_bots() {
    for m in ["updateConnector", "removeConnector", "rollbackConnector", "connectorSignOut"] {
        assert!(!roles::member_may(m), "{m} is the owner's");
        assert!(!roles::bot_may(m), "{m} is not for bot guests");
    }
}

/// One monthly limit per person: `setPersonLimit` is the owner's alone and is no field of `setPersonAccess`. A person a share,
/// an invite or a join makes gets the default `person-cap 20 --if-unset` (a number or the owner's explicit `off` stays), so no
/// person is made without a finite cap. Only the kernel reads the cap (for the person, their bots and a room author) and stops
/// a turn that reaches it; a cap that cannot be read stops a non-owner, never the owner.
#[test]
fn a_persons_monthly_limit_is_the_owners_not_a_members_or_a_bots() {
    for m in ["setPersonLimit", "personLimit"] {
        assert!(!roles::member_may(m), "{m} is the owner's");
        assert!(!roles::bot_may(m), "{m} is not for bot guests");
        assert!(!roles::BOT_PENDING_METHODS.contains(&m), "{m} is not for a pending bot");
        assert!(!roles::UNPROVEN_METHODS.contains(&m), "{m} is not for an unproven device");
    }
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_old_person_with_no_limit_gets_the_default_when_given_another_agent() {
    let r = Rig::new().await;
    let (_sam, _) = joined(&r, json!({"house": "guest"})).await;
    // Make Sam an old person: a per-agent budget on house and no limit over all their agents.
    r.auth(&["member", "house", "sam", "budget=5"]);
    let path = r.dir.join("auth.json");
    let mut auth: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    auth["people"]["sam"].as_object_mut().unwrap().remove("budget");
    std::fs::write(&path, auth.to_string()).unwrap();
    let cap: Value = serde_json::from_str(&r.auth(&["person-cap", "sam", "--json"])).unwrap();
    assert_eq!(cap["cap"], Value::Null);
    let body = json!({"personId": "sam", "agents": {"house": "guest", "money": "guest"}});
    call(&r, &Caller::Local, "setPersonAccess", body).await.unwrap();
    let cap: Value = serde_json::from_str(&r.auth(&["person-cap", "sam", "--json"])).unwrap();
    assert_eq!(cap["cap"].as_f64(), Some(20.0));
    assert!(r.allowed("sam", "money"));
}

/// The failing-step card (steps.rs) sits in the owner's chat: an invitee granted the agent gets neither the entry nor a way
/// to answer it, and the owner's "Got it" closes it.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_failing_step_card_is_the_owners_alone() {
    let r = Rig::new().await;
    let owner_house = r.owner_bot("house");
    let (sam, _) = joined(&r, json!({"house": "member"})).await;
    let row = crate::steps::Row {
        agent: "house".into(),
        service: "notion".into(),
        outcome: "failed".into(),
        tail: "boom".into(),
    };
    let data = crate::steps::card(&owner_house, &row, 3);
    let entry = r
        .hub
        .add_entry(&crate::store::Lane::main(&owner_house), crate::store::EntryKind::Permission, 1, &data)
        .unwrap();

    let sam_view = events(&r, &sam).await;
    assert!(sam_view.iter().all(|e| e["entry"]["id"] != entry.id.as_str()), "no event carries the card");
    let e = call(&r, &sam, "history", json!({"botId": owner_house})).await.unwrap_err();
    assert!(denied(&e), "{e:#}");
    let e = call(&r, &sam, "respondPermission", json!({"entryId": entry.id, "optionId": "ok"})).await.unwrap_err();
    assert!(denied(&e), "{e:#}");
    assert_eq!(r.hub.store.entry(&entry.id).unwrap().data["status"], "pending", "a member's answer closed nothing");

    call(&r, &Caller::Local, "respondPermission", json!({"entryId": entry.id, "optionId": "ok"})).await.unwrap();
    assert_eq!(r.hub.store.entry(&entry.id).unwrap().data["status"], "answered");
}

#[test]
fn shared_link_prefers_the_page_then_the_web_then_the_app() {
    use super::people::shared_link;
    assert_eq!(shared_link(Some("p"), Some("w"), "a"), "p");
    assert_eq!(shared_link(None, Some("w"), "a"), "w");
    assert_eq!(shared_link(Some("p"), None, "a"), "p");
    assert_eq!(shared_link(None, None, "a"), "a");
}
