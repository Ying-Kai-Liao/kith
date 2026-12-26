//! A person's own jobs (design 2026-12-23-guest-routines): put, drop, pause and list for a caller, and the check when a
//! job fires and when its turn is claimed. Real core.db and authority tables.
#![allow(
    unknown_lints,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::assert_is_empty
)]

use kith_kernel::paths::Paths;
use kith_kernel::secrets::{Ctx, Sandbox, ServeDir};
use serde_json::{Value, json};
use tempfile::TempDir;

use super::fire::{run_now, tick};
use super::{call_with, edit, mac_id};
use crate::authority::call::call_with as authority;
use crate::conversations::{claims, sched_run};
use crate::cutover::state::{self, Phase, Switch};
use crate::db::Core;
use crate::layout::Layout;
use crate::tests::{machine, open_all, paths};

const NOW: i64 = 1_800_000_000_000;
const MIN: i64 = 60_000;

struct Rig {
    _t: TempDir,
    p: Paths,
    core: Core,
    ctx: Ctx,
}

impl Rig {
    /// `kai` owns; `sam` and `amy` have `mel` with routines on.
    fn new() -> Self {
        let (t, m) = machine();
        let mut p = paths(&m);
        p.agents = m.join("agents");
        p.state = m.join("state");
        p.secrets = m.join("secrets");
        for a in ["mel", "ops"] {
            let d = p.agents.join(a).join("role");
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("agent.md"), format!("---\nname: {a}\n---\n")).unwrap();
        }
        let mut core = open_all(&Layout::new(&m)).with_folders(&p);
        claims::reconcile(&mut core, &[], &[], i64::MAX, 1).unwrap();
        let ctx = Ctx {
            auth: m.join("secrets/auth.json"),
            agents: p.agents.clone(),
            kernel: m.join("kernel"),
            person: None,
            now_ms: 1_800_000_000_000.0,
            sandbox: Sandbox::Fixed(false),
            serve: ServeDir::Fixed(m.join("serve")),
            packages: kith_kernel::secrets::Packages::Disk,
        };
        mac_id(&m).unwrap();
        let switched = Switch {
            phase: Phase::Switched,
            snapshot: None,
            at: 1,
        };
        state::write(&Layout::new(&m), "authority", &switched).unwrap();
        let mut r = Self {
            _t: t,
            p,
            core,
            ctx,
        };
        r.say("people.addPerson", &json!({"id": "kai", "owner": true}));
        for who in ["sam", "amy"] {
            r.say("people.addPerson", &json!({"id": who}));
            r.share(who);
        }
        r
    }

    fn say(&mut self, method: &str, params: &Value) -> Value {
        authority(&mut self.core, &self.ctx, method, params)
            .unwrap_or_else(|e| panic!("{method}: {e}"))
    }

    fn share(&mut self, who: &str) {
        self.say(
            "people.grant",
            &json!({"agent": "mel", "person": who, "preset": "member", "viaSwitch": true}),
        );
        self.switch(who, true);
    }

    fn unshare(&mut self, who: &str) {
        self.say(
            "people.revoke",
            &json!({"agent": "mel", "person": who, "viaSwitch": true}),
        );
    }

    fn switch(&mut self, who: &str, on: bool) {
        self.say(
            "people.routines",
            &json!({"agent": "mel", "person": who, "off": !on, "viaSwitch": true}),
        );
    }

    fn call(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        edit::call(&mut self.core, method, params, NOW).map_err(|e| e.to_string())
    }

    /// A put for `who`; `more` goes into the params.
    fn put(&mut self, who: &str, id: &str, more: &Value) -> Result<Value, String> {
        let mut p = json!({"agent": "mel", "id": id, "task": format!("{who}'s {id}"),
                           "cron": "0 8 * * *", "caller": {"person": who}});
        for (k, v) in more.as_object().unwrap() {
            if k == "trigger" {
                p.as_object_mut().unwrap().remove("cron");
            }
            p[k] = v.clone();
        }
        self.call("schedule.put", &p)
    }

    fn owner_put(&mut self, id: &str, more: &Value) -> Result<Value, String> {
        let mut p = json!({"agent": "mel", "id": id, "task": "owner's", "cron": "0 8 * * *"});
        for (k, v) in more.as_object().unwrap() {
            p[k] = v.clone();
        }
        self.call("schedule.put", &p)
    }

    fn list(&self, who: &str) -> Vec<Value> {
        let p = json!({"agent": "mel", "caller": {"person": who}});
        let out = call_with(&self.core, "schedule.jobs", &p, &super::TriggerRule, NOW).unwrap();
        out["jobs"].as_array().unwrap().clone()
    }

    fn file(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(self.p.agents.join("mel/jobs.json")).unwrap_or_default();
        serde_json::from_str(&text).unwrap_or_default()
    }

    fn write(&self, jobs: &[Value]) {
        std::fs::write(self.p.agents.join("mel/jobs.json"), json!(jobs).to_string()).unwrap();
    }

    /// The id in the file of the only job whose task is `task`.
    fn stored(&self, task: &str) -> String {
        let jobs = self.file();
        let job = jobs.iter().find(|j| j["task"] == task).unwrap();
        job["id"].as_str().unwrap().to_owned()
    }

    fn run(&mut self, id: &str, key: &str, now: i64) -> Value {
        run_now(&mut self.core, &self.p, &self.ctx, "mel", id, key, now).unwrap()
    }

    fn tick(&mut self, now: i64) {
        tick(&mut self.core, &self.p, &self.ctx, now, &|_| Ok(())).unwrap();
    }

    fn strings(&self, sql: &str) -> Vec<String> {
        let mut st = self.core.conn().prepare(sql).unwrap();
        st.query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn outcomes(&self) -> Vec<String> {
        self.strings("SELECT outcome FROM sched_fires ORDER BY at, slot")
    }

    fn turns(&self) -> Vec<String> {
        self.strings("SELECT person || ' ' || state FROM turns ORDER BY id")
    }
}

#[test]
fn a_put_stores_the_first_id_and_the_share_the_core_reads_and_a_trigger_of_this_mac() {
    let mut r = Rig::new();
    let out = r.put("sam", "news", &json!({})).unwrap();
    assert_eq!(out["job"]["id"], "news");
    assert_eq!(out["job"]["stopped"], false);
    let job = r.file().remove(0);
    let share = job["share"].as_i64().unwrap();
    assert_eq!(job["id"], format!("p{share}.news"));
    assert_eq!(job["person"], "sam");
    assert!(job.get("cron").is_none(), "{job}");
    assert_eq!(job["trigger"]["type"], "cron");
    assert_eq!(job["mac"], mac_id(&r.p.machine).unwrap());
    // A rename keeps what the job stores.
    r.say(
        "people.renamePerson",
        &json!({"id": "sam", "to": "sammy", "viaSwitch": true}),
    );
    r.put("sammy", "news", &json!({})).unwrap();
    assert_eq!(r.file().len(), 1);
    assert_eq!(r.file()[0]["person"], "sam");
}

#[test]
fn a_put_is_refused_without_the_right_and_takes_no_choice_that_is_not_theirs() {
    let mut r = Rig::new();
    for k in ["person", "model", "effort", "harness"] {
        let e = r.put("sam", "a", &json!({k: "low"})).unwrap_err();
        assert!(e.contains(k), "{e}");
    }
    for t in [
        json!({"type": "webhook"}),
        json!({"type": "event", "source": "github", "event": "push"}),
    ] {
        assert!(r.put("sam", "a", &json!({"trigger": t})).is_err());
    }
    for id in ["../x", "a.b", "a b", ""] {
        assert!(r.put("sam", id, &json!({})).is_err(), "{id}");
    }
    // A share sent by the caller is not believed (and the row takes no such param).
    r.put("sam", "a", &json!({"share": 999})).unwrap();
    assert_ne!(r.file()[0]["share"], 999);
    // What is no caller is never the owner.
    for caller in [
        json!(null),
        json!("sam"),
        json!({}),
        json!({"person": ""}),
        json!({"person": "sam", "share": 1}),
    ] {
        let p =
            json!({"agent": "mel", "id": "o", "task": "t", "cron": "0 8 * * *", "caller": caller});
        assert!(r.call("schedule.put", &p).is_err(), "{caller}");
    }
    r.switch("sam", false);
    let e = r.put("sam", "b", &json!({})).unwrap_err();
    assert!(e.contains("not turned on"), "{e}");
    assert_eq!(r.file().len(), 1);
}

#[test]
fn an_agent_not_shared_with_the_person_answers_like_one_that_is_not_there() {
    let mut r = Rig::new();
    for who in ["sam", "kai", "nobody", "*"] {
        for (method, more) in [
            (
                "schedule.put",
                json!({"cron": "0 8 * * *", "task": "t", "model": "x"}),
            ),
            ("schedule.put", json!({"cron": "0 8 * * *", "task": "t"})),
            ("schedule.drop", json!({})),
            ("schedule.setPaused", json!({"paused": true})),
            ("schedule.jobs", json!({})),
        ] {
            let answer = |r: &mut Rig, agent: &str| {
                let mut p = more.clone();
                p["agent"] = json!(agent);
                p["caller"] = json!({"person": who});
                if method == "schedule.jobs" {
                    return call_with(&r.core, method, &p, &super::TriggerRule, NOW)
                        .unwrap_err()
                        .to_string();
                }
                p["id"] = json!("a");
                r.call(method, &p).unwrap_err()
            };
            // `ops` is there and shared with nobody; `zz` is not there.
            let unshared = answer(&mut r, "ops").replace("ops", "zz");
            assert_eq!(unshared, answer(&mut r, "zz"), "{method} {who}");
            assert!(
                unshared.ends_with("no agent 'zz'"),
                "{method} {who}: {unshared}"
            );
        }
    }
    assert_eq!(r.file(), Vec::<Value>::new());
}

#[test]
fn the_same_name_never_meets_and_anothers_job_answers_like_none() {
    let mut r = Rig::new();
    r.owner_put("news", &json!({})).unwrap();
    r.owner_put("for-sam", &json!({"person": "sam"})).unwrap();
    r.put("amy", "news", &json!({})).unwrap();
    r.put("amy", "hers", &json!({})).unwrap();
    r.put("sam", "news", &json!({})).unwrap();
    assert_eq!(r.file().len(), 5);
    let ids: Vec<Value> = r.list("sam").iter().map(|j| j["id"].clone()).collect();
    assert_eq!(ids, [json!("news")]);
    let amys = r.stored("amy's hers");
    // Another's, the owner's, the owner's for them, a file id, and none at all: one answer, naming only what was asked.
    for name in ["hers", "for-sam", amys.as_str(), "zz"] {
        let want = format!("kith-core: schedule: no job '{name}'");
        for (method, mut p) in [
            ("schedule.drop", json!({})),
            ("schedule.setPaused", json!({"paused": true})),
        ] {
            p["agent"] = json!("mel");
            p["id"] = json!(name);
            p["caller"] = json!({"person": "sam"});
            assert_eq!(r.call(method, &p).unwrap_err(), want, "{method} {name}");
        }
    }
    r.call(
        "schedule.drop",
        &json!({"agent": "mel", "id": "news", "caller": {"person": "sam"}}),
    )
    .unwrap();
    assert_eq!(r.file().len(), 4);
    assert!(r.list("sam").is_empty());
    assert_eq!(r.list("amy").len(), 2);
    // An unknown agent names no other.
    let e = r
        .call(
            "schedule.drop",
            &json!({"agent": "zz", "id": "a", "caller": {"person": "sam"}}),
        )
        .unwrap_err();
    assert!(!e.contains("mel"), "{e}");
}

#[test]
fn a_put_never_takes_over_a_job_that_holds_its_file_id_and_the_owners_put_takes_no_persons() {
    let mut r = Rig::new();
    r.put("sam", "news", &json!({})).unwrap();
    let id = r.stored("sam's news");
    let e = r.owner_put(&id, &json!({})).unwrap_err();
    assert!(e.contains("a person's job"), "{e}");
    let taken = id.replace("news", "mine");
    r.owner_put(&taken, &json!({})).unwrap();
    assert!(r.put("sam", "mine", &json!({})).is_err());
    assert_eq!(r.file().len(), 2);
}

#[test]
fn jobs_of_an_earlier_share_another_mac_or_a_routine_are_not_theirs() {
    let mut r = Rig::new();
    r.put("sam", "old", &json!({})).unwrap();
    r.unshare("sam");
    r.share("sam");
    r.put("sam", "far", &json!({})).unwrap();
    r.put("sam", "made", &json!({})).unwrap();
    let mut jobs = r.file();
    jobs[1]["mac"] = json!("another");
    jobs[2]["routine"] = json!({"id": "x"});
    r.write(&jobs);
    assert!(r.list("sam").is_empty());
    for name in ["old", "far", "made"] {
        let p = json!({"agent": "mel", "id": name, "caller": {"person": "sam"}});
        assert_eq!(
            r.call("schedule.drop", &p).unwrap_err(),
            format!("kith-core: schedule: no job '{name}'")
        );
    }
    assert!(r.put("sam", "far", &json!({})).is_err());
}

#[test]
fn a_job_fires_as_the_person_only_while_their_share_says_so() {
    let mut r = Rig::new();
    r.put("sam", "news", &json!({})).unwrap();
    let id = r.stored("sam's news");
    r.say(
        "people.renamePerson",
        &json!({"id": "sam", "to": "sammy", "viaSwitch": true}),
    );
    assert_eq!(r.run(&id, "1", NOW)["outcome"], "fired");
    assert_eq!(r.turns(), ["sammy queued"]);
    let settings = r.strings("SELECT settings FROM sched_fires");
    assert!(settings[0].contains(r#""person":"sammy""#), "{settings:?}");
    r.switch("sammy", false);
    r.run(&id, "2", NOW + 1);
    r.run(&id, "2", NOW + 2);
    assert_eq!(r.turns(), ["sammy cancelled"]);
    assert_eq!(r.outcomes(), ["fired", "skipped:share_off"]);
    r.switch("sammy", true);
    r.say("people.suspend", &json!({"id": "sammy", "viaSwitch": true}));
    r.run(&id, "3", NOW + 3);
    r.say("people.undo", &json!({"id": "sammy", "viaSwitch": true}));
    r.run(&id, "4", NOW + 4);
    r.unshare("sammy");
    r.share("sammy");
    r.run(&id, "5", NOW + 5);
    let got = r.outcomes();
    assert_eq!(
        got[2..],
        ["skipped:share_off", "fired", "skipped:share_off"],
        "off while suspended, on after the undo, never for a new share"
    );
}

#[test]
fn a_share_with_no_person_or_an_unknown_one_never_runs_as_the_owner() {
    let mut r = Rig::new();
    r.put("sam", "news", &json!({})).unwrap();
    let job = r.file().remove(0);
    let id = job["id"].as_str().unwrap().to_owned();
    for (n, person) in [
        json!(null),
        json!("ghost"),
        json!("kai"),
        json!(7),
        json!(""),
    ]
    .iter()
    .enumerate()
    {
        let mut bad = job.clone();
        bad["person"] = person.clone();
        r.write(&[bad]);
        r.run(&id, &n.to_string(), NOW + i64::try_from(n).unwrap());
    }
    let mut bad = job.clone();
    bad["share"] = json!("1");
    r.write(&[bad]);
    r.run(&id, "s", NOW + 9);
    assert_eq!(r.outcomes(), vec!["skipped:share_off"; 6]);
    assert!(r.turns().is_empty());
}

#[test]
fn a_put_before_an_off_is_kept_and_does_not_fire_and_an_off_before_a_put_refuses_it() {
    let mut r = Rig::new();
    r.put(
        "sam",
        "news",
        &json!({"trigger": {"type": "interval", "every": 600}}),
    )
    .unwrap();
    r.switch("sam", false);
    assert_eq!(r.file().len(), 1);
    assert_eq!(r.list("sam")[0]["stopped"], true);
    assert_eq!(r.list("sam")[0]["next"], Value::Null);
    r.tick(NOW + 20 * MIN);
    assert_eq!(
        r.outcomes().last().map(String::as_str),
        Some("skipped:share_off")
    );
    assert!(r.turns().is_empty());
    assert!(r.put("sam", "more", &json!({})).is_err());
    // The owner sees it stopped.
    let owner = call_with(
        &r.core,
        "schedule.jobs",
        &json!({"agent": "mel"}),
        &super::TriggerRule,
        NOW,
    )
    .unwrap();
    assert_eq!(owner["jobs"][0]["stopped"], true);
    r.switch("sam", true);
    r.tick(NOW + 40 * MIN);
    assert!(
        r.turns().iter().any(|t| t == "sam queued"),
        "{:?}",
        r.turns()
    );
}

#[test]
fn a_one_time_job_that_passed_while_off_is_not_run_late_and_says_it_was_missed() {
    let mut r = Rig::new();
    let at = NOW + 5 * MIN;
    r.put(
        "sam",
        "once",
        &json!({"trigger": {"type": "once", "at": at}}),
    )
    .unwrap();
    r.tick(NOW);
    r.switch("sam", false);
    // No tick saw the time pass. (`NOW` is the switch's clock here, so the slot is moved into the past of it.)
    let mut jobs = r.file();
    jobs[0]["trigger"]["at"] = json!(1_000_000);
    r.write(&jobs);
    let p = json!({"agent": "mel", "id": "once", "paused": false, "caller": {"person": "sam"}});
    r.call("schedule.setPaused", &p).unwrap();
    r.switch("sam", true);
    assert_eq!(r.outcomes(), ["skipped:share_off"]);
    r.tick(NOW + 10 * MIN);
    assert!(r.turns().is_empty());
    assert_eq!(r.list("sam")[0]["last"]["state"], "missed");
}

#[test]
fn a_claim_of_a_turn_whose_share_no_longer_allows_it_cancels_it() {
    let mut r = Rig::new();
    r.put("sam", "news", &json!({})).unwrap();
    let id = r.stored("sam's news");
    r.run(&id, "1", NOW);
    // Past both the fire and the stop: the right goes away with no authority write.
    r.core
        .conn()
        .execute(
            "UPDATE memberships SET share = share + 100 WHERE person = 'sam'",
            [],
        )
        .unwrap();
    let turn: i64 = r
        .core
        .conn()
        .query_row("SELECT id FROM turns", [], |x| x.get(0))
        .unwrap();
    let conversation = r.strings("SELECT conversation FROM turns").remove(0);
    let got = sched_run::claim_run(&mut r.core, &conversation, "sam", turn, None, 0, NOW);
    assert!(got.is_err());
    assert_eq!(r.turns(), ["sam cancelled"]);
}

#[test]
fn the_host_asks_whether_a_share_is_still_current() {
    let mut r = Rig::new();
    r.put("sam", "news", &json!({})).unwrap();
    let share = r.file()[0]["share"].as_i64().unwrap();
    let current = |r: &Rig, n: i64| {
        let p = json!({"agent": "mel", "person": "sam", "share": n});
        call_with(
            &r.core,
            "schedule.shareCurrent",
            &p,
            &super::TriggerRule,
            NOW,
        )
        .unwrap()["current"]
            .as_bool()
            .unwrap()
    };
    assert!(current(&r, share));
    assert!(!current(&r, share + 1));
    r.switch("sam", false);
    assert!(current(&r, share), "off keeps the share");
    r.say("people.suspend", &json!({"id": "sam", "viaSwitch": true}));
    assert!(!current(&r, share));
    r.say("people.undo", &json!({"id": "sam", "viaSwitch": true}));
    assert!(current(&r, share));
    r.unshare("sam");
    r.share("sam");
    assert!(!current(&r, share));
}

#[test]
fn only_the_owner_edits_for_a_person_and_only_the_host_asks_about_a_share() {
    use kith_api::{Principal, method};
    let all = [
        Principal::Owner,
        Principal::Member,
        Principal::Bot,
        Principal::RunToken,
        Principal::Host,
    ];
    for (name, who) in [
        ("schedule.put", Principal::Owner),
        ("schedule.drop", Principal::Owner),
        ("schedule.setPaused", Principal::Owner),
        ("schedule.jobs", Principal::Owner),
        ("schedule.shareCurrent", Principal::Host),
    ] {
        for asker in all {
            assert_eq!(
                method(name).unwrap().allows(asker),
                asker == who,
                "{name} {}",
                asker.name()
            );
        }
    }
}
