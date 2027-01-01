//! A queued wake, a guest's or the owner's, that is refused because the session would run wider than the agent's mode: the
//! refusal is final, the wake is not begun again, and a waiting message it carried reads Not sent. The host's own clock, door and actor run. The claims are the rig's scripted core; the wake rows are a
//! second script here ([`Queue`]) that keeps what the core's rules keep for one run (`core/runtime/src/wake/turns.rs`,
//! `stop_unstarted_in`): a withdrawal of a run whose turn has not started cancels the turn and drops the request, one of a run
//! whose turn was claimed and ran changes nothing.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::{Rig, SWITCHED, drop_process, flag, prompts, sessions_made};
use crate::agent::bot::{Cmd, Pulled};
use crate::cards::resume::{settle_queue, tests_seen};
use crate::core_front::Answer;
use crate::store::{Card, EntryKind, Lane, NewCard, Opened, now_ms};
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const GUEST: &str = "u-1";
const TURN: i64 = 501;
/// Longer than the pause the host's clock puts before it begins a turn again (`LATER_FOR`) and one look of its loop.
const PAST_THE_PAUSE: Duration = Duration::from_secs(23);

#[derive(Default)]
struct Queue {
    /// The run, the test's own: the doors' record and the clock's lists are the process's.
    run: String,
    /// The one request the session is owed, while it is.
    request: Option<String>,
    /// The sessions the host asked to withdraw.
    withdrawn: Vec<String>,
    /// The core settled the request as answered, as it does one whose turn was claimed.
    answered: bool,
    ticks: usize,
}

/// Switches the rig's `wake` module to the core and answers its rows; everything else goes to the rig's scripted core.
fn core_queue(rig: &Rig, person: &'static str) -> Arc<Mutex<Queue>> {
    let run = format!("run-{}", uuid::Uuid::new_v4().simple());
    let queue = Arc::new(Mutex::new(Queue { run: run.clone(), ..Queue::default() }));
    let (q, world) = (queue.clone(), rig.world.clone());
    let fake: crate::terminal::core_claims::tests::Fake = Arc::new(move |method, p| {
        let note = format!("[kith wake {run}] a card was answered: go on");
        let pulled =
            method == "hostclaim.queued" && p["sources"].as_array().is_some_and(|s| s.contains(&"wake".into()));
        if !pulled && !method.starts_with("wake.") {
            return world.lock().unwrap().answer(method, p);
        }
        let mut q = q.lock().unwrap();
        let waits = |w: &crate::terminal::core_writer::tests::World| {
            w.turns.iter().any(|t| t.0 == TURN && ["queued", "parked"].contains(&t.1.as_str()))
        };
        let data = match method {
            "hostclaim.queued" => {
                let turns = if waits(&world.lock().unwrap()) && q.request.is_some() {
                    json!([{"turn": TURN, "conversation": "acp:a:", "person": person, "note": note}])
                } else {
                    json!([])
                };
                json!({"turns": turns})
            }
            "wake.queueList" => {
                let items = q.request.as_ref().filter(|_| !q.answered).map(|id| {
                    json!({"session": "acp:a:", "agent": "house", "person": person, "turn": {"run": run},
                           "requests": [{"id": id, "run": run, "why": "a card was answered", "text": "go on"}]})
                });
                json!({"items": items.into_iter().collect::<Vec<_>>()})
            }
            "wake.queueStatus" => {
                let state = if q.answered {
                    "answered"
                } else if q.request.is_some() {
                    "running"
                } else {
                    "withdrawn"
                };
                json!({"state": state})
            }
            "wake.withdraw" => {
                q.withdrawn.push(p["session"].as_str().unwrap_or_default().to_owned());
                let mut w = world.lock().unwrap();
                if waits(&w) {
                    for t in w.turns.iter_mut().filter(|t| t.0 == TURN) {
                        t.1 = "cancelled".into();
                    }
                    q.request = None;
                }
                json!({})
            }
            "wake.tick" => {
                q.ticks += 1;
                json!({})
            }
            _ => json!({"result": "new"}),
        };
        Answer::Done(data)
    });
    crate::terminal::core_claims::tests::register(&rig.dir.join("state"), fake);
    // The wake module finds its core through this registry, not the writer's: without it the queue stays the files'.
    crate::terminal::core_claims::enable(&rig.dir.join("state"), super::folders(&rig.dir));
    std::fs::write(rig.dir.join("machine/core/cutover/wake.switch"), "state=switched\n").unwrap();
    queue
}

/// An approved card of the chat with `a`, whose answer the wake carries.
fn approved_card(rig: &Rig, queue: &Mutex<Queue>) -> Card {
    let data = json!({"status": "pending", "options": [{"optionId": "allow", "kind": "allow_once"}]});
    let entry = rig.hub.add_entry(&Lane::main("a"), EntryKind::Permission, 1, &data).unwrap();
    let new = NewCard {
        session: "acp:a:".into(),
        source: "acp",
        bot_id: Some("a".into()),
        run_id: None,
        person: String::new(),
        agent: "house".into(),
        answerable_by: None,
        in_grants: false,
        tool: "Bash".into(),
        input: "{}".into(),
        resource: format!("Bash:{}", entry.id),
        shown: "ls".into(),
        deadline: now_ms() + 600_000,
        reply_to: None,
        asked_by: None,
    };
    let Opened::New(card) = rig.hub.store.card_open(&new, now_ms()).unwrap() else { panic!("a new card") };
    rig.hub.store.card_live(&card.id, Some(&entry.id), None).unwrap();
    // Owed before the yes, so the host's look at the queue finds the request of the card it offers.
    queue.lock().unwrap().request = Some(format!("card:{}", card.id));
    crate::cards::bot_exited(&rig.hub, "a");
    crate::cards::answer(&rig.hub, &entry.id, Some("allow"), None).unwrap();
    rig.hub.store.card(&card.id).unwrap()
}

/// Kith-auth says the guest holds the agent, so the door lets the turn through.
fn guest_holds_the_agent(rig: &Rig) {
    use std::os::unix::fs::PermissionsExt;
    let auth = rig.dir.join("kith-auth");
    std::fs::write(&auth, "#!/bin/sh\necho '{\"allowed\": true, \"owner\": false}'\n").unwrap();
    std::fs::set_permissions(&auth, std::fs::Permissions::from_mode(0o755)).unwrap();
    *crate::remote::account::TEST_BIN.lock().unwrap() = Some(auth);
}

/// The times a bot door took this test's run.
fn doors(card: &Card, queue: &Mutex<Queue>) -> Vec<tests_seen::Seen> {
    let run = format!("[kith wake {}]", queue.lock().unwrap().run);
    tests_seen::of(&card.session).into_iter().filter(|s| s.door == "bot" && s.note.starts_with(&run)).collect()
}

/// What the refusal is, whoever's words around it change.
const REFUSED: &str = "which allows more, so";

#[derive(Clone, Copy, PartialEq)]
enum Case {
    /// Refused before any claim: the chat has no session, so the new one is the first and is still wider.
    NewChat,
    /// Refused before any claim: the chat's session loads wider, the engine can't close it, and the new one is wider too.
    CannotClose,
    /// Refused after the session was replaced under the turn's claim.
    UnderTheClaim,
}

#[derive(Clone, Copy, PartialEq)]
enum Carries {
    Card,
    /// A message of the owner's that waited.
    Message,
}

/// A waiting message of the chat with `a`, and the request the queue has for it.
fn waiting_message(rig: &Rig, queue: &Mutex<Queue>) -> String {
    let text = format!("[kith wake {}] waited", queue.lock().unwrap().run);
    let data = json!({"text": text, "status": "queued", "waitsFor": "terminal"});
    let entry = rig.hub.add_entry(&Lane::main("a"), EntryKind::User, 1, &data).unwrap().id;
    queue.lock().unwrap().request = Some(format!("msg:{entry}"));
    entry
}

/// `person`: the guest's, or `None` for the owner.
async fn a_wake_refused_as_wider_is_final(person: Option<&'static str>, carries: Carries, case: Case) {
    let rig = Rig::new_as(&["a"], SWITCHED, person);
    if person.is_some() {
        guest_holds_the_agent(&rig);
    }
    let person_id = person.unwrap_or_default();
    rig.distinct_sessions("a");
    if case != Case::NewChat {
        rig.send("a", "hello").await;
        rig.until("its end", |r| r.turn_state(1) == "done").await;
    }
    let queue = core_queue(&rig, person_id);
    // The host's clock: `main` starts it, the rig's hub does not.
    crate::cards::resume::run_taker(&rig.hub);
    let (card, message) = match carries {
        Carries::Card => (Some(approved_card(&rig, &queue)), None),
        Carries::Message => (None, Some(waiting_message(&rig, &queue))),
    };
    let made_before = sessions_made(&rig);
    match case {
        Case::NewChat => flag(&rig, "wider-new"),
        Case::CannotClose => {
            drop_process(&rig).await;
            flag(&rig, "wider-load");
            flag(&rig, "wider-new");
        }
        Case::UnderTheClaim => {
            flag(&rig, "wider-load");
            flag(&rig, "wider-new");
            rig.w().kill_procs_on_turn = 1;
        }
    }
    let asked_before = prompts(&rig).len();
    let said_before = rig.texts("a", "notice");
    rig.w().turns.push((TURN, "queued".into(), None));

    // The times a bot door took this test's wake.
    let taken = |queue: &Mutex<Queue>| match (&card, &message) {
        (Some(card), _) => doors(card, queue),
        (None, message) => {
            let all = tests_seen::of("acp:a:").into_iter();
            all.filter(|s| s.door == "bot" && s.entry == *message).collect()
        }
    };
    // The clock pulls the turn and its door hands it to the bot; in a test host the hand-over itself is the test's.
    rig.until("the door", |_| !taken(&queue).is_empty()).await;
    let door = taken(&queue).remove(0);
    let entry = door.entry.clone().expect("the wake's entry");
    let pulled = Pulled { conversation: "acp:a:".into(), person: person_id.into() };
    let items = vec![(entry.clone(), door.note.clone())];
    rig.hub.send_cmd("a", Cmd::WakeBatch { lane: Lane::main("a"), items, by_id: Some((TURN, pulled)) }).unwrap();
    rig.until("the refusal", |r| r.noticed("a", REFUSED)).await;
    rig.until("the claim given up", |r| r.live_claims() == 0).await;
    let not_sent = |rig: &Rig| {
        if let Some(id) = &message {
            let e = rig.hub.store.entry(id).unwrap();
            assert_eq!(e.data["status"], "cancelled", "{}", e.data);
            assert!(e.data["waitsFor"].is_null(), "{}", e.data);
        }
    };
    if let Some(id) = &message {
        // The host says the refusal first and cancels the message after it.
        let cancelled = |r: &Rig| r.hub.store.entry(id).is_some_and(|e| e.data["status"] == "cancelled");
        rig.until("the message cancelled", cancelled).await;
    }
    not_sent(&rig);
    if case == Case::UnderTheClaim {
        // The core keeps the request with the run that ran and settles it as answered at its next tick
        // (`core/runtime/src/wake/settle.rs`, `decide`: redeemed, no transcript).
        queue.lock().unwrap().answered = true;
    }
    settle_queue(&rig.hub).await;
    not_sent(&rig);

    // The clock goes on past the pause it puts before beginning a turn again.
    let (since, ticks) = (Instant::now(), queue.lock().unwrap().ticks);
    while since.elapsed() < PAST_THE_PAUSE {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert!(queue.lock().unwrap().ticks >= ticks + 3, "the clock ran");
    let begun = taken(&queue);
    assert_eq!(begun.len(), 1, "the wake was begun again: {begun:?}");
    assert_eq!(rig.turn_state(TURN), "cancelled");
    assert_eq!(rig.live_claims(), 0);
    assert_eq!(sessions_made(&rig), made_before + 1, "one start");
    assert_eq!(prompts(&rig).len(), asked_before, "never prompted");
    not_sent(&rig);
    if let Some(card) = &card {
        let owed = rig.hub.store.cards_awaiting_resume(now_ms());
        assert!(!owed.iter().any(|c| c.id == card.id), "the card is not offered again");
    }
    {
        let queue = queue.lock().unwrap();
        assert!(queue.withdrawn.iter().any(|s| s == "acp:a:"), "the host asked for the withdrawal");
        // Under a claim the core keeps the request: nothing to check here.
        if case != Case::UnderTheClaim {
            assert_eq!(queue.request, None, "withdrawn");
        }
    }
    let shown = rig.hub.store.entry(&entry).and_then(|e| e.data["text"].as_str().map(str::to_owned));
    let said: Vec<String> = rig
        .texts("a", "notice")
        .into_iter()
        .filter(|t| !said_before.contains(t) && shown.as_deref() != Some(t))
        .collect();
    assert_eq!(said.len(), 1, "one notice: {said:?}");
    assert!(said[0].contains(REFUSED) && said[0].contains("the request was not run"), "{said:?}");
    assert_eq!(said[0].contains("Choose a mode this engine offers for a"), person.is_none(), "{said:?}");
    assert_eq!(said[0].contains("send your message again"), carries == Carries::Message, "{said:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_guests_wake_refused_in_a_new_chat_is_not_begun_again() {
    a_wake_refused_as_wider_is_final(Some(GUEST), Carries::Card, Case::NewChat).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_guests_wake_refused_where_the_engine_cannot_close_is_not_begun_again() {
    a_wake_refused_as_wider_is_final(Some(GUEST), Carries::Card, Case::CannotClose).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_guests_wake_refused_under_its_claim_is_cancelled_and_not_begun_again() {
    a_wake_refused_as_wider_is_final(Some(GUEST), Carries::Card, Case::UnderTheClaim).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_owners_card_wake_refused_in_a_new_chat_is_not_offered_again() {
    a_wake_refused_as_wider_is_final(None, Carries::Card, Case::NewChat).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_owners_card_wake_refused_under_its_claim_is_not_offered_again() {
    a_wake_refused_as_wider_is_final(None, Carries::Card, Case::UnderTheClaim).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_owners_waiting_message_refused_before_a_claim_is_not_sent() {
    a_wake_refused_as_wider_is_final(None, Carries::Message, Case::NewChat).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_owners_waiting_message_refused_under_its_claim_stays_not_sent() {
    a_wake_refused_as_wider_is_final(None, Carries::Message, Case::UnderTheClaim).await;
}

/// A refused start says the refusal alone, also the second time. That the chat's session was dropped stays owed and is said
/// once, by the next turn that prompts the new session, which is told the latest messages.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_drop_note_of_a_refused_start_comes_once_with_the_next_turn_that_prompts() {
    let rig = Rig::new_as(&["a"], SWITCHED, Some(GUEST));
    rig.distinct_sessions("a");
    rig.send("a", "hello").await;
    rig.until("its end", |r| r.turn_state(1) == "done").await;
    drop_process(&rig).await;
    flag(&rig, "wider-load");
    flag(&rig, "wider-new");
    let said = |r: &Rig, what: &str| r.texts("a", "notice").iter().filter(|t| t.contains(what)).count();
    for (n, text) in [(1, "two"), (2, "three")] {
        rig.send("a", text).await;
        rig.until("the refusal", |r| said(r, REFUSED) == n && r.live_claims() == 0).await;
        assert_eq!(said(&rig, "so it was dropped"), 0, "the refusal alone: {:?}", rig.texts("a", "notice"));
    }
    // The stored session still loads wider; the one made in its place does not.
    std::fs::remove_file(rig.dir.join("a/wider-new")).unwrap();
    let made = sessions_made(&rig);
    rig.send("a", "four").await;
    rig.until("the reply", |r| r.replied("a", "four")).await;
    assert_eq!(sessions_made(&rig), made + 1);
    assert_eq!(said(&rig, "so it was dropped"), 1, "{:?}", rig.texts("a", "notice"));
    let told = prompts(&rig).pop().unwrap();
    assert!(told.contains("hello") && told.contains("four"), "told the latest messages: {told}");
    rig.send("a", "five").await;
    rig.until("the reply", |r| r.replied("a", "five")).await;
    assert_eq!(said(&rig, "so it was dropped"), 1, "said once");
}
