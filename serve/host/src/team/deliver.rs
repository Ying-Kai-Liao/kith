//! T5: how a result reaches the lead, once. For each settled item ask not yet delivered the host adds one outcome notice to the
//! goal thread and the delivered mark in ONE store transaction, with no `origin_gen` (no person is shown it); only after the
//! commit does it kick the lead's actor on the goal-thread lane, with every notice of the pass as one merged turn. The notice is
//! durable before the kick (a restart between them is P1's rekick), and the mark never lands without its notice (a restart
//! can neither lose nor double a result: model v2a/v2b).
//!
//! The host sees no settle hook for a `--bg` ask, so a short poll of the goals that have asks to deliver drives it. The
//! sweep (P1) calls [`deliver_goal`] under the same goal lock.

use super::asks::{Asks, KernelAsks};
use super::lock::lock;
use crate::LockExt;
use crate::chat::room_turn::{Level, RoomBasis};
use crate::hub::Hub;
use crate::store::{Delivery, Entry, Lane, TeamGoal, now_ms};
use kith_wire::kernel::{Delegation, DelegationState};
use serde_json::json;
use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

const EVERY: Duration = Duration::from_secs(15);
/// The longest answer kept on a notice and told to the lead.
const ANSWER_MAX: usize = 4000;
const LINE_MAX: usize = 200;

/// What a pass delivered for one goal.
pub struct Delivered {
    pub goal: TeamGoal,
    pub entries: Vec<(Entry, String)>,
}

/// Polls every few seconds; a pass with no goal that has asks to deliver runs no process.
pub fn start(hub: &Arc<Hub>) {
    let hub = hub.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(EVERY).await;
            deliver_all(&hub, Arc::new(KernelAsks)).await;
        }
    });
}

/// One pass over every live goal: one `delegations` read, then each goal under its own lock.
pub async fn deliver_all(hub: &Arc<Hub>, asks: Arc<dyn Asks>) {
    let owed: Vec<String> = {
        let store = &hub.store;
        store
            .team_goals_live()
            .unwrap_or_default()
            .into_iter()
            .filter(|g| matches!(g.state.as_str(), "open" | "stuck") && owes(store, g))
            .map(|g| g.id)
            .collect()
    };
    if owed.is_empty() {
        return;
    }
    let rows = {
        let asks = asks.clone();
        match tokio::task::spawn_blocking(move || asks.list()).await {
            Ok(Ok(rows)) => Arc::new(rows),
            Ok(Err(e)) => return tracing::warn!(error = e, "team: couldn't read the delegations"),
            Err(_) => return,
        }
    };
    for id in owed {
        deliver_goal(hub, asks.clone(), rows.clone(), &id).await;
    }
}

/// Whether any ask of the goal's items has no delivery mark yet.
fn owes(store: &crate::store::Store, goal: &TeamGoal) -> bool {
    store.team_items(&goal.id).unwrap_or_default().iter().any(|i| i.asks.iter().any(|a| !store.team_ask_done(&i.id, a)))
}

/// Delivers what has settled on `goal_id`, under its lock, then kicks the lead.
pub async fn deliver_goal(hub: &Arc<Hub>, asks: Arc<dyn Asks>, rows: Arc<Vec<Delegation>>, goal_id: &str) {
    let _held = lock(goal_id).await;
    let (h, id) = (hub.clone(), goal_id.to_owned());
    let done = tokio::task::spawn_blocking(move || pass_goal(&h, asks.as_ref(), &rows, &id)).await;
    if let Ok(Some(d)) = done {
        kick(hub, &d);
    }
}

fn first_line(text: &str) -> String {
    let line = text.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or_default();
    line.chars().take(LINE_MAX).collect()
}

/// The posts of one goal, blocking, under its lock. `None` when nothing was delivered.
pub fn pass_goal(hub: &Hub, asks: &dyn Asks, rows: &[Delegation], goal_id: &str) -> Option<Delivered> {
    // Re-read under the lock: a Stop, a done or a join may have landed since the caller looked.
    let goal = hub.store.team_goal(goal_id).filter(|g| matches!(g.state.as_str(), "open" | "stuck"))?;
    let lane = Lane::in_thread(&goal.room, &goal.thread);
    let mut entries = Vec::new();
    for item in hub.store.team_items(&goal.id).ok()? {
        for ask in &item.asks {
            if hub.store.team_ask_done(&item.id, ask) {
                continue;
            }
            let Some(rec) = rows.iter().find(|d| d.id == *ask) else { continue };
            let (cause, said) = match rec.state {
                DelegationState::Answered | DelegationState::Capped => {
                    let cause = if rec.state == DelegationState::Capped { "capped" } else { "answered" };
                    // Only an ask that has settled is read, so this never waits on a running item.
                    match asks.answer(ask) {
                        Ok(a) => (cause, a.chars().take(ANSWER_MAX).collect::<String>()),
                        Err(e) => {
                            tracing::warn!(error = e, ask, "team: couldn't read an answer");
                            continue;
                        }
                    }
                }
                DelegationState::Stopped => ("ended", String::new()),
                _ => continue,
            };
            let short = first_line(&said);
            let text = match cause {
                "answered" if short.is_empty() => format!("{} finished {}", item.member, item.title),
                "answered" => format!("{} finished {}: {short}", item.member, item.title),
                "capped" => {
                    format!("{} finished {}, and its chain reached the cost cap: {short}", item.member, item.title)
                }
                _ => format!("{} was stopped on {}", item.member, item.title),
            };
            let data = json!({"text": text, "style": "info",
                "team": {"goal": goal.id, "item": item.id, "ask": ask, "cause": cause, "answer": said}});
            let d = Delivery {
                goal: &goal.id,
                item: &item.id,
                ask,
                kind: cause,
                head: "",
                lane: &lane,
                topic: goal.topic.as_deref(),
                data: &data,
                result: Some(&short),
            };
            // Membership, then emit: the room is checked and the notice lands before or after a join, never across it.
            let _members = crate::chat::group::membership_lock();
            if !hub.store.room_open_people(&goal.room).is_empty() {
                break;
            }
            let _g = hub.emit_lock.locked();
            match hub.store.team_deliver(&d, now_ms()) {
                Ok(Some(e)) => {
                    let _ = hub.events.send(json!({"type": "entry", "rev": e.rev, "entry": e}));
                    entries.push((e, said));
                }
                Ok(None) => {}
                Err(error) => tracing::warn!(error = format!("{error:#}"), ask, "team: couldn't deliver a result"),
            }
        }
    }
    if entries.is_empty() {
        return None;
    }
    super::verbs::reopen(&hub.store, &goal);
    Some(Delivered { goal, entries })
}

/// What the lead is told when its turn starts: the notices of the pass, as one merged turn.
fn prompt(d: &Delivered) -> Vec<(String, String)> {
    let last = d.entries.len() - 1;
    d.entries
        .iter()
        .enumerate()
        .map(|(n, (e, said))| {
            let text = e.data["text"].as_str().unwrap_or_default();
            let mut p = format!("[Team update, goal {}: {}] {text}", d.goal.id, d.goal.title);
            if !said.is_empty() {
                let _ = write!(p, "\nTheir answer:\n{said}");
            }
            if n == last {
                p.push_str(
                    "\n\nDecide the next step: `kith team show`, then `kith team hand`, `kith team done`, or ask Kai.",
                );
            }
            (e.id.clone(), p)
        })
        .collect()
}

/// Starts the lead's actor on the goal-thread lane with the notices as one merged turn. It is an owner-level room turn of the
/// goal's room, with no conversation (so its @-mentions start nothing: team turns don't chain), and its start refuses a room
/// that changed since this basis was read (`begin_room_turn`), so a kick queued before a person joined never runs after it.
/// The notices are already stored: a kick that fails loses nothing (P1's rekick).
pub(super) fn kick(hub: &Arc<Hub>, d: &Delivered) {
    let basis = RoomBasis::read(&hub.store, &d.goal.room);
    if basis.level() != Level::Owner {
        return;
    }
    let items = prompt(d);
    #[cfg(test)]
    tests_seen::record(&d.goal.id, &items);
    #[cfg(not(test))]
    {
        use crate::agent::bot::Cmd;
        use crate::chat::group::{ASK_TIMEOUT, GroupTurn};
        let lane = Lane::in_thread(&d.goal.room, &d.goal.thread);
        let Some(room) = hub.store.bot(&d.goal.room).ok().flatten().map(|r| r.config) else { return };
        let Some(lead) = super::scope::member_bot(&hub.store, &room, &d.goal.lead) else { return };
        let text = items.into_iter().map(|(_, t)| t).collect::<Vec<_>>().join("\n\n");
        let (reply, answer) = tokio::sync::oneshot::channel();
        let epoch = hub.store.lane_epoch(&lane);
        let turn = GroupTurn {
            lane,
            prompt: text,
            epoch,
            conversation: None,
            basis: Some(basis),
            author: crate::chat::room_author::OWNER.into(),
            reply,
        };
        if let Err(error) = hub.send_cmd(&lead.id, Cmd::Group(turn)) {
            tracing::warn!(error = format!("{error:#}"), goal = %d.goal.id, "team: couldn't kick the lead");
            return;
        }
        // The turn is skipped once nobody holds its reply, so something has to.
        tokio::spawn(async move {
            let _ = tokio::time::timeout(ASK_TIMEOUT, answer).await;
        });
    }
}

/// What the tests' kick saw, by goal.
#[cfg(test)]
pub mod tests_seen {
    use std::sync::Mutex;

    type Kick = (String, Vec<(String, String)>);
    static KICKS: Mutex<Vec<Kick>> = Mutex::new(Vec::new());

    pub fn record(goal: &str, items: &[(String, String)]) {
        KICKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push((goal.to_owned(), items.to_vec()));
    }

    pub fn kicks(goal: &str) -> Vec<Vec<(String, String)>> {
        let all = KICKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        all.iter().filter(|(g, _)| g == goal).map(|(_, i)| i.clone()).collect::<Vec<_>>()
    }
}
