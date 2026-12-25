//! Switching a person's routines off (or any other loss of the right) also ends what their scheduled runs asked other
//! agents for (`asks/scheduled.rs`), and nothing their app chat asked for.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::json;

use super::routines::{claim, claim_state, conversation, job, on, switch, turn_state};
use super::writes::Rig;
use crate::asks::{self, LedgerOpen, Open};
use crate::authority::revoke::Life;

/// An ask `id` opened by a run of `sam` on `house` that came in `via`, from `session`; `parent` the ask it answers.
fn ask(
    rig: &mut Rig,
    id: &str,
    via: &str,
    session: &str,
    parent: Option<&str>,
    mode: &str,
) -> Result<(), String> {
    ask_as(rig, "sam", id, [via, session], parent, mode)
}

/// [`ask`] by a run that knows its person as `person`.
fn ask_as(
    rig: &mut Rig,
    person: &str,
    id: &str,
    [via, session]: [&str; 2],
    parent: Option<&str>,
    mode: &str,
) -> Result<(), String> {
    let machine = Life::beside(&rig.c).machine;
    let env = |k: &str| {
        match k {
            "KITH_AGENT" => Some("house"),
            "KITH_PERSON" => Some(person),
            "KITH_VIA" => Some(via),
            "CLAUDE_CODE_SESSION_ID" => Some(session),
            "KITH_ASK_ID" => parent,
            _ => None,
        }
        .map(str::to_owned)
    };
    let conversation = (mode == "bg").then(|| format!("conv-{id}"));
    let open = Open {
        id,
        asked: "garden",
        crossing: false,
        brief: None,
        pid: None,
        conversation: conversation.as_deref(),
        claim_id: None,
        ledger: Some(LedgerOpen {
            mode,
            task: Some("look"),
            cli_pid: None,
            cli_start: None,
            engine: None,
            peer: None,
            cont: None,
            opts: None,
            origin: None,
        }),
    };
    asks::open(&mut rig.core, &machine, &env, &open, false, 1)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn state(rig: &Rig, id: &str) -> (String, bool) {
    let a = asks::get(rig.core.conn(), id).unwrap().unwrap();
    (a.state.clone(), a.ended_ms.is_some())
}

/// The turn of a `--bg` ask.
fn helper_turn(rig: &Rig, id: &str) -> i64 {
    asks::get(rig.core.conn(), id)
        .unwrap()
        .unwrap()
        .turn
        .unwrap()
}

#[test]
fn a_stop_ends_the_helpers_of_scheduled_runs_and_only_those() {
    let mut rig = on();
    // The scheduled run is over: nothing of it but its asks and their helpers is left.
    job(&rig, "schedule:house:news:claude", "house", "sam", "done");
    ask(&mut rig, "fg1", "schedule", "run-1", None, "fg").unwrap();
    ask(&mut rig, "bg1", "schedule", "run-1", None, "bg").unwrap();
    // Nested: by parent, and (no ask id handed to a person's helper) by the helper's session.
    ask(&mut rig, "bg2", "ask", "helper-s", Some("bg1"), "bg").unwrap();
    ask(&mut rig, "bg3", "ask", "conv-bg1", None, "bg").unwrap();
    // The same person's app chat.
    ask(&mut rig, "app", "serve", "app-session", None, "bg").unwrap();
    let running = helper_turn(&rig, "bg1");
    let c = claim(&rig, running, "running", Some(41), None);
    rig.core
        .conn()
        .execute("UPDATE asks SET claim_id = ?1 WHERE id = 'bg1'", [c])
        .unwrap();

    switch(&mut rig, "house", "sam", false).unwrap();

    for id in ["fg1", "bg1", "bg2", "bg3"] {
        assert_eq!(state(&rig, id), ("stopped".to_owned(), true), "{id}");
    }
    for id in ["bg2", "bg3"] {
        assert_eq!(turn_state(&rig, helper_turn(&rig, id)), "cancelled", "{id}");
    }
    assert_eq!(turn_state(&rig, running), "cancelled");
    let (claim_is, why) = claim_state(&rig, c);
    assert_eq!(claim_is, "ending");
    // A reason the kill re-send signals until the process is gone.
    assert!(!["done", "exit", "out_of_usage"].contains(&why.unwrap().as_str()));
    assert_eq!(state(&rig, "app"), ("open".to_owned(), false));
    assert_eq!(turn_state(&rig, helper_turn(&rig, "app")), "queued");
}

#[test]
fn a_stopped_run_that_is_not_gone_yet_asks_for_nothing_more() {
    let mut rig = on();
    conversation(&rig, "schedule:house:news:claude", "house");
    let t = super::routines::turn(
        &rig,
        "schedule:house:news:claude",
        "sam",
        "schedule",
        "running",
    );
    claim(&rig, t, "running", Some(42), None);
    switch(&mut rig, "house", "sam", false).unwrap();
    let e = ask(&mut rig, "late", "schedule", "run-2", None, "bg").unwrap_err();
    assert!(e.contains("was stopped"), "{e}");
    ask(&mut rig, "chat", "serve", "app-session", None, "bg").unwrap();
}

#[test]
fn a_rename_between_the_fire_and_the_stop_hides_nothing() {
    let mut rig = on();
    let name = "schedule:house:news:claude";
    conversation(&rig, name, "house");
    let t = super::routines::turn(&rig, name, "sam", "schedule", "running");
    claim(&rig, t, "running", Some(43), None);
    ask(&mut rig, "before", "schedule", "run-3", None, "bg").unwrap();
    rig.call("people.renamePerson", &json!({"id": "sam", "to": "sammy"}))
        .unwrap();
    switch(&mut rig, "house", "sammy", false).unwrap();
    assert_eq!(state(&rig, "before"), ("stopped".to_owned(), true));
    // The run still calls itself by the id it was started with.
    for person in ["sam", "sammy"] {
        let e = ask_as(&mut rig, person, "late", ["schedule", "run-3"], None, "bg").unwrap_err();
        assert!(e.contains("was stopped"), "{person}: {e}");
    }
}
