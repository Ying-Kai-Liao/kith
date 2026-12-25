//! A session that is both a question of its mode (`session_mode`) and one a run may not continue: another account's, or,
//! for an isolated run, not marked isolated (`kith_kernel::launch::isolated`). And the new session made for it refused:
//! the place keeps the old id, so the next start still knows why it needs a new one.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::{Rig, SWITCHED, drop_process, flag, prompts, say_mode, sessions_made};
use crate::store::{BotConfig, Lane};
use kith_kernel::launch::isolated;
use serde_json::json;
use std::path::PathBuf;

const ACCOUNT: &str = "the agent's main account changed";
const RESTARTED: &str = "This is a new session of this chat.";
const NARROWED: &str = "the earlier one had more access";
const ACCOUNT_NOTICE: &str = "main account changed — starting a fresh session";

/// The folder of the marks of isolated sessions, as the stand-in kernel names it.
fn machine(rig: &Rig) -> PathBuf {
    rig.dir.join("machine")
}

/// The id stored for the bot's own place: a person's actor keeps it under its own name, not on the bot.
fn stored(rig: &Rig) -> Option<String> {
    let key = crate::store::lane_key("session", "a#room-r-1", &Lane::main("a"));
    rig.hub.store.kv_get(&key).filter(|s| !s.is_empty()).or_else(|| rig.chat_session("a"))
}

fn unflag(rig: &Rig, name: &str) {
    std::fs::remove_file(rig.dir.join("a").join(name)).unwrap();
}

/// One turn, then its process goes: the next one loads or replaces the stored `sess-a`.
async fn a_stored_session(person: Option<&str>) -> Rig {
    let rig = Rig::new_as(&["a"], SWITCHED, person);
    rig.distinct_sessions("a");
    rig.send("a", "the blue door").await;
    rig.until("the reply", |r| r.replied("a", "the blue door")).await;
    rig.until("its end", |r| r.turn_state(1) == "done").await;
    drop_process(&rig).await;
    assert_eq!(stored(&rig).as_deref(), Some("sess-a"));
    rig
}

/// The last prompt's accounts of the earlier chat: which of the three reasons it names, and that it holds the messages.
fn told(rig: &Rig) -> (usize, String) {
    let last = prompts(rig).pop().unwrap();
    let accounts = [ACCOUNT, RESTARTED, NARROWED].iter().map(|why| last.matches(why).count()).sum();
    assert!(last.contains("the blue door"), "{last}");
    (accounts, last)
}

fn notices(rig: &Rig, containing: &str) -> usize {
    rig.texts("a", "notice").iter().filter(|t| t.contains(containing)).count()
}

/// The new session is refused twice and then let through: the old id stays through the refusals, is never loaded, each
/// refusal is one line, and the session that goes through is told why it is new, once.
async fn a_refused_new_session_keeps_the_old_id(rig: &Rig, wanted: &str) {
    flag(rig, "wider-new");
    for (n, text) in [(1, "one"), (2, "two")] {
        rig.send("a", text).await;
        rig.until("the refusal", |r| notices(r, "the request was not run") == n && r.live_claims() == 0).await;
        rig.until("the process stopped", |r| r.w().procs.is_empty()).await;
        assert_eq!(stored(rig).as_deref(), Some("sess-a"), "the old id is kept");
        assert_eq!(sessions_made(rig), 1 + n, "one start a message");
        assert_eq!(rig.texts("a", "notice").len(), n, "{:?}", rig.texts("a", "notice"));
        assert_eq!(prompts(rig).len(), 1, "never prompted");
    }
    unflag(rig, "wider-new");
    rig.send("a", "three").await;
    rig.until("the reply", |r| r.replied("a", "three")).await;
    let (accounts, last) = told(rig);
    assert!(accounts == 1 && last.contains(wanted), "{last}");
    assert!(rig.loads("a").is_empty(), "the old session was never loaded: {:?}", rig.loads("a"));
    assert_eq!(stored(rig).as_deref(), Some("sess-a-3"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_session_after_an_account_change_keeps_the_old_id() {
    let rig = a_stored_session(None).await;
    std::fs::write(rig.dir.join("a/account"), "claude:work").unwrap();
    rig.w().account = "claude:work".into();
    a_refused_new_session_keeps_the_old_id(&rig, ACCOUNT).await;
    assert_eq!(notices(&rig, ACCOUNT_NOTICE), 1, "said once, with the session that was kept");
}

/// A guest's session with no mark (one from before marks, or one the owner's run took): the new one is refused, then
/// allowed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_guests_refused_session_in_place_of_one_not_isolated_keeps_the_old_id() {
    let rig = a_stored_session(Some("room-r-1")).await;
    assert!(isolated::marked(&machine(&rig), "sess-a"), "a guest's session is marked");
    isolated::unmark(&machine(&rig), "sess-a");
    a_refused_new_session_keeps_the_old_id(&rig, RESTARTED).await;
    assert!(isolated::marked(&machine(&rig), "sess-a-3"));
}

/// New session after a refusal drops the old id like any other: it does not come back, and nothing is said of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_old_id_kept_by_a_refusal_goes_with_new_session() {
    let rig = a_stored_session(None).await;
    std::fs::write(rig.dir.join("a/account"), "claude:work").unwrap();
    rig.w().account = "claude:work".into();
    flag(&rig, "wider-new");
    rig.send("a", "one").await;
    rig.until("the refusal", |r| notices(r, "the request was not run") == 1 && r.live_claims() == 0).await;
    rig.new_session("a").await;
    rig.until("the session dropped", |r| r.chat_session("a").is_none()).await;
    rig.send("a", "two").await;
    rig.until("the refusal", |r| notices(r, "the request was not run") == 2 && r.live_claims() == 0).await;
    assert_eq!(rig.chat_session("a"), None);
}

/// Not isolated is decided before any load, so a session that would also be wider is never loaded: one new session, one
/// reason, and it is marked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_guests_session_not_isolated_and_wider_is_replaced_unloaded() {
    let rig = a_stored_session(Some("room-r-1")).await;
    isolated::unmark(&machine(&rig), "sess-a");
    flag(&rig, "wider-load");
    rig.send("a", "two").await;
    rig.until("the reply", |r| r.replied("a", "two")).await;
    let (accounts, last) = told(&rig);
    assert!(accounts == 1 && last.contains(RESTARTED), "{last}");
    assert!(rig.loads("a").is_empty(), "never loaded: {:?}", rig.loads("a"));
    assert_eq!(notices(&rig, "so it was dropped"), 0);
    assert!(isolated::marked(&machine(&rig), "sess-a-1"));
}

/// A guest's session made in a wider one's place is marked too: the turn after it loads it and starts no third.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_guests_replacement_for_a_wider_session_is_marked_isolated() {
    let rig = a_stored_session(Some("room-r-1")).await;
    flag(&rig, "wider-load");
    rig.send("a", "two").await;
    rig.until("the reply", |r| r.replied("a", "two")).await;
    rig.until("its end", |r| r.live_claims() == 0).await;
    let (accounts, last) = told(&rig);
    assert!(accounts == 1 && last.contains(NARROWED), "{last}");
    assert!(isolated::marked(&machine(&rig), "sess-a-1"));
    drop_process(&rig).await;
    unflag(&rig, "wider-load");
    rig.send("a", "three").await;
    rig.until("the reply", |r| r.replied("a", "three")).await;
    assert_eq!(rig.loads("a").last().map(String::as_str), Some("sess-a-1"));
    assert_eq!(sessions_made(&rig), 2);
}

/// The owner's run is not isolated: the session it loads loses its mark, though it is then dropped as wider.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wider_session_the_owner_loads_loses_its_isolated_mark() {
    let rig = a_stored_session(None).await;
    isolated::mark(&machine(&rig), "sess-a");
    flag(&rig, "wider-load");
    rig.send("a", "two").await;
    rig.until("the reply", |r| r.replied("a", "two")).await;
    assert_eq!(rig.loads("a"), ["sess-a"]);
    assert_eq!(rig.chat_session("a").as_deref(), Some("sess-a-1"), "dropped");
    assert!(!isolated::marked(&machine(&rig), "sess-a"));
}

/// An invited person's session that stays in a mode stricter than asked, but not the asked one or `default`, is not
/// prompted either.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_guests_session_left_in_another_mode_is_not_prompted() {
    let rig = Rig::new_as(&["a"], SWITCHED, Some("room-r-1"));
    say_mode(&rig, "wider-new", "plan");
    rig.send("a", "one").await;
    // A guest reads no raw error.
    rig.until("the failure", |r| r.noticed("a", "Couldn't start the agent")).await;
    assert!(!rig.prompted("a"), "never prompted");
    assert_eq!(stored(&rig), None);
    // Nothing else stopped it: in the asked mode the next message is answered.
    unflag(&rig, "wider-new");
    rig.send("a", "two").await;
    rig.until("the reply", |r| r.replied("a", "two")).await;
}

/// A room's new session takes a dropped one's place for another reason too: what a dropped one is told stays out of a
/// room, and the other reason's messages still go.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_room_session_new_for_two_reasons_is_still_told() {
    use crate::chat::room_turn::{RoomBasis, room_person_id};
    let rig = Rig::new(&["a"], SWITCHED);
    rig.distinct_sessions("a");
    rig.hub.store.kv_set(crate::chat::room_people::FLAG, "on").unwrap();
    let auth = rig.dir.join("kith-auth");
    std::fs::write(&auth, "#!/bin/sh\necho '{\"allowed\": true, \"owner\": false}'\n").unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&auth, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    *crate::remote::account::TEST_BIN.lock().unwrap() = Some(auth);
    let cfg: BotConfig =
        serde_json::from_value(json!({"id": "", "kind": "group", "name": "Crew", "members": ["a"]})).unwrap();
    let room = rig.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned();
    let joined = json!({"notice": "personJoined", "style": "info", "text": "personJoined"});
    rig.hub.store.join_room_person(&room, "ann", &joined).unwrap().unwrap();
    let lane = Lane::main(&room);
    let person = room_person_id(&room, RoomBasis::read(&rig.hub.store, &room).join_gen);
    let say = |text: &'static str| {
        crate::api::dispatch(
            &rig.hub,
            &crate::api::devices::Caller::Local,
            "send",
            json!({"botId": room, "text": text}),
        )
    };

    say("@a QUIET one").await.unwrap();
    rig.until("the first room turn's end", |r| r.ended_claims() == 1 && r.w().procs.is_empty()).await;
    isolated::unmark(&machine(&rig), "sess-a");
    let moved = crate::store::lane_key("moved-off", &format!("a#{person}"), &lane);
    rig.hub.store.kv_set(&moved, "\t*").unwrap();
    say("@a QUIET two").await.unwrap();
    rig.until("the second room turn's end", |r| prompts(r).len() == 2 && r.live_claims() == 0).await;
    *crate::remote::account::TEST_BIN.lock().unwrap() = None;

    let last = prompts(&rig).pop().unwrap();
    assert!(last.matches(RESTARTED).count() == 1 && !last.contains(NARROWED), "{last}");
}
