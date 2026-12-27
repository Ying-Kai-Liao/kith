//! Group routines at the places their rules are decided (designs/2026-12-23-group-routines): fire, the start's
//! compare-and-set, the repair, the owner's line, and the two revokes the design requires: one heard mid-run, and one made
//! while the host was down. Each drives the same functions the actor and the clock call (`Start::begin`,
//! `agent::bot::live_check`, `Start::refused`, `Start::finished`, the clock's steps), against a real kith-auth in a temp
//! folder, as `api::room_withdraw_tests`. Nothing launches an agent.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::clock::{self, START_MS};
use super::{NOBODY, registered};
use crate::agent::bot::{actor_key_as, author_may_ask, live_check};
use crate::api::devices::Caller;
use crate::api::dispatch;
use crate::api::rig::Rig;
use crate::chat::room_people::FLAG;
use crate::chat::room_turn::room_person_id;
use crate::remote::members::{self, Listed};
use crate::store::{BotConfig, Lane, RoomRunRow, now_ms};
use serde_json::{Value, json};

async fn call(r: &Rig, method: &str, b: Value) -> anyhow::Result<Value> {
    dispatch(&r.hub, &Caller::Local, method, b).await
}

/// Sam is invited with `house`; the room has `house` as its only agent, in the role Writer.
struct Crew {
    r: Rig,
    room: String,
    house: String,
}

async fn rig() -> Crew {
    let r = Rig::new().await;
    r.hub.store.kv_set(FLAG, "on").unwrap();
    let made = call(&r, "createInvite", json!({"name": "Sam", "agents": {"house": "member"}})).await.unwrap();
    let listed = [Listed {
        membership_id: "mem_sam".into(),
        user_id: "user_sam".into(),
        invite_id: made["inviteId"].as_str().unwrap().to_owned(),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
    let house = r.owner_bot("house");
    let cfg: BotConfig =
        serde_json::from_value(json!({"id": "", "kind": "group", "name": "Crew", "members": [house]})).unwrap();
    let room = r.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned();
    call(&r, "setRoomRole", json!({"room": room, "role": "Writer", "agent": "house"})).await.unwrap();
    Crew { r, room, house }
}

impl Crew {
    fn join(&self, person: &str) -> i64 {
        let line = json!({"notice": "personJoined", "style": "info", "text": "joined"});
        self.r.hub.store.join_room_person(&self.room, person, &line).unwrap().unwrap().seq
    }

    async fn routine(&self, name: &str) -> String {
        let b = json!({"room": self.room, "role": "writer", "name": name, "task": "Sum up the day.",
                       "schedule": {"cron": "0 9 * * *"}});
        let saved = call(&self.r, "roomRoutineSave", b).await.unwrap();
        saved["routine"]["id"].as_str().unwrap().to_owned()
    }

    /// A slot of the routine, queued now, as "Run now" makes it.
    async fn queued(&self, id: &str) -> RoomRunRow {
        call(&self.r, "roomRoutine", json!({"room": self.room, "id": id, "op": "run"})).await.unwrap();
        self.r.hub.store.rr_in_state("queued").unwrap().into_iter().find(|run| run.routine == id).unwrap()
    }

    fn run(&self, id: &str) -> RoomRunRow {
        self.r.hub.store.rr_run(id).unwrap().unwrap()
    }

    fn cfg(&self, id: &str) -> BotConfig {
        self.r.hub.store.bot(id).unwrap().unwrap().config
    }

    /// The room's lines, (kind, text, origin gen).
    fn lines(&self) -> Vec<(String, String, Option<i64>)> {
        let hub = &self.r.hub;
        let mut all = hub.store.history(&self.room, i64::MAX, 100).unwrap();
        all.sort_by_key(|e| e.seq);
        all.into_iter()
            .filter(|e| e.kind != "notice" || e.data["routineRun"].is_object())
            .map(|e| {
                (e.kind.clone(), e.data["text"].as_str().unwrap_or_default().to_owned(), hub.store.origin_gen(&e.id))
            })
            .collect()
    }

    /// The clock's repair and tell for every run, as one second of `clock::tick` does after its sends.
    fn repair_and_tell(&self, now: i64) {
        for run in self.r.hub.store.rr_in_state("running").unwrap() {
            clock::repair(&self.r.hub, &run, now).unwrap();
        }
        clock::tell(&self.r.hub).unwrap();
    }
}

/// Required revoke test (a): mid-run, the run stops when the host hears. A revoke ends every room turn whose basis holds the
/// person (`end_room_turns_of`, which stops the actor); the stopped turn lets go of its run, and the repair settles it
/// interrupted (nothing posted: no false "done"), told to the owner alone. It is never started again.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_revoke_heard_mid_run_stops_the_run_and_the_owner_alone_is_told() {
    let t = rig().await;
    let joined = t.join("sam");
    let id = t.routine("Brief").await;
    let run = t.queued(&id).await;
    let r = t.r.hub.store.rr_get(&id).unwrap().unwrap();
    let (mut turn, _answer) = clock::compose(&t.r.hub, &t.cfg(&t.room), &t.cfg(&t.house), &r, &run).unwrap();
    assert_eq!(turn.author, NOBODY, "people are seated: nobody seated asked, the owner pays");
    assert_eq!(turn.basis.as_ref().unwrap().people, ["sam"]);
    // The actor's start: the compare-and-set, then the room turn's live check (sam still holds house).
    let key = actor_key_as(&t.house, &Lane::main(&t.room), Some(&room_person_id(&t.room, joined)));
    turn.routine.as_mut().unwrap().begin(&t.r.hub, &t.house).unwrap();
    live_check(&t.r.hub, &key, &["sam".into()], &turn.author, "house", &t.room).await.unwrap();
    assert_eq!(t.run(&run.id).state, "running");
    assert!(registered(&run.id));

    crate::api::people::cut_off(&t.r.hub, "sam").await;
    assert!(!t.r.hub.room_turn_registered(&key), "the host heard: the turn's actor was told to stop");
    // The stopped turn ends on its actor: nothing settles it there, and the run goes with the turn.
    turn.routine.as_ref().unwrap().finished(&t.r.hub, true, None, None);
    drop(turn);
    assert!(!registered(&run.id));
    t.repair_and_tell(now_ms());
    let after = t.run(&run.id);
    assert_eq!((after.state.as_str(), after.owed_tell), ("interrupted", false));
    let lines = t.lines();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].1.starts_with("Routine \"Brief\" was cut off."), "{lines:?}");
    assert_eq!(lines[0].2, None, "unstamped: no person in the room is shown the owner's line");
    t.repair_and_tell(now_ms());
    assert_eq!(t.lines().len(), 1, "told once");
}

/// Required revoke test (b): with the host down, nothing starts or posts until it is checked again. Sam is revoked while no
/// host listens. After the restart a run that was running is never run again (no turn holds it: interrupted), and a queued
/// one is composed again but refused at its start by the live check: it stays queued, nothing is posted, and once its time
/// to start is over it is skipped and the owner told.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_revoke_made_while_the_host_was_down_starts_and_posts_nothing() {
    let t = rig().await;
    let joined = t.join("sam");
    let (cut, waiting) = (t.routine("Brief").await, t.routine("Digest").await);
    // Before the host went down: one run had started (its turn died with the host), one was queued.
    let started = t.queued(&cut).await;
    assert!(t.r.hub.store.rr_start(&started.id, &t.house).unwrap());
    let queued = t.queued(&waiting).await;
    t.r.auth(&["person", "sam", "--revoke", "--local"]);

    // The restarted host: nothing of this process holds either run.
    let now = now_ms();
    t.repair_and_tell(now);
    assert_eq!(t.run(&started.id).state, "interrupted", "a run that lost its turn is never run again");
    let r = t.r.hub.store.rr_get(&waiting).unwrap().unwrap();
    let (mut turn, _answer) = clock::compose(&t.r.hub, &t.cfg(&t.room), &t.cfg(&t.house), &r, &queued).unwrap();
    let key = actor_key_as(&t.house, &Lane::main(&t.room), Some(&room_person_id(&t.room, joined)));
    turn.routine.as_mut().unwrap().begin(&t.r.hub, &t.house).unwrap();
    let checked = live_check(&t.r.hub, &key, &["sam".into()], &turn.author, "house", &t.room).await;
    assert!(checked.is_err(), "the live check refuses the revoked person");
    turn.routine.as_mut().unwrap().refused(&t.r.hub);
    drop(turn);
    assert_eq!(t.run(&queued.id).state, "queued", "refused: back to queued, not started");
    assert!(!registered(&queued.id));
    assert!(t.lines().iter().all(|(kind, _, _)| kind == "notice"), "no agent line: nothing posted");

    // Its time to start is over: skipped, and the owner told, once.
    clock::send(&t.r.hub, &t.run(&queued.id), queued.at + START_MS + 1).unwrap();
    t.repair_and_tell(now);
    assert_eq!(t.run(&queued.id).state, "skipped");
    let told: Vec<String> = t.lines().into_iter().map(|(_, text, _)| text).collect();
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told.iter().any(|l| l.starts_with("Routine \"Digest\" did not run.")), "{told:?}");
}

/// The start's compare-and-set needs the agent to hold the role, the room to be as composed and it queued no more than
/// `START_MS` ago; a slot starts once.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_run_starts_only_for_the_holder_in_the_room_it_was_composed_for_and_only_once() {
    let t = rig().await;
    let id = t.routine("Brief").await;
    let run = t.queued(&id).await;
    let r = t.r.hub.store.rr_get(&id).unwrap().unwrap();
    let compose = || clock::compose(&t.r.hub, &t.cfg(&t.room), &t.cfg(&t.house), &r, &run).unwrap().0;
    // A turn that waited behind others past its time to start does not start.
    let late = RoomRunRow { at: now_ms() - START_MS - 1, ..run.clone() };
    let mut stale = clock::compose(&t.r.hub, &t.cfg(&t.room), &t.cfg(&t.house), &r, &late).unwrap().0;
    assert_eq!(stale.routine.as_mut().unwrap().begin(&t.r.hub, &t.house), Err("its time to start is over"));
    assert_eq!(t.run(&run.id).state, "queued");
    let mut turn = compose();
    assert_eq!(turn.author, "owner", "nobody seated: the owner's own turn in the room");
    assert!(turn.prompt.contains("scheduled routine \"Brief\"") && turn.prompt.contains("Sum up the day."));
    // Someone joins between the compose and the start: it was written for another room.
    t.join("sam");
    assert!(turn.routine.as_mut().unwrap().begin(&t.r.hub, &t.house).is_err());
    assert_eq!(t.run(&run.id).state, "queued");
    // Another agent is not the holder.
    let mut again = clock::compose(&t.r.hub, &t.cfg(&t.room), &t.cfg(&t.house), &r, &run).unwrap().0;
    assert!(again.routine.as_mut().unwrap().begin(&t.r.hub, "someone-else").is_err());
    assert!(again.routine.as_mut().unwrap().begin(&t.r.hub, &t.house).is_ok());
    let mut twice = clock::compose(&t.r.hub, &t.cfg(&t.room), &t.cfg(&t.house), &r, &run).unwrap().0;
    assert!(twice.routine.as_mut().unwrap().begin(&t.r.hub, &t.house).is_err(), "the slot never starts twice");
    // It ends well: done with its answer.
    again.routine.as_ref().unwrap().finished(&t.r.hub, false, None, Some("e1"));
    assert_eq!((t.run(&run.id).state.as_str(), t.run(&run.id).entry.as_deref()), ("done", Some("e1")));
}

/// Fire: a slot with a holder queues; with none it is skipped and the owner told once until a holder is back; with the last
/// run still open it is skipped. The repair takes a posted answer for done. A routine is never written to jobs.json.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn fire_queues_for_a_holder_skips_otherwise_and_never_touches_jobs_json() {
    let t = rig().await;
    let id = t.routine("Brief").await;
    let now = now_ms();
    let due = |at: i64| {
        let mut r = t.r.hub.store.rr_get(&id).unwrap().unwrap();
        r.next_at = Some(at);
        t.r.hub.store.rr_put(&r).unwrap();
        clock::fire(&t.r.hub, &t.r.hub.store.rr_get(&id).unwrap().unwrap(), now).unwrap();
    };
    due(now - 1000);
    let first = t.r.hub.store.rr_runs(&id, 1).unwrap().remove(0);
    assert_eq!(first.state, "queued");
    assert!(
        t.r.hub.store.rr_get(&id).unwrap().unwrap().next_at.unwrap() > now,
        "the next fire moved in the same write"
    );
    due(now - 500);
    let busy = t.r.hub.store.rr_runs(&id, 1).unwrap().remove(0);
    assert_eq!((busy.state.as_str(), busy.detail.as_deref()), ("skipped", Some("The last run had not finished.")));
    // A running row whose answer was posted (the host stopped before it settled) is done, not a false alarm.
    assert!(t.r.hub.store.rr_start(&first.id, &t.house).unwrap());
    let answer = json!({"text": "the day", "final": true, "routine": {"id": id, "name": "Brief", "run": first.id}});
    let posted = t.r.hub.add_entry(&Lane::main(&t.room), crate::store::EntryKind::Agent, 1, &answer).unwrap();
    clock::repair(&t.r.hub, &t.run(&first.id), now).unwrap();
    assert_eq!(t.run(&first.id).entry.as_deref(), Some(posted.id.as_str()));
    // The role loses its holder: skipped, told once.
    call(&t.r, "setRoomRole", json!({"room": t.room, "role": "Writer", "agent": null})).await.unwrap();
    due(now - 300);
    due(now - 200);
    let runs = t.r.hub.store.rr_runs(&id, 2).unwrap();
    assert!(runs.iter().all(|r| r.state == "skipped"));
    assert_eq!(runs.iter().filter(|r| r.owed_tell).count(), 1, "nobody holds the role: told once");
    assert!(!t.r.dir.join("home/agents/house/jobs.json").exists(), "nothing of it is in the agent's jobs.json");
}

/// A slot the clock found late (the computer was off, up to `CATCH_UP_MS`) has its whole `START_MS` from when it was queued,
/// and a refused start gives it no more time: once that is over it is skipped.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_slot_caught_up_late_still_starts_and_a_refused_start_does_not_give_it_more_time() {
    let t = rig().await;
    let id = t.routine("Brief").await;
    let mut r = t.r.hub.store.rr_get(&id).unwrap().unwrap();
    let slot = now_ms() - 6 * START_MS;
    r.next_at = Some(slot);
    t.r.hub.store.rr_put(&r).unwrap();
    clock::fire(&t.r.hub, &r, now_ms()).unwrap();
    let run = t.r.hub.store.rr_runs(&id, 1).unwrap().remove(0);
    assert_eq!((run.state.as_str(), run.slot), ("queued", slot));
    let mut turn = clock::compose(&t.r.hub, &t.cfg(&t.room), &t.cfg(&t.house), &r, &run).unwrap().0;
    let start = turn.routine.as_mut().unwrap();
    // Some time passes in the queue, then it starts and the live check refuses.
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    assert_eq!(start.begin(&t.r.hub, &t.house), Ok(()));
    assert!(t.run(&run.id).at > run.at, "running: counted from its start");
    start.refused(&t.r.hub);
    drop(turn);
    let back = t.run(&run.id);
    assert_eq!((back.state.as_str(), back.at), ("queued", run.at), "still counted from when it was queued");
    clock::send(&t.r.hub, &back, run.at + START_MS + 1).unwrap();
    assert_eq!(t.run(&run.id).state, "skipped");
}

/// Pause stops what is queued; the room's Stop stops what is queued and running; a deleted room's routines go with it.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn pause_and_stop_stop_runs_and_a_deleted_room_takes_its_routines() {
    let t = rig().await;
    let (a, b) = (t.routine("Brief").await, t.routine("Digest").await);
    let queued = t.queued(&a).await;
    call(&t.r, "roomRoutine", json!({"room": t.room, "id": a, "op": "pause"})).await.unwrap();
    assert_eq!(t.run(&queued.id).state, "stopped");
    let paused = call(&t.r, "roomRoutine", json!({"room": t.room, "id": a, "op": "run"})).await.unwrap_err();
    assert!(format!("{paused:#}").contains("it is paused"), "{paused:#}");
    assert_eq!(
        t.r.hub.store.rr_in_state("queued").unwrap(),
        Vec::<RoomRunRow>::new(),
        "Run now queues nothing while paused"
    );
    let running = t.queued(&b).await;
    assert!(t.r.hub.store.rr_start(&running.id, &t.house).unwrap());
    crate::chat::group::stop(&t.r.hub, &t.room);
    assert_eq!(t.run(&running.id).state, "stopped");
    t.r.hub.delete_bot(&t.room).unwrap();
    assert_eq!(t.r.hub.store.rr_list(None).unwrap(), Vec::<crate::store::RoomRoutineRow>::new());
}

/// A run past its time limit cancels its own turn only (`OwnTurns::run`, the filter the actor's queue keeps by): another
/// member's turn queued behind it in the room survives, and a person's own Stop never takes the routine's turn.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_routine_timeout_cancels_only_its_own_turn_and_another_members_queued_turn_survives() {
    let t = rig().await;
    t.join("sam");
    let id = t.routine("Brief").await;
    let run = t.queued(&id).await;
    let r = t.r.hub.store.rr_get(&id).unwrap().unwrap();
    let (routine_turn, _answer) = clock::compose(&t.r.hub, &t.cfg(&t.room), &t.cfg(&t.house), &r, &run).unwrap();
    let (reply, _sams_answer) = tokio::sync::oneshot::channel();
    let sams = crate::chat::group::GroupTurn {
        lane: Lane::main(&t.room),
        prompt: "sam asks".into(),
        epoch: 0,
        conversation: None,
        basis: routine_turn.basis.clone(),
        author: "sam".into(),
        reply,
        routine: None,
    };
    // Only a routine's run may be asked by nobody seated.
    let people = ["sam".to_owned()];
    assert_eq!(author_may_ask(&routine_turn, &people), Ok(()));
    assert_eq!(author_may_ask(&sams, &people), Ok(()));
    let (reply, _nobodys_answer) = tokio::sync::oneshot::channel();
    let nobodys = crate::chat::group::GroupTurn {
        lane: Lane::main(&t.room),
        prompt: "nobody asks".into(),
        epoch: 0,
        conversation: None,
        basis: None,
        author: NOBODY.into(),
        reply,
        routine: None,
    };
    assert!(author_may_ask(&nobodys, &people).is_err(), "`*` on a turn that is not a routine's");
    let timeout = crate::chat::group::OwnTurns::run(&run.id);
    assert!(timeout.covers(&routine_turn));
    assert!(!timeout.covers(&sams), "another member's queued turn is not the routine's");
    let sams_stop = crate::chat::group::OwnTurns { held_by: vec!["sam".into(), NOBODY.into()], ..Default::default() };
    assert!(sams_stop.covers(&sams) && !sams_stop.covers(&routine_turn), "a person's Stop is theirs alone");
}
