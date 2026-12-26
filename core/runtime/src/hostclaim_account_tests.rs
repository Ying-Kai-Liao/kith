//! `hostclaim.turn` and the account the host's process runs as: the answer as the host reads it, and a refusal that spends
//! nothing (a room turn's budget, a requeue).

#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(unix)]

use serde_json::{Value, json};

use super::call_at;
use crate::accounts::mark_out;
use crate::conversations::claims::reconcile;
use crate::db::{Core, MIGRATIONS};
use crate::layout::Layout;
use crate::start_with;
use crate::tests::machine;

const T0: i64 = 1_900_000_000;
const MS: i64 = T0 * 1000;

fn rig() -> (tempfile::TempDir, Core, std::path::PathBuf) {
    let (t, m) = machine();
    let mut core = start_with(&Layout::new(&m), MIGRATIONS).expect("start");
    reconcile(&mut core, &[], &[], i64::MAX, 1).expect("reconcile");
    let agent = m.join("agents/echo/role");
    std::fs::create_dir_all(&agent).unwrap();
    std::fs::write(
        agent.join("agent.md"),
        "---\nname: echo\nharness: claude-code\n---\nbody\n",
    )
    .unwrap();
    (t, core, m)
}

fn row(core: &mut Core, method: &str, p: &Value) -> Value {
    call_at(core, method, p, MS).unwrap_or_else(|e| panic!("{method}: {e}"))
}

fn claim(
    core: &mut Core,
    m: &std::path::Path,
    turn: i64,
    account: &str,
    others: Option<Value>,
) -> Value {
    let mut ask = json!({"conversation": "rc1", "turn": turn, "person": "room-r1", "revokeSeen": 0, "cwd": "/work",
        "account": account, "sessionId": "s1", "rebind": false, "home": m.join("home"), "kernel": m.join("kernel"),
        "env": {"KITH_MACHINE": m, "KITH_AGENTS": m.join("agents")}});
    if let Some(o) = others {
        ask["accountElse"] = o;
    }
    row(core, "hostclaim.turn", &ask)
}

#[test]
fn a_room_turn_refused_on_its_account_is_claimed_on_another_with_its_budget_spent_once() {
    let (_t, mut core, m) = rig();
    let q = row(
        &mut core,
        "hostclaim.enqueue",
        &json!({"conversation": "rc1", "agent": "echo", "engine": "claude", "source": "room",
                "person": "room-r1", "prompt": "hi", "revokeSeen": 0, "level": "room", "basis": ["ann"],
                "epochs": {"ann": 0}, "room": "r1", "gen": 4, "joinEpoch": 1, "author": "ann", "budget": 1}),
    );
    let turn = q["turn"].as_i64().unwrap_or_else(|| panic!("{q}"));
    mark_out(
        core.conn(),
        "claude",
        Some(T0 + 7200),
        "rate_limit",
        T0,
        true,
    )
    .unwrap();

    let refused = claim(&mut core, &m, turn, "claude", Some(json!(["claude:a"])));
    assert_eq!(refused["refused"], "account", "{refused}");
    assert_eq!(refused["account"], "claude");
    assert_eq!(refused["outUntil"], json!(T0 + 7200));
    assert_eq!(refused["reason"], "rate_limit");
    let n =
        |core: &Core, sql: &str| -> i64 { core.conn().query_row(sql, [], |r| r.get(0)).unwrap() };
    assert_eq!(n(&core, "SELECT count(*) FROM claims"), 0);
    assert_eq!(n(&core, "SELECT count(*) FROM engine_sessions"), 0);

    let got = claim(&mut core, &m, turn, "claude:a", Some(json!(["claude"])));
    assert_eq!(got["status"], "claimed", "{got}");
    assert_eq!(got["account"], "claude:a");
    assert_eq!(
        core.conn()
            .query_row("SELECT account FROM engine_sessions", [], |r| r
                .get::<_, String>(0))
            .unwrap(),
        "claude:a"
    );
}

#[test]
fn account_else_is_a_list_of_ids_and_an_old_host_is_never_refused() {
    let (_t, mut core, m) = rig();
    let q = row(
        &mut core,
        "hostclaim.enqueue",
        &json!({"conversation": "rc1", "agent": "echo", "engine": "claude", "source": "app",
                "person": "", "prompt": "hi", "revokeSeen": 0}),
    );
    let turn = q["turn"].as_i64().unwrap();
    mark_out(
        core.conn(),
        "claude",
        Some(T0 + 7200),
        "rate_limit",
        T0,
        true,
    )
    .unwrap();
    let mut ask = json!({"conversation": "rc1", "turn": turn, "person": "", "revokeSeen": 0, "cwd": "/work",
        "account": "claude", "sessionId": "s1", "home": m.join("home"), "kernel": m.join("kernel"),
        "accountElse": "claude:a", "env": {"KITH_MACHINE": m, "KITH_AGENTS": m.join("agents")}});
    assert!(call_at(&mut core, "hostclaim.turn", &ask, MS).is_err());
    ask.as_object_mut().unwrap().remove("accountElse");
    let got = row(&mut core, "hostclaim.turn", &ask);
    assert_eq!(got["status"], "claimed", "{got}");
    assert_eq!(got["account"], "claude");
}
