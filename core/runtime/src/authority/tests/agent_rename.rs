//! `agents.rename` (design 2026-12-01-agent-rename, P1): every core row keyed by the agent's name takes the new name in one
//! transaction, the new name's own row wins where both hold one, nothing is left keyed by the old name, and the paths and
//! refusals R1-R5 hold. Kai's case is the fixture: `ask-kai` became `whos-kai`, tommy is a member of the first, veralyn of
//! the second.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use rusqlite::Connection;
use serde_json::{Value, json};

use super::writes::{Rig, plain};
use crate::authority::agents;
use crate::authority::revoke::Life;
use crate::cutover::state::{self, Phase, Switch};
use crate::error::Error;
use crate::gate::System;
use crate::layout::Layout;

pub(super) const OLD: &str = "ask-kai";
pub(super) const NEW: &str = "whos-kai";

fn presets() -> Value {
    json!({"member": {"mode": "acceptEdits"}, "guest": {"mode": "default"}})
}

/// tommy is on the old agent, veralyn on both (a different row on each), and the owner on neither.
pub(super) fn world() -> Value {
    json!({
        "people": {"kai": {"owner": true}, "tommy": {"name": "Tommy"}, "veralyn": {"name": "Veralyn"}},
        "presets": presets(),
        "members": {
            OLD: {"tommy": {"preset": "member"}, "veralyn": {"preset": "guest"}},
            NEW: {"veralyn": {"preset": "member"}},
        },
    })
}

pub(super) fn folder(rig: &Rig, name: &str) {
    let d = rig.c.agents.join(name).join("role");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("agent.md"), format!("---\nname: {name}\n---\n")).unwrap();
}

pub(super) fn unfolder(rig: &Rig, name: &str) {
    std::fs::remove_dir_all(rig.c.agents.join(name)).unwrap();
}

fn switched(rig: &Rig) {
    let layout = Layout::new(&Life::beside(&rig.c).machine);
    let s = Switch {
        phase: Phase::Switched,
        snapshot: None,
        at: 1,
    };
    state::write(&layout, "authority", &s).unwrap();
}

/// A switched core with the old agent's folder (the normal path).
pub(super) fn rig_of(auth: &Value) -> Rig {
    let rig = Rig::new(auth);
    switched(&rig);
    folder(&rig, OLD);
    rig
}

/// One call as the daemon runs it: the package facts come from the cache, asked for before the lock.
pub(super) fn call(rig: &mut Rig, method: &str, params: &Value) -> Result<Value, String> {
    let mut cached = rig.c.clone();
    cached.packages = kith_kernel::secrets::Packages::Source(rig.cache.clone());
    let roots = (cached.agents.clone(), cached.kernel.clone());
    let life = Life::beside(&cached);
    let core = &mut rig.core;
    crate::packages::run_call_in(
        &rig.cache,
        Some(&roots),
        crate::packages::first_wants(method, params, Some(&life.state)),
        || agents::call_in(core, &cached, &life, method, params),
    )
    .map_err(|e| plain(&e))
}

/// What `people.resolve` says: the person may use the agent (a refusal and a "no" are both a no).
fn may(rig: &mut Rig, agent: &str, person: &str) -> bool {
    rig.call("people.resolve", &json!({"agent": agent, "person": person}))
        .is_ok_and(|v| v["allowed"] == true)
}

pub(super) fn rename(rig: &mut Rig, old: &str, new: &str) -> Result<Value, String> {
    call(rig, "agents.rename", &json!({"old": old, "to": new}))
}

pub(super) fn exec(rig: &Rig, sql: &str) {
    rig.core.conn().execute_batch(sql).unwrap();
}

pub(super) fn count(rig: &Rig, sql: &str) -> i64 {
    rig.core.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

fn set_tables(rig: &mut Rig, patch: &Value) {
    crate::authority::store::run(&mut rig.core, &rig.c, |a| {
        for (k, v) in patch.as_object().unwrap() {
            a[k] = v.clone();
        }
        Ok(())
    })
    .unwrap();
}

/// Rows in every table keyed by an agent name, both names with some, and the same key under both where noted.
fn other_tables(rig: &Rig) {
    exec(
        rig,
        "INSERT INTO conversations (id, agent, engine, created_at, updated_at) VALUES
            ('c-old', 'ask-kai', 'claude', 1, 1), ('c-new', 'whos-kai', 'claude', 1, 1);
         INSERT INTO sched_index (agent, hash, at) VALUES ('ask-kai', 'h-old', 1), ('whos-kai', 'h-new', 2);
         INSERT INTO sched_jobs (agent, job, def) VALUES
            ('ask-kai', 'tidy', '{\"from\":\"old\"}'), ('ask-kai', 'daily', '{}'), ('whos-kai', 'tidy', '{\"from\":\"new\"}');
         INSERT INTO sched_fires (agent, job, slot, outcome, at) VALUES
            ('ask-kai', 'tidy', 's1', 'fired', 1), ('ask-kai', 'daily', 's1', 'fired', 1), ('whos-kai', 'tidy', 's1', 'skipped', 2);
         INSERT INTO sched_runs (agent, job, mac, slot, at, state) VALUES
            ('ask-kai', 'tidy', 'm1', 's1', 't', 'done'), ('ask-kai', 'daily', 'm1', 's1', 't', 'done'),
            ('whos-kai', 'tidy', 'm1', 's1', 't', 'done');
         INSERT INTO cards (id, session, source, person, agent, approver, tool, input, resource, state, created_at, deadline)
            VALUES ('k1', 's', 'run', 'tommy', 'ask-kai', 'owner', 't', '{}', 'r1', 'pending', 1, 2),
                   ('k2', 's', 'run', 'veralyn', 'whos-kai', 'owner', 't', '{}', 'r2', 'pending', 1, 2);
         INSERT INTO doors (id, agent, door, person, pid, state, started_at, changed_at)
            VALUES ('d1', 'ask-kai', 'files', 'tommy', 4242, 'ended', 1, 1);
         INSERT INTO wake_sessions (session, agent, door) VALUES ('ws1', 'ask-kai', 'files');
         INSERT INTO waiters (id, session, agent, waits_on, kind, until) VALUES ('wt1', 'ws1', 'ask-kai', 'x', 'pr', 99);
         INSERT INTO asks (id, chain, state, asked, caller_agent) VALUES
            ('a1', 'a1', 'answered', 'ask-kai', 'whos-kai'), ('a2', 'a2', 'answered', 'x', 'ask-kai');
         INSERT INTO project_pages (project, kind, agent, kind_hash, rev, at) VALUES ('kith', 'kith/release', 'ask-kai', 'h', 1, 1);
         INSERT INTO section_data (project, section, schema, blocks, filled_by, rev, at)
            VALUES ('kith', 'next', 's', '[]', 'ask-kai', 1, 1);",
    );
}

fn every(rig: &Rig, sql: &str) -> Vec<String> {
    let mut st = rig.core.conn().prepare(sql).unwrap();
    st.query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// Every row of core.db that still names `name` in a text column, as `table.column`, except the revision counters and the
/// record itself (history by design).
fn keyed_by(conn: &Connection, name: &str) -> Vec<String> {
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let mut out = Vec::new();
    for t in tables.iter().filter(|t| *t != "secret_grant_revs") {
        let cols: Vec<String> = conn
            .prepare(&format!("PRAGMA table_info({t})"))
            .unwrap()
            .query_map([], |r| r.get(1))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        for c in cols {
            let n: i64 = conn
                .query_row(
                    &format!("SELECT count(*) FROM {t} WHERE CAST(\"{c}\" AS TEXT) = ?1"),
                    [name],
                    |r| r.get(0),
                )
                .unwrap();
            if n > 0 {
                out.push(format!("{t}.{c}"));
            }
        }
    }
    // the room tables are JSON in `authority_settings`; the record names both on purpose
    let kept: Vec<(String, String)> = conn
        .prepare("SELECT key, value FROM authority_settings WHERE key <> 'agent_renames'")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    for (k, v) in kept {
        if v.contains(&format!("\"{name}\"")) {
            out.push(format!("authority_settings.{k}"));
        }
    }
    out
}

#[test]
fn on_a_hand_moved_folder_the_new_names_own_row_wins_in_every_table() {
    // the folder is already at whos-kai: its rows are the live agent's, so they stay and the old ones are dropped
    let mut rig = Rig::new(&world());
    switched(&rig);
    folder(&rig, NEW);
    set_tables(
        &mut rig,
        &json!({
            "grants": {
                OLD: {"github": "github/old", "slack": ["slack/a"]},
                "ask-kai@tommy": {"github": "github/t"},
                NEW: {"github": "github/new"},
            },
            "env": {
                OLD: {"github": {"TOKEN": "old"}, "mail": {"A": "1"}},
                NEW: {"github": {"TOKEN": "new"}},
            },
            "agent_access": {
                OLD: {"domains": ["old.example"], "since": "2026-01-01", "by": "kai"},
                NEW: {"domains": ["new.example"], "since": "2026-02-01", "by": "kai"},
            },
            "room_grants": {
                OLD: {"grp1": {"tommy": {"by": "kai", "since": 1}, "veralyn": {"by": "kai", "since": 2}}},
                NEW: {"grp1": {"veralyn": {"by": "kai", "since": 9}}},
            },
            "agent_groups": {OLD: "drop", NEW: "keep"},
        }),
    );
    other_tables(&rig);
    let said = rename(&mut rig, OLD, NEW).unwrap();
    assert_eq!(said["state"], "moving", "{said}");
    assert_eq!(said["seq"], 1);
    let t = rig.tables();
    // memberships: tommy comes along, veralyn keeps the row the new name gave her
    assert_eq!(t["members"][NEW]["tommy"]["preset"], "member");
    assert_eq!(t["members"][NEW]["veralyn"]["preset"], "member");
    assert!(t["members"].get(OLD).is_none(), "{}", t["members"]);
    // grants, both key forms, and env, per service
    assert_eq!(t["grants"][NEW]["github"], "github/new");
    assert_eq!(t["grants"][NEW]["slack"], "slack/a");
    assert_eq!(t["grants"]["whos-kai@tommy"]["github"], "github/t");
    assert!(
        t["grants"]
            .as_object()
            .unwrap()
            .keys()
            .all(|k| !k.starts_with(OLD)),
        "{}",
        t["grants"]
    );
    assert_eq!(t["env"][NEW]["github"]["TOKEN"], "new");
    assert_eq!(t["env"][NEW]["mail"]["A"], "1");
    assert!(t["env"].get(OLD).is_none());
    // agent access: the new name's row, whole
    assert_eq!(t["agent_access"][NEW]["domains"], json!(["new.example"]));
    assert!(t["agent_access"].get(OLD).is_none());
    // room grants: per person, veralyn keeps hers; the groups setting stays the new name's
    assert_eq!(t["room_grants"][NEW]["grp1"]["veralyn"]["since"], 9);
    assert_eq!(t["room_grants"][NEW]["grp1"]["tommy"]["since"], 1);
    assert_eq!(t["agent_groups"][NEW], "keep");
    // the other tables
    // a project page's filler: the schema then names the old agent, so the sections read empty until the next fill
    assert_eq!(every(&rig, "SELECT agent FROM project_pages"), ["whos-kai"]);
    assert_eq!(
        every(&rig, "SELECT filled_by FROM section_data"),
        ["whos-kai"]
    );
    assert_eq!(
        every(
            &rig,
            "SELECT id FROM conversations WHERE agent = 'whos-kai' ORDER BY id"
        ),
        ["c-new", "c-old"]
    );
    assert_eq!(
        every(&rig, "SELECT agent || ':' || hash FROM sched_index"),
        ["whos-kai:h-new"]
    );
    assert_eq!(
        every(
            &rig,
            "SELECT agent || ':' || job || ':' || def FROM sched_jobs ORDER BY job"
        ),
        ["whos-kai:daily:{}", "whos-kai:tidy:{\"from\":\"new\"}"]
    );
    assert_eq!(
        every(
            &rig,
            "SELECT agent || ':' || job || ':' || outcome FROM sched_fires ORDER BY job"
        ),
        ["whos-kai:daily:fired", "whos-kai:tidy:skipped"]
    );
    assert_eq!(
        count(
            &rig,
            "SELECT count(*) FROM sched_runs WHERE agent = 'whos-kai'"
        ),
        2
    );
    assert_eq!(
        every(&rig, "SELECT agent FROM cards ORDER BY id"),
        [NEW, NEW]
    );
    assert_eq!(every(&rig, "SELECT agent FROM doors"), [NEW]);
    assert_eq!(every(&rig, "SELECT agent FROM wake_sessions"), [NEW]);
    assert_eq!(every(&rig, "SELECT agent FROM waiters"), [NEW]);
    assert_eq!(
        every(
            &rig,
            "SELECT asked || '/' || caller_agent FROM asks ORDER BY id"
        ),
        ["whos-kai/whos-kai", "x/whos-kai"]
    );
    // what the new name kept is said, so the owner sees what was dropped
    let dropped: Vec<&str> = said["dropped"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d.as_str().unwrap())
        .collect();
    for want in [
        "memberships of whos-kai/veralyn",
        "secret grants of whos-kai/github",
        "secret env of whos-kai/github",
        "agent access of whos-kai",
        "room grants of whos-kai/grp1/veralyn",
        "agent groups of whos-kai",
        "schedule job whos-kai/tidy",
    ] {
        assert!(dropped.contains(&want), "{want} not in {dropped:?}");
    }
    assert!(
        keyed_by(rig.core.conn(), OLD).is_empty(),
        "{:?}",
        keyed_by(rig.core.conn(), OLD)
    );
}

#[test]
fn on_the_normal_path_what_the_new_name_already_held_is_dropped_and_listed() {
    // the new folder does not exist: rows under whos-kai belong to an earlier agent of that name
    let mut rig = rig_of(&world());
    set_tables(
        &mut rig,
        &json!({
            "grants": {OLD: {"github": "github/old"}, NEW: {"github": "github/new", "slack": "slack/x"}, "whos-kai@veralyn": {"github": "github/v"}},
            "env": {OLD: {"github": {"TOKEN": "old"}}, NEW: {"github": {"TOKEN": "new"}, "mail": {"A": "1"}}},
            "agent_access": {OLD: {"domains": ["old.example"], "since": "s", "by": "kai"}, NEW: {"domains": ["new.example"], "since": "s", "by": "kai"}},
            "room_grants": {
                OLD: {"grp1": {"tommy": {"by": "kai", "since": 1}, "veralyn": {"by": "kai", "since": 2}}},
                NEW: {"grp1": {"veralyn": {"by": "kai", "since": 9}}, "grp2": {"veralyn": {"by": "kai", "since": 9}}},
            },
            "agent_groups": {OLD: "drop", NEW: "keep"},
        }),
    );
    other_tables(&rig);
    let said = rename(&mut rig, OLD, NEW).unwrap();
    assert_eq!(said["state"], "moving");
    let t = rig.tables();
    // veralyn is a GUEST on whos-kai, carried from ask-kai; her leftover member row is gone
    assert_eq!(t["members"][NEW]["veralyn"]["preset"], "guest");
    assert_eq!(t["members"][NEW]["tommy"]["preset"], "member");
    assert_eq!(t["grants"][NEW], json!({"github": "github/old"}));
    assert!(t["grants"].get("whos-kai@veralyn").is_none());
    assert_eq!(t["env"][NEW], json!({"github": {"TOKEN": "old"}}));
    assert_eq!(t["agent_access"][NEW]["domains"], json!(["old.example"]));
    assert_eq!(t["room_grants"][NEW]["grp1"]["veralyn"]["since"], 2);
    assert!(t["room_grants"][NEW].get("grp2").is_none());
    assert_eq!(t["agent_groups"][NEW], "drop");
    assert_eq!(
        every(&rig, "SELECT job FROM sched_jobs ORDER BY job"),
        ["daily", "tidy"]
    );
    assert_eq!(
        every(&rig, "SELECT def FROM sched_jobs WHERE job = 'tidy'"),
        ["{\"from\":\"old\"}"]
    );
    let dropped: Vec<&str> = said["dropped"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d.as_str().unwrap())
        .collect();
    for want in [
        "leftover memberships of whos-kai/veralyn",
        "leftover secret grants of whos-kai/github",
        "leftover secret grants of whos-kai@veralyn/github",
        "leftover secret env of whos-kai/mail",
        "leftover agent access of whos-kai",
        "leftover room grants of whos-kai/grp2/veralyn",
        "leftover agent groups of whos-kai",
    ] {
        assert!(dropped.contains(&want), "{want} not in {dropped:?}");
    }
    assert!(
        dropped.iter().any(|d| d.contains("schedule jobs")),
        "{dropped:?}"
    );
}

#[test]
fn a_rename_bumps_the_grant_revisions_of_both_names() {
    let mut rig = rig_of(&world());
    set_tables(
        &mut rig,
        &json!({"grants": {OLD: {"github": "github/old"}}}),
    );
    let rev = |rig: &Rig, a: &str| -> i64 {
        rig.core
            .conn()
            .query_row(
                "SELECT COALESCE((SELECT rev FROM secret_grant_revs WHERE agent = ?1 AND service = 'github'), 0)",
                [a],
                |r| r.get(0),
            )
            .unwrap()
    };
    let (o, n) = (rev(&rig, OLD), rev(&rig, NEW));
    rename(&mut rig, OLD, NEW).unwrap();
    // old: the grant is gone (a stale reader's revision is passed); new: the grant arrived
    assert!(rev(&rig, OLD) > o, "old revision did not move");
    assert!(rev(&rig, NEW) > n, "new revision did not move");
}

#[test]
fn a_new_agent_made_under_the_old_name_gets_nothing() {
    let mut rig = rig_of(&world());
    set_tables(
        &mut rig,
        &json!({
            "grants": {OLD: {"github": "github/old"}, "ask-kai@tommy": {"github": "github/t"}},
            "env": {OLD: {"github": {"TOKEN": "old"}}},
            "agent_access": {OLD: {"domains": ["old.example"], "since": "s", "by": "kai"}},
            "room_grants": {OLD: {"grp1": {"tommy": {"by": "kai", "since": 1}}}},
            "agent_groups": {OLD: "drop"},
        }),
    );
    other_tables(&rig);
    rig.core
        .conn()
        .execute_batch("DELETE FROM sched_index WHERE agent = 'whos-kai'; DELETE FROM sched_jobs WHERE agent = 'whos-kai'")
        .unwrap();
    // tommy could use ask-kai before
    assert!(may(&mut rig, OLD, "tommy"));
    rename(&mut rig, OLD, NEW).unwrap();
    // someone makes an agent called ask-kai again
    unfolder(&rig, OLD);
    folder(&rig, OLD);
    folder(&rig, NEW);
    assert!(!may(&mut rig, OLD, "tommy"), "tommy gets the new ask-kai");
    assert!(may(&mut rig, NEW, "tommy"));
    let left = keyed_by(rig.core.conn(), OLD);
    assert!(
        left.is_empty(),
        "rows still keyed by the old name: {left:?}"
    );
    // and no agent-keyed table of the value view names it either
    let t = rig.tables();
    for k in [
        "members",
        "grants",
        "env",
        "agent_access",
        "room_grants",
        "agent_groups",
    ] {
        let has = t
            .get(k)
            .and_then(Value::as_object)
            .is_some_and(|o| o.keys().any(|x| x.starts_with(OLD)));
        assert!(!has, "{k}: {}", t[k]);
    }
}

#[test]
fn a_folder_already_moved_by_hand_is_recorded_moving_with_hand_moved_on_the_owners_word() {
    let mut rig = Rig::new(&world());
    switched(&rig);
    folder(&rig, NEW);
    let said = rename(&mut rig, OLD, NEW).unwrap();
    assert_eq!(
        (said["state"].as_str(), said["handMoved"].as_bool()),
        (Some("moving"), Some(true))
    );
    let t = rig.tables();
    assert_eq!(t["members"][NEW]["tommy"]["preset"], "member");
    // the mover still has the transcripts, the room ledger and the cost rows to carry, so it is not done
    assert_eq!(t["agent_renames"][0]["state"], "moving");
    assert_eq!(t["agent_renames"][0]["handMoved"], true);
    // moving blocks new conversations under the OLD name only; the new name is not blocked
    assert!(agents::moving_from(rig.core.conn(), OLD).unwrap());
    assert!(!agents::moving_from(rig.core.conn(), NEW).unwrap());
}

#[test]
fn both_folders_or_neither_is_refused_and_nothing_changes() {
    let mut rig = rig_of(&world());
    folder(&rig, NEW);
    let before = rig.tables();
    let e = rename(&mut rig, OLD, NEW).unwrap_err();
    assert!(e.contains("both ask-kai and whos-kai exist"), "{e}");
    unfolder(&rig, OLD);
    unfolder(&rig, NEW);
    let e = rename(&mut rig, OLD, NEW).unwrap_err();
    assert!(e.contains("neither ask-kai nor whos-kai exists"), "{e}");
    assert_eq!(rig.tables(), before);
}

#[test]
fn the_same_rename_again_answers_the_same_record_and_changes_nothing() {
    let mut rig = rig_of(&world());
    let first = rename(&mut rig, OLD, NEW).unwrap();
    let after = rig.tables();
    // the folder has since been moved (by the mover, or by hand)
    unfolder(&rig, OLD);
    folder(&rig, NEW);
    let again = rename(&mut rig, OLD, NEW).unwrap();
    assert_eq!(again["repeat"], true);
    assert_eq!(
        (again["seq"].clone(), again["state"].clone()),
        (first["seq"].clone(), json!("moving"))
    );
    assert_eq!(rig.tables(), after);
    // ... and a third time
    assert_eq!(rename(&mut rig, OLD, NEW).unwrap()["repeat"], true);
    assert_eq!(rig.tables()["agent_renames"].as_array().unwrap().len(), 1);
}

#[test]
fn an_agent_renamed_elsewhere_before_is_refused_and_a_rename_back_is_allowed() {
    let mut rig = rig_of(&world());
    rename(&mut rig, OLD, NEW).unwrap();
    let e = rename(&mut rig, OLD, "other-kai").unwrap_err();
    assert_eq!(e, "ask-kai was renamed to whos-kai");
    // back again: the folder is still at ask-kai (the mover has not run), so this is the hand-moved path
    let back = rename(&mut rig, NEW, OLD).unwrap();
    assert_eq!(
        (back["seq"].clone(), back["state"].clone()),
        (json!(2), json!("moving"))
    );
    // and forward once more is a new record, not the first one answered again
    let again = rename(&mut rig, OLD, NEW).unwrap();
    assert_eq!(
        (again["seq"].clone(), again["repeat"].clone()),
        (json!(3), json!(false))
    );
}

#[test]
fn the_names_are_checked_first() {
    let mut rig = rig_of(&world());
    for (old, new, why) in [
        (OLD, OLD, "the two names are the same"),
        (OLD, "has space", "an agent name is"),
        ("../x", NEW, "an agent name is"),
        (OLD, "serve", "is a kith command"),
        (OLD, "rename", "is a kith command"),
        ("scratch", NEW, "kith's own agents"),
        (OLD, "scratch", "kith's own agents"),
    ] {
        let e = rename(&mut rig, old, new).unwrap_err();
        assert!(e.contains(why), "{old} -> {new}: {e}");
    }
    assert!(rig.tables().get("agent_renames").is_none());
}

#[test]
fn it_is_refused_while_the_python_kith_auth_is_the_writer() {
    let mut rig = Rig::new(&world());
    folder(&rig, OLD);
    let e = rename(&mut rig, OLD, NEW).unwrap_err();
    assert!(e.contains("kith migrate step authority"), "{e}");
    assert!(rig.tables().get("agent_renames").is_none());
    assert_eq!(rig.tables()["members"][OLD]["tommy"]["preset"], "member");
}

#[test]
fn running_work_under_the_old_name_refuses_the_rename_and_says_what_to_stop() {
    for (what, sql, say) in [
        (
            "a live claim",
            "INSERT INTO conversations (id, agent, engine, created_at, updated_at) VALUES ('c1', 'ask-kai', 'claude', 1, 1);
             INSERT INTO claims (conversation, generation, kind, state, created_at) VALUES ('c1', 1, 'turn', 'running', 1)",
            "live claim",
        ),
        (
            "a warm process",
            "INSERT INTO warm_procs (pid, started, instance, person, agent) VALUES (99, 's', 'i', '', 'ask-kai')",
            "warm process",
        ),
        (
            "an open door",
            "INSERT INTO doors (id, agent, door, person, pid, state, started_at, changed_at)
             VALUES ('d1', 'ask-kai', 'files', 'tommy', 4242, 'live', 1, 1)",
            "open door",
        ),
        (
            "a running scheduled job",
            "INSERT INTO sched_runs (agent, job, mac, slot, at, state, pid) VALUES ('ask-kai', 'tidy', 'm1', 's1', 't', 'started', 1)",
            "",
        ),
    ] {
        let mut rig = rig_of(&world());
        let before = rig.tables();
        if what == "a running scheduled job" {
            // this very process: alive, whatever its start stamp
            exec(
                &rig,
                &format!(
                    "INSERT INTO sched_runs (agent, job, mac, slot, at, state, pid) VALUES ('ask-kai', 'tidy', 'm1', 's1', 't', 'started', {})",
                    std::process::id()
                ),
            );
        } else {
            exec(&rig, sql);
        }
        let e = rename(&mut rig, OLD, NEW).unwrap_err();
        let say = if say.is_empty() { "scheduled job running" } else { say };
        assert!(e.contains(say) && e.contains("ask-kai"), "{what}: {e}");
        assert_eq!(rig.tables(), before, "{what}: the refusal left a change");
        // nothing committed: the row still names the old agent
        assert_eq!(
            count(&rig, "SELECT count(*) FROM conversations WHERE agent = 'whos-kai'"),
            0,
            "{what}"
        );
    }
}

#[test]
fn an_ended_claim_and_an_ended_door_do_not_stop_a_rename() {
    let mut rig = rig_of(&world());
    other_tables(&rig);
    exec(
        &rig,
        "INSERT INTO claims (conversation, generation, kind, state, created_at) VALUES ('c-old', 1, 'turn', 'ended', 1)",
    );
    rename(&mut rig, OLD, NEW).unwrap();
}

#[test]
fn while_the_record_is_moving_no_new_conversation_starts_under_the_old_name() {
    let mut rig = rig_of(&world());
    rename(&mut rig, OLD, NEW).unwrap();
    assert!(agents::moving_from(rig.core.conn(), OLD).unwrap());
    assert!(!agents::moving_from(rig.core.conn(), NEW).unwrap());
    let ask = |rig: &mut Rig, agent: &str, sid: &str| {
        crate::conversations::external::call_at(
            &mut rig.core,
            "claim.external",
            &json!({"conversation": sid, "pid": std::process::id(), "started": "e1", "agent": agent}),
            1_900_000_000_000,
            &System,
        )
    };
    let said = ask(&mut rig, OLD, "fresh-old").unwrap();
    assert_eq!(said["refused"], "moving", "{said}");
    assert_eq!(
        count(
            &rig,
            "SELECT count(*) FROM conversations WHERE id = 'fresh-old'"
        ),
        0
    );
    // the host's own insert paths are fenced too
    let e = crate::hostclaim::call_at(
        &mut rig.core,
        "hostclaim.ensure",
        &json!({"conversation": "h1", "agent": OLD, "engine": "claude"}),
        1,
    )
    .unwrap_err();
    assert!(matches!(e, Error::Refused(_)), "{e}");
    // the new name is free
    let free = ask(&mut rig, NEW, "fresh-new").unwrap();
    assert_ne!(free["refused"], "moving", "{free}");
}

#[test]
fn a_turn_on_an_old_conversation_under_the_old_name_is_refused_after_the_rename() {
    let mut rig = rig_of(&world());
    exec(
        &rig,
        "INSERT INTO conversations (id, agent, engine, created_at, updated_at) VALUES ('hist', 'ask-kai', 'claude', 1, 1)",
    );
    rename(&mut rig, OLD, NEW).unwrap();
    let said = crate::conversations::external::call_at(
        &mut rig.core,
        "claim.external",
        &json!({"conversation": "hist", "pid": std::process::id(), "started": "e1", "agent": OLD}),
        1_900_000_000_000,
        &System,
    )
    .unwrap();
    assert_eq!(said["refused"], "agent", "{said}");
    assert!(
        said["why"]
            .as_str()
            .unwrap()
            .contains("belongs to whos-kai"),
        "{said}"
    );
}

#[test]
fn two_room_conversations_of_the_same_room_and_epoch_refuse_the_rename() {
    let mut rig = rig_of(&world());
    exec(
        &rig,
        "INSERT INTO conversations (id, agent, engine, room, join_epoch, created_at, updated_at) VALUES
            ('r-old', 'ask-kai', 'claude', 'grp1', 1, 1, 1), ('r-new', 'whos-kai', 'claude', 'grp1', 1, 1, 1)",
    );
    let before = rig.tables();
    let e = rename(&mut rig, OLD, NEW).unwrap_err();
    assert!(e.contains("same room at the same join epoch"), "{e}");
    assert_eq!(rig.tables(), before);
    assert_eq!(
        count(
            &rig,
            "SELECT count(*) FROM conversations WHERE agent = 'ask-kai'"
        ),
        1
    );
}

#[test]
fn the_host_reads_the_records_after_its_cursor() {
    let mut rig = rig_of(&world());
    let none = call(&mut rig, "agents.renames", &json!({})).unwrap();
    assert_eq!(
        (none["renames"].clone(), none["seq"].clone()),
        (json!([]), json!(0))
    );
    rename(&mut rig, OLD, NEW).unwrap();
    rename(&mut rig, NEW, OLD).unwrap();
    let all = call(&mut rig, "agents.renames", &json!({"after": 0})).unwrap();
    assert_eq!(all["seq"], 2);
    let seqs: Vec<i64> = all["renames"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["seq"].as_i64().unwrap())
        .collect();
    assert_eq!(seqs, [1, 2]);
    let later = call(&mut rig, "agents.renames", &json!({"after": 1})).unwrap();
    assert_eq!(later["renames"][0]["old"], NEW);
    assert_eq!(later["renames"].as_array().unwrap().len(), 1);
    assert_eq!(
        call(&mut rig, "agents.renames", &json!({"after": 2})).unwrap()["renames"],
        json!([])
    );
}

#[test]
fn a_rename_moves_the_digest_the_host_watches() {
    let mut rig = rig_of(&world());
    let before = call(&mut rig, "agents.renames", &json!({})).unwrap();
    let rev = |rig: &mut Rig| crate::authority::store::digest(&mut rig.core).unwrap();
    let was = rev(&mut rig);
    rename(&mut rig, OLD, NEW).unwrap();
    assert_ne!(rev(&mut rig), was);
    assert_eq!(before["seq"], 0);
}

#[test]
fn a_suspended_person_stays_suspended_on_the_new_name() {
    let mut w = world();
    w["people"]["tommy"]["revoked"] = json!({"at": 5});
    let mut rig = rig_of(&w);
    rename(&mut rig, OLD, NEW).unwrap();
    folder(&rig, NEW);
    assert!(!may(&mut rig, NEW, "tommy"));
    assert_eq!(rig.tables()["people"]["tommy"]["revoked"]["at"], 5);
}

/// The names `kith` keeps for itself are the script's own list, plus `rename`.
#[test]
fn subcommands_are_the_scripts() {
    let script = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../kernel/bin/kith"
    ))
    .unwrap();
    let line = script
        .lines()
        .find(|l| l.starts_with("SUBCOMMANDS=\""))
        .expect("SUBCOMMANDS in kernel/bin/kith");
    let words: Vec<&str> = line
        .trim_start_matches("SUBCOMMANDS=\"")
        .trim_end_matches('"')
        .split(' ')
        .collect();
    assert!(
        words.contains(&"rename"),
        "kith must keep `rename` for itself: {words:?}"
    );
    let mut ours: Vec<&str> = agents::SUBCOMMANDS.to_vec();
    let mut theirs = words;
    ours.sort_unstable();
    theirs.sort_unstable();
    assert_eq!(ours, theirs);
}

#[test]
fn a_hand_moved_merge_deletes_own_account_rows_whose_kept_share_has_the_switch_off() {
    // G5: the new name's membership row wins whole, so tommy's own-account rows carried from the old name's share go
    // with the switch the kept row does not have; a person whose kept row has it on keeps theirs.
    let mut rig = Rig::new(&world());
    switched(&rig);
    folder(&rig, NEW);
    set_tables(
        &mut rig,
        &json!({
            "members": {
                OLD: {
                    "tommy": {"preset": "member", "own_accounts": true},
                    "veralyn": {"preset": "member", "own_accounts": true},
                },
                NEW: {"tommy": {"preset": "member"}, "veralyn": {"preset": "member", "own_accounts": true}},
            },
            "profiles": {
                "googledrive/t-1": {"person": "tommy", "by_person": true},
                "googledrive/v-1": {"person": "veralyn", "by_person": true},
            },
            "grants": {
                "ask-kai@tommy": {"googledrive": "googledrive/t-1"},
                "ask-kai@veralyn": {"googledrive": "googledrive/v-1"},
            },
        }),
    );
    let said = rename(&mut rig, OLD, NEW).unwrap();
    assert_eq!(said["state"], "moving", "{said}");
    let t = rig.tables();
    assert!(
        t["grants"].get("whos-kai@tommy").is_none(),
        "{}",
        t["grants"]
    );
    assert_eq!(
        t["grants"]["whos-kai@veralyn"]["googledrive"],
        "googledrive/v-1"
    );
    // the account itself is the person's, kept for their other agents
    assert!(t["profiles"].get("googledrive/t-1").is_some());
}
