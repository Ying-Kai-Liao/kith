//! Calls from an agent to its person: ringing, answering, the missed line, busy, the rate limit and who hears it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use crate::api::devices::Caller;
use crate::api::rig::Rig;
use crate::api::{dispatch, events_stream};
use crate::remote::members::{self, Listed};
use futures::StreamExt;

async fn rpc(r: &Rig, caller: &Caller, method: &str, b: Value) -> Result<Value> {
    dispatch(&r.hub, caller, method, b).await
}

/// `sam`, invited to `house`, with a phone and a chat of their own.
async fn sam(r: &Rig) -> (Caller, String) {
    let made =
        rpc(r, &Caller::Local, "createInvite", json!({"name": "Sam", "agents": {"house": "member"}})).await.unwrap();
    let listed = [Listed {
        membership_id: "mem_sam".into(),
        user_id: "user_sam".into(),
        invite_id: made["inviteId"].as_str().unwrap().into(),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
    let phone = r.device("sam-phone", Some("sam"));
    let chat =
        rpc(r, &phone, "startChat", json!({"agent": "house"})).await.unwrap()["bot"]["id"].as_str().unwrap().to_owned();
    (phone, chat)
}

async fn calls_seen(r: &Rig, caller: &Caller) -> Vec<Value> {
    let stream = events_stream(&r.hub, 0, None, caller).unwrap();
    Box::pin(stream)
        .take_until(tokio::time::sleep(Duration::from_millis(300)))
        .collect::<Vec<_>>()
        .await
        .into_iter()
        .filter(|e| e["type"] == "call")
        .collect()
}

fn ring_for(r: &Rig, bot: &str, reason: &str) -> Value {
    ring(&r.hub, bot, reason, None).unwrap()
}

fn notices(r: &Rig, bot: &str) -> Vec<Value> {
    r.hub.store.history(bot, i64::MAX, 50).unwrap().into_iter().filter(|e| e.kind == "notice").map(|e| e.data).collect()
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_call_rings_once_and_the_first_answer_wins() {
    let r = Rig::new().await;
    let bot = r.owner_bot("house");
    let out = ring_for(&r, &bot, "  the\nbill is   due ");
    assert_eq!(out["status"], "ringing");
    let id = out["id"].as_str().unwrap().to_owned();

    let seen = calls_seen(&r, &Caller::Local).await;
    assert_eq!(seen.len(), 1, "an app that connects while it rings gets the call");
    assert_eq!(seen[0]["call"]["reason"], "the bill is due");
    assert_eq!(seen[0]["call"]["botId"], bot.as_str());
    assert_eq!(seen[0]["call"]["state"], "ringing");

    let owner = r.device("owner-phone", None);
    let accepted = rpc(&r, &owner, "callAccept", json!({"id": id})).await.unwrap();
    assert_eq!(accepted["botId"], bot.as_str());
    let late = rpc(&r, &Caller::Local, "callAccept", json!({"id": id})).await.unwrap_err();
    assert!(late.to_string().contains("already accepted"), "{late:#}");
    let late = rpc(&r, &Caller::Local, "callDecline", json!({"id": id})).await.unwrap_err();
    assert!(late.to_string().contains("already accepted"), "{late:#}");
    assert_eq!(calls_seen(&r, &Caller::Local).await, Vec::<Value>::new(), "nothing rings any more");
    assert_eq!(notices(&r, &bot), Vec::<Value>::new(), "an accepted call leaves its line once the call is live");

    // The agent speaks first, once, on a line that isn't the person's words.
    rpc(&r, &owner, "callGreet", json!({"id": id})).await.unwrap();
    assert!(rpc(&r, &owner, "callGreet", json!({"id": id})).await.is_err());
    assert_eq!(notices(&r, &bot)[0]["text"], "house called: the bill is due");
    // Its end frees the person for the next call.
    assert_eq!(ring_for(&r, &r.owner_bot("money"), "x")["status"], "busy");
    r.hub.calls.ended(&bot);
    assert_eq!(ring_for(&r, &r.owner_bot("money"), "x")["status"], "ringing");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn declining_and_ringing_out_leave_a_line_in_the_chat() {
    let r = Rig::new().await;
    let bot = r.owner_bot("house");
    let id = ring_for(&r, &bot, "lunch?")["id"].as_str().unwrap().to_owned();
    rpc(&r, &Caller::Local, "callDecline", json!({"id": id})).await.unwrap();
    let lines = notices(&r, &bot);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["text"], "house tried to call: lunch?");
    assert_eq!(lines[0]["missedCall"], true);
    assert_eq!(lines[0]["callState"], "declined");
    assert!(rpc(&r, &Caller::Local, "callDecline", json!({"id": id})).await.is_err(), "decline after the fact");

    // Nobody answers: it rings out.
    r.hub.calls.set_ring_ms(40);
    let money = r.owner_bot("money");
    let out = ring_and_wait(&r.hub, &money, "late", None, true).await.unwrap();
    assert_eq!(out["status"], "missed");
    assert_eq!(notices(&r, &money)[0]["text"], "money tried to call: late");
    assert_eq!(notices(&r, &money)[0]["callState"], "missed");
    assert!(rpc(&r, &Caller::Local, "callAccept", json!({"id": out["id"]})).await.is_err(), "accept after the timeout");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_person_is_on_one_call_and_the_owners_chat_may_ring_again() {
    let r = Rig::new().await;
    let (house, money) = (r.owner_bot("house"), r.owner_bot("money"));
    let id = ring_for(&r, &house, "one")["id"].as_str().unwrap().to_owned();
    assert_eq!(ring_for(&r, &money, "two")["status"], "busy", "another agent while one rings");
    assert_eq!(ring_for(&r, &house, "again")["status"], "busy", "the same agent twice quickly");
    decline_now(&r, &id);

    // Declined, so nobody is busy: the owner's chat may ring again at once, however often it has.
    for n in 0..8 {
        let again = ring_for(&r, &house, "again");
        assert_eq!(again["status"], "ringing", "ring {n}");
        decline_now(&r, again["id"].as_str().unwrap());
    }
    assert_eq!(ring(&r.hub, "unknown", "x", None).unwrap(), json!({"status": "not-allowed"}));
}

fn decline_now(r: &Rig, id: &str) {
    settle(&r.hub, id, State::Declined, None).unwrap();
}

/// Moves every ring the floor remembers for `chat` this far into the past.
fn age(r: &Rig, chat: &str, ms: i64) {
    r.hub.calls.inner.locked().rung.get_mut(chat).unwrap().iter_mut().for_each(|t| *t -= ms);
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_invited_persons_chat_rings_once_per_ten_minutes_and_six_times_a_day() {
    let r = Rig::new().await;
    let mine = r.owner_bot("house");
    let (_, theirs) = sam(&r).await;
    let sam_run = env_for(&r.hub, &theirs);

    let first = cli(&r, &sam_run, "first").await;
    assert_eq!(first["status"], "ringing");
    decline_now(&r, first["id"].as_str().unwrap());
    // Sam is free again, but the chat rang just now: the second within 10 minutes is refused, whatever `from` it names.
    let second = cli(&r, &sam_run, "second").await;
    assert_eq!(second["status"], "rate-limited");
    assert!(second["retryAfterSeconds"].as_i64().unwrap() > 500, "{second}");
    let (chat, key) = env_of(&sam_run);
    let other_from = json!({"chat": chat, "key": key, "reason": "x", "from": "architect"});
    assert_eq!(rpc(&r, &Caller::Local, "callPerson", other_from).await.unwrap()["status"], "rate-limited");
    // The owner's chat with the same agent is not held by Sam's floor.
    let owners = ring_for(&r, &mine, "owner");
    assert_eq!(owners["status"], "ringing");
    decline_now(&r, owners["id"].as_str().unwrap());

    // Ten minutes on, Sam's chat rings again, up to six in a day; the seventh is refused until the oldest is a day old.
    age(&r, &theirs, 11 * 60 * 1000);
    for n in 2..=6 {
        let out = cli(&r, &sam_run, "again").await;
        assert_eq!(out["status"], "ringing", "call {n}");
        decline_now(&r, out["id"].as_str().unwrap());
        age(&r, &theirs, 11 * 60 * 1000);
    }
    let seventh = cli(&r, &sam_run, "seventh").await;
    assert_eq!(seventh["status"], "rate-limited", "six in the last day");
    let wait = seventh["retryAfterSeconds"].as_i64().unwrap();
    assert!(wait > 22 * 60 * 60, "waits for the oldest call to be a day old: {wait}");
    age(&r, &theirs, wait * 1000);
    assert_eq!(cli(&r, &sam_run, "next day").await["status"], "ringing");
}

/// The floor is the chat's: a person renamed in the chat's row (or any change of the id it names) starts no new count.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn the_floor_follows_the_chat_not_the_persons_id() {
    let r = Rig::new().await;
    r.owner_bot("house");
    let (_, theirs) = sam(&r).await;
    let first = ring_for(&r, &theirs, "first");
    decline_now(&r, first["id"].as_str().unwrap());
    let mut row = r.hub.store.bot(&theirs).unwrap().unwrap();
    row.config.person = Some("samuel".into());
    r.hub.store.save_bot(&row.config).unwrap();
    assert_eq!(ring_for(&r, &theirs, "renamed")["status"], "rate-limited");
}

#[tokio::test]
async fn the_ring_history_survives_a_restart() {
    let dir = std::env::temp_dir().join(format!("kith-calls-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("call-floor.json");
    let first = Calls::open(Some(path.clone()), RING_MS);
    first.save(&HashMap::from([("sams-chat".to_owned(), vec![now_ms() - 1000])]));
    let again = Calls::open(Some(path), RING_MS);
    assert_eq!(again.inner.locked().rung["sams-chat"].len(), 1);
    assert!(Calls::open(None, RING_MS).inner.locked().rung.is_empty());
    // A corrupt file starts the floor empty rather than stopping the host.
    std::fs::write(dir.join("call-floor.json"), b"{not json").unwrap();
    assert!(Calls::open(Some(dir.join("call-floor.json")), RING_MS).inner.locked().rung.is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_call_reaches_only_the_person_whose_chat_it_is() {
    let r = Rig::new().await;
    let mine = r.owner_bot("house");
    let (phone, theirs) = sam(&r).await;

    // The owner's call: the owner hears it, Sam does not and cannot answer it.
    let owners = ring_for(&r, &mine, "owner only");
    let id = owners["id"].as_str().unwrap().to_owned();
    assert_eq!(calls_seen(&r, &Caller::Local).await.len(), 1);
    assert_eq!(calls_seen(&r, &phone).await, Vec::<Value>::new());
    for method in ["callAccept", "callDecline", "callGreet"] {
        let e = rpc(&r, &phone, method, json!({"id": id})).await.unwrap_err();
        assert!(e.to_string().contains("gone"), "{method}: {e:#}");
    }
    decline_now(&r, &id);

    // Sam's call: only Sam's devices; the owner's stream and answers are shut out. Sam being called is not busy for the owner.
    let sams = ring_for(&r, &theirs, "sam only");
    assert_eq!(sams["status"], "ringing");
    let sid = sams["id"].as_str().unwrap().to_owned();
    assert_eq!(calls_seen(&r, &phone).await.len(), 1);
    assert_eq!(calls_seen(&r, &Caller::Local).await, Vec::<Value>::new(), "the owner never hears an invitee's call");
    let e = rpc(&r, &Caller::Local, "callAccept", json!({"id": sid})).await.unwrap_err();
    assert!(e.to_string().contains("gone"), "{e:#}");
    rpc(&r, &phone, "callAccept", json!({"id": sid})).await.unwrap();

    // The loopback call is the agent's alone: no device, member or not, may place one.
    assert!(rpc(&r, &phone, "callPerson", json!({"agent": "house", "reason": "x"})).await.is_err());
    let owner = r.device("owner-phone", None);
    assert!(rpc(&r, &owner, "callPerson", json!({"agent": "house", "reason": "x"})).await.is_err());
}

fn env_of(env: &[(String, String)]) -> (String, String) {
    let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
    (get("KITH_CALL_CHAT"), get("KITH_CALL_KEY"))
}

async fn cli(r: &Rig, env: &[(String, String)], reason: &str) -> Value {
    let (chat, key) = env_of(env);
    rpc(r, &Caller::Local, "callPerson", json!({"chat": chat, "key": key, "reason": reason})).await.unwrap()
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn every_kind_of_run_rings_only_the_person_it_serves() {
    let r = Rig::new().await;
    let mine = r.owner_bot("house");
    let (phone, theirs) = sam(&r).await;
    let owner_phone = r.device("owner-phone", None);

    // An app chat's run (a routine runs on its chat's actor, so it gets the same): the owner's chat rings the owner.
    let app = env_for(&r.hub, &mine);
    assert_eq!(cli(&r, &app, "from the app").await["status"], "ringing");
    assert_eq!(calls_seen(&r, &owner_phone).await.len(), 1);
    assert_eq!(calls_seen(&r, &phone).await, Vec::<Value>::new());
    r.hub.calls.inner.locked().calls.clear();

    // A channel run for the owner gets the owner's chat; for an invitee, that invitee's.
    let owner_channel = run_env(&r.hub, "house", None);
    assert_eq!(env_of(&owner_channel).0, mine);
    assert_eq!(cli(&r, &owner_channel, "owner channel").await["status"], "ringing");
    assert_eq!(calls_seen(&r, &Caller::Local).await.len(), 1);
    r.hub.calls.inner.locked().calls.clear();

    let sam_channel = run_env(&r.hub, "house", Some("sam"));
    assert_eq!(env_of(&sam_channel).0, theirs);
    assert_eq!(cli(&r, &sam_channel, "sam channel").await["status"], "ringing");
    assert_eq!(calls_seen(&r, &phone).await.len(), 1);
    assert_eq!(
        calls_seen(&r, &Caller::Local).await,
        Vec::<Value>::new(),
        "an invitee's channel run never reaches the owner"
    );
    r.hub.calls.inner.locked().calls.clear();

    // A person with no app chat with the agent, or an agent they don't have: no key at all.
    assert_eq!(run_env(&r.hub, "house", Some("kim")), Vec::<(String, String)>::new());
    assert_eq!(run_env(&r.hub, "money", None), Vec::<(String, String)>::new());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_forged_or_mismatched_key_rings_nobody() {
    let r = Rig::new().await;
    let mine = r.owner_bot("house");
    let (_, theirs) = sam(&r).await;
    let (_, sam_key) = env_of(&env_for(&r.hub, &theirs));
    let (_, owner_key) = env_of(&env_for(&r.hub, &mine));
    let body = |chat: &str, key: Option<&str>| match key {
        Some(k) => json!({"chat": chat, "key": k, "reason": "hi"}),
        None => json!({"chat": chat, "reason": "hi"}),
    };
    // Sam's key on the owner's chat (the forged `KITH_PERSON=` case), the owner's on Sam's, a made-up one, a key
    // for the right chat but another person, none at all, an unknown chat.
    let forged = key(&r.hub.token, &mine, Some("sam"));
    for (chat, k) in [
        (&mine, Some(sam_key.as_str())),
        (&theirs, Some(owner_key.as_str())),
        (&mine, Some("deadbeef")),
        (&mine, Some(forged.as_str())),
        (&mine, None),
        (&"nope".to_owned(), Some(owner_key.as_str())),
    ] {
        let out = rpc(&r, &Caller::Local, "callPerson", body(chat, k)).await.unwrap();
        assert_eq!(out["status"], "not-allowed", "{chat} {k:?}");
    }
    assert_eq!(r.hub.calls.ringing(&r.hub), Vec::<Value>::new());
    let empty = rpc(&r, &Caller::Local, "callPerson", json!({"chat": mine, "key": owner_key, "reason": "  "})).await;
    assert!(empty.is_err());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_run_naming_another_agent_is_shown_by_name() {
    let r = Rig::new().await;
    let mine = r.owner_bot("house");
    let (key_chat, key) = env_of(&env_for(&r.hub, &mine));
    let body = |from: &str| json!({"chat": key_chat, "key": key, "reason": "bug", "from": from});
    let first = rpc(&r, &Caller::Local, "callPerson", body("coder")).await.unwrap();
    assert_eq!(first["status"], "ringing");
    let name = r.hub.calls.ringing(&r.hub)[0]["call"]["name"].as_str().unwrap().to_owned();
    assert!(name.starts_with("coder (for "), "{name}");
    decline_now(&r, first["id"].as_str().unwrap());
    // Whatever `from` it names, the screen says who rang and the chat is still the one called.
    for from in ["architect", "x", "house"] {
        let out = rpc(&r, &Caller::Local, "callPerson", body(from)).await.unwrap();
        assert_eq!(out["status"], "ringing", "{from}");
        decline_now(&r, out["id"].as_str().unwrap());
    }
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn run_env_is_the_owners_and_mints_only_for_the_person_asked() {
    let r = Rig::new().await;
    let mine = r.owner_bot("house");
    let (phone, theirs) = sam(&r).await;
    let ask = |person: Value| json!({"agent": "house", "person": person});

    // The owner's own process: the owner's chat for no person, Sam's for Sam, nothing for a stranger.
    let own = rpc(&r, &Caller::Local, "runEnv", ask(Value::Null)).await.unwrap();
    assert_eq!(own["chat"], mine);
    assert_eq!(own["env"]["KITH_CALL_CHAT"], mine);
    assert_eq!(own["env"]["KITH_CALL_KEY"], key(&r.hub.token, &mine, None));
    assert!(own["env"].get("KITH_RUN_OUTBOX").is_none(), "no outbox unless asked");
    let sams = rpc(&r, &Caller::Local, "runEnv", ask(json!("sam"))).await.unwrap();
    assert_eq!(sams["env"]["KITH_CALL_CHAT"], theirs);
    assert_eq!(sams["env"]["KITH_CALL_KEY"], key(&r.hub.token, &theirs, Some("sam")));
    let none = rpc(&r, &Caller::Local, "runEnv", ask(json!("kim"))).await.unwrap();
    assert_eq!(none, json!({"chat": null, "env": {}}));
    let other = rpc(&r, &Caller::Local, "runEnv", json!({"agent": "money", "person": "sam"})).await.unwrap();
    assert!(other["chat"].is_null(), "an agent the person has no chat with");

    // Not a device, not an invitee's, not a bot guest's.
    assert!(rpc(&r, &phone, "runEnv", ask(json!("sam"))).await.is_err());
    assert!(rpc(&r, &r.device("owner-phone", None), "runEnv", ask(Value::Null)).await.is_err());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_accepted_call_that_never_starts_frees_the_person() {
    let r = Rig::new().await;
    let (house, money) = (r.owner_bot("house"), r.owner_bot("money"));
    let id = ring_for(&r, &house, "x")["id"].as_str().unwrap().to_owned();
    accept(&r.hub, None, &id).unwrap();
    assert_eq!(ring_for(&r, &money, "y")["status"], "busy");
    r.hub.calls.inner.locked().calls.get_mut(&id).unwrap().settled -= 2 * GREET_MS;
    assert_eq!(ring_for(&r, &money, "y")["status"], "ringing", "no callGreet came");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_voice_call_line_is_written_at_the_start_and_filled_in_at_the_end() {
    let r = Rig::new().await;
    let bot = r.owner_bot("house");
    let started = rpc(&r, &Caller::Local, "startCall", json!({"botId": bot})).await.unwrap();
    let id = started["entry"]["id"].as_str().unwrap().to_owned();
    assert_eq!(started["entry"]["data"]["callLive"], true);
    // What is said during the call lands after the line.
    let said = r.hub.add_entry(&Lane::main(&bot), EntryKind::Notice, 1, &json!({"text": "during"})).unwrap();

    let ended = rpc(&r, &Caller::Local, "endCall", json!({"botId": bot, "entryId": id, "seconds": 16})).await.unwrap();
    assert_eq!(ended["entry"]["data"]["callSeconds"], 16);
    assert!(ended["entry"]["data"]["callLive"].is_null());
    assert!(ended["entry"]["seq"].as_i64().unwrap() < said.seq, "the record keeps its place");
    // A retry changes nothing.
    let again = rpc(&r, &Caller::Local, "endCall", json!({"botId": bot, "entryId": id, "seconds": 99})).await.unwrap();
    assert_eq!(again["entry"]["data"]["callSeconds"], 16);
    assert_eq!(notices(&r, &bot).len(), 2);
    // No entry (a call that never connected) writes nothing; a foreign id is refused.
    rpc(&r, &Caller::Local, "endCall", json!({"botId": bot, "seconds": 3})).await.unwrap();
    assert!(rpc(&r, &Caller::Local, "endCall", json!({"botId": bot, "entryId": "nope"})).await.is_err());
    assert_eq!(notices(&r, &bot).len(), 2);
    // A notice that is not a call line is not stamped with a length.
    let plain = r.hub.add_entry(&Lane::main(&bot), EntryKind::Notice, 1, &json!({"text": "hello"})).unwrap();
    let stamp = rpc(&r, &Caller::Local, "endCall", json!({"botId": bot, "entryId": plain.id, "seconds": 5})).await;
    assert!(stamp.is_err());
    assert!(r.hub.store.entry(&plain.id).unwrap().data["callSeconds"].is_null());
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_call_that_carried_a_result_leaves_it_in_the_chat_when_declined_or_missed() {
    let r = Rig::new().await;
    // Declined: the line carries the bug and its PR link beside the reason.
    let bot = r.owner_bot("house");
    let result = Some("peace-guardian is down.\n\n PR: https://github.com/o/r/pull/9 ");
    let out = ring_and_wait_with(&r.hub, &bot, "fix ready", None, result, false).await.unwrap();
    rpc(&r, &Caller::Local, "callDecline", json!({"id": out["id"]})).await.unwrap();
    let line = &notices(&r, &bot)[0];
    assert_eq!(
        line["text"],
        "house tried to call: fix ready\npeace-guardian is down.\nPR: https://github.com/o/r/pull/9"
    );
    assert_eq!(line["callResult"], "peace-guardian is down.\nPR: https://github.com/o/r/pull/9");
    assert_eq!(line["missedCall"], true);

    // Missed: the same. Another agent, so the rate limit isn't what is tested.
    r.hub.calls.set_ring_ms(40);
    let money = r.owner_bot("money");
    let out = ring_and_wait_with(&r.hub, &money, "fix ready", None, Some("bug X, PR Y"), true).await.unwrap();
    assert_eq!(out["status"], "missed");
    assert_eq!(notices(&r, &money)[0]["text"], "money tried to call: fix ready\nbug X, PR Y");

    // An empty result: the line is as before.
    let calm = r.owner_bot("calm");
    let out = ring_and_wait_with(&r.hub, &calm, "hi", None, Some("  "), true).await.unwrap();
    assert_eq!(out["status"], "missed");
    assert_eq!(notices(&r, &calm)[0]["text"], "calm tried to call: hi");
    assert!(notices(&r, &calm)[0].get("callResult").is_none());
}

fn rung_for(id: &str) -> Vec<(String, bool)> {
    let rings = crate::remote::push::RINGS.locked();
    rings.iter().filter(|(call, _, _)| call == id).map(|(_, device, voip)| (device.clone(), *voip)).collect()
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_ringing_call_is_pushed_to_its_persons_devices_only_and_even_while_the_phone_is_open() {
    let r = Rig::new().await;
    let mine = r.owner_bot("house");
    let (_, theirs) = sam(&r).await;
    let owner = r.device("owner-phone", None);
    // The owner's phone has a PushKit ticket; the owner's iPad and Sam's phone only an alert one.
    rpc(&r, &owner, "registerDevice", json!({"ticket": "owner-alert", "voipTicket": "owner-voip"})).await.unwrap();
    let ipad = r.device("owner-ipad", None);
    rpc(&r, &ipad, "registerDevice", json!({"ticket": "ipad-alert"})).await.unwrap();
    r.hub.store.add_push_ticket("sam-alert", "sam-phone", None, None, "Phone").unwrap();
    // Registering the alert ticket again keeps the PushKit one; an empty voipTicket leaves it alone too.
    rpc(&r, &owner, "registerDevice", json!({"ticket": "owner-alert-2", "voipTicket": ""})).await.unwrap();
    let kept = r.hub.store.push_tickets().into_iter().find(|t| t.device_key == "owner-phone").unwrap();
    assert_eq!(kept.voip_ticket.as_deref(), Some("owner-voip"));

    // The phone app is open: the push still goes out (the app de-duplicates; a suspended phone may count as open).
    r.hub.phone_joined(None);
    let open = ring_for(&r, &mine, "app open");
    r.hub.phone_left(None);
    let open_id = open["id"].as_str().unwrap().to_owned();
    let mut open_got = rung_for(&open_id);
    open_got.sort();
    assert_eq!(open_got, [("owner-ipad".to_owned(), false), ("owner-phone".to_owned(), true)]);
    decline_now(&r, &open_id);

    let id = ring_for(&r, &mine, "owner only")["id"].as_str().unwrap().to_owned();
    let mut got = rung_for(&id);
    got.sort();
    assert_eq!(got, [("owner-ipad".to_owned(), false), ("owner-phone".to_owned(), true)]);
    decline_now(&r, &id);

    let sid = ring_for(&r, &theirs, "sam only")["id"].as_str().unwrap().to_owned();
    assert_eq!(rung_for(&sid), [("sam-phone".to_owned(), false)]);

    // Unregistering forgets the PushKit ticket with the rest.
    rpc(&r, &owner, "unregisterDevice", json!({})).await.unwrap();
    assert!(r.hub.store.push_tickets().iter().all(|t| t.device_key != "owner-phone"));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn another_persons_open_app_does_not_hold_back_a_call() {
    let r = Rig::new().await;
    let mine = r.owner_bot("house");
    let (_, theirs) = sam(&r).await;
    let owner = r.device("owner-phone", None);
    rpc(&r, &owner, "registerDevice", json!({"ticket": "owner-alert", "voipTicket": "owner-voip"})).await.unwrap();
    r.hub.store.add_push_ticket("sam-alert", "sam-phone", None, None, "Phone").unwrap();

    // The owner's phone app is open; the call is Sam's: Sam's phone still gets its push.
    r.hub.phone_joined(None);
    let sid = ring_for(&r, &theirs, "for sam")["id"].as_str().unwrap().to_owned();
    assert_eq!(rung_for(&sid), [("sam-phone".to_owned(), false)]);
    decline_now(&r, &sid);
    r.hub.phone_left(None);

    // Sam's app is open; the owner's call still reaches the owner's VoIP ticket.
    r.hub.phone_joined(Some("sam"));
    let id = ring_for(&r, &mine, "for the owner")["id"].as_str().unwrap().to_owned();
    assert_eq!(rung_for(&id), [("owner-phone".to_owned(), true)]);
    decline_now(&r, &id);

    // ...and Sam's own open app no longer holds Sam's call (ten minutes on, past the floor).
    age(&r, &theirs, 11 * 60 * 1000);
    let held = ring_for(&r, &theirs, "app open")["id"].as_str().unwrap().to_owned();
    assert_eq!(rung_for(&held), [("sam-phone".to_owned(), false)]);
    r.hub.phone_left(Some("sam"));
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_call_is_not_pushed_to_a_ticket_whose_device_has_no_row() {
    let r = Rig::new().await;
    let mine = r.owner_bot("house");
    let owner = r.device("owner-phone", None);
    rpc(&r, &owner, "registerDevice", json!({"ticket": "owner-alert"})).await.unwrap();
    // A ticket left behind by a removed device must not read as the owner's.
    r.hub.store.add_push_ticket("gone-alert", "gone-phone", None, None, "Phone").unwrap();
    let id = ring_for(&r, &mine, "owner only")["id"].as_str().unwrap().to_owned();
    assert_eq!(rung_for(&id), [("owner-phone".to_owned(), false)]);
    decline_now(&r, &id);
}

/// No follow-up gate and, in the owner's chat, no gap: a call rings whatever run it comes from, and a second one right
/// after goes through.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_call_is_not_held_by_a_follow_up_gate_or_a_gap() {
    let r = Rig::new().await;
    let bot = r.owner_bot("house");
    let first = ring_for(&r, &bot, "first");
    assert_eq!(first["status"], "ringing");
    // Answered, so the person is free: the next ring goes straight through.
    rpc(&r, &Caller::Local, "callDecline", json!({"id": first["id"]})).await.unwrap();
    assert_eq!(ring_for(&r, &bot, "second")["status"], "ringing");
}
