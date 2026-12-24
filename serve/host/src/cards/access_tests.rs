//! Escape cards (F11 step 2b): `requestAccess` and `consumeAccess` on a real hub with the repo's own kith-auth.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::access::{self, consume, request};
use super::tests::{guest_run, joined, owner_run};
use super::*;
use crate::api::devices::Caller;
use crate::api::rig::Rig;
use crate::api::{dispatch, roles};
use std::path::{Path, PathBuf};

/// The strings of `NAME = (...)` in `kernel/lib/kith_guard.py`.
fn guard_list(name: &str) -> Vec<String> {
    let src =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../kernel/lib/kith_guard.py")).unwrap();
    let start = src.find(&format!("\n{name} = (")).unwrap_or_else(|| panic!("{name} not in kith_guard.py")) + 1;
    let body = &src[start..];
    let body = &body[..body.find(')').unwrap()];
    body.split('"').skip(1).step_by(2).map(str::to_owned).collect()
}

fn sorted(v: impl IntoIterator<Item = impl ToString>) -> Vec<String> {
    let mut v: Vec<String> = v.into_iter().map(|s| s.to_string()).collect();
    v.sort();
    v
}

#[test]
fn kith_guard_lists_match_the_kernels() {
    use resource as r;
    // The kernel's one list of secrets is the host's never-carded list, apart from the two files that exist only in the older
    // layout (secret_paths names them by hand).
    let host: Vec<_> = r::SENSITIVE.iter().filter(|p| !["auth.json", "env"].contains(p)).collect();
    assert_eq!(sorted(host), sorted(guard_list("SECRET_RULES")), "SENSITIVE and kith_guard.SECRET_RULES drifted apart");
    assert_eq!(sorted(r::SECRET_DIRS), sorted(guard_list("SECRET_DIRS")));
    assert_eq!(sorted(r::RULE_W_IN_FOLDER_TREES), sorted(guard_list("IN_FOLDER_TREES")));
    assert_eq!(sorted(r::RULE_W_IN_FOLDER_FILES), sorted(guard_list("IN_FOLDER_FILES")));
    assert_eq!(sorted(r::RULE_W_HOME_TREES), sorted(guard_list("HOME_TREES")));
    assert_eq!(sorted(r::RULE_W_HOME_FILES), sorted(guard_list("HOME_FILES")));
    assert_eq!(sorted(r::RULE_W_ABS_TREES), sorted(guard_list("ABS_TREES")));
}

#[test]
fn rule_w_and_secret_dirs_refuse_what_the_kernel_would() {
    let home = Path::new("/Users/kai");
    let w = |p: &str| resource::is_rule_w(Path::new(p), home, &[PathBuf::from("/opt/kith/kernel")]);
    for p in [
        "/Users/kai/proj/.claude/settings.json",
        "/Users/kai/proj/deep/er/.git/hooks/pre-commit",
        "/Users/kai/proj/CLAUDE.md",
        "/Users/kai/.zshrc",
        "/Users/kai/.local/bin/tool",
        "/Users/kai/Library/LaunchAgents/x.plist",
        "/opt/homebrew/bin/brew",
        "/opt/kith/kernel/bin/kith",
    ] {
        assert!(w(p), "{p} should be rule W");
    }
    for p in [
        "/Users/kai/proj/src/main.rs",
        "/Users/kai/Documents/x",
        "/Users/kai/proj/notCLAUDE.md",
        "/Users/kai/.zshrc.d/x",
    ] {
        assert!(!w(p), "{p} is not rule W");
    }
    assert!(w("/Users/KAI/PROJ/.CLAUDE/x") == cfg!(target_os = "macos"), "case is folded on macOS only");
}

#[test]
fn domains_are_plain_host_names() {
    for ok in ["pypi.org", "files.pythonhosted.org", "a-b.example.co.uk"] {
        assert!(access::valid_domain(ok), "{ok}");
    }
    for bad in [
        "",
        "localhost",
        "*.pypi.org",
        "1.2.3.4",
        "pypi.org:443",
        "pypi.org/x",
        "-a.org",
        "a..org",
        "PyPI.org",
        "a b.org",
    ] {
        assert!(!access::valid_domain(bad), "{bad}");
    }
}

fn open_cards(r: &Rig) -> Vec<Card> {
    r.hub.store.cards_open(None)
}

/// A folder of the rig the test can name, made so that its real path is itself.
fn place(r: &Rig, name: &str) -> String {
    let p = std::fs::canonicalize(&r.dir).unwrap().join(name);
    std::fs::create_dir_all(&p).unwrap();
    p.to_string_lossy().into_owned()
}

fn ask_for(target: &str) -> Value {
    json!({"kind": "path", "target": target, "reason": "to read the notes", "write": false})
}

/// The answer an approver gives to the entry of `card`.
fn reply(r: &Rig, card: &Card, option: &str) {
    // A card made before "For this task" offered "Allow once": its entry still answers to it.
    if option == "allow" {
        let id = card.entry_id.as_ref().unwrap();
        let mut e = r.hub.store.entry(id).unwrap();
        e.data["options"]
            .as_array_mut()
            .unwrap()
            .push(json!({"optionId": "allow", "name": "Allow once", "kind": "allow_once"}));
        r.hub.set_entry(id, &e.data);
    }
    let out = answer(&r.hub, card.entry_id.as_ref().unwrap(), Some(option), None).unwrap();
    assert!(matches!(out, Outcome::Recorded { .. }), "{out:?}");
}

fn sam(room: &str, run: &str) -> RunIdentity {
    RunIdentity { run_id: run.into(), ..guest_run("sam", room) }
}

/// A turn of room `chat` with people in it, as the host mints it: the room person of that join gen, and a session of its own
/// (`runauth::session_of`).
fn room_run(chat: &str, join_gen: i64, members: &[&str], run: &str) -> RunIdentity {
    let person = crate::chat::room_turn::room_person_id(chat, join_gen);
    RunIdentity {
        run_id: run.into(),
        session: format!("run:g:{}:{person}:acp:{chat}:", person.len()),
        members: members.iter().map(|m| (*m).to_owned()).collect(),
        person,
        ..guest_run("sam", chat)
    }
}

#[tokio::test]
async fn a_secret_is_refused_with_no_card_and_a_folder_outside_the_box_goes_to_the_owner() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    let who = sam("1:1:house:sam", "r1");
    let machine = resource::roots().kith[0].clone();
    for secret in [
        machine.join("secrets/env"),
        machine.join("serve/token"),
        machine.join("serve"),
        machine.clone(),
        PathBuf::from("/Users/nobody/proj/.claude/settings.json"),
        dirs::home_dir().unwrap().join(".zshrc"),
    ] {
        let reply = request(&r.hub, &who, &ask_for(&secret.to_string_lossy())).await;
        assert_eq!(reply["ok"], false, "{secret:?}: {reply}");
    }
    assert!(open_cards(&r).is_empty(), "a refusal makes no card");
    assert_eq!(request(&r.hub, &who, &ask_for("relative/x")).await["ok"], false);
    assert_eq!(
        request(&r.hub, &who, &json!({"kind": "path", "target": place(&r, "docs"), "reason": " "})).await["ok"],
        false
    );
    assert_eq!(
        request(&r.hub, &owner_run("s"), &ask_for(&place(&r, "docs"))).await["ok"],
        false,
        "an owner run isn't boxed"
    );

    let docs = place(&r, "Documents/x");
    let a = request(&r.hub, &who, &ask_for(&docs)).await;
    assert_eq!(a["carded"], true, "{a}");
    assert!(a["message"].as_str().unwrap().contains("End your turn"));
    let cards = open_cards(&r);
    assert_eq!(cards.len(), 1);
    let c = &cards[0];
    assert_eq!((c.approver.as_str(), c.tool.as_str(), c.person.as_str()), ("owner", "request_access", "sam"));
    assert_eq!(c.resource, format!("access:read:{docs}"));
    let entry = r.hub.store.entry(c.entry_id.as_ref().unwrap()).unwrap();
    assert!(entry.data["detail"].as_str().unwrap().contains(&docs), "the resolved path is shown");
    assert!(
        roles::offered(&entry.data, "task")
            && roles::offered(&entry.data, "always")
            && roles::offered(&entry.data, "deny")
            && !roles::offered(&entry.data, "allow"),
        "For this task, Always, Not now"
    );
    assert_eq!(entry.data["title"], "house asks for your x for Sam", "the folder's name, not its path");
    assert_eq!(entry.data["barTitle"], "x folder for Sam", "the approval bar's short title");
    assert_eq!(
        entry.data["waitingLine"],
        "Waiting on Owner \u{b7} x folder".replace(
            "Owner",
            entry.data["waitingLine"]
                .as_str()
                .unwrap()
                .split(" \u{b7} ")
                .next()
                .unwrap()
                .trim_start_matches("Waiting on ")
        )
    );
    assert!(
        entry.data["detail"].as_str().unwrap().ends_with(
            "For this task: house can read x for Sam, up to 24 hours. Always for Sam: whenever Sam asks house, until you take it away."
        ),
        "plain words under the buttons: {}",
        entry.data["detail"]
    );
    // A6: the same ask joins the card, a write ask is its own.
    request(&r.hub, &who, &ask_for(&docs)).await;
    assert_eq!(open_cards(&r).len(), 1);
    request(&r.hub, &who, &json!({"kind": "path", "target": docs, "reason": "edit", "write": true})).await;
    assert_eq!(open_cards(&r).len(), 2);
    // A link is resolved: a path through it shows where it really goes.
    let link = std::fs::canonicalize(&r.dir).unwrap().join("lnk");
    std::os::unix::fs::symlink(machine.join("secrets"), &link).unwrap();
    assert_eq!(request(&r.hub, &who, &ask_for(&link.to_string_lossy())).await["ok"], false, "a link into secrets");
}

#[tokio::test]
async fn a_yes_once_widens_the_next_activation_only_and_a_parallel_consume_has_one_winner() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    let docs = place(&r, "docs");
    let who = sam("1:1:house:sam", "r1");
    request(&r.hub, &who, &ask_for(&docs)).await;
    let card = open_cards(&r).pop().unwrap();
    // Nothing is granted while the card is open, and the run that asked gets nothing mid-run.
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam", "early")).await["grants"]["read"], json!([]));
    reply(&r, &card, "allow");
    let granted = r.hub.store.card(&card.id).unwrap();
    assert_eq!((granted.state, granted.scope.as_str()), (CardState::Approved, "once"));
    assert!(granted.answered_parked, "owed to the session at its next activation");

    // C8: another thread of the same person can't take it.
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam-other", "other")).await["grants"]["read"], json!([]));
    // L3: two launches race for one grant: exactly one gets it.
    let (ia, ib) = (sam("1:1:house:sam", "next-a"), sam("1:1:house:sam", "next-b"));
    let (a, b) = tokio::join!(consume(&r.hub, &ia), consume(&r.hub, &ib));
    let wins = [&a, &b].iter().filter(|v| v["grants"]["read"] == json!([docs])).count();
    assert_eq!(wins, 1, "{a} {b}");
    // The activation after that has nothing, and the card is spent but still owed its resume (C7).
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam", "after")).await["grants"]["read"], json!([]));
    let used = r.hub.store.card(&card.id).unwrap();
    assert_eq!(used.state, CardState::Used);
    assert_eq!(r.hub.store.cards_owed_in("run:1:1:house:sam", now_ms()).len(), 1);
    // A run takes its access once: a second call of the same token (a helper) gets nothing.
    assert_eq!(consume(&r.hub, &ia).await["ok"], false);
}

#[tokio::test]
async fn an_app_chats_activation_reserves_a_once_grant_and_a_failed_load_leaves_it_for_the_next() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    let docs = place(&r, "docs");
    request(&r.hub, &sam("1:1:house:sam", "r1"), &ask_for(&docs)).await;
    let card = open_cards(&r).pop().unwrap();
    reply(&r, &card, "allow");

    // The launch is handed the grant, and nothing is taken yet: the session/load that follows fails.
    let failed = access::Reservation::open("rsv-load-1", Vec::new());
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam", "rsv-load-1")).await["grants"]["read"], json!([docs]));
    // While it is reserved, no other launch of the session gets it (L3): not a one-shot, not another app activation.
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam", "rsv-oneshot")).await["grants"]["read"], json!([]));
    let other = access::Reservation::open("rsv-load-2", Vec::new());
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam", "rsv-load-2")).await["grants"]["read"], json!([]));
    drop(other);
    assert_eq!(r.hub.store.card(&card.id).unwrap().state, CardState::Approved);
    drop(failed);

    // The next activation still gets it, and its commit takes it.
    let next = access::Reservation::open("rsv-load-3", Vec::new());
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam", "rsv-load-3")).await["grants"]["read"], json!([docs]));
    let holds = next.commit(&r.hub.store);
    assert_eq!(holds, std::slice::from_ref(&card.id));
    assert_eq!(r.hub.store.card(&card.id).unwrap().state, CardState::Used);
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam", "rsv-after")).await["grants"]["read"], json!([]));

    // The loaded session keeps it on its later turns: the launch of each is handed it again, and only to that session.
    let turn = access::Reservation::open("rsv-turn-2", holds.clone());
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam", "rsv-turn-2")).await["grants"]["read"], json!([docs]));
    assert_eq!(turn.commit(&r.hub.store), holds);
    let elsewhere = access::Reservation::open("rsv-elsewhere", holds);
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam-other", "rsv-elsewhere")).await["grants"]["read"], json!([]));
    drop(elsewhere);
}

#[tokio::test]
async fn an_expired_or_denied_card_grants_nothing() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    let (a, b) = (place(&r, "a"), place(&r, "b"));
    let who = sam("1:1:house:sam", "r1");
    request(&r.hub, &who, &ask_for(&a)).await;
    request(&r.hub, &who, &ask_for(&b)).await;
    let cards = open_cards(&r);
    let (ca, cb) = (
        cards.iter().find(|c| c.resource.ends_with("/a")).unwrap(),
        cards.iter().find(|c| c.resource.ends_with("/b")).unwrap(),
    );
    reply(&r, ca, "deny");
    reply(&r, cb, "allow");
    r.hub.store.cards_sweep(now_ms() + 25 * 3_600_000).unwrap();
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam", "n")).await["grants"]["read"], json!([]));
}

#[tokio::test]
async fn an_always_persists_in_kith_auth_and_survives_every_activation_and_a_revoke_voids_it() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    let (docs, site) = (place(&r, "docs"), "pypi.org");
    let who = sam("1:1:house:sam", "r1");
    request(&r.hub, &who, &ask_for(&docs)).await;
    request(&r.hub, &who, &json!({"kind": "domain", "target": site, "reason": "pip"})).await;
    for card in open_cards(&r) {
        reply(&r, &card, "always");
    }
    // The kith-auth write runs in the background.
    for _ in 0..200 {
        if r.hub.store.cards_open(None).is_empty()
            && roles::resolve("sam", "house")
                .await
                .is_some_and(|v| v["access"]["read"] == json!([docs]) && v["access"]["domains"] == json!([site]))
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let held = roles::resolve("sam", "house").await.unwrap();
    assert_eq!((held["access"]["read"].clone(), held["access"]["domains"].clone()), (json!([docs]), json!([site])));
    for run in ["a", "b", "c"] {
        let g = consume(&r.hub, &sam("1:1:house:sam", run)).await;
        assert_eq!(
            (g["grants"]["read"].clone(), g["grants"]["domains"].clone()),
            (json!([docs]), json!([site])),
            "run {run}"
        );
    }
    // Another room of the same person holds it too: it is the membership's, not the session's.
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam-2", "d")).await["grants"]["read"], json!([docs]));
    // A7: taken away, void at the next consume.
    let bin = crate::remote::account::bin().await.unwrap();
    assert!(crate::channels::hq::output(&bin, &["person", "sam", "--rm"]).await.unwrap().status.success());
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam", "e")).await["ok"], false, "a removed person's grants are void");
}

#[tokio::test]
async fn kith_auth_refuses_secrets_rule_w_the_owner_and_non_members_for_an_always() {
    let r = Rig::new().await;
    let _sam = joined(&r, "guest").await;
    let bin = crate::remote::account::bin().await.unwrap();
    let run = |args: Vec<String>| {
        let bin = bin.clone();
        async move {
            let a: Vec<&str> = args.iter().map(String::as_str).collect();
            crate::channels::hq::output(&bin, &a).await.unwrap().status.success()
        }
    };
    let docs = place(&r, "docs");
    let w = |p: &str| vec!["access".into(), "house".into(), "sam".into(), "read".into(), p.into()];
    assert!(run(w(&docs)).await, "a plain folder goes in");
    // kith-auth judges by the folders of its own environment, which the rig points at its temp state folder
    let secrets = std::fs::canonicalize(&r.dir).unwrap().join("state/secrets");
    for bad in [
        secrets.to_string_lossy().into_owned(),
        "/Users/x/p/.claude/settings.json".into(),
        dirs::home_dir().unwrap().join(".zshrc").display().to_string(),
        "rel".into(),
    ] {
        assert!(!run(w(&bad)).await, "{bad} must be refused");
    }
    assert!(!run(vec!["access".into(), "house".into(), "sam".into(), "domain".into(), "*.org".into()]).await);
    assert!(
        !run(vec!["access".into(), "house".into(), "nobody".into(), "read".into(), docs.clone()]).await,
        "not a person"
    );
    assert!(
        !run(vec!["access".into(), "money".into(), "sam".into(), "read".into(), docs.clone()]).await,
        "no row for that agent"
    );
    let held = roles::resolve("sam", "house").await.unwrap();
    assert_eq!(held["access"]["read"], json!([docs]), "only the plain folder was written");
}

/// F4: someone who uses the agent through the everyone row has no membership of their own, so kith-auth can't keep an
/// always for them. The yes stays a once grant, and the card says so instead of reading "Always allowed".
#[tokio::test]
async fn an_always_kith_auth_refuses_stays_once_and_the_card_tells_the_owner() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    assert!(r.auth_ok(&["member", "house", "*", "preset=guest"]));
    assert!(r.auth_ok(&["member", "house", "sam", "--rm"]));
    assert!(r.allowed("sam", "house"), "sam still uses house, through the everyone row");
    let docs = place(&r, "docs");
    request(&r.hub, &sam("1:1:house:sam", "r1"), &ask_for(&docs)).await;
    let card = open_cards(&r).pop().expect("a card for the owner");
    reply(&r, &card, "always");
    let entry = || r.hub.store.entry(card.entry_id.as_ref().unwrap()).unwrap().data;
    for _ in 0..200 {
        if entry()["outcome"].is_string() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let data = entry();
    let said = data["outcome"].as_str().expect("the card says what became of the always");
    assert!(said.starts_with("Allowed once only"), "{said}");
    assert!(said.contains("no membership of their own"), "and why: {said}");
    assert!(!said.contains("kith-auth:"), "{said}");
    assert_eq!((data["status"].as_str(), data["selected"].as_str()), (Some("answered"), Some("allow")));
    assert_eq!(r.hub.store.card(&card.id).unwrap().scope, "once");
    // It is a real once grant: the next activation gets it, the one after doesn't, and nothing was kept.
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam", "n1")).await["grants"]["read"], json!([docs]));
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam", "n2")).await["grants"]["read"], json!([]));
    assert_eq!(roles::resolve("sam", "house").await.unwrap()["access"]["read"], json!([]));
}

/// An always kept as asked has no outcome note: the apps say "Always allowed" from the option.
#[tokio::test]
async fn a_kept_always_has_no_outcome_note() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    let docs = place(&r, "docs");
    request(&r.hub, &sam("1:1:house:sam", "r1"), &ask_for(&docs)).await;
    let card = open_cards(&r).pop().unwrap();
    reply(&r, &card, "always");
    for _ in 0..200 {
        if r.hub.store.card(&card.id).is_some_and(|c| c.state == CardState::Used) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let data = r.hub.store.entry(card.entry_id.as_ref().unwrap()).unwrap().data;
    assert_eq!((data["selected"].as_str(), data["outcome"].is_null()), (Some("always"), true), "{data}");
}

/// The entry of an always card once kith-auth has answered: kept (the card is used) or kept once (it has an outcome).
async fn settled(r: &Rig, card: &Card) -> Value {
    for _ in 0..200 {
        let data = r.hub.store.entry(card.entry_id.as_ref().unwrap()).unwrap().data;
        if r.hub.store.card(&card.id).is_some_and(|c| c.state == CardState::Used) || data["outcome"].is_string() {
            return data;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the always never settled");
}

/// M3: kith-auth writes who approved an always, in the same step as the check that they may. The owner's yes reads
/// "owner" in the ledger; a person who is no longer a member of the agent by then gets a once grant, and the card says why.
#[tokio::test]
async fn an_always_records_who_approved_it_and_a_person_who_is_no_member_now_gets_once() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    let approved_by = |target: &str| {
        let ledger: Value =
            serde_json::from_str(&r.auth(&["ledger", "--person", "sam", "--agent", "house", "--json"])).unwrap();
        let rows = ledger.as_array().cloned().unwrap_or_default();
        rows.into_iter().find(|e| e["target"] == json!(target)).map(|e| e["approved_by"].clone())
    };

    let docs = place(&r, "docs");
    request(&r.hub, &sam("1:1:house:sam", "r1"), &ask_for(&docs)).await;
    let card = open_cards(&r).pop().unwrap();
    reply(&r, &card, "always");
    assert!(settled(&r, &card).await["outcome"].is_null());
    assert_eq!(approved_by(&docs), Some(json!("owner")));

    // Escape cards are the owner's to answer today, so the store records the yes and the host passes the approver
    // as it would for a person's (`--by sam`). Sam is a guest of house, so kith-auth won't keep it.
    let notes = place(&r, "notes");
    request(&r.hub, &sam("1:1:house:sam", "r2"), &ask_for(&notes)).await;
    let card = open_cards(&r).pop().unwrap();
    r.hub.store.card_answer(&card.id, true, "always", "sam", None, now_ms(), false).unwrap();
    access::answered(&r.hub, &card, true, Some("always"), Some("sam"));
    let said = settled(&r, &card).await["outcome"].as_str().expect("an outcome").to_owned();
    assert!(said.starts_with("Allowed once only") && said.contains("not a member of house now"), "{said}");
    assert_eq!(r.hub.store.card(&card.id).unwrap().scope, "once");
    assert_eq!(approved_by(&notes), None, "nothing was kept");
}

/// The grants ledger (`accessLedger`), narrowed to an agent or a person, and taking one entry away by its key
/// (`removeGrant`): the next run of that person no longer gets it, and the others stay.
#[tokio::test]
async fn the_owner_reads_the_grants_ledger_and_a_removed_grant_is_gone_from_the_next_run() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    let (docs, notes) = (place(&r, "docs"), place(&r, "notes"));
    let before = now_ms();
    assert!(r.auth_ok(&["access", "house", "sam", "read", &docs]));
    assert!(r.auth_ok(&["access", "house", "sam", "write", &notes]));
    assert!(r.auth_ok(&["access", "house", "sam", "domain", "pypi.org"]));
    assert!(r.auth_ok(&["grant", "house@sam", "notion", "notion/sam"]));
    let call = |method: &'static str, body: Value| {
        let hub = r.hub.clone();
        async move { dispatch(&hub, &Caller::Local, method, body).await }
    };
    let listed = call("accessLedger", json!({"agent": "house"})).await.unwrap();
    let grants = listed["grants"].as_array().unwrap();
    let mut seen: Vec<_> = grants
        .iter()
        .map(|g| (g["person"].as_str().unwrap(), g["kind"].as_str().unwrap(), g["target"].as_str().unwrap()))
        .collect();
    seen.sort_unstable();
    assert_eq!(
        seen,
        sorted_tuples(vec![
            ("sam", "domain", "pypi.org"),
            ("sam", "read", docs.as_str()),
            ("sam", "service", "notion/sam"),
            ("sam", "write", notes.as_str())
        ])
    );
    assert!(grants.iter().all(|g| g["name"] == "Sam" && g["agent"] == "house"), "{listed}");
    let key = |g: &Value| format!("{}:house:sam:{}", g["kind"].as_str().unwrap(), g["target"].as_str().unwrap());
    assert!(grants.iter().all(|g| g["key"] == key(g).as_str()), "{listed}");
    let access = grants.iter().filter(|g| g["kind"] != "service");
    assert!(access.clone().all(|g| g["since"].as_i64().is_some_and(|t| t >= before)), "{listed}");
    assert_eq!(call("accessLedger", json!({"person": "sam"})).await.unwrap(), listed);
    assert_eq!(call("accessLedger", json!({})).await.unwrap(), listed);
    assert_eq!(call("accessLedger", json!({"agent": "nowhere"})).await.unwrap(), json!({"grants": []}));

    let docs_key = format!("read:house:sam:{docs}");
    let gone = call("removeGrant", json!({"kind": "read", "key": docs_key})).await.unwrap();
    assert_eq!(gone["removed"]["target"], docs.as_str(), "{gone}");
    let next = consume(&r.hub, &sam("1:1:house:sam", "ledger-next")).await;
    assert_eq!(next["grants"]["read"], json!([]), "{next}");
    assert_eq!(
        (next["grants"]["write"].clone(), next["grants"]["domains"].clone()),
        (json!([notes]), json!(["pypi.org"]))
    );
    let gone = call("removeGrant", json!({"kind": "service", "key": "service:house:sam:notion/sam"})).await.unwrap();
    assert_eq!(gone["removed"]["kind"], "service", "{gone}");
    assert_eq!(r.auth(&["granted", "--for", "house@sam", "notion"]).trim(), "");

    for bad in [
        json!({"kind": "read", "key": docs_key}),
        json!({"kind": "exec", "key": format!("write:house:sam:{notes}")}),
        json!({"kind": "domain", "key": format!("write:house:sam:{notes}")}),
        json!({"kind": "write"}),
    ] {
        assert!(call("removeGrant", bad.clone()).await.is_err(), "{bad}");
    }
    for bad in [json!({"person": "--rm"}), json!({"agent": ""}), json!({"agent": 3})] {
        assert!(call("accessLedger", bad.clone()).await.is_err(), "{bad}");
    }
    assert_eq!(call("accessLedger", json!({"agent": "house"})).await.unwrap()["grants"].as_array().unwrap().len(), 2);
}

/// A member can't read the ledger or take a grant back (both are owner-only).
#[tokio::test]
async fn a_member_cant_read_the_ledger_or_remove_a_grant() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let sam_phone = joined(&r, "guest").await;
    assert!(r.auth_ok(&["access", "house", "sam", "domain", "pypi.org"]));
    for (method, body) in [
        ("accessLedger", json!({"person": "sam"})),
        ("removeGrant", json!({"kind": "domain", "key": "domain:house:sam:pypi.org"})),
        ("addGuestSite", json!({"agent": "house", "host": "example.org"})),
    ] {
        assert!(dispatch(&r.hub, &sam_phone, method, body).await.is_err(), "{method}");
    }
    let ledger = r.auth(&["ledger", "--json"]);
    assert!(ledger.contains("pypi.org") && !ledger.contains("example.org"), "unchanged: {ledger}");
}

/// `addGuestSite`: a name or a pasted address, kept once for every guest of the agent; one the package declares is answered
/// as it is.
#[tokio::test]
async fn the_owner_adds_a_site_guests_may_connect_to() {
    let r = Rig::new().await;
    let package = r.dir.join("home").join("agents").join("house").join("capabilities.yaml");
    std::fs::write(package, "guest_domains: [declared.example.com]\n").unwrap();
    let call = |body: Value| {
        let hub = r.hub.clone();
        async move { dispatch(&hub, &Caller::Local, "addGuestSite", body).await }
    };
    let listed = || r.auth(&["agent-access", "house", "--json"]);

    let added = call(json!({"agent": "house", "host": "https://Docs.Example.org/page?q=1"})).await.unwrap();
    assert_eq!(added["added"]["key"], "domain:house:*:docs.example.org", "{added}");
    assert_eq!(added["added"]["approved_by"], "owner", "{added}");
    let again = call(json!({"agent": "house", "host": "docs.example.org"})).await.unwrap();
    assert_eq!(again, added);

    let declared = call(json!({"agent": "house", "host": "declared.example.com"})).await.unwrap();
    assert_eq!(declared["added"]["approved_by"], "package", "{declared}");
    let kept: Value = serde_json::from_str(&listed()).unwrap();
    assert_eq!(
        kept,
        json!([{"domain": "declared.example.com", "by": "package"}, {"domain": "docs.example.org", "by": "owner"}])
    );

    for bad in [
        json!({"agent": "nobody", "host": "example.org"}),
        json!({"agent": "../house", "host": "example.org"}),
        json!({"agent": "house", "host": "*.example.org"}),
        json!({"agent": "house", "host": "printer.local"}),
        json!({"agent": "house"}),
    ] {
        assert!(call(bad.clone()).await.is_err(), "{bad}");
    }
    assert_eq!(serde_json::from_str::<Value>(&listed()).unwrap(), kept, "nothing was written");
}

fn sorted_tuples<'a>(mut v: Vec<(&'a str, &'a str, &'a str)>) -> Vec<(&'a str, &'a str, &'a str)> {
    v.sort_unstable();
    v
}

/// The shared layout (no `~/.kith`): the secrets folder is the config folder itself. The kernel (`whole_secret_paths`) and the
/// host (`holds_secrets_folder`) must refuse the same grants: the folder, below it, and any folder above it.
#[test]
fn the_shared_config_folder_is_refused_whole_by_both_sides() {
    let cfg = "/home/u/.config/kith";
    let roots = resource::Roots {
        kith: vec![PathBuf::from(cfg)],
        secrets_folder: vec![PathBuf::from(cfg)],
        ..Default::default()
    };
    let probes = [
        (cfg, true),
        ("/home/u/.config/kith/anything", true),
        ("/home/u/.config", true),
        ("/home/u", true),
        ("/", true),
        ("/home/u/.config/kithx", false),
        ("/home/u/.config/other", false),
        ("/home/u/docs", false),
    ];
    let script = format!(
        "import sys, json; sys.path.insert(0, 'kernel/lib'); import kith_guard as g\n\
         s = g.whole_secret_paths(['{cfg}'], '{cfg}', '{cfg}')\n\
         print(json.dumps([any(g.covers(x, p) or g.holds(p, x) for x in s) for p in json.loads(sys.argv[1])]))"
    );
    let paths: Vec<&str> = probes.iter().map(|p| p.0).collect();
    let out = std::process::Command::new("python3")
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .args(["-I", "-c", &script, &serde_json::to_string(&paths).unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let kernel: Vec<bool> = serde_json::from_slice(&out.stdout).unwrap();
    for ((p, want), k) in probes.iter().zip(kernel) {
        assert_eq!(resource::holds_secrets_folder(Path::new(p), &roots), *want, "host: {p}");
        assert_eq!(k, *want, "kernel: {p}");
    }
}

/// "For this task": a yes kept 24 hours from the answer, handed to every activation of the conversation, never used up.
#[tokio::test]
async fn a_task_yes_is_handed_to_every_activation_until_24_hours_and_a_revoke_ends_it_and_an_undo_brings_it_back() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    let docs = place(&r, "docs");
    let who = sam("1:1:house:sam", "task-r1");
    request(&r.hub, &who, &ask_for(&docs)).await;
    let card = open_cards(&r).pop().unwrap();
    reply(&r, &card, "task");
    let granted = r.hub.store.card(&card.id).unwrap();
    assert_eq!((granted.state, granted.scope.as_str(), granted.allowed), (CardState::Approved, "task", Some(true)));
    assert_eq!(granted.deadline, granted.answered_at.unwrap() + access::TASK_MS, "24 hours from the yes");
    assert!(granted.answered_parked, "the session is still owed its resume");

    // Every activation gets it again; a once grant would have been used up by the first.
    for run in ["task-a", "task-b", "task-c"] {
        assert_eq!(consume(&r.hub, &sam("1:1:house:sam", run)).await["grants"]["read"], json!([docs]), "{run}");
    }
    assert_eq!(r.hub.store.card(&card.id).unwrap().state, CardState::Approved, "never consumed");
    // A reserving app activation holds nothing of it back from the next one either.
    let turn = access::Reservation::open("task-t-1", Vec::new());
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam", "task-t-1")).await["grants"]["read"], json!([docs]));
    assert!(turn.commit(&r.hub.store).is_empty(), "a task yes is not a once grant the session carries");
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam", "task-t-2")).await["grants"]["read"], json!([docs]));
    // Only its own conversation, and a second ask for the same place sees the live yes and asks nobody.
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam-other", "task-o")).await["grants"]["read"], json!([]));
    let again = request(&r.hub, &who, &ask_for(&docs)).await;
    assert!(again["message"].as_str().unwrap().contains("already approved"), "{again}");
    assert_eq!(open_cards(&r), Vec::<Card>::new());

    // A revoke stops it (the card is kept), an undo inside the window brings it back.
    dispatch(&r.hub, &Caller::Local, "revokePerson", json!({"personId": "sam"})).await.unwrap();
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam", "task-revoked")).await["ok"], false);
    assert_eq!(r.hub.store.card(&card.id).unwrap().state, CardState::Approved);
    dispatch(&r.hub, &Caller::Local, "unrevokePerson", json!({"personId": "sam"})).await.unwrap();
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam", "task-undone")).await["grants"]["read"], json!([docs]));

    // After the 24 hours it is no grant and the sweep closes it.
    let past = granted.deadline + 1;
    assert_eq!(r.hub.store.card_access_task("1:1:house:sam", past).unwrap(), Vec::<Card>::new());
    r.hub.store.cards_sweep(past).unwrap();
    assert_eq!(r.hub.store.card(&card.id).unwrap().state, CardState::Expired);
}

/// Allow once and Always are as they were: "task" is a third answer, and Not now grants nothing.
#[tokio::test]
async fn a_not_now_grants_nothing_and_a_secret_is_refused_before_any_card() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    let (a, b) = (place(&r, "a"), place(&r, "b"));
    let who = sam("1:1:house:sam", "task-r1");
    request(&r.hub, &who, &ask_for(&a)).await;
    let card = open_cards(&r).pop().unwrap();
    reply(&r, &card, "deny");
    assert_eq!(r.hub.store.card(&card.id).unwrap().scope, "once", "the scope is only set by a yes");
    assert_eq!(r.hub.store.card_access_task("1:1:house:sam", now_ms()).unwrap(), Vec::<Card>::new());
    // A task yes can't be given to a request the host refuses: there is no card to answer.
    let secret = resource::roots().kith[0].join("secrets/env");
    assert_eq!(request(&r.hub, &who, &ask_for(&secret.to_string_lossy())).await["ok"], false);
    assert_eq!(open_cards(&r), Vec::<Card>::new());
    // A link moved since the yes makes the path a different place: the grant isn't handed out.
    request(&r.hub, &who, &ask_for(&b)).await;
    let card = open_cards(&r).pop().unwrap();
    reply(&r, &card, "task");
    std::fs::remove_dir_all(&b).unwrap();
    std::os::unix::fs::symlink(resource::roots().kith[0].join("secrets"), &b).unwrap();
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam", "task-moved")).await["grants"]["read"], json!([]));
}

/// A room run is for its whole basis: the yes counts only for the people named on the card.
#[tokio::test]
async fn a_task_yes_in_a_room_needs_every_person_of_the_run() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    let docs = place(&r, "docs");
    let asked = room_run("grp1", 3, &["sam"], "task-r1");
    request(&r.hub, &asked, &ask_for(&docs)).await;
    let card = open_cards(&r).pop().unwrap();
    assert_eq!(serde_json::from_str::<Value>(&card.input).unwrap()["for"], json!(["sam"]));
    reply(&r, &card, "task");
    let same = room_run("grp1", 3, &["sam"], "task-n1");
    assert_eq!(consume(&r.hub, &same).await["grants"]["read"], json!([docs]));
    let wider = room_run("grp1", 3, &["ann", "sam"], "task-n2");
    assert_eq!(consume(&r.hub, &wider).await["ok"], false, "ann was not asked about, and may not use the agent");
}

/// A revoke that is undone keeps a task grant (nothing is handed out while it lasts); a removal closes it for good.
#[tokio::test]
async fn a_removal_closes_a_task_yes_that_a_paused_revoke_kept() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    let docs = place(&r, "docs");
    request(&r.hub, &sam("1:1:house:sam", "task-r1"), &ask_for(&docs)).await;
    let card = open_cards(&r).pop().unwrap();
    reply(&r, &card, "task");
    dispatch(&r.hub, &Caller::Local, "revokePerson", json!({"personId": "sam"})).await.unwrap();
    assert_eq!(r.hub.store.card(&card.id).unwrap().state, CardState::Approved, "paused, not closed");
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam", "task-paused")).await["ok"], false);
    // What a removed person's sync does: forget what the revoke kept, then withdraw what they held.
    r.hub.store.forget_suspended("sam").unwrap();
    withdraw_person(&r.hub, "sam", None);
    assert_eq!(r.hub.store.card(&card.id).unwrap().state, CardState::Withdrawn);
    assert_eq!(r.hub.store.card_access_task("1:1:house:sam", now_ms()).unwrap(), Vec::<Card>::new());
}

/// The host holds a person suspended while the authority still says live (a revoke kith-auth refused, so only the host
/// cut): nothing is handed out, a task yes included, and an undo gives it back.
#[tokio::test]
async fn nothing_is_handed_out_while_the_host_holds_the_person_suspended() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    let docs = place(&r, "docs");
    request(&r.hub, &sam("1:1:house:sam", "task-h1"), &ask_for(&docs)).await;
    let card = open_cards(&r).pop().unwrap();
    reply(&r, &card, "task");
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam", "task-h2")).await["grants"]["read"], json!([docs]));
    r.hub.store.suspend_person("sam").unwrap();
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam", "task-h3")).await["ok"], false);
    let room = room_run("grp1", 3, &["sam"], "task-h4");
    assert_eq!(consume(&r.hub, &room).await["ok"], false, "a person of a room run counts too");
    r.hub.store.restore_person("sam").unwrap();
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam", "task-h5")).await["grants"]["read"], json!([docs]));
}

/// A removal and a re-add of the same id is a new stay: the old yes is not handed to it.
#[tokio::test]
async fn a_task_yes_does_not_carry_over_to_a_re_added_person() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    let docs = place(&r, "docs");
    request(&r.hub, &sam("1:1:house:sam", "task-s1"), &ask_for(&docs)).await;
    let card = open_cards(&r).pop().unwrap();
    reply(&r, &card, "task");
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam", "task-s2")).await["grants"]["read"], json!([docs]));
    // Removed while not suspended, so nothing withdrew the card; then the same id comes back.
    r.hub.store.delete_person("sam").unwrap();
    tokio::time::sleep(Duration::from_millis(5)).await;
    r.hub.store.put_person("sam", "Sam").unwrap();
    assert_eq!(consume(&r.hub, &sam("1:1:house:sam", "task-s3")).await["grants"]["read"], json!([]));
    assert_eq!(r.hub.store.card(&card.id).unwrap().state, CardState::Approved);
}

#[test]
fn the_asker_waits_on_the_owner_and_the_folder() {
    assert_eq!(access::waiting_line("Kai", "access:read:/Users/kai/Music"), "Waiting on Kai \u{b7} Music folder");
    assert_eq!(
        access::waiting_line("Kai", "access:write:/Users/kai/Music/reels"),
        "Waiting on Kai \u{b7} reels folder"
    );
    assert_eq!(access::waiting_line("Kai", "access:domain:api.github.com"), "Waiting on Kai");
    assert_eq!(access::waiting_line("Kai", "other"), "Waiting on Kai");
}

// ---- a room's access card (the room's run has no person of its own: its token carries the basis)

/// A named room of the rig: its chat id, which a room run's token names as its room.
fn room_chat(r: &Rig, name: &str, bot: &str) -> String {
    let cfg: crate::store::BotConfig = serde_json::from_value(json!({
        "id": "", "kind": "group", "name": name, "members": [bot], "backend": "claude", "cwd": r.dir.to_string_lossy(),
        "permission": "default", "tasks": false, "connectors": [], "skills": [],
    }))
    .unwrap();
    r.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned()
}

/// I5, MUST 4, MUST 5: the card goes to the owner alone, names the room (never the `room-` id) and offers three answers.
#[tokio::test]
async fn a_room_card_is_the_owners_names_the_room_and_offers_no_always() {
    let r = Rig::new().await;
    let bot = r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    let chat = room_chat(&r, "Fragenizer", &bot);
    let docs = place(&r, "fragenizer");
    let run = room_run(&chat, 3, &["sam"], "r1");
    let said = request(&r.hub, &run, &ask_for(&docs)).await;
    assert_eq!(said["carded"], true, "{said}");
    let said = said["message"].as_str().unwrap();
    assert!(said.contains("applies to your next reply in this room, not this one"), "{said}");
    assert!(said.contains("don't name the path"), "{said}");
    let card = open_cards(&r).pop().unwrap();
    assert_eq!((card.person.as_str(), card.approver.as_str()), (run.person.as_str(), "owner"));
    assert_eq!(card.answerable_by, None, "only the owner answers a room's card, whoever is in it");
    let input: Value = serde_json::from_str(&card.input).unwrap();
    assert_eq!(input["room"], json!(chat), "the room, from the token");
    assert_eq!(input["for"], json!(["sam"]));
    let entry = r.hub.store.entry(card.entry_id.as_ref().unwrap()).unwrap();
    let d = &entry.data;
    assert_eq!(d["title"], "House asks for your fragenizer folder in Fragenizer");
    assert_eq!(d["barTitle"], "fragenizer folder in Fragenizer");
    assert_eq!(d["personName"], "Fragenizer", "the push heading names the room, not the room person");
    assert_eq!(d["waitingLine"].as_str().unwrap().split(" \u{b7} ").count(), 1, "no folder in what the room sees");
    assert!(d["waitingLine"].as_str().unwrap().starts_with("Waiting on "));
    let detail = d["detail"].as_str().unwrap();
    assert!(detail.contains("What House sends from it is posted in Fragenizer, where Sam sees."), "{detail}");
    assert!(detail.contains("Just this reply: House can use it for its next reply in Fragenizer."), "{detail}");
    assert!(!detail.contains("room-") && !d["title"].as_str().unwrap().contains("room-"));
    let names: Vec<&str> = d["options"].as_array().unwrap().iter().map(|o| o["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Just this reply", "For this task", "Not now"], "no Always, no job");
    assert!(!roles::offered(d, "always") && !roles::offered(d, "allow"));
}

/// The designer's names line and the three risk lines.
#[test]
fn the_risk_line_names_the_people_in_the_room() {
    assert_eq!(access::names_line(&["Lin".into()]), "Lin");
    assert_eq!(access::names_line(&["Lin".into(), "Tom".into()]), "Lin and Tom");
    assert_eq!(access::names_line(&["Lin".into(), "Tom".into(), "Sue".into()]), "Lin, Tom and Sue");
    let four: Vec<String> = ["Lin", "Tom", "Sue", "Ann"].map(String::from).into();
    assert_eq!(access::names_line(&four), "Lin, Tom and 2 more");
}

/// A card from before `input.room`: the room comes from the session's chat, else "this room", never the person's id.
#[tokio::test]
async fn an_old_room_card_names_the_room_from_its_session_or_not_at_all() {
    let r = Rig::new().await;
    let bot = r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    let chat = room_chat(&r, "Fragenizer", &bot);
    request(&r.hub, &room_run(&chat, 3, &["sam"], "r1"), &ask_for(&place(&r, "docs"))).await;
    let mut card = open_cards(&r).pop().unwrap();
    let mut input: Value = serde_json::from_str(&card.input).unwrap();
    input.as_object_mut().unwrap().remove("room");
    card.input = input.to_string();
    assert_eq!(access::room_facts(&r.hub, &card).0, "Fragenizer");
    card.session = "run:g:5:x:somewhere".into();
    assert_eq!(access::room_facts(&r.hub, &card).0, "this room");
}

/// The end-to-end row (I1-I4): ask from a room token, "For this task", and the next turn of that room gets the path.
/// A join (a new gen, so a new session) gets nothing from it; a leave (fewer people, same session) still does.
#[tokio::test]
async fn a_room_yes_for_the_task_reaches_the_next_room_turn_and_is_never_a_persons() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    let docs = place(&r, "docs");
    let first = room_run("grp1", 3, &["sam"], "t1");
    request(&r.hub, &first, &ask_for(&docs)).await;
    let card = open_cards(&r).pop().unwrap();
    reply(&r, &card, "task");
    // The yes is not withdrawn by the resume that follows it, and it makes no host-door launch for a room person.
    assert_eq!(resume::attempt(&r.hub, &card.id).await, resume::Step::Done);
    let kept = r.hub.store.card(&card.id).unwrap();
    assert_eq!((kept.state, kept.scope.as_str()), (CardState::Approved, "task"));
    assert!(r.hub.store.cards_awaiting_resume(now_ms()).is_empty(), "no resume is owed for a room card");
    assert!(r.hub.store.cards_unapplied().is_empty(), "and none is queued");
    // The next room turn of the same people takes it through consumeAccess.
    let next = consume(&r.hub, &room_run("grp1", 3, &["sam"], "t2")).await;
    assert_eq!(next["grants"]["read"], json!([docs]));
    // A join moved the gen: another session, so the earlier yes is out of reach.
    assert_eq!(consume(&r.hub, &room_run("grp1", 4, &["sam"], "t3")).await["grants"]["read"], json!([]));
    // Another room's turn gets nothing either.
    assert_eq!(consume(&r.hub, &room_run("grp2", 3, &["sam"], "t4")).await["grants"]["read"], json!([]));
    // Nothing was kept under a person: the card is the room person's and stays a task grant.
    assert_eq!(r.hub.store.card(&card.id).unwrap().person, first.person);
}

/// "Just this reply" is a once grant: the next room turn takes it, a second turn does not get it again.
#[tokio::test]
async fn a_room_once_yes_is_used_up_by_the_next_turn_and_only_for_the_people_asked_about() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    let docs = place(&r, "docs");
    request(&r.hub, &room_run("grp1", 3, &["sam"], "o1"), &ask_for(&docs)).await;
    let card = open_cards(&r).pop().unwrap();
    reply(&r, &card, "once");
    assert_eq!(r.hub.store.card(&card.id).unwrap().state, CardState::Approved, "the resume didn't withdraw it");
    // Not this turn's people: nothing, and the grant is not handed to a wider room.
    let wider = consume(&r.hub, &room_run("grp1", 3, &["ann", "sam"], "o2")).await;
    assert_eq!(wider["ok"], false);
    assert_eq!(consume(&r.hub, &room_run("grp1", 3, &["sam"], "o3")).await["grants"]["read"], json!([docs]));
    assert_eq!(consume(&r.hub, &room_run("grp1", 3, &["sam"], "o4")).await["grants"]["read"], json!([]), "used up");
}

/// MUST 4 on the host side: an "always" that names a room's card is kept as the once grant it is.
#[tokio::test]
async fn an_always_for_a_room_card_is_never_recorded() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    request(&r.hub, &room_run("grp1", 3, &["sam"], "a1"), &ask_for(&place(&r, "docs"))).await;
    let card = open_cards(&r).pop().unwrap();
    access::answered(&r.hub, &card, true, Some("always"), Some("owner"));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_ne!(r.hub.store.card(&card.id).unwrap().scope, "always");
}

/// SHOULD: after a no, the same ask in the same session opens no card and says no again.
#[tokio::test]
async fn a_no_in_a_room_is_final_for_that_session() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    let docs = place(&r, "docs");
    let run = room_run("grp1", 3, &["sam"], "d1");
    request(&r.hub, &run, &ask_for(&docs)).await;
    let card = open_cards(&r).pop().unwrap();
    reply(&r, &card, "deny");
    let again = request(&r.hub, &room_run("grp1", 3, &["sam"], "d2"), &ask_for(&docs)).await;
    assert_eq!(again["ok"], false, "{again}");
    let said = again["error"].as_str().unwrap();
    assert!(
        said.contains("said no to") && said.contains("for this room") && said.contains("without naming it"),
        "{said}"
    );
    assert!(open_cards(&r).is_empty(), "no new card");
    // A later join is another session: it asks afresh.
    assert_eq!(request(&r.hub, &room_run("grp1", 4, &["sam"], "d3"), &ask_for(&docs)).await["carded"], true);
}

/// A guest's own (1:1) escape card is what it was: the person's id, "Always for", the job-less three answers.
#[tokio::test]
async fn a_guests_own_card_keeps_its_always() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    request(&r.hub, &sam("1:1:house:sam", "own-1"), &ask_for(&place(&r, "docs"))).await;
    let card = open_cards(&r).pop().unwrap();
    let entry = r.hub.store.entry(card.entry_id.as_ref().unwrap()).unwrap();
    assert!(roles::offered(&entry.data, "always") && roles::offered(&entry.data, "task"));
}

// ---- a leave withdraws the open room cards that name the leaver (chat/room_people.rs `commit`)

fn leave(r: &Rig, room: &str, ids: &[&str]) {
    withdraw_room_cards_on_leave(&r.hub, room, &ids.iter().map(|i| (*i).to_owned()).collect::<Vec<_>>());
}

/// An open card for sam in grp1 is withdrawn and its entry closed when sam leaves grp1; a second leave changes nothing.
#[tokio::test]
async fn a_leave_withdraws_the_open_room_card_naming_the_leaver_and_only_that() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    request(&r.hub, &room_run("grp1", 3, &["sam", "ann"], "l1"), &ask_for(&place(&r, "a"))).await;
    request(&r.hub, &room_run("grp2", 3, &["sam"], "l2"), &ask_for(&place(&r, "b"))).await;
    let a = open_cards(&r).into_iter().find(|c| c.run_id.as_deref() == Some("l1")).unwrap();
    // Another room's leave, and a leaver the card doesn't name: both leave it open.
    leave(&r, "grp3", &["sam"]);
    leave(&r, "grp1", &["bob"]);
    assert_eq!(open_cards(&r).len(), 2);
    // A renamed person: any of their ids matches.
    leave(&r, "grp1", &["sam-old", "sam"]);
    assert_eq!(r.hub.store.card(&a.id).unwrap().state, CardState::Withdrawn);
    assert_eq!(open_cards(&r).len(), 1, "the other room's card is open still");
    let entry = r.hub.store.entry(a.entry_id.as_ref().unwrap()).unwrap();
    assert_eq!(entry.data["status"], "cancelled");
    leave(&r, "grp1", &["sam"]);
    assert_eq!(open_cards(&r).len(), 1);
}

/// An approved "For this task" card survives a leave: the narrower basis may still use it.
#[tokio::test]
async fn a_leave_keeps_an_approved_room_grant() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    let docs = place(&r, "docs");
    request(&r.hub, &room_run("grp1", 3, &["ann", "sam"], "k1"), &ask_for(&docs)).await;
    let card = open_cards(&r).pop().unwrap();
    reply(&r, &card, "task");
    leave(&r, "grp1", &["ann"]);
    assert_eq!(r.hub.store.card(&card.id).unwrap().state, CardState::Approved);
    assert_eq!(consume(&r.hub, &room_run("grp1", 3, &["sam"], "k2")).await["grants"]["read"], json!([docs]));
}

/// A card from before `input.room` is matched by the chat its session names, and by nothing else.
#[tokio::test]
async fn an_old_room_card_is_matched_by_its_session_chat() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let _sam = joined(&r, "guest").await;
    request(&r.hub, &room_run("grp1", 3, &["sam"], "o1"), &ask_for(&place(&r, "a"))).await;
    let mut card = open_cards(&r).pop().unwrap();
    assert_eq!(access::room_of(&card).as_deref(), Some("grp1"));
    let mut input: Value = serde_json::from_str(&card.input).unwrap();
    input.as_object_mut().unwrap().remove("room");
    card.input = input.to_string();
    assert_eq!(access::room_of(&card).as_deref(), Some("grp1"));
    card.session = "run:g:5:x:somewhere".into();
    assert_eq!(access::room_of(&card), None);
}
