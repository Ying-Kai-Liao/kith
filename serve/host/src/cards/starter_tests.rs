use super::starter::chain;
use super::tests::{ask, guest_run, joined, ls, owner_run, shown, window};
use super::*;
use crate::api::rig::Rig;
use crate::runauth::{AskReply, ask_identity};

/// A rig with a chat for `house` that resumes nothing by itself and keeps its writer claims off Kai's real state.
async fn rig() -> Rig {
    let r = Rig::new().await;
    r.owner_bot("house");
    r.hub.terminal.set_env(crate::terminal::Env { state: r.dir.join("claims"), sessions: None });
    r.hub.store.kv_set(RESUME_KEY, "off").unwrap();
    window(&r.hub, 0);
    r
}

fn bash(command: &str) -> Value {
    json!({"command": command})
}

fn terminal(session: &str) -> RunIdentity {
    RunIdentity { interactive: true, ..owner_run(session) }
}

fn scheduled(session: &str, turn: &str) -> RunIdentity {
    RunIdentity { schedule: Some(turn.into()), ..owner_run(session) }
}

fn chain_on(r: &Rig, card: &Card) -> Value {
    r.hub.store.entry(card.entry_id.as_ref().unwrap()).unwrap().data["chain"].clone()
}

/// The card `who` opens for `command`, left parked: its run exits before any answer.
async fn parked(r: &Rig, who: &RunIdentity, command: &str) -> Card {
    let first = request_permission(&r.hub, who, "Bash", &bash(command)).await;
    assert!(!first.allow && first.waiting, "{first:?}");
    let card = shown(&r.hub).await;
    run_exited(&r.hub, &who.run_id);
    card
}

/// A parked card answered yes, its resume claimed: what the store holds while the resumed run works.
async fn resuming(r: &Rig, who: &RunIdentity, command: &str) -> Card {
    let card = parked(r, who, command).await;
    answer(&r.hub, card.entry_id.as_ref().unwrap(), Some("allow"), None).unwrap();
    assert!(r.hub.store.card_resume_claim(&card.id, now_ms()).unwrap());
    r.hub.store.card(&card.id).unwrap()
}

/// What the card of the kernel's resumed run says: a new run id and a token holding only the session.
async fn resumed_says(r: &Rig, session: &str, command: &str) -> Value {
    chain_on(r, &parked(r, &owner_run(session), command).await)
}

#[tokio::test]
async fn every_label_comes_from_what_the_token_holds() {
    let r = rig().await;
    let says = |who: &RunIdentity| chain(&r.hub.store, who).unwrap().strip_prefix("house, ").unwrap().to_owned();
    let asked = |by: Option<&str>| ask_identity("house", "s", AskReply::parse("ask-1", by));
    let bare = "from a command on this Mac";

    assert_eq!(says(&asked(Some("architect"))), "asked by architect");
    assert_eq!(says(&asked(None)), bare);
    assert_eq!(says(&scheduled("s", "house:brief:claude")), "routine brief");
    assert_eq!(says(&owner_run("schedule:house:brief:claude")), "routine brief");
    assert_eq!(says(&scheduled("s", "house:fu-0a1b2c3d4e5f:claude")), "a follow-up");
    assert_eq!(says(&scheduled("s", "house:3f2b8c1a-9d4e-4f6a-b1c2-7e8f9a0b1c2d:claude")), "a routine");
    assert_eq!(says(&scheduled("s", "house:job-9f8e7d6c5b4a:claude")), "a routine");
    assert_eq!(says(&scheduled("s", "house:deadbeef:claude")), "routine deadbeef", "a word");
    assert_eq!(says(&scheduled("s", "house:report-20261228:claude")), "routine report-20261228", "a date");
    for malformed in ["", "house:brief", "money:brief:claude", "house:brief:", "house:a:b:c", "house::claude"] {
        assert_eq!(says(&scheduled("s", malformed)), bare, "{malformed:?}");
        assert_eq!(says(&owner_run(&format!("schedule:{malformed}"))), bare, "{malformed:?}");
    }

    assert_eq!(says(&owner_run("telegram:42#house")), "from a channel");
    assert_eq!(says(&RunIdentity { owner_channel: true, ..owner_run("s") }), "from a channel");
    for other in ["telegram:42#money", "continue:/a:b#house", "plain#house"] {
        assert_eq!(says(&owner_run(other)), bare, "{other}");
    }
    assert_eq!(says(&owner_run("acp:bot1:thread")), "from your app chat");
    assert_eq!(says(&owner_run("acp::thread")), bare);
    assert_eq!(says(&terminal("s")), "from your terminal");
    assert_eq!(says(&owner_run("s")), bare);

    // Precedence: a reply over a schedule over a channel over the app chat over the terminal.
    let all = RunIdentity {
        owner_channel: true,
        interactive: true,
        schedule: Some("house:brief:claude".into()),
        ..asked(Some("architect"))
    };
    assert_eq!(says(&all), "asked by architect");
    let no_reply = RunIdentity { reply: None, ..all };
    assert_eq!(says(&no_reply), "routine brief");
    assert_eq!(says(&RunIdentity { schedule: None, ..no_reply }), "from a channel");
    assert_eq!(says(&RunIdentity { interactive: true, ..owner_run("acp:bot1:") }), "from your app chat");

    // A name loses what a reader can't see and stops at 40 characters.
    let hidden = scheduled("s", "house:br\u{202e}ie\u{200b}f\n:claude");
    assert_eq!(says(&hidden), "routine brief");
    assert_eq!(says(&scheduled("s", "house:\u{200b}:claude")), bare);
    let long = "a-very-long-name".repeat(5);
    assert_eq!(says(&scheduled("s", &format!("house:{long}:claude"))), format!("routine {}", &long[..40]));
    let by = AskReply { to: "ask-1".into(), asked_by: Some(format!("\u{feff}{long}")) };
    assert_eq!(says(&ask_identity("house", "s", Some(by))), format!("asked by {}", &long[..40]));
}

#[tokio::test]
async fn a_persons_run_has_no_starter_and_keeps_its_heading() {
    let r = rig().await;
    window(&r.hub, 20);
    joined(&r, "member").await;
    let who = guest_run("sam", "1:1:house:sam");
    assert_eq!(chain(&r.hub.store, &who), None);
    let input = json!({"url": "https://example.com/starter-guest"});
    let _call = ask(&r.hub, who, "WebFetch", input);
    let card = shown(&r.hub).await;
    assert_eq!(chain_on(&r, &card), Value::Null);
    let title = r.hub.store.entry(card.entry_id.as_ref().unwrap()).unwrap().data["title"].clone();
    let want = format!("house needs you\n{}", title.as_str().unwrap());
    assert!(crate::remote::push::SENT.lock().unwrap().contains(&want), "{want}");
}

#[tokio::test]
async fn the_push_names_the_starter_and_a_new_approver_is_told_the_same() {
    let r = rig().await;
    let card = parked(&r, &terminal("s"), "echo starter-push").await;
    let pushes = || {
        let sent = crate::remote::push::SENT.lock().unwrap();
        sent.iter().filter(|m| m.ends_with("echo starter-push")).cloned().collect::<Vec<_>>()
    };
    let first = pushes();
    assert_eq!(first.len(), 1, "{first:?}");
    assert!(first[0].starts_with("house needs you · from your terminal\n"), "{first:?}");

    approver_changed(&r.hub, &card, None);
    assert_eq!(pushes().last(), Some(&first[0]));

    let who = ask_identity("house", "asked", AskReply::parse("ask-1", Some("architect")));
    parked(&r, &who, "echo starter-asked").await;
    let asked = "house needs you · asked by architect\n";
    assert!(
        crate::remote::push::SENT.lock().unwrap().iter().any(|m| m.starts_with(asked) && m.ends_with("starter-asked"))
    );

    // A card stored before chains were written is headed by its chat.
    let entry_id = card.entry_id.as_ref().unwrap();
    let mut data = r.hub.store.entry(entry_id).unwrap().data;
    data.as_object_mut().unwrap().remove("chain");
    r.hub.set_entry(entry_id, &data);
    approver_changed(&r.hub, &card, None);
    assert!(pushes().last().unwrap().starts_with("house needs you\n"), "{:?}", pushes());
}

#[tokio::test]
async fn a_resumed_terminal_run_names_who_started_the_first_one() {
    let r = rig().await;
    resuming(&r, &terminal("term"), "echo one").await;
    assert_eq!(resumed_says(&r, "term", "echo two").await, "house, from your terminal");
}

#[tokio::test]
async fn a_resumed_routine_run_names_the_routine_after_it_used_the_yes() {
    let r = rig().await;
    let first = resuming(&r, &scheduled("job", "house:brief:claude"), "echo one").await;
    // The ordinary path: the resumed run makes the approved call, which uses the card's yes.
    let again = request_permission(&r.hub, &owner_run("job"), "Bash", &bash("echo one")).await;
    assert!(again.allow, "{again:?}");
    assert_eq!(r.hub.store.card(&first.id).unwrap().state, CardState::Used);
    assert_eq!(resumed_says(&r, "job", "echo two").await, "house, routine brief");
}

#[tokio::test]
async fn a_third_card_after_a_second_resume_still_names_the_starter() {
    let r = rig().await;
    let first = resuming(&r, &terminal("term"), "echo one").await;
    let second = resuming(&r, &owner_run("term"), "echo two").await;
    assert!(r.hub.store.card_resume_applied(&first.id, now_ms()).unwrap());
    assert_eq!(chain_on(&r, &second), "house, from your terminal");
    assert_eq!(resumed_says(&r, "term", "echo three").await, "house, from your terminal");
}

#[tokio::test]
async fn only_an_in_flight_resume_of_the_same_agent_and_session_is_carried() {
    let r = rig().await;
    let bare = "house, from a command on this Mac";

    // Approved but not resumed yet.
    let card = parked(&r, &terminal("term"), "echo one").await;
    answer(&r.hub, card.entry_id.as_ref().unwrap(), Some("allow"), None).unwrap();
    assert_eq!(resumed_says(&r, "term", "echo early").await, bare);

    assert!(r.hub.store.card_resume_claim(&card.id, now_ms()).unwrap());
    assert_eq!(resumed_says(&r, "other", "echo elsewhere").await, bare);
    let money = ask_identity("money", "term", None);
    assert_eq!(chain(&r.hub.store, &money).unwrap(), "money, from a command on this Mac");

    // Tokens that say what kind of run they are never take another card's label.
    let session = "run:o:term";
    let silent_reply = ask_identity("house", "term", AskReply::parse("ask-1", None));
    let bad_schedule = scheduled("term", "nonsense");
    for who in [silent_reply, bad_schedule] {
        assert_eq!(who.session, session);
        assert_eq!(chain(&r.hub.store, &who).unwrap(), bare);
    }
    assert_eq!(chain(&r.hub.store, &owner_run("term")).unwrap(), "house, from your terminal");

    assert!(r.hub.store.card_resume_applied(&card.id, now_ms()).unwrap());
    assert_eq!(resumed_says(&r, "term", "echo later").await, bare);
}

#[tokio::test]
async fn an_in_flight_card_without_a_chain_carries_nothing() {
    let r = rig().await;
    let card = resuming(&r, &terminal("term"), "echo one").await;
    let entry_id = card.entry_id.as_ref().unwrap();
    let mut data = r.hub.store.entry(entry_id).unwrap().data;
    data.as_object_mut().unwrap().remove("chain");
    r.hub.set_entry(entry_id, &data);
    assert_eq!(resumed_says(&r, "term", "echo two").await, "house, from a command on this Mac");
}

#[tokio::test]
async fn a_live_card_of_a_resumed_run_is_labelled_once() {
    let r = rig().await;
    resuming(&r, &terminal("term"), "echo one").await;
    window(&r.hub, 20);
    let _call = ask(&r.hub, owner_run("term"), "Bash", ls());
    let card = shown(&r.hub).await;
    assert_eq!(chain_on(&r, &card), "house, from your terminal");
}
