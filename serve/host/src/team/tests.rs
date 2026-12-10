//! Team agents: the token's scope, each verb's refusals, delivery once, done, dedupe and Stop. The asks are a map in memory
//! (`FakeAsks`); the chat store and the hub are real (in memory).

#![allow(clippy::unwrap_used, clippy::too_many_arguments)]

use super::asks::{AskStart, Asks};
use super::pr::{Gh, GhError, PrView};
use super::scope::{TeamScope, scope_for};
use super::verbs::{Verb, answer, stop_goal};
use crate::hub::Hub;
use crate::remote::identity::Identity;
use crate::runauth::{RunIdentity, TokenScope};
use crate::store::{BotConfig, EntryKind, Lane, Store, TeamGoal};
use kith_wire::kernel::{Delegation, DelegationState};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

pub(super) const ROOM: &str = "room";

#[derive(Default)]
pub(super) struct FakeAsks {
    pub(super) rows: Mutex<Vec<Delegation>>,
    pub(super) started: Mutex<Vec<AskStart>>,
    pub(super) ended: Mutex<Vec<String>>,
    pub(super) answers: Mutex<Vec<(String, String)>>,
    fail_end: Mutex<bool>,
    pub(super) on_start: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    /// The pids whose run is gone.
    pub(super) dead: Mutex<Vec<i64>>,
    pub(super) gh: FakeGh,
}

/// `gh pr view` as a script: what the next reads answer, and how many were made.
pub(super) struct FakeGh {
    pub(super) answer: Mutex<Result<PrView, GhError>>,
    pub(super) reads: Mutex<Vec<String>>,
}

impl Default for FakeGh {
    fn default() -> Self {
        Self { answer: Mutex::new(Err(GhError::Failed("no gh".into()))), reads: Mutex::new(Vec::new()) }
    }
}

impl FakeGh {
    pub(super) fn says(&self, answer: Result<PrView, GhError>) {
        *self.answer.lock().unwrap() = answer;
    }
    pub(super) fn count(&self) -> usize {
        self.reads.lock().unwrap().len()
    }
}

impl Gh for FakeGh {
    fn view(&self, owner: &str, repo: &str, number: u64) -> Result<PrView, GhError> {
        self.reads.lock().unwrap().push(format!("{owner}/{repo}#{number}"));
        self.answer.lock().unwrap().clone()
    }
}

impl FakeAsks {
    pub(super) fn settle(&self, id: &str, state: DelegationState, answer: &str) {
        for d in self.rows.lock().unwrap().iter_mut().filter(|d| d.id == id) {
            d.state = state;
        }
        self.answers.lock().unwrap().push((id.to_owned(), answer.to_owned()));
    }
}

impl Asks for FakeAsks {
    fn start(&self, req: &AskStart) -> Result<String, String> {
        if let Some(f) = self.on_start.lock().unwrap().as_ref() {
            f();
        }
        let id = format!("ask{}", self.started.lock().unwrap().len() + 1);
        self.started.lock().unwrap().push(req.clone());
        self.rows.lock().unwrap().push(Delegation {
            id: id.clone(),
            agent: req.member.clone(),
            name: Some(req.name.clone()),
            state: DelegationState::Open,
            ..Delegation::default()
        });
        Ok(id)
    }
    fn list(&self) -> Result<Vec<Delegation>, String> {
        Ok(self.rows.lock().unwrap().clone())
    }
    fn answer(&self, id: &str) -> Result<String, String> {
        self.answers.lock().unwrap().iter().find(|(i, _)| i == id).map(|(_, a)| a.clone()).ok_or("not settled".into())
    }
    fn gh(&self) -> Option<&dyn Gh> {
        Some(&self.gh)
    }
    fn alive(&self, pid: i64, _pid_ms: i64) -> bool {
        !self.dead.lock().unwrap().contains(&pid)
    }
    fn end(&self, ids: &[String]) -> Result<(), String> {
        if *self.fail_end.lock().unwrap() {
            return Err("kith ask failed".into());
        }
        for id in ids {
            self.ended.lock().unwrap().push(id.clone());
            for d in self.rows.lock().unwrap().iter_mut().filter(|d| d.id == *id) {
                d.state = DelegationState::Stopped;
            }
        }
        Ok(())
    }
}

pub(super) fn agent_bot(id: &str, agent: &str) -> BotConfig {
    serde_json::from_value(
        json!({"id": id, "name": agent, "backend": "claude", "cwd": "/tmp", "hqAgent": agent, "tasks": false}),
    )
    .unwrap()
}

pub(super) fn hub() -> Arc<Hub> {
    let dir = std::env::temp_dir().join(format!("kith-team-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    for (id, agent) in [("b-pm", "pm"), ("b-coder", "coder"), ("b-designer", "designer")] {
        store.save_bot(&agent_bot(id, agent)).unwrap();
    }
    let room: BotConfig = serde_json::from_value(json!({
        "id": ROOM, "name": "Build", "kind": "group", "members": ["b-pm", "b-coder", "b-designer"], "lead": "pm"
    }))
    .unwrap();
    store.save_bot(&room).unwrap();
    Hub::new(store, "t".into(), Identity::load_or_create(&dir).unwrap(), "t".into(), 0)
}

/// Kai's line on the main lane, the message a goal opens on.
pub(super) fn kai_says(hub: &Hub, text: &str) -> String {
    hub.add_entry(&Lane::main(ROOM), EntryKind::User, 1, &json!({"text": text})).unwrap().id
}

pub(super) fn lead_run(agent: &str, team: Option<TeamScope>) -> RunIdentity {
    RunIdentity {
        person: String::new(),
        agent: agent.into(),
        room: None,
        run_id: "r1".into(),
        scope: TokenScope::OwnerAsk,
        session: "run:o:s".into(),
        project: None,
        reply: None,
        members: vec![],
        trigger: None,
        interactive: false,
        schedule: None,
        owner_channel: false,
        team,
    }
}

pub(super) async fn call(hub: &Arc<Hub>, asks: &Arc<FakeAsks>, who: &RunIdentity, verb: Verb) -> Value {
    answer(hub, asks.clone(), who, verb).await
}

/// A goal opened by the lead on Kai's message, and the lead's run in its thread.
pub(super) async fn open(hub: &Arc<Hub>, asks: &Arc<FakeAsks>) -> (TeamGoal, RunIdentity) {
    let message = kai_says(hub, "make the login flow");
    let main = scope_for(&hub.store, "pm", &Lane::main(ROOM), Some(message.clone())).unwrap();
    assert_eq!(main.trigger.as_deref(), Some(message.as_str()));
    let opened =
        call(hub, asks, &lead_run("pm", Some(main)), Verb::Goal { title: "Login flow".into(), project: None }).await;
    assert_eq!(opened["ok"], true, "{opened}");
    assert_eq!(opened["goal"]["thread"], message.as_str(), "the goal lives on the message's own thread");
    let goal = hub.store.team_goal(opened["goal"]["id"].as_str().unwrap()).unwrap();
    let scope = scope_for(&hub.store, "pm", &Lane::in_thread(ROOM, &goal.thread), None).unwrap();
    (goal, lead_run("pm", Some(scope)))
}

pub(super) fn hand(member: &str, brief: &str) -> Verb {
    Verb::Hand { member: member.into(), title: "Fix login".into(), brief: brief.into() }
}

/// One pass of the sweep that only delivers: no wait for quiet, and a long gap before a kick is made again.
pub(super) async fn deliver(hub: &Arc<Hub>, asks: &Arc<FakeAsks>, rows: &Arc<Vec<Delegation>>, goal: &str) {
    let policy = super::sweep::Policy { quiet_after: i64::MAX / 2, rekick_gap: i64::MAX / 2, lost_after: 0 };
    let seen = hub.store.team_snapshot(&hub.store.team_goal(goal).unwrap());
    super::sweep::pass(hub, asks.clone(), rows.clone(), goal, seen, &policy, false).await;
}

#[test]
fn the_team_scope_is_the_leads_in_an_owner_only_room_and_nobody_elses() {
    let hub = hub();
    let main = Lane::main(ROOM);
    assert!(scope_for(&hub.store, "pm", &main, None).is_some_and(|s| s.goal.is_none() && s.thread.is_none()));
    assert!(scope_for(&hub.store, "coder", &main, None).is_none(), "a member is not the lead");
    assert!(scope_for(&hub.store, "pm", &Lane::main("b-pm"), None).is_none(), "the lead's own chat is no room");
    assert!(
        scope_for(&hub.store, "pm", &Lane::in_thread(ROOM, "t1"), None).is_none(),
        "a thread with no goal has no scope"
    );
    // A room without a lead behaves as today.
    let mut room = hub.store.bot(ROOM).unwrap().unwrap().config;
    room.lead = None;
    hub.store.save_bot(&room).unwrap();
    assert!(scope_for(&hub.store, "pm", &main, None).is_none());
    room.lead = Some("pm".into());
    hub.store.save_bot(&room).unwrap();
    // A person with an open stay ends it.
    hub.store.join_room_person(ROOM, "sam", &json!({"text": "Sam joined", "notice": "personJoined"})).unwrap();
    assert!(scope_for(&hub.store, "pm", &main, None).is_none(), "nothing team happens while a person is in the room");
}

#[test]
fn a_room_that_never_had_a_lead_still_deserializes() {
    let room: BotConfig = serde_json::from_value(json!({"id": "g", "name": "G", "kind": "group"})).unwrap();
    assert_eq!(room.lead, None);
}

#[tokio::test]
async fn every_verb_refuses_without_a_team_scope_and_for_a_non_lead() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    let verbs = || {
        vec![
            Verb::Goal { title: "t".into(), project: None },
            hand("coder", "do it"),
            Verb::More { item: "i".into(), text: "x".into() },
            Verb::Drop { item: "i".into() },
            Verb::Track { item: "i".into(), pr: "o/r#1".into() },
            Verb::Done { outcome: "x".into() },
            Verb::AskKai { question: "q".into() },
            Verb::Show,
        ]
    };
    for v in verbs() {
        let r = call(&hub, &asks, &lead_run("pm", None), v).await;
        assert_eq!(r["ok"], false, "no scope: {r}");
    }
    // A member that somehow holds the scope of the lead's goal is still not the lead.
    for v in verbs() {
        let r = call(&hub, &asks, &lead_run("coder", lead.team.clone()), v).await;
        assert_eq!(r["ok"], false, "not the lead: {r}");
    }
    assert!(asks.started.lock().unwrap().is_empty(), "nothing was started");
    assert_eq!(hub.store.team_items(&goal.id).unwrap().len(), 0);
}

#[tokio::test]
async fn hand_starts_an_ask_by_name_and_refuses_the_same_brief_while_it_is_open() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    let r = call(&hub, &asks, &lead, hand("coder", "fix the login bug")).await;
    assert_eq!(r["ok"], true, "{r}");
    let item = r["item"]["id"].as_str().unwrap();
    let started = asks.started.lock().unwrap()[0].clone();
    assert_eq!((started.lead.as_str(), started.member.as_str()), ("pm", "coder"));
    assert_eq!(started.name, format!("team-{}-{item}", goal.id), "named so a restart can adopt it");
    assert_eq!(hub.store.team_item(item).unwrap().asks, ["ask1"]);

    let again = call(&hub, &asks, &lead, hand("coder", "fix the login bug")).await;
    assert_eq!(again["ok"], false, "G4: the same brief with the same member while open: {again}");
    assert_eq!(asks.started.lock().unwrap().len(), 1);
    let other = call(&hub, &asks, &lead, hand("designer", "fix the login bug")).await;
    assert_eq!(other["ok"], true, "another member may have it");

    for bad in ["pm", "nobody", "bg_grok"] {
        let r = call(&hub, &asks, &lead, hand(bad, "x")).await;
        assert_eq!(r["ok"], false, "{bad} is no member to hand to: {r}");
    }
}

#[tokio::test]
async fn delivery_posts_notice_and_mark_once_and_done_waits_for_it() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    let item =
        call(&hub, &asks, &lead, hand("coder", "fix the login bug")).await["item"]["id"].as_str().unwrap().to_owned();

    let busy = call(&hub, &asks, &lead, Verb::Done { outcome: "all done".into() }).await;
    assert_eq!(busy["ok"], false, "an item still runs: {busy}");

    asks.settle("ask1", DelegationState::Answered, "Fixed it.\nPR #12");
    let undelivered = call(&hub, &asks, &lead, Verb::Done { outcome: "all done".into() }).await;
    assert_eq!(undelivered["ok"], false, "a settled result the lead has not been told: {undelivered}");

    let rows = Arc::new(asks.list().unwrap());
    deliver(&hub, &asks, &rows, &goal.id).await;
    let lane = Lane::in_thread(ROOM, &goal.thread);
    let notices = || {
        hub.store
            .thread(ROOM, &goal.thread, 50)
            .unwrap()
            .into_iter()
            .filter(|e| e.data["team"]["item"] == item.as_str())
            .collect::<Vec<_>>()
    };
    assert_eq!(notices().len(), 1);
    let n = &notices()[0];
    assert_eq!(n.kind, "notice");
    assert!(n.data["text"].as_str().unwrap().contains("coder finished Fix login: PR #12"), "{}", n.data);
    assert_eq!(hub.store.origin_gen(&n.id), None, "no origin_gen: no person is ever shown it");
    assert_eq!(n.thread_id.as_deref(), Some(goal.thread.as_str()));
    assert_eq!(super::deliver::tests_seen::kicks(&goal.id).len(), 1, "one kick with the notice");
    let _ = lane;

    // A second pass writes nothing and kicks nothing.
    deliver(&hub, &asks, &rows, &goal.id).await;
    assert_eq!(notices().len(), 1);
    assert_eq!(super::deliver::tests_seen::kicks(&goal.id).len(), 1);

    let done = call(&hub, &asks, &lead, Verb::Done { outcome: "login works".into() }).await;
    assert_eq!(done["ok"], true, "{done}");
    assert_eq!(done["goal"]["state"], "done");
    let after = call(&hub, &asks, &lead, hand("coder", "one more")).await;
    assert_eq!(after["ok"], false, "no item after done: {after}");
}

#[tokio::test]
async fn delivery_posts_nothing_while_a_person_is_in_the_room() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    call(&hub, &asks, &lead, hand("coder", "fix the login bug")).await;
    asks.settle("ask1", DelegationState::Answered, "done");
    hub.store.join_room_person(ROOM, "sam", &json!({"text": "Sam joined", "notice": "personJoined"})).unwrap();
    let rows = Arc::new(asks.list().unwrap());
    deliver(&hub, &asks, &rows, &goal.id).await;
    assert_eq!(super::deliver::tests_seen::kicks(&goal.id).len(), 0);
    assert!(hub.store.team_items(&goal.id).unwrap().iter().all(|i| !hub.store.team_ask_done(&i.id, "ask1")));
}

#[tokio::test]
async fn drop_ends_the_ask_and_stop_ends_every_open_one() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    let a = call(&hub, &asks, &lead, hand("coder", "one")).await["item"]["id"].as_str().unwrap().to_owned();
    call(&hub, &asks, &lead, hand("designer", "two")).await;
    let dropped = call(&hub, &asks, &lead, Verb::Drop { item: a }).await;
    assert_eq!(dropped["ok"], true, "{dropped}");
    assert_eq!(*asks.ended.lock().unwrap(), ["ask1"]);

    let stopped = stop_goal(&hub, asks.as_ref(), &goal.id).unwrap();
    assert_eq!(stopped["goal"]["state"], "dropped");
    assert_eq!(*asks.ended.lock().unwrap(), ["ask1", "ask2"], "the still-open ask ends with the goal");
    assert_eq!(hub.store.team_goal(&goal.id).unwrap().state, "dropped");
    let after = call(&hub, &asks, &lead, hand("coder", "three")).await;
    assert_eq!(after["ok"], false, "a dropped goal takes no item: {after}");
}

#[tokio::test]
async fn show_gives_items_and_kais_unanswered_lines_and_ask_kai_posts_the_question() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    call(&hub, &asks, &lead, hand("coder", "fix")).await;
    let lane = Lane::in_thread(ROOM, &goal.thread);
    hub.add_entry(&lane, EntryKind::User, 2, &json!({"text": "any news?"})).unwrap();
    let shown = call(&hub, &asks, &lead, Verb::Show).await;
    assert_eq!(shown["goal"]["title"], "Login flow");
    assert_eq!(shown["items"][0]["state"], "working");
    assert_eq!(shown["kaiLines"][0]["text"], "any news?");
    let asked = call(&hub, &asks, &lead, Verb::AskKai { question: "which provider?".into() }).await;
    assert_eq!(asked["ok"], true, "{asked}");
    assert!(hub.store.team_goal(&goal.id).unwrap().waiting_on_kai);
    let lines = hub.store.thread(ROOM, &goal.thread, 50).unwrap();
    assert!(lines.iter().any(|e| e.data["text"] == "which provider?" && e.data["author"] == "b-pm"));
}

#[test]
fn the_owner_sets_the_lead_and_an_edit_of_the_room_cannot() {
    use super::api::set_lead;
    let hub = hub();
    let lead = || hub.store.bot(ROOM).unwrap().unwrap().config.lead;
    assert_eq!(set_lead(&hub, ROOM, Some("coder")).unwrap().as_deref(), Some("coder"));
    assert!(set_lead(&hub, ROOM, Some("nobody")).is_err(), "only a member agent can lead");
    assert!(set_lead(&hub, "b-pm", Some("pm")).is_err(), "only a room has a lead");
    hub.update_bot(&json!({"id": ROOM, "lead": "designer", "name": "Build 2"})).unwrap();
    assert_eq!(lead().as_deref(), Some("coder"), "updateBot never changes the lead");
    hub.update_bot(&json!({"id": ROOM, "members": ["b-pm", "b-designer"]})).unwrap();
    assert_eq!(lead(), None, "a lead taken out of the room stops leading");
    assert_eq!(set_lead(&hub, ROOM, Some("pm")).unwrap().as_deref(), Some("pm"));
    assert_eq!(set_lead(&hub, ROOM, None).unwrap(), None);
    assert_eq!(lead(), None);
}

#[tokio::test]
async fn a_stop_whose_end_failed_is_finished_by_a_retry() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    call(&hub, &asks, &lead, hand("coder", "one")).await;
    *asks.fail_end.lock().unwrap() = true;
    assert!(stop_goal(&hub, asks.as_ref(), &goal.id).is_err(), "the end failed: the caller hears it");
    assert_eq!(hub.store.team_goal(&goal.id).unwrap().state, "dropped");
    assert!(asks.ended.lock().unwrap().is_empty());
    *asks.fail_end.lock().unwrap() = false;
    stop_goal(&hub, asks.as_ref(), &goal.id).unwrap();
    assert_eq!(*asks.ended.lock().unwrap(), ["ask1"], "a retry ends the asks of an already dropped goal");
}

#[tokio::test]
async fn a_person_who_joins_while_an_ask_starts_gets_no_item_and_the_ask_ends() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    let h = hub.clone();
    *asks.on_start.lock().unwrap() = Some(Box::new(move || {
        h.store.join_room_person(ROOM, "sam", &json!({"text": "Sam joined", "notice": "personJoined"})).unwrap();
    }));
    let r = call(&hub, &asks, &lead, hand("coder", "fix")).await;
    assert_eq!(r["ok"], false, "{r}");
    assert_eq!(hub.store.team_items(&goal.id).unwrap().len(), 0);
    assert_eq!(*asks.ended.lock().unwrap(), ["ask1"]);
}

#[tokio::test]
async fn the_lead_cannot_change_while_a_goal_is_live_and_a_replaced_lead_loses_its_verbs() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, lead) = open(&hub, &asks).await;
    assert!(super::api::set_lead(&hub, ROOM, Some("coder")).is_err(), "a goal is in progress");
    assert!(super::api::set_lead(&hub, ROOM, None).is_err());
    // Nor by a write that skipped those checks: the store refuses it under the lock the goal insert takes (S6).
    let mut room = hub.store.bot(ROOM).unwrap().unwrap().config;
    for other in [Some("coder".to_owned()), None] {
        room.lead = other;
        assert!(hub.store.save_bot(&room).is_err(), "the store refuses a lead change while a goal is live");
    }
    assert_eq!(hub.store.bot(ROOM).unwrap().unwrap().config.lead.as_deref(), Some("pm"));
    let r = call(&hub, &asks, &lead, Verb::Show).await;
    assert_eq!(r["ok"], true, "{r}");
    // Once the goal is over the lead can change, and a token minted before it no longer works.
    stop_goal(&hub, asks.as_ref(), &goal.id).unwrap();
    assert_eq!(super::api::set_lead(&hub, ROOM, Some("coder")).unwrap().as_deref(), Some("coder"));
    let r = call(&hub, &asks, &lead, Verb::Show).await;
    assert_eq!(r["ok"], false, "{r}");
}

/// S6, the other half: a goal whose lead lost the room between `is_lead` and the insert is not written.
#[test]
fn a_goal_is_not_written_for_an_agent_that_no_longer_leads_the_room() {
    let hub = hub();
    let message = kai_says(&hub, "make the login flow");
    super::api::set_lead(&hub, ROOM, None).unwrap();
    let goal = TeamGoal {
        id: "g1".into(),
        room: ROOM.into(),
        thread: message,
        topic: None,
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
    assert!(hub.store.team_goal_add(&goal).is_err(), "pm no longer leads");
    assert_eq!(hub.store.team_goals_live().unwrap(), []);
}

/// S6: the owner takes the lead out of the room while the lead opens a goal, both at once, many times over. Never a live
/// goal in a room whose lead is not the goal's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn taking_the_lead_out_while_it_opens_a_goal_never_leaves_a_live_goal_without_its_lead() {
    for _ in 0..40 {
        let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
        let message = kai_says(&hub, "make the login flow");
        let main = scope_for(&hub.store, "pm", &Lane::main(ROOM), Some(message)).unwrap();
        let who = lead_run("pm", Some(main));
        let opening = {
            let (hub, asks) = (hub.clone(), asks.clone());
            tokio::spawn(
                async move { call(&hub, &asks, &who, Verb::Goal { title: "Login".into(), project: None }).await },
            )
        };
        let edit = {
            let hub = hub.clone();
            tokio::task::spawn_blocking(move || {
                hub.update_bot(&json!({"id": ROOM, "members": ["b-coder", "b-designer"]}))
            })
        };
        let (opened, edited) = (opening.await.unwrap(), edit.await.unwrap());
        let lead = hub.store.bot(ROOM).unwrap().unwrap().config.lead;
        let live = hub.store.team_goals_live().unwrap();
        assert!(
            live.iter().all(|g| lead.as_deref() == Some(g.lead.as_str())),
            "live goal without its lead: lead {lead:?}, goals {live:?}, opened {opened}, edit ok {}",
            edited.is_ok()
        );
        // Exactly one of the two went through.
        assert_ne!(opened["ok"] == true, edited.is_ok(), "opened {opened}, edit {edited:?}");
    }
}

#[test]
fn a_goal_opens_only_on_a_line_the_owner_opened_a_conversation_with() {
    let hub = hub();
    assert_eq!(super::scope::owner_trigger(&hub.store, None), None);
    assert_eq!(super::scope::owner_trigger(&hub.store, Some("no-such-conversation")), None);
}

#[test]
fn a_kick_queued_before_a_person_joins_does_not_start_its_turn() {
    use crate::chat::room_turn::RoomBasis;
    let hub = hub();
    // The basis the kick carries is the owner-level room as it was when it was queued.
    let queued = RoomBasis::read(&hub.store, ROOM);
    assert!(RoomBasis::read(&hub.store, ROOM).still_composed_for(Some(&queued), false), "an unchanged room starts it");
    hub.store.join_room_person(ROOM, "sam", &json!({"text": "Sam joined", "notice": "personJoined"})).unwrap();
    let now = RoomBasis::read(&hub.store, ROOM);
    assert!(!now.still_composed_for(Some(&queued), false), "begin_room_turn refuses it: the room's people changed");
    assert!(!now.still_composed_for(Some(&queued), true));
}

#[tokio::test]
async fn an_edit_that_takes_the_lead_out_of_the_room_is_refused_while_a_goal_is_live() {
    let (hub, asks) = (hub(), Arc::new(FakeAsks::default()));
    let (goal, _lead) = open(&hub, &asks).await;
    let r = hub.update_bot(&json!({"id": ROOM, "members": ["b-coder", "b-designer"]}));
    assert!(r.is_err(), "pm leads a goal in progress");
    let room = hub.store.bot(ROOM).unwrap().unwrap().config;
    assert_eq!((room.lead.as_deref(), room.members.len()), (Some("pm"), 3), "nothing changed");
    stop_goal(&hub, asks.as_ref(), &goal.id).unwrap();
    hub.update_bot(&json!({"id": ROOM, "members": ["b-coder", "b-designer"]})).unwrap();
    assert_eq!(hub.store.bot(ROOM).unwrap().unwrap().config.lead, None);
}
