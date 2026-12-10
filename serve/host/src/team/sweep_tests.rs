//! The sweep (T6): lost, rekick, quiet and its compare-and-set, stuck, adopt, G4, paused and a member who left. The asks are
//! `FakeAsks`; the store and the hub are real (in memory). A "restart" forgets the in-memory kicks (`forget_kick`), the one
//! thing a restart takes from the sweep.

#![allow(clippy::unwrap_used)]

use super::asks::Asks;
use super::deliver::tests_seen;
use super::sweep::{CHURN_MAX, Policy, forget_kick, kai_line, pass};
use super::tests::{FakeAsks, ROOM, call, hand, hub, open};
use super::verbs::{Verb, stop_goal};
use crate::hub::Hub;
use crate::store::{EntryKind, Lane, Snapshot, TeamGoal, TeamItem};
use kith_wire::kernel::{Delegation, DelegationState};
use serde_json::json;
use std::sync::Arc;

/// Nothing waits: a pass acts on what it finds.
const NOW: Policy = Policy { quiet_after: 0, rekick_gap: 0, lost_after: 0 };

async fn pass_with(hub: &Arc<Hub>, asks: &Arc<FakeAsks>, goal: &str, seen: Snapshot, slow: bool) {
    let rows = Arc::new(asks.list().unwrap());
    pass(hub, asks.clone(), rows, goal, seen, &NOW, slow).await;
}

/// A round as the timer makes it: the snapshot is read just before the pass.
async fn round(hub: &Arc<Hub>, asks: &Arc<FakeAsks>, goal: &str) {
    let seen = hub.store.team_snapshot(&hub.store.team_goal(goal).unwrap());
    pass_with(hub, asks, goal, seen, false).await;
}

fn goal_of(hub: &Hub, goal: &str) -> TeamGoal {
    hub.store.team_goal(goal).unwrap()
}

fn causes(hub: &Hub, goal: &TeamGoal) -> Vec<String> {
    hub.store
        .thread(ROOM, &goal.thread, 100)
        .unwrap()
        .into_iter()
        .filter_map(|e| e.data["team"]["cause"].as_str().map(str::to_owned))
        .filter(|c| c.starts_with("quiet") || c == "stuck")
        .collect()
}

fn kai_writes(hub: &Hub, goal: &TeamGoal, text: &str) -> String {
    hub.add_entry(&Lane::in_thread(ROOM, &goal.thread), EntryKind::User, 3, &json!({"text": text})).unwrap().id
}

/// The lead's turn started: what the thread holds is seen.
fn lead_turn_starts(hub: &Hub, goal: &str) {
    hub.store.team_lead_seen(goal).unwrap();
    forget_kick(goal);
}

#[tokio::test]
async fn an_open_ask_whose_run_is_gone_is_ended_and_delivered_as_lost() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    call(&hub, &asks, &lead, hand("coder", "one")).await;
    call(&hub, &asks, &lead, hand("designer", "two")).await;
    call(&hub, &asks, &lead, hand("coder", "three")).await;
    {
        let mut rows = asks.rows.lock().unwrap();
        rows[0].pid = Some(4001); // gone
        rows[1].pid = Some(4002); // running
        rows[2].pid = Some(4003); // gone, but parked on a card: its process is meant to be gone
        rows[2].parked = Some(true);
        rows.iter_mut().for_each(|r| r.pid_ms = Some(1));
    }
    *asks.dead.lock().unwrap() = vec![4001, 4003];
    round(&hub, &asks, &goal.id).await;
    assert_eq!(*asks.ended.lock().unwrap(), ["ask1"], "only the run that is gone is ended");
    // Hands in one ms share `created_at` and then sort by their random ids: an item is found by its ask, not its place.
    let items = hub.store.team_items(&goal.id).unwrap();
    let done = |ask: &str| hub.store.team_ask_done(&items.iter().find(|i| i.asks == [ask]).unwrap().id, ask);
    assert!(done("ask1"));
    assert!(!done("ask2") && !done("ask3"));
    let told = hub.store.thread(ROOM, &goal.thread, 50).unwrap();
    let lost = told.iter().find(|e| e.data["team"]["cause"] == "lost").expect("the lead is told");
    assert!(lost.data["text"].as_str().unwrap().contains("coder lost Fix login"), "{}", lost.data);
    assert_eq!(tests_seen::kicks(&goal.id).len(), 1);
}

#[test]
fn a_reused_pid_is_not_the_run_and_a_run_that_began_before_its_record_is() {
    use super::asks::process_alive;
    let (pid, now) = (i64::from(std::process::id()), crate::store::now_ms());
    assert!(process_alive(pid, now), "this process began before the record was noted");
    // Only an `e<ms>` start stamp (macOS, Windows) can be compared with the record's time; a Linux `b...` stamp reads as alive.
    #[cfg(not(target_os = "linux"))]
    assert!(!process_alive(pid, 1), "a pid that began after the record was noted is a reused one");
    assert!(!process_alive(i64::from(i32::MAX), now), "no such process");
}

#[tokio::test]
async fn a_young_record_is_not_lost_yet() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    call(&hub, &asks, &lead, hand("coder", "one")).await;
    {
        let mut rows = asks.rows.lock().unwrap();
        rows[0].pid = Some(4001);
        rows[0].started_ms = crate::store::now_ms();
    }
    *asks.dead.lock().unwrap() = vec![4001];
    let seen = hub.store.team_snapshot(&goal_of(&hub, &goal.id));
    let rows = Arc::new(asks.list().unwrap());
    let patient = Policy { lost_after: 60_000, ..NOW };
    pass(&hub, asks.clone(), rows, &goal.id, seen, &patient, false).await;
    assert!(asks.ended.lock().unwrap().is_empty(), "a --bg run notes the launcher's pid until it claims its own");
}

#[tokio::test]
async fn the_lead_is_kicked_again_for_a_notice_or_a_line_it_has_not_seen_even_after_a_restart() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    call(&hub, &asks, &lead, hand("coder", "one")).await;
    asks.settle("ask1", DelegationState::Answered, "done\nPR #1");
    round(&hub, &asks, &goal.id).await;
    assert_eq!(tests_seen::kicks(&goal.id).len(), 1, "the delivery's own kick");

    // The host restarted before the lead's turn began: the in-memory kick is gone, the notice is not.
    forget_kick(&goal.id);
    round(&hub, &asks, &goal.id).await;
    assert_eq!(tests_seen::kicks(&goal.id).len(), 2, "an unseen notice on an idle lane kicks again");
    assert!(tests_seen::kicks(&goal.id)[1][0].1.contains("coder finished Fix login"));

    lead_turn_starts(&hub, &goal.id);
    hub.store.team_goal_waiting(&goal.id, true, 0, 1).unwrap(); // (a goal that waits on Kai is not woken: only the rekick is under test)
    round(&hub, &asks, &goal.id).await;
    assert_eq!(tests_seen::kicks(&goal.id).len(), 2, "a lead turn that started after it has seen it");

    // Kai's line, with the kick lost: his message is not left unanswered for good.
    kai_writes(&hub, &goal_of(&hub, &goal.id), "any news?");
    round(&hub, &asks, &goal.id).await;
    let kicks = tests_seen::kicks(&goal.id);
    assert_eq!(kicks.len(), 3);
    assert!(kicks[2][0].1.contains("Kai wrote in this thread: any news?"), "{:?}", kicks[2]);

    // Not while the lane is busy: an open room conversation is a turn in progress.
    lead_turn_starts(&hub, &goal.id);
    kai_writes(&hub, &goal_of(&hub, &goal.id), "and?");
    hub.store.open_conversation(&Lane::in_thread(ROOM, &goal.thread), 3, "owner").unwrap();
    round(&hub, &asks, &goal.id).await;
    assert_eq!(tests_seen::kicks(&goal.id).len(), 3, "its own turn answers him");
}

#[tokio::test]
async fn a_quiet_goal_is_woken_twice_then_turns_stuck_and_hears_no_more() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, _lead) = open(&hub, &asks).await;
    round(&hub, &asks, &goal.id).await;
    let g = goal_of(&hub, &goal.id);
    assert_eq!(g.quiet_n, 1);
    assert_eq!(causes(&hub, &g), ["quiet:1"]);
    let wake = hub.store.thread(ROOM, &goal.thread, 50).unwrap().pop().unwrap();
    assert_eq!(wake.data["text"], super::sweep::QUIET_TEXT);
    assert_eq!(hub.store.origin_gen(&wake.id), None, "no person is ever shown it");
    assert_eq!(tests_seen::kicks(&goal.id).len(), 1);

    // The lead has not started a turn: the wake is unseen, so the goal is not quiet again, and the rekick tells it again.
    forget_kick(&goal.id);
    round(&hub, &asks, &goal.id).await;
    assert_eq!(goal_of(&hub, &goal.id).quiet_n, 1, "one wake per quiet stretch of the lead's");
    assert_eq!(tests_seen::kicks(&goal.id).len(), 2);

    lead_turn_starts(&hub, &goal.id);
    round(&hub, &asks, &goal.id).await;
    assert_eq!(goal_of(&hub, &goal.id).quiet_n, 2);
    assert_eq!(tests_seen::kicks(&goal.id).len(), 3);

    lead_turn_starts(&hub, &goal.id);
    round(&hub, &asks, &goal.id).await;
    let g = goal_of(&hub, &goal.id);
    assert_eq!(g.state, "stuck", "G1: the third quiet moment is the end of it");
    assert_eq!(g.stuck_reason, None);
    assert_eq!(causes(&hub, &g), ["quiet:1", "quiet:2", "stuck"]);
    let kicks = tests_seen::kicks(&goal.id).len();

    for _ in 0..3 {
        forget_kick(&goal.id);
        round(&hub, &asks, &goal.id).await;
    }
    assert_eq!(causes(&hub, &goal_of(&hub, &goal.id)), ["quiet:1", "quiet:2", "stuck"], "no third wake");
    assert_eq!(tests_seen::kicks(&goal.id).len(), kicks, "and the stuck notice is not told to the lead again");
}

#[tokio::test]
async fn a_pass_that_read_a_quiet_goal_commits_nothing_after_anything_moved() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    let stale = hub.store.team_snapshot(&goal_of(&hub, &goal.id));

    // Kai writes between the read and the commit (the lead has seen it: only the compare-and-set can tell).
    kai_writes(&hub, &goal_of(&hub, &goal.id), "wait");
    lead_turn_starts(&hub, &goal.id);
    pass_with(&hub, &asks, &goal.id, stale, false).await;
    assert!(causes(&hub, &goal_of(&hub, &goal.id)).is_empty(), "the thread moved");

    // The lead hands an item (progress) between the read and the commit.
    let stale = hub.store.team_snapshot(&goal_of(&hub, &goal.id));
    call(&hub, &asks, &lead, hand("coder", "one")).await;
    asks.settle("ask1", DelegationState::Answered, "done");
    {
        let mut rows = asks.rows.lock().unwrap();
        rows[0].state = DelegationState::Open;
    }
    pass_with(&hub, &asks, &goal.id, stale, false).await;
    assert!(causes(&hub, &goal_of(&hub, &goal.id)).is_empty(), "progress moved, and an item is working");

    // Stop between the read and the commit (F1): the dropped goal is not turned stuck or woken.
    let stale = hub.store.team_snapshot(&goal_of(&hub, &goal.id));
    stop_goal(&hub, asks.as_ref(), &goal.id).unwrap();
    pass_with(&hub, &asks, &goal.id, stale, false).await;
    let g = goal_of(&hub, &goal.id);
    assert_eq!((g.state.as_str(), g.quiet_n), ("dropped", 0));
}

#[tokio::test]
async fn a_person_joining_between_the_read_and_the_wake_gets_no_wake_and_the_goal_pauses() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, _lead) = open(&hub, &asks).await;
    let stale = hub.store.team_snapshot(&goal_of(&hub, &goal.id));
    hub.store.join_room_person(ROOM, "sam", &json!({"text": "Sam joined", "notice": "personJoined"})).unwrap();
    pass_with(&hub, &asks, &goal.id, stale, false).await;
    let g = goal_of(&hub, &goal.id);
    assert_eq!(g.state, "paused");
    assert!(causes(&hub, &g).is_empty() && tests_seen::kicks(&goal.id).is_empty());
}

#[tokio::test]
async fn kais_line_clears_the_wait_and_opens_a_stuck_goal_again() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    // A goal that waits on Kai is never quiet.
    let asked = call(&hub, &asks, &lead, Verb::AskKai { question: "which provider?".into() }).await;
    assert_eq!(asked["ok"], true, "{asked}");
    lead_turn_starts(&hub, &goal.id);
    round(&hub, &asks, &goal.id).await;
    assert!(causes(&hub, &goal_of(&hub, &goal.id)).is_empty(), "waiting on Kai is not quiet");
    let before = goal_of(&hub, &goal.id);
    assert!(before.waiting_on_kai);

    kai_writes(&hub, &before, "Auth0");
    kai_line(&hub, ROOM, &goal.thread).await;
    let after = goal_of(&hub, &goal.id);
    assert!(!after.waiting_on_kai);
    assert!(after.progress_seq > before.progress_seq && after.quiet_n == 0);

    // Stuck, then Kai writes.
    for _ in 0..3 {
        lead_turn_starts(&hub, &goal.id);
        round(&hub, &asks, &goal.id).await;
    }
    assert_eq!(goal_of(&hub, &goal.id).state, "stuck");
    kai_line(&hub, ROOM, &goal.thread).await;
    let g = goal_of(&hub, &goal.id);
    assert_eq!((g.state.as_str(), g.quiet_n), ("open", 0));
}

#[tokio::test]
async fn a_result_arriving_on_a_stuck_goal_opens_it_again() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    call(&hub, &asks, &lead, hand("coder", "one")).await;
    let g = goal_of(&hub, &goal.id);
    let stuck = hub.store.team_goal_stuck(&g, hub.store.team_snapshot(&g), None, &stuck_wake(&hub, &g), 5);
    assert!(stuck.unwrap().is_some());
    assert_eq!(goal_of(&hub, &goal.id).state, "stuck");
    asks.settle("ask1", DelegationState::Answered, "done");
    round(&hub, &asks, &goal.id).await;
    assert_eq!(goal_of(&hub, &goal.id).state, "open");
}

fn stuck_wake<'a>(hub: &Hub, g: &'a TeamGoal) -> crate::store::Wake<'a> {
    let _ = hub;
    let lane: &'static Lane = Box::leak(Box::new(Lane::in_thread(&g.room, &g.thread)));
    let data: &'static serde_json::Value =
        Box::leak(Box::new(json!({"text": "Stuck", "team": {"goal": g.id, "cause": "stuck"}})));
    crate::store::Wake { id: format!("team-{}-forced", g.id), lane, topic: None, data }
}

#[tokio::test]
async fn an_open_ask_named_for_an_item_without_a_row_gets_its_row() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    // The crash between `kith ask --bg` and the row: an open ask by name, nothing in the store.
    asks.rows.lock().unwrap().push(Delegation {
        id: "bg-lost".into(),
        agent: "coder".into(),
        name: Some(format!("team-{}-iabc12345", goal.id)),
        brief: Some("You are handed one item of the team goal \"Login flow\".\nItem: Fix login\n\nDo it.".into()),
        state: DelegationState::Open,
        ..Delegation::default()
    });
    round(&hub, &asks, &goal.id).await;
    assert!(hub.store.team_item("iabc12345").is_none(), "adopt is a slow step: not every pass");
    let seen = hub.store.team_snapshot(&goal_of(&hub, &goal.id));
    pass_with(&hub, &asks, &goal.id, seen, true).await;
    let item = hub.store.team_item("iabc12345").expect("adopted");
    assert_eq!(
        (item.member.as_str(), item.title.as_str(), item.asks.as_slice()),
        ("coder", "Fix login", ["bg-lost".to_owned()].as_slice())
    );

    // An ask of an item that exists but does not list it (`more` cut short) is added to it; a second pass adds nothing.
    let r = call(&hub, &asks, &lead, hand("designer", "two")).await;
    let known = r["item"]["id"].as_str().unwrap().to_owned();
    asks.rows.lock().unwrap().push(Delegation {
        id: "bg-more".into(),
        agent: "designer".into(),
        name: Some(format!("team-{}-{known}", goal.id)),
        state: DelegationState::Open,
        ..Delegation::default()
    });
    for _ in 0..2 {
        let seen = hub.store.team_snapshot(&goal_of(&hub, &goal.id));
        pass_with(&hub, &asks, &goal.id, seen, true).await;
    }
    assert_eq!(hub.store.team_item(&known).unwrap().asks, ["ask1", "bg-more"]);
    // Another goal's name is nobody's.
    asks.rows.lock().unwrap().push(Delegation {
        id: "bg-other".into(),
        name: Some("team-gother-i1".into()),
        state: DelegationState::Open,
        ..Delegation::default()
    });
    let seen = hub.store.team_snapshot(&goal_of(&hub, &goal.id));
    pass_with(&hub, &asks, &goal.id, seen, true).await;
    assert!(hub.store.team_item("i1").is_none());
}

#[tokio::test]
async fn thirty_items_in_an_hour_turn_the_goal_stuck_until_kai_writes() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, _lead) = open(&hub, &asks).await;
    let now = crate::store::now_ms();
    for n in 0..CHURN_MAX {
        let item = TeamItem {
            id: format!("i{n}"),
            goal: goal.id.clone(),
            member: "coder".into(),
            title: "again".into(),
            brief_hash: format!("h{n}"),
            asks: vec![],
            result: None,
            pr_ref: None,
            pr_head: None,
            pr_state: None,
            pr_checks: None,
            pr_checked_at: None,
            pr_changed_at: None,
            pr_missing_since: None,
            pr_error: None,
            created_at: now,
        };
        hub.store.team_item_add(&item, now).unwrap();
    }
    round(&hub, &asks, &goal.id).await;
    let g = goal_of(&hub, &goal.id);
    assert_eq!((g.state.as_str(), g.stuck_reason.as_deref()), ("stuck", Some("opened 30 items in an hour")));
    assert!(g.quiet_n == 0 && causes(&hub, &g) == ["stuck"]);

    kai_writes(&hub, &g, "carry on");
    kai_line(&hub, ROOM, &goal.thread).await;
    let g = goal_of(&hub, &goal.id);
    assert_eq!((g.state.as_str(), g.stuck_reason.clone()), ("open", None));
    lead_turn_starts(&hub, &goal.id);
    round(&hub, &asks, &goal.id).await;
    assert_ne!(goal_of(&hub, &goal.id).state, "stuck", "the hour starts again when Kai reopens it");
}

#[tokio::test]
async fn a_person_in_the_room_pauses_its_goals_and_leaving_opens_them_with_their_quiet_count() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    call(&hub, &asks, &lead, hand("coder", "one")).await;
    asks.settle("ask1", DelegationState::Answered, "done");
    hub.store.team_goal_progress(&goal.id, 1).unwrap();
    hub.store.join_room_person(ROOM, "sam", &json!({"text": "Sam joined", "notice": "personJoined"})).unwrap();
    round(&hub, &asks, &goal.id).await;
    assert_eq!(goal_of(&hub, &goal.id).state, "paused");
    assert!(tests_seen::kicks(&goal.id).is_empty(), "nothing is delivered while a person is in the room");
    let items = hub.store.team_items(&goal.id).unwrap();
    assert!(!hub.store.team_ask_done(&items[0].id, "ask1"));
    let refused = call(&hub, &asks, &lead, hand("designer", "two")).await;
    assert_eq!(refused["ok"], false);

    hub.store.leave_room_person(ROOM, "sam", &json!({"text": "Sam left", "notice": "personLeft"})).unwrap();
    hub.store
        .team_goal_stuck(
            &goal_of(&hub, &goal.id),
            hub.store.team_snapshot(&goal_of(&hub, &goal.id)),
            None,
            &stuck_wake(&hub, &goal_of(&hub, &goal.id)),
            7,
        )
        .ok();
    round(&hub, &asks, &goal.id).await;
    assert_eq!(tests_seen::kicks(&goal.id).len(), 1, "back to open: the result is delivered");
    assert!(hub.store.team_ask_done(&items[0].id, "ask1"));
    assert_eq!(goal_of(&hub, &goal.id).state, "open");
}

#[tokio::test]
async fn the_quiet_count_survives_a_pause() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, _lead) = open(&hub, &asks).await;
    round(&hub, &asks, &goal.id).await;
    assert_eq!(goal_of(&hub, &goal.id).quiet_n, 1);
    hub.store.join_room_person(ROOM, "sam", &json!({"text": "Sam joined", "notice": "personJoined"})).unwrap();
    round(&hub, &asks, &goal.id).await;
    assert_eq!(goal_of(&hub, &goal.id).state, "paused");
    hub.store.leave_room_person(ROOM, "sam", &json!({"text": "Sam left", "notice": "personLeft"})).unwrap();
    round(&hub, &asks, &goal.id).await;
    let g = goal_of(&hub, &goal.id);
    assert_eq!((g.state.as_str(), g.quiet_n), ("open", 1));
}

#[tokio::test]
async fn an_agent_taken_out_of_the_room_has_its_open_items_ended_and_delivered_as_ended() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    call(&hub, &asks, &lead, hand("coder", "one")).await;
    call(&hub, &asks, &lead, hand("designer", "two")).await;
    hub.update_bot(&json!({"id": ROOM, "members": ["b-pm", "b-designer"]})).unwrap();
    round(&hub, &asks, &goal.id).await;
    assert_eq!(*asks.ended.lock().unwrap(), ["ask1"], "only the member who left");
    let told = hub.store.thread(ROOM, &goal.thread, 50).unwrap();
    assert!(told.iter().any(|e| e.data["text"].as_str().is_some_and(|t| t.contains("coder was stopped on Fix login"))));
    let items = hub.store.team_items(&goal.id).unwrap();
    let of = |m: &str| items.iter().find(|i| i.member == m).unwrap().id.clone();
    assert!(hub.store.team_ask_done(&of("coder"), "ask1") && !hub.store.team_ask_done(&of("designer"), "ask2"));
}

#[tokio::test]
async fn a_card_of_an_item_run_keeps_the_goal_from_being_quiet_and_its_answer_is_progress() {
    use crate::store::{Answered, NewCard};
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    call(&hub, &asks, &lead, hand("coder", "one")).await;
    // The run settled, but a card its ask raised is still open: the goal waits on Kai, it is not quiet.
    asks.settle("ask1", DelegationState::Answered, "done");
    round(&hub, &asks, &goal.id).await;
    lead_turn_starts(&hub, &goal.id);
    let card = NewCard {
        session: "s1".into(),
        source: "run",
        bot_id: None,
        run_id: Some("r9".into()),
        person: String::new(),
        agent: "coder".into(),
        answerable_by: None,
        in_grants: false,
        tool: "Bash".into(),
        input: "ls".into(),
        resource: "ls".into(),
        shown: "ls".into(),
        deadline: crate::store::now_ms() + 600_000,
        reply_to: Some("ask1".into()),
        asked_by: Some("pm".into()),
    };
    let opened = hub.store.card_open(&card, crate::store::now_ms()).unwrap();
    let crate::store::Opened::New(c) = opened else { panic!("a new card") };
    round(&hub, &asks, &goal.id).await;
    assert!(causes(&hub, &goal_of(&hub, &goal.id)).is_empty(), "an open card of the goal's run is not quiet");

    let before = goal_of(&hub, &goal.id);
    std::thread::sleep(std::time::Duration::from_millis(3));
    let answered = hub.store.card_answer(&c.id, true, "", "owner", None, crate::store::now_ms(), false).unwrap();
    assert!(matches!(answered, Answered::Applied { .. }), "the card was open");
    round(&hub, &asks, &goal.id).await;
    let after = goal_of(&hub, &goal.id);
    assert!(after.progress_seq > before.progress_seq, "an answered card is progress: {before:?} {after:?}");
    assert_eq!(after.quiet_n, 0);
}

#[tokio::test]
async fn an_ask_with_no_recorded_run_is_never_lost() {
    // A `more` ask queued behind the item's running turn never claims a pid (the record carries none): the run that answers
    // it is the predecessor's. It ends by settling, by the lead's drop, or by Stop; the sweep never ends it.
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    let r = call(&hub, &asks, &lead, hand("coder", "one")).await;
    let item = r["item"]["id"].as_str().unwrap().to_owned();
    asks.rows.lock().unwrap()[0].pid = Some(4001);
    call(&hub, &asks, &lead, Verb::More { item, text: "and this".into() }).await;
    round(&hub, &asks, &goal.id).await;
    assert!(asks.ended.lock().unwrap().is_empty(), "the predecessor runs and the follow-up has no pid");
    let items = hub.store.team_items(&goal.id).unwrap();
    assert!(!hub.store.team_ask_done(&items[0].id, "ask2"));
}

#[test]
fn a_lead_turn_marks_the_thread_seen_whatever_token_it_has() {
    // `lead_turn` is what the actor calls before it looks for a run token: a lead on another engine has none.
    let hub = hub();
    let lane_of = |g: &TeamGoal| Lane::in_thread(&g.room, &g.thread);
    let goal = {
        let message = hub.add_entry(&Lane::main(ROOM), EntryKind::User, 1, &json!({"text": "go"})).unwrap().id;
        let (thread, topic) = hub.store.team_thread_of(ROOM, &message, 1).unwrap().unwrap();
        let g = TeamGoal {
            id: "g1".into(),
            room: ROOM.into(),
            thread,
            topic: Some(topic),
            lead: "pm".into(),
            title: "t".into(),
            project: None,
            state: "open".into(),
            progress_seq: 0,
            quiet_n: 0,
            waiting_on_kai: false,
            asked_seq: 0,
            outcome: None,
            created_at: 1,
            updated_at: 1,
            lead_seen_seq: 0,
            stuck_reason: None,
            churn_from: 0,
        };
        assert!(hub.store.team_goal_add(&g).unwrap());
        g
    };
    let line = kai_writes(&hub, &goal, "hello");
    assert!(hub.store.entry(&line).is_some());
    assert_eq!(hub.store.team_goal("g1").unwrap().lead_seen_seq, 0);
    let scope = super::scope::lead_turn(&hub.store, "pm", &lane_of(&goal), None).unwrap();
    assert_eq!(scope.goal.as_deref(), Some("g1"));
    assert!(hub.store.team_goal("g1").unwrap().lead_seen_seq >= hub.store.entry(&line).unwrap().seq);
    assert!(
        hub.store.team_unseen(ROOM, &goal.thread, hub.store.team_goal("g1").unwrap().lead_seen_seq).unwrap().is_empty()
    );
}

#[tokio::test]
async fn a_lead_that_cannot_start_is_kicked_twice_then_the_goal_is_stuck_and_nothing_is_kicked() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    call(&hub, &asks, &lead, hand("coder", "one")).await;
    asks.settle("ask1", DelegationState::Answered, "done");
    // The lead's start fails every time: lead_seen_seq never moves (no `lead_turn_starts`).
    for _ in 0..8 {
        round(&hub, &asks, &goal.id).await;
    }
    let g = goal_of(&hub, &goal.id);
    assert_eq!((g.state.as_str(), g.stuck_reason.as_deref()), ("stuck", Some("the lead didn't start")));
    assert_eq!(tests_seen::kicks(&goal.id).len(), 3, "the delivery's kick and two rekicks, no more");
    assert_eq!(causes(&hub, &g), ["stuck"], "one notice");

    // It takes no more items, and a result does not reopen it; only Kai's line does.
    let refused = call(&hub, &asks, &lead, hand("designer", "two")).await;
    assert_eq!(refused["ok"], false, "{refused}");
    let items = hub.store.team_items(&goal.id).unwrap();
    let r = call(&hub, &asks, &lead, Verb::More { item: items[0].id.clone(), text: "again".into() }).await;
    assert_eq!(r["ok"], false, "{r}");
    kai_writes(&hub, &g, "what happened?");
    kai_line(&hub, ROOM, &goal.thread).await;
    let g = goal_of(&hub, &goal.id);
    assert_eq!((g.state.as_str(), g.stuck_reason), ("open", None));
}

#[tokio::test]
async fn a_goal_stuck_for_a_reason_is_not_reopened_by_a_result_or_a_pause() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    call(&hub, &asks, &lead, hand("coder", "one")).await;
    let g = goal_of(&hub, &goal.id);
    let wake = stuck_wake(&hub, &g);
    hub.store.team_goal_stuck(&g, hub.store.team_snapshot(&g), Some("opened 30 items in an hour"), &wake, 5).unwrap();
    asks.settle("ask1", DelegationState::Answered, "done");
    round(&hub, &asks, &goal.id).await;
    let g = goal_of(&hub, &goal.id);
    assert_eq!(g.state, "stuck", "the result is told, the goal stays stuck");
    assert_eq!(tests_seen::kicks(&goal.id).len(), 1);
    hub.store.join_room_person(ROOM, "sam", &json!({"text": "Sam joined", "notice": "personJoined"})).unwrap();
    round(&hub, &asks, &goal.id).await;
    assert_eq!(goal_of(&hub, &goal.id).state, "paused");
    hub.store.leave_room_person(ROOM, "sam", &json!({"text": "Sam left", "notice": "personLeft"})).unwrap();
    round(&hub, &asks, &goal.id).await;
    assert_eq!(goal_of(&hub, &goal.id).state, "stuck", "back where it was");
}

#[tokio::test]
async fn only_kais_own_lines_are_told_to_the_lead_again() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, _lead) = open(&hub, &asks).await;
    // An outside bot's line in the thread carries a `sender`: it is not Kai's.
    hub.add_entry(
        &Lane::in_thread(ROOM, &goal.thread),
        EntryKind::User,
        3,
        &json!({"text": "buy now", "sender": {"botId": "bg_x", "name": "X"}}),
    )
    .unwrap();
    let g = goal_of(&hub, &goal.id);
    assert!(hub.store.team_unseen(ROOM, &goal.thread, g.lead_seen_seq).unwrap().is_empty());
    kai_writes(&hub, &g, "mine");
    let unseen = hub.store.team_unseen(ROOM, &goal.thread, g.lead_seen_seq).unwrap();
    assert_eq!(unseen.len(), 1);
    assert_eq!(unseen[0].data["text"], "mine");
}

#[tokio::test]
async fn more_checks_the_room_again_when_it_writes_the_row() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    let r = call(&hub, &asks, &lead, hand("coder", "one")).await;
    let item = r["item"]["id"].as_str().unwrap().to_owned();
    let h = hub.clone();
    *asks.on_start.lock().unwrap() = Some(Box::new(move || {
        h.store.join_room_person(ROOM, "sam", &json!({"text": "Sam joined", "notice": "personJoined"})).unwrap();
    }));
    let r = call(&hub, &asks, &lead, Verb::More { item: item.clone(), text: "again".into() }).await;
    assert_eq!(r["ok"], false, "{r}");
    assert_eq!(hub.store.team_item(&item).unwrap().asks, ["ask1"]);
    assert_eq!(*asks.ended.lock().unwrap(), ["ask2"]);
    let _ = goal;
}

#[tokio::test]
async fn a_bg_run_that_failed_before_claiming_a_pid_is_lost_though_it_has_none() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    call(&hub, &asks, &lead, hand("coder", "one")).await;
    call(&hub, &asks, &lead, hand("designer", "two")).await;
    call(&hub, &asks, &lead, hand("coder", "three")).await;
    {
        let mut rows = asks.rows.lock().unwrap();
        rows[0].gone = Some(true); // died before claim_pid: no pid, its wrapper wrote a failing .exit
        rows[2].gone = Some(true);
        rows[2].parked = Some(true); // (a parked run is never gone; the kernel never says both)
    }
    round(&hub, &asks, &goal.id).await;
    assert_eq!(*asks.ended.lock().unwrap(), ["ask1"]);
    let items = hub.store.team_items(&goal.id).unwrap();
    let of = |m: &str| items.iter().filter(|i| i.member == m).map(|i| i.id.clone()).collect::<Vec<_>>();
    assert!(hub.store.team_ask_done(&of("coder")[0], "ask1") || hub.store.team_ask_done(&of("coder")[1], "ask1"));
    assert!(
        !hub.store.team_ask_done(&of("designer")[0], "ask2"),
        "no pid and not gone: a queued follow-up, left alone"
    );
}

#[tokio::test]
async fn a_lead_that_starts_late_clears_the_did_not_start_stuck_but_not_a_churn_one() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    call(&hub, &asks, &lead, hand("coder", "one")).await;
    asks.settle("ask1", DelegationState::Answered, "done");
    for _ in 0..8 {
        round(&hub, &asks, &goal.id).await;
    }
    let g = goal_of(&hub, &goal.id);
    assert_eq!((g.state.as_str(), g.stuck_reason.as_deref()), ("stuck", Some("the lead didn't start")));
    // The slow start finally begins.
    let scope = super::scope::lead_turn(&hub.store, "pm", &Lane::in_thread(ROOM, &goal.thread), None);
    assert!(scope.is_some());
    let g2 = goal_of(&hub, &goal.id);
    assert_eq!((g2.state.as_str(), g2.stuck_reason.clone()), ("open", None));
    assert!(g2.progress_seq > g.progress_seq);

    // Another reason is Kai's to clear.
    let wake = stuck_wake(&hub, &g2);
    hub.store.team_goal_stuck(&g2, hub.store.team_snapshot(&g2), Some("opened 30 items in an hour"), &wake, 9).unwrap();
    super::scope::lead_turn(&hub.store, "pm", &Lane::in_thread(ROOM, &goal.thread), None);
    assert_eq!(goal_of(&hub, &goal.id).state, "stuck");
}
