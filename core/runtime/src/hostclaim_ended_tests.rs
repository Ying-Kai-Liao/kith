//! `hostclaim.scheduleEnded`: which of a person's scheduled turns the host tells them did not work, from the turn's own
//! final state.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith_api::Principal;
use serde_json::{Value, json};

use super::call_at;
use crate::conversations::claims::{self, reconcile};
use crate::db::{Core, MIGRATIONS};
use crate::layout::Layout;
use crate::start_with;
use crate::tests::machine;

const MS: i64 = 1_900_000_000_000;

fn world() -> (tempfile::TempDir, Core) {
    let (t, m) = machine();
    let mut core = start_with(&Layout::new(&m), MIGRATIONS).expect("start");
    reconcile(&mut core, &[], &[], i64::MAX, 1).expect("reconcile");
    core.conn()
        .execute("INSERT INTO people (id, owner) VALUES ('kai', 1)", [])
        .unwrap();
    (t, core)
}

fn row(core: &mut Core, method: &str, p: &Value) -> Value {
    call_at(core, method, p, MS).unwrap_or_else(|e| panic!("{method}: {e}"))
}

/// A turn of `job` for `person`, fired and waiting.
fn turn(core: &mut Core, job: &str, person: &str, source: &str) -> i64 {
    let id = row(
        core,
        "hostclaim.enqueue",
        &json!({"conversation": format!("schedule:echo:{job}:claude"), "agent": "echo", "engine": "claude",
                "source": source, "person": person, "prompt": "do it", "revokeSeen": 0, "deadline": MS + 60_000}),
    )["turn"]
        .as_i64()
        .unwrap();
    core.conn()
        .execute(
            "INSERT INTO sched_fires (agent, job, slot, outcome, turn_id, at) VALUES ('echo', ?1, ?2, 'fired', ?3, 1)",
            rusqlite::params![job, format!("s{id}"), id.to_string()],
        )
        .unwrap();
    id
}

fn end(core: &Core, turn: i64, state: &str, at: i64) {
    core.conn()
        .execute(
            "UPDATE turns SET state = ?2, finished_at = ?3 WHERE id = ?1",
            rusqlite::params![turn, state, at],
        )
        .unwrap();
}

fn cancel(core: &mut Core, turn: i64, why: &str) {
    let out = row(
        core,
        "hostclaim.cancel",
        &json!({"turn": turn, "reason": why}),
    );
    assert_eq!(out["cancelled"], true, "{out}");
}

fn ended(core: &mut Core, since: i64) -> Vec<(i64, String, bool)> {
    row(core, "hostclaim.scheduleEnded", &json!({"since": since}))["turns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            (
                t["turn"].as_i64().unwrap(),
                t["state"].as_str().unwrap().to_owned(),
                t["interrupted"].as_bool().unwrap(),
            )
        })
        .collect()
}

#[test]
fn the_row_is_the_hosts_alone() {
    let m = kith_api::method("hostclaim.scheduleEnded").expect("in the table");
    assert_eq!(m.principals, &[Principal::Host]);
    assert!(m.cli.hidden);
}

#[test]
fn it_lists_a_persons_failed_expired_and_host_given_up_turns_with_their_job() {
    let (_t, mut core) = world();
    let failed = turn(&mut core, "a", "sam", "schedule");
    end(&core, failed, "failed", MS);
    let expired = turn(&mut core, "b", "sam", "schedule");
    end(&core, expired, "expired", MS);
    let cut = turn(&mut core, "c", "sam", "schedule");
    cancel(&mut core, cut, "interrupted: a restart cut this run off");
    let stuck = turn(&mut core, "d", "sam", "schedule");
    cancel(&mut core, stuck, "couldn't start /some/path");

    assert_eq!(
        ended(&mut core, MS),
        vec![
            (failed, "failed".to_owned(), false),
            (expired, "expired".to_owned(), false),
            (cut, "cancelled".to_owned(), true),
            (stuck, "cancelled".to_owned(), false),
        ]
    );
    let listed = row(&mut core, "hostclaim.scheduleEnded", &json!({"since": MS}));
    let one = &listed["turns"][0];
    assert_eq!(
        (&one["agent"], &one["person"], &one["job"]),
        (&json!("echo"), &json!("sam"), &json!("a"))
    );
    assert!(
        !listed.to_string().contains("/some/path"),
        "no reason text: {listed}"
    );
}

#[test]
fn it_leaves_out_what_worked_what_the_owner_ended_the_owners_own_and_what_is_old() {
    let (_t, mut core) = world();
    let done = turn(&mut core, "a", "sam", "schedule");
    end(&core, done, "done", MS);
    // A paused or removed job, a revoke and a share switched off cancel in the core, not through the host's row.
    let paused = turn(&mut core, "b", "sam", "schedule");
    let tx = core.claim_tx().unwrap();
    claims::cancel_waiting_in(&tx, &[paused], "paused", MS).unwrap();
    tx.commit().unwrap();
    let gone = turn(&mut core, "c", "ann", "schedule");
    claims::revoke_person(&mut core, "ann", MS).unwrap();
    // The host asking to cancel what the core already ended changes nothing.
    let out = row(
        &mut core,
        "hostclaim.cancel",
        &json!({"turn": gone, "reason": "late"}),
    );
    assert_eq!(out["cancelled"], false);
    let owners = turn(&mut core, "d", "kai", "schedule");
    end(&core, owners, "failed", MS);
    let chat = turn(&mut core, "e", "sam", "app");
    end(&core, chat, "failed", MS);
    let old = turn(&mut core, "f", "sam", "schedule");
    end(&core, old, "failed", MS - 1);
    for (job, reason) in [("g", "share_off"), ("h", "revoked")] {
        let t = turn(&mut core, job, "sam", "schedule");
        let epoch = row(&mut core, "hostclaim.epoch", &json!({"person": "sam"}))["epoch"].clone();
        let claim = row(
            &mut core,
            "hostclaim.claim",
            &json!({"conversation": format!("schedule:echo:{job}:claude"), "kind": "scheduleRun", "person": "sam",
                    "turn": t, "revokeSeen": epoch, "holderInstance": "kith-serve-host/1-a"}),
        )["claimId"]
            .as_i64()
            .unwrap();
        core.conn()
            .execute(
                "UPDATE claims SET state = 'ended', end_reason = ?2 WHERE claim_id = ?1",
                rusqlite::params![claim, reason],
            )
            .unwrap();
        end(&core, t, "failed", MS);
    }
    assert_eq!(ended(&mut core, MS), vec![]);
}

#[test]
fn with_no_owner_to_tell_apart_it_lists_nothing() {
    let (_t, mut core) = world();
    let failed = turn(&mut core, "a", "sam", "schedule");
    end(&core, failed, "failed", MS);
    core.conn().execute("DELETE FROM people", []).unwrap();
    assert_eq!(ended(&mut core, MS), vec![]);
}

/// What `scheduleEnded` says of the share of each turn: `"-"` when it says nothing.
fn shares(core: &mut Core) -> Vec<(Value, Value)> {
    row(core, "hostclaim.scheduleEnded", &json!({"since": MS}))["turns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            (
                t["job"].clone(),
                t.get("share").cloned().unwrap_or_else(|| json!("-")),
            )
        })
        .collect()
}

#[test]
fn each_turn_says_the_share_its_job_was_asked_under() {
    let (_t, mut core) = world();
    for (job, def) in [
        ("p7.news", Some(r#"{"id": "p7.news", "share": 7}"#)),
        ("p8.gone", None),
        ("owners", Some(r#"{"id": "owners", "person": "sam"}"#)),
        ("removed-owners", None),
        ("p9.broken", Some(r#"{"id": "p9.broken", "share": "9"}"#)),
        ("p3.unreadable", Some("not json")),
    ] {
        let id = turn(&mut core, job, "sam", "schedule");
        end(&core, id, "failed", MS);
        if let Some(def) = def {
            core.conn()
                .execute(
                    "INSERT INTO sched_jobs (agent, job, def, first_seen) VALUES ('echo', ?1, ?2, 1)",
                    rusqlite::params![job, def],
                )
                .unwrap();
        }
    }
    assert_eq!(
        shares(&mut core),
        vec![
            (json!("p7.news"), json!(7)),
            (json!("p8.gone"), json!(8)),
            (json!("owners"), Value::Null),
            (json!("removed-owners"), Value::Null),
            (json!("p9.broken"), json!("-")),
            (json!("p3.unreadable"), json!("-")),
        ]
    );
    // The fire's row pruned: the conversation still names the job, so the share is not taken for none.
    core.conn().execute("DELETE FROM sched_fires", []).unwrap();
    assert_eq!(shares(&mut core)[1], (json!("p8.gone"), json!(8)));
}
