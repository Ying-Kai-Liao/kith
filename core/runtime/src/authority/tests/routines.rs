//! A guest's routines (design 2026-12-23-guest-routines, the first part): the share's number, the owner's switch, the
//! rule `routines_ok`, and the stop of the pair's scheduled work in the transaction that takes the right away.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use serde_json::{Value, json};

use super::agent_rename::{NEW, OLD, folder, rename, rig_of, unfolder, world as rename_world};
use super::writes::Rig;
use crate::authority::call;
use crate::authority::revoke::Life;
use crate::authority::routines::routines_ok;
use crate::authority::store;
use crate::conversations::claims;
use crate::cutover::state::{self, Phase, Switch};
use crate::error::Error;
use crate::layout::Layout;

fn world() -> Value {
    json!({
        "people": {
            "kai": {"owner": true},
            "sam": {"name": "Sam", "was": ["samuel"]},
            "amy": {},
            "bot-a": {"bot_of": "sam"},
        },
        "presets": {"member": {"mode": "acceptEdits"}, "guest": {"mode": "default"}},
        "members": {
            "house": {"*": {"preset": "guest"}, "sam": {"preset": "guest"}, "amy": {}, "bot-a": {}, "kai": {}},
            "garden": {"sam": {}},
        },
    })
}

/// A core that is the authority: the switch is one of kith-auth's routed writes (`viaSwitch`).
fn switched(auth: &Value) -> Rig {
    let rig = Rig::new(auth);
    record_switched(&Life::beside(&rig.c).machine);
    rig
}

fn record_switched(machine: &Path) {
    let s = Switch {
        phase: Phase::Switched,
        snapshot: None,
        at: 1,
    };
    state::write(&Layout::new(machine), "authority", &s).unwrap();
}

/// The tables as the core reads them, numbers and all.
fn raw(rig: &mut Rig) -> Value {
    store::read(&mut rig.core, Value::clone).unwrap()
}

fn share(rig: &mut Rig, agent: &str, person: &str) -> i64 {
    raw(rig)["members"][agent][person]["share"]
        .as_i64()
        .unwrap_or_else(|| panic!("{agent}/{person} has no number"))
}

fn numbers(rig: &mut Rig) -> Vec<i64> {
    let t = raw(rig);
    let mut out: Vec<i64> = t["members"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|rows| rows.as_object().unwrap())
        .filter_map(|(person, row)| {
            assert_eq!(row.get("share").is_some(), person != "*", "{person}");
            row["share"].as_i64()
        })
        .collect();
    out.sort_unstable();
    out
}

fn distinct(mut all: Vec<i64>) -> bool {
    let n = all.len();
    all.dedup();
    all.len() == n
}

pub(super) fn switch(rig: &mut Rig, agent: &str, person: &str, on: bool) -> Result<Value, String> {
    rig.call(
        "people.routines",
        &json!({"agent": agent, "person": person, "off": !on, "viaSwitch": true}),
    )
}

fn ok(rig: &mut Rig, agent: &str, person: &str, share: i64) -> bool {
    let t = raw(rig);
    routines_ok(&t, agent, person, share)
}

fn unshare(rig: &mut Rig, agent: &str, person: &str) {
    rig.call("people.revoke", &json!({"agent": agent, "person": person}))
        .unwrap();
}

fn give(rig: &mut Rig, agent: &str, person: &str) {
    rig.call("people.grant", &json!({"agent": agent, "person": person}))
        .unwrap();
}

/// sam's switch is on for `house`.
pub(super) fn on() -> Rig {
    let mut rig = switched(&world());
    switch(&mut rig, "house", "sam", true).unwrap();
    rig
}

// --- the number ------------------------------------------------------------------------------------------------------

#[test]
fn every_persons_own_row_has_a_number_of_its_own_and_the_everyone_row_none() {
    let mut rig = switched(&world());
    let all = numbers(&mut rig);
    assert_eq!(all.len(), 5);
    assert!(distinct(all));
    give(&mut rig, "garden", "amy");
    give(&mut rig, "garden", "*");
    let all = numbers(&mut rig);
    assert_eq!(all.len(), 6);
    assert!(distinct(all));
}

#[test]
fn sharing_again_gives_a_new_number_and_a_number_is_never_used_again() {
    let mut rig = on();
    let last = *numbers(&mut rig).last().unwrap();
    give(&mut rig, "garden", "amy");
    let first = share(&mut rig, "garden", "amy");
    assert!(first > last);
    unshare(&mut rig, "garden", "amy");
    give(&mut rig, "garden", "amy");
    let again = share(&mut rig, "garden", "amy");
    assert!(again > first, "{first} then {again}");

    let before = share(&mut rig, "house", "sam");
    unshare(&mut rig, "house", "sam");
    give(&mut rig, "house", "sam");
    assert_ne!(share(&mut rig, "house", "sam"), before);
    assert!(
        raw(&mut rig)["members"]["house"]["sam"]
            .get("routines")
            .is_none(),
        "a new share starts off"
    );
}

#[test]
fn settings_a_suspension_and_a_rename_keep_the_number_and_the_switch() {
    let mut rig = on();
    let n = share(&mut rig, "house", "sam");
    rig.call(
        "people.grant",
        &json!({"agent": "house", "person": "sam", "model": "haiku", "budget": "3"}),
    )
    .unwrap();
    assert_eq!(share(&mut rig, "house", "sam"), n);
    rig.call("people.suspend", &json!({"id": "sam"})).unwrap();
    assert!(!ok(&mut rig, "house", "sam", n));
    rig.call("people.undo", &json!({"id": "sam"})).unwrap();
    assert!(ok(&mut rig, "house", "sam", n));
    rig.call("people.renamePerson", &json!({"id": "sam", "to": "sammy"}))
        .unwrap();
    assert_eq!(share(&mut rig, "house", "sammy"), n);
    assert!(ok(&mut rig, "house", "sammy", n));
}

#[test]
fn an_agent_rename_that_merges_two_rows_keeps_the_kept_rows_number_and_switch() {
    let mut rig = rig_of(&rename_world());
    switch(&mut rig, OLD, "veralyn", true).unwrap();
    switch(&mut rig, NEW, "veralyn", true).unwrap();
    let (old, kept) = (
        share(&mut rig, OLD, "veralyn"),
        share(&mut rig, NEW, "veralyn"),
    );
    // moved by hand: the new folder is there, the old one gone, so the new name's rows win
    folder(&rig, NEW);
    unfolder(&rig, OLD);
    conversation(&rig, "o", OLD);
    conversation(&rig, "n", NEW);
    let lost = turn(&rig, "o", "veralyn", "schedule", "queued");
    let stays = turn(&rig, "n", "veralyn", "schedule", "queued");
    rename(&mut rig, OLD, NEW).unwrap();
    assert_eq!(share(&mut rig, NEW, "veralyn"), kept);
    assert!(ok(&mut rig, NEW, "veralyn", kept));
    assert!(!ok(&mut rig, NEW, "veralyn", old));
    assert_eq!(turn_state(&rig, lost), "cancelled");
    assert_eq!(turn_state(&rig, stays), "queued");
}

#[test]
fn an_agent_rename_is_no_loss() {
    let mut rig = rig_of(&rename_world());
    switch(&mut rig, OLD, "tommy", true).unwrap();
    let n = share(&mut rig, OLD, "tommy");
    conversation(&rig, "o", OLD);
    let t = turn(&rig, "o", "tommy", "schedule", "queued");
    rename(&mut rig, OLD, NEW).unwrap();
    assert!(ok(&mut rig, NEW, "tommy", n));
    assert_eq!(turn_state(&rig, t), "queued");
}

// --- the rule and the switch -----------------------------------------------------------------------------------------

#[test]
fn routines_are_ok_only_for_an_own_row_that_is_on_live_and_the_same_share() {
    let mut rig = switched(&world());
    let n = share(&mut rig, "house", "sam");
    assert!(!ok(&mut rig, "house", "sam", n), "off by default");
    switch(&mut rig, "house", "sam", true).unwrap();
    assert!(ok(&mut rig, "house", "sam", n));
    assert!(ok(&mut rig, "house", "samuel", n), "an older id");
    assert!(!ok(&mut rig, "house", "sam", n + 1));
    assert!(!ok(&mut rig, "garden", "sam", n));
    assert!(!ok(&mut rig, "house", "amy", n));
    assert!(!ok(&mut rig, "house", "*", n));
    assert!(!ok(&mut rig, "house", "nobody", n));

    // never the owner or a bot, also with a row that says so
    let mut t = raw(&mut rig);
    for who in ["kai", "bot-a", "*"] {
        t["members"]["house"][who] = json!({"routines": true, "share": 99});
        assert!(!routines_ok(&t, "house", who, 99), "{who}");
    }
    // the `*` row never makes a person without their own row ok
    t["members"]["house"].as_object_mut().unwrap().remove("amy");
    assert!(!routines_ok(&t, "house", "amy", 99));

    rig.call("people.suspend", &json!({"id": "sam"})).unwrap();
    assert!(!ok(&mut rig, "house", "sam", n));
}

#[test]
fn the_switch_is_refused_for_the_owner_a_bot_everyone_and_who_has_no_row() {
    let mut rig = switched(&world());
    for who in ["kai", "bot-a", "*", "nobody"] {
        for on in [true, false] {
            assert!(switch(&mut rig, "house", who, on).is_err(), "{who} {on}");
        }
    }
    assert_eq!(
        switch(&mut rig, "garden", "amy", true).unwrap_err(),
        "garden is not shared with amy"
    );
    assert!(raw(&mut rig)["members"]["garden"].get("amy").is_none());
}

/// Through the daemon's own entry, where who asks is read from the params `kith-auth` sends (`env.KITH_PERSON`). A
/// helper started by a guest's run carries the guest's `KITH_PERSON`, so it is the guest's own case here.
#[test]
fn only_the_owner_turns_the_switch() {
    let mut rig = switched(&world());
    let home = tempfile::tempdir().unwrap();
    let kernel = rig.c.kernel.clone();
    let params = |who: Option<&str>, person: &str, on: bool| {
        let env = who.map_or_else(|| json!({}), |w| json!({ "KITH_PERSON": w }));
        json!({"agent": "house", "person": person, "off": !on, "dies": true, "viaSwitch": true,
               "kernel": kernel, "home": home.path(), "env": env})
    };
    let machine = call::life_of(&rig.core, &params(None, "sam", true))
        .unwrap()
        .machine;
    record_switched(&machine);
    let ask = |rig: &mut Rig, p: &Value| call::call(&mut rig.core, "people.routines", p).unwrap();
    for on in [true, false] {
        // the owner's own call goes through the same way, and leaves the switches opposite to what is asked next
        for person in ["sam", "amy"] {
            assert_eq!(ask(&mut rig, &params(None, person, !on))["ok"], true);
        }
        let before = raw(&mut rig);
        // a guest for their own share, a guest for another's, and a guest's bot
        for (who, person) in [
            ("sam", "sam"),
            ("sam", "amy"),
            ("bot-a", "sam"),
            ("bot-a", "amy"),
        ] {
            let said = ask(&mut rig, &params(Some(who), person, on));
            assert_eq!(
                (said["why"].as_str(), said["died"].as_i64()),
                (Some("refused: not available to this run"), Some(2)),
                "{who} for {person}, on {on}: {said}"
            );
            assert_eq!(raw(&mut rig), before, "{who} for {person}, on {on}");
        }
    }
}

#[test]
fn the_switch_shows_where_own_accounts_shows_and_only_when_on() {
    let mut rig = switched(&world());
    let row = |rig: &mut Rig| {
        let rows = rig
            .call("people.list", &json!({"agent": "house", "person": "sam"}))
            .unwrap();
        rows["rows"][0].clone()
    };
    assert!(row(&mut rig).get("routines").is_none());
    switch(&mut rig, "house", "sam", true).unwrap();
    assert_eq!(row(&mut rig)["routines"], true);
    switch(&mut rig, "house", "sam", false).unwrap();
    switch(&mut rig, "house", "sam", false).unwrap();
    assert!(row(&mut rig).get("routines").is_none());
}

// --- the stop --------------------------------------------------------------------------------------------------------

fn exec(rig: &Rig, sql: &str) {
    rig.core.conn().execute_batch(sql).unwrap();
}

pub(super) fn conversation(rig: &Rig, id: &str, agent: &str) {
    exec(
        rig,
        &format!(
            "INSERT INTO conversations (id, agent, engine, created_at, updated_at) VALUES ('{id}', '{agent}', 'claude', 1, 1)"
        ),
    );
}

pub(super) fn turn(rig: &Rig, conversation: &str, person: &str, source: &str, state: &str) -> i64 {
    let parked = if state == "parked" {
        "'lock_busy'"
    } else {
        "NULL"
    };
    exec(
        rig,
        &format!(
            "INSERT INTO turns (conversation, person, source, state, parked_reason, queued_at)
             VALUES ('{conversation}', '{person}', '{source}', '{state}', {parked}, 1)"
        ),
    );
    rig.core.conn().last_insert_rowid()
}

/// A claim of `turn`, with a process when `pid` is set.
pub(super) fn claim(
    rig: &Rig,
    turn: i64,
    state: &str,
    pid: Option<u32>,
    reason: Option<&str>,
) -> i64 {
    let pid_sql = pid.map_or("NULL, NULL".to_owned(), |p| format!("{p}, 'x'"));
    let reason = reason.map_or("NULL".to_owned(), |r| format!("'{r}'"));
    let kind = if pid.is_some() { "external" } else { "turn" };
    exec(
        rig,
        &format!(
            "INSERT INTO claims (conversation, generation, kind, state, person, turn, pid, pid_started, end_reason, created_at)
             SELECT conversation, 1, '{kind}', '{state}', person, id, {pid_sql}, {reason}, 1 FROM turns WHERE id = {turn}"
        ),
    );
    let id = rig.core.conn().last_insert_rowid();
    exec(
        rig,
        &format!("UPDATE turns SET claim_id = {id} WHERE id = {turn}"),
    );
    id
}

pub(super) fn turn_state(rig: &Rig, id: i64) -> String {
    rig.core
        .conn()
        .query_row("SELECT state FROM turns WHERE id = ?1", [id], |r| r.get(0))
        .unwrap()
}

pub(super) fn claim_state(rig: &Rig, id: i64) -> (String, Option<String>) {
    rig.core
        .conn()
        .query_row(
            "SELECT state, end_reason FROM claims WHERE claim_id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
}

/// One conversation with one turn of a schedule in `state`, by the id `person`.
pub(super) fn job(rig: &Rig, name: &str, agent: &str, person: &str, state: &str) -> i64 {
    conversation(rig, name, agent);
    turn(rig, name, person, "schedule", state)
}

/// A turn in every state a scheduled run can be in, and what each becomes.
struct Work {
    turns: Vec<(i64, &'static str)>,
    claims: Vec<(i64, &'static str, &'static str)>,
}

fn every_state(rig: &Rig, person: &str) -> Work {
    let queued = job(rig, "queued", "house", person, "queued");
    let parked = job(rig, "parked", "house", person, "parked");
    let done = job(rig, "done", "house", person, "done");
    let failed = job(rig, "failed", "house", person, "failed");

    let unspawned = job(rig, "unspawned", "house", person, "claimed");
    let c_unspawned = claim(rig, unspawned, "claimed", None, None);
    let spawned = job(rig, "spawned", "house", person, "claimed");
    let c_spawned = claim(rig, spawned, "claimed", Some(11), None);
    let running = job(rig, "running", "house", person, "running");
    let c_running = claim(rig, running, "running", Some(12), None);
    // `ending` from a report: the turn stays running until the group is gone
    let said_done = job(rig, "said-done", "house", person, "running");
    let c_said_done = claim(rig, said_done, "ending", Some(13), Some("done"));
    let said_exit = job(rig, "said-exit", "house", person, "running");
    let c_said_exit = claim(rig, said_exit, "ending", Some(14), Some("exit"));
    let ran_out = job(rig, "ran-out", "house", person, "cancelled");
    let c_ran_out = claim(rig, ran_out, "ending", Some(15), Some("out_of_usage"));
    let stopped = job(rig, "stopped", "house", person, "cancelled");
    let c_stopped = claim(rig, stopped, "ending", Some(16), Some("stopped"));
    let ended = job(rig, "ended", "house", person, "done");
    let c_ended = claim(rig, ended, "ended", Some(17), Some("done"));
    let reaped = job(rig, "reaped", "house", person, "running");
    let c_reaped = claim(rig, reaped, "ended", None, Some("gone"));

    Work {
        turns: vec![
            (queued, "cancelled"),
            (parked, "cancelled"),
            (done, "done"),
            (failed, "failed"),
            (unspawned, "cancelled"),
            (spawned, "cancelled"),
            (running, "cancelled"),
            (said_done, "done"),
            (said_exit, "cancelled"),
            (ran_out, "cancelled"),
            (stopped, "cancelled"),
            (ended, "done"),
            (reaped, "cancelled"),
        ],
        claims: vec![
            (c_unspawned, "ended", "share_off"),
            (c_spawned, "ending", "share_off"),
            (c_running, "ending", "share_off"),
            (c_said_done, "ending", "share_off"),
            (c_said_exit, "ending", "share_off"),
            (c_ran_out, "ending", "share_off"),
            (c_stopped, "ending", "stopped"),
            (c_ended, "ended", "done"),
            (c_reaped, "ended", "gone"),
        ],
    }
}

/// `revoked`: a suspension or a removal runs the revoke order after the write, which names every `ending` claim its own
/// kill.
fn check(rig: &Rig, work: &Work, revoked: bool) {
    for (id, want) in &work.turns {
        assert_eq!(turn_state(rig, *id), *want, "turn {id}");
    }
    for (id, state, reason) in &work.claims {
        assert_eq!(
            claim_state(rig, *id),
            (
                (*state).to_owned(),
                Some(if revoked && *state == "ending" {
                    "revoked".to_owned()
                } else {
                    (*reason).to_owned()
                })
            ),
            "claim {id}"
        );
    }
}

/// Each way to lose the right stops every state of the pair's scheduled work.
#[test]
fn every_way_to_lose_the_right_stops_the_pairs_scheduled_work() {
    let ways: [(&str, Value); 4] = [
        (
            "people.routines",
            json!({"agent": "house", "person": "sam", "off": true, "viaSwitch": true}),
        ),
        ("people.revoke", json!({"agent": "house", "person": "sam"})),
        ("people.suspend", json!({"id": "sam"})),
        ("people.removePerson", json!({"id": "sam"})),
    ];
    for (method, params) in ways {
        let mut rig = on();
        let work = every_state(&rig, "sam");
        rig.call(method, &params)
            .unwrap_or_else(|e| panic!("{method}: {e}"));
        let revoked = method == "people.suspend" || method == "people.removePerson";
        check(&rig, &work, revoked);
        // again, and back on, brings nothing back
        let _ = rig.call(method, &params);
        let _ = switch(&mut rig, "house", "sam", true);
        check(&rig, &work, revoked);
    }
}

#[test]
fn a_share_made_again_in_one_write_stops_the_work_of_the_one_before() {
    let mut rig = on();
    let n = share(&mut rig, "house", "sam");
    let work = every_state(&rig, "sam");
    store::run(&mut rig.core, &rig.c, |a| {
        a["members"]["house"]["sam"] = json!({"preset": "guest", "routines": true});
        Ok(())
    })
    .unwrap();
    assert_ne!(share(&mut rig, "house", "sam"), n);
    check(&rig, &work, false);
}

/// A report that comes after the stop, a usage limit among them, neither queues the turn again nor takes the reason.
#[test]
fn a_late_report_leaves_the_stop_and_its_reason() {
    for (kind, out_of_usage) in [("exit", true), ("exit", false), ("done", false)] {
        let mut rig = on();
        // attached (an `external` claim), and spawned but not attached yet (a `turn` claim with a pid)
        let attached = job(&rig, "attached", "house", "sam", "running");
        let c_attached = claim(&rig, attached, "running", Some(31), None);
        let spawned = job(&rig, "spawned", "house", "sam", "claimed");
        let c_spawned = claim(&rig, spawned, "claimed", Some(32), None);
        exec(
            &rig,
            &format!("UPDATE claims SET kind = 'turn' WHERE claim_id = {c_spawned}"),
        );
        switch(&mut rig, "house", "sam", false).unwrap();
        for (c, pid) in [(c_attached, 31), (c_spawned, 32)] {
            let body = json!({"pid": pid, "out_of_usage": out_of_usage}).to_string();
            claims::report(&mut rig.core, c, kind, &body, 9).unwrap();
        }
        let case = format!("{kind} {out_of_usage}");
        let share_off = Some("share_off".to_owned());
        assert_eq!(
            claim_state(&rig, c_attached),
            ("ending".to_owned(), share_off.clone()),
            "{case}"
        );
        // its own report says this process is over, so the claim ends
        assert_eq!(
            claim_state(&rig, c_spawned),
            ("ended".to_owned(), share_off),
            "{case}"
        );
        for t in [attached, spawned] {
            assert_eq!(turn_state(&rig, t), "cancelled", "{case}");
        }
    }
}

#[test]
fn a_renamed_persons_work_is_found_under_every_id() {
    let mut rig = on();
    let oldest = job(&rig, "a", "house", "samuel", "queued");
    let old = job(&rig, "b", "house", "sam", "queued");
    rig.call("people.renamePerson", &json!({"id": "sam", "to": "sammy"}))
        .unwrap();
    let new = job(&rig, "c", "house", "sammy", "queued");
    assert_eq!(turn_state(&rig, old), "queued", "a rename is no loss");
    switch(&mut rig, "house", "sammy", false).unwrap();
    for t in [oldest, old, new] {
        assert_eq!(turn_state(&rig, t), "cancelled");
    }
}

#[test]
fn nothing_else_is_stopped() {
    let mut rig = on();
    switch(&mut rig, "garden", "sam", true).unwrap();
    switch(&mut rig, "house", "amy", true).unwrap();
    let chat = {
        conversation(&rig, "chat", "house");
        turn(&rig, "chat", "sam", "app", "running")
    };
    let c_chat = claim(&rig, chat, "running", Some(21), None);
    let queued_chat = turn(&rig, "chat", "sam", "app", "queued");
    let others = [
        job(&rig, "amys", "house", "amy", "queued"),
        job(&rig, "owners", "house", "kai", "queued"),
        job(&rig, "gardens", "garden", "sam", "queued"),
    ];
    let mine = job(&rig, "mine", "house", "sam", "queued");

    switch(&mut rig, "house", "sam", false).unwrap();
    assert_eq!(turn_state(&rig, mine), "cancelled");
    assert_eq!(turn_state(&rig, chat), "running");
    assert_eq!(turn_state(&rig, queued_chat), "queued");
    assert_eq!(claim_state(&rig, c_chat), ("running".to_owned(), None));
    for t in others {
        assert_eq!(turn_state(&rig, t), "queued");
    }
}

#[test]
fn a_dry_run_and_a_write_that_fails_stop_nothing() {
    let mut rig = on();
    let t = job(&rig, "a", "house", "sam", "queued");
    let drop = |a: &mut Value| {
        a["members"]["house"].as_object_mut().unwrap().remove("sam");
        Ok(())
    };
    store::run_dry(&mut rig.core, &rig.c, drop, |_, ()| Ok(())).unwrap();
    assert_eq!(turn_state(&rig, t), "queued");
    let failed = store::run_with(&mut rig.core, &rig.c, drop, |_, ()| {
        Err(Error::Refused("no".to_owned()))
    });
    assert!(failed.is_err());
    assert_eq!(turn_state(&rig, t), "queued");
    store::run(&mut rig.core, &rig.c, drop).unwrap();
    assert_eq!(turn_state(&rig, t), "cancelled");
}

#[test]
fn the_numbers_are_no_part_of_the_revision() {
    let mut rig = switched(&world());
    let mut t = raw(&mut rig);
    let with = store::tables_digest(&t);
    crate::authority::routines::without_shares(&mut t);
    assert_eq!(with, store::tables_digest(&t));
}
