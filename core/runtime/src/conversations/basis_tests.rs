#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::many_single_char_names,
    clippy::assert_is_empty
)]
//! The room basis, the turn budget, the conversation key and the warm processes (migration 82) on a real core.db: the
//! rules of `conversations::basis` and `conversations::warm`, and what `claims` does with them.

use super::basis::{self, Basis, Chain, Level, NOBODY, OWNER};
use super::claims::{
    Kind, NewClaim, NewTurn, claim, different_holder, end_gone, enqueue_turn, redeem,
    revoke_person, stop,
};
use super::tests::{Procs, count, open, state, turn_state};
use super::warm::{self, WarmProc};
use crate::db::Core;
use crate::error::Error;
use crate::gate::Liveness;

fn new_turn<'a>(conv: &'a str, person: &'a str) -> NewTurn<'a> {
    NewTurn {
        conversation: conv,
        agent: "echo",
        engine: "claude",
        source: "room",
        person,
        prompt: "hi",
        deadline: None,
        revoke_seen: 0,
    }
}

fn room_basis(people: &[&str], author: &str, chain: Chain) -> Basis {
    Basis {
        people: people.iter().map(|p| ((*p).to_owned(), 0)).collect(),
        room: Some("r1".into()),
        room_gen: Some(3),
        level: Level::Room,
        join_epoch: Some(1),
        author: Some(author.into()),
        chain,
        key: None,
    }
}

fn room_turn(c: &mut Core, conv: &str, people: &[&str], chain: Chain) -> i64 {
    let author = people.first().copied().unwrap_or("bot:1");
    basis::enqueue(
        c,
        &new_turn(conv, "room-r1"),
        &room_basis(people, author, chain),
        10,
    )
    .expect("room turn")
}

fn refused(r: crate::error::Result<i64>) -> String {
    match r {
        Err(Error::Refused(w)) => w,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn claim_turn(c: &mut Core, conv: &str, turn: i64, person: &str) -> i64 {
    let req = NewClaim {
        conversation: conv,
        kind: Kind::Turn,
        person,
        turn: Some(turn),
        holder_instance: Some("kith-serve-host/1-a"),
        account: None,
        process: None,
        revoke_seen: 0,
    };
    claim(c, &req, 11).expect("claim").claim_id
}

fn proc_of<'a>(pid: u32, started: &'a str, person: &'a str, conv: Option<&'a str>) -> WarmProc<'a> {
    WarmProc {
        pid,
        started,
        instance: "kith-serve-host/1-a",
        person,
        agent: "echo",
        conversation: conv,
        revoke_seen: Some(0),
    }
}

fn budget_left(c: &Core, turn: i64) -> Option<i64> {
    c.conn()
        .query_row("SELECT budget_left FROM turns WHERE id = ?1", [turn], |r| {
            r.get(0)
        })
        .expect("budget")
}

#[test]
fn revoke_of_a_basis_person_ends_the_room_claim_and_the_warm_processes() {
    let (_t, mut c) = open();
    let t1 = room_turn(&mut c, "room-c1", &["ann", "bob"], Chain::Root(3));
    let claim_id = claim_turn(&mut c, "room-c1", t1, "room-r1");
    redeem(&mut c, claim_id, 100, "e100", "kith-serve-host/1-a", 12).expect("redeem");
    // The room's process, an idle guest process of ann's, and bob's process in another conversation.
    warm::register(&mut c, &proc_of(200, "e200", "room-r1", Some("room-c1"))).expect("room proc");
    warm::register(&mut c, &proc_of(300, "e300", "ann", None)).expect("idle proc");
    warm::register(&mut c, &proc_of(400, "e400", "bob", Some("bob-c"))).expect("bob proc");
    // Someone outside the basis: nothing of the room is touched.
    let other = revoke_person(&mut c, "zed", 20).expect("revoke zed");
    assert!(other.kill.is_empty(), "{other:?}");
    assert_eq!(state(&c, claim_id), "running");
    let r = revoke_person(&mut c, "ann", 21).expect("revoke ann");
    assert_eq!(state(&c, claim_id), "ending", "the room claim ends");
    assert_eq!(turn_state(&c, t1), "cancelled");
    let pids: Vec<_> = r.kill.iter().filter_map(|k| k.pid).collect();
    assert!(pids.contains(&100), "the claim's process: {pids:?}");
    assert!(pids.contains(&200), "the room's warm process: {pids:?}");
    assert!(pids.contains(&300), "ann's idle process: {pids:?}");
    assert!(!pids.contains(&400), "bob is not revoked: {pids:?}");
    // Twice: the same kills, nothing new.
    let again = revoke_person(&mut c, "ann", 22).expect("again");
    assert!(again.kill.iter().any(|k| k.pid == Some(300)));
    // The marked rows go once their processes are gone; bob's stays.
    let live = Procs::default();
    live.spawn(200, "e200");
    live.spawn(300, "e300");
    live.spawn(100, "e100");
    assert_eq!(
        warm::settle(&mut c, &live).expect("settle"),
        0,
        "alive: kept"
    );
    live.kill(200);
    live.kill(300);
    live.kill(100);
    assert_eq!(warm::settle(&mut c, &live).expect("settle"), 2);
    assert_eq!(end_gone(&mut c, &live, 30).expect("gone"), vec![claim_id]);
    assert_eq!(count(&c, "SELECT count(*) FROM warm_procs"), 1);
    assert_eq!(
        warm::loaded(&c, 400, "e400").expect("bob"),
        Some("bob-c".into())
    );
}

#[test]
fn an_epoch_moved_for_one_basis_person_refuses_the_enqueue_and_the_claim() {
    let (_t, mut c) = open();
    revoke_person(&mut c, "bob", 5).expect("bob revoked");
    // ann's epoch is current, bob's was read before his revoke.
    let e = refused(basis::enqueue(
        &mut c,
        &new_turn("room-c1", "room-r1"),
        &room_basis(&["ann", "bob"], "ann", Chain::Root(2)),
        10,
    ));
    assert!(e.contains("bob was revoked"), "{e}");
    assert_eq!(count(&c, "SELECT count(*) FROM turns"), 0);
    // Read at the current epoch it goes in, then a revoke slipping in before the claim is refused by the fence.
    let mut b = room_basis(&["ann", "bob"], "ann", Chain::Root(2));
    b.people[1].1 = 1;
    let t1 = basis::enqueue(&mut c, &new_turn("room-c1", "room-r1"), &b, 10).expect("queued");
    c.conn()
        .execute("UPDATE meta SET value = '2' WHERE key = 'revoked:bob'", [])
        .expect("bump");
    let req = NewClaim {
        conversation: "room-c1",
        kind: Kind::Turn,
        person: "room-r1",
        turn: Some(t1),
        holder_instance: None,
        account: None,
        process: None,
        revoke_seen: 0,
    };
    let e = claim(&mut c, &req, 11).expect_err("fenced");
    assert!(e.to_string().contains("was revoked"), "{e}");
    assert_eq!(
        turn_state(&c, t1),
        "queued",
        "the revoke's sweep cancels it, not the fence"
    );
}

#[test]
fn a_room_turn_with_no_basis_refuses_at_the_enqueue_and_at_the_claim() {
    let (_t, mut c) = open();
    let e = refused(basis::enqueue(
        &mut c,
        &new_turn("room-c1", "room-r1"),
        &room_basis(&[], "ann", Chain::Root(2)),
        10,
    ));
    assert!(e.contains("no basis"), "{e}");
    // A row that got in without one (an old binary, a hand edit) is not claimed either.
    super::tests::conversation(&c, "room-c2");
    c.conn()
        .execute(
            "INSERT INTO turns (conversation, person, source, state, queued_at, level) VALUES ('room-c2', 'room-r1', 'room', 'queued', 1, 'room')",
            [],
        )
        .expect("bare");
    let t = c.conn().last_insert_rowid();
    let req = NewClaim {
        conversation: "room-c2",
        kind: Kind::Turn,
        person: "room-r1",
        turn: Some(t),
        holder_instance: None,
        account: None,
        process: None,
        revoke_seen: 0,
    };
    let e = claim(&mut c, &req, 11).expect_err("no basis");
    assert!(e.to_string().contains("has no basis"), "{e}");
}

#[test]
fn only_a_basis_persons_post_opens_a_budget() {
    let (_t, mut c) = open();
    let e = refused(basis::enqueue(
        &mut c,
        &new_turn("room-c1", "room-r1"),
        &room_basis(&["ann"], "bot:7", Chain::Root(5)),
        10,
    ));
    assert!(e.contains("only a person's post opens"), "{e}");
    let e = refused(basis::enqueue(
        &mut c,
        &new_turn("room-c1", "room-r1"),
        &room_basis(&["ann"], "ann", Chain::None),
        10,
    ));
    assert!(
        e.contains("turn budget"),
        "a room turn names a budget or a parent: {e}"
    );
    // A person outside the basis cannot open one either.
    let e = refused(basis::enqueue(
        &mut c,
        &new_turn("room-c1", "room-r1"),
        &room_basis(&["ann"], "cat", Chain::Root(5)),
        10,
    ));
    assert!(e.contains("not a person of the basis"), "{e}");
    assert_eq!(count(&c, "SELECT count(*) FROM turns"), 0);
}

#[test]
fn a_follow_up_spends_one_round_and_is_refused_at_none() {
    let (_t, mut c) = open();
    let root = room_turn(&mut c, "room-c1", &["ann"], Chain::Root(2));
    assert_eq!(budget_left(&c, root), Some(2));
    let follow = |c: &mut Core, from: i64, key: Option<&str>| {
        let mut b = room_basis(&["ann"], "bot:7", Chain::Follow(from));
        b.key = key.map(str::to_owned);
        basis::enqueue(c, &new_turn("room-c1", "room-r1"), &b, 11)
    };
    let one = follow(&mut c, root, Some("k1")).expect("first follow-up");
    assert_eq!(budget_left(&c, one), Some(1));
    let root_of: Option<i64> = c
        .conn()
        .query_row("SELECT budget_root FROM turns WHERE id = ?1", [one], |r| {
            r.get(0)
        })
        .expect("root");
    assert_eq!(
        root_of,
        Some(root),
        "the chain names the message that opened it"
    );
    // The same enqueue again after a lost reply: the same turn, no second row.
    assert_eq!(follow(&mut c, root, Some("k1")).expect("retry"), one);
    assert_eq!(count(&c, "SELECT count(*) FROM turns"), 2);
    let two = follow(&mut c, one, None).expect("second follow-up");
    assert_eq!(budget_left(&c, two), Some(0));
    let root_of: Option<i64> = c
        .conn()
        .query_row("SELECT budget_root FROM turns WHERE id = ?1", [two], |r| {
            r.get(0)
        })
        .expect("root");
    assert_eq!(root_of, Some(root), "still the first message");
    let e = refused(follow(&mut c, two, None));
    assert!(e.contains("turn budget"), "{e}");
    assert_eq!(
        count(&c, "SELECT count(*) FROM turns"),
        3,
        "the refusal wrote nothing"
    );
    // A turn with no budget has nothing to follow.
    let plain = enqueue_turn(&mut c, &new_turn("plain", "owner"), 12).expect("plain");
    let e = refused(follow(&mut c, plain, None));
    assert!(e.contains("no turn budget"), "{e}");
}

#[test]
fn a_requeue_keeps_the_budget_and_a_cancel_gives_nothing_back() {
    let (_t, mut c) = open();
    let root = room_turn(&mut c, "room-c1", &["ann"], Chain::Root(2));
    let b = room_basis(&["ann"], "bot:7", Chain::Follow(root));
    let t = basis::enqueue(&mut c, &new_turn("room-c1", "room-r1"), &b, 11).expect("follow-up");
    assert_eq!(budget_left(&c, t), Some(1));
    let id = claim_turn(&mut c, "room-c1", t, "room-r1");
    // A stop that requeues (a busy park, a failover, a holder change): the same row, the same budget.
    stop(&mut c, id, "failover", true, 12).expect("stop");
    assert_eq!(turn_state(&c, t), "queued");
    assert_eq!(budget_left(&c, t), Some(1));
    let id = claim_turn_again(&mut c, t);
    // A cancel (a stop, a revoke) returns nothing to the chain: the parent still has what it had.
    stop(&mut c, id, "stop", false, 13).expect("cancel");
    assert_eq!(turn_state(&c, t), "cancelled");
    assert_eq!(budget_left(&c, t), Some(1));
    assert_eq!(budget_left(&c, root), Some(2));
    // The columns are fixed for good: the table refuses a change.
    let e = c
        .conn()
        .execute("UPDATE turns SET budget_left = 5 WHERE id = ?1", [t])
        .expect_err("fixed");
    assert!(e.to_string().contains("are fixed"), "{e}");
    let e = c
        .conn()
        .execute("UPDATE turn_people SET person = 'x' WHERE turn = ?1", [t])
        .expect_err("fixed");
    assert!(e.to_string().contains("fixed"), "{e}");
}

/// Claims `t` again once its first claim has ended (the stop's kill is not needed for an unspawned claim).
fn claim_turn_again(c: &mut Core, t: i64) -> i64 {
    let conv: String = c
        .conn()
        .query_row("SELECT conversation FROM turns WHERE id = ?1", [t], |r| {
            r.get(0)
        })
        .expect("conversation");
    claim_turn(c, &conv, t, "room-r1")
}

#[test]
fn a_second_conversation_for_one_agent_room_and_epoch_is_never_made() {
    let (_t, mut c) = open();
    let first =
        basis::ensure_room(&mut c, Some("c1"), "echo", "claude", "r1", 1, true, 10).expect("first");
    assert_eq!(first, "c1");
    // The same id again is the same conversation.
    let again =
        basis::ensure_room(&mut c, Some("c1"), "echo", "claude", "r1", 1, true, 11).expect("again");
    assert_eq!(again, "c1");
    // Another id for the epoch is answered the epoch's own conversation (a caller that lost it gets it back); none is made.
    let lost =
        basis::ensure_room(&mut c, Some("c2"), "echo", "claude", "r1", 1, true, 12).expect("lost");
    assert_eq!(lost, "c1");
    let none =
        basis::ensure_room(&mut c, None, "echo", "claude", "r1", 1, true, 12).expect("no id");
    assert_eq!(none, "c1");
    assert_eq!(count(&c, "SELECT count(*) FROM conversations"), 1);
    // Another epoch, another room, another agent: each its own; with no id the core makes one.
    basis::ensure_room(&mut c, Some("c3"), "echo", "claude", "r1", 2, true, 13)
        .expect("next epoch");
    basis::ensure_room(&mut c, Some("c4"), "echo", "claude", "r2", 1, true, 14)
        .expect("other room");
    basis::ensure_room(&mut c, Some("c5"), "other", "claude", "r1", 1, true, 15)
        .expect("other agent");
    let made = basis::ensure_room(&mut c, None, "echo", "claude", "r1", 3, true, 15)
        .expect("core's own id");
    assert_eq!(made.len(), 32, "{made}");
    let again =
        basis::ensure_room(&mut c, None, "echo", "claude", "r1", 3, true, 16).expect("same");
    assert_eq!(again, made);
    // An id that names another epoch's conversation is refused, and so is one of another agent in the same room and epoch.
    let e = basis::ensure_room(&mut c, Some("c1"), "echo", "claude", "r1", 2, true, 16)
        .expect_err("wrong epoch");
    assert!(e.to_string().contains("is not the conversation"), "{e}");
    let e = basis::ensure_room(&mut c, Some("c5"), "echo", "claude", "r1", 1, true, 16)
        .expect_err("another agent's");
    assert!(e.to_string().contains("is not the conversation"), "{e}");
    // An enqueue for a new id under a taken key is refused (R-g), and wrote no turn.
    let e = refused(basis::enqueue(
        &mut c,
        &new_turn("c9", "room-r1"),
        &room_basis(&["ann"], "ann", Chain::Root(1)),
        17,
    ));
    assert!(e.contains("a second one is refused"), "{e}");
    assert_eq!(count(&c, "SELECT count(*) FROM turns"), 0);
}

#[test]
fn an_older_epoch_conversation_takes_the_owners_turns_only() {
    let (_t, mut c) = open();
    basis::ensure_room(&mut c, Some("old"), "echo", "claude", "r1", 1, true, 10).expect("epoch 1");
    // The room is at epoch 2 now: a room turn names it and goes to its own conversation, not the old one.
    let mut b = room_basis(&["ann"], "ann", Chain::Root(1));
    b.join_epoch = Some(2);
    let e = refused(basis::enqueue(&mut c, &new_turn("old", "room-r1"), &b, 11));
    assert!(e.contains("its own epoch"), "{e}");
    // A person's own turn to it is refused as well.
    let mut p = room_basis(&[], "ann", Chain::None);
    p.level = Level::Owner;
    p.join_epoch = Some(2);
    let e = refused(basis::enqueue(&mut c, &new_turn("old", "ann"), &p, 11));
    assert!(e.contains("only the owner"), "{e}");
    // The owner's goes through.
    let t = basis::enqueue(&mut c, &new_turn("old", OWNER), &p, 12).expect("owner's turn");
    assert_eq!(turn_state(&c, t), "queued");
    // The current epoch's conversation takes the room turn.
    let t = basis::enqueue(&mut c, &new_turn("new", "room-r1"), &b, 13).expect("epoch 2");
    assert_eq!(turn_state(&c, t), "queued");
    // A row that was never a room conversation is no room's.
    super::tests::conversation(&c, "plain");
    let e = refused(basis::enqueue(
        &mut c,
        &new_turn("plain", "room-r1"),
        &b,
        14,
    ));
    assert!(e.contains("not a room conversation"), "{e}");
}

#[test]
fn a_plain_turn_is_an_owner_level_turn_with_no_budget() {
    let (_t, mut c) = open();
    let t = enqueue_turn(&mut c, &new_turn("c1", "ann"), 10).expect("plain");
    let (level, left, room): (String, Option<i64>, Option<String>) = c
        .conn()
        .query_row(
            "SELECT level, budget_left, room FROM turns WHERE id = ?1",
            [t],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .expect("row");
    assert_eq!((level.as_str(), left, room), ("owner", None, None));
    assert_eq!(count(&c, "SELECT count(*) FROM turn_people"), 0);
    // Its person's revoke still cancels it, by the person column as before.
    revoke_person(&mut c, "ann", 11).expect("revoke");
    assert_eq!(turn_state(&c, t), "cancelled");
}

fn host_claim(c: &mut Core, conv: &str, holder: &str, pid: Option<u32>) -> i64 {
    super::tests::conversation(c, conv);
    let t = super::tests::turn(c, conv, "owner");
    let req = NewClaim {
        conversation: conv,
        kind: Kind::Turn,
        person: "owner",
        turn: Some(t),
        holder_instance: Some(holder),
        account: None,
        process: None,
        revoke_seen: 0,
    };
    let id = claim(c, &req, 10).expect("claim").claim_id;
    if let Some(p) = pid {
        redeem(c, id, p, &format!("e{p}"), holder, 11).expect("redeem");
    }
    id
}

#[test]
fn a_new_host_instance_ends_the_old_hosts_claims_and_processes_and_nothing_else() {
    let (_t, mut c) = open();
    let me = "kith-serve-host/2-b";
    let old_claimed = host_claim(&mut c, "a", "kith-serve-host/1-a", None);
    let old_running = host_claim(&mut c, "b", "kith-serve-host", Some(100));
    let mine = host_claim(&mut c, "c", me, Some(200));
    let holder = host_claim(&mut c, "d", "h1", Some(300));
    warm::register(&mut c, &proc_of(400, "e400", "", Some("b"))).expect("old host's process");
    let mut own = proc_of(500, "e500", "", None);
    own.instance = me;
    warm::register(&mut c, &own).expect("own process");
    let out = warm::adopt(&mut c, me, 20).expect("adopt");
    assert_eq!(
        out.ended,
        vec![old_claimed],
        "never redeemed: ended at once"
    );
    assert_eq!(state(&c, old_claimed), "ended");
    assert_eq!(
        state(&c, old_running),
        "ending",
        "a process: the writer until gone"
    );
    assert_eq!(state(&c, mine), "running");
    assert_eq!(
        state(&c, holder),
        "running",
        "a holder's claim is its holder's"
    );
    let pids: Vec<_> = out.kill.iter().filter_map(|k| k.pid).collect();
    assert!(pids.contains(&100) && pids.contains(&400), "{pids:?}");
    assert!(
        !pids.contains(&200) && !pids.contains(&300) && !pids.contains(&500),
        "{pids:?}"
    );
    // The turns of the ended claims are back in the queue for whoever claims them next.
    assert_eq!(
        count(&c, "SELECT count(*) FROM turns WHERE state = 'queued'"),
        2
    );
    // Twice: nothing more ends.
    let again = warm::adopt(&mut c, me, 21).expect("again");
    assert!(again.ended.is_empty());
    assert_eq!(state(&c, mine), "running");
    let e = warm::adopt(&mut c, "h2", 22).expect_err("a holder is no host");
    assert!(e.to_string().contains("not a host instance"), "{e}");
}

#[test]
fn a_holders_hello_leaves_every_host_instances_claims_alone() {
    let (_t, mut c) = open();
    let a = host_claim(&mut c, "a", "kith-serve-host/1-a", Some(100));
    let b = host_claim(&mut c, "b", "kith-serve-host", Some(200));
    let h = host_claim(&mut c, "c", "h1", Some(300));
    let out = different_holder(&mut c, "h2", &[], &[], i64::MAX, 30).expect("hello");
    assert_eq!(state(&c, a), "running");
    assert_eq!(state(&c, b), "running");
    assert_eq!(state(&c, h), "ending", "the old holder's is ended");
    assert!(out.kill.iter().all(|k| k.pid == Some(300)), "{out:?}");
}

#[test]
fn a_process_is_not_registered_past_its_persons_revoke() {
    let (_t, mut c) = open();
    revoke_person(&mut c, "ann", 5).expect("revoke");
    let mut w = proc_of(300, "e300", "ann", None);
    w.revoke_seen = Some(0);
    let e = warm::register(&mut c, &w).expect_err("stale");
    assert!(e.to_string().contains("was revoked"), "{e}");
    w.revoke_seen = Some(1);
    warm::register(&mut c, &w).expect("current");
    assert!(warm::gone(&mut c, 300, "e300", None).expect("gone"));
    assert!(!warm::gone(&mut c, 300, "e300", None).expect("twice"));
}

/// A process that is gone, whose process group may still hold the engine.
struct Orphan(std::cell::Cell<bool>);

impl Liveness for Orphan {
    fn start(&self, _pid: u32) -> Option<String> {
        None
    }
    fn gone(&self, _pid: u32) -> bool {
        true
    }
    fn orphan_group(&self, _pid: u32, _recorded: &str) -> bool {
        self.0.get()
    }
}

#[test]
fn the_room_rules_hold_for_a_turn_that_names_no_room_field() {
    let (_t, mut c) = open();
    // A room principal at the plain path has no basis for a revoke to find.
    let e = refused(enqueue_turn(&mut c, &new_turn("c1", "room-r1"), 10));
    assert!(e.contains("room principal"), "{e}");
    // A room conversation takes the owner's plain turn and nobody else's.
    basis::ensure_room(&mut c, Some("rc"), "echo", "claude", "r1", 1, true, 10)
        .expect("room conversation");
    let e = refused(enqueue_turn(&mut c, &new_turn("rc", "ann"), 11));
    assert!(e.contains("room conversation"), "{e}");
    enqueue_turn(&mut c, &new_turn("rc", OWNER), 12).expect("the owner's");
    assert_eq!(count(&c, "SELECT count(*) FROM turns"), 1);
}

#[test]
fn the_budget_is_total_turns_of_the_message_whichever_branch_spends_it() {
    let (_t, mut c) = open();
    let root = room_turn(&mut c, "room-c1", &["ann"], Chain::Root(2));
    let follow = |c: &mut Core, from: i64| {
        basis::enqueue(
            c,
            &new_turn("room-c1", "room-r1"),
            &room_basis(&["ann"], "bot:7", Chain::Follow(from)),
            11,
        )
    };
    let a = follow(&mut c, root).expect("first");
    // A follow-up of a follow-up draws on the same counter...
    follow(&mut c, a).expect("second");
    // ...so a sibling of the first has nothing left.
    let e = refused(follow(&mut c, root));
    assert!(e.contains("turn budget of the chain"), "{e}");
    assert_eq!(count(&c, "SELECT left FROM turn_budgets"), 0);
}

#[test]
fn the_owners_post_opens_a_chain_without_being_in_the_basis() {
    let (_t, mut c) = open();
    let b = room_basis(&["ann"], OWNER, Chain::Root(2));
    basis::enqueue(&mut c, &new_turn("room-c1", "room-r1"), &b, 10).expect("owner's root");
    let e = refused(basis::enqueue(
        &mut c,
        &new_turn("room-c2", "room-r1"),
        &room_basis(&["ann", OWNER], "ann", Chain::Root(2)),
        11,
    ));
    assert!(
        e.contains("not a person"),
        "the owner is never in the basis: {e}"
    );
}

#[test]
fn a_retried_key_must_be_the_same_request_and_a_chain_stays_in_its_room() {
    let (_t, mut c) = open();
    let root = room_turn(&mut c, "room-c1", &["ann"], Chain::Root(3));
    let mut b = room_basis(&["ann"], "bot:7", Chain::Follow(root));
    b.key = Some("k".into());
    let id = basis::enqueue(&mut c, &new_turn("room-c1", "room-r1"), &b, 11).expect("follow-up");
    b.author = Some("bot:8".into());
    let e = refused(basis::enqueue(
        &mut c,
        &new_turn("room-c1", "room-r1"),
        &b,
        12,
    ));
    assert!(e.contains("another request"), "{e}");
    b.author = Some("bot:7".into());
    assert_eq!(
        basis::enqueue(&mut c, &new_turn("room-c1", "room-r1"), &b, 13).expect("same"),
        id
    );
    // A parent in another room is no parent.
    let mut other = room_basis(&["ann"], "bot:7", Chain::Follow(root));
    other.room = Some("r2".into());
    let e = refused(basis::enqueue(
        &mut c,
        &new_turn("room-c3", "room-r2"),
        &other,
        14,
    ));
    assert!(e.contains("another room"), "{e}");
}

#[test]
fn a_revoke_marks_the_idle_room_process_after_its_claim_ended_and_spares_other_turns() {
    let (_t, mut c) = open();
    let t1 = room_turn(&mut c, "room-c1", &["ann"], Chain::Root(2));
    let id = claim_turn(&mut c, "room-c1", t1, "room-r1");
    redeem(&mut c, id, 100, "e100", "kith-serve-host/1-a", 12).expect("redeem");
    stop(&mut c, id, "done", false, 13).expect("end");
    end_gone(&mut c, &Procs::default(), 14).expect("gone");
    assert_eq!(state(&c, id), "ended");
    warm::register(&mut c, &proc_of(200, "e200", "room-r1", Some("room-c1"))).expect("idle");
    // Another room conversation runs a turn of bob's: ann's revoke leaves its process alone.
    let mut bobs = room_basis(&["bob"], "bob", Chain::Root(2));
    bobs.room = Some("r2".into());
    let t2 =
        basis::enqueue(&mut c, &new_turn("room-c2", "room-r2"), &bobs, 14).expect("bob's turn");
    let id2 = claim_turn(&mut c, "room-c2", t2, "room-r2");
    redeem(&mut c, id2, 300, "e300", "kith-serve-host/1-a", 15).expect("redeem");
    warm::register(&mut c, &proc_of(400, "e400", "room-r1", Some("room-c2"))).expect("bob's");
    let r = revoke_person(&mut c, "ann", 20).expect("revoke");
    let pids: Vec<_> = r.kill.iter().filter_map(|k| k.pid).collect();
    assert!(pids.contains(&200), "{pids:?}");
    assert!(!pids.contains(&400) && !pids.contains(&300), "{pids:?}");
}

#[test]
fn a_guests_process_registers_with_its_epoch_and_a_marked_row_leaves_only_through_settle() {
    let (_t, mut c) = open();
    let mut w = proc_of(300, "e300", "ann", None);
    w.revoke_seen = None;
    let e = warm::register(&mut c, &w).expect_err("no epoch");
    assert!(matches!(e, Error::BadParams(_)), "{e}");
    w.instance = "h1";
    w.revoke_seen = Some(0);
    let e = warm::register(&mut c, &w).expect_err("not a host");
    assert!(e.to_string().contains("not a host instance"), "{e}");
    w.instance = "kith-serve-host/1-a";
    warm::register(&mut c, &w).expect("registered");
    revoke_person(&mut c, "ann", 20).expect("revoke");
    // The host saw the stub exit; the engine in its group may not have.
    assert!(
        !warm::gone(&mut c, 300, "e300", None).expect("gone"),
        "kept: a kill is owed"
    );
    let orphan = Orphan(std::cell::Cell::new(true));
    assert_eq!(
        warm::settle(&mut c, &orphan).expect("settle"),
        0,
        "the group is alive"
    );
    orphan.0.set(false);
    assert_eq!(warm::settle(&mut c, &orphan).expect("settle"), 1);
    assert_eq!(count(&c, "SELECT count(*) FROM warm_procs"), 0);
}

#[test]
fn adopt_makes_an_ending_claim_of_the_old_host_a_kill_again() {
    let (_t, mut c) = open();
    let id = host_claim(&mut c, "a", "kith-serve-host/1-a", Some(100));
    // The old host's release reported `done` with no pid: the claim waits `ending` under a reason the re-send skips.
    c.conn()
        .execute(
            "UPDATE claims SET state = 'ending', end_reason = 'done' WHERE claim_id = ?1",
            [id],
        )
        .expect("ending");
    warm::adopt(&mut c, "kith-serve-host/2-b", 20).expect("adopt");
    let reason: String = c
        .conn()
        .query_row(
            "SELECT end_reason FROM claims WHERE claim_id = ?1",
            [id],
            |r| r.get(0),
        )
        .expect("reason");
    assert_eq!(reason, "host_changed");
}

#[test]
fn a_plain_looking_request_cannot_slip_a_room_principal_or_a_room_conversation_past_the_rules() {
    let (_t, mut c) = open();
    // A room principal with no level: owner level with no basis.
    let mut owner_level = room_basis(&[], "ann", Chain::None);
    owner_level.level = Level::Owner;
    owner_level.room = None;
    owner_level.join_epoch = None;
    owner_level.key = Some("k".into());
    let e = refused(basis::enqueue(
        &mut c,
        &new_turn("c1", "room-r1"),
        &owner_level,
        10,
    ));
    assert!(e.contains("only a room turn does"), "{e}");
    // A person's owner-level turn must not create a room conversation.
    let mut mk = room_basis(&[], "ann", Chain::None);
    mk.level = Level::Owner;
    let e = refused(basis::enqueue(&mut c, &new_turn("c2", "ann"), &mk, 11));
    assert!(e.contains("may not create"), "{e}");
    assert_eq!(count(&c, "SELECT count(*) FROM conversations"), 0);
    assert_eq!(count(&c, "SELECT count(*) FROM turns"), 0);
    // The owner's path stays.
    basis::enqueue(&mut c, &new_turn("c3", OWNER), &mk, 12).expect("owner creates");
}

#[test]
fn an_idle_process_is_spared_while_another_basis_runs_on_its_conversation() {
    let (_t, mut c) = open();
    let t1 = room_turn(&mut c, "room-c1", &["ann"], Chain::Root(2));
    let id = claim_turn(&mut c, "room-c1", t1, "room-r1");
    redeem(&mut c, id, 100, "e100", "kith-serve-host/1-a", 12).expect("redeem");
    stop(&mut c, id, "done", false, 13).expect("end");
    end_gone(&mut c, &Procs::default(), 14).expect("gone");
    warm::register(&mut c, &proc_of(200, "e200", "room-r1", Some("room-c1"))).expect("idle");
    // Now a turn of bob's runs on the same conversation.
    let t2 = room_turn(&mut c, "room-c1", &["bob"], Chain::Root(2));
    let id2 = claim_turn(&mut c, "room-c1", t2, "room-r1");
    redeem(&mut c, id2, 300, "e300", "kith-serve-host/1-a", 15).expect("redeem");
    let r = revoke_person(&mut c, "ann", 20).expect("revoke");
    let pids: Vec<_> = r.kill.iter().filter_map(|k| k.pid).collect();
    assert!(!pids.contains(&200) && !pids.contains(&300), "{pids:?}");
}

#[test]
fn a_plain_owner_turn_enqueued_twice_with_one_key_is_one_turn() {
    // The orphan-turn gap: the host's enqueue whose reply was lost is repeated with the key it made at accept, and an
    // owner turn with no basis lands on the same row.
    let (_t, mut c) = open();
    let b = Basis {
        people: Vec::new(),
        room: None,
        room_gen: None,
        level: Level::Owner,
        join_epoch: None,
        author: None,
        chain: Chain::None,
        key: Some("accept-1".into()),
    };
    let t = new_turn("c1", OWNER);
    let first = basis::enqueue(&mut c, &t, &b, 10).expect("first");
    let again = basis::enqueue(&mut c, &t, &b, 11).expect("again");
    assert_eq!(first, again);
    assert_eq!(count(&c, "SELECT count(*) FROM turns"), 1);
    // Another key is another turn.
    let mut other = b.clone();
    other.key = Some("accept-2".into());
    let second = basis::enqueue(&mut c, &t, &other, 12).expect("second");
    assert_ne!(first, second);
    assert_eq!(count(&c, "SELECT count(*) FROM turns"), 2);
}

#[test]
fn a_group_routines_run_opens_a_chain_as_nobody_seated_and_is_never_a_person_of_the_basis() {
    let (_t, mut c) = open();
    let b = room_basis(&["ann"], NOBODY, Chain::Root(1));
    basis::enqueue(&mut c, &new_turn("room-c1", "room-r1"), &b, 10)
        .expect("a scheduled run's root");
    let e = refused(basis::enqueue(
        &mut c,
        &new_turn("room-c2", "room-r1"),
        &room_basis(&["ann", NOBODY], "ann", Chain::Root(1)),
        11,
    ));
    assert!(e.contains("not a person"), "`*` is nobody: {e}");
}
