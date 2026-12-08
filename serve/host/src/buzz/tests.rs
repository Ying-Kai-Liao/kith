//! The notification gate: quiet hours across midnight, due before 09:00, the topic and agent caps, the owner's bypass, the
//! 15 minute rule of a call, and what a row records. Time is UTC here, so the tests do not depend on the machine's zone.

#![allow(clippy::unwrap_used)]

use super::*;
use chrono::Utc;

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

fn judge(s: &Store, r: &FollowUp, topic: Option<&str>, due: Option<i64>, now: i64) -> Verdict {
    may_in(&Utc, s, &Rules::default(), Some(r), &r.agent, topic, due, now)
}

#[test]
fn quiet_hours_cross_midnight_and_hold_to_seven() {
    let (s, r) = (store(), row("a", false, None));
    assert_eq!(judge(&s, &r, None, None, at(0, 21, 59)), Verdict::Allow);
    assert_eq!(judge(&s, &r, None, None, at(0, 22, 0)), Verdict::Quiet { until: at(1, 7, 0) });
    assert_eq!(judge(&s, &r, None, None, at(0, 23, 30)), Verdict::Quiet { until: at(1, 7, 0) });
    assert_eq!(
        judge(&s, &r, None, None, at(1, 3, 0)),
        Verdict::Quiet { until: at(1, 7, 0) },
        "after midnight: the same morning"
    );
    assert_eq!(judge(&s, &r, None, None, at(1, 6, 59)), Verdict::Quiet { until: at(1, 7, 0) });
    assert_eq!(judge(&s, &r, None, None, at(1, 7, 0)), Verdict::Allow);
}

#[test]
fn a_held_buzz_is_not_counted() {
    let (s, r) = (store(), row("a", false, Some("t")));
    for _ in 0..5 {
        assert!(matches!(judge(&s, &r, Some("t"), None, at(0, 23, 0)), Verdict::Quiet { .. }));
    }
    assert_eq!(judge(&s, &r, Some("t"), None, at(1, 8, 0)), Verdict::Allow);
    assert_eq!(judge(&s, &r, Some("t"), None, at(1, 8, 1)), Verdict::Allow, "only two of the topic were sent");
}

#[test]
fn due_before_nine_is_worth_waking_quiet_hours() {
    let (s, r) = (store(), row("a", false, None));
    assert_eq!(judge(&s, &r, None, Some(at(1, 8, 30)), at(0, 23, 0)), Verdict::Allow);
    assert!(
        matches!(judge(&s, &r, None, Some(at(1, 9, 0)), at(0, 23, 0)), Verdict::Quiet { .. }),
        "09:00 is not before 09:00"
    );
    assert!(matches!(judge(&s, &r, None, Some(at(1, 14, 0)), at(0, 23, 0)), Verdict::Quiet { .. }));
}

#[test]
fn a_topic_notifies_twice_a_day_and_anything_due_soon_on_top() {
    let (s, r) = (store(), row("a", false, Some("backup")));
    let now = at(0, 10, 0);
    assert_eq!(judge(&s, &r, Some("backup"), None, now), Verdict::Allow);
    assert_eq!(judge(&s, &r, Some("backup"), None, now), Verdict::Allow);
    assert_eq!(judge(&s, &r, Some("backup"), None, now), Verdict::Capped { count: 2 });
    assert_eq!(judge(&s, &r, Some("backup"), Some(now + 3 * HOUR), now), Verdict::Allow, "due within 3 h");
    assert_eq!(judge(&s, &r, Some("backup"), Some(now + 3 * HOUR + MIN), now), Verdict::Capped { count: 3 });
    assert_eq!(judge(&s, &r, Some("mail"), None, now), Verdict::Allow, "another topic has its own two");
    assert_eq!(judge(&s, &r, Some("backup"), None, at(1, 10, 0)), Verdict::Allow, "the next day starts empty");
}

#[test]
fn an_agent_has_no_daily_notification_cap() {
    let (s, r) = (store(), row("a", false, None));
    let now = at(0, 12, 0);
    for _ in 0..20 {
        assert_eq!(judge(&s, &r, None, None, now), Verdict::Allow);
    }
}

#[test]
fn what_the_owner_asked_for_always_notifies_and_is_not_counted() {
    let s = store();
    let asked = row("o", true, Some("t"));
    for _ in 0..6 {
        assert_eq!(judge(&s, &asked, Some("t"), None, at(0, 23, 30)), Verdict::Allow);
    }
    let own = row("a", false, Some("t"));
    assert_eq!(
        judge(&s, &own, Some("t"), None, at(0, 12, 0)),
        Verdict::Allow,
        "the owner's did not use up the agent's"
    );
    assert_eq!(
        may_in(&Utc, &s, &Rules::default(), None, "house", Some("t"), None, at(0, 23, 30)),
        Verdict::Allow,
        "no follow-up: not gated"
    );
}

#[test]
fn the_rules_come_from_kv_with_defaults_in_code() {
    let s = store();
    assert_eq!(Rules::load(&s), Rules::default());
    s.kv_set(RULES_KEY, r#"{"topicCap": 1, "quietStart": 23}"#).unwrap();
    let rules = Rules::load(&s);
    assert_eq!((rules.topic_cap, rules.quiet_start, rules.early_before, rules.quiet_end), (1, 23, 9, 7));
    s.kv_set(RULES_KEY, r#"{"agentCap": 4, "topicCap": 3}"#).unwrap();
    assert_eq!(Rules::load(&s).topic_cap, 3, "an old stored agentCap is ignored");
    s.kv_set(RULES_KEY, "not json").unwrap();
    assert_eq!(Rules::load(&s), Rules::default());
    let r = row("a", false, Some("t"));
    s.kv_set(RULES_KEY, r#"{"topicCap": 1}"#).unwrap();
    let rules = Rules::load(&s);
    assert_eq!(may_in(&Utc, &s, &rules, Some(&r), "house", Some("t"), None, at(0, 12, 0)), Verdict::Allow);
    assert_eq!(
        may_in(&Utc, &s, &rules, Some(&r), "house", Some("t"), None, at(0, 12, 0)),
        Verdict::Capped { count: 1 }
    );
}

#[test]
fn two_at_once_cannot_both_slip_under_a_cap() {
    let s = std::sync::Arc::new(store());
    let r = row("a", false, Some("t"));
    let allowed: u32 = (0..8)
        .map(|_| {
            let (s, r) = (s.clone(), r.clone());
            std::thread::spawn(move || u32::from(judge(&s, &r, Some("t"), None, at(0, 12, 0)) == Verdict::Allow))
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|h| h.join().unwrap())
        .sum();
    assert_eq!(allowed, 2);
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
fn a_post_records_its_outcome_on_the_row_and_a_call_is_held_for_the_agents_own() {
    let s = store();
    for (id, owner) in [("a", false), ("o", true)] {
        s.fu_insert(&row(id, owner, Some("t"))).unwrap();
    }
    let (own, asked) = ("run:o:schedule:house:fu-a:claude", "run:o:schedule:house:fu-o:claude");
    assert_eq!(on_post(&s, "house", "run:o:acp:x:", None, at(0, 12, 0)), None, "not a follow-up: not gated");
    assert_eq!(outcome(&s, "a"), None, "nothing before a post");
    // The wall clock decides here (`on_post` is the host's local time): only the shape is checked.
    assert!(on_post(&s, "house", own, None, crate::store::now_ms()).is_some());
    let kind = outcome(&s, "a").unwrap()["kind"].as_str().unwrap().to_owned();
    assert!(["sent", "held"].contains(&kind.as_str()), "{kind}");
    assert_eq!(on_post(&s, "house", asked, None, crate::store::now_ms()), Some(Verdict::Allow));
    assert_eq!(outcome(&s, "o").unwrap(), json!({"kind": "sent"}));

    assert!(quiet_call(&s, "house", own, at(0, 15, 0)).unwrap().contains("Feed"));
    let urgent = FollowUp { urgent: true, at_ms: at(0, 15, 30), ..row("u", false, Some("t")) };
    s.fu_insert(&urgent).unwrap();
    let urgent_run = "run:o:schedule:house:fu-u:claude";
    assert_eq!(quiet_call(&s, "house", urgent_run, at(0, 15, 0)), None, "urgent and due within the hour rings");
    assert!(quiet_call(&s, "house", urgent_run, at(0, 14, 0)).is_some(), "urgent but due later than the hour");
    assert_eq!(quiet_call(&s, "house", asked, at(0, 15, 0)), None, "the owner asked: rings as today");
    assert_eq!(quiet_call(&s, "house", "run:o:acp:x:", at(0, 15, 0)), None, "not a follow-up's call");
}

#[test]
fn outcomes_are_what_the_listing_carries() {
    assert_eq!(Verdict::Allow.outcome(), json!({"kind": "sent"}));
    assert_eq!(Verdict::Quiet { until: 7 }.outcome(), json!({"kind": "held", "until": 7}));
    assert_eq!(Verdict::Capped { count: 4 }.outcome(), json!({"kind": "silent", "countToday": 4}));
}
