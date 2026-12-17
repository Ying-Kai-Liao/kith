//! PR items (T3 `track`, T4 PR states, T6.2): one `gh` read per PR per 10 minutes, each result delivered once, `gh` failures, a PR
//! that is not found for 24 h, and an open PR keeping the goal from going quiet. `gh` is `FakeGh`; the times the sweep stores are
//! moved back with `team_pr_backdate` instead of waiting.

#![allow(clippy::unwrap_used)]

use super::asks::Asks;
use super::deliver::tests_seen;
use super::pr::{GhError, PrState, PrView};
use super::sweep::{Policy, forget_kick, pass};
use super::tests::{FakeAsks, ROOM, call, hand, hub, lead_run, open};
use super::verbs::Verb;
use crate::hub::Hub;
use crate::store::{Lane, TeamGoal, Wake};
use kith_wire::kernel::DelegationState;
use serde_json::json;
use std::sync::Arc;

const NOW: Policy = Policy { quiet_after: 0, rekick_gap: 0, lost_after: 0 };
const MIN: i64 = 60_000;
const HOUR: i64 = 60 * MIN;
const PR: &str = "o/r#7";

fn view(state: PrState, head: &str, failing: &[&str]) -> PrView {
    PrView {
        state,
        head: head.into(),
        failing: failing.iter().map(|s| (*s).to_owned()).collect(),
        pending: false,
        checks: 2,
    }
}

async fn round(hub: &Arc<Hub>, asks: &Arc<FakeAsks>, goal: &str) {
    let seen = hub.store.team_snapshot(&hub.store.team_goal(goal).unwrap());
    let rows = Arc::new(asks.list().unwrap());
    pass(hub, asks.clone(), rows, goal, seen, &NOW, false).await;
}

/// A goal with one item of the coder, its PR tracked, the item's ask still working.
async fn tracked(hub: &Arc<Hub>, asks: &Arc<FakeAsks>) -> (TeamGoal, crate::runauth::RunIdentity, String) {
    let (goal, lead) = open(hub, asks).await;
    let handed = call(hub, asks, &lead, hand("coder", "fix login")).await;
    let item = handed["item"]["id"].as_str().unwrap().to_owned();
    let r = call(hub, asks, &lead, Verb::Track { item: item.clone(), pr: PR.into() }).await;
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["item"], json!({"id": item, "pr": PR}));
    (goal, lead, item)
}

fn told(hub: &Hub, goal: &TeamGoal, cause: &str) -> usize {
    hub.store.thread(ROOM, &goal.thread, 200).unwrap().iter().filter(|e| e.data["team"]["cause"] == cause).count()
}

#[tokio::test]
async fn a_tracked_pr_is_read_once_per_ten_minutes_and_a_restart_does_not_read_it_again_at_once() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, _lead, item) = tracked(&hub, &asks).await;
    asks.gh.says(Ok(view(PrState::Open, "aaa1111", &[])));
    for _ in 0..3 {
        round(&hub, &asks, &goal.id).await;
    }
    assert_eq!(asks.gh.count(), 1, "the read time is on the item row, not in memory");
    forget_kick(&goal.id);
    round(&hub, &asks, &goal.id).await;
    assert_eq!(asks.gh.count(), 1, "a restart reads nothing at once");
    let row = hub.store.team_item(&item).unwrap();
    assert_eq!(
        (row.pr_state.as_deref(), row.pr_head.as_deref(), row.pr_checks.as_deref()),
        (Some("open"), Some("aaa1111"), Some("pass"))
    );
    hub.store.team_pr_backdate(&item, 11 * MIN, 0, 0);
    round(&hub, &asks, &goal.id).await;
    assert_eq!(asks.gh.count(), 2);
    assert_eq!(*asks.gh.reads.lock().unwrap(), [PR, PR]);
    assert_eq!(
        told(&hub, &goal, "pr-stalled") + told(&hub, &goal, "pr-red"),
        0,
        "an open PR with passing checks says nothing"
    );
}

#[tokio::test]
async fn a_merged_pr_is_delivered_once_and_read_no_more() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead, item) = tracked(&hub, &asks).await;
    asks.gh.says(Ok(view(PrState::Merged, "aaa1111", &[])));
    round(&hub, &asks, &goal.id).await;
    assert_eq!(told(&hub, &goal, "pr-merged"), 1);
    let e = hub
        .store
        .thread(ROOM, &goal.thread, 50)
        .unwrap()
        .into_iter()
        .find(|e| e.data["team"]["cause"] == "pr-merged")
        .unwrap();
    assert_eq!(e.data["text"], "coder's PR o/r#7 for Fix login was merged");
    assert_eq!(e.data["team"]["item"], item.as_str());
    assert_eq!(hub.store.origin_gen(&e.id), None, "no person is ever shown it");
    assert_eq!(tests_seen::kicks(&goal.id).len(), 1, "the lead is kicked with it");
    assert_eq!(hub.store.team_item(&item).unwrap().pr_state.as_deref(), Some("merged"));

    hub.store.team_pr_backdate(&item, 11 * MIN, 0, 0);
    forget_kick(&goal.id);
    round(&hub, &asks, &goal.id).await;
    assert_eq!((asks.gh.count(), told(&hub, &goal, "pr-merged")), (1, 1), "resolved: no more reads, no second notice");
    let shown = call(&hub, &asks, &lead, Verb::Show).await;
    assert_eq!(shown["items"][0]["pr"]["state"], "PR merged");
    assert_eq!(shown["items"][0]["pr"]["ref"], PR);
}

#[tokio::test]
async fn a_closed_pr_is_delivered_once() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, _lead, item) = tracked(&hub, &asks).await;
    asks.gh.says(Ok(view(PrState::Closed, "aaa1111", &[])));
    round(&hub, &asks, &goal.id).await;
    hub.store.team_pr_backdate(&item, 11 * MIN, 0, 0);
    round(&hub, &asks, &goal.id).await;
    assert_eq!((asks.gh.count(), told(&hub, &goal, "pr-closed")), (1, 1));
}

#[tokio::test]
async fn red_checks_are_delivered_once_per_head_and_again_for_a_new_head() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead, item) = tracked(&hub, &asks).await;
    asks.gh.says(Ok(view(PrState::Open, "aaa1111", &["clippy", "test"])));
    round(&hub, &asks, &goal.id).await;
    assert_eq!(told(&hub, &goal, "pr-red"), 1);
    let e = hub
        .store
        .thread(ROOM, &goal.thread, 50)
        .unwrap()
        .into_iter()
        .find(|e| e.data["team"]["cause"] == "pr-red")
        .unwrap();
    assert!(
        e.data["text"].as_str().unwrap().contains("failing checks (clippy, test) at aaa1111"),
        "{}",
        e.data["text"]
    );
    let shown = call(&hub, &asks, &lead, Verb::Show).await;
    assert_eq!(shown["items"][0]["pr"]["state"], "PR red", "T4: derived, shown");

    hub.store.team_pr_backdate(&item, 11 * MIN, 0, 0);
    round(&hub, &asks, &goal.id).await;
    assert_eq!(told(&hub, &goal, "pr-red"), 1, "the same head is told once");
    asks.gh.says(Ok(view(PrState::Open, "bbb2222", &["clippy"])));
    hub.store.team_pr_backdate(&item, 11 * MIN, 0, 0);
    round(&hub, &asks, &goal.id).await;
    assert_eq!(told(&hub, &goal, "pr-red"), 2, "a new head that is red is told again");
    // Green again, then red at the first head's checks on a third head: a red that returns is told for its head.
    asks.gh.says(Ok(view(PrState::Open, "ccc3333", &[])));
    hub.store.team_pr_backdate(&item, 11 * MIN, 0, 0);
    round(&hub, &asks, &goal.id).await;
    assert_eq!(hub.store.team_item(&item).unwrap().pr_label(), Some("PR open"));
}

/// The item's answer is delivered and the lead has seen it: only the PR is left to wait for.
async fn settled_and_seen(hub: &Arc<Hub>, asks: &Arc<FakeAsks>, goal: &str) {
    asks.settle("ask1", DelegationState::Answered, "done\nPR o/r#7");
    round(hub, asks, goal).await;
    lead_seen(hub, goal);
}

fn lead_seen(hub: &Hub, goal: &str) {
    hub.store.team_lead_seen(goal).unwrap();
    forget_kick(goal);
}

#[tokio::test]
async fn a_pr_with_no_change_for_six_hours_is_told_once_per_head_and_stuck_at_twelve() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead, item) = tracked(&hub, &asks).await;
    settled_and_seen(&hub, &asks, &goal.id).await;
    asks.gh.says(Ok(view(PrState::Open, "aaa1111", &[])));
    round(&hub, &asks, &goal.id).await;
    hub.store.team_pr_backdate(&item, 11 * MIN, 5 * HOUR, 0);
    round(&hub, &asks, &goal.id).await;
    assert_eq!(told(&hub, &goal, "pr-stalled"), 0, "five hours is not six");

    hub.store.team_pr_backdate(&item, 11 * MIN, 2 * HOUR, 0);
    round(&hub, &asks, &goal.id).await;
    assert_eq!(told(&hub, &goal, "pr-stalled"), 1);
    let e = hub
        .store
        .thread(ROOM, &goal.thread, 50)
        .unwrap()
        .into_iter()
        .find(|e| e.data["team"]["cause"] == "pr-stalled")
        .unwrap();
    assert!(
        e.data["text"].as_str().unwrap().contains("no change for 6 h at aaa1111 (checks: pass)"),
        "{}",
        e.data["text"]
    );

    // Once per head: more rounds in the same stretch tell nothing, and the goal is not stuck before 12 h.
    for _ in 0..2 {
        lead_seen(&hub, &goal.id);
        hub.store.team_pr_backdate(&item, 11 * MIN, HOUR, 0);
        round(&hub, &asks, &goal.id).await;
    }
    assert_eq!((told(&hub, &goal, "pr-stalled"), told(&hub, &goal, "stuck")), (1, 0));
    assert_eq!(hub.store.team_goal(&goal.id).unwrap().state, "open");

    // 12 h unchanged: the goal is stuck the way the quiet bound makes it, once, with no reason.
    lead_seen(&hub, &goal.id);
    hub.store.team_pr_backdate(&item, 11 * MIN, 6 * HOUR, 0);
    round(&hub, &asks, &goal.id).await;
    let g = hub.store.team_goal(&goal.id).unwrap();
    assert_eq!((g.state.as_str(), g.stuck_reason.clone()), ("stuck", None));
    let e = hub
        .store
        .thread(ROOM, &goal.thread, 50)
        .unwrap()
        .into_iter()
        .find(|e| e.data["team"]["cause"] == "stuck")
        .unwrap();
    assert_eq!(e.data["text"], "Stuck: coder's PR o/r#7 unchanged 12 h");
    assert_eq!(told(&hub, &goal, "pr-stalled"), 1, "no repeat of the stall");
    hub.store.team_pr_backdate(&item, 11 * MIN, 0, 0);
    round(&hub, &asks, &goal.id).await;
    assert_eq!(told(&hub, &goal, "stuck"), 1, "once");

    // Stuck for no reason: the lead may still hand work, and that opens the goal again.
    let more = call(&hub, &asks, &lead, hand("designer", "mockups")).await;
    assert_eq!(more["ok"], true, "{more}");
    assert_eq!(hub.store.team_goal(&goal.id).unwrap().state, "open");
}

#[tokio::test]
async fn a_new_head_starts_the_stall_clock_again() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, _lead, item) = tracked(&hub, &asks).await;
    asks.gh.says(Ok(view(PrState::Open, "aaa1111", &[])));
    round(&hub, &asks, &goal.id).await;
    asks.gh.says(Ok(view(PrState::Open, "bbb2222", &[])));
    hub.store.team_pr_backdate(&item, 11 * MIN, 7 * HOUR, 0);
    round(&hub, &asks, &goal.id).await;
    assert_eq!(told(&hub, &goal, "pr-stalled"), 0, "a new head is a change");
    hub.store.team_pr_backdate(&item, 11 * MIN, 7 * HOUR, 0);
    round(&hub, &asks, &goal.id).await;
    let e = hub
        .store
        .thread(ROOM, &goal.thread, 50)
        .unwrap()
        .into_iter()
        .find(|e| e.data["team"]["cause"] == "pr-stalled")
        .unwrap();
    assert!(e.data["text"].as_str().unwrap().contains("bbb2222"), "the new head stalls on its own: {}", e.data["text"]);
}

#[tokio::test]
async fn a_pr_gh_can_never_read_stalls_and_gets_stuck_too() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, _lead, item) = tracked(&hub, &asks).await;
    settled_and_seen(&hub, &asks, &goal.id).await;
    asks.gh.says(Err(GhError::Failed("gh failed: HTTP 502".into())));
    round(&hub, &asks, &goal.id).await;
    assert_eq!(hub.store.team_item(&item).unwrap().pr_error.as_deref(), Some("gh failed: HTTP 502"));
    assert_eq!(told(&hub, &goal, "pr-stalled"), 0);

    hub.store.team_pr_backdate(&item, 11 * MIN, 7 * HOUR, 0);
    round(&hub, &asks, &goal.id).await;
    let e = hub
        .store
        .thread(ROOM, &goal.thread, 50)
        .unwrap()
        .into_iter()
        .find(|e| e.data["team"]["cause"] == "pr-stalled")
        .unwrap();
    assert_eq!(e.data["text"], "couldn't read coder's PR o/r#7 for Fix login for 6 h: gh failed: HTTP 502");
    assert_eq!(hub.store.team_item(&item).unwrap().pr_state, None, "never read, still in flight");

    lead_seen(&hub, &goal.id);
    hub.store.team_pr_backdate(&item, 11 * MIN, 6 * HOUR, 0);
    round(&hub, &asks, &goal.id).await;
    assert_eq!(
        hub.store.team_goal(&goal.id).unwrap().state,
        "stuck",
        "a PR nobody can read does not hold the goal for ever"
    );
}

#[tokio::test]
async fn the_reads_are_made_without_the_goal_lock_and_an_older_read_never_overwrites_a_newer_one() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, _lead, item) = tracked(&hub, &asks).await;
    asks.gh.says(Ok(view(PrState::Open, "aaa1111", &[])));
    // A lead verb holds the goal lock: the read of the due PR still goes through.
    let held = super::lock::lock(&goal.id).await;
    let (h, a, id) = (hub.clone(), asks.clone(), goal.id.clone());
    let reads =
        tokio::task::spawn_blocking(move || super::pr::read_due(&h, a.gh().unwrap(), &id, crate::store::now_ms()))
            .await
            .unwrap();
    drop(held);
    assert_eq!((reads.len(), asks.gh.count()), (1, 1));

    // Applied under the lock; then a read that was made earlier arrives late and is dropped.
    let now = crate::store::now_ms();
    let goal_row = hub.store.team_goal(&goal.id).unwrap();
    assert!(super::pr::pass(&hub, &goal_row, &reads, now).is_none());
    let row = hub.store.team_item(&item).unwrap();
    assert_eq!((row.pr_state.as_deref(), row.pr_head.as_deref()), (Some("open"), Some("aaa1111")));
    let late = super::pr::PrRead {
        item: item.clone(),
        pr: PR.into(),
        at: row.pr_checked_at.unwrap() - 1,
        result: Ok(view(PrState::Merged, "old0000", &[])),
    };
    assert!(super::pr::pass(&hub, &goal_row, &[late], now).is_none(), "a stale read delivers nothing");
    let row = hub.store.team_item(&item).unwrap();
    assert_eq!((row.pr_state.as_deref(), row.pr_head.as_deref()), (Some("open"), Some("aaa1111")));
}

#[tokio::test]
async fn done_waits_for_an_open_tracked_pr_until_it_is_resolved_or_the_item_dropped() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead, item) = tracked(&hub, &asks).await;
    settled_and_seen(&hub, &asks, &goal.id).await;
    let done = Verb::Done { outcome: "shipped".into() };
    let refused = call(&hub, &asks, &lead, Verb::Done { outcome: "shipped".into() }).await;
    assert_eq!(refused["ok"], false);
    assert_eq!(refused["message"], format!("item {item}'s PR {PR} is still open: wait for it, or drop the item"));

    asks.gh.says(Ok(view(PrState::Merged, "aaa1111", &[])));
    round(&hub, &asks, &goal.id).await;
    assert_eq!(told(&hub, &goal, "pr-merged"), 1);
    let ok = call(&hub, &asks, &lead, done).await;
    assert_eq!(ok["ok"], true, "{ok}");
}

#[tokio::test]
async fn a_closed_pr_that_is_reopened_can_be_tracked_again_and_a_second_close_is_told() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead, item) = tracked(&hub, &asks).await;
    asks.gh.says(Ok(view(PrState::Closed, "aaa1111", &[])));
    round(&hub, &asks, &goal.id).await;
    assert_eq!(told(&hub, &goal, "pr-closed"), 1);

    let before = hub.store.team_goal(&goal.id).unwrap().progress_seq;
    let again = call(&hub, &asks, &lead, Verb::Track { item: item.clone(), pr: PR.into() }).await;
    assert_eq!(again["ok"], true, "{again}");
    let row = hub.store.team_item(&item).unwrap();
    assert_eq!((row.pr_state, row.pr_missing_since), (None, None), "read again from the start");
    assert!(hub.store.team_goal(&goal.id).unwrap().progress_seq > before);

    asks.gh.says(Ok(view(PrState::Closed, "bbb2222", &[])));
    forget_kick(&goal.id);
    round(&hub, &asks, &goal.id).await;
    assert_eq!(told(&hub, &goal, "pr-closed"), 2, "closed again at a new head");
}

#[tokio::test]
async fn tracking_the_same_open_pr_again_does_not_reopen_a_stuck_goal() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead, item) = tracked(&hub, &asks).await;
    let g = hub.store.team_goal(&goal.id).unwrap();
    let (lane, data) = (Lane::in_thread(ROOM, &g.thread), json!({"text": "stuck"}));
    let wake = Wake { id: "w2".into(), lane: &lane, topic: None, data: &data };
    hub.store.team_goal_stuck(&g, hub.store.team_snapshot(&g), None, &wake, 1).unwrap().unwrap();
    let r = call(&hub, &asks, &lead, Verb::Track { item, pr: PR.into() }).await;
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(hub.store.team_goal(&goal.id).unwrap().state, "stuck", "nothing changed, so nothing reopened");
}

#[tokio::test]
async fn a_failing_gh_delivers_nothing_and_is_tried_again_at_the_next_slot() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, _lead, item) = tracked(&hub, &asks).await;
    asks.gh.says(Err(GhError::Failed("gh failed: HTTP 502".into())));
    round(&hub, &asks, &goal.id).await;
    round(&hub, &asks, &goal.id).await;
    assert_eq!(asks.gh.count(), 1, "a failed read waits its slot too");
    assert_eq!(told(&hub, &goal, "pr-merged") + told(&hub, &goal, "pr-red") + told(&hub, &goal, "pr-stalled"), 0);
    let row = hub.store.team_item(&item).unwrap();
    assert_eq!((row.pr_state, row.pr_missing_since), (None, None));
    assert_eq!(hub.store.team_goal(&goal.id).unwrap().state, "open");

    asks.gh.says(Ok(view(PrState::Merged, "aaa1111", &[])));
    hub.store.team_pr_backdate(&item, 11 * MIN, 0, 0);
    round(&hub, &asks, &goal.id).await;
    assert_eq!((asks.gh.count(), told(&hub, &goal, "pr-merged")), (2, 1));
}

#[tokio::test]
async fn a_pr_not_found_for_a_day_is_delivered_once_as_closed() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, _lead, item) = tracked(&hub, &asks).await;
    asks.gh.says(Err(GhError::NotFound));
    round(&hub, &asks, &goal.id).await;
    assert_eq!(told(&hub, &goal, "pr-closed"), 0);
    assert!(hub.store.team_item(&item).unwrap().pr_missing_since.is_some());

    hub.store.team_pr_backdate(&item, 11 * MIN, 0, 23 * HOUR);
    round(&hub, &asks, &goal.id).await;
    assert_eq!(told(&hub, &goal, "pr-closed"), 0, "23 hours is not 24");

    // Found again: the mark is gone, and a later 404 starts its day again.
    asks.gh.says(Ok(view(PrState::Open, "aaa1111", &[])));
    hub.store.team_pr_backdate(&item, 11 * MIN, 0, 0);
    round(&hub, &asks, &goal.id).await;
    assert_eq!(hub.store.team_item(&item).unwrap().pr_missing_since, None);
    asks.gh.says(Err(GhError::NotFound));
    hub.store.team_pr_backdate(&item, 11 * MIN, 0, 0);
    round(&hub, &asks, &goal.id).await;
    hub.store.team_pr_backdate(&item, 11 * MIN, 0, 25 * HOUR);
    round(&hub, &asks, &goal.id).await;
    let e = hub
        .store
        .thread(ROOM, &goal.thread, 50)
        .unwrap()
        .into_iter()
        .find(|e| e.data["team"]["cause"] == "pr-closed")
        .unwrap();
    assert!(e.data["text"].as_str().unwrap().contains("not found for 24 h"), "{}", e.data["text"]);
    hub.store.team_pr_backdate(&item, 11 * MIN, 0, 0);
    round(&hub, &asks, &goal.id).await;
    assert_eq!(told(&hub, &goal, "pr-closed"), 1, "once");
    assert_eq!(hub.store.team_item(&item).unwrap().pr_label(), Some("PR closed"));
}

#[tokio::test]
async fn an_open_tracked_pr_keeps_the_goal_from_going_quiet_until_it_is_resolved() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, _lead, item) = tracked(&hub, &asks).await;
    asks.settle("ask1", DelegationState::Answered, "done\nPR o/r#7");
    asks.gh.says(Ok(view(PrState::Open, "aaa1111", &[])));
    round(&hub, &asks, &goal.id).await; // the answer is delivered
    hub.store.team_lead_seen(&goal.id).unwrap();
    forget_kick(&goal.id);
    for _ in 0..2 {
        round(&hub, &asks, &goal.id).await;
    }
    let g = hub.store.team_goal(&goal.id).unwrap();
    assert_eq!((g.state.as_str(), g.quiet_n), ("open", 0), "an open PR is work in flight, not a quiet goal");
    assert_eq!(told(&hub, &goal, "quiet:1"), 0);

    asks.gh.says(Ok(view(PrState::Merged, "aaa1111", &[])));
    hub.store.team_pr_backdate(&item, 11 * MIN, 0, 0);
    round(&hub, &asks, &goal.id).await;
    hub.store.team_lead_seen(&goal.id).unwrap();
    forget_kick(&goal.id);
    round(&hub, &asks, &goal.id).await;
    assert_eq!(told(&hub, &goal, "quiet:1"), 1, "resolved and seen: nothing runs, so the lead is woken");
}

#[tokio::test]
async fn track_is_lead_only_idempotent_replaced_by_another_pr_and_refused_on_a_held_back_goal() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead, item) = tracked(&hub, &asks).await;
    let track = |pr: &str| Verb::Track { item: item.clone(), pr: pr.into() };

    let member = call(&hub, &asks, &lead_run("coder", lead.team.clone()), track("o/r#8")).await;
    assert_eq!(member["ok"], false, "{member}");
    assert_eq!(hub.store.team_item(&item).unwrap().pr_ref.as_deref(), Some(PR));
    for bad in ["o/r", "o/r#x", "o/r#0", "https://github.com/o/r/pull/8", "o/r#8 --web"] {
        let r = call(&hub, &asks, &lead, track(bad)).await;
        assert_eq!(r["ok"], false, "{bad}: {r}");
    }
    let other_goal = call(&hub, &asks, &lead, Verb::Track { item: "nope".into(), pr: PR.into() }).await;
    assert_eq!(other_goal["ok"], false);

    // The same PR again: nothing moves, not even the goal's progress.
    asks.gh.says(Ok(view(PrState::Open, "aaa1111", &[])));
    round(&hub, &asks, &goal.id).await;
    let before = (hub.store.team_item(&item).unwrap(), hub.store.team_goal(&goal.id).unwrap().progress_seq);
    let again = call(&hub, &asks, &lead, track(PR)).await;
    assert_eq!(again["ok"], true, "{again}");
    assert_eq!((hub.store.team_item(&item).unwrap(), hub.store.team_goal(&goal.id).unwrap().progress_seq), before);

    // Another PR replaces it: head, state and checks start again, and tracking is progress.
    let replaced = call(&hub, &asks, &lead, track("o/r#8")).await;
    assert_eq!(replaced["item"]["pr"], "o/r#8");
    let row = hub.store.team_item(&item).unwrap();
    assert_eq!(
        (row.pr_ref.as_deref(), row.pr_head, row.pr_state, row.pr_checks, row.pr_checked_at),
        (Some("o/r#8"), None, None, None, None)
    );
    assert!(hub.store.team_goal(&goal.id).unwrap().progress_seq > before.1);

    // A goal that is stuck for a reason takes no more tracking, like no more items.
    let g = hub.store.team_goal(&goal.id).unwrap();
    let (lane, data) = (Lane::in_thread(ROOM, &g.thread), json!({"text": "stuck"}));
    let wake = Wake { id: "w1".into(), lane: &lane, topic: None, data: &data };
    hub.store
        .team_goal_stuck(&g, hub.store.team_snapshot(&g), Some("opened 30 items in an hour"), &wake, 1)
        .unwrap()
        .unwrap();
    let held = call(&hub, &asks, &lead, track("o/r#9")).await;
    assert_eq!(held["ok"], false, "{held}");
    assert!(held["message"].as_str().unwrap().contains("stuck"), "{held}");
    assert_eq!(hub.store.team_item(&item).unwrap().pr_ref.as_deref(), Some("o/r#8"));
}

#[tokio::test]
async fn a_replacing_pr_is_told_on_its_own_keys_and_the_same_pr_on_two_items_is_told_per_item() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead, one) = tracked(&hub, &asks).await;
    let second = call(&hub, &asks, &lead, hand("designer", "mockups")).await;
    let two = second["item"]["id"].as_str().unwrap().to_owned();
    call(&hub, &asks, &lead, Verb::Track { item: two.clone(), pr: PR.into() }).await;
    asks.gh.says(Ok(view(PrState::Merged, "aaa1111", &[])));
    round(&hub, &asks, &goal.id).await;
    assert_eq!(
        (asks.gh.count(), told(&hub, &goal, "pr-merged")),
        (2, 2),
        "each item has its own read and its own notice"
    );

    // Item one moves to another PR: that one starts with no head, state or checks, and is told by its own keys. Coming back to
    // the first PR finds its marks: what was told for it is not told twice.
    call(&hub, &asks, &lead, Verb::Track { item: one.clone(), pr: "o/r#8".into() }).await;
    assert_eq!(hub.store.team_item(&one).unwrap().pr_state, None);
    forget_kick(&goal.id);
    round(&hub, &asks, &goal.id).await;
    assert_eq!(told(&hub, &goal, "pr-merged"), 3, "a new PR of the same item is told on its own");
    call(&hub, &asks, &lead, Verb::Track { item: one.clone(), pr: PR.into() }).await;
    forget_kick(&goal.id);
    round(&hub, &asks, &goal.id).await;
    assert_eq!(told(&hub, &goal, "pr-merged"), 3, "the first PR was told for this item already");
    assert_eq!(hub.store.team_item(&one).unwrap().pr_label(), Some("PR merged"));
}

#[tokio::test]
async fn a_dropped_item_a_paused_goal_and_a_finished_goal_read_no_pr() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead, one) = tracked(&hub, &asks).await;
    let second = call(&hub, &asks, &lead, hand("designer", "mockups")).await;
    let two = second["item"]["id"].as_str().unwrap().to_owned();
    call(&hub, &asks, &lead, Verb::Track { item: two.clone(), pr: "o/r#9".into() }).await;
    asks.gh.says(Ok(view(PrState::Merged, "aaa1111", &[])));

    let dropped = call(&hub, &asks, &lead, Verb::Drop { item: one.clone() }).await;
    assert_eq!(dropped["ok"], true, "{dropped}");
    assert_eq!(hub.store.team_item(&one).unwrap().pr_ref, None);

    // A person in the room pauses the goal: nothing is read or told.
    hub.store.join_room_person(ROOM, "sam", &json!({"text": "Sam joined", "notice": "personJoined"})).unwrap();
    round(&hub, &asks, &goal.id).await;
    assert_eq!((hub.store.team_goal(&goal.id).unwrap().state.as_str(), asks.gh.count()), ("paused", 0));
    hub.store.leave_room_person(ROOM, "sam", &json!({"text": "Sam left", "notice": "personLeft"})).unwrap();
    round(&hub, &asks, &goal.id).await; // this pass opens the goal again, the next one reads
    round(&hub, &asks, &goal.id).await;
    assert_eq!(*asks.gh.reads.lock().unwrap(), ["o/r#9"], "only the item that was not dropped is read");

    // A dropped goal reads nothing.
    hub.store.team_pr_backdate(&two, 11 * MIN, 0, 0);
    super::verbs::stop_goal(&hub, asks.as_ref(), &goal.id).unwrap();
    round(&hub, &asks, &goal.id).await;
    assert_eq!(asks.gh.count(), 1);
}

#[tokio::test]
async fn an_item_whose_member_left_reads_no_pr() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, _lead, item) = tracked(&hub, &asks).await;
    hub.store.team_mark(&item, "ask1", "ended", 1).unwrap();
    asks.gh.says(Ok(view(PrState::Merged, "aaa1111", &[])));
    round(&hub, &asks, &goal.id).await;
    assert_eq!((asks.gh.count(), told(&hub, &goal, "pr-merged")), (0, 0));
}

#[tokio::test]
async fn an_old_item_has_no_pr_columns_and_nothing_reads_for_it() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    let handed = call(&hub, &asks, &lead, hand("coder", "fix login")).await;
    let item = hub.store.team_item(handed["item"]["id"].as_str().unwrap()).unwrap();
    assert_eq!((item.pr_ref.as_deref(), item.pr_label()), (None, None));
    round(&hub, &asks, &goal.id).await;
    assert_eq!(asks.gh.count(), 0);
    let shown = call(&hub, &asks, &lead, Verb::Show).await;
    assert!(shown["items"][0]["pr"].is_null());
}
