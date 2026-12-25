//! T5: how a result reaches the lead, once. For each settled item ask not yet delivered the host adds one outcome notice to the
//! goal thread and the delivered mark in ONE store transaction, with no `origin_gen` (no person is shown it); only after the
//! commit does it kick the lead's actor on the goal-thread lane, with every notice of the pass as one merged turn. The notice is
//! durable before the kick (a restart between them is P1's rekick), and the mark never lands without its notice (a restart
//! can neither lose nor double a result: model v2a/v2b).
//!
//! The host sees no settle hook for a `--bg` ask, so the sweep (`sweep.rs`, every 15 s and after each team write) drives it:
//! its one pass per goal runs [`pass_goal`] under the goal lock, then kicks.

use super::asks::Asks;
use crate::LockExt;
use crate::chat::room_turn::{Level, RoomBasis};
use crate::hub::Hub;
use crate::store::{Delivery, Entry, Lane, TeamGoal, now_ms};
use kith_wire::kernel::{Delegation, DelegationState};
use serde_json::json;
use std::fmt::Write as _;
use std::sync::Arc;

/// The longest answer kept on a notice and told to the lead.
const ANSWER_MAX: usize = 4000;
const LINE_MAX: usize = 200;

/// What a pass delivered for one goal.
pub struct Delivered {
    pub goal: TeamGoal,
    pub entries: Vec<(Entry, String)>,
}

/// Whether any ask of the goal's items has no delivery mark yet.
pub(super) fn owes(store: &crate::store::Store, goal: &TeamGoal) -> bool {
    store.team_items(&goal.id).unwrap_or_default().iter().any(|i| i.asks.iter().any(|a| !store.team_ask_done(&i.id, a)))
}

/// An open ask whose recorded run is gone (a pid that began after the record is a reused one) or that never had one (`gone`: its
/// --bg run failed before claiming it). Not one parked on a card (its process is gone by design), not one too young to have
/// claimed its run's pid, not one with no pid recorded (a follow-up queued behind a running turn).
fn lost(asks: &dyn Asks, rec: &Delegation, policy: &super::sweep::Policy) -> bool {
    if rec.parked.unwrap_or(false) {
        return false;
    }
    // A --bg run that failed before it claimed a pid has none to look for: the record says it is gone.
    if rec.gone.unwrap_or(false) {
        return true;
    }
    let Some(pid) = rec.pid else { return false };
    now_ms() - rec.started_ms >= policy.lost_after && !asks.alive(pid, rec.pid_ms.unwrap_or(rec.started_ms))
}

fn first_line(text: &str) -> String {
    let line = text.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or_default();
    line.chars().take(LINE_MAX).collect()
}

/// The posts of one goal, blocking, under its lock. `None` when nothing was delivered.
pub fn pass_goal(
    hub: &Hub,
    asks: &dyn Asks,
    rows: &[Delegation],
    goal_id: &str,
    policy: &super::sweep::Policy,
) -> Option<Delivered> {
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
                // T6.1: its run is gone and nobody answered. Ending it makes sure nothing answers into it later.
                DelegationState::Open if lost(asks, rec, policy) => {
                    if let Err(e) = asks.end(std::slice::from_ref(ask)) {
                        tracing::warn!(error = e, ask, "team: couldn't end a lost ask");
                        continue;
                    }
                    ("lost", String::new())
                }
                _ => continue,
            };
            let short = first_line(&said);
            let text = match cause {
                "answered" if short.is_empty() => format!("{} finished {}", item.member, item.title),
                "answered" => format!("{} finished {}: {short}", item.member, item.title),
                "capped" => {
                    format!("{} finished {}, and its chain reached the cost cap: {short}", item.member, item.title)
                }
                "lost" => format!("{} lost {}: its run is gone", item.member, item.title),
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
                pr: None,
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
    super::sweep::stamp(&d.goal.id);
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
            routine: None,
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
