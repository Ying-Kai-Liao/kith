//! A thread's turn while a backup account answers (Writer mode). The backup's session lives in the actor's memory
//! (`backup_sessions`), the stored session of the thread stays the main account's, so the step 7 sync must not read the stored one
//! as the claimed one. Synthetic text only.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::{Lane, Rig, SWITCHED, events, flag, prompts, say_mode};
use crate::agent::backups::ChainEntry;

/// The two accounts of the rig's agent: `claude` (the main one) and `claude:backup`.
fn chain() -> Vec<ChainEntry> {
    ["claude", "claude:backup"]
        .iter()
        .map(|id| ChainEntry {
            id: (*id).to_owned(),
            harness: Some("claude".to_owned()),
            account: id.split_once(':').map(|(_, a)| a.to_owned()),
            kind: "subscription".to_owned(),
            ready: true,
            why: None,
        })
        .collect()
}

/// Clears the main account's out mark when the test ends, also by a panic: the marks are written to the data folder's
/// `backups.json`, which every hub of this test process reads, so a mark left behind has the next test's turns start on a backup.
struct OutGuard(std::sync::Arc<crate::agent::backups::Backups>);

impl Drop for OutGuard {
    fn drop(&mut self) {
        self.0.clear_local("claude");
    }
}

impl Rig {
    /// Starts clean (a test that was killed left no guard) and clears the mark at the end.
    fn out_guard(&self) -> OutGuard {
        self.hub.backups.clear_local("claude");
        OutGuard(self.hub.backups.clone())
    }

    fn agent_name(&self) -> String {
        format!("{}.a", self.dir.file_name().unwrap().to_string_lossy())
    }

    /// The agent's chain is known, and the main account is out of usage (the backup answers).
    fn main_out(&self) {
        self.main_out_by(crate::agent::backups::RATE_LIMIT);
    }

    /// The same, the mark being `reason` (the host's own 95% mark, or a rate limit an engine reported).
    fn main_out_by(&self, reason: &str) {
        // The scripted core answers as the account the host's process runs on.
        self.w().account = "claude:backup".into();
        self.hub.backups.set_chain(&self.agent_name(), chain());
        self.hub.backups.mark_out("claude", Some(self.hub.backups.now() + 3600), reason);
    }

    /// The main account answers again.
    fn main_back(&self) {
        // The scripted core answers as the account the host's process runs on (the main one again).
        self.w().account = "claude".into();
        self.hub.backups.clear_local("claude");
    }

    /// How many sessions the agent's process was asked to make (`session/new`).
    fn made(&self) -> usize {
        std::fs::read_to_string(self.dir.join("a").join("news.jsonl")).map_or(0, |s| s.lines().count())
    }

    fn prompts_made(&self) -> usize {
        std::fs::read_to_string(self.dir.join("a").join("prompts.jsonl")).map_or(0, |s| s.lines().count())
    }
}

impl Rig {
    /// A bot whose first message was answered on the main account; returns the thread root. With `thread_turn`, the thread had a
    /// turn there too (it holds a stored session).
    async fn started(&self, thread_turn: bool) -> String {
        self.distinct_sessions("a");
        self.send("a", "first").await;
        self.until("the first reply", |r| r.replied("a", "first")).await;
        let root = self.first_message("a");
        if thread_turn {
            self.send_thread("a", &root, "in thread").await;
            self.until("the thread's reply", |r| r.replied_in("a", &root, "in thread")).await;
        }
        let done = if thread_turn { 2 } else { 1 };
        self.until("its end", |r| r.w().turns.iter().filter(|t| t.1 == "done").count() == done).await;
        root
    }

    /// A message into the thread, waited for to its reply and end.
    async fn say(&self, root: &str, text: &str) {
        let before = self.w().turns.iter().filter(|t| t.1 == "done").count();
        self.send_thread("a", root, text).await;
        self.until(text, |r| r.replied_in("a", root, text)).await;
        self.until("its end", |r| r.w().turns.iter().filter(|t| t.1 == "done").count() == before + 1).await;
    }

    /// `(sessions made, claims, prompts)` so far.
    fn counts(&self) -> (usize, usize, usize) {
        let claims = self.w().claims.len();
        (self.made(), claims, self.prompts_made())
    }

    fn turns_cancelled(&self) -> usize {
        self.w().turns.iter().filter(|t| t.1 == "cancelled").count()
    }
}

/// The turn is claimed once, prompted once, on one new session, which the claim names.
fn one_new_session_one_turn(rig: &Rig, before: (usize, usize, usize)) -> String {
    let now = rig.counts();
    assert_eq!(now.0 - before.0, 1, "one new session: {:?}", rig.claimed());
    assert_eq!(now.1 - before.1, 1, "one claim: {:?}", rig.claimed());
    assert_eq!(now.2 - before.2, 1, "one prompt");
    assert_eq!(rig.turns_cancelled(), 0, "no turn given up");
    assert!(rig.texts("a", "notice").is_empty(), "no notice: {:?}", rig.texts("a", "notice"));
    rig.claimed().pop().unwrap()
}

/// A thread with a stored main session; then the main account is out and the message in the thread runs once on the backup.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_with_a_main_session_runs_once_on_the_backup() {
    let rig = Rig::new(&["a"], SWITCHED);
    let _out = rig.out_guard();
    let root = rig.started(true).await;
    let stored = rig.thread_session("a", &root);
    assert!(stored.is_some());
    rig.main_out();
    let before = rig.counts();
    rig.say(&root, "on the backup").await;
    let session = one_new_session_one_turn(&rig, before);
    assert_ne!(Some(session), stored, "the backup's own session");
    assert_eq!(rig.thread_session("a", &root), stored, "the stored session stays the main account's");
}

/// A new thread (nothing stored for it): its first message arrives while the backup answers. A second message goes on the same
/// backup session: no session is made for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_thread_starts_once_on_the_backup_and_its_second_message_goes_on_the_same_session() {
    let rig = Rig::new(&["a"], SWITCHED);
    let _out = rig.out_guard();
    let root = rig.started(false).await;
    assert_eq!(rig.thread_session("a", &root), None);
    rig.main_out();
    let before = rig.counts();
    rig.say(&root, "one on the backup").await;
    let session = one_new_session_one_turn(&rig, before);
    let before = rig.counts();
    rig.say(&root, "two on the backup").await;
    let now = rig.counts();
    assert_eq!(
        (now.0 - before.0, now.1 - before.1, now.2 - before.2),
        (0, 1, 1),
        "a claim and a prompt, no new session"
    );
    assert_eq!(rig.claimed().pop().unwrap(), session, "the same session");
    assert_eq!(rig.turns_cancelled(), 0);
}

/// The second message into a thread with a stored main session, on the backup.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_message_in_a_thread_on_the_backup_makes_no_session() {
    let rig = Rig::new(&["a"], SWITCHED);
    let _out = rig.out_guard();
    let root = rig.started(true).await;
    rig.main_out();
    rig.say(&root, "one on the backup").await;
    let session = rig.claimed().pop().unwrap();
    let before = rig.counts();
    rig.say(&root, "two on the backup").await;
    let now = rig.counts();
    assert_eq!((now.0 - before.0, now.1 - before.1, now.2 - before.2), (0, 1, 1));
    assert_eq!(rig.claimed().pop().unwrap(), session);
}

/// The main account comes back: the thread's stored main session is loaded and claimed, not the backup's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn when_the_main_account_is_back_the_thread_loads_its_stored_session() {
    let rig = Rig::new(&["a"], SWITCHED);
    let _out = rig.out_guard();
    let root = rig.started(true).await;
    let stored = rig.thread_session("a", &root).unwrap();
    rig.main_out();
    rig.say(&root, "on the backup").await;
    let backup = rig.claimed().pop().unwrap();
    assert_ne!(backup, stored);
    rig.main_back();
    let before = rig.counts();
    rig.say(&root, "main again").await;
    assert_eq!(rig.claimed().pop().unwrap(), stored, "the claim names the stored main session");
    assert_eq!(rig.made(), before.0, "no session made");
    assert!(rig.loads("a").contains(&stored), "the stored session was loaded: {:?}", rig.loads("a"));
    assert_eq!(rig.turns_cancelled(), 0);
}

/// A terminal forks the main session between the claim and the sync while the chat is on the backup: noticed (the thread follows the
/// fork in the store) and the turn goes on, on the backup's own session.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fork_of_the_main_session_leaves_the_backups_session_alone() {
    let rig = Rig::new(&["a"], SWITCHED);
    let _out = rig.out_guard();
    let root = rig.started(true).await;
    rig.main_out();
    let before = rig.counts();
    let hub = rig.hub.clone();
    let key = crate::store::lane_key("session", "a", &Lane::in_thread("a", &root));
    rig.after("hostclaim.redeem", move || hub.store.kv_set(&key, "sess-fork").unwrap());
    rig.say(&root, "on the backup").await;
    one_new_session_one_turn(&rig, before);
    assert_eq!(rig.thread_session("a", &root).as_deref(), Some("sess-fork"), "the thread follows the fork");
}

/// The thread is reset (New session) between the claim and the sync while the chat is on the backup: the claim on the old backup
/// session is given up and the turn begins again on a new one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reset_of_the_thread_on_the_backup_begins_the_turn_again_on_a_new_session() {
    let rig = Rig::new(&["a"], SWITCHED);
    let _out = rig.out_guard();
    let root = rig.started(true).await;
    rig.main_out();
    rig.say(&root, "one on the backup").await;
    let old = rig.claimed().pop().unwrap();
    let before = rig.counts();
    let hub = rig.hub.clone();
    let key = crate::store::lane_key("session", "a", &Lane::in_thread("a", &root));
    rig.after("hostclaim.redeem", move || hub.store.kv_delete(&key).unwrap());
    rig.say(&root, "two on the backup").await;
    let now = rig.counts();
    assert_eq!(now.0 - before.0, 1, "a new session: {:?}", rig.claimed());
    assert_ne!(rig.claimed().pop().unwrap(), old, "not the session that was reset");
    assert_eq!(rig.turns_cancelled(), 1, "the first claim given up");
    assert_eq!(now.2 - before.2, 1, "prompted once");
}

/// The user's case: nothing of the agent ran yet, the main account is out only by the host's own 95% mark, and the first message
/// of a thread, then a second one in it, are answered on the backup: one session for the thread, none for the second message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_thread_with_the_main_account_out_by_the_95_mark_runs_once_then_again_on_the_same_session() {
    let rig = Rig::new(&["a"], SWITCHED);
    let _out = rig.out_guard();
    rig.distinct_sessions("a");
    rig.main_out_by(crate::agent::backups::USAGE_95);
    rig.send("a", "first").await;
    rig.until("the first reply", |r| r.replied("a", "first")).await;
    rig.until("its end", |r| r.w().turns.iter().filter(|t| t.1 == "done").count() == 1).await;
    let root = rig.first_message("a");
    let before = rig.counts();
    rig.say(&root, "one in the thread").await;
    let session = one_new_session_one_turn(&rig, before);
    let before = rig.counts();
    rig.say(&root, "two in the thread").await;
    let now = rig.counts();
    assert_eq!(
        (now.0 - before.0, now.1 - before.1, now.2 - before.2),
        (0, 1, 1),
        "a claim and a prompt, no new session"
    );
    assert_eq!(rig.claimed().pop().unwrap(), session, "the same session");
    assert_eq!(rig.turns_cancelled(), 0);
}

impl Rig {
    /// A group chat of the agent `a` (no room people: the owner's own chat with it), and its first message, a thread's root.
    async fn group_with_a_root(&self) -> (String, String) {
        let cfg: crate::store::BotConfig =
            serde_json::from_value(serde_json::json!({"id": "", "kind": "group", "name": "Crew", "members": ["a"]}))
                .unwrap();
        let group = self.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned();
        crate::api::dispatch(
            &self.hub,
            &crate::api::devices::Caller::Local,
            "send",
            serde_json::json!({"botId": group, "text": "@a QUIET root"}),
        )
        .await
        .unwrap();
        self.until("the root's turn", |r| r.w().turns.iter().filter(|t| t.1 == "done").count() == 1).await;
        let root = self.first_message(&group);
        (group, root)
    }

    /// A message in the group's thread, waited for to the turn's end (the agent passes: no reply to wait for).
    async fn say_in_group(&self, group: &str, root: &str, text: &str) {
        let before = self.w().turns.iter().filter(|t| t.1 == "done").count();
        crate::api::dispatch(
            &self.hub,
            &crate::api::devices::Caller::Local,
            "send",
            serde_json::json!({"botId": group, "text": format!("@a QUIET {text}"), "threadId": root}),
        )
        .await
        .unwrap();
        self.until(text, |r| r.w().turns.iter().filter(|t| t.1 == "done").count() == before + 1).await;
    }
}

/// A thread in a group chat, on the main account: its second message goes on the thread's session, with no session made for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_in_a_room_runs_once_on_the_main_account() {
    let rig = Rig::new(&["a"], SWITCHED);
    let _out = rig.out_guard();
    rig.distinct_sessions("a");
    let (group, root) = rig.group_with_a_root().await;
    rig.say_in_group(&group, &root, "one").await;
    let before = rig.counts();
    rig.say_in_group(&group, &root, "two").await;
    let now = rig.counts();
    assert_eq!(
        (now.0 - before.0, now.1 - before.1, now.2 - before.2),
        (0, 1, 1),
        "no session made, one claim, one prompt"
    );
    assert_eq!(rig.turns_cancelled(), 0);
}

/// The same while the backup answers.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_in_a_room_runs_once_on_the_backup() {
    let rig = Rig::new(&["a"], SWITCHED);
    let _out = rig.out_guard();
    rig.distinct_sessions("a");
    let (group, root) = rig.group_with_a_root().await;
    rig.main_out();
    let before = rig.counts();
    rig.say_in_group(&group, &root, "one").await;
    let now = rig.counts();
    assert_eq!((now.0 - before.0, now.1 - before.1, now.2 - before.2), (1, 1, 1), "one session, one claim, one prompt");
    let before = rig.counts();
    rig.say_in_group(&group, &root, "two").await;
    let now = rig.counts();
    assert_eq!(
        (now.0 - before.0, now.1 - before.1, now.2 - before.2),
        (0, 1, 1),
        "no session made, one claim, one prompt"
    );
    assert_eq!(rig.turns_cancelled(), 0);
}

// MARK: a terminal holds the thread while the backup answers

impl Rig {
    /// Claims the core holds for turns of the host (a seeded terminal claim is not one).
    fn host_claims(&self) -> usize {
        self.w().claims.iter().filter(|c| c.id < 900).count()
    }

    /// A terminal's claim on `conv` appears right after the core answers `method` (once).
    fn terminal_takes_after(&self, method: &'static str, conv: &str) {
        let (world, conv) = (self.world.clone(), conv.to_owned());
        self.after(method, move || {
            let mut w = world.lock().unwrap();
            let id = i64::try_from(w.claims.len()).unwrap() + 900;
            w.claims.push(super::C {
                id,
                conv,
                state: "running".into(),
                kind: "external".into(),
                pid: Some(1),
                started: None,
                instance: None,
                turn: None,
            });
        });
    }

    /// The thread gate reads who holds a session from the core, as in Writer mode (the rig's state folder reads claim files).
    fn gate_reads_the_core(&self) {
        crate::terminal::core_claims::enable(&self.dir.join("state"), super::folders(&self.dir));
    }
}

/// A terminal takes the thread's stored (main account's) session after the message was accepted: the turn on the backup does not
/// run (no claim, no session made, no prompt) until the terminal lets go, then it runs once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_terminal_on_the_stored_session_holds_the_turn_on_the_backup_until_it_ends() {
    let rig = Rig::new(&["a"], SWITCHED);
    let _out = rig.out_guard();
    let root = rig.started(true).await;
    let stored = rig.thread_session("a", &root).unwrap();
    rig.main_out();
    rig.gate_reads_the_core();
    // After the message was accepted (its turn reads the epoch first), before the claim.
    rig.terminal_takes_after("hostclaim.epoch", &stored);
    let (made, claims, prompts) = (rig.made(), rig.host_claims(), rig.prompts_made());
    rig.send_thread("a", &root, "on the backup").await;
    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
    // The backup's session is made before the wait (the account is picked first), and not again by the retries.
    assert_eq!((rig.host_claims(), rig.prompts_made()), (claims, prompts), "no claim, no prompt under the terminal");
    assert!(rig.made() - made <= 1, "at most the one session: {}", rig.made() - made);
    assert!(rig.texts("a", "agent").iter().all(|t| !t.contains("on the backup")));
    rig.end_seeded();
    rig.until("the reply", |r| r.replied_in("a", &root, "on the backup")).await;
    rig.until("its end", |r| r.w().turns.iter().filter(|t| t.1 == "done").count() == 3).await;
    assert_eq!((rig.made() - made, rig.host_claims() - claims, rig.prompts_made() - prompts), (1, 1, 1));
    assert_eq!(rig.turns_cancelled(), 0);
    assert_ne!(rig.claimed().pop().unwrap(), stored, "the backup's own session");
    assert_eq!(rig.thread_session("a", &root).as_deref(), Some(stored.as_str()));
}

/// The terminal takes the BACKUP's session instead (it resumed it): the core says held at the claim, and the turn waits for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_terminal_on_the_backups_session_holds_the_turn_as_the_core_says() {
    let rig = Rig::new(&["a"], SWITCHED);
    let _out = rig.out_guard();
    rig.gate_reads_the_core();
    let root = rig.started(true).await;
    rig.main_out();
    rig.say(&root, "one on the backup").await;
    let backup = rig.claimed().pop().unwrap();
    rig.seed(&backup, "external", None);
    let (made, prompts) = (rig.made(), rig.prompts_made());
    rig.send_thread("a", &root, "two on the backup").await;
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    assert_eq!((rig.made(), rig.prompts_made()), (made, prompts), "nothing ran under the terminal");
    rig.end_seeded();
    rig.until("the reply", |r| r.replied_in("a", &root, "two on the backup")).await;
    // What the terminal wrote is loaded back into the session (`newer_claim`), which the fixture agent cannot do for a session it
    // already ran: it then starts another, as on the main account. The turn is prompted once, and never while the terminal held it.
    assert_eq!(rig.prompts_made() - prompts, 1);
    assert_eq!(rig.turns_cancelled(), 1, "the held claim was put back once");
}

/// A terminal takes the stored session between the claim and the sync: the claim is given up, the turn waits and runs once after.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_terminal_that_takes_the_thread_after_the_claim_holds_the_turn_on_the_backup() {
    let rig = Rig::new(&["a"], SWITCHED);
    let _out = rig.out_guard();
    let root = rig.started(true).await;
    rig.gate_reads_the_core();
    let stored = rig.thread_session("a", &root).unwrap();
    rig.main_out();
    let (made, prompts) = (rig.made(), rig.prompts_made());
    rig.terminal_takes_after("hostclaim.redeem", &stored);
    rig.send_thread("a", &root, "on the backup").await;
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    assert_eq!(rig.prompts_made(), prompts, "not prompted under the terminal");
    rig.end_seeded();
    rig.until("the reply", |r| r.replied_in("a", &root, "on the backup")).await;
    assert_eq!(rig.prompts_made() - prompts, 1, "prompted once");
    assert!(rig.made() - made <= 2, "no session made per wait: {}", rig.made() - made);
}

/// The engine answers the limit during the turn, with nothing done yet: the turn moves to the backup (the old claim ends and the turn
/// is cancelled, the moved one is a new turn) and runs once there, in a thread with a stored main session.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_turn_that_meets_the_limit_moves_to_the_backup_and_runs_once() {
    let rig = Rig::new(&["a"], SWITCHED);
    let _out = rig.out_guard();
    let root = rig.started(true).await;
    let stored = rig.thread_session("a", &root).unwrap();
    rig.hub.backups.set_chain(&rig.agent_name(), chain());
    std::fs::write(rig.dir.join("a").join("limit-once"), "").unwrap();
    // The core's account follows the process that answers: the backup's once the old turn is cancelled.
    let world = rig.world.clone();
    rig.after("hostclaim.cancel", move || world.lock().unwrap().account = "claude:backup".into());
    let turns = rig.w().turns.len();
    let before = rig.counts();
    rig.send_thread("a", &root, "meets the limit").await;
    rig.until("the reply", |r| r.replied_in("a", &root, "meets the limit")).await;
    rig.until("its end", |r| r.w().turns.iter().filter(|t| t.1 == "done").count() == 3).await;
    let w = rig.w();
    let moved: Vec<_> = w.turns[turns..].iter().map(|t| (t.0, t.1.clone())).collect();
    assert_eq!(moved.len(), 2, "the old turn and the moved one: {moved:?}");
    assert_eq!(moved[0].1, "cancelled", "the old turn is given up");
    assert_eq!(moved[1].1, "done");
    assert_ne!(moved[0].0, moved[1].0, "a new turn");
    let claims: Vec<_> = w.claims[before.1..].iter().map(|c| (c.conv.clone(), c.state.clone())).collect();
    assert_eq!(claims.len(), 2, "one claim per attempt: {claims:?}");
    assert_eq!(claims[0], (stored.clone(), "ended".to_owned()), "the old claim ended");
    assert_ne!(claims[1].0, stored, "the moved turn claims the backup's session");
    drop(w);
    assert_eq!(rig.made() - before.0, 1, "one session for the switch");
    assert_eq!(rig.prompts_made() - before.2, 2, "the refused prompt and the answered one");
    assert!(rig.texts("a", "notice").is_empty(), "no notice: {:?}", rig.texts("a", "notice"));
    assert_eq!(
        rig.thread_session("a", &root).as_deref(),
        Some(stored.as_str()),
        "the stored session stays the main account's"
    );
}

/// A new thread has nothing stored, and a reset (the lane's key written empty) in the window between the claim and the sync leaves
/// nothing to notice: the stored session was "" before and is "" after. The turn answers on the backup's session it claimed, once; a reset
/// that matters (New session, which the actor handles after the turn, or a stored session being removed) goes through `set_session(None)`
/// or the Forked arm, which drop the backup's session, and the next message begins a new one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reset_of_a_thread_with_nothing_stored_leaves_the_turn_on_its_backup_session() {
    let rig = Rig::new(&["a"], SWITCHED);
    let _out = rig.out_guard();
    let root = rig.started(false).await;
    rig.main_out();
    let before = rig.counts();
    let hub = rig.hub.clone();
    let key = crate::store::lane_key("session", "a", &Lane::in_thread("a", &root));
    rig.after("hostclaim.redeem", move || hub.store.kv_set(&key, "").unwrap());
    rig.say(&root, "one on the backup").await;
    let session = one_new_session_one_turn(&rig, before);
    let before = rig.counts();
    rig.say(&root, "two on the backup").await;
    let now = rig.counts();
    assert_eq!((now.0 - before.0, now.1 - before.1, now.2 - before.2), (0, 1, 1), "the same backup session goes on");
    assert_eq!(rig.claimed().pop().unwrap(), session);
}

/// A replacement the main account's chat still waits to hear of, and what is noted of it, stay that account's when a
/// turn moves to the backup: the backup's new session is told the conversation as any is, and the key is not taken over.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replacement_waiting_on_the_main_account_is_left_to_it_by_a_backup_turn() {
    let rig = Rig::new(&["a"], SWITCHED);
    let _out = rig.out_guard();
    let root = rig.started(true).await;
    let key = crate::store::lane_key("moved-off", "a", &Lane::in_thread("a", &root));
    rig.hub.store.kv_set(&key, "\tsess-of-the-main-account").unwrap();
    rig.main_out();
    let before = rig.counts();
    rig.say(&root, "on the backup").await;
    one_new_session_one_turn(&rig, before);
    assert_eq!(rig.hub.store.kv_get(&key).as_deref(), Some("\tsess-of-the-main-account"));
    let prompts = std::fs::read_to_string(rig.dir.join("a/prompts.jsonl")).unwrap();
    assert!(!prompts.lines().last().unwrap().contains("more access than the agent has now"), "{prompts}");
}

// MARK: a guest on a backup
//
// The one path that loads a backup's session is the reload of a warm process for a changed guest profile.

/// A guest's chat (`thread`: a thread of it) with one turn answered on the backup, its process warm. Returns the
/// thread root and the backup's session.
async fn a_guest_on_the_backup(rig: &Rig, thread: bool) -> (Option<String>, String) {
    rig.distinct_sessions("a");
    flag(rig, "five-modes");
    say_mode(rig, "permission_mode", "acceptEdits");
    rig.send("a", "first").await;
    rig.until("the first reply", |r| r.replied("a", "first")).await;
    rig.until("its end", |r| r.live_claims() == 0 && r.done_turns() == 1).await;
    let root = thread.then(|| rig.first_message("a"));
    if let Some(root) = &root {
        rig.say(root, "in thread").await;
    }
    rig.main_out();
    guest_says(rig, root.as_deref(), "on the backup").await;
    let session = rig.claimed().pop().unwrap();
    assert!(!rig.w().procs.is_empty(), "the case under test: a warm process");
    (root, session)
}

async fn guest_says(rig: &Rig, root: Option<&str>, text: &str) {
    let before = rig.done_turns();
    match root {
        Some(root) => rig.send_thread("a", root, text).await,
        None => rig.send("a", text).await,
    }
    let replied = |r: &Rig| match root {
        Some(root) => r.replied_in("a", root, text),
        None => r.replied("a", text),
    };
    rig.until(text, replied).await;
    rig.until("its end", |r| r.live_claims() == 0 && r.done_turns() == before + 1).await;
}

/// The chat's stored session, the main account's.
fn guests_stored(rig: &Rig, root: Option<&str>) -> Option<String> {
    root.map_or_else(|| rig.chat_session("a"), |root| rig.thread_session("a", root))
}

fn notices(rig: &Rig, root: Option<&str>) -> Vec<String> {
    let lines = match root {
        Some(root) => rig.hub.store.thread("a", root, 500).unwrap(),
        None => rig.hub.store.history("a", i64::MAX, 300).unwrap(),
    };
    lines.iter().filter(|e| e.kind == "notice").filter_map(|e| e.data["text"].as_str().map(str::to_owned)).collect()
}

/// The guest's mode is narrowed between two turns: the warm process goes (its mode is part of how it was started), and
/// a backup starts a new session, so the one that ran in the wider mode is neither loaded nor prompted.
async fn a_narrowed_guest_starts_anew_on_the_backup(thread: bool) {
    let rig = Rig::new_as(&["a"], SWITCHED, Some("u-1"));
    let _out = rig.out_guard();
    let (root, old) = a_guest_on_the_backup(&rig, thread).await;
    let root = root.as_deref();
    let stored = guests_stored(&rig, root);
    let (asked, seen) = (prompts(&rig).len(), events(&rig).len());
    say_mode(&rig, "permission_mode", "default");
    say_mode(&rig, "wider-load", "bypassPermissions");
    guest_says(&rig, root, "go on").await;
    let now = rig.claimed().pop().unwrap();
    assert_ne!(now, old);
    assert_eq!(events(&rig)[seen..], [format!("new {now}"), format!("prompt {now}")]);
    assert_eq!(prompts(&rig).len(), asked + 1, "answered once");
    assert_eq!(guests_stored(&rig, root), stored);
    assert!(notices(&rig, root).is_empty(), "{:?}", notices(&rig, root));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_guests_narrowed_main_chat_on_the_backup_never_prompts_the_wider_session() {
    a_narrowed_guest_starts_anew_on_the_backup(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_guests_narrowed_thread_on_the_backup_never_prompts_the_wider_session() {
    a_narrowed_guest_starts_anew_on_the_backup(true).await;
}

/// The guest's profile changes and the mode does not, so the warm session is loaded again: it comes back wider.
/// `taken`: the engine takes the mode then, and the session goes on. Else it is replaced before any prompt.
async fn a_guests_reload_on_the_backup_comes_back_wider(thread: bool, taken: bool) {
    let rig = Rig::new_as(&["a"], SWITCHED, Some("u-1"));
    let _out = rig.out_guard();
    let (root, old) = a_guest_on_the_backup(&rig, thread).await;
    let root = root.as_deref();
    let stored = guests_stored(&rig, root);
    let (asked, seen) = (prompts(&rig).len(), events(&rig).len());
    let dir = rig.dir.join("a");
    if !taken {
        // Without it the engine offers two modes and refuses `session/set_mode`.
        std::fs::remove_file(dir.join("five-modes")).unwrap();
        say_mode(&rig, "permission_mode", "acceptEdits");
    }
    say_mode(&rig, "allowed_tools", "Read");
    say_mode(&rig, "wider-load", "bypassPermissions");
    if !taken {
        // The new session is as asked.
        say_mode(&rig, "wider-new", "acceptEdits");
    }
    let lane = root.map_or_else(|| Lane::main("a"), |root| Lane::in_thread("a", root));
    let moved_off = crate::store::lane_key("moved-off", "a", &lane);
    if taken {
        guest_says(&rig, root, "go on").await;
    } else {
        // Looked at while the new session is being made: the drop is noted as the backup account's.
        flag(&rig, "hold-new");
        let looked = async {
            let held = dir.join("new-held");
            rig.until("a new session or a prompt", |r| held.exists() || prompts(r).len() > asked).await;
            assert!(held.exists(), "the wider session was prompted: {:?}", &events(&rig)[seen..]);
            assert_eq!(rig.hub.store.kv_get(&moved_off).as_deref(), Some("claude:backup\t*"));
            std::fs::remove_file(dir.join("hold-new")).unwrap();
        };
        tokio::join!(guest_says(&rig, root, "go on"), looked);
    }
    let after = events(&rig)[seen..].to_vec();
    let now = rig.claimed().pop().unwrap();
    assert!(after.contains(&format!("load {old}")), "the case under test: {after:?}");
    assert_eq!(prompts(&rig).len(), asked + 1, "answered once: {after:?}");
    let prompted: Vec<&String> = after.iter().filter(|e| e.starts_with("prompt ")).collect();
    assert_eq!(prompted, [&format!("prompt {now}")], "{after:?}");
    assert_eq!(guests_stored(&rig, root), stored, "the main account's session");
    let said = notices(&rig, root);
    if taken {
        assert_eq!(now, old, "the same session goes on: {after:?}");
        let set = std::fs::read_to_string(dir.join("set-modes.jsonl")).unwrap();
        assert_eq!(set.lines().last(), Some("\"acceptEdits\""));
        assert!(said.is_empty(), "{said:?}");
        return;
    }
    assert_ne!(now, old, "{after:?}");
    assert_eq!(
        said,
        ["This chat's session ran in bypassPermissions, which allows more than a has now (acceptEdits), so it was \
          dropped."]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_guests_wider_reload_in_the_main_chat_on_the_backup_is_replaced_before_any_prompt() {
    a_guests_reload_on_the_backup_comes_back_wider(false, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_guests_wider_reload_in_a_thread_on_the_backup_is_replaced_before_any_prompt() {
    a_guests_reload_on_the_backup_comes_back_wider(true, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_guests_wider_reload_in_the_main_chat_on_the_backup_takes_the_mode() {
    a_guests_reload_on_the_backup_comes_back_wider(false, true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_guests_wider_reload_in_a_thread_on_the_backup_takes_the_mode() {
    a_guests_reload_on_the_backup_comes_back_wider(true, true).await;
}

/// A room turn's process does not outlive it, so a room never reloads warm. Narrowed between two turns on a backup: a
/// new session, and the one that ran in the wider mode is neither loaded nor prompted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_narrowed_room_on_the_backup_never_prompts_the_wider_session() {
    let rig = Rig::new(&["a"], SWITCHED);
    let _out = rig.out_guard();
    rig.distinct_sessions("a");
    flag(&rig, "five-modes");
    rig.hub.store.kv_set(crate::chat::room_people::FLAG, "on").unwrap();
    let auth = rig.dir.join("kith-auth");
    std::fs::write(&auth, "#!/bin/sh\necho '{\"allowed\": true, \"owner\": false}'\n").unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&auth, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    *crate::remote::account::TEST_BIN.lock().unwrap() = Some(auth);
    let cfg: crate::store::BotConfig =
        serde_json::from_value(serde_json::json!({"id": "", "kind": "group", "name": "Crew", "members": ["a"]}))
            .unwrap();
    let room = rig.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned();
    let joined = serde_json::json!({"notice": "personJoined", "style": "info", "text": "personJoined"});
    rig.hub.store.join_room_person(&room, "ann", &joined).unwrap().unwrap();
    rig.main_out();
    say_mode(&rig, "permission_mode", "acceptEdits");
    let mut turns = Vec::new();
    for (n, text) in ["@a QUIET one", "@a QUIET two"].into_iter().enumerate() {
        if n == 1 {
            say_mode(&rig, "permission_mode", "default");
            say_mode(&rig, "wider-load", "bypassPermissions");
        }
        let seen = events(&rig).len();
        let send = serde_json::json!({"botId": room, "text": text});
        crate::api::dispatch(&rig.hub, &crate::api::devices::Caller::Local, "send", send).await.unwrap();
        rig.until("the room turn's end", |r| r.ended_claims() == n + 1 && r.w().procs.is_empty()).await;
        turns.push(events(&rig)[seen..].to_vec());
    }
    *crate::remote::account::TEST_BIN.lock().unwrap() = None;
    assert_eq!(turns[0], ["new sess-a", "prompt sess-a"]);
    // The second turn: no load at all, and one prompt, on a session made in that turn. (A room on a backup makes a
    // second one when its claim has to move the room's conversation, whatever the mode.)
    assert!(turns[1].iter().all(|e| !e.starts_with("load ") && !e.ends_with(" sess-a")), "{turns:?}");
    let prompted: Vec<&String> = turns[1].iter().filter(|e| e.starts_with("prompt ")).collect();
    assert_eq!(prompted.len(), 1, "answered once: {turns:?}");
    assert!(turns[1].contains(&prompted[0].replace("prompt ", "new ")), "{turns:?}");
}
