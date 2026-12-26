//! The follow-up rules: caps, the idempotent key, who may set one and who counts as the owner asking, an edit voiding a row's
//! powers, and every ending the sweep makes. The core is a map in memory; the chat store is a real (in-memory) one.

#![allow(clippy::unwrap_used, clippy::too_many_arguments)]

use super::jobs::Jobs;
use super::sweep::{mark_fired, still_valid, sweep_once};
use super::*;
use crate::store::{EntryKind, Lane, Store};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Mutex;

const NOW: i64 = 1_800_000_000_000;
const MIN: i64 = 60_000;
const HOUR: i64 = 60 * MIN;
const DAY: i64 = 24 * HOUR;

#[derive(Default)]
struct Fake {
    on: bool,
    jobs: Mutex<HashMap<String, Vec<Value>>>,
    refuse_put: bool,
    /// What the agent's own file names; none: unreadable.
    harness: Option<&'static str>,
}

impl Fake {
    fn new() -> Self {
        Self { on: true, ..Self::default() }
    }

    fn edit(&self, agent: &str, id: &str, key: &str, value: &Value) {
        for j in self.jobs.lock().unwrap().get_mut(agent).unwrap() {
            if j["id"] == id {
                j[key] = value.clone();
            }
        }
    }

    fn ids(&self, agent: &str) -> Vec<String> {
        self.jobs
            .lock()
            .unwrap()
            .get(agent)
            .map_or(vec![], |j| j.iter().map(|j| j["id"].as_str().unwrap().into()).collect())
    }
}

impl Jobs for Fake {
    fn on(&self) -> bool {
        self.on
    }
    fn harness(&self, _agent: &str) -> Option<String> {
        self.harness.map(str::to_owned)
    }
    fn list(&self, agent: &str) -> Result<Option<Vec<Value>>, String> {
        Ok(Some(self.jobs.lock().unwrap().get(agent).cloned().unwrap_or_default()))
    }
    fn put(&self, agent: &str, params: &Value) -> Result<(), String> {
        if self.refuse_put {
            return Err("no".into());
        }
        let mut all = self.jobs.lock().unwrap();
        let list = all.entry(agent.to_owned()).or_default();
        list.retain(|j| j["id"] != params["id"]);
        list.push(params.clone());
        Ok(())
    }
    fn drop_job(&self, agent: &str, id: &str) -> Result<(), String> {
        if let Some(l) = self.jobs.lock().unwrap().get_mut(agent) {
            l.retain(|j| j["id"] != id);
        }
        Ok(())
    }
}

fn store() -> Store {
    let s = Store::open(std::path::Path::new(":memory:")).unwrap();
    for (id, extra) in [("b", ""), ("sam", r#","person":"sam""#), ("room", r#","kind":"group","members":["b"]"#)] {
        s.exec_for_test(&format!(
            r#"INSERT INTO bots(id, rev, config) VALUES('{id}', 1, '{{"id":"{id}","name":"{id}","backend":"claude","cwd":"/"{extra}}}');"#
        ));
    }
    s
}

fn who(session: &str) -> Who<'_> {
    Who {
        agent: "personal",
        run_id: "r1",
        session,
        interactive: false,
        schedule: None,
        owner_channel: false,
        owner: true,
        room: false,
    }
}

fn req(at: i64, key: &str) -> Request {
    Request {
        at,
        reason: "check the backup".into(),
        task: "look at the backup and say if it ran".into(),
        key: Some(key.into()),
        topic: None,
        urgent: false,
        self_only: false,
        expires: None,
        until_card: None,
    }
}

const AGENT_RUN: &str = "run:o:abc-claude-session";
const APP_RUN: &str = "run:o:acp:b:";

fn owner_says(s: &Store, text: &str) -> String {
    s.insert_entry(&Lane::main("b"), EntryKind::User, 1, &json!({"text": text})).unwrap().id
}

#[test]
fn an_agent_run_sets_one_and_the_job_is_an_ordinary_once_job() {
    let (s, c) = (store(), Fake::new());
    let made = create(&s, &c, &who(AGENT_RUN), &req(NOW + HOUR, "k1"), NOW).unwrap();
    assert!(!made.owner_requested);
    assert_eq!(made.job_id, job_id("personal", "k1"));
    let job = &c.jobs.lock().unwrap()["personal"][0];
    assert_eq!(job["trigger"], json!({"type": "once", "at": NOW + HOUR}));
    assert_eq!(job["name"], "check the backup");
    assert!(job.get("person").is_none(), "no person: it runs as the owner");
    let row = s.fu_get(&made.id).unwrap();
    assert_eq!((row.state.as_str(), row.set_by_kind.as_str()), ("set", "agent"));
    assert_eq!(row.task_hash, task_hash("look at the backup and say if it ran"));
}

#[test]
fn the_same_key_replaces_and_does_not_count_twice() {
    let (s, c) = (store(), Fake::new());
    let first = create(&s, &c, &who(AGENT_RUN), &req(NOW + HOUR, "k"), NOW).unwrap();
    let second = create(&s, &c, &who(AGENT_RUN), &req(NOW + 2 * HOUR, "k"), NOW + MIN).unwrap();
    assert!(second.replaced && first.job_id == second.job_id);
    assert_eq!(c.ids("personal").len(), 1);
    assert_eq!(s.fu_pending("personal").unwrap().len(), 1);
    assert_eq!(s.fu_get(&first.id).unwrap().ended_kind.as_deref(), Some("replaced"));
}

#[test]
fn agent_set_follow_ups_have_the_owners_pending_cap_and_no_daily_count() {
    let (s, c) = (store(), Fake::new());
    for i in 0..50 {
        create(&s, &c, &who(AGENT_RUN), &req(NOW + HOUR, &format!("k{i}")), NOW).unwrap();
    }
    assert_eq!(create(&s, &c, &who(AGENT_RUN), &req(NOW + HOUR, "k50"), NOW).unwrap_err().reason, "cap");
    // Cancelling frees a place, and a run that is not a follow-up's has no daily count: 50 more are fine.
    for r in s.fu_pending("personal").unwrap() {
        cancel_by_agent(&s, &c, &who(AGENT_RUN), &r.id, NOW).unwrap();
    }
    for i in 50..100 {
        create(&s, &c, &who(AGENT_RUN), &req(NOW + HOUR, &format!("k{i}")), NOW).unwrap();
    }
}

#[test]
fn a_follow_ups_own_run_may_set_twenty_a_day_and_no_more() {
    let (s, c) = (store(), Fake::new());
    let run = "run:o:schedule:personal:fu-abc:claude";
    for i in 0..20 {
        create(&s, &c, &who(run), &req(NOW + HOUR, &format!("k{i}")), NOW).unwrap();
        for r in s.fu_pending("personal").unwrap() {
            cancel_by_agent(&s, &c, &who(AGENT_RUN), &r.id, NOW).unwrap();
        }
    }
    assert_eq!(create(&s, &c, &who(run), &req(NOW + HOUR, "z"), NOW).unwrap_err().reason, "cap");
    assert!(create(&s, &c, &who(AGENT_RUN), &req(NOW + HOUR, "z"), NOW).is_ok(), "another run is not counted");
    assert!(create(&s, &c, &who(run), &req(NOW + DAY + HOUR, "z2"), NOW + DAY + MIN).is_ok(), "a day later");
}

#[test]
fn agent_set_times_that_are_too_soon_or_far_are_refused() {
    let (s, c) = (store(), Fake::new());
    assert_eq!(create(&s, &c, &who(AGENT_RUN), &req(NOW + MIN / 2, "a"), NOW).unwrap_err().reason, "past");
    assert_eq!(create(&s, &c, &who(AGENT_RUN), &req(NOW - HOUR, "a"), NOW).unwrap_err().reason, "past");
    assert_eq!(create(&s, &c, &who(AGENT_RUN), &req(NOW + 401 * DAY, "a"), NOW).unwrap_err().reason, "horizon");
    assert!(create(&s, &c, &who(AGENT_RUN), &req(NOW + 399 * DAY, "a"), NOW).is_ok());
}

#[test]
fn the_owner_asking_in_an_app_chat_is_decided_by_the_host() {
    let (s, c) = (store(), Fake::new());
    // No message of the owner's in the chat: the agent's own run, whatever it says.
    let mut r = req(NOW + 3 * MIN, "far");
    assert!(!create(&s, &c, &who(APP_RUN), &r, NOW).unwrap().owner_requested);
    let entry = owner_says(&s, "remind me the night before check-in");
    r.at = NOW + 4 * MIN;
    let made = create(&s, &c, &who(APP_RUN), &r, NOW).unwrap();
    assert!(made.owner_requested);
    let row = s.fu_get(&made.id).unwrap();
    assert_eq!((row.set_by_kind.as_str(), row.source_entry.as_deref()), ("owner_app", Some(entry.as_str())));
    assert_eq!(row.source_excerpt.as_deref(), Some("remind me the night before check-in"));
    assert_eq!(row.source_chat.as_deref(), Some("b"));
    // The agent saying "self" can only keep the plain rules.
    let mut mine = req(NOW + 3 * MIN, "mine");
    mine.self_only = true;
    assert!(!create(&s, &c, &who(APP_RUN), &mine, NOW).unwrap().owner_requested);
}

#[test]
fn a_message_that_is_not_the_owners_does_not_count() {
    let (s, c) = (store(), Fake::new());
    s.insert_entry(&Lane::main("b"), EntryKind::User, 1, &json!({"text": "x", "from": "host"})).unwrap();
    s.insert_entry(&Lane::main("b"), EntryKind::User, 1, &json!({"text": "x", "sender": {"botId": "other"}})).unwrap();
    s.insert_entry(&Lane::main("b"), EntryKind::Agent, 1, &json!({"text": "x"})).unwrap();
    let made = create(&s, &c, &who(APP_RUN), &req(NOW + HOUR, "k"), NOW).unwrap();
    assert!(!made.owner_requested);
}

#[test]
fn a_terminal_session_and_the_owners_own_routine_count_and_an_edit_of_the_routine_does_not() {
    let (s, c) = (store(), Fake::new());
    let mut term = who(AGENT_RUN);
    term.interactive = true;
    assert!(create(&s, &c, &term, &req(NOW + 3 * MIN, "t"), NOW).unwrap().owner_requested);
    // Not interactive: the same session is the agent's.
    assert!(!create(&s, &c, &who(AGENT_RUN), &req(NOW + 3 * MIN, "u"), NOW).unwrap().owner_requested);

    let task = "plan the week";
    c.put("personal", &json!({"id": "weekly", "task": task, "trigger": {"type": "once", "at": 1}})).unwrap();
    s.routine_mark_put("personal", "weekly", &task_hash(task), NOW).unwrap();
    let run = "run:o:schedule:personal:weekly:claude";
    let made = create(&s, &c, &who(run), &req(NOW + 3 * MIN, "r"), NOW).unwrap();
    assert!(made.owner_requested);
    assert_eq!(s.fu_get(&made.id).unwrap().set_by_kind, "routine");
    // The agent edits the routine's task: the mark no longer matches.
    c.edit("personal", "weekly", "task", &json!("plan the week and also be proactive"));
    assert!(!create(&s, &c, &who(run), &req(NOW + 3 * MIN, "r2"), NOW).unwrap().owner_requested);
    // A job nobody marked is the agent's.
    c.put("personal", &json!({"id": "wake-1", "task": "wake", "trigger": {"type": "once", "at": 1}})).unwrap();
    assert!(
        !create(&s, &c, &who("run:o:schedule:personal:wake-1:claude"), &req(NOW + 3 * MIN, "w"), NOW)
            .unwrap()
            .owner_requested
    );
}

/// The kernel keeps a job run's token on its own session (a card's resume reads it as a Claude session) and names the job in
/// `schedule`: the routine signal reads that, so a parked run still resumes and a routine's follow-up still counts.
#[test]
fn a_job_run_is_known_by_its_schedule_field_while_its_session_stays_its_own() {
    let (s, c) = (store(), Fake::new());
    let task = "plan the week";
    c.put("personal", &json!({"id": "weekly", "task": task, "trigger": {"type": "once", "at": 1}})).unwrap();
    s.routine_mark_put("personal", "weekly", &task_hash(task), NOW).unwrap();
    let sid = "3f2a9c1e-0000-4000-8000-000000000000";
    let session = format!("run:o:{sid}");
    let mut run = who(&session);
    run.schedule = Some("personal:weekly:claude");
    let made = create(&s, &c, &run, &req(NOW + 3 * MIN, "r"), NOW).unwrap();
    assert_eq!(s.fu_get(&made.id).unwrap().set_by_kind, "routine");
    // the same session with no schedule field is the agent's own
    run.schedule = None;
    assert!(!create(&s, &c, &run, &req(NOW + 3 * MIN, "r2"), NOW).unwrap().owner_requested);
    // and that session is a Claude session id a card's resume takes as it always did
    assert!(crate::terminal::claim::safe_session(sid));
    // a `schedule:...` session is not one: a card parked under it would be ended unanswered (cards/resume.rs), which is why the
    // job rides beside the session and not in it
    assert!(!crate::terminal::claim::safe_session("schedule:personal:weekly:claude"));
}

#[test]
fn guest_bot_room_and_group_chat_are_refused() {
    let (s, c) = (store(), Fake::new());
    let mut guest = who(AGENT_RUN);
    guest.owner = false;
    assert_eq!(create(&s, &c, &guest, &req(NOW + HOUR, "k"), NOW).unwrap_err().reason, "not-owner");
    let mut room = who(AGENT_RUN);
    room.room = true;
    assert_eq!(create(&s, &c, &room, &req(NOW + HOUR, "k"), NOW).unwrap_err().reason, "room");
    assert_eq!(create(&s, &c, &who("run:o:acp:room:"), &req(NOW + HOUR, "k"), NOW).unwrap_err().reason, "room");
    assert_eq!(create(&s, &c, &who("run:o:acp:sam:"), &req(NOW + HOUR, "k"), NOW).unwrap_err().reason, "not-owner");
    let off = Fake { on: false, ..Fake::default() };
    assert_eq!(create(&s, &off, &who(AGENT_RUN), &req(NOW + HOUR, "k"), NOW).unwrap_err().reason, "schedules-off");
    assert!(c.ids("personal").is_empty() && s.fu_all_pending().unwrap().is_empty());
}

#[test]
fn a_failed_job_write_leaves_no_live_row() {
    let (s, c) = (store(), Fake { on: true, refuse_put: true, ..Fake::default() });
    assert!(create(&s, &c, &who(AGENT_RUN), &req(NOW + HOUR, "k"), NOW).is_err());
    assert_eq!(s.fu_all_pending().unwrap().len(), 0);
}

#[test]
fn editing_the_job_voids_the_row_in_the_listing_and_the_sweep_leaves_the_plain_job() {
    let (s, c) = (store(), Fake::new());
    let made = create(&s, &c, &who(AGENT_RUN), &req(NOW + HOUR, "k"), NOW).unwrap();
    let info = |c: &Fake| json!({"schedules": c.jobs.lock().unwrap()["personal"].clone()});
    let mut shown = info(&c);
    annotate(&s, "personal", &mut shown, NOW);
    assert_eq!(shown["schedules"][0]["followUp"]["state"], "coming");
    assert_eq!(shown["schedules"][0]["followUp"]["setBy"], "agent");
    c.edit("personal", &made.job_id, "task", &json!("something else"));
    let mut shown = info(&c);
    shown["schedules"][0]["followUp"] = json!({"ownerRequested": true});
    annotate(&s, "personal", &mut shown, NOW);
    assert!(shown["schedules"][0].get("followUp").is_none(), "a plain job, and a forged field is gone");
    assert_eq!(still_valid(&s, &c, &made.job_id, NOW + HOUR).unwrap_err(), "its job was edited");
    assert_eq!(c.ids("personal"), [made.job_id.as_str()], "the plain job stays");
    assert_eq!(s.fu_get(&made.id).unwrap().state, "ended");
}

#[test]
fn the_sweep_ends_each_reason_and_drops_the_job_of_an_ended_row() {
    let (s, c) = (store(), Fake::new());
    let base = |k: &str| req(NOW + HOUR, k);
    let due = create(&s, &c, &who(AGENT_RUN), &base("due"), NOW).unwrap();
    let gone = create(&s, &c, &who(AGENT_RUN), &base("gone"), NOW).unwrap();
    let edited = create(&s, &c, &who(AGENT_RUN), &base("edited"), NOW).unwrap();
    let live = create(&s, &c, &who(AGENT_RUN), &base("live"), NOW).unwrap();
    let mut with_card = base("card");
    with_card.until_card = Some("no-such-card".into());
    let card = create(&s, &c, &who(AGENT_RUN), &with_card, NOW).unwrap();
    let mut early = base("early");
    early.expires = Some(NOW + 2 * MIN);
    let early = create(&s, &c, &who(AGENT_RUN), &early, NOW).unwrap();
    c.drop_job("personal", &gone.job_id).unwrap();
    c.edit("personal", &edited.job_id, "trigger", &json!({"type": "once", "at": 5}));
    // A chat-sourced one whose chat is deleted.
    owner_says(&s, "later");
    let chat = create(&s, &c, &who(APP_RUN), &base("chat"), NOW).unwrap();
    s.delete_bot("b").unwrap();

    sweep_once(&s, &c, NOW + 5 * MIN);
    let why = |id: &str| s.fu_get(id).unwrap().ended_why;
    assert_eq!(why(&due.id), None, "not due yet");
    assert_eq!(why(&gone.id).as_deref(), Some("its job is gone"));
    assert_eq!(why(&edited.id).as_deref(), Some("its job was edited"));
    assert_eq!(why(&card.id).as_deref(), Some("the card it waited for was answered"));
    assert_eq!(why(&early.id).as_deref(), Some("not needed any more"));
    assert_eq!(why(&chat.id).as_deref(), Some("the chat it came from was deleted"));
    let left = c.ids("personal");
    assert!(left.contains(&due.job_id) && left.contains(&live.job_id) && left.contains(&edited.job_id));
    for dropped in [&card.job_id, &early.job_id, &chat.job_id] {
        assert!(!left.contains(dropped), "the job of an ended row is dropped");
    }

    // Past its time and grace: ended as missed, job dropped.
    sweep_once(&s, &c, NOW + HOUR + 3 * HOUR);
    assert_eq!(why(&due.id).as_deref(), Some("missed: its time passed"));
    assert!(!c.ids("personal").contains(&due.job_id));
}

#[test]
fn a_cancel_by_the_owner_ends_the_row_and_a_crash_before_it_is_repaired_by_the_sweep() {
    let (s, c) = (store(), Fake::new());
    let made = create(&s, &c, &who(AGENT_RUN), &req(NOW + HOUR, "k"), NOW).unwrap();
    // The job was dropped (Routines' remove), the host crashed before the row: no live job for a live row.
    c.drop_job("personal", &made.job_id).unwrap();
    cancelled_by_owner(&s, "personal", &made.job_id, NOW + MIN);
    let row = s.fu_get(&made.id).unwrap();
    assert_eq!((row.ended_kind.as_deref(), row.ended_why.as_deref()), (Some("cancelled"), Some("cancelled by Kai")));
    let other = create(&s, &c, &who(AGENT_RUN), &req(NOW + HOUR, "k2"), NOW).unwrap();
    // Another job keeps the list non-empty: an empty list is read as unreadable, not as everything gone.
    c.put("personal", &json!({"id": "plain", "task": "t", "trigger": {"type": "once", "at": 1}})).unwrap();
    c.drop_job("personal", &other.job_id).unwrap();
    sweep_once(&s, &c, NOW + MIN);
    assert_eq!(s.fu_get(&other.id).unwrap().state, "ended");
}

#[test]
fn a_setting_row_a_crash_left_is_settled() {
    let (s, c) = (store(), Fake::new());
    let made = create(&s, &c, &who(AGENT_RUN), &req(NOW + HOUR, "k"), NOW).unwrap();
    // Put the row back to `setting`, as a crash after the put but before the mark leaves it.
    s.exec_for_test(&format!("UPDATE follow_ups SET state = 'setting', set_at = NULL WHERE id = '{}'", made.id));
    sweep_once(&s, &c, NOW + MIN);
    assert_eq!(s.fu_get(&made.id).unwrap().state, "setting", "young: left alone");
    sweep_once(&s, &c, NOW + 5 * MIN);
    assert_eq!(s.fu_get(&made.id).unwrap().state, "set");
    // And one whose job never made it.
    let lost = create(&s, &c, &who(AGENT_RUN), &req(NOW + HOUR, "k2"), NOW).unwrap();
    c.drop_job("personal", &lost.job_id).unwrap();
    s.exec_for_test(&format!("UPDATE follow_ups SET state = 'setting', set_at = NULL WHERE id = '{}'", lost.id));
    sweep_once(&s, &c, NOW + 5 * MIN);
    assert_eq!(s.fu_get(&lost.id).unwrap().ended_kind.as_deref(), Some("failed"));
    assert!(s.fu_all_pending().unwrap().iter().all(|r| r.state == "set"), "no row stays setting");
}

#[test]
fn the_launch_check_passes_a_valid_row_and_ends_a_late_one() {
    let (s, c) = (store(), Fake::new());
    let made = create(&s, &c, &who(AGENT_RUN), &req(NOW + HOUR, "k"), NOW).unwrap();
    assert!(still_valid(&s, &c, &made.job_id, NOW + HOUR).is_ok());
    assert_eq!(still_valid(&s, &c, "fu-nothing", NOW).unwrap_err(), "no follow-up");
    assert!(still_valid(&s, &c, &made.job_id, NOW + 4 * HOUR).is_err());
    assert_eq!(s.fu_get(&made.id).unwrap().state, "ended");
    // Ended: the launch of a second run for the same job finds no live row.
    assert_eq!(still_valid(&s, &c, &made.job_id, NOW + HOUR).unwrap_err(), "no follow-up");
}

#[test]
fn ended_follow_ups_stay_listed_until_local_midnight_with_how_they_ended() {
    let (s, c) = (store(), Fake::new());
    let made = create(&s, &c, &who(AGENT_RUN), &req(NOW + HOUR, "k"), NOW).unwrap();
    mark_fired(&s, &made.id, Some(("b", "e1")), NOW + HOUR);
    let mut shown = json!({"schedules": []});
    annotate(&s, "personal", &mut shown, NOW + HOUR);
    let f = &shown["followUpsEnded"][0];
    assert_eq!((f["state"].as_str(), f["endedWhy"].as_str()), (Some("fired"), Some("fired")));
    assert_eq!(f["reply"], json!({"chat": "b", "entry": "e1"}));
    // Two days on, it is not listed.
    let mut later = json!({"schedules": []});
    annotate(&s, "personal", &mut later, NOW + 2 * DAY);
    assert!(later.get("followUpsEnded").is_none());
}

#[test]
fn the_cancel_of_another_agents_follow_up_is_refused() {
    let (s, c) = (store(), Fake::new());
    let made = create(&s, &c, &who(AGENT_RUN), &req(NOW + HOUR, "k"), NOW).unwrap();
    let mut other = who(AGENT_RUN);
    other.agent = "house";
    assert!(cancel_by_agent(&s, &c, &other, &made.id, NOW).is_err());
    assert_eq!(s.fu_get(&made.id).unwrap().state, "set");
    assert!(cancel_by_agent(&s, &c, &who(AGENT_RUN), "k", NOW).is_ok(), "by key too");
    assert_eq!(c.ids("personal").len(), 0);
}

#[test]
fn an_empty_job_list_is_not_read_as_every_job_gone() {
    let (s, c) = (store(), Fake::new());
    let made = create(&s, &c, &who(AGENT_RUN), &req(NOW + HOUR, "k"), NOW).unwrap();
    c.drop_job("personal", &made.job_id).unwrap();
    sweep_once(&s, &c, NOW + MIN);
    assert_eq!(s.fu_get(&made.id).unwrap().state, "set", "left for a pass that can read the file");
}

/// A fire as `schedule.jobs` shows it in `last`, for a time of `at` ms, with its turn's `state` (`running` is true only for
/// a claimed turn whose process is alive): the core's slot is the minute it fires, the time rounded up.
fn fired_run(at: i64, state: &str) -> Value {
    let minute = (at + MIN - 1).div_euclid(MIN) * MIN;
    let slot = chrono::DateTime::from_timestamp_millis(minute).unwrap().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    json!({"slot": slot, "state": state, "running": false})
}

fn finished_run(at: i64) -> Value {
    fired_run(at, "done")
}

#[test]
fn a_fire_whose_turn_has_not_run_does_not_end_the_row_as_fired() {
    let (s, c) = (store(), Fake::new());
    let made = create(&s, &c, &who(AGENT_RUN), &req(NOW + HOUR, "k"), NOW).unwrap();
    // Queued behind the agent's other work, then claimed by a process that is gone: neither has run.
    for state in ["queued", "running"] {
        c.edit("personal", &made.job_id, "last", &fired_run(NOW + HOUR, state));
        sweep_once(&s, &c, NOW + HOUR + 20 * MIN);
        assert_eq!(s.fu_get(&made.id).unwrap().state, "set", "{state}: still waiting for its turn");
    }
    c.edit("personal", &made.job_id, "last", &finished_run(NOW + HOUR));
    sweep_once(&s, &c, NOW + HOUR + 30 * MIN);
    assert_eq!(s.fu_get(&made.id).unwrap().ended_kind.as_deref(), Some("fired"));
}

#[test]
fn a_job_the_core_ran_ends_as_fired_and_one_it_did_not_as_missed() {
    let (s, c) = (store(), Fake::new());
    // A time inside a minute: its slot is the next whole one.
    let ran = create(&s, &c, &who(AGENT_RUN), &req(NOW + HOUR + 1, "ran"), NOW).unwrap();
    let missed = create(&s, &c, &who(AGENT_RUN), &req(NOW + HOUR, "missed"), NOW).unwrap();
    c.edit("personal", &ran.job_id, "last", &finished_run(NOW + HOUR + 1));
    // Not before a few minutes past its time: the launch's own check comes first.
    sweep_once(&s, &c, NOW + HOUR + MIN);
    assert_eq!(s.fu_get(&ran.id).unwrap().state, "set");
    sweep_once(&s, &c, NOW + HOUR + 6 * MIN);
    let row = s.fu_get(&ran.id).unwrap();
    assert_eq!((row.ended_kind.as_deref(), row.ended_why.as_deref()), (Some("fired"), Some("fired")));
    assert_eq!(s.fu_get(&missed.id).unwrap().state, "set", "no run: still waiting out its grace");
    sweep_once(&s, &c, NOW + 4 * HOUR);
    assert_eq!(s.fu_get(&missed.id).unwrap().ended_why.as_deref(), Some("missed: its time passed"));
}

#[test]
fn a_fired_run_that_sets_the_same_key_again_keeps_the_new_row_live_and_its_job() {
    let (s, c) = (store(), Fake::new());
    let first = create(&s, &c, &who(AGENT_RUN), &req(NOW + HOUR, "daily"), NOW).unwrap();
    let fired = still_valid(&s, &c, &first.job_id, NOW + HOUR).unwrap();
    // The fired run sets tomorrow's under the same key: the same job id, a new row.
    let session = format!("run:o:schedule:personal:{}:claude", first.job_id);
    let next = create(&s, &c, &who(&session), &req(NOW + DAY, "daily"), NOW + HOUR).unwrap();
    assert!(next.replaced && next.job_id == first.job_id);
    c.edit("personal", &first.job_id, "last", &finished_run(NOW + HOUR));
    // The run ends, then its reply is drained: both name the row the run fired for.
    mark_fired(&s, &fired.id, None, NOW + HOUR + MIN);
    mark_fired(&s, &fired.id, Some(("b", "e1")), NOW + HOUR + MIN);
    let new = s.fu_get(&next.id).unwrap();
    assert_eq!((new.state.as_str(), new.reply_entry.as_deref()), ("set", None), "the new row is live and has no reply");
    let old = s.fu_get(&first.id).unwrap();
    assert_eq!((old.ended_kind.as_deref(), old.reply_entry.as_deref()), (Some("replaced"), Some("e1")));
    // Past the hour an ended row's job is kept for: the sweep keeps the job the live row holds.
    sweep_once(&s, &c, NOW + 3 * HOUR);
    assert_eq!(s.fu_get(&next.id).unwrap().state, "set");
    assert_eq!(c.ids("personal"), vec![first.job_id.clone()]);
}

#[test]
fn a_replacing_row_is_not_ended_as_fired_by_the_run_of_the_row_it_replaced() {
    let (s, c) = (store(), Fake::new());
    let first = create(&s, &c, &who(AGENT_RUN), &req(NOW + HOUR, "daily"), NOW).unwrap();
    // The first ran; the same key is then set again for tomorrow. The job keeps its id, so the core still shows that run.
    let next = create(&s, &c, &who(AGENT_RUN), &req(NOW + DAY, "daily"), NOW + HOUR).unwrap();
    assert!(next.replaced && next.job_id == first.job_id);
    c.edit("personal", &next.job_id, "last", &finished_run(NOW + HOUR));
    // Tomorrow's time passes with no launch (the Mac was asleep).
    sweep_once(&s, &c, NOW + DAY + 6 * MIN);
    let row = s.fu_get(&next.id).unwrap();
    assert_eq!((row.state.as_str(), row.ended_kind.as_deref()), ("set", None), "it never ran");
    assert_eq!(c.ids("personal"), vec![next.job_id.clone()]);
}

#[test]
fn a_wake_after_the_owner_line_and_a_reply_is_the_agents_own() {
    let (s, c) = (store(), Fake::new());
    let main = Lane::main("b");
    s.insert_entry(&main, EntryKind::User, 1, &json!({"text": "remind me later"})).unwrap();
    s.insert_entry(&main, EntryKind::Agent, 1, &json!({"text": "will do"})).unwrap();
    // The turn that answers the line speaks under its turn number: the owner's.
    assert!(create(&s, &c, &who(APP_RUN), &req(NOW + HOUR, "a"), NOW).unwrap().owner_requested);
    // A wake hours later speaks under the line's own turn number too (its notice is written at the chat's highest turn), so only
    // the clock tells it from the answer: the same line, now old, is not the owner's ask.
    let (s, c) = (store(), Fake::new());
    let old = crate::store::now_ms() - 3 * HOUR;
    s.insert_entry_at(&main, EntryKind::User, 1, &json!({"text": "remind me later"}), old).unwrap();
    s.insert_entry_at(&main, EntryKind::Agent, 1, &json!({"text": "waking"}), old + 3 * HOUR).unwrap();
    assert!(!create(&s, &c, &who(APP_RUN), &req(NOW + HOUR, "b"), NOW).unwrap().owner_requested);
    let (s, c) = (store(), Fake::new());
    s.insert_entry(&main, EntryKind::User, 1, &json!({"text": "remind me later"})).unwrap();
    s.insert_entry(&main, EntryKind::Agent, 1, &json!({"text": "will do"})).unwrap();
    s.insert_entry(&main, EntryKind::User, 2, &json!({"text": "[kith wake r1] time", "from": "host"})).unwrap();
    assert!(!create(&s, &c, &who(APP_RUN), &req(NOW + HOUR, "c"), NOW).unwrap().owner_requested);
}

#[test]
fn a_channel_run_counts_only_with_the_tokens_owner_channel_mark() {
    let (s, c) = (store(), Fake::new());
    let mut dm = who("run:o:telegram:1:9#personal");
    dm.owner_channel = true;
    let o = source::origin(&s, &c, &dm).unwrap();
    assert_eq!((o.kind, o.owner_requested), ("owner_channel", true));
    // Without the mark (a group room, a wake-only batch, an empty person: the channels leave it off) the run is the agent's.
    let o = source::origin(&s, &c, &who("run:o:telegram:1:9#personal")).unwrap();
    assert_eq!((o.kind, o.owner_requested), ("agent", false));
    // A guest's token never reads as the owner's, mark or not.
    let mut guest = who("run:g:2:ab:telegram:1:9#personal");
    guest.owner_channel = true;
    assert!(!source::origin(&s, &c, &guest).unwrap().owner_requested);
}

#[test]
fn an_old_owner_line_does_not_count_and_a_person_line_never_does() {
    let (s, c) = (store(), Fake::new());
    let main = Lane::main("b");
    s.insert_entry_at(&main, EntryKind::User, 1, &json!({"text": "remind me"}), crate::store::now_ms() - 3 * DAY)
        .unwrap();
    assert!(!create(&s, &c, &who(APP_RUN), &req(NOW + HOUR, "a"), NOW).unwrap().owner_requested);
    let (s, c) = (store(), Fake::new());
    s.insert_entry(&main, EntryKind::User, 1, &json!({"text": "remind me", "person": "ann"})).unwrap();
    assert!(!create(&s, &c, &who(APP_RUN), &req(NOW + HOUR, "b"), NOW).unwrap().owner_requested);
}

#[test]
fn the_two_classes_have_pending_caps_of_their_own() {
    let (s, c) = (store(), Fake::new());
    for i in 0..50 {
        create(&s, &c, &who(AGENT_RUN), &req(NOW + HOUR, &format!("k{i}")), NOW).unwrap();
    }
    assert_eq!(create(&s, &c, &who(AGENT_RUN), &req(NOW + HOUR, "k50"), NOW).unwrap_err().reason, "cap");
    // What the agent set does not use up what the owner asked for.
    let mut term = who(AGENT_RUN);
    term.interactive = true;
    assert!(create(&s, &c, &term, &req(NOW + HOUR, "asked"), NOW).unwrap().owner_requested);
}

/// A chat row as the host writes one: `backend` is always `claude` for a Kith agent's (`hub/hq.rs` `new_bot`).
fn hq_bot(s: &Store, id: &str, builtin: bool) {
    s.exec_for_test(&format!(
        r#"INSERT INTO bots(id, rev, config) VALUES('{id}', 1, '{{"id":"{id}","name":"{id}","backend":"claude","model":"opus","cwd":"/","hqAgent":"personal","builtin":{builtin}}}');"#
    ));
}

fn job_of(c: &Fake, id: &str) -> Value {
    c.jobs.lock().unwrap()["personal"].iter().find(|j| j["id"] == id).unwrap().clone()
}

fn pin(job: &Value) -> (Option<&str>, Option<&str>) {
    (job["harness"].as_str(), job["model"].as_str())
}

#[test]
fn a_codex_agents_follow_up_carries_no_claude_pin() {
    let (s, c) = (store(), Fake { harness: Some("codex"), ..Fake::new() });
    hq_bot(&s, "house", false);
    let made = create(&s, &c, &who("run:o:acp:house:"), &req(NOW + HOUR, "k"), NOW).unwrap();
    assert_eq!(pin(&job_of(&c, &made.job_id)), (None, None));
}

#[test]
fn a_quick_chats_follow_up_stays_on_its_threads_engine() {
    let (s, c) = (store(), Fake::new());
    hq_bot(&s, "quick", true);
    let engine = |harness: &str, model: Option<&str>| crate::agent::hq::ThreadEngine {
        harness: harness.into(),
        model: model.map(str::to_owned),
        effort: None,
    };
    let high = crate::agent::hq::ThreadEngine { effort: Some("high".into()), ..engine("codex", Some("gpt-5")) };
    high.save(&s, "quick", "t1").unwrap();
    // A level of the engine's own stays with the chat: a job takes the kernel's alone.
    let ultra = crate::agent::hq::ThreadEngine { effort: Some("ultra".into()), ..engine("codex", None) };
    ultra.save(&s, "quick", "t4").unwrap();
    engine("gemini", None).save(&s, "quick", "t2").unwrap();
    engine("agy", None).save(&s, "quick", "t3").unwrap();
    let set = |session: &str, key: &str| create(&s, &c, &who(session), &req(NOW + HOUR, key), NOW);
    let a = set("run:o:acp:quick:t1", "a").unwrap();
    assert_eq!(pin(&job_of(&c, &a.job_id)), (Some("codex"), Some("gpt-5")));
    assert_eq!(job_of(&c, &a.job_id)["effort"], "high");
    let own_level = set("run:o:acp:quick:t4", "u").unwrap();
    assert_eq!(job_of(&c, &own_level.job_id)["effort"], Value::Null);
    let b = set("run:o:acp:quick:t2", "b").unwrap();
    assert_eq!(pin(&job_of(&c, &b.job_id)), (Some("gemini"), None));
    // A thread with no engine of its own, and the room itself: scratch's own.
    for (session, key) in [("run:o:acp:quick:t9", "c"), ("run:o:acp:quick:", "d")] {
        let made = set(session, key).unwrap();
        assert_eq!(pin(&job_of(&c, &made.job_id)), (None, None));
    }
    let refused = set("run:o:acp:quick:t3", "e").unwrap_err();
    assert_eq!(refused.detail, "Google Antigravity can't run a follow-up: it only chats");
    assert_eq!(c.ids("personal").len(), 5);
    assert_eq!(s.fu_pending("personal").unwrap().len(), 5);
}

#[test]
fn a_job_run_passes_on_every_pin_but_an_old_follow_ups_claude() {
    let (s, c) = (store(), Fake { harness: Some("codex"), ..Fake::new() });
    let passed = |c: &Fake, job: &str, harness: &str| {
        let old = json!({"id": job, "task": "t", "harness": harness, "model": "m", "effort": "high"});
        c.put("personal", &old).unwrap();
        let session = format!("run:o:schedule:personal:{job}:{harness}");
        let made = create(&s, c, &who(&session), &req(NOW + HOUR, &format!("next-{job}-{harness}")), NOW).unwrap();
        let next = job_of(c, &made.job_id);
        assert_eq!(next["effort"].as_str(), next["harness"].as_str().map(|_| "high"), "effort goes with the pin");
        (next["harness"].as_str().map(str::to_owned), next["model"].as_str().map(str::to_owned))
    };
    let pinned = |h: &str| (Some(h.to_owned()), Some("m".to_owned()));
    assert_eq!(passed(&c, "fu-old", "claude"), (None, None));
    assert_eq!(passed(&c, "morning", "claude"), pinned("claude"), "the owner's routine");
    assert_eq!(passed(&c, "fu-quick", "gemini"), pinned("gemini"));
    let claude = Fake { harness: Some("claude"), ..Fake::new() };
    assert_eq!(passed(&claude, "fu-c", "claude"), pinned("claude"));
    assert_eq!(passed(&Fake::new(), "fu-u", "claude"), pinned("claude"), "an unreadable agent says nothing");
}

#[test]
fn replacing_a_follow_up_drops_the_pin_the_old_job_had() {
    let (s, c) = (store(), Fake::new());
    hq_bot(&s, "house", false);
    let first = create(&s, &c, &who("run:o:acp:house:"), &req(NOW + HOUR, "k"), NOW).unwrap();
    c.edit("personal", &first.job_id, "harness", &json!("claude"));
    let second = create(&s, &c, &who("run:o:acp:house:"), &req(NOW + 2 * HOUR, "k"), NOW).unwrap();
    assert!(second.replaced);
    assert_eq!(pin(&job_of(&c, &second.job_id)), (None, None));
}
