//! The follow-up call gate: the 15 minute rule of a call, who rings, and how a follow-up run is found. The host holds no
//! quiet hours or notification caps any more.

#![allow(clippy::unwrap_used)]

use super::*;

/// 2027-01-15 00:00 UTC.
const DAY0: i64 = 1_800_000_000_000 - 1_800_000_000_000 % (24 * HOUR);

fn at(day: i64, hour: i64, min: i64) -> i64 {
    DAY0 + day * 24 * HOUR + hour * HOUR + min * MIN
}

fn store() -> Store {
    Store::open(std::path::Path::new(":memory:")).unwrap()
}

fn row(id: &str, owner_requested: bool, topic: Option<&str>) -> FollowUp {
    FollowUp {
        id: id.into(),
        agent: "house".into(),
        key: id.into(),
        job_id: format!("fu-{id}"),
        trigger_json: "{}".into(),
        task_hash: "h".into(),
        state: "set".into(),
        set_by_kind: if owner_requested { "owner_app" } else { "agent" }.into(),
        set_by_run: None,
        owner_requested,
        urgent: false,
        reason: "look again".into(),
        topic: topic.map(str::to_owned),
        source_chat: None,
        source_thread: None,
        source_entry: None,
        source_excerpt: None,
        at_ms: at(0, 15, 0),
        expires_at: at(1, 0, 0),
        until_card: None,
        created_at: at(0, 9, 0),
        set_at: Some(at(0, 9, 0)),
        ended_at: None,
        ended_kind: None,
        ended_why: None,
        reply_chat: None,
        reply_entry: None,
    }
}

#[test]
fn a_call_rings_only_when_due_in_the_hour_and_the_post_went_unseen_for_a_quarter_hour() {
    let now = at(0, 12, 0);
    assert!(call_may(Some(now + HOUR), Some(15 * MIN), now));
    assert!(!call_may(Some(now + HOUR), Some(15 * MIN - 1), now), "seen, or not yet 15 min");
    assert!(!call_may(Some(now + HOUR + 1), Some(30 * MIN), now), "due later than the hour");
    assert!(!call_may(None, Some(30 * MIN), now));
    assert!(!call_may(Some(now), None, now), "no seen state known: it does not ring");
}

#[test]
fn a_follow_up_run_is_found_by_its_session_even_after_its_row_ended() {
    let s = store();
    let r = row("a", false, Some("t"));
    s.fu_insert(&r).unwrap();
    let session = "run:o:schedule:house:fu-a:claude";
    assert_eq!(origin_of(&s, "house", session).unwrap().id, "a");
    s.fu_end("a", "fired", "ran", at(0, 15, 1)).unwrap();
    assert_eq!(origin_of(&s, "house", session).unwrap().id, "a", "the stored origin");
    assert!(origin_of(&s, "money", session).is_none(), "another agent's run is not it");
    assert!(origin_of(&s, "house", "run:o:schedule:house:daily:claude").is_none(), "a plain job");
    assert!(origin_of(&s, "house", "run:o:acp:chat:").is_none());
}

#[test]
fn a_call_is_held_for_the_agents_own_unless_urgent_and_the_owners_always_rings() {
    let s = store();
    for (id, owner) in [("a", false), ("o", true)] {
        s.fu_insert(&row(id, owner, Some("t"))).unwrap();
    }
    let (own, asked) = ("run:o:schedule:house:fu-a:claude", "run:o:schedule:house:fu-o:claude");
    assert!(quiet_call(&s, "house", own, at(0, 15, 0)).unwrap().contains("Feed"));
    let urgent = FollowUp { urgent: true, at_ms: at(0, 15, 30), ..row("u", false, Some("t")) };
    s.fu_insert(&urgent).unwrap();
    let urgent_run = "run:o:schedule:house:fu-u:claude";
    assert_eq!(quiet_call(&s, "house", urgent_run, at(0, 15, 0)), None, "urgent and due within the hour rings");
    assert_eq!(quiet_call(&s, "house", urgent_run, at(0, 23, 0)), None, "no quiet hours: urgent still rings at night");
    assert!(quiet_call(&s, "house", urgent_run, at(0, 14, 0)).is_some(), "urgent but due later than the hour");
    assert_eq!(quiet_call(&s, "house", asked, at(0, 15, 0)), None, "the owner asked: rings as today");
    assert_eq!(quiet_call(&s, "house", asked, at(0, 23, 30)), None, "the owner asked: rings at night too");
    assert_eq!(quiet_call(&s, "house", "run:o:acp:x:", at(0, 15, 0)), None, "not a follow-up's call");
}
