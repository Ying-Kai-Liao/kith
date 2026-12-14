#![allow(clippy::items_after_statements, clippy::assert_is_empty)]
//! The reaper (I3): a `running` host turn claim whose process and group stayed gone is ended by the daemon's tick, the turn is
//! settled by the host's late report or failed by the backstop, and a room turn's own end is recorded `done`. Processes are made
//! up (`Procs`), the clock is passed in.

use super::claims::{
    GoneSeen, Kind, NewClaim, Outcome, REAP_GRACE_MS, REAPED_TURN_MS, claim, end_gone,
    is_host_instance, reap_gone_turns, redeem, report, revoke_person, stop_with,
};
use super::tests::{Procs, conversation, new_claim, open, state, turn, turn_state};
use crate::db::Core;
use crate::gate::Liveness;

/// What the serve host names its instance on a turn claim (`kith-serve-host/<pid>-<stamp>`).
const HOST: &str = "kith-serve-host/42-1";

/// A turn claim of the host on `conv`, redeemed on stub `pid`. Returns (claim, turn).
fn host_running(c: &mut Core, conv: &str, pid: u32, instance: &str) -> (i64, i64) {
    conversation(c, conv);
    let t = turn(c, conv, "sam");
    let id = claim(c, &new_claim(conv, Some(t)), 10)
        .expect("claim")
        .claim_id;
    redeem(c, id, pid, &format!("e{pid}"), instance, 20).expect("redeem");
    (id, t)
}

fn reap(c: &mut Core, live: &dyn Liveness, seen: &mut GoneSeen, now: i64) -> Vec<i64> {
    reap_gone_turns(c, live, now, seen)
        .expect("reap")
        .ended
        .iter()
        .map(|r| r.claim)
        .collect()
}

fn end_reason(c: &Core, id: i64) -> Option<String> {
    c.conn()
        .query_row(
            "SELECT end_reason FROM claims WHERE claim_id = ?1",
            [id],
            |r| r.get(0),
        )
        .expect("end_reason")
}

#[test]
fn the_grace_is_longer_than_the_hosts_resend() {
    // The host resends a lost end every 2 s and waits up to 3 s for the group (`SLOW`, `settle_gone`).
    const { assert!(REAP_GRACE_MS >= 5 * (2_000 + 3_000)) };
    const { assert!(REAPED_TURN_MS > REAP_GRACE_MS) };
}

#[test]
fn a_gone_stub_and_group_ends_a_running_host_turn_claim_once_the_grace_has_passed() {
    let (_t, mut c) = open();
    let procs = Procs::default();
    procs.spawn(100, "e100");
    let (id, t) = host_running(&mut c, "c1", 100, HOST);
    let mut seen = GoneSeen::new();
    assert!(reap(&mut c, &procs, &mut seen, 100).is_empty(), "alive");
    procs.kill(100);
    assert!(
        reap(&mut c, &procs, &mut seen, 1_000).is_empty(),
        "first seen gone: the grace starts"
    );
    assert!(
        reap(&mut c, &procs, &mut seen, 1_000 + REAP_GRACE_MS - 1).is_empty(),
        "inside the grace"
    );
    assert_eq!(state(&c, id), "running");
    assert_eq!(
        reap(&mut c, &procs, &mut seen, 1_000 + REAP_GRACE_MS),
        vec![id]
    );
    assert_eq!(state(&c, id), "ended");
    assert_eq!(end_reason(&c, id).as_deref(), Some("gone"));
    assert_eq!(
        turn_state(&c, t),
        "running",
        "the reaper only ends the claim: the turn is the host's late report's, or the backstop's"
    );
    claim(&mut c, &new_claim("c1", None), 1_000 + REAP_GRACE_MS + 1)
        .expect("the conversation is free");
}

#[test]
fn a_process_that_comes_back_into_view_restarts_the_grace() {
    let (_t, mut c) = open();
    let procs = Procs::default();
    let (id, _) = host_running(&mut c, "c1", 100, HOST);
    let mut seen = GoneSeen::new();
    assert!(reap(&mut c, &procs, &mut seen, 1_000).is_empty());
    procs.spawn(100, "e100");
    assert!(
        reap(&mut c, &procs, &mut seen, 2_000).is_empty(),
        "alive again"
    );
    procs.kill(100);
    assert!(
        reap(&mut c, &procs, &mut seen, 2_000 + REAP_GRACE_MS).is_empty(),
        "gone only since now"
    );
    assert_eq!(
        reap(&mut c, &procs, &mut seen, 2_000 + 2 * REAP_GRACE_MS),
        vec![id]
    );
}

/// The stub is the recorded process and the engine runs in its group; on macOS the engine can outlive the stub.
#[test]
fn a_gone_stub_with_its_group_still_alive_is_not_ended() {
    struct Group(std::cell::Cell<bool>);
    impl Liveness for Group {
        fn start(&self, _: u32) -> Option<String> {
            None
        }
        fn gone(&self, _: u32) -> bool {
            true
        }
        fn orphan_group(&self, _: u32, _: &str) -> bool {
            self.0.get()
        }
    }
    let (_t, mut c) = open();
    let live = Group(std::cell::Cell::new(true));
    let (id, _) = host_running(&mut c, "c1", 100, HOST);
    let mut seen = GoneSeen::new();
    assert!(reap(&mut c, &live, &mut seen, 1_000).is_empty());
    assert!(
        reap(&mut c, &live, &mut seen, 1_000 + 10 * REAP_GRACE_MS).is_empty(),
        "the engine still writes"
    );
    assert_eq!(state(&c, id), "running");
    live.0.set(false);
    assert!(
        reap(&mut c, &live, &mut seen, 2_000 + 10 * REAP_GRACE_MS).is_empty(),
        "gone now: the grace starts now"
    );
    assert_eq!(
        reap(&mut c, &live, &mut seen, 2_000 + 11 * REAP_GRACE_MS),
        vec![id]
    );
}

#[test]
fn a_holders_claim_and_a_terminals_are_not_the_reapers() {
    let (_t, mut c) = open();
    let procs = Procs::default();
    // A holder's turn claim (its instance is not the host's), and a terminal claim.
    let (holder, _) = host_running(&mut c, "c1", 100, "holder-1");
    conversation(&c, "c2");
    let term = claim(
        &mut c,
        &NewClaim {
            kind: Kind::Terminal,
            holder_instance: Some(HOST),
            ..new_claim("c2", None)
        },
        10,
    )
    .expect("terminal")
    .claim_id;
    redeem(&mut c, term, 200, "e200", HOST, 20).ok();
    assert!(!is_host_instance("holder-1"));
    let mut seen = GoneSeen::new();
    reap(&mut c, &procs, &mut seen, 1_000);
    assert!(reap(&mut c, &procs, &mut seen, 1_000 + 10 * REAP_GRACE_MS).is_empty());
    assert_eq!(state(&c, holder), "running");
    assert_ne!(state(&c, term), "ended");
}

#[test]
fn a_reused_pid_is_gone_and_a_probe_that_cannot_tell_is_not() {
    let (_t, mut c) = open();
    let procs = Procs::default();
    procs.spawn(100, "e100");
    let (id, _) = host_running(&mut c, "c1", 100, HOST);
    // The pid now belongs to a stranger.
    procs.kill(100);
    procs.spawn(100, "e999");
    let mut seen = GoneSeen::new();
    reap(&mut c, &procs, &mut seen, 1_000);
    assert_eq!(
        reap(&mut c, &procs, &mut seen, 1_000 + REAP_GRACE_MS),
        vec![id]
    );

    struct Unsure;
    impl Liveness for Unsure {
        fn start(&self, _: u32) -> Option<String> {
            None
        }
        fn gone(&self, _: u32) -> bool {
            false
        }
    }
    let (id2, _) = host_running(&mut c, "c2", 200, HOST);
    reap(&mut c, &Unsure, &mut seen, 5_000);
    assert!(reap(&mut c, &Unsure, &mut seen, 5_000 + 10 * REAP_GRACE_MS).is_empty());
    assert_eq!(state(&c, id2), "running");
}

/// The CAS names the pid and start the probe read: a claim made on the conversation after it is never the one ended.
#[test]
fn a_claim_made_after_the_probe_is_not_ended() {
    let (_t, mut c) = open();
    let procs = Procs::default();
    let (old, _) = host_running(&mut c, "c1", 100, HOST);
    let mut seen = GoneSeen::new();
    reap(&mut c, &procs, &mut seen, 1_000);
    // The old claim ended some other way and a new turn took the conversation on another stub before the grace was up.
    report(&mut c, old, "done", r#"{"pid":100}"#, 2_000).expect("done");
    let (new, _) = host_running(&mut c, "c1", 300, HOST);
    procs.spawn(300, "e300");
    assert!(reap(&mut c, &procs, &mut seen, 1_000 + REAP_GRACE_MS).is_empty());
    assert_eq!(state(&c, new), "running");
}

#[test]
fn a_late_done_on_a_reaped_claim_settles_its_turn_even_after_a_newer_claim() {
    let (_t, mut c) = open();
    let procs = Procs::default();
    let (id, t) = host_running(&mut c, "c1", 100, HOST);
    let mut seen = GoneSeen::new();
    reap(&mut c, &procs, &mut seen, 1_000);
    assert_eq!(
        reap(&mut c, &procs, &mut seen, 1_000 + REAP_GRACE_MS),
        vec![id]
    );
    // The conversation is claimed again before the host's report comes.
    let (newer, _) = host_running(&mut c, "c1", 300, HOST);
    report(&mut c, id, "done", r#"{"pid":100}"#, 2_000_000).expect("late done");
    assert_eq!(turn_state(&c, t), "done");
    assert_eq!(state(&c, id), "ended");
    assert_eq!(
        state(&c, newer),
        "running",
        "the late report is about the old claim only"
    );
}

#[test]
fn a_late_exit_on_a_reaped_claim_still_puts_the_turn_back() {
    let (_t, mut c) = open();
    let procs = Procs::default();
    let (id, t) = host_running(&mut c, "c1", 100, HOST);
    let mut seen = GoneSeen::new();
    reap(&mut c, &procs, &mut seen, 1_000);
    reap(&mut c, &procs, &mut seen, 1_000 + REAP_GRACE_MS);
    report(&mut c, id, "exit", r#"{"pid":100}"#, 2_000_000).expect("late exit");
    assert_eq!(
        turn_state(&c, t),
        "queued",
        "an exit puts the turn back, as it does on a live claim"
    );
}

#[test]
fn a_late_report_naming_another_process_settles_nothing() {
    let (_t, mut c) = open();
    let procs = Procs::default();
    let (id, t) = host_running(&mut c, "c1", 100, HOST);
    let mut seen = GoneSeen::new();
    reap(&mut c, &procs, &mut seen, 1_000);
    reap(&mut c, &procs, &mut seen, 1_000 + REAP_GRACE_MS);
    report(&mut c, id, "done", r#"{"pid":555}"#, 2_000_000).expect("other");
    assert_eq!(turn_state(&c, t), "running");
}

#[test]
fn a_turn_nobody_settles_is_failed_after_the_timeout_and_never_put_back() {
    let (_t, mut c) = open();
    let procs = Procs::default();
    let (id, t) = host_running(&mut c, "c1", 100, HOST);
    let mut seen = GoneSeen::new();
    reap(&mut c, &procs, &mut seen, 1_000);
    let ended_at = 1_000 + REAP_GRACE_MS;
    assert_eq!(reap(&mut c, &procs, &mut seen, ended_at), vec![id]);
    reap(&mut c, &procs, &mut seen, ended_at + REAPED_TURN_MS - 1);
    assert_eq!(turn_state(&c, t), "running", "inside the timeout");
    reap(&mut c, &procs, &mut seen, ended_at + REAPED_TURN_MS);
    assert_eq!(turn_state(&c, t), "failed");
    // A report that comes after changes nothing: the turn is over.
    report(
        &mut c,
        id,
        "exit",
        r#"{"pid":100}"#,
        ended_at + REAPED_TURN_MS + 1,
    )
    .expect("exit");
    assert_eq!(turn_state(&c, t), "failed");
}

#[test]
fn the_backstop_leaves_a_turn_under_another_ended_claim_alone() {
    let (_t, mut c) = open();
    let procs = Procs::default();
    let (id, t) = host_running(&mut c, "c1", 100, HOST);
    c.conn().execute("UPDATE claims SET state = 'ended', ended_at = 1, end_reason = 'revoked' WHERE claim_id = ?1", [id]).expect("end it");
    let mut seen = GoneSeen::new();
    reap(&mut c, &procs, &mut seen, 10 * REAPED_TURN_MS);
    assert_eq!(turn_state(&c, t), "running");
}

#[test]
fn a_revoke_cancels_the_turn_the_reaper_left_running_so_a_late_exit_cannot_put_it_back() {
    let (_t, mut c) = open();
    let procs = Procs::default();
    let (id, t) = host_running(&mut c, "c1", 100, HOST);
    let mut seen = GoneSeen::new();
    reap(&mut c, &procs, &mut seen, 1_000);
    reap(&mut c, &procs, &mut seen, 1_000 + REAP_GRACE_MS);
    revoke_person(&mut c, "sam", 2_000_000).expect("revoke");
    assert_eq!(turn_state(&c, t), "cancelled");
    report(&mut c, id, "exit", r#"{"pid":100}"#, 2_000_001).expect("late exit");
    assert_eq!(turn_state(&c, t), "cancelled", "revokes win");
}

#[test]
fn a_room_turns_own_end_records_the_turn_done_and_a_plain_stop_still_cancels_it() {
    let (_t, mut c) = open();
    let (id, t) = host_running(&mut c, "c1", 100, HOST);
    stop_with(&mut c, id, "room-turn-end", Outcome::Done, 30).expect("stop");
    assert_eq!(state(&c, id), "ending");
    assert_eq!(turn_state(&c, t), "done");
    let (id2, t2) = host_running(&mut c, "c2", 200, HOST);
    stop_with(&mut c, id2, "revoked", Outcome::Cancel, 30).expect("stop");
    assert_eq!(turn_state(&c, t2), "cancelled");
}

#[test]
fn a_room_end_sent_again_after_the_reaper_still_records_the_turn_done() {
    let (_t, mut c) = open();
    let procs = Procs::default();
    let (id, t) = host_running(&mut c, "c1", 100, HOST);
    let mut seen = GoneSeen::new();
    reap(&mut c, &procs, &mut seen, 1_000);
    reap(&mut c, &procs, &mut seen, 1_000 + REAP_GRACE_MS);
    stop_with(&mut c, id, "room-turn-end", Outcome::Done, 2_000_000).expect("stop again");
    assert_eq!(turn_state(&c, t), "done");
    assert_eq!(state(&c, id), "ended");
}

#[test]
fn a_stop_that_never_ran_is_never_called_done() {
    let (_t, mut c) = open();
    conversation(&c, "c1");
    let t = turn(&c, "c1", "sam");
    let id = claim(&mut c, &new_claim("c1", Some(t)), 10)
        .expect("claim")
        .claim_id;
    stop_with(&mut c, id, "room-turn-end", Outcome::Done, 30).expect("stop");
    assert_eq!(turn_state(&c, t), "cancelled", "its prompt never went out");
}

#[test]
fn end_gone_does_not_reap() {
    let (_t, mut c) = open();
    let procs = Procs::default();
    let (id, _) = host_running(&mut c, "c1", 100, HOST);
    assert!(
        end_gone(&mut c, &procs, 10 * REAP_GRACE_MS)
            .expect("probe")
            .is_empty()
    );
    assert_eq!(state(&c, id), "running");
}

/// The daemon logs these as they are: ids, agent, room and times only, one line each.
#[test]
fn a_reaped_claim_and_a_backstopped_turn_come_back_with_what_the_log_names() {
    let (_t, mut c) = open();
    let procs = Procs::default();
    conversation(&c, "c1");
    let t = turn(&c, "c1", "room-g-1");
    c.conn()
        .execute(
            "UPDATE turns SET prompt = 'SECRET WORDS' WHERE id = ?1",
            [t],
        )
        .expect("prompt");
    let room_claim = NewClaim {
        person: "room-g-1",
        ..new_claim("c1", Some(t))
    };
    let id = claim(&mut c, &room_claim, 10).expect("claim").claim_id;
    redeem(&mut c, id, 100, "e100", HOST, 20).expect("redeem");
    let mut seen = GoneSeen::new();
    reap_gone_turns(&mut c, &procs, 1_000, &mut seen).expect("first sight");
    let ended_at = 1_000 + REAP_GRACE_MS + 2_000;
    let r = reap_gone_turns(&mut c, &procs, ended_at, &mut seen).expect("reap");
    assert!(r.failed.is_empty());
    let [one] = r.ended.as_slice() else {
        panic!("{r:?}")
    };
    assert_eq!(
        one.line(),
        format!(
            "daemon: info: reaped claim {id} (turn {t}, agent a, room g-1): process and group gone 32 s, the host did not end it"
        )
    );
    let r = reap_gone_turns(&mut c, &procs, ended_at + REAPED_TURN_MS + 5_000, &mut seen)
        .expect("backstop");
    assert!(r.ended.is_empty());
    let [one] = r.failed.as_slice() else {
        panic!("{r:?}")
    };
    let line = one.line();
    assert_eq!(
        line,
        format!(
            "daemon: warn: turn {t} failed under reaped claim {id} (agent a, room g-1): no end was reported in 605 s"
        )
    );
    assert!(!line.contains("SECRET"));
    assert_eq!(turn_state(&c, t), "failed");
    // Once failed it is not reported again.
    let r =
        reap_gone_turns(&mut c, &procs, ended_at + 2 * REAPED_TURN_MS, &mut seen).expect("again");
    assert!(r.ended.is_empty() && r.failed.is_empty());
}

#[test]
fn a_turn_that_is_not_a_room_turn_logs_no_room() {
    let (_t, mut c) = open();
    let procs = Procs::default();
    let (id, t) = host_running(&mut c, "c1", 100, HOST);
    let mut seen = GoneSeen::new();
    reap(&mut c, &procs, &mut seen, 1_000);
    let r = reap_gone_turns(&mut c, &procs, 1_000 + REAP_GRACE_MS, &mut seen).expect("reap");
    assert_eq!(
        r.ended[0].line(),
        format!(
            "daemon: info: reaped claim {id} (turn {t}, agent a): process and group gone 30 s, the host did not end it"
        )
    );
}
