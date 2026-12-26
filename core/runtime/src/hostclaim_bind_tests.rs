//! The bind protocol of `hostclaim.turn` and the conversation ids of `hostclaim.ensure` and `hostclaim.enqueue` (room-turn
//! design 2026-12-13, step 3b; `verification/rooms/RoomBind.tla`): which session a turn prompts is the core's row, a session is
//! one conversation's ever, and a refusal writes nothing.

#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(unix)]

use serde_json::{Value, json};

use super::call_at;
use crate::conversations::claims::reconcile;
use crate::db::{Core, MIGRATIONS};
use crate::layout::Layout;
use crate::start_with;
use crate::tests::machine;

const MS: i64 = 1_900_000_000_000;

struct Rig {
    _t: tempfile::TempDir,
    core: Core,
    m: std::path::PathBuf,
}

fn rig() -> Rig {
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
    Rig { _t: t, core, m }
}

impl Rig {
    fn row(&mut self, method: &str, p: &Value) -> Value {
        call_at(&mut self.core, method, p, MS).unwrap_or_else(|e| panic!("{method}: {e}"))
    }

    /// An owner turn queued on `conversation`.
    fn plain(&mut self, conversation: &str) -> i64 {
        let q = self.row(
            "hostclaim.enqueue",
            &json!({"conversation": conversation, "agent": "echo", "engine": "claude", "source": "app",
                    "person": "", "prompt": "hi", "revokeSeen": 0}),
        );
        q["turn"].as_i64().unwrap_or_else(|| panic!("{q}"))
    }

    /// A room turn of ann's on `conversation`, at join epoch `epoch`, from a host that speaks the bind protocol.
    fn room_turn(&mut self, conversation: &str, epoch: i64) -> Value {
        self.row(
            "hostclaim.enqueue",
            &json!({"conversation": conversation, "agent": "echo", "engine": "claude", "source": "room",
                    "person": "room-r1", "prompt": "hi", "revokeSeen": 0, "level": "room", "basis": ["ann"],
                    "epochs": {"ann": 0}, "room": "r1", "gen": 4, "joinEpoch": epoch, "author": "ann", "budget": 1,
                    "bind": true}),
        )
    }

    /// `hostclaim.turn`: `rebind` None is an older host (it sends none).
    fn turn(
        &mut self,
        conversation: &str,
        turn: i64,
        person: &str,
        session: &str,
        rebind: Option<bool>,
    ) -> Value {
        let mut ask = json!({"conversation": conversation, "turn": turn, "person": person, "revokeSeen": 0,
            "cwd": "/work", "account": "claude", "sessionId": session, "home": self.m.join("home"),
            "kernel": self.m.join("kernel"),
            "env": {"KITH_MACHINE": self.m, "KITH_AGENTS": self.m.join("agents")}});
        if let Some(r) = rebind {
            ask["rebind"] = json!(r);
        }
        self.row("hostclaim.turn", &ask)
    }

    /// The claim ended, as the host's end does: the conversation takes its next turn.
    fn end(&mut self, claim: &Value) {
        self.core
            .conn()
            .execute(
                "UPDATE claims SET state = 'ended', ended_at = 1 WHERE claim_id = ?1",
                [claim["claimId"].as_i64().unwrap()],
            )
            .unwrap();
    }

    fn bound(&self, conversation: &str) -> Option<String> {
        self.core
            .conn()
            .query_row(
                "SELECT session_id FROM engine_sessions WHERE conversation = ?1 AND account = 'claude'",
                [conversation],
                |r| r.get(0),
            )
            .ok()
    }

    fn count(&self, sql: &str) -> i64 {
        self.core.conn().query_row(sql, [], |r| r.get(0)).unwrap()
    }

    fn turn_state(&self, turn: i64) -> String {
        self.core
            .conn()
            .query_row("SELECT state FROM turns WHERE id = ?1", [turn], |r| {
                r.get(0)
            })
            .unwrap()
    }
}

/// Binds `conversation` to `session`, as a first claim does, and ends the claim.
fn bound_to(r: &mut Rig, conversation: &str, session: &str) {
    let turn = r.plain(conversation);
    let got = r.turn(conversation, turn, "", session, Some(false));
    assert_eq!(got["status"], "claimed", "{got}");
    r.end(&got);
}

/// Each outcome of the bind: a conversation with no session takes the one offered, the same session is accepted, another one
/// is refused with the session the conversation has (`have`), and none of the refusals writes a claim or a row.
#[test]
fn a_bind_inserts_accepts_the_same_session_and_refuses_another_with_have() {
    let mut r = rig();
    let t1 = r.plain("c1");
    let first = r.turn("c1", t1, "", "sa", Some(false));
    assert_eq!(first["status"], "claimed", "{first}");
    assert_eq!(first["session"], "sa", "{first}");
    assert_eq!(
        first["fresh"], true,
        "a new row: the engine starts the session"
    );
    assert_eq!(r.bound("c1").as_deref(), Some("sa"));
    r.end(&first);

    let t2 = r.plain("c1");
    let same = r.turn("c1", t2, "", "sa", Some(false));
    assert_eq!(same["session"], "sa", "{same}");
    assert_eq!(same["fresh"], false, "{same}");
    r.end(&same);

    let t3 = r.plain("c1");
    let other = r.turn("c1", t3, "", "sb", Some(false));
    assert_eq!(other["refused"], "session", "{other}");
    assert_eq!(
        other["have"], "sa",
        "the host loads the conversation's own session: {other}"
    );
    assert_eq!(r.bound("c1").as_deref(), Some("sa"), "nothing was rebound");
    assert_eq!(
        r.count("SELECT count(*) FROM claims WHERE turn = 3"),
        0,
        "the claim went with the refusal"
    );
    assert_eq!(
        r.turn_state(t3),
        "queued",
        "the turn waits for the host's next try"
    );
    // Loading `have` is what the host does next, and that claims.
    let again = r.turn("c1", t3, "", "sa", Some(false));
    assert_eq!(again["status"], "claimed", "{again}");
}

#[test]
fn a_rebind_moves_the_row_only_to_a_session_no_conversation_holds() {
    let mut r = rig();
    bound_to(&mut r, "c1", "sa");
    bound_to(&mut r, "c2", "sx");

    // c2 holds sx: c1 cannot take it, rebind or not, and keeps sa.
    let t = r.plain("c1");
    let held = r.turn("c1", t, "", "sx", Some(true));
    assert_eq!(held["refused"], "session", "{held}");
    assert_eq!(held["have"], "sa", "{held}");
    assert_eq!(r.bound("c1").as_deref(), Some("sa"));
    assert_eq!(r.bound("c2").as_deref(), Some("sx"));

    // A session nobody holds: the rebind moves the row, and sa is free for another conversation after it.
    let moved = r.turn("c1", t, "", "sb", Some(true));
    assert_eq!(moved["status"], "claimed", "{moved}");
    assert_eq!(moved["session"], "sb", "{moved}");
    assert_eq!(moved["fresh"], true, "{moved}");
    assert_eq!(r.bound("c1").as_deref(), Some("sb"));
    assert_eq!(
        r.count("SELECT count(*) FROM engine_sessions WHERE session_id = 'sa'"),
        0,
        "the session it left is nobody's"
    );
    r.end(&moved);
}

#[test]
fn a_session_another_conversation_holds_is_never_bound_to_a_conversation_with_none() {
    let mut r = rig();
    bound_to(&mut r, "c1", "sa");
    for rebind in [false, true] {
        let t = r.plain("c2");
        let got = r.turn("c2", t, "", "sa", Some(rebind));
        assert_eq!(got["refused"], "session", "rebind {rebind}: {got}");
        assert!(
            got["have"].is_null(),
            "the host makes a session of its own: {got}"
        );
        assert_eq!(r.bound("c2"), None);
    }
    assert_eq!(r.bound("c1").as_deref(), Some("sa"));
    assert_eq!(r.count("SELECT count(*) FROM engine_sessions"), 1);
}

/// The wedge, end to end through the rows: a room's epoch conversation is bound to the session its first turn made, the host
/// restarts and loads another one and names it for the conversation. The id it offers is answered the epoch's own, and the
/// turn is refused with the session to load, or rebinds to the new one: either way the room goes on.
#[test]
fn the_epoch_conversation_is_answered_whatever_id_is_offered_and_the_wedge_heals() {
    let mut r = rig();
    let ens = |r: &mut Rig, id: Option<&str>| {
        let mut p = json!({"agent": "echo", "engine": "claude", "room": "r1", "joinEpoch": 1});
        if let Some(id) = id {
            p["conversation"] = json!(id);
        }
        r.row("hostclaim.ensure", &p)
    };
    assert_eq!(ens(&mut r, Some("s1"))["conversation"], "s1");
    let t1 = r.room_turn("s1", 1)["turn"].as_i64().unwrap();
    let first = r.turn("s1", t1, "room-r1", "s1", Some(false));
    assert_eq!(first["session"], "s1", "{first}");
    r.end(&first);

    // A restarted host loaded s2: the epoch's conversation is the one it is told, from either spelling.
    assert_eq!(ens(&mut r, Some("s2"))["conversation"], "s1");
    assert_eq!(ens(&mut r, None)["conversation"], "s1");
    assert_eq!(
        r.count("SELECT count(*) FROM conversations"),
        1,
        "no second conversation for the epoch"
    );
    let t2 = r.room_turn("s1", 1)["turn"].as_i64().unwrap();
    let wedged = r.turn("s1", t2, "room-r1", "s2", Some(false));
    assert_eq!(wedged["refused"], "session", "{wedged}");
    assert_eq!(wedged["have"], "s1", "{wedged}");
    // The host made s2 itself and the load of s1 failed: it rebinds.
    let healed = r.turn("s1", t2, "room-r1", "s2", Some(true));
    assert_eq!(healed["status"], "claimed", "{healed}");
    assert_eq!(healed["session"], "s2", "{healed}");
    assert_eq!(r.bound("s1").as_deref(), Some("s2"));
}

#[test]
fn a_conversation_is_never_named_by_another_conversations_session() {
    let mut r = rig();
    bound_to(&mut r, "c1", "sa");
    let named = |r: &mut Rig, p: Value| r.row("hostclaim.ensure", &p);
    let plain = named(
        &mut r,
        json!({"conversation": "sa", "agent": "echo", "engine": "claude", "bind": true}),
    );
    assert_eq!(plain["refused"], "session", "{plain}");
    let room = named(
        &mut r,
        json!({"conversation": "sa", "agent": "echo", "engine": "claude", "room": "r1", "joinEpoch": 1,
               "bind": true}),
    );
    assert_eq!(room["refused"], "session", "{room}");
    let queued = r.row(
        "hostclaim.enqueue",
        &json!({"conversation": "sa", "agent": "echo", "engine": "claude", "source": "app", "person": "",
                "prompt": "hi", "revokeSeen": 0, "bind": true}),
    );
    assert_eq!(queued["refused"], "session", "{queued}");
    let queued_room = r.room_turn("sa", 1);
    assert_eq!(queued_room["refused"], "session", "{queued_room}");
    assert_eq!(
        r.count("SELECT count(*) FROM conversations WHERE id = 'sa'"),
        0,
        "no conversation was made, and no turn"
    );
    assert_eq!(
        r.count("SELECT count(*) FROM turns WHERE conversation = 'sa'"),
        0
    );
    // The conversation that holds it, by its own id, and a session that is its own name, are fine.
    assert_eq!(
        named(
            &mut r,
            json!({"conversation": "c1", "agent": "echo", "engine": "claude"})
        )["conversation"],
        "c1"
    );
    bound_to(&mut r, "own", "own");
    assert_eq!(
        named(
            &mut r,
            json!({"conversation": "own", "agent": "echo", "engine": "claude"})
        )["conversation"],
        "own"
    );
}

/// A host that sends no `bind` names a conversation by a session another conversation holds, as it always has: today's host
/// binds a pulled schedule turn's row (schedule conversation, its fresh session) under `Keep`, and a reply in that run's
/// thread enqueues the session as its conversation. That turn is queued; only `bind` refuses it.
#[test]
fn an_older_host_that_sends_no_bind_may_name_a_conversation_by_another_ones_session() {
    let mut r = rig();
    let t1 = r.plain("schedule:echo:daily:claude");
    let first = r.turn("schedule:echo:daily:claude", t1, "", "s1", None);
    assert_eq!(first["status"], "claimed", "{first}");
    r.end(&first);
    let reply = |bind: Option<bool>| {
        let mut p = json!({"conversation": "s1", "agent": "echo", "engine": "claude", "source": "app",
                           "person": "", "prompt": "hi", "revokeSeen": 0});
        if let Some(b) = bind {
            p["bind"] = json!(b);
        }
        p
    };
    let refused = r.row("hostclaim.enqueue", &reply(Some(true)));
    assert_eq!(refused["refused"], "session", "{refused}");
    let queued = r.row("hostclaim.enqueue", &reply(None));
    let turn = queued["turn"]
        .as_i64()
        .unwrap_or_else(|| panic!("an older host's enqueue is queued: {queued}"));
    assert_eq!(r.turn_state(turn), "queued");
    let ensured = r.row(
        "hostclaim.ensure",
        &json!({"conversation": "s1", "agent": "echo", "engine": "claude"}),
    );
    assert_eq!(ensured["conversation"], "s1", "{ensured}");
}

/// A host that sends no `rebind` keeps what it always had: the row the account has stays, `sessionId` is only the id for a new
/// row, and the reply says which session that is.
#[test]
fn an_older_host_that_sends_no_rebind_keeps_the_row_it_has() {
    let mut r = rig();
    let t1 = r.plain("c1");
    let first = r.turn("c1", t1, "", "sa", None);
    assert_eq!(first["status"], "claimed", "{first}");
    assert_eq!(first["session"], "sa");
    r.end(&first);
    let t2 = r.plain("c1");
    let again = r.turn("c1", t2, "", "sb", None);
    assert_eq!(
        again["status"], "claimed",
        "the row is kept, not refused: {again}"
    );
    assert_eq!(again["session"], "sa", "{again}");
    assert_eq!(again["fresh"], false);
    assert_eq!(r.bound("c1").as_deref(), Some("sa"));
}

/// A room turn speaks for guests: its conversation binds only to a session nobody holds or the one it already has. Another
/// conversation's session, the owner's included, and an older epoch's, are refused.
#[test]
fn a_room_turn_binds_only_to_a_new_session_or_its_own_epochs() {
    let mut r = rig();
    bound_to(&mut r, "owners", "so");
    let t1 = r.room_turn("e1", 1)["turn"].as_i64().unwrap();
    let theirs = r.turn("e1", t1, "room-r1", "so", Some(true));
    assert_eq!(theirs["refused"], "session", "{theirs}");
    assert_eq!(r.bound("e1"), None);
    let new = r.turn("e1", t1, "room-r1", "s1", Some(false));
    assert_eq!(new["session"], "s1", "{new}");
    r.end(&new);
    // The join starts epoch 2: its conversation may not take the lane's old session s1, which epoch 1's holds.
    let t2 = r.room_turn("e2", 2)["turn"].as_i64().unwrap();
    let stale = r.turn("e2", t2, "room-r1", "s1", Some(true));
    assert_eq!(stale["refused"], "session", "{stale}");
    assert!(stale["have"].is_null(), "{stale}");
    assert_eq!(r.bound("e1").as_deref(), Some("s1"));
    assert_eq!(r.bound("e2"), None);
    let own = r.turn("e2", t2, "room-r1", "s2", Some(false));
    assert_eq!(own["session"], "s2", "{own}");
}

/// The bind is the last step of the claim's transaction: a revoked basis person, a room turn with no basis and a turn that is
/// not waiting refuse first, and nothing is bound for a session the bind would have accepted. R-g refuses a room turn for
/// another epoch's conversation at the enqueue, so no turn exists to claim.
#[test]
fn the_revoke_the_basis_and_the_room_key_are_checked_before_anything_is_bound() {
    let mut r = rig();
    // R-g: epoch 2's turn for epoch 1's conversation is refused when it is queued.
    assert_eq!(
        r.row(
            "hostclaim.ensure",
            &json!({"conversation": "e1", "agent": "echo", "engine": "claude", "room": "r1", "joinEpoch": 1})
        )["conversation"],
        "e1"
    );
    let wrong = r.room_turn("e1", 2);
    assert_eq!(wrong["refused"], "other", "{wrong}");
    assert_eq!(r.count("SELECT count(*) FROM turns"), 0);

    // Revoke: ann is revoked after the turn was queued; the claim is refused and binds nothing.
    let t1 = r.room_turn("e1", 1)["turn"].as_i64().unwrap();
    crate::conversations::claims::revoke_person(&mut r.core, "ann", MS).expect("revoke");
    let revoked = r.turn("e1", t1, "room-r1", "s1", Some(false));
    assert!(
        revoked["refused"] == "revoked" || revoked["refused"] == "notWaiting",
        "{revoked}"
    );
    assert_eq!(r.bound("e1"), None, "no row for a refused claim");
    assert_eq!(r.count("SELECT count(*) FROM engine_sessions"), 0);

    // R-a: a room turn whose basis is gone is never claimed.
    let mut r = rig();
    let t = r.room_turn("e1", 1)["turn"].as_i64().unwrap();
    r.core
        .conn()
        .execute("DELETE FROM turn_people", [])
        .unwrap();
    let got = r.turn("e1", t, "room-r1", "s1", Some(false));
    assert_eq!(got["refused"], "other", "{got}");
    assert!(
        got["why"].as_str().unwrap().contains("has no basis"),
        "{got}"
    );
    assert_eq!(r.bound("e1"), None);
    assert_eq!(r.count("SELECT count(*) FROM claims"), 0);
}

impl Rig {
    /// `hostclaim.turn` with `rebind` and `replaces` as given (any JSON), the call's own error kept.
    fn turn_replacing(
        &mut self,
        conversation: &str,
        turn: i64,
        session: &str,
        rebind: Option<Value>,
        replaces: Option<Value>,
    ) -> crate::error::Result<Value> {
        let mut ask = json!({"conversation": conversation, "turn": turn, "person": "", "revokeSeen": 0,
            "cwd": "/work", "account": "claude", "sessionId": session, "home": self.m.join("home"),
            "kernel": self.m.join("kernel"),
            "env": {"KITH_MACHINE": self.m, "KITH_AGENTS": self.m.join("agents")}});
        if let Some(v) = rebind {
            ask["rebind"] = v;
        }
        if let Some(v) = replaces {
            ask["replaces"] = v;
        }
        call_at(&mut self.core, "hostclaim.turn", &ask, MS)
    }

    /// A wake's turn on `conversation`, as the wake queue makes one (`source` is the core's own record of it).
    fn wake(&mut self, conversation: &str) -> i64 {
        let q = self.row(
            "hostclaim.enqueue",
            &json!({"conversation": conversation, "agent": "echo", "engine": "claude", "source": "wake",
                    "person": "", "prompt": "[kith wake RUN]", "revokeSeen": 0}),
        );
        q["turn"].as_i64().unwrap_or_else(|| panic!("{q}"))
    }
}

/// Each case of `rebind: true` with `replaces`: the session offered is accepted with nothing written, the one named is
/// replaced, another one is refused with the current one, and no row inserts. A session another conversation holds is refused
/// in every case.
#[test]
fn a_rebind_that_names_the_session_it_replaces_is_a_compare_and_set() {
    let mut r = rig();
    let (t, f) = (Some(json!(true)), |s: &str| Some(json!(s)));
    bound_to(&mut r, "c1", "sa");
    bound_to(&mut r, "c2", "sx");

    // Bound to the offered session: accepted, nothing written, whatever it says it replaces.
    let n = r.plain("c1");
    let same = r.turn_replacing("c1", n, "sa", t.clone(), f("sz")).unwrap();
    assert_eq!(same["session"], "sa", "{same}");
    assert_eq!(same["fresh"], false, "{same}");
    r.end(&same);

    // Bound to another session than the one it replaces: refused with the current one, nothing written, no claim.
    let n = r.plain("c1");
    let lost = r.turn_replacing("c1", n, "sb", t.clone(), f("sz")).unwrap();
    assert_eq!(lost["refused"], "session", "{lost}");
    assert_eq!(lost["have"], "sa", "{lost}");
    assert_eq!(r.bound("c1").as_deref(), Some("sa"));
    assert_eq!(r.turn_state(n), "queued");

    // The held-elsewhere check stays: c2 holds sx, so the rebind to it is refused even though c1 holds what it replaces.
    let held = r.turn_replacing("c1", n, "sx", t.clone(), f("sa")).unwrap();
    assert_eq!(held["refused"], "session", "{held}");
    assert_eq!(held["have"], "sa", "{held}");
    assert_eq!(r.bound("c1").as_deref(), Some("sa"));

    // Bound to the session it replaces: rebound.
    let moved = r.turn_replacing("c1", n, "sb", t.clone(), f("sa")).unwrap();
    assert_eq!(moved["status"], "claimed", "{moved}");
    assert_eq!(moved["session"], "sb", "{moved}");
    assert_eq!(moved["fresh"], true, "{moved}");
    assert_eq!(r.bound("c1").as_deref(), Some("sb"));
    r.end(&moved);

    // Nothing bound: inserted, and a session another conversation holds is refused with no `have`.
    let n3 = r.plain("c3");
    let none = r
        .turn_replacing("c3", n3, "sx", t.clone(), f("sa"))
        .unwrap();
    assert_eq!(none["refused"], "session", "{none}");
    assert!(none["have"].is_null(), "{none}");
    let ins = r.turn_replacing("c3", n3, "sc", t, f("sa")).unwrap();
    assert_eq!(ins["status"], "claimed", "{ins}");
    assert_eq!(r.bound("c3").as_deref(), Some("sc"));
}

/// Two lanes of one room share one conversation. Both read the row (sa) and rebind to a session of their own: the first
/// binding stands and the second is told what the conversation holds now, so it loads that session instead.
#[test]
fn two_lanes_rebinding_at_once_cannot_both_win() {
    let mut r = rig();
    bound_to(&mut r, "c1", "sa");
    let (t1, t2) = (r.plain("c1"), r.plain("c1"));
    let t = Some(json!(true));
    let first = r
        .turn_replacing("c1", t1, "s1", t.clone(), Some(json!("sa")))
        .unwrap();
    assert_eq!(first["session"], "s1", "{first}");
    r.end(&first);
    let second = r
        .turn_replacing("c1", t2, "s2", t, Some(json!("sa")))
        .unwrap();
    assert_eq!(second["refused"], "session", "{second}");
    assert_eq!(second["have"], "s1", "{second}");
    assert_eq!(r.bound("c1").as_deref(), Some("s1"), "the first stands");
    assert_eq!(r.turn_state(t2), "queued");
}

/// `replaces` is a string and goes only with `rebind: true`.
#[test]
fn replaces_that_is_not_a_string_or_has_no_rebind_true_is_a_bad_request() {
    let mut r = rig();
    let n = r.plain("c1");
    for (rebind, replaces) in [
        (Some(json!(true)), json!(7)),
        (Some(json!(true)), json!(["sa"])),
        (Some(json!(false)), json!("sa")),
        (None, json!("sa")),
    ] {
        let err = r
            .turn_replacing("c1", n, "sb", rebind.clone(), Some(replaces.clone()))
            .expect_err(&format!("{rebind:?} {replaces}"));
        assert!(matches!(err, crate::error::Error::BadParams(_)), "{err}");
    }
    assert_eq!(r.bound("c1"), None);
    assert_eq!(r.count("SELECT count(*) FROM claims"), 0);
}

/// Without `replaces` an older host's calls answer as they did: `rebind: true` overwrites, `false` refuses, none keeps.
#[test]
fn older_host_calls_without_replaces_are_unchanged() {
    let mut r = rig();
    bound_to(&mut r, "c1", "sa");
    let n = r.plain("c1");
    let no = r
        .turn_replacing("c1", n, "sb", Some(json!(false)), None)
        .unwrap();
    assert_eq!(no["have"], "sa", "{no}");
    let keep = r.turn_replacing("c1", n, "sb", None, None).unwrap();
    assert_eq!(keep["session"], "sa", "{keep}");
    r.end(&keep);
    let n = r.plain("c1");
    let over = r
        .turn_replacing("c1", n, "sb", Some(json!(true)), None)
        .unwrap();
    assert_eq!(over["session"], "sb", "{over}");
    assert_eq!(r.bound("c1").as_deref(), Some("sb"));
}

/// A wake binds nothing and is answered with the session it offered, so it never takes the row the next ordinary message
/// needs (before, the wake's insert took it and that message was refused).
#[test]
fn a_wake_writes_no_row_and_the_next_message_binds_its_own_session() {
    let mut r = rig();
    for rebind in [None, Some(false), Some(true)] {
        let w = r.wake("c1");
        let got = r.turn("c1", w, "", "wake-s", rebind);
        assert_eq!(got["status"], "claimed", "{rebind:?}: {got}");
        assert_eq!(got["session"], "wake-s", "{got}");
        assert_eq!(r.count("SELECT count(*) FROM engine_sessions"), 0);
        r.end(&got);
    }
    let n = r.plain("c1");
    let msg = r.turn("c1", n, "", "own-s", Some(false));
    assert_eq!(msg["status"], "claimed", "{msg}");
    assert_eq!(msg["session"], "own-s", "{msg}");
    assert_eq!(r.bound("c1").as_deref(), Some("own-s"));
    r.end(&msg);

    // A bound conversation keeps its row, and a wake is not refused for it.
    let w = r.wake("c1");
    let got = r.turn("c1", w, "", "wake-s", Some(false));
    assert_eq!(got["session"], "wake-s", "{got}");
    assert_eq!(r.bound("c1").as_deref(), Some("own-s"));
}

/// The rows old wakes wrote were `acp:` conversations holding the wake's session. They stay, hold nothing against another
/// conversation, and do not name a conversation's session.
#[test]
fn an_old_acp_wake_row_blocks_nothing() {
    let mut r = rig();
    r.core
        .conn()
        .execute(
            "INSERT INTO engine_sessions (conversation, account, engine, session_id, pointer, cwd, created_at)
             VALUES ('acp:chat:thread', 'claude', 'claude', 'sold', '', '/work', 0)",
            [],
        )
        .unwrap();
    let n = r.plain("c1");
    let got = r.turn("c1", n, "", "sold", Some(false));
    assert_eq!(got["status"], "claimed", "{got}");
    assert_eq!(r.bound("c1").as_deref(), Some("sold"));
    assert_eq!(
        r.bound("acp:chat:thread").as_deref(),
        Some("sold"),
        "no row was deleted"
    );
    // An ordinary conversation's row still holds its session against another.
    let n2 = r.plain("c2");
    let held = r.turn("c2", n2, "", "sold", Some(false));
    assert_eq!(held["refused"], "session", "{held}");
}
