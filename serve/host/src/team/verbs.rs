//! The lead's verbs on the run socket (T3): `teamGoal`, `teamHand`, `teamMore`, `teamDrop`, `teamDone`, `teamAskKai`,
//! `teamShow`, `teamTrack`. Each needs `identity.team` and `identity.agent == goal.lead`; the goal, room and lead come from the token and
//! the host's rows, never from the request. Every write holds the goal lock and counts as progress (T6.4). A refusal reads as
//! `{"ok": false, "error", "message"}`, the shape `feedPost` answers in.

use super::asks::{AskStart, Asks};
use super::scope::member_bot;
use crate::hub::Hub;
use crate::runauth::RunIdentity;
use crate::store::{EntryKind, Lane, Store, TeamGoal, TeamItem, now_ms};
use kith_wire::kernel::{Delegation, DelegationState};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use std::sync::Arc;

/// What a verb asks for, as the run socket checked its request line.
#[derive(Debug, PartialEq, Eq)]
pub enum Verb {
    Goal { title: String, project: Option<String> },
    Hand { member: String, title: String, brief: String },
    More { item: String, text: String },
    Drop { item: String },
    Track { item: String, pr: String },
    Done { outcome: String },
    AskKai { question: String },
    Show,
}

const TITLE_MAX: usize = 200;
const TEXT_MAX: usize = 16 * 1024;

fn refuse(why: &str) -> Value {
    json!({"ok": false, "error": why, "message": why})
}

/// Answers one verb of the run `identity` stands for. The goal lock is held from the first read to the last write; the
/// blocking work (the store, `kith ask`) runs off the workers.
pub async fn answer(hub: &Arc<Hub>, asks: Arc<dyn Asks>, identity: &RunIdentity, verb: Verb) -> Value {
    let Some(team) = identity.team.clone() else { return refuse("not authorized") };
    // A goal's lock; the main lane has no goal yet, so `teamGoal` takes the room's own key.
    let key = team.goal.clone().unwrap_or_else(|| format!("room:{}", team.room));
    let _held = super::lock::lock(&key).await;
    let (hub, identity) = (hub.clone(), identity.clone());
    let done = tokio::task::spawn_blocking(move || run(&hub, asks.as_ref(), &identity, verb)).await;
    // A write of the goal: the sweep looks at it now rather than at its next tick.
    super::sweep::poke();
    done.unwrap_or_else(|_| refuse("the team call failed"))
}

/// One verb, under the goal lock. Blocking.
pub fn run(hub: &Hub, asks: &dyn Asks, who: &RunIdentity, verb: Verb) -> Value {
    let result = match verb {
        Verb::Goal { title, project } => open_goal(hub, who, &title, project),
        other => with_goal(hub, who, |goal| match other {
            Verb::Hand { member, title, brief } => hand(hub, asks, who, goal, &member, &title, &brief),
            Verb::More { item, text } => more(hub, asks, who, goal, &item, &text),
            Verb::Drop { item } => drop_item(hub, asks, goal, &item),
            Verb::Track { item, pr } => track(hub, goal, &item, &pr),
            Verb::Done { outcome } => done(hub, asks, goal, &outcome),
            Verb::AskKai { question } => ask_kai(hub, who, goal, &question),
            Verb::Show => show(hub, asks, who, goal),
            Verb::Goal { .. } => unreachable!("handled above"),
        }),
    };
    result.map_or_else(
        |why| refuse(&why),
        |mut v| {
            v["ok"] = true.into();
            v
        },
    )
}

/// The goal a verb works on: bound by the token, led by the caller, still taking work, in a room with nobody but the owner.
fn with_goal(
    hub: &Hub,
    who: &RunIdentity,
    f: impl FnOnce(&TeamGoal) -> Result<Value, String>,
) -> Result<Value, String> {
    let team = who.team.as_ref().ok_or("not authorized")?;
    let id = team.goal.as_deref().ok_or("this is the room's main lane: open a goal first with `kith team goal`")?;
    let goal = hub.store.team_goal(id).ok_or("no such goal")?;
    if goal.lead != who.agent || goal.room != team.room || team.thread.as_deref() != Some(goal.thread.as_str()) {
        return Err("not authorized".into());
    }
    match goal.state.as_str() {
        "open" | "stuck" => {}
        "paused" => return Err("the goal is paused while a person is in the room".into()),
        other => return Err(format!("the goal is {other}")),
    }
    // The lead may have been changed or taken out of the room since the token was minted.
    in_owner_room(&hub.store, &goal.room)?;
    if !super::scope::is_lead(&hub.store, &goal.room, &who.agent) {
        return Err("not authorized".into());
    }
    f(&goal)
}

/// A person in the room ends every team step (T8). Checked under the lock `commit_room_post` takes.
pub(super) fn in_owner_room(store: &Store, room: &str) -> Result<(), String> {
    let _members = crate::chat::group::membership_lock();
    if store.room_open_people(room).is_empty() { Ok(()) } else { Err("a person is in the room".into()) }
}

/// A goal stuck for a reason (G4, a lead that did not start) takes no new work until Kai writes in its thread.
fn held_back(goal: &TeamGoal) -> Result<(), String> {
    match (goal.state.as_str(), goal.stuck_reason.as_deref()) {
        ("stuck", Some(why)) => Err(format!("the goal is stuck ({why}): it takes no more items until Kai writes")),
        _ => Ok(()),
    }
}

fn clean(text: &str, max: usize, what: &str) -> Result<String, String> {
    let t = text.trim();
    if t.is_empty() {
        return Err(format!("{what} is empty"));
    }
    if t.chars().count() > max {
        return Err(format!("{what} is longer than {max} characters"));
    }
    Ok(t.to_owned())
}

fn new_id(prefix: &str) -> String {
    format!("{prefix}{}", &uuid::Uuid::new_v4().simple().to_string()[..8])
}

pub(super) fn hash(text: &str) -> String {
    use std::fmt::Write as _;
    Sha256::digest(text.as_bytes()).iter().fold(String::new(), |mut acc, b| {
        let _ = write!(acc, "{b:02x}");
        acc
    })
}

/// T2: opens a goal on the thread of the message the turn answers (the main lane's newest line of the owner's).
fn open_goal(hub: &Hub, who: &RunIdentity, title: &str, project: Option<String>) -> Result<Value, String> {
    let team = who.team.as_ref().ok_or("not authorized")?;
    if team.goal.is_some() || team.thread.is_some() {
        return Err("this thread has a goal already".into());
    }
    let title = clean(title, TITLE_MAX, "the title")?;
    let project = match project {
        Some(p) if !p.is_empty() => {
            if !p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/')) {
                return Err("the project is not a project id".into());
            }
            Some(p)
        }
        _ => None,
    };
    super::scope::is_lead(&hub.store, &team.room, &who.agent).then_some(()).ok_or("not authorized")?;
    in_owner_room(&hub.store, &team.room)?;
    let message = team.trigger.as_deref().ok_or("there is no message of Kai's to open a goal on")?;
    let now = now_ms();
    let (thread, topic) = hub
        .store
        .team_thread_of(&team.room, message, now)
        .map_err(|e| format!("{e:#}"))?
        .ok_or("that message is not in this room")?;
    let goal = TeamGoal {
        id: new_id("g"),
        room: team.room.clone(),
        thread: thread.clone(),
        topic: Some(topic),
        lead: who.agent.clone(),
        title: title.clone(),
        project,
        state: "open".into(),
        progress_seq: 0,
        quiet_n: 0,
        waiting_on_kai: false,
        asked_seq: 0,
        outcome: None,
        created_at: now,
        updated_at: now,
        lead_seen_seq: 0,
        stuck_reason: None,
        churn_from: 0,
    };
    if !hub.store.team_goal_add(&goal).map_err(|e| format!("{e:#}"))? {
        return Err("that thread has a goal already".into());
    }
    Ok(json!({"goal": {"id": goal.id, "title": title, "thread": thread}}))
}

/// The state of an item's newest ask as the delegation records say it.
fn record<'a>(rows: &'a [Delegation], ask: &str) -> Option<&'a Delegation> {
    rows.iter().find(|d| d.id == ask)
}

fn is_open(rows: &[Delegation], ask: &str) -> bool {
    record(rows, ask).is_some_and(|d| d.state == DelegationState::Open)
}

/// T4: `working`, `answered`, `needs you` (capped), `ended` (stopped), derived, never stored.
fn item_state(rows: &[Delegation], item: &TeamItem) -> &'static str {
    match item.asks.last().and_then(|a| record(rows, a)).map(|d| d.state) {
        Some(DelegationState::Open) => "working",
        Some(DelegationState::Answered) => "answered",
        Some(DelegationState::Capped) => "needs you",
        Some(DelegationState::Stopped) => "ended",
        _ => "unknown",
    }
}

fn frame(goal: &TeamGoal, title: &str, brief: &str) -> String {
    format!(
        "You are handed one item of the team goal \"{}\" (led by {}).\nItem: {title}\n\n{brief}\n\nWork in your own folder \
         with your own tools. Your answer goes to the lead: end it with one short line saying what you did, and where \
         (a PR, a file). Do not merge anything.",
        goal.title, goal.lead
    )
}

fn ask_name(goal: &str, item: &str) -> String {
    format!("team-{goal}-{item}")
}

/// T3 + G4: hands `member` an item as an ordinary `kith ask --bg`, then records the item and its ask in one transaction.
fn hand(
    hub: &Hub,
    asks: &dyn Asks,
    who: &RunIdentity,
    goal: &TeamGoal,
    member: &str,
    title: &str,
    brief: &str,
) -> Result<Value, String> {
    let (title, brief) = (clean(title, TITLE_MAX, "the title")?, clean(brief, TEXT_MAX, "the brief")?);
    held_back(goal)?;
    let room = hub.store.bot(&goal.room).ok().flatten().map(|r| r.config).ok_or("the room is gone")?;
    if member == who.agent {
        return Err("a lead does not hand work to itself".into());
    }
    member_bot(&hub.store, &room, member).ok_or("that is not an agent member of this room")?;
    let brief_hash = hash(&brief);
    let rows = asks.list()?;
    let items = hub.store.team_items(&goal.id).map_err(|e| format!("{e:#}"))?;
    let dup = items
        .iter()
        .any(|i| i.member == member && i.brief_hash == brief_hash && i.asks.last().is_some_and(|a| is_open(&rows, a)));
    if dup {
        return Err("the same brief is already open with that member".into());
    }
    let item_id = new_id("i");
    let ask = asks.start(&AskStart {
        lead: who.agent.clone(),
        member: member.to_owned(),
        name: ask_name(&goal.id, &item_id),
        project: goal.project.clone(),
        text: frame(goal, &title, &brief),
    })?;
    let now = now_ms();
    let item = TeamItem {
        id: item_id.clone(),
        goal: goal.id.clone(),
        member: member.to_owned(),
        title,
        brief_hash,
        asks: vec![ask.clone()],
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
    // The ask took a while to start: the room is checked again as the row is written, under the lock a join takes. A person
    // who came in meanwhile gets no item, and the ask just started ends.
    let joined = {
        let _members = crate::chat::group::membership_lock();
        let joined = !hub.store.room_open_people(&goal.room).is_empty();
        if !joined {
            hub.store.team_item_add(&item, now).map_err(|e| format!("{e:#}"))?;
        }
        joined
    };
    if joined {
        let _ = asks.end(std::slice::from_ref(&ask));
        return Err("a person is in the room".into());
    }
    reopen(&hub.store, goal);
    Ok(json!({"item": {"id": item_id, "ask": ask}}))
}

/// A stuck goal goes back to open when the lead (or a result) moves it (T2). Not one with a `stuck_reason` (G4's churn, a lead
/// that did not start): only Kai's line reopens that.
pub(super) fn reopen(store: &Store, goal: &TeamGoal) {
    if goal.state == "stuck" && goal.stuck_reason.is_none() {
        let _ = store.team_goal_move(&goal.id, &["stuck"], "open", None, now_ms());
    }
}

fn item_of(hub: &Hub, goal: &TeamGoal, id: &str) -> Result<TeamItem, String> {
    hub.store.team_item(id).filter(|i| i.goal == goal.id).ok_or_else(|| "no such item".to_owned())
}

/// A new ask on the item's own conversation, the newest last.
fn more(
    hub: &Hub,
    asks: &dyn Asks,
    who: &RunIdentity,
    goal: &TeamGoal,
    item: &str,
    text: &str,
) -> Result<Value, String> {
    held_back(goal)?;
    let item = item_of(hub, goal, item)?;
    let text = clean(text, TEXT_MAX, "the text")?;
    let ask = asks.start(&AskStart {
        lead: who.agent.clone(),
        member: item.member.clone(),
        name: ask_name(&goal.id, &item.id),
        project: goal.project.clone(),
        text: frame(goal, &item.title, &text),
    })?;
    // The ask took a while to start: the room is checked again as the row is written, as `hand` does.
    let joined = {
        let _members = crate::chat::group::membership_lock();
        let joined = !hub.store.room_open_people(&goal.room).is_empty();
        if !joined {
            hub.store.team_item_more(&item.id, &ask, now_ms()).map_err(|e| format!("{e:#}"))?;
        }
        joined
    };
    if joined {
        let _ = asks.end(std::slice::from_ref(&ask));
        return Err("a person is in the room".into());
    }
    reopen(&hub.store, goal);
    Ok(json!({"item": {"id": item.id, "ask": ask}}))
}

/// Ends the item's open asks. What the lead dropped needs no telling, so its asks are marked and no notice follows.
fn drop_item(hub: &Hub, asks: &dyn Asks, goal: &TeamGoal, item: &str) -> Result<Value, String> {
    let item = item_of(hub, goal, item)?;
    let rows = asks.list()?;
    let open: Vec<String> = item.asks.iter().filter(|a| is_open(&rows, a)).cloned().collect();
    if !open.is_empty() {
        asks.end(&open)?;
    }
    let now = now_ms();
    for ask in &item.asks {
        hub.store.team_mark(&item.id, ask, "dropped", now).map_err(|e| format!("{e:#}"))?;
    }
    hub.store.team_item_untrack(&item.id).map_err(|e| format!("{e:#}"))?;
    hub.store.team_goal_progress(&goal.id, now).map_err(|e| format!("{e:#}"))?;
    Ok(json!({"item": {"id": item.id}}))
}

/// T3 `track`: attaches a PR to an item, so the sweep reads it (T6.2). Refused on a goal held back, like `hand` and `more`.
/// The same PR again changes nothing; another PR replaces it and starts its keys again.
fn track(hub: &Hub, goal: &TeamGoal, item: &str, pr: &str) -> Result<Value, String> {
    held_back(goal)?;
    let item = item_of(hub, goal, item)?;
    let (owner, repo, number) = super::pr::parse_ref(pr)?;
    let pr = format!("{owner}/{repo}#{number}");
    // The room is checked as the row is written, under the lock a join takes (as `hand` does).
    let _members = crate::chat::group::membership_lock();
    if !hub.store.room_open_people(&goal.room).is_empty() {
        return Err("a person is in the room".into());
    }
    let changed = hub.store.team_item_track(&item.id, &pr, now_ms()).map_err(|e| format!("{e:#}"))?;
    if changed {
        reopen(&hub.store, goal);
    }
    Ok(json!({"item": {"id": item.id, "pr": pr}}))
}

/// T2: `done` only when nothing runs and every settled result reached the lead.
fn done(hub: &Hub, asks: &dyn Asks, goal: &TeamGoal, outcome: &str) -> Result<Value, String> {
    let outcome = clean(outcome, TEXT_MAX, "the outcome")?;
    let rows = asks.list()?;
    for item in hub.store.team_items(&goal.id).map_err(|e| format!("{e:#}"))? {
        for ask in &item.asks {
            if is_open(&rows, ask) {
                return Err(format!("item {} ({}) is still running: wait for it or drop it", item.id, item.title));
            }
            if !hub.store.team_ask_done(&item.id, ask) {
                return Err(format!(
                    "the result of item {} ({}) has not reached you yet: wait for it",
                    item.id, item.title
                ));
            }
        }
        if item.pr_in_flight() && !hub.store.team_item_ended(&item) {
            let pr = item.pr_ref.as_deref().unwrap_or_default();
            return Err(format!("item {}'s PR {pr} is still open: wait for it, or drop the item", item.id));
        }
    }
    let moved = hub
        .store
        .team_goal_move(&goal.id, &["open", "stuck"], "done", Some(&outcome), now_ms())
        .map_err(|e| format!("{e:#}"))?;
    if !moved {
        return Err("the goal is not open any more".into());
    }
    Ok(json!({"goal": {"id": goal.id, "state": "done"}}))
}

/// Posts the question as the lead's own line in the goal thread, and waits on Kai until his next line there.
fn ask_kai(hub: &Hub, who: &RunIdentity, goal: &TeamGoal, question: &str) -> Result<Value, String> {
    let question = clean(question, TEXT_MAX, "the question")?;
    let room = hub.store.bot(&goal.room).ok().flatten().map(|r| r.config).ok_or("the room is gone")?;
    let lead = member_bot(&hub.store, &room, &who.agent).ok_or("the lead is not in the room")?;
    let lane = Lane::in_thread(&goal.room, &goal.thread);
    let data = json!({"text": question, "author": lead.id, "final": true, "team": {"goal": goal.id}});
    let turn = hub.store.max_turn(&goal.room);
    // The room is checked, its gen read and the line written under one hold of the membership lock (then emit, inside
    // `add_entry_from`): a person who joins meanwhile is never shown the lead's question.
    let entry = {
        let _members = crate::chat::group::membership_lock();
        if !hub.store.room_open_people(&goal.room).is_empty() {
            return Err("a person is in the room".into());
        }
        let gen_now = hub.store.room_gen(&goal.room);
        hub.add_entry_from(&lane, EntryKind::Agent, turn, &data, Some(gen_now)).ok_or("the line could not be saved")?
    };
    hub.store.team_goal_waiting(&goal.id, true, entry.seq, now_ms()).map_err(|e| format!("{e:#}"))?;
    reopen(&hub.store, goal);
    Ok(json!({"goal": {"id": goal.id}}))
}

/// The goal as data: items with their derived state, and Kai's lines the lead has not answered.
fn show(hub: &Hub, asks: &dyn Asks, who: &RunIdentity, goal: &TeamGoal) -> Result<Value, String> {
    let rows = asks.list()?;
    let items: Vec<Value> = hub
        .store
        .team_items(&goal.id)
        .map_err(|e| format!("{e:#}"))?
        .iter()
        .map(|i| {
            let pr = i
                .pr_label()
                .map(|label| json!({"ref": i.pr_ref, "state": label, "head": i.pr_head, "checks": i.pr_checks}));
            json!({"id": i.id, "member": i.member, "title": i.title, "state": item_state(&rows, i),
                   "result": i.result, "asks": i.asks, "pr": pr})
        })
        .collect();
    let room = hub.store.bot(&goal.room).ok().flatten().map(|r| r.config);
    let lead_bot = room.and_then(|r| member_bot(&hub.store, &r, &who.agent)).map(|b| b.id);
    let answered = hub.store.team_newest_seq(&goal.room, &goal.thread, "agent", lead_bot.as_deref());
    let kai: Vec<Value> = hub
        .store
        .team_kai_lines(&goal.room, &goal.thread, answered)
        .map_err(|e| format!("{e:#}"))?
        .into_iter()
        .map(|(seq, text)| json!({"seq": seq, "text": text}))
        .collect();
    Ok(json!({
        "goal": {"id": goal.id, "title": goal.title, "state": goal.state, "project": goal.project},
        "items": items,
        "kaiLines": kai,
    }))
}

/// Kai's Stop (model v4): the goal is `dropped` under the goal lock, and every open item ask ends. The asks end whenever the
/// goal is dropped (just now or before), so a retry after a failed read or end finishes the job; an error is returned for it.
pub fn stop_goal(hub: &Hub, asks: &dyn Asks, goal_id: &str) -> Result<Value, String> {
    let goal = hub.store.team_goal(goal_id).ok_or("no such goal")?;
    let moved = hub
        .store
        .team_goal_move(&goal.id, &["open", "stuck", "paused"], "dropped", None, now_ms())
        .map_err(|e| format!("{e:#}"))?;
    let dropped = moved || goal.state == "dropped";
    if dropped {
        let rows = asks.list()?;
        let open: Vec<String> = hub
            .store
            .team_items(&goal.id)
            .map_err(|e| format!("{e:#}"))?
            .iter()
            .flat_map(|i| i.asks.iter())
            .filter(|a| is_open(&rows, a))
            .cloned()
            .collect();
        if !open.is_empty() {
            asks.end(&open)?;
        }
    }
    let state =
        if dropped { "dropped".to_owned() } else { hub.store.team_goal(&goal.id).map_or(goal.state, |g| g.state) };
    Ok(json!({"goal": {"id": goal.id, "state": state}, "changed": moved}))
}
