//! T6, the sweep: no model turn, one pass per goal under the goal's lock (`lock.rs`), so it serializes with every verb, Kai's
//! Stop, a delivery and a Kai line. It runs every 15 s (the delivery poll it folds in) and right after any team write the host
//! sees ([`poke`]), and reads the item asks once per round (`kith ask delegations --json`).
//!
//! A pass does these in order and stops at the first that acted (the lead is told one thing at a time):
//!
//! - the room (T8): a person in it pauses the goal, an owner-only room opens it again. A join only [`poke`]s: the pass takes the
//!   goal lock and then the membership lock, never the other way, and every write of a goal checks the room under the
//!   membership lock itself (a delivery, a hand, a wake), so a join that lands before the pass pauses anything is still seen;
//! - T6.1 results: every settled ask is delivered once (`deliver::pass_goal`); an open ask whose run is gone is ended and
//!   delivered as `lost`; an agent taken out of the room has its open asks ended (T8 Revoke, they deliver as `ended`);
//! - T6.2 PRs (`pr.rs`): a tracked PR is read, and its merge, close, red checks or stall delivered like a result;
//! - T6.6 adopt (every 2 minutes) and G4, the churn tripwire;
//! - T5 rekick, level-triggered: the lane idle and a team notice or a line of Kai's above the lead's last turn start;
//! - T6.3 quiet and T6.4 the compare-and-set: the wake, or after two wakes without progress the goal turns `stuck` (T6.5, G1).
//!
//! The model (`verification/team/Team.tla`) checks the order of the read and the commit; the skill `team-agents` says how.

use super::asks::{Asks, KernelAsks};
use super::deliver::{Delivered, kick, owes, pass_goal};
use super::lock::lock;
use super::pr::PrRead;
use crate::LockExt;
use crate::chat::group::membership_lock;
use crate::hub::Hub;
use crate::store::{Entry, Lane, NOSTART_REASON, Snapshot, TeamGoal, TeamItem, Wake, now_ms};
use kith_wire::kernel::{Delegation, DelegationState};
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

/// The sweep's own clock: delivery used to poll every 15 s, so nothing waits longer than that for its result.
const EVERY: Duration = Duration::from_secs(15);
/// Every how many rounds the slow steps run (adopt): about 2 minutes (T6).
const SLOW_EVERY: u32 = 8;
/// G1: quiet wakes without progress before the goal is `stuck`.
pub const QUIET_BOUND: i64 = 2;
/// G4: items opened in one goal within the hour.
pub const CHURN_MAX: i64 = 30;
const HOUR_MS: i64 = 3_600_000;
pub const QUIET_TEXT: &str = "Nothing is running on this goal. Finish it, hand out the next item, or ask Kai.";
pub const STUCK_TEXT: &str = "Stuck: the lead stopped without finishing";
/// Rekicks of one unseen frontier before the goal is stuck as "the lead didn't start".
const REKICKS: u32 = 2;
pub const CHURN_REASON: &str = "opened 30 items in an hour";

/// The waits of a pass, in ms. Tests set them to nothing.
#[derive(Clone, Copy, Debug)]
pub struct Policy {
    /// A goal is quiet only this long after its last write (so a pass right after a write wakes no one).
    pub quiet_after: i64,
    /// Between two kicks of one goal's lead from this host (a kick that failed is tried again after this).
    pub rekick_gap: i64,
    /// A record younger than this has not claimed its run's pid yet (`--bg` notes the launcher's pid first).
    pub lost_after: i64,
}

impl Policy {
    pub const LIVE: Self = Self { quiet_after: 60_000, rekick_gap: 45_000, lost_after: 60_000 };
}

static POKE: Notify = Notify::const_new();

/// A team write happened (a verb, a Kai line, a join, a member leaving): run a pass now instead of at the next tick.
pub fn poke() {
    POKE.notify_one();
}

/// The goals' lead was kicked from here at this time, so a pass that sees the lane idle a moment later doesn't kick it again.
/// Rekicks of one unseen frontier: `(newest unseen seq, lead_seen_seq, progress_seq)` and how many rekicks it has had. A start that
/// fails (usage out, signed out, a lead gone from the room) never moves `lead_seen_seq`; two rekicks of the same frontier with no
/// progress make the goal stuck instead of kicking for ever. In memory: a restart gives it two more.
type Frontier = (i64, i64, i64);
static TRIES: LazyLock<Mutex<HashMap<String, (Frontier, u32)>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Counts a rekick of `frontier`; false when it has had its two.
fn rekick_left(goal: &TeamGoal, frontier: i64) -> bool {
    let key = (frontier, goal.lead_seen_seq, goal.progress_seq);
    let mut tries = TRIES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let n = tries.get(&goal.id).filter(|(k, _)| *k == key).map_or(0, |(_, n)| *n);
    if n >= REKICKS {
        return false;
    }
    tries.insert(goal.id.clone(), (key, n + 1));
    true
}

static KICKED: LazyLock<Mutex<HashMap<String, Instant>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

pub(super) fn stamp(goal: &str) {
    KICKED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(goal.to_owned(), Instant::now());
}

fn kick_due(goal: &str, gap_ms: i64) -> bool {
    let kicked = KICKED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    kicked.get(goal).is_none_or(|at| i64::try_from(at.elapsed().as_millis()).unwrap_or(i64::MAX) >= gap_ms)
}

/// A host restart forgets its kicks: the tests' stand-in for one.
#[cfg(test)]
pub fn forget_kick(goal: &str) {
    KICKED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(goal);
    TRIES.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(goal);
}

/// Starts the sweep: a round every [`EVERY`] and one after each [`poke`].
pub fn start(hub: &Arc<Hub>) {
    let hub = hub.clone();
    tokio::spawn(async move {
        let mut round = 0u32;
        loop {
            let timed = tokio::select! {
                () = tokio::time::sleep(EVERY) => true,
                () = POKE.notified() => false,
            };
            if timed {
                round = round.wrapping_add(1);
            }
            sweep_all(&hub, Arc::new(KernelAsks), &Policy::LIVE, timed && round.is_multiple_of(SLOW_EVERY)).await;
        }
    });
}

/// One round over every live goal: one `delegations` read when a goal has asks to look at, then each goal's pass.
pub async fn sweep_all(hub: &Arc<Hub>, asks: Arc<dyn Asks>, policy: &Policy, slow: bool) {
    let goals = hub.store.team_goals_live().unwrap_or_default();
    if goals.is_empty() {
        return;
    }
    let reads = slow && goals.iter().any(|g| g.state == "open")
        || goals.iter().any(|g| matches!(g.state.as_str(), "open" | "stuck") && owes(&hub.store, g));
    let rows = if reads {
        let reader = asks.clone();
        match tokio::task::spawn_blocking(move || reader.list()).await {
            Ok(Ok(rows)) => Arc::new(rows),
            Ok(Err(e)) => return tracing::warn!(error = e, "team: couldn't read the delegations"),
            Err(_) => return,
        }
    } else {
        Arc::new(Vec::new())
    };
    // Each goal's snapshot, then every goal's due PRs read at once (T6.2, outside every goal lock), then each goal's pass.
    let mut reading = tokio::task::JoinSet::new();
    let mut seen = Vec::new();
    for goal in &goals {
        seen.push(hub.store.team_snapshot(goal));
        let (h, a, id) = (hub.clone(), asks.clone(), goal.id.clone());
        reading.spawn(async move { (id.clone(), read_prs(&h, &a, &id).await) });
    }
    let mut reads: HashMap<String, Arc<Vec<PrRead>>> = HashMap::new();
    while let Some(Ok((id, got))) = reading.join_next().await {
        reads.insert(id, got);
    }
    for (goal, seen) in goals.iter().zip(seen) {
        let got = reads.remove(&goal.id).unwrap_or_default();
        pass_with(hub, asks.clone(), rows.clone(), &goal.id, seen, policy, slow, got).await;
    }
}

/// The due PRs of a goal read now, on a blocking thread (`gh` takes seconds). No goal lock is held.
async fn read_prs(hub: &Arc<Hub>, asks: &Arc<dyn Asks>, goal: &str) -> Arc<Vec<PrRead>> {
    let (h, a, id) = (hub.clone(), asks.clone(), goal.to_owned());
    let read = tokio::task::spawn_blocking(move || a.gh().map(|gh| super::pr::read_due(&h, gh, &id, now_ms())));
    Arc::new(read.await.ok().flatten().unwrap_or_default())
}

/// The one pass over one goal (T6), under its lock. `seen` is what the round read before it took the lock: the quiet wake and
/// `stuck` commit only if neither moved (T6.4). `rows` are the delegation records of the round; `slow` also adopts.
#[cfg(test)]
pub async fn pass(
    hub: &Arc<Hub>,
    asks: Arc<dyn Asks>,
    rows: Arc<Vec<Delegation>>,
    goal_id: &str,
    seen: Snapshot,
    policy: &Policy,
    slow: bool,
) {
    let reads = read_prs(hub, &asks, goal_id).await;
    pass_with(hub, asks, rows, goal_id, seen, policy, slow, reads).await;
}

/// [`pass`] with the PRs of the goal already read (before the lock).
#[allow(clippy::too_many_arguments)]
pub async fn pass_with(
    hub: &Arc<Hub>,
    asks: Arc<dyn Asks>,
    rows: Arc<Vec<Delegation>>,
    goal_id: &str,
    seen: Snapshot,
    policy: &Policy,
    slow: bool,
    reads: Arc<Vec<PrRead>>,
) {
    let _held = lock(goal_id).await;
    let (h, id, policy) = (hub.clone(), goal_id.to_owned(), *policy);
    let next =
        tokio::task::spawn_blocking(move || pass_locked(&h, asks.as_ref(), &rows, &id, seen, &policy, slow, &reads))
            .await;
    if let Ok(Some(d)) = next {
        kick(hub, &d);
    }
}

#[allow(clippy::too_many_arguments)]
fn pass_locked(
    hub: &Hub,
    asks: &dyn Asks,
    rows: &[Delegation],
    goal_id: &str,
    seen: Snapshot,
    policy: &Policy,
    slow: bool,
    reads: &[PrRead],
) -> Option<Delivered> {
    let store = &hub.store;
    // Re-read under the lock: a Stop or a done may have landed since the round looked.
    let mut goal = store.team_goal(goal_id).filter(|g| matches!(g.state.as_str(), "open" | "stuck" | "paused"))?;
    if sync_room(hub, &goal) {
        goal = store.team_goal(goal_id).unwrap_or(goal);
    }
    if goal.state == "paused" {
        return None;
    }
    let items = store.team_items(&goal.id).unwrap_or_default();
    let all_asks: Vec<String> = items.iter().flat_map(|i| i.asks.iter().cloned()).collect();
    // An answered card is progress (T6.4) and reopens a stuck goal (T2). `updated_at` is the last write: what was answered
    // after it is new.
    if store.team_card_answered(&goal, &all_asks, goal.updated_at) {
        let _ = store.team_goal_progress(&goal.id, now_ms());
        super::verbs::reopen(store, &goal);
        goal = store.team_goal(goal_id).unwrap_or(goal);
    }
    let rows = end_removed(hub, asks, rows, &goal, &items);
    if let Some(d) = pass_goal(hub, asks, &rows, &goal.id, policy) {
        return Some(d);
    }
    // T6.2: what the round read of the tracked PRs, applied under the lock, and the 6 h stall of each.
    if let Some(d) = super::pr::pass(hub, &goal, reads, now_ms()) {
        return Some(d);
    }
    goal = store.team_goal(goal_id).unwrap_or(goal);
    if slow && goal.state != "paused" {
        adopt(hub, &rows, &goal);
    }
    let items = store.team_items(&goal.id).unwrap_or_default();
    if goal.state == "open" && churned(hub, &goal) {
        let key = format!("churn-{}", goal.progress_seq);
        post(hub, &goal, store.team_snapshot(&goal), Some(CHURN_REASON), &key, STUCK_TEXT_CHURN, "stuck");
        return None;
    }
    // T5: what the lead has not seen is told again, whatever the quiet rules say.
    let unseen = store.team_unseen(&goal.room, &goal.thread, goal.lead_seen_seq).unwrap_or_default();
    if !unseen.is_empty() {
        if !(lane_idle(hub, &goal) && kick_due(&goal.id, policy.rekick_gap)) {
            return None;
        }
        let frontier = unseen.last().map_or(0, |e| e.seq);
        if rekick_left(&goal, frontier) {
            return Some(Delivered { goal, entries: unseen.into_iter().map(told).collect() });
        }
        // Kicked twice and the lead has seen nothing: it cannot start. Say so once; nothing more is kicked until Kai writes.
        if goal.state == "open" {
            let key = format!("nostart-{}", goal.progress_seq);
            post(hub, &goal, store.team_snapshot(&goal), Some(NOSTART_REASON), &key, STUCK_TEXT_NOSTART, "stuck");
        }
        return None;
    }
    // T6.3: quiet. Only an `open` goal is woken; a stuck one waits for progress.
    let working = items
        .iter()
        .flat_map(|i| i.asks.iter())
        .any(|a| rows.iter().any(|d| d.id == *a && d.state == DelegationState::Open));
    let idle = goal.state == "open"
        && !goal.waiting_on_kai
        && !working
        && !owes(store, &goal)
        && !store.team_card_open(&goal, &all_asks)
        && lane_idle(hub, &goal)
        && now_ms() - goal.updated_at >= policy.quiet_after;
    if !idle {
        return None;
    }
    // A tracked open PR is work in flight, so the goal is not quiet. One that stays still for 12 h (its stall was told at 6 h)
    // turns the goal stuck instead, the way the quiet bound does: no reason, so any progress opens it again.
    if super::pr::in_flight(store, &items) {
        if let Some((key, text)) = super::pr::stuck_due(hub, &goal, now_ms()) {
            post(hub, &goal, seen, None, &key, &text, "stuck");
        }
        return None;
    }
    if goal.quiet_n >= QUIET_BOUND {
        // T6.5: the lead had its wakes and did nothing. One notice, no more wakes until progress.
        let key = format!("stuck-{}", goal.progress_seq);
        post(hub, &goal, seen, None, &key, STUCK_TEXT, "stuck");
        return None;
    }
    let n = goal.quiet_n + 1;
    let key = format!("quiet-{}-{n}", goal.progress_seq);
    post(hub, &goal, seen, None, &key, QUIET_TEXT, &format!("quiet:{n}"))
        .map(|entry| Delivered { goal, entries: vec![(entry, String::new())] })
}

const STUCK_TEXT_NOSTART: &str = "Stuck: the lead didn't start";
const STUCK_TEXT_CHURN: &str = "Stuck: opened 30 items in an hour";

/// What the lead is told again: the notice as it was, Kai's line under his name.
fn told(e: Entry) -> (Entry, String) {
    let mut e = e;
    if e.kind == "user" {
        let said = e.data["text"].as_str().unwrap_or_default().to_owned();
        e.data["text"] = format!("Kai wrote in this thread: {said}").into();
    }
    (e, String::new())
}

/// T8: a person in the room pauses an open or stuck goal, an owner-only room opens a paused one. Checked under the membership
/// lock (the goal lock is held by the caller: goal, then membership). Whether the goal changed.
fn sync_room(hub: &Hub, goal: &TeamGoal) -> bool {
    let _members = membership_lock();
    let people = !hub.store.room_open_people(&goal.room).is_empty();
    let moved = match (people, goal.state.as_str()) {
        (true, "open" | "stuck") => hub.store.team_goal_pause(&goal.id, now_ms()),
        (false, "paused") => hub.store.team_goal_resume(&goal.id, now_ms()),
        _ => return false,
    };
    moved.unwrap_or(false)
}

/// Whether the goal's lane has no turn queued or running and no open room conversation (T6.3). A turn queued in the actor and
/// not begun yet shows as neither; the lead's unseen notice (above) covers it.
fn lane_idle(hub: &Hub, goal: &TeamGoal) -> bool {
    let lane = Lane::in_thread(&goal.room, &goal.thread);
    if hub.store.open_conversation_of(&lane).is_some() {
        return false;
    }
    hub.store.bot(&goal.room).ok().flatten().is_none_or(|room| !hub.working_lanes(&room.config).contains(&lane))
}

/// G4: 30 items in an hour (a reopened goal counts from its reopening).
fn churned(hub: &Hub, goal: &TeamGoal) -> bool {
    let since = (now_ms() - HOUR_MS).max(goal.churn_from);
    hub.store.team_items_since(&goal.id, since) >= CHURN_MAX
}

/// Posts a notice with a change of the goal under the membership lock and the emit lock (lock order: goal, membership, emit),
/// the room checked there: no person is in it. `reason` Some: `stuck` with it; None and cause `quiet:n`: a wake; None and
/// cause `stuck`: stuck for the quiet bound. `None` when anything moved since `seen` or the notice is there already.
fn post(
    hub: &Hub,
    goal: &TeamGoal,
    seen: Snapshot,
    reason: Option<&str>,
    key: &str,
    text: &str,
    cause: &str,
) -> Option<Entry> {
    let lane = Lane::in_thread(&goal.room, &goal.thread);
    let data = json!({"text": text, "style": "info", "team": {"goal": goal.id, "cause": cause}});
    let wake = Wake { id: format!("team-{}-{key}", goal.id), lane: &lane, topic: goal.topic.as_deref(), data: &data };
    let _members = membership_lock();
    if !hub.store.room_open_people(&goal.room).is_empty() {
        return None;
    }
    let _g = hub.emit_lock.locked();
    let done = if cause == "stuck" {
        hub.store.team_goal_stuck(goal, seen, reason, &wake, now_ms())
    } else {
        hub.store.team_quiet_wake(goal, seen, &wake, now_ms())
    };
    match done {
        Ok(Some(e)) => {
            let _ = hub.events.send(json!({"type": "entry", "rev": e.rev, "entry": e}));
            Some(e)
        }
        Ok(None) => None,
        Err(error) => {
            tracing::warn!(error = format!("{error:#}"), goal = %goal.id, "team: couldn't post a wake");
            None
        }
    }
}

/// T8 Revoke: an agent taken out of the room has its open asks ended; the pass delivers them as `ended` (the records say so
/// from here on).
fn end_removed(
    hub: &Hub,
    asks: &dyn Asks,
    rows: &[Delegation],
    goal: &TeamGoal,
    items: &[TeamItem],
) -> Vec<Delegation> {
    let Some(room) = hub.store.bot(&goal.room).ok().flatten().map(|r| r.config) else { return rows.to_vec() };
    let gone: Vec<String> = items
        .iter()
        .filter(|i| super::scope::member_bot(&hub.store, &room, &i.member).is_none())
        .flat_map(|i| i.asks.iter())
        .filter(|a| rows.iter().any(|d| d.id == **a && d.state == DelegationState::Open))
        .cloned()
        .collect();
    let mut rows = rows.to_vec();
    if gone.is_empty() {
        return rows;
    }
    match asks.end(&gone) {
        Ok(()) => {
            for d in rows.iter_mut().filter(|d| gone.contains(&d.id)) {
                d.state = DelegationState::Stopped;
            }
        }
        Err(error) => tracing::warn!(error, goal = %goal.id, "team: couldn't end the asks of a member who left"),
    }
    rows
}

/// T6.6: an open ask named `team-<goal>-<item>` that no item has (the crash between `kith ask` and the row), or that its
/// item does not list, gets its row.
fn adopt(hub: &Hub, rows: &[Delegation], goal: &TeamGoal) {
    let prefix = format!("team-{}-", goal.id);
    for rec in rows.iter().filter(|d| d.state == DelegationState::Open) {
        let Some(item_id) = rec.name.as_deref().and_then(|n| n.strip_prefix(&prefix)).filter(|i| !i.is_empty()) else {
            continue;
        };
        let now = now_ms();
        let _members = membership_lock();
        if !hub.store.room_open_people(&goal.room).is_empty() {
            return;
        }
        let done = match hub.store.team_item(item_id) {
            Some(item) if item.goal != goal.id => continue,
            Some(item) if item.asks.contains(&rec.id) => continue,
            Some(item) => hub.store.team_item_more(&item.id, &rec.id, now),
            None => {
                let brief = rec.brief.clone().unwrap_or_default();
                let title = brief
                    .lines()
                    .find_map(|l| l.strip_prefix("Item: "))
                    .map_or_else(|| "Adopted item".to_owned(), |t| t.trim().to_owned());
                hub.store.team_item_add(
                    &TeamItem {
                        id: item_id.to_owned(),
                        goal: goal.id.clone(),
                        member: rec.agent.clone(),
                        title,
                        brief_hash: super::verbs::hash(&brief),
                        asks: vec![rec.id.clone()],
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
                    },
                    now,
                )
            }
        };
        if let Err(error) = done {
            tracing::warn!(error = format!("{error:#}"), ask = %rec.id, "team: couldn't adopt an ask");
        }
    }
}

/// Kai wrote in a goal's thread (T6.4): his line is progress, ends the wait on him, and turns `stuck` back to `open`. Written
/// under the goal lock, after the line is stored: a pass that read the thread before it fails its compare-and-set on the
/// thread's newest seq, so a quiet wake never lands over his line. Not awaited by the post (a pass may hold the lock while it
/// ends asks).
pub fn kai_wrote(hub: &Arc<Hub>, room: &str, thread: &str) {
    let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
    let (hub, room, thread) = (hub.clone(), room.to_owned(), thread.to_owned());
    runtime.spawn(async move { kai_line(&hub, &room, &thread).await });
}

/// [`kai_wrote`]'s work, for the tests to await.
pub async fn kai_line(hub: &Hub, room: &str, thread: &str) {
    let Some(goal) = hub.store.team_goal_in(room, thread) else { return };
    let _held = lock(&goal.id).await;
    if let Err(error) = hub.store.team_goal_kai_line(&goal.id, now_ms()) {
        tracing::warn!(error = format!("{error:#}"), goal = %goal.id, "team: couldn't count a line of Kai's");
    }
    poke();
}
