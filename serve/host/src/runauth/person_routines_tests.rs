#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use crate::runauth::{AccessCall, Authorized, PeerInfo, ask_identity, authorize};
use std::cell::RefCell;
use std::collections::BTreeMap;

const NOW: i64 = 1_800_000_000_000;

/// The core a guest's call meets: each person's own jobs, and it fails the test on a `schedule.*` call with no `caller`.
#[derive(Default)]
struct Fake {
    /// `people.listPeople` rows.
    people: RefCell<Vec<Value>>,
    /// (agent, person) to that person's jobs.
    jobs: RefCell<BTreeMap<(String, String), Vec<Value>>>,
    /// Jobs the owner made: no caller reaches them.
    owners: Vec<Value>,
    calls: RefCell<Vec<(String, Value)>>,
    /// A core from before `caller`.
    old: bool,
}

fn row(id: &str, on: bool) -> Value {
    json!({"id": id, "owner": false, "bot_of": "", "revoked": false, "was": [],
           "agents": [{"agent": "echo", "role": "member", "via": "own", "routines": on}]})
}

impl Fake {
    fn new() -> Self {
        let f = Self { owners: vec![json!({"id": "owners-news"})], ..Self::default() };
        *f.people.borrow_mut() = vec![row("sam", true), row("amy", true)];
        f
    }

    fn answer(&self, method: &str, params: &Value) -> Answer {
        self.calls.borrow_mut().push((method.to_owned(), params.clone()));
        if method == "people.listPeople" {
            return Answer::Done(json!({"rows": *self.people.borrow()}));
        }
        assert!(method.starts_with("schedule."), "{method}");
        let person = params["caller"]["person"].as_str().unwrap_or_else(|| panic!("{method} without caller: {params}"));
        if self.old {
            return Answer::Refused(format!("kith-core: {method}: unknown param caller"));
        }
        let key = (params["agent"].as_str().unwrap().to_owned(), person.to_owned());
        let mut all = self.jobs.borrow_mut();
        let mine = all.entry(key).or_default();
        let id = params["id"].as_str().unwrap_or_default();
        match method {
            "schedule.jobs" => Answer::Done(json!({"jobs": *mine})),
            "schedule.put" => {
                let replaced = mine.iter().any(|j| j["id"] == id);
                mine.retain(|j| j["id"] != id);
                mine.push(params.clone());
                Answer::Done(json!({"ok": true, "replaced": replaced}))
            }
            "schedule.drop" => {
                let had = mine.len();
                mine.retain(|j| j["id"] != id);
                if mine.len() == had {
                    Answer::Refused(format!("kith-core: schedule: no job '{id}'"))
                } else {
                    Answer::Done(json!({"ok": true}))
                }
            }
            other => panic!("{other}"),
        }
    }

    fn run(&self, person: &str, args: Args) -> Value {
        let core = PersonCore { on: true, ask: |m: &str, p: &Value, _: bool| self.answer(m, p) };
        let mine = Mine { agent: "echo".into(), person: person.into() };
        run(&core, Call { mine, args }, NOW)
    }

    fn ids(&self, person: &str) -> Vec<String> {
        let all = self.jobs.borrow();
        let mine = all.get(&("echo".to_owned(), person.to_owned()));
        mine.map_or(vec![], |j| j.iter().map(|j| j["id"].as_str().unwrap().into()).collect())
    }

    fn schedule_calls(&self) -> usize {
        self.calls.borrow().iter().filter(|(m, _)| m.starts_with("schedule.")).count()
    }
}

fn add_when(id: &str, when: When) -> Args {
    Args::Add(Box::new(routines::AddArgs {
        task: "water the plants".into(),
        when,
        id: (!id.is_empty()).then(|| id.to_owned()),
        name: None,
        timeout: None,
    }))
}

fn daily() -> When {
    When::Cron { expr: "0 8 * * *".into(), tz: Some("Europe/Paris".into()) }
}

fn add(id: &str) -> Args {
    add_when(id, daily())
}

fn reason(v: &Value) -> &str {
    assert_eq!(v["ok"], false, "{v}");
    v["reason"].as_str().unwrap()
}

#[test]
fn a_guest_adds_lists_and_removes_their_own() {
    let core = Fake::new();
    let out = core.run("sam", add(""));
    assert_eq!(
        (out["ok"].clone(), out["id"].clone(), out["replaced"].clone()),
        (json!(true), json!("water-the-plants"), json!(false))
    );
    assert_eq!(core.run("sam", add("water-the-plants"))["replaced"], true);
    let listed = core.run("sam", Args::List);
    assert_eq!(listed["routines"][0]["id"], "water-the-plants");
    assert_eq!(core.run("sam", Args::Remove("water-the-plants".into()))["ok"], true);
    assert_eq!(reason(&core.run("sam", Args::Remove("water-the-plants".into()))), "not-found");
    for (method, params) in core.calls.borrow().iter().filter(|(m, _)| m.starts_with("schedule.")) {
        assert_eq!(params["caller"], json!({"person": "sam"}), "{method}");
        assert_eq!(params["agent"], "echo");
        for k in ["person", "model", "effort", "harness"] {
            assert!(params.get(k).is_none(), "{method} {k}");
        }
    }
}

#[test]
fn a_switch_off_a_share_gone_a_bot_and_the_owner_get_nothing() {
    let none = json!({"id": "sam", "owner": false, "bot_of": "", "revoked": false, "agents": []});
    let mut everyone = row("sam", true);
    everyone["agents"][0]["via"] = json!("everyone");
    let mut revoked = row("sam", true);
    revoked["revoked"] = json!(true);
    let mut bot = row("sam", true);
    bot["bot_of"] = json!("amy");
    let mut owner = row("sam", true);
    owner["owner"] = json!(true);
    let mut other_agent = row("sam", true);
    other_agent["agents"][0]["agent"] = json!("mel");
    for people in [
        vec![row("sam", false)],
        vec![none],
        vec![everyone],
        vec![revoked],
        vec![bot],
        vec![owner],
        vec![other_agent],
        vec![],
    ] {
        let core = Fake::new();
        *core.people.borrow_mut() = people.clone();
        for args in [add("a"), Args::List, Args::Remove("a".into())] {
            let out = core.run("sam", args);
            assert_eq!(reason(&out), "off", "{people:?}");
            assert_eq!(out["detail"], "routines are not turned on for you on this agent; the owner can turn them on");
        }
        assert_eq!(core.schedule_calls(), 0, "{people:?}");
    }
    // Off and on again: what was there is still theirs.
    let core = Fake::new();
    core.run("sam", add("a"));
    *core.people.borrow_mut() = vec![row("sam", false)];
    assert_eq!(reason(&core.run("sam", Args::List)), "off");
    *core.people.borrow_mut() = vec![row("sam", true)];
    assert_eq!(core.run("sam", Args::List)["routines"][0]["id"], "a");
}

#[test]
fn a_person_renamed_since_the_run_started_is_still_found() {
    let core = Fake::new();
    let mut now = row("samuel", true);
    now["was"] = json!(["sam"]);
    *core.people.borrow_mut() = vec![now];
    assert_eq!(core.run("sam", add("a"))["ok"], true);
}

#[test]
fn another_persons_and_the_owners_routines_are_as_if_they_did_not_exist() {
    let core = Fake::new();
    core.run("sam", add("plants"));
    assert_eq!(core.run("amy", Args::List)["routines"], json!([]));
    let theirs = core.run("amy", Args::Remove("plants".into()));
    let owners = core.run("amy", Args::Remove(core.owners[0]["id"].as_str().unwrap().into()));
    let nothing = core.run("amy", Args::Remove("never-was".into()));
    assert_eq!(theirs, nothing);
    assert_eq!(owners, nothing);
    // The same name is amy's own, and replaces nothing of sam's.
    assert_eq!(core.run("amy", add("plants"))["replaced"], false);
    assert_eq!(core.ids("sam"), ["plants"]);
}

#[test]
fn a_core_from_before_caller_is_sent_nothing_it_could_do_as_the_owner() {
    let core = Fake { old: true, ..Fake::new() };
    for args in [add("a"), Args::List, Args::Remove("a".into())] {
        assert_eq!(reason(&core.run("sam", args)), "unavailable");
    }
    assert!(core.run("sam", Args::List)["detail"].as_str().unwrap().contains("newer version"));
    // The fake checks `caller` on each; and no put follows a listing the core refused.
    assert!(core.calls.borrow().iter().all(|(m, _)| m != "schedule.put"));
}

#[test]
fn a_share_gone_after_the_switch_was_read_answers_as_the_switch_off() {
    let ask = |m: &str, _: &Value, _: bool| match m {
        "people.listPeople" => Answer::Done(json!({"rows": [row("sam", true)]})),
        _ => Answer::Refused("kith-core: schedule: no agent 'echo'".into()),
    };
    for args in [add("a"), Args::List, Args::Remove("a".into())] {
        let core = PersonCore { on: true, ask };
        let mine = Mine { agent: "echo".into(), person: "sam".into() };
        assert_eq!(reason(&run(&core, Call { mine, args }, NOW)), "off");
    }
}

#[test]
fn the_schedules_must_be_the_cores() {
    let core = PersonCore { on: false, ask: |_: &str, _: &Value, _: bool| -> Answer { panic!("asked") } };
    let mine = Mine { agent: "echo".into(), person: "sam".into() };
    assert_eq!(reason(&run(&core, Call { mine, args: Args::List }, NOW)), "unavailable");
}

#[test]
fn a_cron_names_its_zone_and_nothing_fires_under_five_minutes_apart() {
    let core = Fake::new();
    for tz in [None, Some("local".to_owned())] {
        let out = core.run("sam", add_when("a", When::Cron { expr: "0 8 * * *".into(), tz }));
        assert_eq!(reason(&out), "bad-input");
        assert!(out["detail"].as_str().unwrap().contains("ask them where they are"), "{out}");
    }
    let cron = |expr: &str| When::Cron { expr: expr.into(), tz: Some("UTC".into()) };
    for (when, why) in [
        (When::Every(299), "too-often"),
        (cron("* * * * *"), "too-often"),
        (cron("*/2 * * * *"), "too-often"),
        // A short gap after more fires than the first look takes.
        (cron("0,6,12,18,24,30,36,42,48,54,55 * * * *"), "too-often"),
        // Across midnight.
        (cron("0,58 0,23 * * *"), "too-often"),
        (When::At(NOW - 1), "past"),
        (cron("not a cron"), "bad-input"),
    ] {
        let shown = format!("{when:?}");
        assert_eq!(reason(&core.run("sam", add_when("a", when))), why, "{shown}");
    }
    assert_eq!(core.ids("sam"), Vec::<String>::new());
    for (n, when) in [When::Every(300), When::At(NOW + 60_000), cron("*/5 * * * *")].into_iter().enumerate() {
        assert_eq!(core.run("sam", add_when(&format!("a{n}"), when))["ok"], true);
    }
}

#[test]
fn an_id_the_core_would_not_take_is_refused() {
    let core = Fake::new();
    for id in ["x".repeat(41), "a.b".into(), "p3.a".into()] {
        assert_eq!(reason(&core.run("sam", add(&id))), "bad-input", "{id}");
    }
}

#[test]
fn a_share_keeps_twenty_and_replacing_one_is_always_allowed() {
    let core = Fake::new();
    for n in 0..PERSON_MAX {
        assert_eq!(core.run("sam", add(&format!("j{n}")))["ok"], true);
    }
    assert_eq!(reason(&core.run("sam", add("one-more"))), "cap");
    assert_eq!(core.run("sam", add("j3"))["replaced"], true);
    assert_eq!(core.run("amy", add("one-more"))["ok"], true);
}

#[test]
fn two_adds_at_once_at_the_cap_keep_it() {
    let jobs = Arc::new(Mutex::new((0..PERSON_MAX - 1).map(|n| json!({"id": format!("j{n}")})).collect::<Vec<_>>()));
    std::thread::scope(|s| {
        for id in ["x", "y"] {
            let jobs = jobs.clone();
            s.spawn(move || {
                let core = PersonCore {
                    on: true,
                    ask: |m: &str, p: &Value, _: bool| match m {
                        "people.listPeople" => Answer::Done(json!({"rows": [row("sam", true)]})),
                        "schedule.jobs" => {
                            let now = jobs.lock().unwrap().clone();
                            std::thread::sleep(std::time::Duration::from_millis(30));
                            Answer::Done(json!({"jobs": now}))
                        }
                        _ => {
                            jobs.lock().unwrap().push(p.clone());
                            Answer::Done(json!({}))
                        }
                    },
                };
                let mine = Mine { agent: "echo".into(), person: "sam".into() };
                run(&core, Call { mine, args: add(id) }, NOW)
            });
        }
    });
    assert_eq!(jobs.lock().unwrap().len(), PERSON_MAX);
}

// ---- who may ask

fn chat(person: &str) -> RunIdentity {
    RunIdentity {
        person: person.into(),
        agent: "echo".into(),
        room: Some(format!("1:1:echo:{person}")),
        run_id: format!("r-{person}"),
        scope: TokenScope::Guest,
        session: "s".into(),
        ..ask_identity("echo", "s", None)
    }
}

fn table() -> Arc<TokenTable> {
    Arc::new(TokenTable::with_ancestry(|peer, run| peer == run))
}

fn store() -> Store {
    let s = Store::open(std::path::Path::new(":memory:")).unwrap();
    s.put_person("sam", "Sam").unwrap();
    s
}

/// What the host answers one line of the run `grant` holds.
fn ask(t: &TokenTable, grant: &RunGrant, line: Value) -> Result<Authorized, Value> {
    let mut line = line;
    line["token"] = json!(grant.token);
    authorize(t, line.to_string().as_bytes(), PeerInfo { pid: Some(7) }).map_err(|r| match r {
        Response::Line(v) => v,
        other => panic!("not a line: {}", other.to_line()),
    })
}

fn granted(t: &Arc<TokenTable>, identity: RunIdentity) -> RunGrant {
    let grant = RunGrant::issue(t, identity).unwrap();
    grant.bind_local(7);
    grant
}

#[test]
fn only_a_guests_own_chat_is_given_a_key() {
    let (t, s) = (table(), store());
    let grant = granted(&t, chat("sam"));
    let own = "1:1:echo:sam";
    assert!(offer_to_chat(&s, &grant, "sam", "echo", "grp1", false).is_none(), "a group room");
    assert!(offer_to_chat(&s, &grant, "sam", "echo", own, true).is_none(), "another engine");
    assert!(offer_to_chat(&s, &grant, "bot-ab12", "echo", "1:1:echo:bot-ab12", false).is_none(), "a bot guest");
    assert!(offer_to_chat(&s, &grant, "room-grp1-9", "echo", own, false).is_none(), "a room person");
    let owner = granted(&t, RunIdentity { run_id: "o".into(), ..ask_identity("echo", "s", None) });
    assert!(offer_to_chat(&s, &owner, "sam", "echo", own, false).is_none(), "an owner grant");
    let (name, key) = offer_to_chat(&s, &grant, "sam", "echo", own, false).unwrap();
    assert_eq!(name, "KITH_RUN_ROUTINES");
    assert!(key.len() >= 32);
}

#[test]
fn the_call_is_the_tokens_person_and_agent_and_needs_the_runs_key() {
    let (t, s) = (table(), store());
    let grant = granted(&t, chat("sam"));
    let (_, key) = offer_to_chat(&s, &grant, "sam", "echo", "1:1:echo:sam", false).unwrap();
    for method in ["routineAdd", "routines", "routineRemove"] {
        let line = json!({"method": method, "key": key, "task": "t", "every": 600, "id": "x",
                          "agent": "mel", "person": "amy", "caller": {"person": "amy"}});
        let job = ask(&t, &grant, line).unwrap();
        let Some(AccessCall::PersonRoutine(call)) = job.access else { panic!("{method}: not a person's call") };
        assert_eq!(call.mine, Mine { agent: "echo".into(), person: "sam".into() }, "{method}");
    }
    // The token without the key (a helper inherits it), or with a wrong one.
    let other = granted(&t, chat("amy"));
    let (_, others) = other.offer_routines().unwrap();
    for bad in [Value::Null, json!("nope"), json!(others)] {
        let got = ask(&t, &grant, json!({"method": "routines", "key": bad})).unwrap_err();
        assert_eq!(got["reason"], "not-here", "{bad}");
    }
    // A run that was never offered them: a scheduled run, a channel thread, a resumed run.
    let plain = granted(&t, RunIdentity { run_id: "later".into(), ..chat("sam") });
    assert_eq!(ask(&t, &plain, json!({"method": "routines", "key": key})).unwrap_err()["reason"], "not-here");
    // A run that ended keeps no key.
    let run_id = grant.run_id().to_owned();
    drop(grant);
    assert!(!t.routine_keys.locked().contains_key(&run_id));
}

#[tokio::test]
async fn a_chat_keeps_its_tools_when_its_process_is_replaced() {
    let (t, s) = (table(), store());
    let grant = granted(&t, chat("sam"));
    let (_, key) = offer_to_chat(&s, &grant, "sam", "echo", "1:1:echo:sam", false).unwrap();
    grant.rebind_guest(8).await;
    let line = json!({"token": grant.token, "method": "routines", "key": key}).to_string();
    assert!(authorize(&t, line.as_bytes(), PeerInfo { pid: Some(8) }).is_ok());
    assert!(authorize(&t, line.as_bytes(), PeerInfo { pid: Some(7) }).is_err(), "the old process");
}

#[test]
fn a_room_and_a_room_person_are_told_so() {
    let t = table();
    for identity in [
        RunIdentity { room: Some("grp1".into()), ..chat("sam") },
        RunIdentity { room: Some("grp1".into()), members: vec!["sam".into()], ..chat("room-grp1-9") },
        RunIdentity { members: vec!["sam".into()], ..chat("sam") },
    ] {
        let grant = granted(&t, identity);
        let (_, key) = grant.offer_routines().unwrap();
        let got = ask(&t, &grant, json!({"method": "routines", "key": key})).unwrap_err();
        assert_eq!(got["reason"], "room", "{got}");
    }
}

// ---- with the real core

/// Add, list and remove as a guest against a real core with a real `auth.json` stepped into it, then the switch off.
#[cfg(unix)]
#[test]
fn add_list_remove_and_switch_off_on_a_real_core() {
    use std::process::Command;
    let dir = std::path::PathBuf::from("/tmp").join(format!("kpr-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
    let (home, machine) = (dir.join("home"), dir.join("machine"));
    let kernel = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../kernel").canonicalize().unwrap();
    for d in [&home.join("agents/house/role"), &machine] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(home.join("agents/house/role/agent.md"), "---\nname: house\n---\nbody\n").unwrap();
    let vars = [
        ("KITH_STATE", machine.to_string_lossy().into_owned()),
        ("KITH_HOME", home.to_string_lossy().into_owned()),
        ("KITH_AGENTS", home.join("agents").to_string_lossy().into_owned()),
    ];
    let lookup = |k: &str| vars.iter().find(|(n, _)| *n == k).map(|(_, v)| v.clone());
    let folders = kith_kernel::paths::paths(&home, &kernel, &lookup);
    std::fs::create_dir_all(&folders.secrets).unwrap();
    for args in [
        &["person", "kai", "owner"][..],
        &["person", "sam", "name=Sam"],
        &["member", "house", "sam"],
        &["person", "amy"],
        &["member", "house", "amy"],
    ] {
        let out = Command::new("python3")
            .arg(kernel.join("bin/kith-auth"))
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin")
            .env("HOME", &home)
            .env("KITH_AUTH", folders.secrets.join("auth.json"))
            .env("KITH_KERNEL", &kernel)
            .env("KITH_SERVE_DIR", dir.join("serve"))
            .envs(vars.iter().map(|(k, v)| (k, v)))
            .output()
            .unwrap();
        assert!(out.status.success(), "kith-auth {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }
    crate::core_front::step_authority_for_test(&folders, &kernel).expect("the authority step");
    let daemon = crate::core_front::serve_for_test(&folders);
    let say = |method: &str, params: Value| {
        crate::core_front::ask(&folders, method, &params).unwrap_or_else(|| panic!("{method}: no answer"));
    };
    let switch = |who: &str, off: bool| {
        say("people.routines", json!({"agent": "house", "person": who, "off": off, "viaSwitch": true}));
    };
    let core = PersonCore {
        on: true,
        ask: |method: &str, params: &Value, repeatable: bool| call_owner(&folders, method, params, repeatable),
    };
    let as_person = |who: &str, args: Args| {
        let mine = Mine { agent: "house".into(), person: who.into() };
        run(&core, Call { mine, args }, crate::store::now_ms())
    };
    let as_sam = |args: Args| as_person("sam", args);
    let listed_ids = |who: &str| -> Vec<Value> {
        as_person(who, Args::List)["routines"].as_array().unwrap().iter().map(|r| r["id"].clone()).collect()
    };
    // Removing `id` answers `who` exactly as removing an id that never was.
    let unknown_to = |who: &str, id: &str| {
        let got = as_person(who, Args::Remove(id.to_owned()));
        assert_eq!(got, as_person(who, Args::Remove("never-was".to_owned())), "{who} {id}");
        assert_eq!(reason(&got), "not-found");
    };
    let owners = || {
        let Answer::Done(v) = call_owner(&folders, "schedule.jobs", &json!({"agent": "house"}), true) else {
            panic!("the owner's listing")
        };
        v["jobs"].as_array().unwrap().iter().map(|j| j["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };

    assert_eq!(reason(&as_sam(Args::List)), "off", "off by default");
    switch("sam", false);
    switch("amy", false);
    let put = json!({"agent": "house", "id": "news", "cron": "0 7 * * *", "tz": "UTC", "task": "news"});
    say("schedule.put", put);
    let out = as_sam(add("plants"));
    assert_eq!(out["ok"], true, "{out}");
    assert_eq!(as_sam(add("plants"))["replaced"], true);
    assert_eq!(listed_ids("sam"), [json!("plants")]);
    // Another guest and the owner's job: not listed, not removable, and a put under the same name is one's own.
    assert_eq!(listed_ids("amy"), Vec::<Value>::new());
    unknown_to("amy", "plants");
    unknown_to("amy", "news");
    unknown_to("sam", "news");
    assert_eq!(as_person("amy", add("plants"))["replaced"], false);
    assert_eq!(as_sam(add("news"))["replaced"], false);
    assert!(owners().contains(&"news".to_owned()), "{:?}", owners());
    assert_eq!(as_sam(Args::Remove("news".into()))["ok"], true);
    assert!(owners().contains(&"news".to_owned()), "{:?}", owners());
    assert_eq!(as_sam(Args::Remove("plants".into()))["ok"], true);
    assert_eq!(listed_ids("sam"), Vec::<Value>::new());
    assert_eq!(listed_ids("amy"), [json!("plants")]);
    // The switch off.
    assert_eq!(as_sam(add("old"))["ok"], true);
    switch("sam", true);
    for args in [add("old"), Args::List, Args::Remove("old".into())] {
        assert_eq!(reason(&as_sam(args)), "off");
    }
    // Shared again: the old share's routine is not listed, not removable, and its name is free.
    say("people.revoke", json!({"agent": "house", "person": "sam", "viaSwitch": true}));
    say("people.grant", json!({"agent": "house", "person": "sam", "preset": "member", "viaSwitch": true}));
    switch("sam", false);
    assert_eq!(listed_ids("sam"), Vec::<Value>::new());
    unknown_to("sam", "old");
    assert_eq!(as_sam(add("old"))["replaced"], false);
    daemon.stop();
    let _ = std::fs::remove_dir_all(&dir);
}
