//! The account of a turn claim is the one the host's process runs as: recorded as it is, refused only when it is really out
//! and the host has another to start (`failover::veto`). Real core.db, the claim's own refusals first.

use super::*;

const ELSE: &[&str] = &["claude", "claude:a", "claude:b"];

impl World {
    /// The claim as the host asks for it when it names the account its process runs as and the others it could start.
    fn claim_on(&mut self, turn: i64, account: &str, others: &[&str]) -> Result<Started, Error> {
        self.claim_on_conv("c1", turn, account, others)
    }
    fn claim_on_conv(
        &mut self,
        conv: &str,
        turn: i64,
        account: &str,
        others: &[&str],
    ) -> Result<Started, Error> {
        let out = SignedIn(RefCell::new(()));
        let ctx = self.ctx(&out);
        let tctx = self.tctx();
        let others: Vec<String> = others.iter().map(|a| (*a).to_owned()).collect();
        let req = NewClaim {
            conversation: conv,
            kind: Kind::Turn,
            person: "sam",
            turn: Some(turn),
            holder_instance: Some("h1"),
            account: Some(account),
            process: None,
            revoke_seen: 0,
        };
        claim_next(
            &mut self.core,
            &ctx,
            &req,
            &NewSession {
                ctx: &tctx,
                cwd: "/work/p",
                session_id: "s-x",
                bind: crate::transcripts::rows::Bind::Keep,
                account_else: &others,
            },
            MS + 10,
        )
    }
    fn out(&self, id: &str, reason: &str) {
        mark_out(self.core.conn(), id, Some(T0 + 7200), reason, T0, true).unwrap();
    }
    /// Nothing of a claim is left: no claim row, no session row, the turn queued as it was.
    fn nothing_written(&self, turn: i64, requeues: &str) {
        assert_eq!(self.one("SELECT count(*) FROM claims"), "0");
        assert_eq!(self.one("SELECT count(*) FROM engine_sessions"), "0");
        assert_eq!(
            self.one(&format!("SELECT state FROM turns WHERE id = {turn}")),
            "queued"
        );
        assert_eq!(
            self.one(&format!("SELECT requeues FROM turns WHERE id = {turn}")),
            requeues
        );
    }
}

#[test]
fn the_claim_records_the_account_the_process_runs_as_not_the_cores_own_first_choice() {
    // The first account in order is free in the core; the host's process runs as the second. The three records agree.
    let mut w = world(ELSE);
    w.switch();
    let turn = w.turn();
    let Started::Claimed {
        claimed,
        account,
        session,
        ..
    } = w.claim_on(turn, "claude:a", ELSE).expect("claim")
    else {
        panic!("not claimed")
    };
    assert_eq!(account, "claude:a");
    assert_eq!(session.account, "claude:a");
    assert_eq!(
        w.one(&format!(
            "SELECT account FROM claims WHERE claim_id = {}",
            claimed.claim_id
        )),
        "claude:a"
    );
    assert_eq!(
        w.one("SELECT account FROM engine_sessions WHERE conversation = 'c1'"),
        "claude:a"
    );
}

#[test]
fn no_account_sent_the_core_picks_as_before() {
    let mut w = world(ELSE);
    w.switch();
    let turn = w.turn();
    let Started::Claimed { account, .. } = w.next_with(turn, "s-x", "sam", None).expect("claim")
    else {
        panic!("not claimed")
    };
    assert_eq!(account, "claude");
}

#[test]
fn an_account_that_ran_out_on_this_turn_is_refused_when_another_is_left_and_rolls_back() {
    let mut w = world(ELSE);
    w.switch();
    let turn = w.turn();
    let (first, _) = w.claimed(turn, "s-main", 100);
    w.out_report(first, 100, Some(T0 + 7200));
    let rows_before = w.one("SELECT count(*) FROM claims");
    let sessions_before = w.one("SELECT count(*) FROM engine_sessions");
    let requeues = w.one(&format!("SELECT requeues FROM turns WHERE id = {turn}"));
    // `claude` ran out on this turn and is marked; `claude:a` is the other the host could start.
    let r = w.claim_on(turn, "claude", ELSE).expect("answer");
    let Started::Account {
        account,
        out_until,
        reason,
        ..
    } = r
    else {
        panic!("{r:?}")
    };
    assert_eq!((account.as_str(), out_until), ("claude", Some(T0 + 7200)));
    assert_eq!(reason, "rate_limit");
    assert_eq!(w.one("SELECT count(*) FROM claims"), rows_before);
    assert_eq!(
        w.one("SELECT count(*) FROM engine_sessions"),
        sessions_before
    );
    assert_eq!(
        w.one(&format!("SELECT requeues FROM turns WHERE id = {turn}")),
        requeues
    );
    assert_eq!(
        w.one(&format!("SELECT state FROM turns WHERE id = {turn}")),
        "queued"
    );
    // The host starts its process on the other and asks again: that is recorded.
    let Started::Claimed { account, .. } = w.claim_on(turn, "claude:a", ELSE).expect("claim")
    else {
        panic!("not claimed")
    };
    assert_eq!(account, "claude:a");
}

#[test]
fn a_tried_account_without_a_mark_is_refused_with_no_end_time() {
    let mut w = world(ELSE);
    w.switch();
    let turn = w.turn();
    let (first, _) = w.claimed(turn, "s-main", 100);
    w.out_report(first, 100, Some(T0 + 7200));
    w.core
        .conn()
        .execute("DELETE FROM account_state", [])
        .unwrap();
    let r = w.claim_on(turn, "claude", ELSE).expect("answer");
    let Started::Account { out_until, why, .. } = r else {
        panic!("{r:?}")
    };
    assert_eq!(out_until, None);
    assert!(why.contains("this turn"), "{why}");
}

#[test]
fn a_tried_account_with_nothing_else_left_fails_the_turn() {
    let mut w = world(ELSE);
    w.switch();
    let turn = w.turn();
    let (first, _) = w.claimed(turn, "s-main", 100);
    w.out_report(first, 100, Some(T0 + 7200));
    w.out("claude:a", "rate_limit");
    // Every other entry is out or tried (`claude` itself is the one asked about).
    let r = w
        .claim_on(turn, "claude", &["claude", "claude:a"])
        .expect("answer");
    assert!(matches!(r, Started::Exhausted(_)), "{r:?}");
    assert_eq!(
        w.one(&format!("SELECT state FROM turns WHERE id = {turn}")),
        "failed"
    );
}

#[test]
fn an_account_really_out_is_refused_when_another_is_left_and_accepted_when_not() {
    let mut w = world(ELSE);
    w.switch();
    let turn = w.turn();
    w.out("claude:a", "rate_limit");
    let r = w.claim_on(turn, "claude:a", ELSE).expect("answer");
    assert!(matches!(r, Started::Account { .. }), "{r:?}");
    w.nothing_written(turn, "0");
    // With every other entry out too, the process runs where it is: the harness says what is wrong.
    w.out("claude", "rate_limit");
    w.out("claude:b", "rate_limit");
    let Started::Claimed { account, .. } = w.claim_on(turn, "claude:a", ELSE).expect("claim")
    else {
        panic!("not claimed")
    };
    assert_eq!(account, "claude:a");
}

#[test]
fn an_older_host_without_account_else_is_never_refused_on_its_account() {
    let mut w = world(ELSE);
    w.switch();
    let turn = w.turn();
    w.out("claude:a", "rate_limit");
    let Started::Claimed { account, .. } = w.claim_on(turn, "claude:a", &[]).expect("claim") else {
        panic!("not claimed")
    };
    assert_eq!(account, "claude:a");
}

#[test]
fn a_usage_95_mark_never_refuses() {
    let mut w = world(ELSE);
    w.switch();
    let turn = w.turn();
    w.out("claude:a", "usage_95");
    let Started::Claimed { account, .. } = w.claim_on(turn, "claude:a", ELSE).expect("claim")
    else {
        panic!("not claimed")
    };
    assert_eq!(account, "claude:a");
}

#[test]
fn a_usage_95_mark_on_the_other_account_does_not_count_it_out() {
    let mut w = world(ELSE);
    w.switch();
    let turn = w.turn();
    w.out("claude:a", "rate_limit");
    w.out("claude:b", "usage_95");
    w.out("claude", "rate_limit");
    // `claude:b` is only warned, so the host could still start it.
    let r = w.claim_on(turn, "claude:a", ELSE).expect("answer");
    assert!(matches!(r, Started::Account { .. }), "{r:?}");
}

#[test]
fn accounts_are_compared_without_their_model() {
    let mut w = world(ELSE);
    w.switch();
    let turn = w.turn();
    w.out("claude:a", "rate_limit");
    let r = w
        .claim_on(
            turn,
            "claude:a@sonnet",
            &["claude:a@opus", "claude:b@sonnet"],
        )
        .expect("answer");
    assert!(matches!(r, Started::Account { .. }), "{r:?}");
    // The only other entry is the same account under another model: nothing else is left.
    let Started::Claimed { account, .. } = w
        .claim_on(turn, "claude:a@sonnet", &["claude:a@opus"])
        .expect("claim")
    else {
        panic!("not claimed")
    };
    assert_eq!(account, "claude:a@sonnet");
}

#[test]
fn an_account_outside_the_chain_is_accepted_and_recorded() {
    // A guest of a codex agent runs Claude Code, and a chat with its own engine runs outside the agent's chain: both are
    // real, so an account outside the chain is recorded as it is.
    let mut w = world(&["codex", "codex:b"]);
    w.switch();
    let turn = w.turn();
    let Started::Claimed { account, .. } = w
        .claim_on(turn, "claude:guest", &["codex", "codex:b"])
        .expect("claim")
    else {
        panic!("not claimed")
    };
    assert_eq!(account, "claude:guest");
}

#[test]
fn the_claims_own_refusals_come_before_the_account_refusal() {
    let mut w = world(ELSE);
    w.switch();
    w.out("claude:a", "rate_limit");
    // revoked: the claimer's epoch is stale
    crate::conversations::claims::revoke_person(&mut w.core, "sam", MS).unwrap();
    let turn = w.turn();
    let e = w.claim_on(turn, "claude:a", ELSE).expect_err("revoked");
    assert!(matches!(e, Error::Refused(_)), "{e:?}");
    // held: another claim is the writer
    let mut w = world(ELSE);
    w.switch();
    let first = w.turn();
    w.claim_on(first, "claude", ELSE).expect("claim");
    w.out("claude:a", "rate_limit");
    let second = w.turn();
    let e = w.claim_on(second, "claude:a", ELSE).expect_err("held");
    assert!(
        matches!(&e, Error::Refused(m) if m.contains("has a writer")),
        "{e:?}"
    );
    // stopped ask: the turn is cancelled, not refused on its account
    let mut w = world(ELSE);
    w.switch();
    w.stopped_ask();
    w.out("claude:a", "rate_limit");
    let turn = w.turn();
    w.core
        .conn()
        .execute("UPDATE turns SET source = 'wake' WHERE id = ?1", [turn])
        .unwrap();
    let e = w.claim_on(turn, "claude:a", ELSE).expect_err("stopped");
    assert!(matches!(e, Error::Stopped(_)), "{e:?}");
}

#[test]
fn a_usage_exit_marks_the_account_that_really_ran() {
    let mut w = world(ELSE);
    w.switch();
    let turn = w.turn();
    let Started::Claimed { claimed, .. } = w.claim_on(turn, "claude:b", ELSE).expect("claim")
    else {
        panic!("not claimed")
    };
    redeem(&mut w.core, claimed.claim_id, 100, "e100", "h1", MS + 20).unwrap();
    w.out_report(claimed.claim_id, 100, Some(T0 + 7200));
    let state = read_all(w.core.conn()).unwrap();
    assert_eq!(state["claude:b"]["out_until"], json!(T0 + 7200));
    assert!(state.get("claude").is_none(), "{state:?}");
    assert_eq!(
        tried(w.core.conn(), turn).unwrap(),
        vec!["claude:b".to_owned()]
    );
}

/// The user's live settings: the account set, the fill policy and cross-harness on, for an agent of `harness`.
fn live_world(order: &[&str], harness: &str) -> World {
    let mut w = world(order);
    put(
        &w.m,
        "settings.json",
        &json!({"accounts": order, "account_policy": "fill", "account_cross_harness": true})
            .to_string(),
    );
    put(
        &w.m,
        "agents/echo/role/agent.md",
        &format!("---\nname: echo\nharness: {harness}\n---\nbody\n"),
    );
    w.switch();
    w
}

const GLOBAL: &[&str] = &["claude:main", "codex"];

fn account_of(r: Result<Started, Error>) -> String {
    match r.expect("answer") {
        Started::Claimed {
            account,
            session,
            claimed,
            ..
        } => {
            assert_eq!(session.account, account);
            let _ = claimed;
            account
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn claude_main_to_codex_on_a_host_only_95_mark_records_codex() {
    // The core has no mark on claude:main, only a high reading; the host left it and runs codex.
    let mut w = live_world(GLOBAL, "claude-code");
    w.core
        .conn()
        .execute(
            "INSERT INTO account_state (id, usage_json) VALUES ('claude:main', ?1)",
            [json!({"five_hour": {"used_percent": 96}}).to_string()],
        )
        .unwrap();
    let turn = w.turn();
    let r = w.claim_on(turn, "codex", GLOBAL);
    let Ok(Started::Claimed { claimed, .. }) = &r else {
        panic!("{r:?}")
    };
    let id = claimed.claim_id;
    assert_eq!(account_of(r), "codex");
    assert_eq!(
        w.one(&format!("SELECT account FROM claims WHERE claim_id = {id}")),
        "codex"
    );
    assert_eq!(
        w.one("SELECT account FROM engine_sessions WHERE conversation = 'c1'"),
        "codex"
    );
}

#[test]
fn codex_to_claude_main_records_claude_main() {
    // The direction of the incident, on a claude agent: codex first in order and at 95% by the host's reading.
    let mut w = live_world(&["codex", "claude:main"], "claude-code");
    w.core
        .conn()
        .execute(
            "INSERT OR REPLACE INTO account_state (id, usage_json) VALUES ('codex', ?1)",
            [json!({"five_hour": {"used_percent": 96}}).to_string()],
        )
        .unwrap();
    let turn = w.turn();
    assert_eq!(
        account_of(w.claim_on(turn, "claude:main", &["codex", "claude:main"])),
        "claude:main"
    );
}

/// The turn ran on claude:main and its exit says out of usage: claude:main is marked, the turn is queued again.
fn ran_out_on_main(w: &mut World, turn: i64) {
    let Started::Claimed { claimed, .. } =
        w.claim_on(turn, "claude:main", &["codex"]).expect("claim")
    else {
        panic!("not claimed")
    };
    redeem(&mut w.core, claimed.claim_id, 100, "e100", "h1", MS + 20).unwrap();
    w.out_report(claimed.claim_id, 100, Some(T0 + 7200));
    let state = read_all(w.core.conn()).unwrap();
    assert_eq!(state["claude:main"]["reason"], json!("rate_limit"));
    assert!(state.get("codex").is_none(), "{state:?}");
}

#[test]
fn after_a_real_rate_limit_the_same_turn_goes_on_codex() {
    // A pulled schedule: the same turn id comes back.
    let mut w = live_world(GLOBAL, "claude-code");
    let turn = w.turn();
    ran_out_on_main(&mut w, turn);
    assert_eq!(account_of(w.claim_on(turn, "codex", GLOBAL)), "codex");
    assert_eq!(
        w.one("SELECT count(*) FROM engine_sessions WHERE account = 'codex'"),
        "1"
    );
}

#[test]
fn after_a_real_rate_limit_a_new_turn_on_a_new_conversation_goes_on_codex() {
    // A plain chat: a new session, a new turn.
    let mut w = live_world(GLOBAL, "claude-code");
    let first = w.turn();
    ran_out_on_main(&mut w, first);
    w.core
        .conn()
        .execute(
            "INSERT INTO conversations (id, agent, engine, created_at, updated_at) VALUES ('c2', 'echo', 'claude', 1, 1)",
            [],
        )
        .unwrap();
    w.core
        .conn()
        .execute(
            "INSERT INTO turns (conversation, person, source, state, queued_at, deadline)
             VALUES ('c2', 'sam', 'app', 'queued', 1, ?1)",
            [MS + 1_000_000_000],
        )
        .unwrap();
    let turn = w.core.conn().last_insert_rowid();
    assert_eq!(
        account_of(w.claim_on_conv("c2", turn, "codex", GLOBAL)),
        "codex"
    );
}

#[test]
fn claude_main_while_out_is_refused_with_codex_to_start_and_accepted_without() {
    let mut w = live_world(GLOBAL, "claude-code");
    let turn = w.turn();
    ran_out_on_main(&mut w, turn);
    let r = w.claim_on(turn, "claude:main", &["codex"]).expect("answer");
    assert!(matches!(r, Started::Account { .. }), "{r:?}");
    assert_eq!(
        account_of(w.claim_on(turn, "claude:main", &[])),
        "claude:main"
    );
}

/// The live settings of the user's account set, and a codex-harness agent.
fn incident_world() -> World {
    live_world(&["codex", "claude:main"], "codex")
}

fn queue_on(w: &World, conv: &str) -> i64 {
    w.core
        .conn()
        .execute(
            "INSERT OR IGNORE INTO conversations (id, agent, engine, created_at, updated_at) VALUES (?1, 'echo', 'codex', 1, 1)",
            [conv],
        )
        .unwrap();
    w.core
        .conn()
        .execute(
            "INSERT INTO turns (conversation, person, source, state, queued_at, deadline)
             VALUES (?1, 'sam', 'app', 'queued', 1, ?2)",
            rusqlite::params![conv, MS + 1_000_000_000],
        )
        .unwrap();
    w.core.conn().last_insert_rowid()
}

fn claim_id_account(w: &World, r: Result<Started, Error>) -> String {
    let Ok(Started::Claimed { claimed, .. }) = &r else {
        panic!("{r:?}")
    };
    w.one(&format!(
        "SELECT account FROM claims WHERE claim_id = {}",
        claimed.claim_id
    ))
}

#[test]
fn the_incident_a_codex_agent_whose_host_runs_claude_main_records_claude_main_on_every_claim() {
    let mut w = incident_world();
    // An earlier turn on codex, with its session row.
    let earlier = queue_on(&w, "c1");
    let Started::Claimed { claimed, .. } = w.claim_on(earlier, "codex", &[]).expect("claim") else {
        panic!("not claimed")
    };
    redeem(&mut w.core, claimed.claim_id, 90, "e90", "h1", MS + 20).unwrap();
    report(
        &mut w.core,
        claimed.claim_id,
        "done",
        &json!({"pid": 90}).to_string(),
        MS + 30,
    )
    .unwrap();
    // Codex is at 95% by the host's own reading: no out_until in the core.
    w.core
        .conn()
        .execute(
            "INSERT OR REPLACE INTO account_state (id, usage_json) VALUES ('codex', ?1)",
            [json!({"five_hour": {"used_percent": 96}}).to_string()],
        )
        .unwrap();
    // Two claims on new sessions' own conversations, as today's host sends them: claude:main, no accountElse.
    let mut recorded = Vec::new();
    for conv in ["s-new-1", "s-new-2"] {
        let turn = queue_on(&w, conv);
        let r = w.claim_on_conv(conv, turn, "claude:main", &[]);
        let id = match &r {
            Ok(Started::Claimed { claimed, .. }) => claimed.claim_id,
            other => panic!("{other:?}"),
        };
        recorded.push(claim_id_account(&w, r));
        redeem(&mut w.core, id, 100, "e100", "h1", MS + 20).unwrap();
        report(
            &mut w.core,
            id,
            "exit",
            &json!({"pid": 100}).to_string(),
            MS + 30,
        )
        .unwrap();
        w.core
            .conn()
            .execute("UPDATE turns SET state = 'cancelled' WHERE id = ?1", [turn])
            .unwrap();
    }
    assert_eq!(recorded, ["claude:main", "claude:main"]);
}

/// The turn ran on codex and its exit says out of usage: codex is marked out.
fn ran_out_on_codex(w: &mut World, turn: i64) {
    let Started::Claimed { claimed, .. } =
        w.claim_on(turn, "codex", &["claude:main"]).expect("claim")
    else {
        panic!("not claimed")
    };
    redeem(&mut w.core, claimed.claim_id, 100, "e100", "h1", MS + 20).unwrap();
    w.out_report(claimed.claim_id, 100, Some(T0 + 7200));
    let state = read_all(w.core.conn()).unwrap();
    assert_eq!(state["codex"]["reason"], json!("rate_limit"));
}

#[test]
fn a_codex_agent_after_a_real_rate_limit_on_codex_goes_on_claude_main_same_turn() {
    let mut w = live_world(&["codex", "claude:main"], "codex");
    let turn = w.turn();
    ran_out_on_codex(&mut w, turn);
    assert_eq!(
        account_of(w.claim_on(turn, "claude:main", &["codex", "claude:main"])),
        "claude:main"
    );
}

#[test]
fn a_codex_agent_after_a_real_rate_limit_on_codex_goes_on_claude_main_new_turn() {
    let mut w = live_world(&["codex", "claude:main"], "codex");
    let first = w.turn();
    ran_out_on_codex(&mut w, first);
    let turn = queue_on(&w, "s-new");
    assert_eq!(
        account_of(w.claim_on_conv("s-new", turn, "claude:main", &["codex", "claude:main"])),
        "claude:main"
    );
}
