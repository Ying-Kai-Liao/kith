//! The disk half of `agents.rename` (design 2026-12-01-agent-rename, P2): after the commit the mover moves the folder, the room
//! ledger and the transcripts, carries the cost rows, and marks the record `done`; every step is idempotent and a crash
//! between the commit and the move is repaired at the next start. Kai's case is the fixture (`ask-kai` is now `whos-kai`,
//! tommy had a budget on the first).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use kith_kernel::paths::Paths;
use serde_json::{Value, json};

use super::agent_rename::{NEW, OLD, call, count, exec, folder, rename, rig_of, unfolder, world};
use super::writes::Rig;
use crate::authority::agent_move::{AgentMove, Door, run, unfinished};
use crate::authority::agents;
use crate::authority::revoke::Life;
use crate::transcripts::slug;

/// The record's `at` in these tests (the rig's clock).
const AT: i64 = 1_800_000_000_000;

struct World {
    rig: Arc<Mutex<Rig>>,
    door: Door,
    mv: AgentMove,
    cfg: PathBuf,
    state: PathBuf,
    machine: PathBuf,
    agents: PathBuf,
}

fn world_of(rig: Rig) -> World {
    let life = Life::beside(&rig.c);
    let home = life.state.parent().unwrap().to_path_buf();
    let cfg = home.join("claude-cfg");
    std::fs::create_dir_all(&cfg).unwrap();
    let folders = Paths {
        home: home.clone(),
        state: life.state.clone(),
        agents: life.agents.clone(),
        home_real: home.clone(),
        state_real: life.state.clone(),
        agents_real: life.agents.clone(),
        machine: life.machine.clone(),
        secrets: home.join("secrets"),
        logs: home.join("logs"),
        cache: home.join("cache"),
        store: home.join("store"),
    };
    let mv = AgentMove {
        folders,
        kernel: rig.c.kernel.clone(),
        config_dirs: vec![cfg.clone()],
        seq: 1,
        attempt: 0,
    };
    let (state, machine, agents) = (life.state, life.machine, life.agents);
    let rig = Arc::new(Mutex::new(rig));
    let r = rig.clone();
    let door: Door = Arc::new(move |f| f(&mut r.lock().unwrap().core));
    World {
        rig,
        door,
        mv,
        cfg,
        state,
        machine,
        agents,
    }
}

impl World {
    fn rename(&self) -> Value {
        rename(&mut self.rig.lock().unwrap(), OLD, NEW).unwrap()
    }
    fn exec(&self, sql: &str) {
        exec(&self.rig.lock().unwrap(), sql);
    }
    fn record(&self) -> Value {
        let t = self.rig.lock().unwrap().tables();
        t["agent_renames"][0].clone()
    }
    fn project(&self, home: &str) -> PathBuf {
        self.cfg
            .join("projects")
            .join(slug(&self.agents.join(home).to_string_lossy()))
    }
    fn run(&self) -> crate::authority::agent_move::AgentReport {
        run(&self.door, &self.mv)
    }
}

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn set_mtime(p: &Path, ms: i64) {
    let t = std::time::UNIX_EPOCH + std::time::Duration::from_millis(u64::try_from(ms).unwrap());
    std::fs::File::options()
        .write(true)
        .open(p)
        .unwrap()
        .set_modified(t)
        .unwrap();
}

/// A cost ledger with the two tables the rename touches, rows of tommy's sessions on the old agent.
fn cost_db(w: &World) -> rusqlite::Connection {
    std::fs::create_dir_all(&w.machine).unwrap();
    let c = rusqlite::Connection::open(w.machine.join("cost.db")).unwrap();
    c.execute_batch(
        "create table req (id text primary key, session text, ts text, agent text, cost real);
         create table runs (session text primary key, agent text, started text);
         insert into runs values ('s-before', 'ask-kai', '2027-01-14T00:00:00'),
                                 ('s-after', 'ask-kai', '2027-01-16T00:00:00'),
                                 ('s-other', 'garden', '2027-01-14T00:00:00');
         insert into req values ('r1', 's-before', '2027-01-14T00:00:01.000Z', 'main', 2.5),
                                ('r2', 's-before', '2027-01-14T00:00:02.000Z', 'ask-kai', 0.5),
                                ('r3', 's-after', '2027-01-16T00:00:01.000Z', 'main', 4.0),
                                ('r4', 's-after', '2027-01-16T00:00:02.000Z', 'ask-kai', 1.0),
                                ('r5', 's-other', '2027-01-14T00:00:01.000Z', 'main', 9.0),
                                ('r6', null, '2027-01-14T00:00:03.000Z', 'kith:ask-kai:sub', 1.0),
                                ('r7', null, '2027-01-16T00:00:03.000Z', 'kith:ask-kai:sub', 1.0),
                                ('r8', null, '2027-01-14T00:00:04.000Z', 'kith:ask-kai-two:x', 1.0),
                                ('r9', null, '2027-01-14T00:00:05.000Z', 'hq:ask-kai', 1.0);",
    )
    .unwrap();
    c
}

/// What the guest budget check reads: the spend of the runs an agent name made (the `hq_req` join), up to `before`.
fn spent(c: &rusqlite::Connection, agent: &str, before: &str) -> f64 {
    c.query_row(
        "select coalesce(sum(cost), 0) from req left join runs using (session) where runs.agent = ?1 and req.ts < ?2",
        [agent, before],
        |r| r.get(0),
    )
    .unwrap()
}

fn is_done(w: &World) -> bool {
    w.record()["state"] == "done"
}

#[test]
fn a_crash_between_the_commit_and_the_move_is_repaired_at_the_next_start() {
    let w = world_of(rig_of(&world()));
    let said = w.rename();
    assert_eq!(said["state"], "moving");
    // the daemon died here: the record is `moving`, the folder is where it was
    assert!(w.agents.join(OLD).is_dir() && !w.agents.join(NEW).exists());
    let list = unfinished(&w.rig.lock().unwrap().core, &w.mv).unwrap();
    assert_eq!(list.iter().map(|m| m.seq).collect::<Vec<_>>(), [1]);
    let report = w.run();
    assert!(report.done, "{:?}", report.notes);
    assert!(w.agents.join(NEW).join("role").is_dir() && !w.agents.join(OLD).exists());
    assert!(is_done(&w));
    assert_eq!(
        w.record()["steps"],
        json!([
            "folder",
            "ledger",
            "transcripts",
            "registry",
            "cost",
            "sched",
            "pins",
            "agents-json"
        ])
    );
    // nothing left to repair
    assert!(
        unfinished(&w.rig.lock().unwrap().core, &w.mv)
            .unwrap()
            .is_empty()
    );
    // a new `ask-kai` is allowed again once the record is done
    assert!(!agents::moving_from(w.rig.lock().unwrap().core.conn(), OLD).unwrap());
}

#[test]
fn every_step_run_again_is_a_no_op() {
    let w = world_of(rig_of(&world()));
    w.rename();
    write(&w.state.join("room-ledger").join(OLD).join("r1.json"), "{}");
    let cost = cost_db(&w);
    assert!(w.run().done);
    let before = w.record();
    let tree = |p: &Path| -> Vec<String> {
        let mut v: Vec<String> = walk(p);
        v.sort();
        v
    };
    let (a, s) = (tree(&w.agents), tree(&w.state));
    // run every step again, with the record cleared of its steps and its state
    w.rig
        .lock()
        .unwrap()
        .core
        .conn()
        .execute(
            "UPDATE authority_settings SET value = json_set(value, '$[0].state', 'moving', '$[0].steps', json('[]')) WHERE key = 'agent_renames'",
            [],
        )
        .unwrap();
    let again = w.run();
    assert!(again.done, "{:?}", again.notes);
    assert_eq!(w.record(), before);
    assert_eq!((tree(&w.agents), tree(&w.state)), (a, s));
    assert_eq!(spent(&cost, NEW, "2027-02-01"), 3.0);
}

fn walk(p: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
        out.push(e.path().to_string_lossy().into_owned());
        if e.path().is_dir() {
            out.extend(walk(&e.path()));
        }
    }
    out
}

#[test]
fn a_new_ask_kai_made_before_the_repair_keeps_its_own_transcripts_and_cost_rows() {
    let w = world_of(rig_of(&world()));
    // a conversation of the old agent whose engine session the core holds, and the files of three sessions in the project
    w.exec(&format!(
        "INSERT INTO conversations (id, agent, engine, created_at, updated_at) VALUES ('c-old', '{OLD}', 'claude', 1, 1);"
    ));
    let old_project = w.project(OLD);
    let ptr = old_project.join("sid-held.jsonl");
    w.exec(&format!(
        "INSERT INTO engine_sessions (conversation, account, engine, session_id, pointer, cwd, created_at)
         VALUES ('c-old', 'claude', 'claude', 'sid-held', '{}', '{}', 1);",
        ptr.display(),
        w.agents.join(OLD).display()
    ));
    write(&ptr, "held");
    write(&old_project.join("sid-held").join("sub").join("a.txt"), "a");
    write(&old_project.join("sid-before.jsonl"), "before");
    write(&old_project.join("sid-later.jsonl"), "later");
    set_mtime(&old_project.join("sid-held.jsonl"), AT + 10_000);
    set_mtime(&old_project.join("sid-before.jsonl"), AT - 10_000);
    set_mtime(&old_project.join("sid-later.jsonl"), AT + 10_000);
    let cost = cost_db(&w);
    let said = w.rename();
    assert_eq!(said["state"], "moving");
    // the folder moved and the run died before the rest; then someone made a new ask-kai
    std::fs::rename(w.agents.join(OLD), w.agents.join(NEW)).unwrap();
    folder_again(&w);
    w.exec(
        "UPDATE authority_settings SET value = json_set(value, '$[0].steps', json('[\"folder\"]')) WHERE key = 'agent_renames'",
    );
    let report = w.run();
    assert!(report.done, "{:?}", report.notes);
    let new_project = w.project(NEW);
    // the held session and what was there when the rename committed are copied; the later one is the new ask-kai's
    assert_eq!(
        std::fs::read_to_string(new_project.join("sid-held.jsonl")).unwrap(),
        "held"
    );
    assert!(new_project.join("sid-held/sub/a.txt").is_file());
    assert!(new_project.join("sid-before.jsonl").is_file());
    assert!(!new_project.join("sid-later.jsonl").exists());
    // nothing is deleted from the old project
    assert!(
        old_project.join("sid-later.jsonl").is_file()
            && old_project.join("sid-held.jsonl").is_file()
    );
    // the row follows the files
    let (cwd, pointer): (String, String) = w
        .rig
        .lock()
        .unwrap()
        .core
        .conn()
        .query_row(
            "SELECT cwd, pointer FROM engine_sessions WHERE conversation = 'c-old'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(Path::new(&cwd), w.agents.join(NEW));
    assert_eq!(Path::new(&pointer), new_project.join("sid-held.jsonl"));
    // cost: the rows made up to the rename carry over, the later agent's stay
    assert_eq!(spent(&cost, NEW, "2027-02-01"), 3.0);
    assert_eq!(spent(&cost, OLD, "2027-02-01"), 5.0);
    let agent_of = |id: &str| -> String {
        cost.query_row("select agent from req where id = ?1", [id], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(
        (agent_of("r2"), agent_of("r4")),
        (NEW.to_owned(), OLD.to_owned())
    );
}

/// A folder named `ask-kai` made again after the old one moved.
fn folder_again(w: &World) {
    let d = w.agents.join(OLD).join("role");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("agent.md"), "---\nname: ask-kai\n---\n").unwrap();
}

#[test]
fn tommys_spend_on_the_new_name_equals_what_he_spent_on_the_old() {
    let w = world_of(rig_of(&world()));
    let cost = cost_db(&w);
    let before = spent(&cost, OLD, "2027-01-15");
    assert_eq!(before, 3.0);
    w.rename();
    assert!(w.run().done);
    assert_eq!(spent(&cost, NEW, "2027-01-15"), before);
    assert_eq!(spent(&cost, OLD, "2027-01-15"), 0.0);
    // other agents' rows are not touched
    assert_eq!(spent(&cost, "garden", "2027-02-01"), 9.0);
}

#[test]
fn the_room_ledger_moves_and_the_next_room_note_is_not_recorded_wide() {
    let w = world_of(rig_of(&world()));
    // the old agent had recorded a note for the owner alone
    let ledger = w.state.join("room-ledger").join(OLD).join("r1.json");
    write(&ledger, &json!({"rooms/r1/n.md": ["kai"]}).to_string());
    w.rename();
    assert!(w.run().done);
    assert!(!w.state.join("room-ledger").join(OLD).exists());
    let moved = w.state.join("room-ledger").join(NEW).join("r1.json");
    assert!(moved.is_file());
    // a later write of that note by the renamed agent, with tommy in the room: the record stays narrow
    let home = w.agents.join(NEW);
    write(&home.join("memory/rooms/r1/n.md"), "x");
    let ctx = kith_kernel::room_ledger::Ctx {
        state: w.state.clone(),
        room: "r1".into(),
        members: "kai,tommy".into(),
    };
    let input = json!({"tool_input": {"file_path": home.join("memory/rooms/r1/n.md")}}).to_string();
    let args: Vec<String> = ["post", "--agent", NEW, "--home", &home.to_string_lossy()]
        .map(str::to_owned)
        .to_vec();
    kith_kernel::room_ledger::run(&ctx, &args, &mut input.as_bytes());
    let kept: Value = serde_json::from_str(&std::fs::read_to_string(&moved).unwrap()).unwrap();
    assert_eq!(kept["rooms/r1/n.md"], json!(["kai"]));
}

#[test]
fn a_hand_moved_record_copies_the_transcripts_and_ends_done() {
    let w = world_of({
        let rig = rig_of(&world());
        // Kai's Mac: the folder is already whos-kai, the transcripts are under the ask-kai slug
        unfolder(&rig, OLD);
        folder(&rig, NEW);
        rig
    });
    let old_project = w.project(OLD);
    write(&old_project.join("s1.jsonl"), "one");
    set_mtime(&old_project.join("s1.jsonl"), AT - 5_000);
    write(&w.state.join("room-ledger").join(OLD).join("r1.json"), "{}");
    let cost = cost_db(&w);
    let said = w.rename();
    assert_eq!(said["handMoved"], true);
    let report = w.run();
    assert!(report.done, "{:?}", report.notes);
    assert!(w.project(NEW).join("s1.jsonl").is_file() && old_project.join("s1.jsonl").is_file());
    assert!(
        w.state
            .join("room-ledger")
            .join(NEW)
            .join("r1.json")
            .is_file()
    );
    assert_eq!(spent(&cost, NEW, "2027-02-01"), 3.0 + 0.0);
    assert!(is_done(&w));
    // the hand-moved folder is not touched: the new one is the owner's
    assert!(w.agents.join(NEW).join("role").is_dir());
}

#[test]
fn a_step_that_fails_leaves_the_record_moving_and_is_retried() {
    let w = world_of(rig_of(&world()));
    w.rename();
    // a ledger that is not a database makes the cost step fail after the steps before it went through
    write(&w.state.join("room-ledger").join(OLD).join("r1.json"), "{}");
    write(&w.machine.join("cost.db"), "not a database");
    let report = w.run();
    assert!(!report.done);
    assert!(
        report.notes.iter().any(|n| n.contains("step cost failed")),
        "{:?}",
        report.notes
    );
    assert_eq!(w.record()["state"], "moving");
    assert_eq!(
        w.record()["steps"],
        json!(["folder", "ledger", "transcripts", "registry"])
    );
    std::fs::remove_file(w.machine.join("cost.db")).unwrap();
    let again = w.run();
    assert!(again.done, "{:?}", again.notes);
    assert!(
        w.state
            .join("room-ledger")
            .join(NEW)
            .join("r1.json")
            .is_file()
    );
}

#[test]
fn the_kith_sched_keys_follow_and_a_tombstone_is_left_alone() {
    let w = world_of(rig_of(&world()));
    let dir = w.machine.join("sched");
    write(
        &dir.join("state.json"),
        &json!({"tick": 1, "last": {"ask-kai/tidy": {"at": "2027-01-14T00:00"}, "garden/x": {"at": "y"}}}).to_string(),
    );
    write(&dir.join("ask-kai.jobs.lock"), "");
    w.rename();
    assert!(w.run().done);
    let state: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("state.json")).unwrap()).unwrap();
    assert_eq!(state["last"]["whos-kai/tidy"]["at"], "2027-01-14T00:00");
    assert!(state["last"].get("ask-kai/tidy").is_none() && state["last"]["garden/x"]["at"] == "y");
    assert!(dir.join("whos-kai.jobs.lock").is_file() && !dir.join("ask-kai.jobs.lock").exists());
}

#[test]
fn two_renames_in_a_row_move_in_commit_order() {
    let w = world_of(rig_of(&world()));
    w.rename();
    assert!(w.run().done);
    // whos-kai becomes third
    let mut rig = w.rig.lock().unwrap();
    let said = call(
        &mut rig,
        "agents.rename",
        &json!({"old": NEW, "to": "third"}),
    )
    .unwrap();
    assert_eq!(
        (said["seq"].as_i64(), said["state"].as_str()),
        (Some(2), Some("moving"))
    );
    drop(rig);
    let mv2 = AgentMove {
        seq: 2,
        ..w.mv.clone()
    };
    assert!(run(&w.door, &mv2).done);
    assert!(w.agents.join("third").is_dir() && !w.agents.join(NEW).exists());
    // the same record queued twice finds it done and changes nothing
    assert!(run(&w.door, &mv2).done);
    assert_eq!(
        count(
            &w.rig.lock().unwrap(),
            "SELECT COUNT(*) FROM authority_settings WHERE key = 'agent_renames'"
        ),
        1
    );
}

#[test]
fn a_dry_run_changes_nothing_and_answers_what_the_real_run_answers() {
    let w = world_of(rig_of(&world()));
    // a leftover of an earlier whos-kai, which the real run drops and says so
    {
        let mut guard = w.rig.lock().unwrap();
        let rig = &mut *guard;
        crate::authority::store::run(&mut rig.core, &rig.c, |a| {
            a["members"][NEW] = json!({"veralyn": {"preset": "guest"}});
            Ok(())
        })
        .unwrap();
    }
    w.exec(&format!(
        "INSERT INTO conversations (id, agent, engine, created_at, updated_at) VALUES ('c-old', '{OLD}', 'claude', 1, 1);
         INSERT INTO sched_index (agent, hash, at) VALUES ('{OLD}', 'h', 1), ('{NEW}', 'h2', 2);"
    ));
    let dump = |w: &World| -> String {
        let rig = w.rig.lock().unwrap();
        let conn = rig.core.conn();
        let mut out = String::new();
        for (t, cols) in [
            ("conversations", "id, agent"),
            ("sched_index", "agent, hash"),
            ("memberships", "agent, person, preset"),
            ("authority_settings", "key, value"),
        ] {
            let mut st = conn
                .prepare(&format!("SELECT {cols} FROM {t} ORDER BY 1, 2"))
                .unwrap();
            let rows = st
                .query_map([], |r| {
                    let n = r.as_ref().column_count();
                    Ok((0..n)
                        .map(|i| format!("{:?}", r.get_ref(i).unwrap()))
                        .collect::<Vec<_>>()
                        .join("|"))
                })
                .unwrap();
            for row in rows {
                let _ = writeln!(out, "{t}: {}", row.unwrap());
            }
        }
        out
    };
    let before = dump(&w);
    let dry = {
        let mut rig = w.rig.lock().unwrap();
        call(
            &mut rig,
            "agents.rename",
            &json!({"old": OLD, "to": NEW, "dryRun": true}),
        )
        .unwrap()
    };
    assert_eq!(dump(&w), before, "a dry run leaves core.db as it was");
    assert!(dry.get("agentMove").is_none());
    assert!(!dry["dropped"].as_array().unwrap().is_empty(), "{dry}");
    let real = w.rename();
    let mut real_answer = real.clone();
    real_answer.as_object_mut().unwrap().remove("agentMove");
    assert_eq!(dry, real_answer);
    assert_ne!(dump(&w), before);
}

#[test]
fn a_dry_run_is_refused_where_the_real_run_is() {
    let w = world_of(rig_of(&world()));
    let mut rig = w.rig.lock().unwrap();
    let err = call(
        &mut rig,
        "agents.rename",
        &json!({"old": OLD, "to": "garden", "dryRun": true}),
    )
    .unwrap_err();
    assert!(err.contains("both ask-kai and garden exist"), "{err}");
}

#[test]
fn a_rename_is_refused_while_the_claims_are_still_files() {
    let w = world_of(rig_of(&world()));
    agents::tests_support::CLAIMS_ARE_FILES.with(|c| c.set(true));
    let err = {
        let mut rig = w.rig.lock().unwrap();
        call(&mut rig, "agents.rename", &json!({"old": OLD, "to": NEW})).unwrap_err()
    };
    agents::tests_support::CLAIMS_ARE_FILES.with(|c| c.set(false));
    assert!(err.contains("claims are still files"), "{err}");
    assert!(w.record().is_null());
}

#[test]
fn the_folder_thread_runs_a_queued_rename_and_the_answer_says_done() {
    let w = world_of(rig_of(&world()));
    let said = w.rename();
    let cache = crate::packages::PackageCache::start(None);
    // no door yet: the work waits for the next start and the record stays `moving`
    let early = cache.queue_agent_move(w.mv.clone());
    let early = early.finish(said.clone(), std::time::Duration::from_secs(10));
    assert_eq!(early["state"], "moving");
    assert!(w.agents.join(OLD).is_dir());
    cache.set_door(w.door.clone());
    let wait = cache.queue_agent_move(w.mv.clone());
    let late = wait.finish(said, std::time::Duration::from_secs(10));
    assert_eq!(late["state"], "done", "{late}");
    assert!(w.agents.join(NEW).is_dir() && is_done(&w));
}

fn agent_of(c: &rusqlite::Connection, id: &str) -> String {
    c.query_row("select agent from req where id = ?1", [id], |r| r.get(0))
        .unwrap()
}

#[test]
fn subagent_calls_of_the_old_name_follow_up_to_the_bound_and_only_for_that_name() {
    let w = world_of(rig_of(&world()));
    let cost = cost_db(&w);
    w.rename();
    assert!(w.run().done);
    let got: Vec<String> = ["r6", "r7", "r8", "r9"]
        .iter()
        .map(|id| agent_of(&cost, id))
        .collect();
    assert_eq!(
        got,
        [
            "kith:whos-kai:sub",
            "kith:ask-kai:sub",
            "kith:ask-kai-two:x",
            "hq:whos-kai"
        ]
    );
}

/// A conversation of the old agent with an engine session whose files are in the project of `cwd`.
fn session(w: &World, conv: &str, sid: &str, cwd: &Path, project_of: &Path, body: &str) -> PathBuf {
    let ptr = w
        .cfg
        .join("projects")
        .join(slug(&project_of.to_string_lossy()))
        .join(format!("{sid}.jsonl"));
    w.exec(&format!(
        "INSERT INTO conversations (id, agent, engine, created_at, updated_at) VALUES ('{conv}', '{OLD}', 'claude', 1, 1);
         INSERT INTO engine_sessions (conversation, account, engine, session_id, pointer, cwd, created_at)
         VALUES ('{conv}', 'claude', 'claude', '{sid}', '{}', '{}', 1);",
        ptr.display(),
        cwd.display()
    ));
    write(&ptr, body);
    ptr
}

fn row_of(w: &World, conv: &str) -> (String, String) {
    w.rig
        .lock()
        .unwrap()
        .core
        .conn()
        .query_row(
            "SELECT cwd, pointer FROM engine_sessions WHERE conversation = ?1",
            [conv],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
}

#[test]
fn a_guests_run_under_the_home_is_copied_and_a_folder_named_like_the_agent_is_not_touched() {
    let w = world_of(rig_of(&world()));
    let guest_old = w.agents.join(OLD).join("files/people/tommy");
    let guest_ptr = session(&w, "c-tommy", "sid-t", &guest_old, &guest_old, "tommy");
    // a project that is only named like the agent
    let elsewhere = w.cfg.parent().unwrap().join("Workspace").join(OLD);
    std::fs::create_dir_all(&elsewhere).unwrap();
    let other_ptr = session(&w, "c-other", "sid-o", &elsewhere, &elsewhere, "other");
    // and a guest's session no row names, found by the sweep of the guests' folders
    let swept = w
        .cfg
        .join("projects")
        .join(format!(
            "{}-files-people-veralyn",
            slug(&w.agents.join(OLD).to_string_lossy())
        ))
        .join("sid-v.jsonl");
    write(&swept, "veralyn");
    set_mtime(&swept, AT - 1_000);
    // the terminal registry holds the guest's session too
    let reg = w.state.join("live/terminal/sid-t.json");
    write(
        &reg,
        &json!({
            "v": 1, "sessionId": "sid-t", "agent": OLD, "cwd": guest_old.display().to_string(),
            "transcriptPath": guest_ptr.display().to_string(), "recordedAt": (AT - 5_000) * 1_000_000,
        })
        .to_string(),
    );
    w.rename();
    assert!(w.run().done);
    let new_guest = w.agents.join(NEW).join("files/people/tommy");
    let (cwd, pointer) = row_of(&w, "c-tommy");
    assert_eq!(Path::new(&cwd), new_guest);
    assert_eq!(
        Path::new(&pointer),
        w.cfg
            .join("projects")
            .join(slug(&new_guest.to_string_lossy()))
            .join("sid-t.jsonl")
    );
    assert_eq!(std::fs::read_to_string(&pointer).unwrap(), "tommy");
    let entry: Value = serde_json::from_str(&std::fs::read_to_string(&reg).unwrap()).unwrap();
    assert_eq!(Path::new(entry["cwd"].as_str().unwrap()), new_guest);
    assert_eq!(entry["transcriptPath"].as_str().unwrap(), pointer);
    assert_eq!(entry["agent"], NEW);
    assert!(guest_ptr.is_file());
    assert!(
        w.cfg
            .join("projects")
            .join(format!(
                "{}-files-people-veralyn",
                slug(&w.agents.join(NEW).to_string_lossy())
            ))
            .join("sid-v.jsonl")
            .is_file()
    );
    // the folder named like the agent is somebody else's project
    assert_eq!(
        row_of(&w, "c-other"),
        (
            elsewhere.display().to_string(),
            other_ptr.display().to_string()
        )
    );
    assert!(
        !w.cfg
            .join("projects")
            .join(slug(
                &elsewhere.parent().unwrap().join(NEW).to_string_lossy()
            ))
            .exists()
    );
}

#[test]
fn an_agents_folder_that_is_a_link_gets_its_slugs_from_the_real_path() {
    let w = {
        let mut w = world_of(rig_of(&world()));
        // the agents folder is reached through a link; Claude's cwd is the real path
        let link = w.agents.parent().unwrap().join("agents-link");
        std::os::unix::fs::symlink(&w.agents, &link).unwrap();
        w.mv.folders.agents = link;
        w
    };
    let real = std::fs::canonicalize(&w.agents).unwrap();
    let cwd = real.join(OLD);
    let ptr = session(&w, "c-real", "sid-r", &cwd, &cwd, "real");
    w.rename();
    let report = w.run();
    assert!(report.done, "{:?}", report.notes);
    assert!(w.agents.join(NEW).is_dir());
    let (got_cwd, got_ptr) = row_of(&w, "c-real");
    assert_eq!(Path::new(&got_cwd), real.join(NEW));
    assert_eq!(
        Path::new(&got_ptr),
        w.cfg
            .join("projects")
            .join(slug(&real.join(NEW).to_string_lossy()))
            .join("sid-r.jsonl")
    );
    assert!(ptr.is_file() && Path::new(&got_ptr).is_file());
}

#[test]
fn the_terminal_registry_names_the_new_agent_so_a_resume_under_it_works() {
    let w = world_of(rig_of(&world()));
    let reg = w.state.join("live/terminal");
    let old_home = w.agents.join(OLD);
    let old_project = w.project(OLD);
    let entry = |sid: &str, at_ns: i64| {
        json!({
            "v": 1, "sessionId": sid, "agent": OLD, "cwd": old_home.display().to_string(),
            "transcriptPath": old_project.join(format!("{sid}.jsonl")).display().to_string(),
            "recordedAt": at_ns, "kind": "terminal",
        })
    };
    // one recorded before the rename, one by a later ask-kai, one the core also holds as a row
    write(
        &reg.join("sid-a.json"),
        &entry("sid-a", (AT - 5_000) * 1_000_000).to_string(),
    );
    write(
        &reg.join("sid-b.json"),
        &entry("sid-b", (AT + 5_000) * 1_000_000).to_string(),
    );
    w.exec(&format!(
        "INSERT INTO session_records (sid, record, recorded_at, proc_start, updated_at) VALUES ('sid-c', '{}', {}, '', 1);",
        entry("sid-c", (AT - 6_000) * 1_000_000),
        (AT - 6_000) * 1_000_000
    ));
    w.rename();
    assert!(w.run().done);
    let read = |sid: &str| -> Value {
        serde_json::from_str(&std::fs::read_to_string(reg.join(format!("{sid}.json"))).unwrap())
            .unwrap()
    };
    let a = read("sid-a");
    assert_eq!(a["agent"], NEW);
    // what `kith whos-kai --resume sid-a` checks: the session belongs to the agent and its folder is there
    assert_eq!(Path::new(a["cwd"].as_str().unwrap()), w.agents.join(NEW));
    assert!(Path::new(a["cwd"].as_str().unwrap()).is_dir());
    assert_eq!(
        Path::new(a["transcriptPath"].as_str().unwrap()),
        w.project(NEW).join("sid-a.jsonl")
    );
    assert_eq!(a["recordedAt"], json!((AT - 5_000) * 1_000_000));
    // the later agent's session is not ours
    assert_eq!(read("sid-b")["agent"], OLD);
    let row: String = w
        .rig
        .lock()
        .unwrap()
        .core
        .conn()
        .query_row(
            "SELECT record FROM session_records WHERE sid = 'sid-c'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let row: Value = serde_json::from_str(&row).unwrap();
    assert_eq!(
        (
            row["agent"].as_str(),
            Path::new(row["cwd"].as_str().unwrap())
        ),
        (Some(NEW), w.agents.join(NEW).as_path())
    );
}

#[test]
fn both_folders_on_the_normal_path_fail_the_step_and_the_record_stays_moving() {
    let w = world_of(rig_of(&world()));
    w.rename();
    // somebody made whos-kai after the commit
    let d = w.agents.join(NEW).join("role");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("agent.md"), "---\nname: whos-kai\n---\n").unwrap();
    let report = w.run();
    assert!(!report.done);
    assert!(
        report
            .notes
            .iter()
            .any(|n| n.contains("step folder failed") && n.contains("both")),
        "{:?}",
        report.notes
    );
    assert_eq!(w.record()["state"], "moving");
    assert_eq!(w.record()["steps"], json!([]));
    assert!(w.agents.join(OLD).is_dir());
    std::fs::remove_dir_all(w.agents.join(NEW)).unwrap();
    assert!(w.run().done);
}

#[test]
fn what_a_removed_new_name_left_on_disk_is_set_aside_and_never_beats_the_old_ones() {
    let w = world_of(rig_of(&world()));
    let pins = w.mv.folders.store.join(".pointers");
    write(&pins.join("ask-kai.pin"), "7");
    write(&pins.join("whos-kai.pin"), "3");
    let ledger = w.state.join("room-ledger");
    write(
        &ledger.join(OLD).join("r1.json"),
        &json!({"n": ["kai"]}).to_string(),
    );
    write(
        &ledger.join(NEW).join("r1.json"),
        &json!({"n": ["kai", "tommy"]}).to_string(),
    );
    let sched = w.machine.join("sched");
    write(
        &sched.join("state.json"),
        &json!({"last": {"ask-kai/tidy": {"at": "old"}, "whos-kai/tidy": {"at": "leftover"}, "whos-kai/other": {"at": "x"}}}).to_string(),
    );
    w.rename();
    let report = w.run();
    assert!(report.done, "{:?}", report.notes);
    assert_eq!(
        std::fs::read_to_string(pins.join("whos-kai.pin")).unwrap(),
        "7"
    );
    assert_eq!(
        std::fs::read_to_string(pins.join("whos-kai.pin.leftover-1")).unwrap(),
        "3"
    );
    assert!(!pins.join("ask-kai.pin").exists());
    assert_eq!(
        std::fs::read_to_string(ledger.join(NEW).join("r1.json"))
            .unwrap()
            .replace(char::is_whitespace, ""),
        r#"{"n":["kai"]}"#
    );
    assert!(ledger.join("whos-kai.leftover-1").join("r1.json").is_file());
    let state: Value =
        serde_json::from_str(&std::fs::read_to_string(sched.join("state.json")).unwrap()).unwrap();
    assert_eq!(state["last"]["whos-kai/tidy"]["at"], "old");
    assert!(state["last"].get("whos-kai/other").is_none());
    // the record lists them
    let notes = w.record()["notes"].to_string();
    assert!(
        notes.contains("pin") && notes.contains("room ledger") && notes.contains("schedule state"),
        "{notes}"
    );
}

#[test]
fn on_a_hand_moved_folder_the_ledgers_merge_note_by_note_and_the_narrowest_wins() {
    let w = world_of({
        let rig = rig_of(&world());
        unfolder(&rig, OLD);
        folder(&rig, NEW);
        rig
    });
    let ledger = w.state.join("room-ledger");
    write(
        &ledger.join(OLD).join("r1.json"),
        &json!({"both": ["kai", "tommy"], "old-only": ["kai"]}).to_string(),
    );
    write(
        &ledger.join(OLD).join("r2.json"),
        &json!({"x": ["kai"]}).to_string(),
    );
    write(
        &ledger.join(NEW).join("r1.json"),
        &json!({"both": ["kai", "veralyn"], "new-only": ["veralyn"]}).to_string(),
    );
    w.rename();
    assert!(w.run().done);
    let read = |f: &str| -> Value {
        serde_json::from_str(&std::fs::read_to_string(ledger.join(NEW).join(f)).unwrap()).unwrap()
    };
    assert_eq!(
        read("r1.json"),
        json!({"both": ["kai"], "old-only": ["kai"], "new-only": ["veralyn"]})
    );
    assert_eq!(read("r2.json"), json!({"x": ["kai"]}));
    assert!(!ledger.join(OLD).exists());
}

#[test]
fn a_run_that_could_not_reach_the_core_is_retried_on_the_folder_thread() {
    crate::packages::TEST_RETRY_MS.store(20, std::sync::atomic::Ordering::SeqCst);
    let w = world_of(rig_of(&world()));
    let said = w.rename();
    let cache = crate::packages::PackageCache::start(None);
    // the core is not reachable (no door): the first run fails and says so
    let first = cache
        .queue_agent_move(w.mv.clone())
        .finish(said, std::time::Duration::from_secs(10));
    assert_eq!(first["state"], "moving");
    cache.set_door(w.door.clone());
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !is_done(&w) && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    crate::packages::TEST_RETRY_MS.store(0, std::sync::atomic::Ordering::SeqCst);
    assert!(is_done(&w), "the record was not finished by the retry");
    assert!(w.agents.join(NEW).is_dir());
}
