//! Connect cards on a real hub, with stand-in ports in place of Composio, kith-auth and the `kith` command (a removal that
//! lands at any step is a closure the stand-in runs). Nothing here touches the real `~/.kith`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty, clippy::unused_async_trait_impl)]

use super::super::resume::tests_seen;
use super::super::tests::{owner_run, shown, window};
use super::super::{RESUME_KEY, request_permission, sweep as card_sweep};
use super::*;
use crate::api::rig::Rig;
use crate::api::roles;
use crate::runauth::{AskReply, RunIdentity, ask_identity};
use crate::store::Store;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const SESSION: &str = "6b1c2c1e-2a1d-4b38-9f55-0c1d6f9e0a11";
const APP: &str = "composio-googlecalendar";

type Hook = Mutex<Option<Box<dyn FnOnce() + Send>>>;

/// Composio, kith-auth and `kith` as a test wants them: what is ready, who holds the app, and what a step does.
#[derive(Default)]
struct Fake {
    ready: AtomicBool,
    grant_fails: AtomicBool,
    held: Mutex<Vec<String>>,
    log: Mutex<Vec<String>>,
    /// Runs inside the read of the pending account (a removal between the claim and the mark).
    on_ready: Hook,
    /// Runs inside the grant (a removal after the mark).
    on_grant: Hook,
}

impl Fake {
    fn ready() -> Self {
        let f = Self::default();
        f.ready.store(true, Ordering::SeqCst);
        f
    }

    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    fn hook(slot: &Hook) {
        if let Some(f) = slot.lock().unwrap().take() {
            f();
        }
    }
}

impl Ports for Fake {
    async fn ready(&self, _: &Store, _: &ConnectRow, _: Via) -> anyhow::Result<bool> {
        Self::hook(&self.on_ready);
        Ok(self.ready.load(Ordering::SeqCst))
    }

    async fn holders(&self, _: &str) -> anyhow::Result<Vec<String>> {
        Ok(self.held.lock().unwrap().clone())
    }

    async fn grant(&self, agent: &str, connector: &str) -> anyhow::Result<()> {
        self.log.lock().unwrap().push(format!("grant {agent} {connector}"));
        Self::hook(&self.on_grant);
        if self.grant_fails.load(Ordering::SeqCst) {
            anyhow::bail!("kith-auth refused");
        }
        let mut held = self.held.lock().unwrap();
        if !held.iter().any(|h| h == agent) {
            held.push(agent.to_owned());
        }
        Ok(())
    }

    async fn take_back(&self, agent: &str, connector: &str) -> anyhow::Result<()> {
        self.log.lock().unwrap().push(format!("take {agent} {connector}"));
        self.held.lock().unwrap().retain(|h| h != agent);
        Ok(())
    }
}

fn target(ready: bool) -> Target {
    Target {
        id: APP.to_owned(),
        kind: "composio",
        title: "Google Calendar".to_owned(),
        logo: None,
        ready,
        account: ready.then(|| "kai@example.com".to_owned()),
    }
}

struct World {
    r: Rig,
}

impl World {
    async fn new() -> Self {
        let r = Rig::new().await;
        r.owner_bot("house");
        r.owner_bot("money");
        Self { r }
    }

    fn hub(&self) -> &Arc<Hub> {
        &self.r.hub
    }

    async fn ask(&self, f: &Fake, agent: &str, session: &str, ready: bool) -> Value {
        let who = ask_identity(agent, session, None);
        ask(self.hub(), f, &Origin::run(&who), &target(ready), "to plan the week").await
    }

    fn open(&self, agent: &str) -> (Card, Value) {
        let card = self
            .hub()
            .store
            .connect_card_open_for(agent, APP)
            .unwrap_or_else(|| panic!("no open connect card of {agent}"));
        let data = self.hub().store.entry(card.entry_id.as_ref().unwrap()).unwrap().data;
        (card, data)
    }

    fn entry(&self, card: &Card) -> Value {
        self.hub().store.entry(card.entry_id.as_ref().unwrap()).unwrap().data
    }

    fn card(&self, card: &Card) -> Card {
        self.hub().store.card(&card.id).unwrap()
    }

    async fn tap(&self, f: &Fake, card: &Card) -> anyhow::Result<Value> {
        respond_with(self.hub(), f, card.entry_id.as_ref().unwrap(), Some("connect")).await
    }

    fn removal(&self) -> Box<dyn FnOnce() + Send> {
        let hub = self.hub().clone();
        Box::new(move || {
            removal::mark_owed(&hub.store, &[APP.to_owned()]).unwrap();
        })
    }
}

fn said(e: &anyhow::Error) -> String {
    e.downcast_ref::<UserError>().map_or_else(|| format!("NOT A USER ERROR: {e:#}"), |u| u.0.clone())
}

// ---- the ask

#[tokio::test]
async fn an_owner_run_gets_a_signin_card_in_the_owners_chat_with_what_an_old_app_can_answer() {
    let w = World::new().await;
    let got = w.ask(&Fake::default(), "house", SESSION, false).await;
    assert_eq!((got["ok"].as_bool(), got["carded"].as_bool()), (Some(true), Some(true)), "{got}");
    assert!(got["message"].as_str().unwrap().contains("Google Calendar"), "{got}");
    let (card, data) = w.open("house");
    assert_eq!((card.approver.as_str(), card.person.as_str(), card.tool.as_str()), ("owner", "", TOOL));
    assert_eq!((card.state, card.answerable_by.as_deref()), (CardState::Live, None), "the owner alone answers");
    assert_eq!(w.hub().store.entry(card.entry_id.as_ref().unwrap()).unwrap().kind, "permission");
    assert_eq!(data["card"], "connect");
    assert_eq!(
        data["connect"],
        json!({"service": APP, "title": "Google Calendar", "logo": null, "kind": "composio", "plan": "signin",
               "agent": "house", "why": "to plan the week", "account": null, "state": "pending"})
    );
    assert_eq!(
        data["options"],
        json!([{"optionId": "connect", "name": "Connect", "kind": "allow_once"},
               {"optionId": "deny", "name": "Not now", "kind": "reject_once"}])
    );
    let row = w.hub().store.connect_row(&card.id).unwrap();
    assert_eq!((row.service.as_str(), row.kind.as_str(), row.plan.as_str()), (APP, "composio", "signin"));
}

#[tokio::test]
async fn an_app_the_owner_is_connected_to_is_a_one_tap_grant_naming_the_account_given_out() {
    let w = World::new().await;
    w.ask(&Fake::ready(), "house", SESSION, true).await;
    let (_, data) = w.open("house");
    assert_eq!(
        (data["connect"]["plan"].as_str(), data["connect"]["account"].as_str()),
        (Some("grant"), Some("kai@example.com"))
    );
    assert_eq!(data["options"][0], json!({"optionId": "connect", "name": "Give access", "kind": "allow_once"}));
}

#[tokio::test]
async fn an_agent_that_already_holds_the_app_is_told_so_and_gets_no_card() {
    let w = World::new().await;
    let f = Fake::ready();
    f.held.lock().unwrap().push("house".into());
    let got = w.ask(&f, "house", SESSION, true).await;
    assert_eq!(got, json!({"ok": true, "carded": false, "message": format!("already yours: use {APP}")}));
    assert!(w.hub().store.connect_card_open_for("house", APP).is_none());
    // Another agent's holding says nothing about this one.
    let got = w.ask(&f, "money", "8d2c2c1e-2a1d-4b38-9f55-0c1d6f9e0c44", true).await;
    assert_eq!(got["carded"], true);
}

#[tokio::test]
async fn two_runs_of_one_agent_asking_share_one_card_and_two_agents_get_one_each() {
    let w = World::new().await;
    let f = Fake::default();
    w.ask(&f, "house", SESSION, false).await;
    let (first, _) = w.open("house");
    // A second run (another session): `card_open` alone would make a second card.
    let again = w.ask(&f, "house", "7c1c2c1e-2a1d-4b38-9f55-0c1d6f9e0a22", false).await;
    assert_eq!(again["carded"], true);
    let (second, _) = w.open("house");
    assert_eq!((first.id.as_str(), first.entry_id.as_ref()), (second.id.as_str(), second.entry_id.as_ref()));
    let mine =
        |agent: &str| w.hub().store.cards_open(None).into_iter().filter(|c| c.tool == TOOL && c.agent == agent).count();
    assert_eq!(mine("house"), 1);
    w.ask(&f, "money", "8d2c2c1e-2a1d-4b38-9f55-0c1d6f9e0c44", false).await;
    assert_eq!((mine("house"), mine("money")), (1, 1));
}

#[tokio::test]
async fn asked_again_after_the_app_became_ready_the_card_becomes_a_grant() {
    let w = World::new().await;
    let f = Fake::default();
    w.ask(&f, "house", SESSION, false).await;
    w.ask(&f, "house", SESSION, true).await;
    let (card, data) = w.open("house");
    assert_eq!(data["connect"]["plan"], "grant");
    assert_eq!(data["options"][0]["name"], "Give access");
    assert_eq!(w.hub().store.connect_row(&card.id).unwrap().plan, "grant");
}

// ---- the old app

#[tokio::test]
async fn a_signin_card_answered_from_an_old_app_says_to_update_and_stays_open() {
    let w = World::new().await;
    let f = Fake::ready();
    w.ask(&f, "house", SESSION, false).await;
    let (card, _) = w.open("house");
    let err = w.tap(&f, &card).await.unwrap_err();
    assert_eq!(said(&err), "Update Kith to connect here.");
    assert_eq!(w.card(&card).state, CardState::Live);
    assert!(f.log().is_empty(), "nothing was given");
    // A choice the card doesn't offer is refused too.
    let other = respond_with(w.hub(), &f, card.entry_id.as_ref().unwrap(), Some("allow")).await.unwrap_err();
    assert_eq!(said(&other), "That isn't one of the choices on this request.");
}

// ---- settle

#[tokio::test]
async fn a_grant_card_tapped_gives_the_agent_the_app_saves_the_card_and_resumes_the_run() {
    let w = World::new().await;
    w.hub().store.kv_set(RESUME_KEY, "on").unwrap();
    w.hub().terminal.set_env(crate::terminal::Env { state: w.r.dir.join("claims"), sessions: None });
    let f = Fake::ready();
    w.ask(&f, "house", SESSION, true).await;
    let (card, _) = w.open("house");
    assert_eq!(w.tap(&f, &card).await.unwrap(), json!({}));
    assert_eq!(f.log(), [format!("grant house {APP}")]);
    let saved = w.card(&card);
    assert_eq!(
        (saved.state, saved.answer.as_deref(), saved.answered_by.as_deref()),
        (CardState::Used, Some("saved"), Some("owner"))
    );
    let data = w.entry(&card);
    assert_eq!((data["status"].as_str(), data["connect"]["state"].as_str()), (Some("answered"), Some("connected")));
    let row = w.hub().store.connect_row(&card.id).unwrap();
    assert_eq!((row.g0, row.granting), (None, false), "the marks go with the card");
    // The run is woken with what it was given, by name.
    for _ in 0..200 {
        if !tests_seen::of(&format!("run:o:{SESSION}")).is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let spawns = tests_seen::of(&format!("run:o:{SESSION}"));
    assert_eq!(spawns.len(), 1, "one resume");
    assert_eq!(
        spawns[0].note,
        format!("the owner connected Google Calendar and gave you access. Use the {APP} connector; go on.")
    );
    // A second tap finds it closed.
    assert_eq!(w.tap(&f, &card).await.unwrap(), json!({"closed": true}));
    assert_eq!(f.log().len(), 1);
}

#[tokio::test]
async fn a_check_before_the_account_is_usable_gives_nothing_and_leaves_the_card_open_unclaimed() {
    let w = World::new().await;
    let f = Fake::default();
    w.ask(&f, "house", SESSION, true).await;
    let (card, _) = w.open("house");
    let own = card.deadline;
    assert_eq!(settle(w.hub(), &f, &card.id, Via::Direct).await, Settled::NotYet);
    assert!(f.log().is_empty());
    let after = w.card(&card);
    assert_eq!((after.state, after.deadline), (CardState::Live, own), "the claim went back with its own deadline");
    assert_eq!(w.hub().store.connect_row(&card.id).unwrap().g0, None);
    // Safe to repeat, and it settles when the account is there.
    assert_eq!(settle(w.hub(), &f, &card.id, Via::Direct).await, Settled::NotYet);
    f.ready.store(true, Ordering::SeqCst);
    assert_eq!(settle(w.hub(), &f, &card.id, Via::Direct).await, Settled::Saved);
    assert_eq!(settle(w.hub(), &f, &card.id, Via::Direct).await, Settled::Closed);
    assert_eq!(f.log().len(), 1);
}

#[tokio::test]
async fn a_settle_while_the_app_is_being_removed_claims_nothing_and_grants_nothing() {
    let w = World::new().await;
    let f = Fake::ready();
    w.ask(&f, "house", SESSION, true).await;
    let (card, _) = w.open("house");
    (w.removal())();
    assert_eq!(settle(w.hub(), &f, &card.id, Via::Direct).await, Settled::NotYet);
    assert!(f.log().is_empty());
    let row = w.hub().store.connect_row(&card.id).unwrap();
    assert_eq!((row.g0, row.granting), (None, false), "no claim was taken while owed");
    assert_eq!(w.card(&card).state, CardState::Live);
    // Once the removal has finished (its mark ended), the card settles again, at the new generation.
    removal::settle_owed(&w.hub().store, &NoHolders, None).await.unwrap();
    assert_eq!(settle(w.hub(), &f, &card.id, Via::Direct).await, Settled::Saved);
}

/// `kith-auth holders` with nobody on it: a release that finds nothing to take.
struct NoHolders;

impl removal::Grants for NoHolders {
    async fn holders(&self, _: &str) -> anyhow::Result<Vec<String>> {
        Ok(Vec::new())
    }

    async fn release(&self, _: &str, _: &str) -> anyhow::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn a_removal_between_the_read_and_the_mark_stops_the_grant() {
    let w = World::new().await;
    let f = Fake::ready();
    w.ask(&f, "house", SESSION, true).await;
    let (card, _) = w.open("house");
    *f.on_ready.lock().unwrap() = Some(w.removal());
    assert_eq!(settle(w.hub(), &f, &card.id, Via::Direct).await, Settled::NotYet);
    assert!(f.log().is_empty(), "the check under the lock came before the grant");
    let row = w.hub().store.connect_row(&card.id).unwrap();
    assert_eq!((row.g0, row.granting), (None, false));
}

#[tokio::test]
async fn a_removal_during_the_grant_takes_it_back_and_voids_the_card() {
    let w = World::new().await;
    let f = Fake::ready();
    w.ask(&f, "house", SESSION, true).await;
    let (card, _) = w.open("house");
    *f.on_grant.lock().unwrap() = Some(w.removal());
    assert_eq!(settle(w.hub(), &f, &card.id, Via::Direct).await, Settled::Voided);
    assert_eq!(f.log(), [format!("grant house {APP}"), format!("take house {APP}")]);
    assert!(f.held.lock().unwrap().is_empty(), "nothing is left granted");
    let voided = w.card(&card);
    assert_eq!(voided.state, CardState::Withdrawn);
    assert_eq!(w.entry(&card)["connect"]["state"], "voided");
    assert_eq!(w.hub().store.cards_awaiting_resume(0).len(), 0, "no wake for a card that gave nothing");
    let row = w.hub().store.connect_row(&card.id).unwrap();
    assert_eq!((row.g0, row.granting), (None, false));
}

#[tokio::test]
async fn a_refused_grant_while_the_app_is_removed_is_voided_not_released() {
    let w = World::new().await;
    let f = Fake::ready();
    f.grant_fails.store(true, Ordering::SeqCst);
    w.ask(&f, "house", SESSION, true).await;
    let (card, _) = w.open("house");
    *f.on_grant.lock().unwrap() = Some(w.removal());
    assert_eq!(settle(w.hub(), &f, &card.id, Via::Direct).await, Settled::Voided);
    assert_eq!(w.card(&card).state, CardState::Withdrawn);
}

#[tokio::test]
async fn a_refused_grant_with_no_removal_stays_marked_and_the_next_sweep_finishes_it() {
    let w = World::new().await;
    let f = Fake::ready();
    f.grant_fails.store(true, Ordering::SeqCst);
    w.ask(&f, "house", SESSION, true).await;
    let (card, _) = w.open("house");
    assert_eq!(settle(w.hub(), &f, &card.id, Via::Direct).await, Settled::Retry);
    let row = w.hub().store.connect_row(&card.id).unwrap();
    assert!(row.granting && row.g0.is_some(), "marked granting: never released");
    assert!(w.card(&card).state.open());
    f.grant_fails.store(false, Ordering::SeqCst);
    sweep_with(w.hub(), &f).await;
    assert_eq!(w.card(&card).state, CardState::Used);
    assert_eq!(f.held.lock().unwrap().clone(), ["house"]);
}

// ---- a restart

/// What a host that stopped after the mark left: the claim and its `g0` on the row, `granting` set, no slot.
fn stopped_while_granting(w: &World, card: &Card, g0: i64) {
    let now = now_ms();
    w.hub().store.connect_claim(&card.id, now, now + CLAIM_MS, g0).unwrap().unwrap();
    assert!(w.hub().store.connect_granting(&card.id).unwrap());
}

#[tokio::test]
async fn a_granting_row_at_start_grants_again_and_saves_when_no_removal_came() {
    let w = World::new().await;
    let f = Fake::ready();
    w.ask(&f, "house", SESSION, true).await;
    let (card, _) = w.open("house");
    stopped_while_granting(&w, &card, 0);
    sweep_with(w.hub(), &f).await;
    assert_eq!(f.log(), [format!("grant house {APP}")], "idempotent: the grant is made again");
    assert_eq!(w.card(&card).state, CardState::Used);
}

#[tokio::test]
async fn a_granting_row_at_start_takes_the_grant_back_and_voids_when_a_removal_came_since() {
    let w = World::new().await;
    let f = Fake::ready();
    w.ask(&f, "house", SESSION, true).await;
    f.held.lock().unwrap().push("house".into());
    let (card, _) = w.open("house");
    // The grant landed, the host stopped, then the app was removed and its release finished (the mark is gone, the
    // generation is not).
    stopped_while_granting(&w, &card, 0);
    removal::mark_owed(&w.hub().store, &[APP.to_owned()]).unwrap();
    removal::settle_owed(&w.hub().store, &NoHolders, None).await.unwrap();
    sweep_with(w.hub(), &f).await;
    assert_eq!(f.log(), [format!("take house {APP}")], "no grant made again");
    assert!(f.held.lock().unwrap().is_empty());
    assert_eq!(w.card(&card).state, CardState::Withdrawn);
}

#[tokio::test]
async fn a_claim_that_gave_nothing_is_released_at_start_with_the_cards_own_deadline() {
    let w = World::new().await;
    let f = Fake::default();
    w.ask(&f, "house", SESSION, true).await;
    let (card, _) = w.open("house");
    let own = card.deadline;
    let now = now_ms();
    w.hub().store.connect_claim(&card.id, now, now + CLAIM_MS, 0).unwrap().unwrap();
    assert!(w.card(&card).deadline >= own);
    start(w.hub());
    for _ in 0..200 {
        if w.hub().store.connect_row(&card.id).unwrap().g0.is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(w.hub().store.connect_row(&card.id).unwrap().g0, None);
    assert_eq!((w.card(&card).state, w.card(&card).deadline), (CardState::Live, own));
}

// ---- Not now and the clock

#[tokio::test]
async fn not_now_closes_the_card_and_wakes_nobody() {
    let w = World::new().await;
    let f = Fake::ready();
    w.ask(&f, "house", "7c1c2c1e-2a1d-4b38-9f55-0c1d6f9e0b33", true).await;
    let (card, _) = w.open("house");
    let id = card.entry_id.clone().unwrap();
    assert_eq!(respond_with(w.hub(), &f, &id, Some("deny")).await.unwrap(), json!({}));
    let denied = w.card(&card);
    assert_eq!((denied.state, denied.allowed), (CardState::Denied, Some(false)));
    assert_eq!(w.entry(&card)["connect"]["state"], "denied");
    assert_eq!(w.hub().store.cards_awaiting_resume(0).len(), 0);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(tests_seen::spawns_for("7c1c2c1e-2a1d-4b38-9f55-0c1d6f9e0b33").len(), 0);
    assert!(f.log().is_empty());
    assert_eq!(respond_with(w.hub(), &f, &id, Some("deny")).await.unwrap(), json!({"closed": true}));
    // The agent may ask again: a new card.
    assert_eq!(w.ask(&f, "house", SESSION, true).await["carded"], true);
    assert_ne!(w.open("house").0.id, card.id);
}

#[tokio::test]
async fn not_now_and_the_clock_leave_a_card_marked_granting_alone() {
    let w = World::new().await;
    let f = Fake::ready();
    w.ask(&f, "house", SESSION, true).await;
    let (card, _) = w.open("house");
    stopped_while_granting(&w, &card, 0);
    let id = card.entry_id.clone().unwrap();
    assert_eq!(respond_with(w.hub(), &f, &id, Some("deny")).await.unwrap(), json!({}), "nothing closed");
    assert!(w.card(&card).state.open());
    assert!(w.hub().store.cards_sweep(i64::MAX).unwrap().is_empty(), "the clock skips it");
    card_sweep(w.hub());
    assert!(w.card(&card).state.open());
}

// ---- one sign-in, the cards of the app

#[tokio::test]
async fn one_finished_sign_in_gives_the_asker_the_app_and_turns_another_agents_signin_card_into_its_own_grant() {
    let w = World::new().await;
    let f = Fake::default();
    w.ask(&f, "house", SESSION, false).await;
    w.ask(&f, "money", "8d2c2c1e-2a1d-4b38-9f55-0c1d6f9e0c44", false).await;
    let (a, _) = w.open("house");
    let (b, _) = w.open("money");
    w.hub().store.connect_set_pending(&a.id, "ca_new", Some("https://link")).unwrap();
    f.ready.store(true, Ordering::SeqCst);
    assert_eq!(settle(w.hub(), &f, &a.id, Via::Direct).await, Settled::Saved);
    assert_eq!(f.log(), [format!("grant house {APP}")], "money gave no consent");
    assert_eq!((w.card(&a).state, w.card(&b).state), (CardState::Used, CardState::Live));
    assert_eq!(w.hub().store.connect_row(&b.id).unwrap().plan, "grant");
    let data = w.entry(&b);
    assert_eq!(data["connect"]["plan"], "grant");
    assert_eq!(data["options"][0]["name"], "Give access");
    // Its own tap gives it.
    assert_eq!(w.tap(&f, &b).await.unwrap(), json!({}));
    assert_eq!(f.log().len(), 2);
    assert_eq!(w.card(&b).state, CardState::Used);
}

#[tokio::test]
async fn a_signin_card_does_not_settle_on_an_account_it_did_not_start() {
    // The app is usable (an older account is active) but this card has no pending sign-in of its own: the real ports
    // count only the pending id (`Live::ready`), so a `signin` row with none is not ready.
    let w = World::new().await;
    w.ask(&Fake::default(), "house", SESSION, false).await;
    let (card, _) = w.open("house");
    let row = w.hub().store.connect_row(&card.id).unwrap();
    assert_eq!(row.plan, "signin");
    assert_eq!(row.pending, None);
    assert!(!Live.ready(&w.hub().store, &row, Via::Direct).await.unwrap());
}

// ---- the sweep

#[tokio::test]
async fn the_sweep_closes_a_signin_card_whose_account_became_active_while_the_app_was_gone() {
    let w = World::new().await;
    let f = Fake::default();
    w.ask(&f, "house", SESSION, false).await;
    let (card, _) = w.open("house");
    w.hub().store.connect_set_pending(&card.id, "ca_new", None).unwrap();
    sweep_with(w.hub(), &f).await;
    assert!(w.card(&card).state.open(), "still signing in");
    f.ready.store(true, Ordering::SeqCst);
    sweep_with(w.hub(), &f).await;
    assert_eq!(w.card(&card).state, CardState::Used);
    assert_eq!(f.log(), [format!("grant house {APP}")]);
}

// ---- who answers

#[tokio::test]
async fn the_owner_alone_answers_and_the_three_methods_are_on_no_member_or_bot_list() {
    let w = World::new().await;
    w.ask(&Fake::ready(), "house", SESSION, true).await;
    let (card, _) = w.open("house");
    assert_eq!(card.answerable_by, None, "no member is named to answer it");
    for method in ["connectStart", "connectFields", "connectCheck"] {
        assert!(!roles::member_may(method) && !roles::bot_may(method), "{method}");
        assert!(!roles::UNPROVEN_METHODS.contains(&method), "{method}");
    }
}

// ---- a marked card is closed by nobody else

#[tokio::test]
async fn no_other_closer_takes_a_card_marked_granting() {
    let w = World::new().await;
    let f = Fake::ready();
    w.ask(&f, "house", SESSION, true).await;
    let (card, _) = w.open("house");
    stopped_while_granting(&w, &card, 0);
    assert!(!w.hub().store.card_withdraw(&card.id).unwrap(), "withdraw skips it");
    assert!(w.hub().store.cards_withdraw_person("sam", None).unwrap().is_empty());
    assert!(w.card(&card).state.open());
    // Settle's own close clears the marks with it.
    w.hub().store.connect_void(&card.id).unwrap();
    assert_eq!(w.card(&card).state, CardState::Withdrawn);
    assert!(!w.hub().store.connect_row(&card.id).unwrap().granting);
}

#[tokio::test]
async fn a_card_closed_before_the_mark_takes_no_mark_and_nothing_is_given() {
    let w = World::new().await;
    let f = Fake::ready();
    w.ask(&f, "house", SESSION, true).await;
    let (card, _) = w.open("house");
    let now = now_ms();
    w.hub().store.connect_claim(&card.id, now, now + CLAIM_MS, 0).unwrap().unwrap();
    w.hub().store.card_withdraw(&card.id).unwrap();
    assert!(!w.hub().store.connect_granting(&card.id).unwrap());
}

#[tokio::test]
async fn a_marked_row_whose_card_closed_anyway_is_taken_back_and_cleared() {
    let w = World::new().await;
    let f = Fake::ready();
    w.ask(&f, "house", SESSION, true).await;
    f.held.lock().unwrap().push("house".into());
    let (card, _) = w.open("house");
    stopped_while_granting(&w, &card, 0);
    // A closer from an older build.
    rusqlite::Connection::open(w.r.dir.join("t.db"))
        .unwrap()
        .execute("UPDATE cards SET state = 'withdrawn' WHERE id = ?1", [&card.id])
        .unwrap();
    sweep_with(w.hub(), &f).await;
    assert_eq!(f.log(), [format!("take house {APP}")]);
    assert!(f.held.lock().unwrap().is_empty());
    assert!(!w.hub().store.connect_row(&card.id).unwrap().granting);
}

#[tokio::test]
async fn a_grant_that_fails_for_ever_is_voided_once_the_cards_own_time_is_up() {
    let w = World::new().await;
    let f = Fake::ready();
    f.grant_fails.store(true, Ordering::SeqCst);
    w.ask(&f, "house", SESSION, true).await;
    let (card, _) = w.open("house");
    assert_eq!(settle(w.hub(), &f, &card.id, Via::Direct).await, Settled::Retry);
    sweep_with(w.hub(), &f).await;
    assert!(w.card(&card).state.open(), "before its time it is tried again");
    // The card's own deadline passes (the claim's was pushed; its own is on the row).
    rusqlite::Connection::open(w.r.dir.join("t.db"))
        .unwrap()
        .execute(
            "UPDATE card_connect SET claim_deadline = ?2 WHERE card_id = ?1",
            rusqlite::params![card.id, now_ms() - 1],
        )
        .unwrap();
    sweep_with(w.hub(), &f).await;
    assert_eq!(w.card(&card).state, CardState::Withdrawn);
    assert_eq!(w.entry(&card)["connect"]["state"], "voided");
    assert!(f.log().last().unwrap().starts_with("take house"), "the take-back is made before it closes");
    assert!(!w.hub().store.connect_row(&card.id).unwrap().granting);
}

#[tokio::test]
async fn the_sweep_turns_a_signin_card_with_no_sign_in_into_a_grant_when_the_app_is_connected() {
    let w = World::new().await;
    let f = Fake::default();
    w.ask(&f, "house", SESSION, false).await;
    let (card, _) = w.open("house");
    sweep_with(w.hub(), &f).await;
    assert_eq!(w.hub().store.connect_row(&card.id).unwrap().plan, "signin", "not connected: still waiting");
    f.ready.store(true, Ordering::SeqCst);
    sweep_with(w.hub(), &f).await;
    assert!(w.card(&card).state.open(), "the owner's tap is still needed");
    assert!(f.log().is_empty());
    assert_eq!(w.hub().store.connect_row(&card.id).unwrap().plan, "grant");
    assert_eq!(w.entry(&card)["options"][0]["name"], "Give access");
}

#[tokio::test]
async fn the_sweep_turns_a_grant_card_back_into_a_signin_when_the_owner_signed_out() {
    let w = World::new().await;
    let f = Fake::ready();
    w.ask(&f, "house", SESSION, true).await;
    let (card, _) = w.open("house");
    sweep_with(w.hub(), &f).await;
    assert_eq!(w.hub().store.connect_row(&card.id).unwrap().plan, "grant", "still connected: still a grant");
    f.ready.store(false, Ordering::SeqCst);
    sweep_with(w.hub(), &f).await;
    assert!(w.card(&card).state.open(), "the owner's tap is still needed");
    assert!(f.log().is_empty());
    assert_eq!(w.hub().store.connect_row(&card.id).unwrap().plan, "signin");
    let e = w.entry(&card);
    assert_eq!((e["connect"]["plan"].clone(), e["connect"]["account"].clone()), (json!("signin"), Value::Null));
    assert_eq!(e["options"][0]["name"], "Connect");
    assert_eq!(e["title"], "house wants you to connect Google Calendar");
    assert_eq!(e["detail"], OLD_APP_DETAIL);
}

#[tokio::test]
async fn a_grant_card_under_way_is_not_turned_into_a_signin() {
    let w = World::new().await;
    let f = Fake::default();
    w.ask(&f, "house", SESSION, true).await;
    let (card, _) = w.open("house");
    stopped_while_granting(&w, &card, 0);
    let row = w.hub().store.connect_row(&card.id).unwrap();
    reflip(w.hub(), &f, &row, Via::Cached).await;
    assert_eq!(w.hub().store.connect_row(&card.id).unwrap().plan, "grant");
}

#[tokio::test]
async fn not_now_while_a_settle_holds_the_card_answers_busy_and_leaves_it_open() {
    let w = World::new().await;
    let f = Fake::ready();
    w.ask(&f, "house", SESSION, true).await;
    let (card, _) = w.open("house");
    let id = card.entry_id.clone().unwrap();
    let held = Slot::take(&card.id).expect("the slot is free");
    let e = respond_with(w.hub(), &f, &id, Some("deny")).await.unwrap_err();
    assert_eq!(said(&e), BUSY);
    assert_eq!(said(&w.tap(&f, &card).await.unwrap_err()), BUSY, "a tap meets busy too");
    assert!(w.card(&card).state.open());
    drop(held);
    assert_eq!(respond_with(w.hub(), &f, &id, Some("deny")).await.unwrap(), json!({}));
    assert_eq!(w.card(&card).state, CardState::Denied);
}

// ---- who started the run

/// The pushes that start with `head`: `SENT` is shared by every test, so each test's heading is its own.
fn pushed(head: &str) -> usize {
    crate::remote::push::SENT.lock().unwrap().iter().filter(|m| m.starts_with(head)).count()
}

async fn asked(w: &World, f: &Fake, who: &RunIdentity) {
    ask(w.hub(), f, &Origin::run(who), &target(true), "to plan the week").await;
}

#[tokio::test]
async fn a_connect_card_names_who_started_the_run_and_a_repeat_keeps_the_first() {
    let w = World::new().await;
    let f = Fake::ready();
    let by = |session: &str, by: &str| ask_identity("house", session, AskReply::parse("ask-1", Some(by)));
    asked(&w, &f, &by(SESSION, "connect-asker")).await;
    let (card, data) = w.open("house");
    assert_eq!(data["chain"], "house, asked by connect-asker");
    let head = "house needs you · asked by connect-asker\n";
    assert_eq!(pushed(head), 1);

    // Another session joins the same card.
    asked(&w, &f, &by("another", "connect-second")).await;
    assert_eq!(w.entry(&card)["chain"], "house, asked by connect-asker");
    assert_eq!((pushed(head), pushed("house needs you · asked by connect-second\n")), (1, 0));
}

#[tokio::test]
async fn a_run_resumed_by_a_connect_card_still_names_who_started_the_first_one() {
    let w = World::new().await;
    w.hub().store.kv_set(RESUME_KEY, "off").unwrap();
    w.hub().terminal.set_env(crate::terminal::Env { state: w.r.dir.join("claims"), sessions: None });
    window(w.hub(), 0);
    let f = Fake::ready();
    asked(&w, &f, &RunIdentity { interactive: true, ..owner_run(SESSION) }).await;
    let (card, _) = w.open("house");
    w.tap(&f, &card).await.unwrap();
    assert!(w.hub().store.card_resume_claim(&card.id, now_ms()).unwrap());

    // The resumed run's token holds only the session.
    let bash = json!({"command": "echo after-the-connect"});
    request_permission(w.hub(), &owner_run(SESSION), "Bash", &bash).await;
    let later = shown(w.hub()).await;
    assert_eq!(w.entry(&later)["chain"], "house, from your terminal");
}
