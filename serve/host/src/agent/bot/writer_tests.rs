//! Writer mode on the real actor (`writer.rs`, P7b): kith agents (a stand-in kernel, `tests/fixtures/kernel_agents.py`) whose ACP agent is a fixture (`tests/fixtures/writer_agent.py`) run
//! under a REAL `kith-stub --resident`, against the scripted core of `terminal/core_writer_tests.rs`. Each test sends a message
//! through the host's own API and reads what the core was asked and what the chat shows. The rules of the core's rows are tested on
//! a real core in `core/runtime`; here is the host's side: the answer table of design 1.3, one begin at a time, the end reports, a
//! process that goes, and the modes (the rig expresses "switched, core down" and "not switched, core up" separately: the TEST_CORE
//! lesson of #973).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::assert_is_empty,
    clippy::unnecessary_wraps,
    clippy::explicit_iter_loop,
    clippy::doc_markdown
)]

use super::super::Cmd;
use crate::api::devices::Caller;
use crate::hub::Hub;
use crate::store::{BotConfig, EntryKind, Lane, Store};
use crate::terminal::core_claims::tests::{Fake, register};
use crate::terminal::core_writer::tests::{C, World, ended};
use kith_kernel::paths::Paths;
use serde_json::json;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The stub the actor spawns its processes under (the real one, built once).
pub(super) fn stub_bin() -> Option<PathBuf> {
    Some(crate::terminal::core_writer::tests::stub_bin())
}

fn folders_registry() -> &'static Mutex<std::collections::HashMap<PathBuf, Paths>> {
    static R: std::sync::OnceLock<Mutex<std::collections::HashMap<PathBuf, Paths>>> = std::sync::OnceLock::new();
    R.get_or_init(Mutex::default)
}

/// The core folders a test registered for a state folder (`writer::core` asks here first).
pub(super) fn folders_for(state: &std::path::Path) -> Option<Paths> {
    folders_registry().lock().unwrap().get(state).cloned()
}

/// How the Mac stands: the module's switch file, and whether a core answers.
#[derive(Clone, Copy)]
struct Mac {
    /// `claims.switch` exists (the module was switched).
    file: bool,
    /// The gate says `ok` (a core that answers and agrees).
    ok: bool,
}

const SWITCHED: Mac = Mac { file: true, ok: true };

/// What the scripted core does once, after it answers a method (a test's way to change the world between two calls of one begin).
type Hooks = Arc<Mutex<Vec<(&'static str, Box<dyn FnOnce() + Send>)>>>;

struct Rig {
    /// The stand-in kernel is the process's one (`hq::TEST_KERNEL_BIN`): held for the test, as the api rig does.
    _one: tokio::sync::MutexGuard<'static, ()>,
    hub: Arc<Hub>,
    dir: PathBuf,
    world: Arc<Mutex<World>>,
    locks: PathBuf,
    held: Vec<Child>,
    hooks: Hooks,
}

fn folders(dir: &std::path::Path) -> Paths {
    let state = dir.join("state");
    Paths {
        home: dir.to_path_buf(),
        state: state.clone(),
        agents: dir.join("agents"),
        home_real: dir.to_path_buf(),
        state_real: state,
        agents_real: dir.join("agents"),
        machine: dir.join("machine"),
        secrets: dir.join("secrets"),
        logs: dir.join("logs"),
        cache: dir.join("cache"),
        store: dir.join("store"),
    }
}

impl Rig {
    /// A host with one kith agent per id (their sessions are `sess-<id>`), on a Mac that is `mac`.
    fn new(bots: &[&str], mac: Mac) -> Self {
        Self::new_as(bots, mac, None)
    }

    /// [`Self::new`] with the bots running as `person` (a room person's actor, say).
    fn new_as(bots: &[&str], mac: Mac, person: Option<&str>) -> Self {
        Self::build(bots, mac, person, false)
    }

    /// [`Self::new`] with the bots using tasks (a message goes on with the current task's thread).
    fn new_tasks(bots: &[&str], mac: Mac) -> Self {
        Self::build(bots, mac, None, true)
    }

    fn build(bots: &[&str], mac: Mac, person: Option<&str>, tasks: bool) -> Self {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        // Another test may hold the kernel (and even this thread's runtime is free to wait: each test has its own).
        let one = loop {
            match crate::remote::account::ONE_AT_A_TIME.try_lock() {
                Ok(guard) => break guard,
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        };
        *crate::agent::hq::TEST_KERNEL_BIN.lock().unwrap() =
            Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/kernel_agents.py"));
        let dir = std::env::temp_dir().join(format!(
            "kw-{}-{}",
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        ));
        std::fs::create_dir_all(dir.join("state")).unwrap();
        let f = folders(&dir);
        if mac.file {
            let switch = f.machine.join("core").join("cutover");
            std::fs::create_dir_all(&switch).unwrap();
            std::fs::write(switch.join("claims.switch"), "").unwrap();
        }
        let world =
            Arc::new(Mutex::new(World { account: "claude".into(), switched: Some(mac.ok), ..World::default() }));
        let w = world.clone();
        let hooks: Hooks = Hooks::default();
        let h = hooks.clone();
        let fake: Fake = Arc::new(move |m, p| {
            let answer = w.lock().unwrap().answer(m, p);
            // Outside the world's lock: a hook may read the world.
            let due = {
                let mut all = h.lock().unwrap();
                let at = all.iter().position(|(on, _)| *on == m);
                at.map(|i| all.remove(i).1)
            };
            if let Some(hook) = due {
                hook();
            }
            answer
        });
        register(&f.state, fake);
        // The core this host asks (Shadow's `enable` is not it: that would shadow every file claim).
        folders_registry().lock().unwrap().insert(f.state.clone(), f.clone());
        let store = Store::open(&dir.join("test.db")).unwrap();
        let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/writer_agent.py");
        for id in bots {
            let cwd = dir.join(id);
            std::fs::create_dir_all(&cwd).unwrap();
            // The stand-in kernel puts an agent named `<test folder>.<id>` in `<tmp>/<test folder>/<id>`.
            let name = format!("{}.{id}", dir.file_name().unwrap().to_string_lossy());
            let cfg: BotConfig = serde_json::from_value(json!({
                "id": id, "name": id, "backend": "fixture", "cwd": cwd, "tasks": tasks, "hqAgent": name,
                "command": crate::shell::python(&agent), "notify": false, "person": person,
            }))
            .unwrap();
            store.save_bot(&cfg).unwrap();
        }
        let identity = crate::remote::identity::Identity::load_or_create(&dir).unwrap();
        let hub = Hub::new(store, "writer-test".into(), identity, "test-token".into(), 19223);
        hub.terminal.set_env(crate::terminal::Env { state: f.state.clone(), sessions: None });
        hub.start().unwrap();
        Self { _one: one, hub, locks: f.machine.join("core").join("locks"), dir, world, held: Vec::new(), hooks }
    }

    fn w(&self) -> MutexGuard<'_, World> {
        self.world.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    async fn send(&self, bot: &str, text: &str) {
        crate::api::dispatch(&self.hub, &Caller::Local, "send", json!({"botId": bot, "text": text})).await.unwrap();
    }

    /// A message into the thread whose root is `root` (an entry of the main chat).
    async fn send_thread(&self, bot: &str, root: &str, text: &str) {
        crate::api::dispatch(&self.hub, &Caller::Local, "send", json!({"botId": bot, "text": text, "threadId": root}))
            .await
            .unwrap();
    }

    /// What the user's New session button sends.
    async fn new_session(&self, bot: &str) {
        crate::api::dispatch(&self.hub, &Caller::Local, "newSession", json!({"botId": bot})).await.unwrap();
    }

    /// Makes the fixture agent of `bot` name each session it starts apart (`sess-<bot>`, then `sess-<bot>-1`, ...), as a real engine does.
    fn distinct_sessions(&self, bot: &str) {
        std::fs::write(self.dir.join(bot).join("strict-load"), "").unwrap();
    }

    /// The session the bot's own chat holds.
    fn chat_session(&self, bot: &str) -> Option<String> {
        self.hub.store.bot(bot).unwrap().unwrap().session_id.filter(|s| !s.is_empty())
    }

    /// The session the bot holds for the thread `root`.
    fn thread_session(&self, bot: &str, root: &str) -> Option<String> {
        let key = crate::store::lane_key("session", bot, &Lane::in_thread(bot, root));
        self.hub.store.kv_get(&key).filter(|s| !s.is_empty())
    }

    /// The conversations the core was asked for a turn on, in order.
    fn claimed(&self) -> Vec<String> {
        self.w().claims.iter().map(|c| c.conv.clone()).collect()
    }

    /// The id of the first message in the bot's main chat (a thread's root).
    fn first_message(&self, bot: &str) -> String {
        let all = self.hub.store.history(bot, i64::MAX, 300).unwrap();
        all.into_iter().find(|e| e.kind == "user").map(|e| e.id).expect("a message")
    }

    /// Runs `f` once, right after the core answers `method` (and outside its lock).
    fn after(&self, method: &'static str, f: impl FnOnce() + Send + 'static) {
        self.hooks.lock().unwrap().push((method, Box::new(f)));
    }

    /// The sessions the fixture agent of `bot` was asked to load, in order.
    fn loads(&self, bot: &str) -> Vec<String> {
        std::fs::read_to_string(self.dir.join(bot).join("loads.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<String>(l).ok())
            .collect()
    }

    /// Whether the fixture agent of `bot` has been prompted (its process is past the session load).
    fn prompted(&self, bot: &str) -> bool {
        std::fs::read_to_string(self.dir.join(bot).join("prompts.jsonl")).is_ok_and(|s| !s.is_empty())
    }

    fn texts(&self, bot: &str, kind: &str) -> Vec<String> {
        self.hub
            .store
            .history(bot, i64::MAX, 300)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == kind)
            .filter_map(|e| e.data["text"].as_str().map(str::to_owned))
            .collect()
    }

    /// The turns the core has as done.
    fn done_turns(&self) -> usize {
        self.w().turns.iter().filter(|t| t.1 == "done").count()
    }

    /// Whether the agent answered `text` in the thread `root`.
    fn replied_in(&self, bot: &str, root: &str, text: &str) -> bool {
        let entries = self.hub.store.thread(bot, root, 500).unwrap();
        entries.iter().any(|e| e.kind == "agent" && e.data["text"].as_str().is_some_and(|t| t.contains(text)))
    }

    fn replied(&self, bot: &str, text: &str) -> bool {
        self.texts(bot, "agent").iter().any(|t| t.contains(text))
    }

    fn noticed(&self, bot: &str, text: &str) -> bool {
        self.texts(bot, "notice").iter().any(|t| t.contains(text))
    }

    fn calls(&self, method: &str) -> usize {
        self.w().log.iter().filter(|m| *m == method).count()
    }

    fn turn_state(&self, id: i64) -> String {
        self.w().turns.iter().find(|t| t.0 == id).map(|t| t.1.clone()).unwrap_or_default()
    }

    /// Claims the core has ended (a room turn's end is a stop, which ends its claim and cancels its turn).
    fn ended_claims(&self) -> usize {
        self.w().claims.iter().filter(|c| c.state == "ended").count()
    }

    fn live_claims(&self) -> usize {
        self.w().claims.iter().filter(|c| ["claimed", "running", "ending"].contains(&c.state.as_str())).count()
    }

    /// Waits for `ok`, and checks that never more than one claim of a conversation is live while it waits.
    async fn until(&self, what: &str, mut ok: impl FnMut(&Self) -> bool) {
        let by = Instant::now() + Duration::from_secs(40);
        while !ok(self) {
            assert!(
                Instant::now() < by,
                "timed out waiting for {what}; the core was asked: {:?}; the bot said: {:?}; in threads: {:?}",
                self.w().log,
                self.texts("a", "notice").into_iter().chain(self.texts("a", "agent")).collect::<Vec<_>>(),
                self.thread_texts("a")
            );
            let live = |c: &str| {
                self.w()
                    .claims
                    .iter()
                    .filter(|x| x.conv == c && ["claimed", "running", "ending"].contains(&x.state.as_str()))
                    .count()
            };
            for c in ["sess-a", "sess-b"] {
                assert!(live(c) <= 1, "two live claims on {c}");
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// Every line under `bot`'s main-chat messages: a line said in a thread is in neither of [`Self::texts`].
    fn thread_texts(&self, bot: &str) -> Vec<String> {
        let roots = self.hub.store.history(bot, i64::MAX, 100).unwrap();
        let lines = roots.iter().flat_map(|root| self.hub.store.thread(bot, &root.id, 100).unwrap());
        lines.filter_map(|e| e.data["text"].as_str().map(str::to_owned)).collect()
    }

    /// A claim of someone else on `conv`: a terminal's (`external`) or another host instance's turn.
    fn seed(&self, conv: &str, kind: &str, instance: Option<&str>) {
        seeded(&mut self.w(), conv, kind, instance);
    }

    fn end_seeded(&self) {
        for c in self.w().claims.iter_mut().filter(|c| c.id >= 900) {
            c.state = "ended".into();
        }
    }

    /// A `--direct` run holding the writer lock of `key` until it is dropped or ended.
    fn direct(&mut self, key: &str) {
        std::fs::create_dir_all(&self.locks).unwrap();
        for _ in 0..20 {
            let mut child = Command::new(stub_bin().unwrap())
                .arg("--lock-dir")
                .arg(&self.locks)
                .args(["--key", key, "--", "cat"])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            std::thread::sleep(Duration::from_millis(300));
            if child.try_wait().unwrap().is_none() {
                self.held.push(child);
                return;
            }
        }
        panic!("the one-shot stub never took the lock");
    }

    fn end_direct(&mut self) {
        for mut c in self.held.drain(..) {
            drop(c.stdin.take());
            let _ = c.wait();
        }
    }

    /// The stub's pid the claim of `conv` is redeemed on.
    fn running_pid(&self, conv: &str) -> Option<i32> {
        self.w()
            .claims
            .iter()
            .find(|c| c.conv == conv && c.state == "running")
            .and_then(|c| c.pid)
            .and_then(|p| i32::try_from(p).ok())
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.end_direct();
        for c in self.w().claims.iter() {
            if let Some(pid) = c.pid.and_then(|p| i32::try_from(p).ok()).filter(|p| *p > 1) {
                // SAFETY: a signal to a stub group this test started.
                unsafe { libc::killpg(pid, libc::SIGKILL) };
            }
        }
        let _ = std::fs::remove_dir_all(&self.dir);
        *crate::agent::hq::TEST_KERNEL_BIN.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
}

fn kill_group(pid: i32) {
    // SAFETY: a signal to the stub's process group, which this test's actor started.
    unsafe { libc::killpg(pid, libc::SIGKILL) };
}

/// [`Rig::seed`] on a world in hand, for a hook.
fn seeded(w: &mut World, conv: &str, kind: &str, instance: Option<&str>) {
    let id = i64::try_from(w.claims.len()).unwrap() + 900;
    w.claims.push(C {
        id,
        conv: conv.into(),
        state: "running".into(),
        kind: kind.into(),
        pid: Some(1),
        started: None,
        instance: instance.map(str::to_owned),
        turn: None,
    });
}

macro_rules! actor_test {
    ($(#[$m:meta])* async fn $name:ident($rig:ident) $body:block) => {
        $(#[$m])*
        #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
        async fn $name() {
            #[allow(unused_mut)]
            let mut $rig = test_rig();
            $body
        }
    };
}

fn test_rig() -> Rig {
    Rig::new(&["a"], SWITCHED)
}

// MARK: the answer table (design 1.3 step 3)

actor_test! {
    /// claimed: the turn runs under the lock, and the core hears each step in order. The epoch is read before the enqueue, the account
    /// sent is the process's own, an agent claims under its own name, and the process has its `warm_procs` row.
    async fn a_claimed_turn_runs_and_reports_done(rig) {
        // The launch names this account, so the assertion below can tell it from the rig's own "claude".
        std::fs::write(rig.dir.join("a/account"), "claude:launch").unwrap();
        rig.send("a", "hello").await;
        rig.until("the reply", |r| r.replied("a", "hello")).await;
        rig.until("the end report", |r| r.w().reports.iter().any(|(k, _)| k == "done")).await;
        let w = rig.w();
        let at = |m: &str| w.log.iter().position(|x| x == m).unwrap_or_else(|| panic!("no {m} in {:?}", w.log));
        assert!(at("hostclaim.epoch") < at("hostclaim.enqueue"), "the epoch is read before the turn is made");
        assert!(at("hostclaim.enqueue") < at("hostclaim.turn") && at("hostclaim.turn") < at("hostclaim.redeem"));
        assert!(at("hostclaim.redeem") < at("hostclaim.report"));
        let enqueue = &w.asked.iter().find(|(m, _)| m == "hostclaim.enqueue").unwrap().1;
        assert_eq!(enqueue["agent"], agent_a(&rig).as_str(), "an agent's claims name the agent");
        assert!(enqueue["key"].as_str().is_some_and(|k| !k.is_empty()), "every enqueue carries its key");
        assert_eq!(w.sent_accounts, [Some("claude:launch".to_owned())], "the launch's own account, not a fixed one");
        assert_eq!(w.turns[0].1, "done");
        assert_eq!(w.claims[0].state, "ended");
        assert!(!w.procs.is_empty(), "the warm process is known to the core");
    }
}

actor_test! {
    /// held, the writer is a terminal: the turn parks (`terminal_live`), the agent does not run, and when the terminal ends the
    /// core is asked to unpark and the SAME turn is claimed (the enqueue is not repeated).
    async fn a_terminal_claim_parks_the_turn_until_it_ends(rig) {
        rig.seed("sess-a", "external", None);
        rig.send("a", "park me").await;
        rig.until("the park", |r| r.turn_state(1) == "parked").await;
        assert_eq!(rig.w().turns[0].2.as_deref(), Some("terminal_live"));
        rig.until("the activity", |r| r.hub.runtime("a").activity.contains("waiting for your terminal session")).await;
        assert!(rig.texts("a", "agent").is_empty(), "nothing runs under a terminal's claim");
        rig.end_seeded();
        rig.until("the reply", |r| r.replied("a", "park me")).await;
        assert_eq!(rig.calls("hostclaim.enqueue"), 1, "the retried begin is the same turn");
        assert!(rig.calls("hostclaim.unpark") >= 1);
        rig.until("its end", |r| r.turn_state(1) == "done").await;
    }
}

actor_test! {
    /// held by another turn's claim: stays queued, begins again on the tick, runs when it is gone.
    async fn another_turns_claim_keeps_the_turn_queued(rig) {
        rig.seed("sess-a", "turn", Some("kith-serve-host/other-1"));
        rig.send("a", "after you").await;
        rig.until("two tries", |r| r.calls("hostclaim.turn") >= 2).await;
        assert!(rig.texts("a", "agent").is_empty());
        assert_eq!(rig.turn_state(1), "queued", "not parked: the core keeps it queued behind the claim");
        rig.end_seeded();
        rig.until("the reply", |r| r.replied("a", "after you")).await;
        assert_eq!(rig.calls("hostclaim.enqueue"), 1);
    }
}

actor_test! {
    /// waiting (the core reconciles): the same turn is tried again.
    async fn a_reconcile_in_progress_is_waited_out(rig) {
        rig.w().turn_refusal = Some("waiting");
        rig.send("a", "soon").await;
        rig.until("two tries", |r| r.calls("hostclaim.turn") >= 2).await;
        assert!(rig.texts("a", "agent").is_empty());
        rig.w().turn_refusal = None;
        rig.until("the reply", |r| r.replied("a", "soon")).await;
        assert_eq!(rig.calls("hostclaim.enqueue"), 1);
    }
}

actor_test! {
    /// notWaiting and stopped: the item is dropped and never tried again.
    async fn a_turn_the_core_no_longer_waits_for_is_dropped(rig) {
        rig.w().turn_refusal = Some("notWaiting");
        rig.send("a", "gone").await;
        rig.until("the drop", |r| r.noticed("a", "Stopped.")).await;
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert_eq!(rig.calls("hostclaim.turn"), 1, "no second try");
        assert!(rig.texts("a", "agent").is_empty());
    }
}

actor_test! {
    async fn a_turn_the_core_stopped_is_dropped(rig) {
        rig.w().turn_refusal = Some("stopped");
        rig.send("a", "gone").await;
        rig.until("the drop", |r| r.noticed("a", "Stopped.")).await;
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert_eq!(rig.calls("hostclaim.turn"), 1);
        assert!(rig.texts("a", "agent").is_empty());
    }
}

actor_test! {
    /// revoked, at the claim (the turn is cancelled) and at the enqueue (nothing was made): "Access was revoked.", never run.
    async fn a_revoked_person_is_refused_and_the_turn_cancelled(rig) {
        rig.w().turn_refusal = Some("revoked");
        rig.send("a", "no").await;
        rig.until("the notice", |r| r.noticed("a", "Access was revoked.")).await;
        assert_eq!(rig.turn_state(1), "cancelled");
        assert!(rig.texts("a", "agent").is_empty());
        rig.w().turn_refusal = None;
        rig.w().revoke_enqueue = true;
        rig.send("a", "no again").await;
        rig.until("the second notice", |r| r.texts("a", "notice").iter().filter(|t| t.contains("Access was revoked.")).count() == 2).await;
        assert_eq!(rig.w().turns.len(), 1, "a refused enqueue makes no turn");
    }
}

actor_test! {
    /// exhausted: its text is posted, the item fails, the turn is cancelled.
    async fn no_account_left_posts_its_text_and_fails_the_item(rig) {
        rig.w().exhausted = true;
        rig.send("a", "nothing").await;
        rig.until("the text", |r| r.noticed("a", "no account left")).await;
        assert_eq!(rig.turn_state(1), "cancelled");
        assert!(rig.texts("a", "agent").is_empty());
    }
}

actor_test! {
    /// busy: a `--direct` run holds the lock. The claim ends `busy`, the turn parks `lock_busy`, and it runs when the lock is free.
    async fn a_busy_lock_parks_the_turn_until_the_direct_run_ends(rig) {
        rig.direct("sess-a");
        rig.send("a", "behind direct").await;
        rig.until("the park", |r| r.turn_state(1) == "parked").await;
        assert_eq!(rig.w().turns[0].2.as_deref(), Some("lock_busy"));
        assert!(rig.w().reports.iter().any(|(k, _)| k == "busy"));
        assert!(rig.texts("a", "agent").is_empty());
        rig.end_direct();
        rig.until("the reply", |r| r.replied("a", "behind direct")).await;
        assert_eq!(rig.calls("hostclaim.enqueue"), 1);
    }
}

actor_test! {
    /// redeem refused (the claim ended meanwhile): the lock goes back, the turn is cancelled, nothing runs.
    async fn a_refused_redeem_gives_the_lock_back(rig) {
        rig.w().redeem_refused = true;
        rig.send("a", "late").await;
        rig.until("the drop", |r| r.noticed("a", "Stopped.")).await;
        assert_eq!(rig.turn_state(1), "cancelled");
        assert!(rig.texts("a", "agent").is_empty());
        rig.w().redeem_refused = false;
        // The lock is free: a `--direct` run takes it at once.
        rig.direct("sess-a");
    }
}

actor_test! {
    /// A redeem refused with a lock that cannot be given back is `LockStuck`: the claim is stopped, the process killed, the start fails.
    async fn a_lock_that_cannot_be_given_back_kills_the_process(rig) {
        rig.w().kill_on_redeem = true;
        rig.send("a", "stuck").await;
        // The kill lands on the stub before or after the host's release: after, the lock is stuck (the claim is stopped, the start
        // fails); before, the stub is simply gone with its lock (the turn is cancelled, no stop is needed).
        rig.until("the failure", |r| r.noticed("a", "session lock could not be released") || r.turn_state(1) == "cancelled").await;
        if rig.noticed("a", "session lock could not be released") {
            assert!(rig.calls("hostclaim.stop") >= 1, "the claim is stopped");
        }
        assert!(rig.texts("a", "agent").is_empty());
    }
}

// MARK: a process the core marks for a kill (the kill_at gap of P7a)

actor_test! {
    /// The core refuses a redeem on a process marked for a kill (`warm_procs.kill_at`, see `claims::redeem`): the lock goes back, the
    /// claim is stopped with the turn put back (not cancelled), and the same turn claims again once the process is gone.
    async fn a_process_marked_for_a_kill_takes_no_turn_and_the_turn_goes_on(rig) {
        rig.w().redeem_killing = 1;
        rig.send("a", "second try").await;
        rig.until("the reply", |r| r.replied("a", "second try")).await;
        let w = rig.w();
        assert_eq!(w.turns.len(), 1, "the same turn, never made twice");
        assert_eq!(w.claims.len(), 2, "claimed again after the refusal");
        assert_eq!(w.claims[0].state, "ended");
        assert!(w.asked.iter().any(|(m, p)| m == "hostclaim.stop" && p["requeue"] == true), "put back, not cancelled");
    }
}

// MARK: the modes

actor_test! {
    /// Switched, and the core does not answer: `Held`. The turn waits with the notice, nothing runs, no claim is asked for. When the
    /// core is back it runs.
    async fn a_switched_mac_whose_core_is_down_waits_and_never_runs_unclaimed(rig) {
        rig.w().down = true;
        rig.send("a", "hold").await;
        rig.until("the notice", |r| r.noticed("a", "core not answering")).await;
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert!(rig.texts("a", "agent").is_empty(), "never runs unclaimed");
        assert_eq!(rig.texts("a", "notice").iter().filter(|t| t.contains("core not answering")).count(), 1, "said once");
        rig.w().down = false;
        rig.until("the reply", |r| r.replied("a", "hold")).await;
        rig.until("its end", |r| r.turn_state(1) == "done").await;
    }
}

// MARK: the host restart's adopt

actor_test! {
    /// A host start whose first adopt finds the core not answering: the earlier instance's claim (never redeemed) holds the
    /// conversation, so the turn waits behind it. A later begin asks the adopt again, which ends that claim, and the turn runs.
    /// Once through, the adopt is never asked again.
    async fn a_failed_adopt_is_tried_again_and_frees_the_earlier_instances_claims(rig) {
        rig.w().adopt_down = 2;
        rig.w().claims.push(C {
            id: 950,
            conv: "sess-a".into(),
            state: "claimed".into(),
            kind: "turn".into(),
            pid: None,
            started: None,
            instance: Some("kith-serve-host/42-old".into()),
            turn: None,
        });
        let old = |r: &Rig| r.w().claims.iter().find(|c| c.id == 950).map(|c| c.state.clone()).unwrap_or_default();
        rig.send("a", "after a restart").await;
        rig.until("the first adopt", |r| r.calls("hostclaim.adopt") >= 1).await;
        assert_eq!(old(&rig), "claimed", "the failed adopt ended nothing");
        // `until` also checks that no claim of this host is ever live beside the old one: nothing runs under it.
        rig.until("the reply", |r| r.replied("a", "after a restart")).await;
        assert_eq!(old(&rig), "ended", "the retried adopt ended the old claim");
        assert_eq!(rig.calls("hostclaim.adopt"), 3, "two failed, the third went through");
        rig.until("its end", |r| r.turn_state(1) == "done").await;
        rig.send("a", "and again").await;
        rig.until("the second reply", |r| r.replied("a", "and again")).await;
        assert_eq!(rig.calls("hostclaim.adopt"), 3, "a successful adopt is never asked again");
    }
}

actor_test! {
    /// An adopt that went through the first time is the only one, however many turns follow.
    async fn a_successful_adopt_is_never_repeated(rig) {
        for text in ["one", "two", "three"] {
            rig.send("a", text).await;
            rig.until("the reply", |r| r.replied("a", text)).await;
        }
        assert_eq!(rig.calls("hostclaim.adopt"), 1);
    }
}

/// Two bots begin while the first adopt is still being answered: the second does not ask beside it, and nothing asks again after.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_bots_beginning_during_an_adopt_ask_it_once() {
    let rig = Rig::new(&["a", "b"], SWITCHED);
    rig.after("hostclaim.adopt", || std::thread::sleep(Duration::from_millis(1500)));
    rig.send("a", "from a").await;
    rig.send("b", "from b").await;
    rig.until("both replies", |r| r.replied("a", "from a") && r.replied("b", "from b")).await;
    assert_eq!(rig.calls("hostclaim.adopt"), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_gate_that_cannot_be_read_holds_too() {
    let rig = Rig::new(&["a"], SWITCHED);
    rig.w().gate_warning = true;
    rig.send("a", "stepping").await;
    rig.until("the notice", |r| r.noticed("a", "core not answering")).await;
    assert!(rig.w().log.iter().all(|m| m == "cutover.mayServe"), "only the gate is asked: {:?}", rig.w().log);
    rig.w().gate_warning = false;
    rig.until("the reply", |r| r.replied("a", "stepping")).await;
}

/// Not switched and a core that answers: Files, today's path. The core is asked the gate and nothing else.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unswitched_mac_with_a_core_keeps_the_files_path() {
    let rig = Rig::new(&["a"], Mac { file: false, ok: false });
    rig.send("a", "plain").await;
    rig.until("the reply", |r| r.replied("a", "plain")).await;
    let w = rig.w();
    assert!(w.log.iter().all(|m| m == "cutover.mayServe"), "no hostclaim row is called: {:?}", w.log);
    assert!(w.procs.is_empty() && w.turns.is_empty(), "no claim, no process row");
}

// MARK: one begin at a time, two conversations

actor_test! {
    /// A second message while the first runs waits behind it: one begin per conversation, one live claim at a time.
    async fn one_begin_per_conversation_at_a_time(rig) {
        rig.send("a", "SLOW one").await;
        rig.until("the first claim", |r| r.live_claims() == 1).await;
        rig.send("a", "two").await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(rig.calls("hostclaim.turn"), 1, "the second turn does not begin while the first holds the conversation");
        rig.until("both replies", |r| r.replied("a", "one") && r.replied("a", "two")).await;
        assert_eq!(rig.calls("hostclaim.turn"), 2);
        // The reply lands before the end report: wait for it.
        rig.until("both ends", |r| r.w().turns.iter().filter(|t| t.1 == "done").count() == 2).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_bots_get_two_conversations_and_run_side_by_side() {
    // B2: every session id is the engine's own (`session/new`), one per actor, so two bots never share a conversation and need not
    // wait for each other.
    let rig = Rig::new(&["a", "b"], SWITCHED);
    rig.send("a", "SLOW from a").await;
    rig.send("b", "SLOW from b").await;
    rig.until("both claimed at once", |r| r.live_claims() == 2).await;
    rig.until("both replies", |r| r.replied("a", "from a") && r.replied("b", "from b")).await;
    let convs: std::collections::BTreeSet<String> = rig.w().claims.iter().map(|c| c.conv.clone()).collect();
    assert_eq!(convs.len(), 2, "two conversations: {convs:?}");
}

// MARK: a bot's run in the host log

actor_test! {
    /// A parked start that runs again goes on with the run it began: one start, one end.
    async fn a_parked_start_that_runs_again_is_one_run(rig) {
        rig.seed("sess-a", "external", None);
        rig.send("a", "park me").await;
        rig.until("the park", |r| r.turn_state(1) == "parked").await;
        rig.end_seeded();
        rig.until("the reply", |r| r.replied("a", "park me")).await;
        rig.until("its end", |r| r.turn_state(1) == "done").await;
        let runs = super::super::run_events::recorded(&rig.hub);
        assert_eq!(runs.len(), 2, "{runs:?}");
        assert_eq!((runs[0].1, runs[1].1), ("started", "ended"));
        assert_eq!(runs[0].0, runs[1].0);
    }
}

actor_test! {
    /// A parked start that is given up ends its run; the next turn is another run, not a continuation of the stopped one.
    async fn a_parked_start_that_is_stopped_ends_its_run_and_the_next_turn_has_its_own(rig) {
        rig.seed("sess-a", "external", None);
        rig.send("a", "park me").await;
        rig.until("the park", |r| r.turn_state(1) == "parked").await;
        rig.hub.send_to_actor("a", Cmd::Stop).unwrap();
        rig.until("the stop", |r| r.noticed("a", "Stopped.")).await;
        rig.end_seeded();
        rig.send("a", "again").await;
        rig.until("the reply", |r| r.replied("a", "again")).await;
        rig.until("its end", |r| super::super::run_events::recorded(&r.hub).iter().filter(|e| e.1 == "ended").count() == 2).await;
        let runs = super::super::run_events::recorded(&rig.hub);
        let ids: std::collections::BTreeSet<&String> = runs.iter().map(|e| &e.0).collect();
        assert_eq!(ids.len(), 2, "two turns, two runs: {runs:?}");
        assert_eq!(runs.iter().filter(|e| e.1 == "started").count(), 2, "{runs:?}");
        assert_eq!(runs[1].1, "ended", "the stopped run ended before the next began: {runs:?}");
    }
}

// MARK: ends

actor_test! {
    /// A user's Stop is `session/cancel` and the normal end: `done`, never `exit` (only the 15 s kill reports it).
    async fn a_stop_ends_with_done_not_exit(rig) {
        rig.send("a", "HANG").await;
        // Stopped once the prompt is under way: a stop before it abandons the turn (no end report), it does not end it.
        rig.until("prompted", |r| r.prompted("a")).await;
        rig.hub.send_to_actor("a", Cmd::Stop).unwrap();
        rig.until("the end report", |r| !r.w().reports.is_empty()).await;
        let w = rig.w();
        assert_eq!(w.reports.len(), 1);
        assert_eq!(w.reports[0].0, "done", "{:?}", w.reports);
        assert_eq!(w.turns[0].1, "done");
    }
}

actor_test! {
    /// The process is killed under a running turn (the core's revoke reached a sibling session of the same process, or the idle-kill
    /// before a terminal claim): the end is `exit`, not `done`, and the turn it puts back is cancelled after: nothing in the host
    /// runs a requeued core turn, so it must not be left queued.
    async fn a_process_killed_under_a_turn_ends_exit_and_the_turn_is_cancelled_not_left_queued(rig) {
        rig.send("a", "HANG").await;
        // Killed only once the prompt is under way: a kill between the redeem and the session load is a failed start (an abandon,
        // which reports no exit), not the process dying under its turn.
        rig.until("prompted", |r| r.prompted("a")).await;
        kill_group(rig.running_pid("sess-a").unwrap());
        rig.until("the end report", |r| !r.w().reports.is_empty()).await;
        {
            let w = rig.w();
            assert_eq!(w.reports[0].0, "exit", "{:?}", w.reports);
        }
        rig.until("the turn is cancelled", |r| r.turn_state(1) == "cancelled").await;
    }
}

actor_test! {
    /// An idle warm process that is killed (the revoke of its person, swept by the core) is forgotten by the core when it is gone, and
    /// the next message starts a new one that is registered afresh.
    async fn an_idle_process_that_is_killed_is_forgotten_and_the_next_turn_starts_another(rig) {
        rig.send("a", "first").await;
        rig.until("done", |r| r.w().reports.iter().any(|(k, _)| k == "done")).await;
        // One row for the process, one for its session: the same pid.
        let pids = |r: &Rig| -> std::collections::BTreeSet<u64> { r.w().procs.iter().copied().collect() };
        let first = pids(&rig);
        assert_eq!(first.len(), 1);
        kill_group(i32::try_from(*first.iter().next().unwrap()).unwrap());
        rig.until("forgotten", |r| r.w().procs.is_empty()).await;
        rig.send("a", "second").await;
        rig.until("the reply", |r| r.replied("a", "second")).await;
        let second = pids(&rig);
        assert_eq!(second.len(), 1);
        assert_ne!(first, second, "a new process");
    }
}

actor_test! {
    /// The agent wakes itself (an off-turn turn): the host begins for it, and a begin that does not give it the session stops the
    /// process, because the engine is already writing.
    async fn an_agent_that_wakes_itself_without_a_claim_is_stopped(rig) {
        rig.send("a", "WAKE").await;
        rig.until("the first turn", |r| r.w().turns.first().is_some_and(|t| t.1 == "done")).await;
        let pid = rig.w().claims[0].pid.and_then(|p| i32::try_from(p).ok()).unwrap();
        // Another writer takes the conversation before the agent speaks again.
        rig.seed("sess-a", "external", None);
        rig.until("the begin for the wake", |r| r.calls("hostclaim.turn") >= 2).await;
        rig.until("the process is stopped", |_| {
            // SAFETY: signal 0 only asks whether the group is still there.
            unsafe { libc::killpg(pid, 0) != 0 }
        })
        .await;
    }
}

actor_test! {
    /// The 15 s kill: a cancelled turn whose agent ignores the cancel is killed, and that end (only that one) reports `exit`; the turn
    /// it puts back is cancelled, not left queued.
    async fn the_fifteen_second_kill_reports_exit_and_cancels_the_turn(rig) {
        rig.send("a", "STUBBORN").await;
        rig.until("prompted", |r| r.prompted("a")).await;
        rig.hub.send_to_actor("a", Cmd::Stop).unwrap();
        rig.until("the end report", |r| !r.w().reports.is_empty()).await;
        let w = rig.w();
        assert_eq!(w.reports[0].0, "exit", "{:?}", w.reports);
        assert_eq!(w.turns[0].1, "cancelled");
    }
}

actor_test! {
    /// A stub that dies between the claim and its take is restarted under the begin: the claim is reported `exit`, the process comes
    /// back (a new connection, registered again, its session loaded again) and the SAME turn claims again and runs.
    async fn a_stub_that_dies_before_its_take_is_restarted_and_the_turn_runs(rig) {
        rig.send("a", "warm up").await;
        rig.until("done", |r| r.w().reports.iter().any(|(k, _)| k == "done")).await;
        rig.w().kill_procs_on_turn = 1;
        rig.send("a", "after the restart").await;
        rig.until("the reply", |r| r.replied("a", "after the restart")).await;
        // The reply lands before the end report: wait for it (a slow runner reads `running` here otherwise).
        rig.until("its end", |r| r.w().turns.get(1).is_some_and(|t| t.1 == "done")).await;
        let w = rig.w();
        assert!(w.reports.iter().any(|(k, _)| k == "exit"), "the first claim was reported: {:?}", w.reports);
        assert_eq!(w.turns.len(), 2, "no turn made twice");
    }
}

/// A room-level turn (the actor of a room person, `room-<id>`) ends with `stop room-turn-end` and the process group killed, and the
/// core forgets the process once it is gone (no warm room process).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_room_turn_ends_with_a_stop_and_no_warm_process() {
    let rig = Rig::new_as(&["a"], SWITCHED, Some("room-r-1"));
    rig.send("a", "room words").await;
    rig.until("the reply", |r| r.replied("a", "room words")).await;
    rig.until("the stop", |r| r.w().asked.iter().any(|(m, p)| m == "hostclaim.stop" && p["reason"] == "room-turn-end"))
        .await;
    rig.until("the process forgotten", |r| r.w().procs.is_empty()).await;
}

/// A room turn whose stop the core does not take: the group is killed anyway, so the actor drops that process (no connection
/// or stub left to prompt), the slow tick sends the stop again, and the next room turn starts a new process and runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lost_room_stop_leaves_no_process_behind_and_the_next_turn_runs() {
    let rig = Rig::new_as(&["a"], SWITCHED, Some("room-r-1"));
    rig.w().stop_lost = 1;
    rig.send("a", "one").await;
    rig.until("the first reply", |r| r.replied("a", "one")).await;
    rig.until("the stop sent again and taken", |r| r.ended_claims() == 1 && r.w().procs.is_empty()).await;
    let first = rig.w().claims[0].pid;
    rig.send("a", "two").await;
    rig.until("the second reply", |r| r.replied("a", "two")).await;
    rig.until("its end", |r| r.ended_claims() == 2).await;
    let w = rig.w();
    assert!(w.asked.iter().filter(|(m, p)| m == "hostclaim.stop" && p["reason"] == "room-turn-end").count() >= 3);
    assert_ne!(w.claims[1].pid, first, "the second turn ran on a new process, not the killed one");
    drop(w);
    assert!(!rig.noticed("a", "Couldn't"), "{:?}", rig.texts("a", "notice"));
}

/// A room person's first turn on a session its process just made: nothing wrote it, so it is not loaded again (a session no turn has
/// prompted has no transcript to load, and the load would start another session than the one the claim names). Its process then goes
/// with the turn's end, and the next room turn starts a new one with a stub and runs on the same conversation.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_room_turn_runs_on_the_conversation_of_the_first() {
    let rig = Rig::new_as(&["a"], SWITCHED, Some("room-r-1"));
    std::fs::write(rig.dir.join("a").join("strict-load"), "").unwrap();
    rig.send("a", "one").await;
    rig.until("the first reply", |r| r.replied("a", "one")).await;
    rig.until("its end", |r| r.ended_claims() == 1 && r.w().procs.is_empty()).await;
    rig.send("a", "two").await;
    rig.until("the second reply", |r| r.replied("a", "two")).await;
    rig.until("its end", |r| r.ended_claims() == 2 && r.w().procs.is_empty()).await;
    let w = rig.w();
    assert!(
        w.claims.iter().all(|c| c.conv == "sess-a"),
        "one conversation: {:?}",
        w.claims.iter().map(|c| &c.conv).collect::<Vec<_>>()
    );
    assert_eq!(
        w.claims.iter().filter(|c| c.state == "ended").count(),
        2,
        "both ended, none left running: {:?}",
        w.claims.iter().map(|c| &c.state).collect::<Vec<_>>()
    );
    assert!(w.asked.iter().filter(|(m, p)| m == "hostclaim.stop" && p["reason"] == "room-turn-end").count() >= 2);
    drop(w);
    assert!(rig.dir.join("a").join("transcript-sess-a").exists(), "the claimed session is the one prompted");
    assert!(!rig.dir.join("a").join("transcript-sess-a-1").exists(), "no other session was made and prompted");
}

/// The room's end settles before the next start asks for a stub: the process a room turn's end stopped is not the one the next turn
/// begins on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_start_after_a_room_turn_has_a_process_with_a_stub() {
    let rig = Rig::new_as(&["a"], SWITCHED, Some("room-r-1"));
    for (n, text) in ["one", "two", "three"].into_iter().enumerate() {
        rig.send("a", text).await;
        rig.until("the reply", |r| r.replied("a", text)).await;
        rig.until("its end", |r| r.ended_claims() == n + 1 && r.w().procs.is_empty()).await;
    }
    assert!(!rig.noticed("a", "Couldn't start"), "{:?}", rig.texts("a", "notice"));
}

actor_test! {
    /// A stub that dies before its take is restarted under the begin, and the new process's session load starts a session of its own
    /// (the first one was never prompted, so it has no transcript): the claim names the session that would be prompted, so it is given
    /// up and the turn begins again on the new session. A session is never prompted that its claim does not name.
    async fn a_reload_that_starts_another_session_gives_the_claim_up_and_begins_again(rig) {
        std::fs::write(rig.dir.join("a").join("strict-load"), "").unwrap();
        rig.w().kill_procs_on_turn = 1;
        rig.send("a", "first").await;
        rig.until("the reply", |r| r.replied("a", "first")).await;
        rig.until("its end", |r| r.w().turns.last().is_some_and(|t| t.1 == "done")).await;
        let w = rig.w();
        let last = w.claims.last().unwrap();
        assert_eq!(last.conv, "sess-a-1", "the turn that ran claimed the session it prompted: {:?}", w.claims.iter().map(|c| &c.conv).collect::<Vec<_>>());
        assert_eq!(w.turns.iter().filter(|t| t.1 == "done").count(), 1);
        drop(w);
        assert!(rig.dir.join("a").join("transcript-sess-a-1").exists());
        assert!(!rig.dir.join("a").join("transcript-sess-a").exists(), "the session the first claim named was never prompted");
    }
}

actor_test! {
    /// A reload that fails after `Running` (the restarted process's session row is refused) gives the claim up instead of leaving it in
    /// `writer.run`: the turn is cancelled, nothing is prompted, and the next message is a turn of its own.
    async fn a_reload_that_fails_after_running_gives_the_claim_up(rig) {
        rig.send("a", "warm up").await;
        rig.until("done", |r| r.turn_state(1) == "done").await;
        rig.w().kill_procs_on_turn = 1;
        rig.w().session_register_refused = true;
        rig.send("a", "doomed").await;
        rig.until("the turn is cancelled", |r| r.turn_state(2) == "cancelled").await;
        assert!(rig.texts("a", "agent").iter().all(|t| !t.contains("doomed")), "never prompted");
        // The actor recovers from the failed start on its own (it may try a fresh session, and that fails the same way); the
        // registration works again only once it is quiet, or the next message lands in a start being torn down.
        rig.until("the failed start's notice", |r| r.texts("a", "notice").iter().any(|t| t.contains("Couldn't start"))).await;
        let mut quiet = (rig.w().log.len(), Instant::now());
        while quiet.1.elapsed() < Duration::from_millis(1500) {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let now = rig.w().log.len();
            if now != quiet.0 {
                quiet = (now, Instant::now());
            }
        }
        rig.w().session_register_refused = false;
        rig.send("a", "after").await;
        rig.until("the reply", |r| r.replied("a", "after")).await;
        rig.until("its end", |r| r.turn_state(3) == "done").await;
        let w = rig.w();
        assert_eq!(w.turns.len(), 3, "the next message is a turn of its own: {:?}", w.turns);
        assert_eq!(w.turns[2].1, "done");
        let stop = w.log.iter().position(|m| m == "hostclaim.stop").unwrap();
        assert!(w.log[stop..].iter().any(|m| m == "hostclaim.settle"), "the abandoned claim ended through settle: {:?}", w.log);
        assert_eq!(w.claims.iter().filter(|c| c.state == "ending").count(), 0, "nothing left ending");
    }
}

// MARK: the core binds the session a turn prompts (room-turn design step 3c)

/// A wake turn on the core's conversation `acp:a:` (it is not named by its session), handed to the bot by its id.
fn wake(rig: &Rig, turn: i64) {
    use crate::store::{EntryKind, Lane};
    rig.w().turns.push((turn, "queued".into(), None));
    let lane = Lane::main("a");
    let entry = rig.hub.add_entry(&lane, EntryKind::Notice, 0, &json!({"text": "answered", "style": "info"})).unwrap();
    let pulled = crate::agent::bot::Pulled { conversation: "acp:a:".into(), person: "kai".into() };
    rig.hub
        .send_cmd(
            "a",
            Cmd::WakeBatch {
                lane,
                items: vec![(entry.id, "[kith wake run-5] answered".into())],
                by_id: Some((turn, pulled)),
            },
        )
        .unwrap();
}

/// The `hostclaim.turn` asks for `turn`, as (conversation, session, rebind; `None` when not sent).
fn claims_of(w: &World, turn: i64) -> Vec<(String, String, Option<bool>)> {
    w.asked
        .iter()
        .filter(|(m, p)| m == "hostclaim.turn" && p["turn"] == turn)
        .map(|(_, p)| {
            (
                p["conversation"].as_str().unwrap().to_owned(),
                p["sessionId"].as_str().unwrap().to_owned(),
                p.get("rebind").and_then(serde_json::Value::as_bool),
            )
        })
        .collect()
}

/// The `hostclaim.turn` asks on conversation `conv`, in order, as (turn, session).
fn claims_on(w: &World, conv: &str) -> Vec<(i64, String)> {
    w.asked
        .iter()
        .filter(|(m, p)| m == "hostclaim.turn" && p["conversation"] == conv)
        .map(|(_, p)| (p["turn"].as_i64().unwrap(), p["sessionId"].as_str().unwrap().to_owned()))
        .collect()
}

actor_test! {
    /// A wake on a lane whose wake conversation `acp:a:` still holds an older session (the lane's first wake's: a row the core keeps)
    /// prompts the lane's current session and leaves the lane on it: it sends no `rebind`, the core binds nothing, and the user's next
    /// message resumes the lane's session.
    async fn a_wake_on_a_lane_whose_wake_conversation_holds_an_older_session_prompts_the_lanes_own(rig) {
        rig.send("a", "hello").await;
        rig.until("its end", |r| r.turn_state(1) == "done").await;
        assert_eq!(rig.w().bound_of("sess-a").as_deref(), Some("sess-a"), "the plain conversation holds the lane's session");
        rig.w().bind("acp:a:", "s-old");
        wake(&rig, 501);
        pull_until(&rig, "the wake turn done", |r| r.turn_state(501) == "done").await;
        assert_eq!(claims_of(&rig.w(), 501), [("acp:a:".to_owned(), "sess-a".to_owned(), None)], "one claim, on the lane's session");
        rig.send("a", "after").await;
        rig.until("the reply", |r| r.replied("a", "after")).await;
        // The wake's row is the World's second, so the next message is turn 3.
        rig.until("its end", |r| r.turn_state(3) == "done").await;
        let w = rig.w();
        assert_eq!(claims_on(&w, "sess-a"), [(1, "sess-a".to_owned()), (3, "sess-a".to_owned())], "the next message resumes it");
        assert!(w.turns.iter().all(|t| t.1 == "done"), "nothing refused or cancelled: {:?}", w.turns);
        assert_eq!(w.bound_of("acp:a:").as_deref(), Some("s-old"), "the core's row is kept, not followed");
        drop(w);
        assert!(!rig.loads("a").contains(&"s-old".to_owned()), "the old session was never loaded: {:?}", rig.loads("a"));
        assert!(!rig.dir.join("a").join("transcript-s-old").exists(), "the old session was never prompted");
        assert!(!rig.dir.join("a").join("transcript-sess-a-1").exists(), "no fresh session was made");
    }
}

actor_test! {
    /// A lane's first wake: `acp:a:` has no row and the plain conversation holds the lane's session. The wake prompts that session and
    /// is not refused; the user's next message resumes it on its own conversation, not a fresh one.
    async fn a_lanes_first_wake_prompts_the_lanes_session_and_the_next_message_resumes_it(rig) {
        rig.send("a", "hello").await;
        rig.until("its end", |r| r.turn_state(1) == "done").await;
        wake(&rig, 501);
        pull_until(&rig, "the wake turn done", |r| r.turn_state(501) == "done").await;
        assert_eq!(claims_of(&rig.w(), 501), [("acp:a:".to_owned(), "sess-a".to_owned(), None)]);
        rig.send("a", "after").await;
        rig.until("the reply", |r| r.replied("a", "after")).await;
        // The wake's row is the World's second, so the next message is turn 3.
        rig.until("its end", |r| r.turn_state(3) == "done").await;
        let w = rig.w();
        assert_eq!(claims_on(&w, "sess-a"), [(1, "sess-a".to_owned()), (3, "sess-a".to_owned())], "the next message resumes it");
        assert!(w.turns.iter().all(|t| t.1 == "done"), "nothing refused or cancelled: {:?}", w.turns);
        assert_eq!(w.bound_of("sess-a").as_deref(), Some("sess-a"));
        drop(w);
        assert!(!rig.dir.join("a").join("transcript-sess-a-1").exists(), "no fresh session was made");
    }
}

actor_test! {
    /// A session another conversation holds is never prompted, `rebind` or not: the host makes its own (a turn named by its session
    /// has no conversation to go back to, so the refused turn is cancelled and the next is a new one on the fresh session).
    async fn a_session_another_conversation_holds_is_not_prompted_and_the_turn_goes_on_a_fresh_one(rig) {
        std::fs::write(rig.dir.join("a").join("strict-load"), "").unwrap();
        rig.w().bind("their-conversation", "sess-a");
        rig.send("a", "hello").await;
        rig.until("the reply", |r| r.replied("a", "hello")).await;
        rig.until("its end", |r| r.turn_state(2) == "done").await;
        let w = rig.w();
        assert_eq!(w.turns[0].1, "cancelled", "the refused turn is given up: {:?}", w.turns);
        assert_eq!(claims_of(&w, 1), [("sess-a".to_owned(), "sess-a".to_owned(), Some(false))]);
        assert_eq!(claims_of(&w, 2), [("sess-a-1".to_owned(), "sess-a-1".to_owned(), Some(false))], "its own session, its own conversation");
        drop(w);
        assert!(!rig.dir.join("a").join("transcript-sess-a").exists(), "the session the core refused was never prompted");
        assert!(rig.dir.join("a").join("transcript-sess-a-1").exists());
    }
}

// MARK: smaller rules

/// MUST 8: the host's count decides; the chain opens with the conversation's own budget, the default when it is not known.
#[test]
fn a_room_turn_opens_its_chain_with_the_hosts_own_cap() {
    assert_eq!(super::budget(), crate::chat::group::budget_of(None));
    assert_eq!(super::budget(), crate::chat::group::DEFAULT_BUDGET);
}

/// Architect nit: a thread lane with no session key is not on the turn's session either.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thread_lane_with_no_session_key_is_not_the_turns_session() {
    let rig = Rig::new(&["a"], SWITCHED);
    let lane = Lane::in_thread("a", "root-1");
    let got = crate::terminal::sync_for_turn(&rig.hub, &lane, "sess-a").await.unwrap();
    assert_eq!(got, crate::terminal::Synced::Forked { session: String::new() });
    // A main lane has no thread to follow.
    assert_eq!(
        crate::terminal::sync_for_turn(&rig.hub, &Lane::main("a"), "sess-a").await.unwrap(),
        crate::terminal::Synced::Unchanged
    );
}

// MARK: step 7 (design 1.3): the transcript sync under the lock

actor_test! {
    /// A terminal wrote since the session loaded (the thread's stale mark is set between the claim and the sync): the turn holds its
    /// claim, the session is loaded again before the prompt, and the turn runs on the same claim.
    async fn a_thread_that_moved_reloads_its_session_under_the_claim(rig) {
        rig.send("a", "first").await;
        rig.until("the first reply", |r| r.replied("a", "first")).await;
        let root = rig.first_message("a");
        rig.send_thread("a", &root, "in thread").await;
        rig.until("the thread's reply", |r| r.replied_in("a", &root, "in thread")).await;
        rig.until("its end", |r| r.w().turns.iter().filter(|t| t.1 == "done").count() == 2).await;
        let before = rig.loads("a").len();
        let hub = rig.hub.clone();
        let stale = format!("terminal.stale.a/{root}");
        rig.after("hostclaim.redeem", move || hub.store.kv_set(&stale, "1").unwrap());
        rig.send_thread("a", &root, "after the terminal").await;
        rig.until("the reply", |r| r.replied_in("a", &root, "after the terminal")).await;
        assert_eq!(rig.loads("a").len(), before + 1, "the session was loaded again before the prompt: {:?}", rig.loads("a"));
        rig.until("its end", |r| r.turn_state(3) == "done").await;
        let w = rig.w();
        assert_eq!(w.turns.len(), 3, "the same turn, no new one");
        assert_eq!(w.turns[2].1, "done");
        assert_eq!(w.claims.len(), 3, "one claim for the turn");
    }
}

actor_test! {
    /// M3 gap 3: a lock-only `--direct` run on an idle warm conversation leaves no transcript line, only a claim of the core above the
    /// last this process ran under. The next turn loads the session again, on the main lane (no thread), and only that one.
    async fn a_claim_of_someone_else_since_the_last_turn_reloads_the_session_on_the_main_lane(rig) {
        rig.send("a", "first").await;
        rig.until("the first reply", |r| r.replied("a", "first")).await;
        rig.until("its end", |r| r.w().turns.iter().filter(|t| t.1 == "done").count() == 1).await;
        let conversation = rig.w().claims[0].conv.clone();
        // Nobody else claimed: the loaded session is current.
        let before = rig.loads("a").len();
        rig.send("a", "second").await;
        rig.until("the second reply", |r| r.replied("a", "second")).await;
        rig.until("its end", |r| r.w().turns.iter().filter(|t| t.1 == "done").count() == 2).await;
        assert_eq!(rig.loads("a").len(), before, "no reload without a claim of someone else: {:?}", rig.loads("a"));
        // A run of someone else on it, over by now.
        let direct = i64::try_from(rig.w().claims.len()).unwrap() + 1;
        rig.w().claims.push(ended(direct, &conversation, "external"));
        rig.send("a", "third").await;
        rig.until("the third reply", |r| r.replied("a", "third")).await;
        rig.until("its end", |r| r.w().turns.iter().filter(|t| t.1 == "done").count() == 3).await;
        assert_eq!(rig.loads("a").len(), before + 1, "the session was loaded again: {:?}", rig.loads("a"));
        // Told once: the process ran under a claim above it since.
        rig.send("a", "fourth").await;
        rig.until("the fourth reply", |r| r.replied("a", "fourth")).await;
        assert_eq!(rig.loads("a").len(), before + 1, "and not again: {:?}", rig.loads("a"));
    }
}

actor_test! {
    /// A terminal forked the thread's session between the claim and the sync: the claim on the old session is given up (the turn
    /// cancelled), and the turn begins again, as a new turn, on the session the lane follows now.
    async fn a_thread_that_forked_abandons_the_claim_and_begins_on_the_new_session(rig) {
        rig.send("a", "first").await;
        rig.until("the first reply", |r| r.replied("a", "first")).await;
        let root = rig.first_message("a");
        rig.send_thread("a", &root, "in thread").await;
        rig.until("the thread's reply", |r| r.replied_in("a", &root, "in thread")).await;
        rig.until("its end", |r| r.w().turns.iter().filter(|t| t.1 == "done").count() == 2).await;
        // The markers of `sid` (one per process that has it loaded: the main lane's and the thread's).
        let marked = |rig: &Rig, sid: &str| {
            std::fs::read_dir(rig.locks.join(format!("{sid}.loaded"))).map_or(0, Iterator::count)
        };
        let before = marked(&rig, "sess-a");
        assert!(before >= 1, "the thread's process has the session marked");
        let hub = rig.hub.clone();
        let key = crate::store::lane_key("session", "a", &Lane::in_thread("a", &root));
        rig.after("hostclaim.redeem", move || hub.store.kv_set(&key, "sess-fork").unwrap());
        rig.send_thread("a", &root, "after the fork").await;
        rig.until("the reply", |r| r.replied_in("a", &root, "after the fork")).await;
        assert!(rig.loads("a").contains(&"sess-fork".to_owned()), "the new session loaded: {:?}", rig.loads("a"));
        rig.until("its end", |r| r.turn_state(4) == "done").await;
        let w = rig.w();
        assert_eq!(w.turns[2].1, "cancelled", "the turn on the old session is cancelled: {:?}", w.turns);
        assert_eq!(w.turns[3].1, "done", "a new turn on the new session");
        let keys: Vec<_> = w.keys.iter().filter(|k| k.2 == 3 || k.2 == 4).collect();
        assert_eq!(keys.len(), 2);
        assert_ne!(keys[0].1, keys[1].1, "a new key");
        assert_eq!(keys[0].0, "sess-a");
        assert_eq!(keys[1].0, "sess-fork", "on the session the lane follows now");
        // The old session left the host's list, not the engine (no `session/close`): its `loaded` marker stays, so a run on the
        // lock alone still stops this process (design 2026-11-16-offturn-lock-alone, architect MUST 1).
        assert_eq!(marked(&rig, "sess-a"), before, "a forgotten session keeps its marker");
        assert_eq!(marked(&rig, "sess-fork"), 1, "the new session is marked too");
        // And its `warm_procs` row stays with it: the engine still has the session, so a revoke must still find the process
        // (architect MUST of #1031). Only a session the engine closed loses its row.
        let forgotten = w.asked.iter().filter(|(m, p)| m == "hostclaim.procGone" && p["conversation"] == "sess-a").count();
        assert_eq!(forgotten, 0, "a forgotten session keeps its warm row: {:?}", w.asked);
    }
}

// MARK: a session wider than the agent's mode (`session_mode`)

/// What the fixture agent of `a` was prompted with, and how many sessions it was asked to make (with `strict-load`).
fn prompts(rig: &Rig) -> Vec<String> {
    let text = std::fs::read_to_string(rig.dir.join("a/prompts.jsonl")).unwrap_or_default();
    text.lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

fn sessions_made(rig: &Rig) -> usize {
    std::fs::read_to_string(rig.dir.join("a/news.jsonl")).unwrap_or_default().lines().count()
}

fn flag(rig: &Rig, name: &str) {
    std::fs::write(rig.dir.join("a").join(name), "").unwrap();
}

/// The warm process goes, so the next turn loads the stored session.
async fn drop_process(rig: &Rig) {
    for pid in rig.w().procs.clone() {
        kill_group(i32::try_from(pid).unwrap());
    }
    rig.until("the process forgotten", |r| r.w().procs.is_empty()).await;
}

actor_test! {
    /// The new session is made before the claim, the claim parks, and the start runs again: what it is told of the chat is
    /// still there with its first prompt, and no other session is made.
    async fn a_parked_start_still_tells_the_new_session_the_latest_messages(rig) {
        rig.distinct_sessions("a");
        rig.send("a", "the blue door").await;
        rig.until("the reply", |r| r.replied("a", "the blue door")).await;
        rig.until("its end", |r| r.turn_state(1) == "done").await;
        drop_process(&rig).await;
        flag(&rig, "wider-load");
        rig.seed("sess-a-1", "external", None);
        rig.send("a", "park me").await;
        rig.until("the park", |r| r.turn_state(2) == "parked").await;
        rig.end_seeded();
        rig.until("the reply", |r| r.replied("a", "park me")).await;
        rig.until("its end", |r| r.turn_state(2) == "done").await;
        let said = prompts(&rig);
        let last = said.last().unwrap();
        assert!(last.contains("the earlier one had more access") && last.contains("the blue door"), "{last}");
        assert_eq!(sessions_made(&rig), 2);
        assert_eq!(rig.chat_session("a").as_deref(), Some("sess-a-1"));
    }
}

/// An agent that never answers `session/set_mode` is no refusal: the start ends, with no other session and no prompt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_set_mode_that_is_never_answered_ends_the_start() {
    let rig = test_rig();
    rig.distinct_sessions("a");
    rig.send("a", "one").await;
    rig.until("its end", |r| r.turn_state(1) == "done").await;
    drop_process(&rig).await;
    flag(&rig, "wider-load");
    flag(&rig, "hang-mode");
    *super::super::session::TEST_SET_MODE_TIMEOUT.lock().unwrap() = Some(Duration::from_secs(2));
    rig.send("a", "two").await;
    rig.until("the failure", |r| r.noticed("a", "didn't answer session/set_mode")).await;
    *super::super::session::TEST_SET_MODE_TIMEOUT.lock().unwrap() = None;
    assert_eq!(sessions_made(&rig), 1);
    assert_eq!(prompts(&rig).len(), 1);
    assert_eq!(rig.chat_session("a").as_deref(), Some("sess-a"), "the session is kept");
}

/// A guest's chat (here a room person's) never runs wider: not on the loaded session, nor on the one made after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_guests_start_stops_when_even_a_new_session_is_wider() {
    let rig = Rig::new_as(&["a"], SWITCHED, Some("room-r-1"));
    flag(&rig, "wider-new");
    rig.send("a", "one").await;
    rig.until("the refusal", |r| r.noticed("a", "the request was not run")).await;
    let notices = rig.texts("a", "notice");
    assert!(notices.iter().any(|t| t.contains("mode default") && t.contains("in bypassPermissions")), "{notices:?}");
    assert!(!rig.prompted("a"), "never prompted");
    assert_eq!(rig.chat_session("a"), None, "the session is not kept");
}

/// The core stops being the writer between the close of a wider session and the claim it was to be judged again under: the
/// files path judges nothing, so it is not prompted, and the next turn starts on a process of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_session_closed_to_be_judged_again_is_never_prompted_unjudged() {
    let rig = test_rig();
    rig.distinct_sessions("a");
    flag(&rig, "can-close");
    rig.send("a", "one").await;
    rig.until("its end", |r| r.turn_state(1) == "done").await;
    drop_process(&rig).await;
    flag(&rig, "wider-load");
    let (world, closed) = (rig.world.clone(), rig.dir.join("a/closes.jsonl"));
    let switched_back: Fake = Arc::new(move |method, p| {
        if method == "cutover.mayServe" && closed.exists() {
            return crate::core_front::Answer::Done(json!({"ok": false}));
        }
        world.lock().unwrap().answer(method, p)
    });
    register(&rig.dir.join("state"), switched_back);
    rig.send("a", "two").await;
    rig.until("the failure", |r| r.noticed("a", "was not judged again")).await;
    assert_eq!(prompts(&rig).len(), 1);
    rig.send("a", "three").await;
    rig.until("the reply", |r| r.replied("a", "three")).await;
}

fn say_mode(rig: &Rig, name: &str, mode: &str) {
    std::fs::write(rig.dir.join("a").join(name), mode).unwrap();
}

/// A thread whose session is loaded in a warm process (or, for a room person, stored): the next message into it can be
/// made to load it again under its claim.
async fn a_thread_to_reload(rig: &Rig) -> String {
    rig.distinct_sessions("a");
    rig.send("a", "first").await;
    rig.until("the first reply", |r| r.replied("a", "first")).await;
    rig.until("its end", |r| r.live_claims() == 0 && r.ended_claims() + r.done_turns() >= 1).await;
    let root = rig.first_message("a");
    rig.send_thread("a", &root, "in thread").await;
    rig.until("the thread's reply", |r| r.replied_in("a", &root, "in thread")).await;
    rig.until("its end", |r| r.live_claims() == 0).await;
    root
}

/// Once, at the next redeem of a claim: the thread reads as moved (so its session loads again under the claim), after
/// `then`.
fn moves_under_the_claim(rig: &Rig, root: &str, then: impl FnOnce() + Send + 'static) {
    let (hub, stale) = (rig.hub.clone(), format!("terminal.stale.a/{root}"));
    rig.after("hostclaim.redeem", move || {
        then();
        hub.store.kv_set(&stale, "1").unwrap();
    });
}

/// From the next load and the next new session on, the engine reports `load` and `new`.
fn turns_wider(rig: &Rig, load: &'static str, new: &'static str) -> impl FnOnce() + Send + use<> {
    let dir = rig.dir.join("a");
    move || {
        std::fs::write(dir.join("wider-load"), load).unwrap();
        std::fs::write(dir.join("wider-new"), new).unwrap();
    }
}

/// The owner's session is replaced under its claim: one replacement, one prompt, on the new session, which the claim
/// names. `mode`: what the engine reports of the old session; the new one is in the asked mode.
async fn replaced_under_the_claim_once(close: bool, mode: &'static str) {
    let rig = test_rig();
    if close {
        flag(&rig, "can-close");
    }
    let root = a_thread_to_reload(&rig).await;
    let (made_before, asked_before) = (sessions_made(&rig), prompts(&rig).len());
    let old = rig.thread_session("a", &root).unwrap();
    let pid = rig.w().claims.last().unwrap().pid.and_then(|p| i32::try_from(p).ok()).unwrap();
    moves_under_the_claim(&rig, &root, turns_wider(&rig, mode, "default"));
    // Again at the new session's claim: it loads again (the fixture loads only one with a transcript), and is kept.
    let dir = rig.dir.join("a");
    moves_under_the_claim(&rig, &root, move || {
        std::fs::write(dir.join(format!("transcript-sess-a-{made_before}")), "").unwrap();
        std::fs::remove_file(dir.join("wider-load")).unwrap();
    });
    rig.send_thread("a", &root, "go on").await;
    rig.until("the reply", |r| r.replied_in("a", &root, "go on")).await;
    rig.until("its end", |r| r.live_claims() == 0).await;
    let now = rig.thread_session("a", &root).unwrap();
    assert_ne!(now, old);
    assert_eq!(sessions_made(&rig), made_before + 1, "one replacement");
    assert_eq!(prompts(&rig).len(), asked_before + 1, "one prompt");
    assert_eq!(rig.w().claims.last().unwrap().conv, now, "the claim names the session prompted");
    // SAFETY: signal 0 only asks whether the group is still there.
    let alive = unsafe { libc::killpg(pid, 0) == 0 };
    assert_eq!(alive, close, "a process that can't close the session is stopped with its group");
    if !close {
        rig.until("its row forgotten", |r| !r.w().procs.contains(&u64::try_from(pid).unwrap())).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_session_replaced_under_the_claim_with_no_close_is_replaced_once() {
    replaced_under_the_claim_once(false, "").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_session_replaced_under_the_claim_with_close_is_replaced_once() {
    replaced_under_the_claim_once(true, "").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_engine_that_reports_no_mode_is_replaced_once_under_the_claim() {
    replaced_under_the_claim_once(false, "none").await;
}

/// A guest (a room person) in the same place: no prompt, the plain refusal, never "moved", the claim given up, and the
/// next turn begins.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_guests_session_replaced_under_the_claim_stops_with_the_plain_reason() {
    gg_guest().await;
}

async fn gg_guest() {
    let rig = Rig::new_as(&["a"], SWITCHED, Some("u-1"));
    let root = a_thread_to_reload(&rig).await;
    let (made, asked_before) = (sessions_made(&rig), prompts(&rig).len());
    moves_under_the_claim(&rig, &root, turns_wider(&rig, "", ""));
    rig.send_thread("a", &root, "go on").await;
    let refused = |r: &Rig| {
        let lines = r.hub.store.thread("a", &root, 500).unwrap();
        lines.iter().any(|e| e.data["text"].as_str().is_some_and(|t| t.contains("the request was not run")))
    };
    rig.until("the refusal", refused).await;
    rig.until("the claim given up", |r| r.live_claims() == 0).await;
    assert!(!rig.noticed("a", "moved under the turn"));
    assert_eq!(sessions_made(&rig), made + 1);
    assert_eq!(prompts(&rig).len(), asked_before, "never prompted");
    std::fs::remove_file(rig.dir.join("a/wider-load")).unwrap();
    std::fs::remove_file(rig.dir.join("a/wider-new")).unwrap();
    rig.send_thread("a", &root, "and now").await;
    rig.until("the next turn", |r| r.replied_in("a", &root, "and now")).await;
}

/// The new session, loaded again in the same turn, reports more than the asked mode: the turn stops. No third session.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_replaces_a_session_at_most_once() {
    let rig = test_rig();
    let root = a_thread_to_reload(&rig).await;
    let (made, asked_before) = (sessions_made(&rig), prompts(&rig).len());
    moves_under_the_claim(&rig, &root, turns_wider(&rig, "", "default"));
    // The new session, never prompted, has to load: the fixture loads only one with a transcript.
    let transcript = rig.dir.join("a").join(format!("transcript-sess-a-{made}"));
    moves_under_the_claim(&rig, &root, move || std::fs::write(transcript, "").unwrap());
    rig.send_thread("a", &root, "go on").await;
    let refused = |r: &Rig| {
        let lines = r.hub.store.thread("a", &root, 500).unwrap();
        lines.iter().any(|e| e.data["text"].as_str().is_some_and(|t| t.contains("the request was not run")))
    };
    rig.until("the refusal", refused).await;
    rig.until("the claim given up", |r| r.live_claims() == 0).await;
    assert_eq!(sessions_made(&rig), made + 1, "one replacement");
    assert_eq!(prompts(&rig).len(), asked_before);
}

/// After the turn's replacement the thread is found on yet another wider session (a fork): the turn goes back to the
/// session it made when the engine still holds it, and stops when it doesn't.
async fn another_wider_session_after_the_replacement(close: bool) {
    let rig = test_rig();
    if close {
        flag(&rig, "can-close");
    }
    let root = a_thread_to_reload(&rig).await;
    let (made, asked_before) = (sessions_made(&rig), prompts(&rig).len());
    moves_under_the_claim(&rig, &root, turns_wider(&rig, "", "default"));
    let (hub, dir) = (rig.hub.clone(), rig.dir.join("a"));
    let key = crate::store::lane_key("session", "a", &Lane::in_thread("a", &root));
    rig.after("hostclaim.redeem", move || {
        std::fs::write(dir.join("transcript-sess-other"), "").unwrap();
        hub.store.kv_set(&key, "sess-other").unwrap();
    });
    rig.send_thread("a", &root, "go on").await;
    let ended = |r: &Rig| {
        let lines = r.hub.store.thread("a", &root, 500).unwrap();
        r.replied_in("a", &root, "go on")
            || lines.iter().any(|e| e.data["text"].as_str().is_some_and(|t| t.contains("the request was not run")))
    };
    rig.until("the turn's end", ended).await;
    rig.until("the claim given up", |r| r.live_claims() == 0).await;
    assert_eq!(sessions_made(&rig), made + 1, "no third session");
    let lines = rig.hub.store.thread("a", &root, 500).unwrap();
    let told = lines.iter().filter_map(|e| e.data["text"].as_str()).collect::<Vec<_>>();
    assert_eq!(rig.replied_in("a", &root, "go on"), close, "{told:?} {:?}", rig.loads("a"));
    assert_eq!(prompts(&rig).len(), asked_before + usize::from(close));
    if close {
        assert_eq!(rig.thread_session("a", &root), Some(format!("sess-a-{made}")));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_wider_session_in_a_turn_goes_back_to_the_one_made() {
    another_wider_session_after_the_replacement(true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_wider_session_with_the_made_one_gone_stops_the_turn() {
    another_wider_session_after_the_replacement(false).await;
}

actor_test! {
    /// A wake the core queued, whose session is replaced under its claim (a restarted process loads it): the same turn
    /// begins again on the new session and ends done.
    async fn a_queued_turn_whose_session_is_replaced_keeps_its_id(rig) {
        rig.distinct_sessions("a");
        rig.send("a", "hello").await;
        rig.until("its end", |r| r.turn_state(1) == "done").await;
        let asked_before = prompts(&rig).len();
        flag(&rig, "wider-load");
        rig.w().kill_procs_on_turn = 1;
        wake(&rig, 501);
        pull_until(&rig, "the wake turn done", |r| r.turn_state(501) == "done").await;
        assert_eq!(prompts(&rig).len(), asked_before + 1);
        let w = rig.w();
        assert_eq!(claims_of(&w, 501).last().map(|c| c.1.as_str()), Some("sess-a-1"), "on the new session");
        assert!(!rig.noticed("a", "lost its turn id"));
    }
}

/// What the owner is told to do about a start refused as wider, in the rig (its agent is `a`).
const DO_THIS: &str = "Choose a mode this engine offers for a, or move a to another engine.";
const SEND_AGAIN: &str = "Then send your message again as a new message.";

/// The owner's chat too: a new session that is still wider, or reports no mode, is never prompted and its process is
/// stopped. One start and one notice for each message.
async fn an_owners_new_session_is_refused(reported: &str, ran_in: &str) {
    let rig = test_rig();
    rig.distinct_sessions("a");
    say_mode(&rig, "wider-new", reported);
    let told = format!(
        "a is set to the permission mode default, but the engine would run this chat in {ran_in}, so the request was \
         not run. {DO_THIS} {SEND_AGAIN}"
    );
    for (n, text) in [(1, "one"), (2, "two")] {
        rig.send("a", text).await;
        rig.until("the refusal", |r| r.texts("a", "notice").len() >= n && r.live_claims() == 0).await;
        rig.until("the process stopped", |r| r.w().procs.is_empty()).await;
        assert_eq!(rig.texts("a", "notice"), vec![told.clone(); n]);
        assert_eq!(sessions_made(&rig), n, "one start a message");
        assert_eq!(rig.chat_session("a"), None, "the session is not kept");
        assert!(!rig.prompted("a"), "never prompted");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_owners_new_session_that_is_still_wider_is_refused() {
    an_owners_new_session_is_refused("", "bypassPermissions, which allows more").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_owners_new_session_that_reports_no_mode_is_refused_as_maybe_wider() {
    an_owners_new_session_is_refused("none", "a mode it doesn't report, which may allow more").await;
}

fn status_and_wait(rig: &Rig, entry: &str) -> (String, bool) {
    let e = rig.hub.store.entry(entry).unwrap();
    (e.data["status"].as_str().unwrap_or_default().to_owned(), !e.data["waitsFor"].is_null())
}

/// An owner's message that waited (on the files queue) and is refused as wider: one start, one notice, Not sent at
/// once, and nothing offers it again, also after a restart. Sent again as a new one, it is one new attempt.
#[test]
fn an_owners_waiting_message_refused_as_wider_is_not_sent_and_not_begun_again() {
    use crate::cards::resume::{drive, settle_queue, tests_seen, wait_for_terminal};
    let not_sent = ("cancelled".to_owned(), false);
    let host = a_hosts_runtime();
    let (mut rig, entry, told) = host.block_on(async {
        let rig = test_rig();
        rig.distinct_sessions("a");
        flag(&rig, "wider-new");
        let text = format!("waited {}", uuid::Uuid::new_v4());
        let data = json!({"text": text, "status": "queued"});
        let entry = rig.hub.add_entry(&Lane::main("a"), EntryKind::User, 1, &data).unwrap().id;
        wait_for_terminal(&rig.hub, &agent_a(&rig), &entry).await.unwrap();
        drive(&rig.hub).await;
        let taken = tests_seen::of("acp:a:").into_iter().filter(|s| s.entry.as_ref() == Some(&entry));
        let prompts_of: Vec<String> = taken.map(|s| s.note).collect();
        assert_eq!(prompts_of.len(), 1, "the door took it");
        assert_eq!(status_and_wait(&rig, &entry), ("queued".to_owned(), true));
        // In a test host the hand-over to the actor is the test's.
        let items = vec![(entry.clone(), prompts_of[0].clone())];
        rig.hub.send_cmd("a", Cmd::WakeBatch { lane: Lane::main("a"), items, by_id: None }).unwrap();
        // No look at the queue runs here: the refusal itself says it.
        rig.until("Not sent", |r| status_and_wait(r, &entry) == ("cancelled".to_owned(), false)).await;
        let (state, id) = (rig.dir.join("state"), format!("msg:{entry}"));
        rig.until("withdrawn", |_| crate::wake::status(&state, &id).as_deref() == Some("withdrawn")).await;
        assert!(!crate::wake::has_items(&state), "nothing is owed");
        settle_queue(&rig.hub).await;
        drive(&rig.hub).await;
        rig.until("its end", |r| r.live_claims() == 0).await;
        let told = rig.texts("a", "notice");
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(told[0].contains(DO_THIS) && told[0].ends_with(SEND_AGAIN), "{told:?}");
        assert_eq!(sessions_made(&rig), 1, "one start");
        (rig, entry, told)
    });
    host_dies(host, &rig);
    let host = a_hosts_runtime();
    host.block_on(async {
        start_a_new_host(&mut rig);
        settle_queue(&rig.hub).await;
        drive(&rig.hub).await;
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert_eq!(status_and_wait(&rig, &entry), not_sent);
        assert_eq!(rig.texts("a", "notice"), told, "no second notice");
        assert_eq!(sessions_made(&rig), 1, "nothing begun again");
        assert!(!rig.prompted("a"), "never prompted");
        let offered = tests_seen::of("acp:a:").into_iter().filter(|s| s.entry.as_ref() == Some(&entry));
        assert_eq!(offered.count(), 1);
        rig.send("a", "again").await;
        rig.until("the second refusal", |r| r.texts("a", "notice").len() == 2 && r.live_claims() == 0).await;
        assert_eq!(sessions_made(&rig), 2, "one new attempt");
    });
}

/// A bot guest's question in a room runs on the owner's actor: it is refused like any start.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bot_guests_room_question_never_runs_wider() {
    let rig = Rig::new(&["a"], SWITCHED);
    let guest = crate::store::BotGuest {
        bot_id: "bg".into(),
        person_id: "bot-bg".into(),
        owner_person: None,
        name: "Grok".into(),
        provider: "grok".into(),
        agents: vec![],
        state: crate::store::BotState::Active,
        device_key: Some("key-bg".into()),
        cloud_device: None,
        rate_per_hour: 60,
        concurrent: 2,
        turn_timeout_s: 30,
        wake_profile: None,
        created_at: 1,
        joined_at: Some(1),
        decided_at: Some(1),
        decided_by: Some("auto".into()),
        last_seen_at: None,
        revoked_at: None,
        revoked_why: None,
    };
    rig.hub.store.put_bot_guest(&guest).unwrap();
    let cfg: BotConfig =
        serde_json::from_value(json!({"id": "", "kind": "group", "name": "Crew", "members": ["a", "bg"]})).unwrap();
    let room = rig.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned();
    flag(&rig, "wider-new");
    crate::chat::group::ask_agent(&rig.hub, &room, "a").unwrap();
    rig.until("the refusal", |r| r.noticed(&room, "the request was not run")).await;
    assert!(!rig.prompted("a"), "never prompted");
}

/// Work a restart cut off is not sent to the session that replaced its own: before the claim, or under it.
async fn cut_off_work_is_not_sent_to_a_new_session(under_the_claim: bool) {
    let rig = test_rig();
    rig.hub.store.kv_set("host.retire_after_ms", "200").unwrap();
    let root = a_thread_to_reload(&rig).await;
    let asked_before = prompts(&rig).len();
    let lane = Lane::in_thread("a", &root);
    let key = super::super::actor_key("a", &lane);
    drop_process(&rig).await;
    rig.until("the thread's actor retires", |r| !r.hub.has_actor(&key)).await;
    rig.hub.store.kv_set("host.retire_after_ms", "600000").unwrap();
    rig.hub.store.kv_set(&super::super::inflight_key(&key), &format!("{}\t{root}", crate::store::now_ms())).unwrap();
    if under_the_claim {
        moves_under_the_claim(&rig, &root, turns_wider(&rig, "", "default"));
    } else {
        flag(&rig, "wider-load");
    }
    rig.send_thread("a", &root, "next").await;
    rig.until("the next message's reply", |r| r.replied_in("a", &root, "next")).await;
    rig.until("its end", |r| r.live_claims() == 0).await;
    assert_eq!(prompts(&rig).len(), asked_before + 1, "only the new message was prompted: {:?}", prompts(&rig));
    let lines = rig.hub.store.thread("a", &root, 500).unwrap();
    let told = lines.iter().filter_map(|e| e.data["text"].as_str()).collect::<Vec<_>>();
    assert_eq!(told.iter().filter(|t| **t == UNFINISHED).count(), 1, "{told:?}");
    assert!(!told.iter().any(|t| t.contains("so it was dropped")), "it stands in for that: {told:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cut_off_work_is_not_resumed_in_a_session_replaced_before_the_claim() {
    cut_off_work_is_not_sent_to_a_new_session(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cut_off_work_is_not_resumed_in_a_session_replaced_under_the_claim() {
    cut_off_work_is_not_sent_to_a_new_session(true).await;
}

/// Whether the thread `root` has a line with `what`.
fn thread_says(rig: &Rig, root: &str, what: &str) -> bool {
    let lines = rig.hub.store.thread("a", root, 500).unwrap();
    lines.iter().any(|e| e.data["text"].as_str().is_some_and(|t| t.contains(what)))
}

/// A lock file of the rig's that a process holds.
fn a_lock_is_held(rig: &Rig) -> bool {
    use std::os::fd::AsRawFd;
    let files = std::fs::read_dir(&rig.locks).unwrap().flatten();
    files.filter(|f| f.path().extension().is_some_and(|e| e == "lock")).any(|f| {
        let file = std::fs::File::open(f.path()).unwrap();
        // SAFETY: a lock on a descriptor this function owns, dropped with it.
        unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) != 0 }
    })
}

fn group_runs(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the group is still there.
    unsafe { libc::killpg(pid, 0) == 0 }
}

/// A queued wake whose session is replaced under its claim, up to the wake itself: its restarted process loads a wider
/// session.
async fn a_wake_about_to_be_replaced(rig: &Rig) {
    rig.distinct_sessions("a");
    rig.send("a", "hello").await;
    rig.until("its end", |r| r.turn_state(1) == "done").await;
    flag(rig, "wider-load");
    rig.w().kill_procs_on_turn = 1;
}

actor_test! {
    /// The process of the replaced session is still there after the kill: its lock stays with it, the claim is left to
    /// the core, nothing takes the session's place, and the queued run fails with the reason. Once it has gone, the next
    /// turn judges the session again.
    async fn a_process_that_outlives_the_kill_keeps_its_lock_and_the_start_fails(rig) {
        use crate::terminal::warm_stub::SPARED;
        a_wake_about_to_be_replaced(&rig).await;
        flag(&rig, "linger");
        SPARED.lock().unwrap().push(rig.locks.clone());
        let asked_before = prompts(&rig).len();
        let began = Instant::now();
        wake(&rig, 501);
        pull_until(&rig, "the failure", |r| r.noticed("a", "did not stop")).await;
        assert!(began.elapsed() < Duration::from_secs(9), "{:?}", began.elapsed());
        let (state, pid) = {
            let w = rig.w();
            let claim = w.claims.iter().rev().find(|c| c.turn == Some(501)).unwrap();
            (claim.state.clone(), claim.pid.unwrap())
        };
        let group = i32::try_from(pid).unwrap();
        assert!(group_runs(group), "the case under test");
        assert!(a_lock_is_held(&rig), "the lock was not given back");
        assert_eq!(state, "ending", "the kill is the core's");
        assert!(!rig.w().reports.iter().any(|(kind, body)| kind == "exit" && body["pid"] == pid), "{:?}", rig.w().reports);
        assert_eq!(rig.turn_state(501), "cancelled");
        assert!(!rig.noticed("a", "Stopped."), "{:?}", rig.texts("a", "notice"));
        assert_eq!(prompts(&rig).len(), asked_before, "never prompted");
        assert_eq!(sessions_made(&rig), 1, "no new session");
        assert_eq!(rig.chat_session("a").as_deref(), Some("sess-a"), "kept, to be judged again");

        SPARED.lock().unwrap().retain(|d| *d != rig.locks);
        std::fs::remove_file(rig.dir.join("a/linger")).unwrap();
        rig.until("the process gone", |_| !group_runs(group)).await;
        rig.send("a", "again").await;
        rig.until("the next turn", |r| r.replied("a", "again")).await;
        assert_eq!(rig.chat_session("a").as_deref(), Some("sess-a-1"), "judged again, and replaced");
    }
}

/// A guest whose old process outlives the kill reads that the agent could not start, none of the reason, and the next
/// message runs once the process has gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_guest_whose_old_process_does_not_stop_is_told_the_agent_could_not_start() {
    use crate::terminal::warm_stub::SPARED;
    let rig = Rig::new_as(&["a"], SWITCHED, Some("u-1"));
    let root = a_thread_to_reload(&rig).await;
    let (made, asked_before) = (sessions_made(&rig), prompts(&rig).len());
    let group = i32::try_from(rig.w().claims.last().unwrap().pid.unwrap()).unwrap();
    flag(&rig, "linger");
    SPARED.lock().unwrap().push(rig.locks.clone());
    moves_under_the_claim(&rig, &root, turns_wider(&rig, "", ""));
    rig.send_thread("a", &root, "go on").await;
    rig.until("the line", |r| thread_says(r, &root, "Couldn't start the agent.")).await;
    assert!(group_runs(group), "the case under test");
    assert!(!thread_says(&rig, &root, "did not stop"), "the reason is the owner's");
    assert!(a_lock_is_held(&rig), "the lock was not given back");
    assert_eq!(sessions_made(&rig), made, "no new session");
    assert_eq!(prompts(&rig).len(), asked_before, "never prompted");

    SPARED.lock().unwrap().retain(|d| *d != rig.locks);
    for file in ["a/linger", "a/wider-load", "a/wider-new"] {
        std::fs::remove_file(rig.dir.join(file)).unwrap();
    }
    rig.until("the process gone", |_| !group_runs(group)).await;
    rig.send_thread("a", &root, "and now").await;
    rig.until("the next turn", |r| r.replied_in("a", &root, "and now")).await;
}

actor_test! {
    /// The replacement's new process does not start: the turn the core had queued is cancelled, not run again, never
    /// prompted, and says why. The session stays stored.
    async fn a_queued_turn_whose_replacement_fails_is_cancelled_and_says_why(rig) {
        a_wake_about_to_be_replaced(&rig).await;
        // From the report that gives the replaced session's claim up: the next process is the replacement's.
        let (refuse, hooks) = (rig.dir.join("a/refuse-start"), rig.hooks.clone());
        rig.after("hostclaim.redeem", move || {
            let fail = move || std::fs::write(refuse, "no engine today").unwrap();
            hooks.lock().unwrap().push(("hostclaim.report", Box::new(fail)));
        });
        let asked_before = prompts(&rig).len();
        wake(&rig, 501);
        pull_until(&rig, "the failure", |r| r.noticed("a", "no engine today")).await;
        rig.until("the claim given up", |r| r.live_claims() == 0).await;
        let asked = claims_of(&rig.w(), 501).len();
        for _ in 0..5 {
            let hub = rig.hub.clone();
            tokio::task::spawn_blocking(move || hub.routines.pull_due(&hub, crate::store::now_ms(), true)).await.unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        assert_eq!(rig.turn_state(501), "cancelled");
        assert_eq!(claims_of(&rig.w(), 501).len(), asked, "not pulled again");
        assert_eq!(prompts(&rig).len(), asked_before);
        assert!(!rig.noticed("a", "Stopped."), "{:?}", rig.texts("a", "notice"));
        assert_eq!(rig.chat_session("a").as_deref(), Some("sess-a"));
    }
}

/// The replacement's new claim finds the new session held, so the start parks. Returns how many sessions there were.
fn parks_after_the_replacement(rig: &Rig, root: &str) -> usize {
    let made = sessions_made(rig);
    let (change, world, new) = (turns_wider(rig, "", "default"), rig.world.clone(), format!("sess-a-{made}"));
    moves_under_the_claim(rig, root, move || {
        change();
        seeded(&mut world.lock().unwrap(), &new, "external", None);
    });
    made
}

/// A turn replaces a session once, parked in between or not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_parked_start_remembers_that_it_replaced_a_session() {
    let rig = test_rig();
    let root = a_thread_to_reload(&rig).await;
    let asked_before = prompts(&rig).len();
    let made = parks_after_the_replacement(&rig, &root);
    rig.send_thread("a", &root, "go on").await;
    rig.until("the park", |r| r.w().turns.iter().any(|t| t.1 == "parked")).await;
    drop_process(&rig).await;
    std::fs::write(rig.dir.join("a").join(format!("transcript-sess-a-{made}")), "").unwrap();
    say_mode(&rig, "wider-load", "bypassPermissions");
    rig.end_seeded();
    rig.until("the refusal", |r| thread_says(r, &root, "the request was not run")).await;
    rig.until("the claim given up", |r| r.live_claims() == 0).await;
    assert_eq!(sessions_made(&rig), made + 1, "one replacement");
    assert_eq!(prompts(&rig).len(), asked_before);
}

/// Cut-off work whose session was replaced and then parked is still not sent to the new one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cut_off_work_that_parks_after_the_replacement_is_not_resumed() {
    let rig = test_rig();
    rig.hub.store.kv_set("host.retire_after_ms", "200").unwrap();
    let root = a_thread_to_reload(&rig).await;
    let asked_before = prompts(&rig).len();
    let key = super::super::actor_key("a", &Lane::in_thread("a", &root));
    drop_process(&rig).await;
    rig.until("the thread's actor retires", |r| !r.hub.has_actor(&key)).await;
    rig.hub.store.kv_set("host.retire_after_ms", "600000").unwrap();
    rig.hub.store.kv_set(&super::super::inflight_key(&key), &format!("{}\t{root}", crate::store::now_ms())).unwrap();
    let made = parks_after_the_replacement(&rig, &root);
    rig.send_thread("a", &root, "next").await;
    rig.until("the park", |r| r.w().turns.iter().any(|t| t.1 == "parked")).await;
    // The new session can be loaded, so only the replacement the start remembers stops the cut-off work.
    std::fs::write(rig.dir.join("a").join(format!("transcript-sess-a-{made}")), "").unwrap();
    say_mode(&rig, "wider-load", "default");
    rig.end_seeded();
    rig.until("the next message's reply", |r| r.replied_in("a", &root, "next")).await;
    rig.until("its end", |r| r.live_claims() == 0).await;
    assert_eq!(prompts(&rig).len(), asked_before + 1, "only the new message was prompted: {:?}", prompts(&rig));
}

/// The owner's session is replaced under its claim and the new one is still wider: refused, with one replacement.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_owners_replacement_under_the_claim_that_is_still_wider_is_refused() {
    let rig = test_rig();
    let root = a_thread_to_reload(&rig).await;
    let (made, asked_before) = (sessions_made(&rig), prompts(&rig).len());
    moves_under_the_claim(&rig, &root, turns_wider(&rig, "", ""));
    rig.send_thread("a", &root, "go on").await;
    rig.until("the refusal", |r| thread_says(r, &root, DO_THIS)).await;
    rig.until("the claim given up", |r| r.live_claims() == 0).await;
    assert_eq!(sessions_made(&rig), made + 1, "one replacement");
    assert_eq!(prompts(&rig).len(), asked_before);
}

/// While the new session is being made, a resume of the thread, by its id or by the old session's, is told the host is
/// busy.
async fn the_host_is_busy_until_the_new_session_is_stored(under_the_claim: bool) {
    let rig = test_rig();
    let root = a_thread_to_reload(&rig).await;
    let old = rig.thread_session("a", &root).unwrap();
    flag(&rig, "hold-new");
    if under_the_claim {
        moves_under_the_claim(&rig, &root, turns_wider(&rig, "", "default"));
    } else {
        drop_process(&rig).await;
        flag(&rig, "wider-load");
    }
    rig.send_thread("a", &root, "go on").await;
    rig.until("the new session asked for", |r| r.dir.join("a/new-held").exists()).await;
    for which in [&root, &old] {
        let ask = json!({"thread": which});
        let said = crate::api::dispatch(&rig.hub, &Caller::Local, "resolveThread", ask).await.unwrap();
        assert_eq!((&said["sessionId"], &said["hostBusy"]), (&json!(old), &json!(true)), "{which}: {said}");
    }
    std::fs::remove_file(rig.dir.join("a/hold-new")).unwrap();
    rig.until("the reply", |r| r.replied_in("a", &root, "go on")).await;
    assert_ne!(rig.thread_session("a", &root), Some(old));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_host_is_busy_while_a_session_is_replaced_before_the_claim() {
    the_host_is_busy_until_the_new_session_is_stored(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_host_is_busy_while_a_session_is_replaced_under_the_claim() {
    the_host_is_busy_until_the_new_session_is_stored(true).await;
}

/// The Claude adapter reports `auto` whatever was asked and takes the ask: nothing is replaced, stopped or said.
async fn an_ordinary_chat_is_left_alone(asked: &str, person: Option<&str>, load: bool) {
    let rig = Rig::new_as(&["a"], SWITCHED, person);
    flag(&rig, "five-modes");
    say_mode(&rig, "permission_mode", asked);
    rig.send("a", "one").await;
    rig.until("its end", |r| r.turn_state(1) == "done").await;
    if load {
        drop_process(&rig).await;
        say_mode(&rig, "wider-load", "bypassPermissions");
        rig.send("a", "two").await;
        rig.until("its end", |r| r.turn_state(2) == "done").await;
    }
    let asks = std::fs::read_to_string(rig.dir.join("a/set-modes.jsonl")).unwrap_or_default();
    let asks: Vec<&str> = asks.lines().collect();
    let each = format!("\"{asked}\"");
    let turns = 1 + usize::from(load);
    assert_eq!(prompts(&rig).len(), turns);
    assert!(!asks.is_empty() && asks.iter().all(|a| *a == each), "{asks:?}");
    if !load {
        assert_eq!(asks.len(), 1);
    }
    assert_eq!(rig.chat_session("a").as_deref(), Some("sess-a"), "no replacement");
    assert!(rig.texts("a", "notice").is_empty(), "{:?}", rig.texts("a", "notice"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_owners_new_chat_takes_the_asked_mode_with_no_word() {
    for asked in ["default", "acceptEdits", "plan"] {
        an_ordinary_chat_is_left_alone(asked, None, false).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_guests_new_chat_takes_the_asked_mode_with_no_word() {
    for asked in ["default", "acceptEdits", "plan"] {
        an_ordinary_chat_is_left_alone(asked, Some("u-1"), false).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_loaded_wider_chat_that_takes_the_asked_mode_is_kept() {
    for person in [None, Some("u-1")] {
        an_ordinary_chat_is_left_alone("default", person, true).await;
    }
}

// MARK: New session

actor_test! {
    /// New session on the bot's own chat: the next turn starts a new agent session instead of loading the old one, and the core is
    /// asked for a claim on the new session's conversation.
    async fn a_new_session_makes_the_next_turn_start_another_agent_session(rig) {
        rig.distinct_sessions("a");
        rig.send("a", "first").await;
        rig.until("the first reply", |r| r.replied("a", "first")).await;
        rig.until("its end", |r| r.w().turns.iter().filter(|t| t.1 == "done").count() == 1).await;
        assert_eq!(rig.chat_session("a").as_deref(), Some("sess-a"));
        rig.new_session("a").await;
        rig.until("the session dropped", |r| r.chat_session("a").is_none()).await;
        rig.send("a", "second").await;
        rig.until("the second reply", |r| r.replied("a", "second")).await;
        rig.until("its end", |r| r.w().turns.iter().filter(|t| t.1 == "done").count() == 2).await;
        assert_eq!(rig.chat_session("a").as_deref(), Some("sess-a-1"), "a new session, not the old one");
        assert!(rig.loads("a").is_empty(), "the old session was not loaded: {:?}", rig.loads("a"));
        assert_eq!(rig.claimed(), ["sess-a", "sess-a-1"], "the core's second claim is on the new session");
        // The bind protocol: the first turn has no session to move, the one after New session rebinds onto the fresh session.
        let w = rig.w();
        assert_eq!(claims_of(&w, 1), [("sess-a".to_owned(), "sess-a".to_owned(), Some(false))]);
        assert_eq!(claims_of(&w, 2), [("sess-a-1".to_owned(), "sess-a-1".to_owned(), Some(true))]);
        assert!(w.turns.iter().all(|t| t.1 == "done"), "nothing refused or cancelled: {:?}", w.turns);
    }
}

actor_test! {
    /// A place's folder changed (`Hub::reset_place`, as a room's project change does for a warm actor): its next turn starts a fresh
    /// session and rebinds the conversation onto it, as after New session, instead of being refused or loading the old one back.
    async fn a_place_reset_rebinds_the_conversation_onto_the_fresh_session(rig) {
        rig.distinct_sessions("a");
        rig.send("a", "first").await;
        rig.until("the first reply", |r| r.replied("a", "first")).await;
        rig.until("its end", |r| r.w().turns.iter().filter(|t| t.1 == "done").count() == 1).await;
        rig.hub.reset_place("a", &Lane::main("a"));
        rig.until("the session dropped", |r| r.chat_session("a").is_none()).await;
        rig.send("a", "second").await;
        rig.until("the second reply", |r| r.replied("a", "second")).await;
        rig.until("its end", |r| r.w().turns.iter().filter(|t| t.1 == "done").count() == 2).await;
        assert!(rig.loads("a").is_empty(), "the old session was not loaded: {:?}", rig.loads("a"));
        let w = rig.w();
        assert_eq!(claims_of(&w, 2), [("sess-a-1".to_owned(), "sess-a-1".to_owned(), Some(true))]);
    }
}

/// New session after a room person's actor has retired (no actor holds the room lane, so only its stored session can be dropped): the
/// next room turn's actor starts with nothing stored and rebinds the room's epoch conversation onto the session it makes, instead of
/// being refused (the core still binds the old one) and loading the old session back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_session_reaches_a_retired_room_actor() {
    use crate::chat::room_turn::{RoomBasis, room_person_id};
    let rig = Rig::new(&["a"], SWITCHED);
    rig.distinct_sessions("a");
    rig.hub.store.kv_set(crate::chat::room_people::FLAG, "on").unwrap();
    rig.hub.store.kv_set("host.retire_after_ms", "200").unwrap();
    // Every person holds every agent (kith-auth's answer), so the room turn's checks pass.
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
    let key = super::super::actor_key_as("a", &lane, Some(&person));
    let stored = |r: &Rig| {
        r.hub.store.kv_get(&crate::store::lane_key("session", &format!("a#{person}"), &lane)).filter(|s| !s.is_empty())
    };
    // QUIET: the agent passes, which ends the room's round (an echo would start the next round until the budget is spent). A pass
    // posts nothing, so a turn's end is what the test waits on.
    let say = |text: &'static str| {
        crate::api::dispatch(&rig.hub, &Caller::Local, "send", json!({"botId": room, "text": text}))
    };

    say("@a QUIET one").await.unwrap();
    rig.until("the first room turn's end", |r| r.ended_claims() == 1).await;
    rig.until("the room actor retires", |r| !r.hub.has_actor(&key)).await;
    assert_eq!(stored(&rig).as_deref(), Some("sess-a"), "the room lane kept its session");
    rig.new_session("a").await;
    rig.until("the room lane's session dropped", |r| stored(r).is_none()).await;
    say("@a QUIET two").await.unwrap();
    rig.until("the second room turn's end", |r| r.ended_claims() == 2).await;
    *crate::remote::account::TEST_BIN.lock().unwrap() = None;

    assert_eq!(stored(&rig).as_deref(), Some("sess-a-1"), "the room lane is on the fresh session");
    assert!(rig.loads("a").is_empty(), "the old session was not loaded: {:?}", rig.loads("a"));
    let w = rig.w();
    let turns: Vec<(String, String, Option<bool>)> = w
        .asked
        .iter()
        .filter(|(m, _)| m == "hostclaim.turn")
        .map(|(_, p)| {
            (
                p["conversation"].as_str().unwrap().to_owned(),
                p["sessionId"].as_str().unwrap().to_owned(),
                p["rebind"].as_bool(),
            )
        })
        .collect();
    // The first room turn binds the epoch conversation to the session it made; the one after New session (its actor retired, so the
    // stored session was emptied and the new actor starts knowing it) rebinds the conversation onto the fresh one.
    assert_eq!(
        turns,
        [
            ("epoch-1".to_owned(), "sess-a".to_owned(), Some(false)),
            ("epoch-1".to_owned(), "sess-a-1".to_owned(), Some(true))
        ],
        "one claim per turn, the second rebinding the epoch onto the fresh session"
    );
    assert!(w.turns.iter().all(|t| t.1 == "done"), "nothing refused or cancelled: {:?}", w.turns);
}

/// A room's loaded session is wider: one new session is made and the room's conversation moves onto it. Not told the
/// lane's messages: a preface does not follow the room's reading rules.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wider_room_session_is_replaced_once() {
    a_wider_room_session(false).await;
}

/// The same with an engine that closes: the room's session is claimed, then replaced.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wider_room_session_is_replaced_once_under_its_claim() {
    a_wider_room_session(true).await;
}

async fn a_wider_room_session(close: bool) {
    use crate::chat::room_turn::{RoomBasis, room_person_id};
    let rig = Rig::new(&["a"], SWITCHED);
    rig.distinct_sessions("a");
    if close {
        flag(&rig, "can-close");
    }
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
        crate::api::dispatch(&rig.hub, &Caller::Local, "send", json!({"botId": room, "text": text}))
    };

    say("@a QUIET one").await.unwrap();
    rig.until("the first room turn's end", |r| r.ended_claims() == 1 && r.w().procs.is_empty()).await;
    flag(&rig, "wider-load");
    let key = crate::store::lane_key("session", &format!("a#{person}"), &lane);
    say("@a QUIET two").await.unwrap();
    rig.until("the second room turn's end", |r| prompts(r).len() == 2 && r.live_claims() == 0).await;
    *crate::remote::account::TEST_BIN.lock().unwrap() = None;

    let made = sessions_made(&rig);
    let new = format!("sess-a-{}", made - 1);
    assert_eq!(made, 2, "one new session, not two: {:?}", rig.loads("a"));
    assert_eq!(rig.hub.store.kv_get(&key), Some(new.clone()));
    assert_eq!(prompts(&rig).len(), 2, "answered once");
    let last = prompts(&rig).pop().unwrap();
    assert!(!last.contains("the earlier one had more access"), "{last}");
    let w = rig.w();
    let turns: Vec<&str> =
        w.asked.iter().filter(|(m, _)| m == "hostclaim.turn").filter_map(|(_, p)| p["sessionId"].as_str()).collect();
    if close {
        assert_eq!(turns, ["sess-a", "sess-a", new.as_str()], "the old one claimed, then the new");
    } else {
        assert_eq!(turns, ["sess-a", new.as_str()], "one claim per turn");
    }
}

/// A bot that uses tasks runs the user's burst in a thread on a session of its own; New session ends that session too, or the
/// button would leave the agent on the same context (Kai's pemo: every turn of the day on one session).
async fn a_new_session_reaches_the_task_a_message_goes_on_with(rig: Rig) {
    // The turn is over once the task's root says so (the reply alone is a moment before its end).
    let done = |r: &Rig, root: &str| r.hub.store.entry(root).is_some_and(|e| e.data["thread"]["status"] == "done");
    rig.distinct_sessions("a");
    rig.send("a", "first").await;
    let root = rig.first_message("a");
    rig.until("the first reply", |r| r.replied_in("a", &root, "first")).await;
    rig.until("its end", |r| done(r, &root)).await;
    rig.send("a", "second").await;
    rig.until("the second reply", |r| r.replied_in("a", &root, "second")).await;
    assert_eq!(rig.thread_session("a", &root).as_deref(), Some("sess-a"), "the task's thread holds the session");
    rig.until("its end", |r| done(r, &root)).await;
    rig.new_session("a").await;
    rig.until("the task's session dropped", |r| r.thread_session("a", &root).is_none()).await;
    // Still the same task (it was going a moment ago), now on another session.
    rig.send("a", "third").await;
    rig.until("the third reply", |r| r.replied_in("a", &root, "third")).await;
    assert_eq!(rig.thread_session("a", &root).as_deref(), Some("sess-a-1"), "the task starts afresh");
    assert!(rig.loads("a").is_empty(), "the old session was not loaded: {:?}", rig.loads("a"));
    let tasks =
        rig.hub.store.history("a", i64::MAX, 300).unwrap().into_iter().filter(|e| e.data["task"] == true).count();
    assert_eq!(tasks, 1, "one task throughout");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_session_reaches_the_current_task_in_writer_mode() {
    let rig = Rig::new_tasks(&["a"], SWITCHED);
    a_new_session_reaches_the_task_a_message_goes_on_with(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_session_reaches_the_current_task_on_the_files_path() {
    let rig = Rig::new_tasks(&["a"], Mac { file: false, ok: false });
    a_new_session_reaches_the_task_a_message_goes_on_with(rig).await;
}

// MARK: off-turn: any error stops the process (check-in MUST 6)

actor_test! {
    /// An error before the begin (the core stops answering after the first turn, so the revoke epochs can't be read) is not a begin
    /// refusal, and the engine is writing all the same: the process is stopped.
    async fn an_off_turn_that_fails_before_its_begin_stops_the_process(rig) {
        rig.send("a", "WAKE").await;
        rig.until("the first turn", |r| r.w().turns.first().is_some_and(|t| t.1 == "done")).await;
        let pid = rig.w().claims[0].pid.and_then(|p| i32::try_from(p).ok()).unwrap();
        rig.w().down = true;
        rig.until("the process is stopped", |_| {
            // SAFETY: signal 0 only asks whether the group is still there.
            unsafe { libc::killpg(pid, 0) != 0 }
        })
        .await;
    }
}

actor_test! {
    /// An off-turn turn's engine is already writing the session: a sync that finds it moved (here a fork) cannot be dealt with by
    /// loading another session, so the process is stopped (check-in MUST 6, the architect's r2 MUST 2).
    async fn an_off_turn_that_finds_the_thread_forked_stops_the_process(rig) {
        rig.send("a", "first").await;
        rig.until("the first reply", |r| r.replied("a", "first")).await;
        let root = rig.first_message("a");
        rig.send_thread("a", &root, "in thread").await;
        rig.until("the thread's reply", |r| r.replied_in("a", &root, "in thread")).await;
        rig.until("its end", |r| r.w().turns.iter().filter(|t| t.1 == "done").count() == 2).await;
        let pid = rig.w().claims[1].pid.and_then(|p| i32::try_from(p).ok()).unwrap();
        // The thread's next turn wakes the agent by itself half a second after it answers; the fork happens at the wake's redeem.
        let (hooks, hub) = (rig.hooks.clone(), rig.hub.clone());
        let key = crate::store::lane_key("session", "a", &Lane::in_thread("a", &root));
        rig.after("hostclaim.report", move || {
            let fork: Box<dyn FnOnce() + Send> = Box::new(move || hub.store.kv_set(&key, "sess-fork").unwrap());
            hooks.lock().unwrap().push(("hostclaim.redeem", fork));
        });
        rig.send_thread("a", &root, "WAKE").await;
        rig.until("the process is stopped", |_| {
            // SAFETY: signal 0 only asks whether the group is still there.
            unsafe { libc::killpg(pid, 0) != 0 }
        })
        .await;
    }
}

// MARK: parked behind a --direct run: the waits grow

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_parked_behind_a_direct_run_asks_less_and_less_often() {
    let mut rig = Rig::new(&["a"], SWITCHED);
    rig.direct("sess-a");
    rig.send("a", "behind direct").await;
    // The times the core was asked to claim the turn: the first, then one after each wait (2 s, then 4 s, ...).
    let mut at: Vec<Instant> = Vec::new();
    let by = Instant::now() + Duration::from_secs(40);
    while at.len() < 3 {
        assert!(Instant::now() < by, "timed out; asked {} times: {:?}", at.len(), rig.w().log);
        if rig.calls("hostclaim.turn") > at.len() {
            at.push(Instant::now());
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    let (first, second) = (at[1] - at[0], at[2] - at[1]);
    assert!(first >= Duration::from_millis(1800), "the first wait is the slow tick: {first:?}");
    assert!(
        second >= first + Duration::from_secs(1),
        "the second wait is longer, it was reset every time before: {first:?} then {second:?}"
    );
    assert_eq!(rig.calls("hostclaim.enqueue"), 1, "the same turn each time");
    rig.end_direct();
    rig.until("the reply", |r| r.replied("a", "behind direct")).await;
}

// MARK: the end choice, the backoff and the chain (units)

mod units {
    use crate::agent::bot::writer::{Adoption, Rel, adopt_backoff, budget, chain, chain_opened, chain_root};
    use crate::agent::bot::writer_turn::{cancel_reason, end_for, gone_for, process_stopped};
    use crate::agent::bot::writer_wait::lock_backoff;
    use crate::terminal::core_writer::{End, Finished};
    use std::path::Path;
    use std::time::{Duration, Instant};

    /// What a release reports. `OutOfUsage` only for a move to the next account, which `failover` sets after its refusals (the turn
    /// acted, was sent, is hidden, is at MAX_MOVES or AllOut: each returns before it); everything else ends `Done`.
    #[test]
    fn the_end_is_out_of_usage_only_for_a_move_and_every_other_ending_is_done() {
        assert_eq!(end_for(Some(Rel::OutOfUsage), false, false), End::OutOfUsage);
        assert_eq!(end_for(None, false, false), End::Done, "no failover: done");
        assert_eq!(
            end_for(Some(Rel::Abandon), false, false),
            End::Abandoned,
            "only the stop is sent again, never an exit"
        );
        assert_eq!(
            end_for(Some(Rel::Died), false, false),
            End::Done,
            "a failed prompt on a live process is an ordinary end"
        );
        assert_eq!(end_for(Some(Rel::Died), true, false), End::Died, "the process is gone");
        assert_eq!(end_for(Some(Rel::Killed), false, false), End::Killed);
        assert_eq!(end_for(Some(Rel::Left), false, false), End::Left, "a fork leaves the claim, the process lives on");
        assert_eq!(end_for(None, false, true), End::Room, "a room person's turn");
        assert_eq!(end_for(Some(Rel::OutOfUsage), false, true), End::OutOfUsage);
    }

    /// A room turn's process is stopped at its end whether the core took the stop or not, so a lost room stop leaves the actor
    /// no connection or stub to a killed process; any other lost report keeps the process, which serves the next turn.
    #[test]
    fn a_room_turns_process_is_stopped_even_when_its_stop_is_lost() {
        let lost = || Finished::ReportLost("down".into());
        assert!(process_stopped(End::Room, &lost()), "a lost room stop: the group was killed anyway");
        assert!(process_stopped(End::Room, &Finished::RoomEnded { gone: false }));
        assert!(process_stopped(End::Done, &Finished::LockStuck("stuck".into())));
        assert!(!process_stopped(End::Done, &lost()), "a lost done report: the process lives on");
        assert!(!process_stopped(End::Done, &Finished::Reported));
        assert!(!process_stopped(End::Abandoned, &lost()), "an abandon's kill and settle are its own");
    }

    /// A killed process its parent has not reaped yet still runs to `kill(pid, 0)`: for a failed prompt it is gone (the turn ends
    /// `exit`, flake F3), and a process that is still there after the wait ended an ordinary failed turn.
    #[cfg(unix)]
    #[test]
    fn a_failed_prompt_counts_a_killed_unreaped_process_as_gone_and_a_live_one_as_there() {
        use std::process::Command;
        let mut zombie = Command::new("sleep").arg("30").spawn().unwrap();
        let pid = zombie.id();
        // SAFETY: a signal to the child this test started; it is not waited for, so it stays a zombie.
        unsafe { libc::kill(libc::pid_t::try_from(pid).unwrap(), libc::SIGKILL) };
        std::thread::sleep(Duration::from_millis(200));
        assert!(crate::terminal::pid_runs(pid), "the zombie still runs to kill(pid, 0)");
        assert!(gone_for(Some(Rel::Died), pid, ""), "a zombie is gone");
        assert!(!gone_for(Some(Rel::Killed), pid, ""), "the other ends keep the plain check");
        zombie.wait().unwrap();

        let mut live = Command::new("sleep").arg("30").spawn().unwrap();
        let started = Instant::now();
        assert!(!gone_for(Some(Rel::Died), live.id(), ""), "a live process is there");
        assert!(started.elapsed() >= Duration::from_secs(1), "it was waited for before the end was decided");
        live.kill().unwrap();
        live.wait().unwrap();
    }

    /// An end that reports `exit` cancels its turn after, because nothing in the host runs a requeued core turn.
    #[test]
    fn every_end_that_reports_exit_cancels_its_turn() {
        assert!(cancel_reason(End::Killed).is_some());
        assert!(cancel_reason(End::Died).is_some());
        assert!(cancel_reason(End::OutOfUsage).is_some());
        assert!(cancel_reason(End::Left).is_some());
        assert!(cancel_reason(End::Done).is_none());
        assert!(cancel_reason(End::Room).is_none());
    }

    /// The adopt's own record: one at a time, a failure waits a growing time before the next try, a success is final.
    #[test]
    fn an_adopt_is_retried_after_a_failure_with_a_growing_wait_and_never_after_a_success() {
        let t0 = Instant::now();
        let mut a = Adoption::default();
        assert!(a.take(t0), "the first begin asks");
        assert!(!a.take(t0), "not beside one already asked");
        a.settle(false, t0);
        assert!(!a.take(t0 + Duration::from_millis(500)), "a failure waits before the next try");
        assert!(a.take(t0 + Duration::from_secs(1)), "and is tried again after it");
        a.settle(false, t0 + Duration::from_secs(1));
        assert!(!a.take(t0 + Duration::from_millis(2500)), "the second wait is longer");
        assert!(a.take(t0 + Duration::from_secs(3)));
        a.settle(true, t0 + Duration::from_secs(3));
        assert!(!a.take(t0 + Duration::from_secs(3600)), "a success is never asked again");
        let waits: Vec<_> = (0..9).map(|n| adopt_backoff(n).as_secs()).collect();
        assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
        assert_eq!(adopt_backoff(u32::MAX), Duration::from_secs(60), "no overflow");
    }

    #[test]
    fn a_turn_parked_behind_a_direct_run_waits_longer_each_time_up_to_a_cap() {
        let waits: Vec<_> = (0..8).map(|n| lock_backoff(n).as_secs()).collect();
        assert_eq!(waits, [2, 4, 8, 16, 30, 30, 30, 30]);
        assert_eq!(lock_backoff(u32::MAX), Duration::from_secs(30), "no overflow");
    }

    #[test]
    fn a_later_round_follows_the_first_rounds_turn_and_the_first_opens_the_chain() {
        let state = Path::new("kw-chain-test");
        assert_eq!(chain_root(state, "conv-1"), None);
        assert_eq!(
            chain(None, 40),
            ("budget", 40),
            "the first round opens the chain with the conversation's own budget"
        );
        assert_eq!(chain(None, budget()), ("budget", budget()));
        chain_opened(state, "conv-1", 7);
        chain_opened(state, "conv-1", 9);
        assert_eq!(chain_root(state, "conv-1"), Some(7), "the first stays");
        assert_eq!(
            chain(chain_root(state, "conv-1"), 40),
            ("budgetFrom", 7),
            "a later round follows, whatever its budget"
        );
        assert_eq!(chain_root(state, "conv-2"), None, "another conversation opens its own chain");
        assert_eq!(chain_root(Path::new("kw-other"), "conv-1"), None, "another host's state");
    }
}

// MARK: the runner (design 2026-11-16-core-queued-runner): turns the core's schedule tick queued

/// The kith agent the rig made for the bot `a`.
fn agent_a(rig: &Rig) -> String {
    format!("{}.a", rig.dir.file_name().unwrap().to_string_lossy())
}

/// A turn the core fired for `job` of the bot `a` (its kith agent), waiting in the scripted core.
fn fire(rig: &Rig, turn: i64, job: &str, redeemed_before: bool) {
    let agent = agent_a(rig);
    let mut w = rig.w();
    w.turns.push((turn, "queued".into(), None));
    w.fired.push(json!({"turn": turn, "conversation": format!("schedule:{agent}:{job}:claude"), "agent": agent,
                        "engine": "claude", "job": job, "person": "kai", "owner": true, "prompt": format!("run {job}"),
                        "deadline": null, "parkedReason": null, "redeemedBefore": redeemed_before}));
}

/// The runner's pull, as the routines runner calls it after a tick, until `ok`.
async fn pull_until(rig: &Rig, what: &str, ok: impl Fn(&Rig) -> bool) {
    let by = Instant::now() + Duration::from_secs(40);
    while !ok(rig) {
        assert!(Instant::now() < by, "timed out waiting for {what}; the core was asked: {:?}", rig.w().log);
        let hub = rig.hub.clone();
        tokio::task::spawn_blocking(move || hub.routines.pull_due(&hub, crate::store::now_ms(), true)).await.unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

actor_test! {
    /// A fired cron job and a fired routine each run once, by their id, on the core's conversation, and end done. Neither is enqueued
    /// again, each is claimed once, and each result reaches the chat. A cron job of `kith-sched` runs as its own process
    /// (`detached/core_cron.rs`: claimed with no process, `kith-sched run-turn`, its end reported), here a stand-in that ends at
    /// once; a routine runs through its bot's actor.
    async fn a_fired_cron_job_and_a_fired_routine_each_run_once_and_end_done(rig) {
        use std::os::unix::fs::PermissionsExt;
        let kernel = std::env::temp_dir().join(format!("kith-cron-kernel-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(kernel.join("bin")).unwrap();
        std::fs::write(kernel.join("bin/kith-sched"), "#!/bin/sh\ncat >/dev/null\nexit 0\n").unwrap();
        std::fs::set_permissions(kernel.join("bin/kith-sched"), std::fs::Permissions::from_mode(0o755)).unwrap();
        *crate::detached::core_cron::TEST_KERNEL.lock().unwrap() = Some(kernel);
        let saved = rig
            .hub
            .routines
            .save(&rig.hub, "a", &json!({"name": "Digest", "instruction": "digest", "triggers": [{"type": "interval", "seconds": 3600}]}))
            .unwrap();
        let routine = saved["routine"]["id"].as_str().unwrap().to_owned();
        // The job's conversation holds the last fire's session: this fire's own replaces it.
        let job_conversation = format!("schedule:{}:{routine}:claude", agent_a(&rig));
        rig.w().bind(&job_conversation, "s-last-fire");
        fire(&rig, 101, "daily", false);
        fire(&rig, 102, &routine, false);
        pull_until(&rig, "both turns done", |r| r.turn_state(101) == "done" && r.turn_state(102) == "done").await;
        {
        let w = rig.w();
        assert!(w.log.iter().all(|m| m != "hostclaim.enqueue"), "a pulled turn is never enqueued: {:?}", w.log);
        // The routine: claimed once by its id, on a session of its own, through its bot.
        let claims: Vec<&serde_json::Value> =
            w.asked.iter().filter(|(m, p)| m == "hostclaim.turn" && p["turn"] == 102).map(|(_, p)| p).collect();
        assert_eq!(claims.len(), 1, "turn 102 is claimed once: {claims:?}");
        assert_eq!(claims[0]["conversation"], format!("schedule:{}:{routine}:claude", agent_a(&rig)), "on the core's conversation");
        assert_eq!(claims[0]["person"], "kai", "as the turn's person");
        assert_ne!(claims[0]["sessionId"], claims[0]["conversation"], "on a session of its own");
        assert_eq!(claims[0]["rebind"], true, "a pulled schedule rebinds: its fresh session replaces the last fire's");
        assert_eq!(
            w.bound_of(&job_conversation).as_deref(),
            claims[0]["sessionId"].as_str(),
            "the job's conversation follows the fire's session"
        );
        // The cron job: claimed once with no process, on the core's conversation, as the turn's person; no bot actor claim.
        let runs: Vec<&serde_json::Value> = w
            .asked
            .iter()
            .filter(|(m, p)| m == "hostclaim.claim" && p["kind"] == "scheduleRun" && p["turn"] == 101)
            .map(|(_, p)| p)
            .collect();
        assert_eq!(runs.len(), 1, "turn 101 is claimed once: {runs:?}");
        assert_eq!(runs[0]["conversation"], format!("schedule:{}:daily:claude", agent_a(&rig)));
        assert_eq!(runs[0]["person"], "kai");
        assert!(w.asked.iter().all(|(m, p)| !(m == "hostclaim.turn" && p["turn"] == 101)), "not through a bot's actor");
        assert_eq!(w.reports.iter().filter(|(k, _)| k == "done").count(), 2, "{:?}", w.reports);
        }
        assert!(rig.replied("a", "run "), "the routine's result reaches the chat");
        assert!(rig.noticed("a", "Scheduled · Digest"));
        // Pulled again later: nothing is waiting, nothing runs twice.
        let hub = rig.hub.clone();
        tokio::task::spawn_blocking(move || hub.routines.pull_due(&hub, crate::store::now_ms(), true)).await.unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(rig.calls("hostclaim.turn"), 1);
        assert_eq!(rig.calls("hostclaim.claim"), 1);
    }
}

actor_test! {
    /// WK4c (a)/(c): a wake turn the core queued is handed to the bot's actor by its id. The actor begins that turn (one
    /// `hostclaim.turn`, on the wake's conversation, as its person) and enqueues no second turn row for it; the one prompt carries
    /// the notice, and the turn ends done.
    async fn a_wake_turn_handed_by_its_id_is_begun_not_enqueued(rig) {
        use crate::store::{EntryKind, Lane};
        rig.w().turns.push((501, "queued".into(), None));
        let lane = Lane::main("a");
        let entry = rig.hub.add_entry(&lane, EntryKind::Notice, 0, &json!({"text": "two cards answered", "style": "info"})).unwrap();
        let pulled = crate::agent::bot::Pulled { conversation: "acp:a:".into(), person: "kai".into() };
        rig.hub
            .send_cmd("a", Cmd::WakeBatch {
                lane,
                items: vec![(entry.id, "[kith wake run-5] two cards answered".into())],
                by_id: Some((501, pulled)),
            })
            .unwrap();
        pull_until(&rig, "the wake turn done", |r| r.turn_state(501) == "done").await;
        let w = rig.w();
        assert!(w.log.iter().all(|m| m != "hostclaim.enqueue"), "no second turn row: {:?}", w.log);
        let claims: Vec<&serde_json::Value> =
            w.asked.iter().filter(|(m, p)| m == "hostclaim.turn" && p["turn"] == 501).map(|(_, p)| p).collect();
        assert_eq!(claims.len(), 1, "the wake's own turn is begun once: {claims:?}");
        assert_eq!(claims[0]["conversation"], "acp:a:");
        assert_eq!(claims[0]["person"], "kai");
        assert_eq!(claims[0].get("rebind"), None, "a wake sends no rebind: the core binds nothing for it");
    }
}

actor_test! {
    /// A fired turn whose earlier claim was redeemed (a host restart cut it off) is cancelled "interrupted" and never run again.
    async fn a_fired_turn_redeemed_before_a_restart_is_cancelled_not_run(rig) {
        fire(&rig, 201, "daily", true);
        pull_until(&rig, "the cancel", |r| r.turn_state(201) == "cancelled").await;
        {
            let w = rig.w();
            let cancel = &w.asked.iter().find(|(m, _)| m == "hostclaim.cancel").unwrap().1;
            assert_eq!(cancel["reason"], "interrupted: a restart cut this run off");
            assert!(w.log.iter().all(|m| m != "hostclaim.turn"), "never begun: {:?}", w.log);
        }
        assert!(!rig.prompted("a"));
        assert!(rig.noticed("a", "a restart cut this run off"));
    }
}

actor_test! {
    /// The end of a pulled run that moves to the next account (`keep`) is not followed by a cancel: `exit` requeued the same turn and
    /// the actor begins it again by its id. Any other usage move cancels the old turn.
    async fn a_kept_turn_is_not_cancelled_after_its_usage_move(rig) {
        use crate::agent::bot::writer_turn::cancelled;
        use crate::terminal::core_writer::{End, Finished, Running};
        fire(&rig, 401, "daily", false);
        let core = crate::agent::bot::writer_core(&rig.hub).expect("the writer");
        let run = |keep| Running { turn: 401, claim: 1, pid: 1, started: "e1".into(), account: None, again: false, keep };
        let c = core.clone();
        let kept = tokio::task::spawn_blocking(move || cancelled(&c, &run(true), End::OutOfUsage, Finished::Reported)).await.unwrap();
        assert_eq!(kept, Finished::Reported);
        assert_eq!(rig.calls("hostclaim.cancel"), 0, "a kept turn goes on");
        tokio::task::spawn_blocking(move || cancelled(&core, &run(false), End::OutOfUsage, Finished::Reported)).await.unwrap();
        assert_eq!(rig.calls("hostclaim.cancel"), 1, "a move of any other turn cancels it");
    }
}

actor_test! {
    /// Outside Writer mode nothing is pulled: the core's turns run on its claims and nowhere else.
    async fn nothing_is_pulled_outside_writer_mode(rig) {
        rig.w().switched = Some(false);
        fire(&rig, 301, "daily", false);
        let hub = rig.hub.clone();
        tokio::task::spawn_blocking(move || hub.routines.pull_due(&hub, crate::store::now_ms(), true)).await.unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(rig.calls("hostclaim.queued"), 0);
        assert_eq!(rig.turn_state(301), "queued");
    }
}

/// A loaded marker goes only with a session the engine closed since it last loaded it (architect MUST 1 of #1016): close, load the
/// same session again (no sync in between, as `close_reloadable` then the next turn), then a new chat drops it: the marker stays.
/// The `warm_procs` row goes by the same rule (`sync_warm` forgets exactly `unmarks`): a new chat or fork with no close keeps the
/// row, a close then a sync drops it, a close then a reload then a drop keeps it.
#[test]
fn a_marker_goes_only_with_a_session_closed_since_its_last_load() {
    use std::collections::HashSet;
    let set = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<HashSet<String>>();
    let rows = set(&["s"]);
    let mut closed = HashSet::new();
    // Closed, and the sync sees it go: unmarked.
    closed.insert("s".to_owned());
    assert_eq!(super::unmarks(&mut closed.clone(), &rows, &set(&[])), ["s"]);
    // Closed, then loaded again before any sync: no longer closed, and a later drop (a new chat) keeps the marker.
    assert!(super::unmarks(&mut closed, &rows, &set(&["s"])).is_empty());
    assert!(closed.is_empty());
    assert!(super::unmarks(&mut closed, &rows, &set(&[])).is_empty(), "the engine still has it loaded");
    // Never closed (a fork, forget_loaded): kept.
    assert!(super::unmarks(&mut HashSet::new(), &set(&["s", "t"]), &set(&["t"])).is_empty());
}

/// A start that fails on the owner's paths: an invited person or a room reads a fixed line, the owner reads the error.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_start_shows_the_error_to_the_owner_alone() {
    let why = "starting /Users/nobody/.kith/cli/current/bin/kith: Resource temporarily unavailable (os error 35)";
    for person in [None, Some("room-r-1")] {
        let rig = Rig::new_as(&["a"], SWITCHED, person);
        std::fs::write(rig.dir.join("a").join("refuse-start"), why).unwrap();
        rig.send("a", "hi").await;
        rig.until("the notice", |r| r.noticed("a", "Couldn't start the agent")).await;
        let said = rig.texts("a", "notice");
        if person.is_some() {
            let plain = "Couldn't start the agent. Try again in a moment; if it keeps happening, tell the owner.";
            assert!(said.iter().any(|t| t == plain), "{said:?}");
            assert!(!said.iter().any(|t| t.contains("/Users") || t.contains("os error")), "{said:?}");
        } else {
            assert!(said.iter().any(|t| t.contains(why)), "{said:?}");
        }
    }
}

/// A turn the agent fails: an invited person or a room reads a fixed line, the owner reads the error.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_turn_shows_the_error_to_the_owner_alone() {
    for person in [None, Some("room-r-1")] {
        let rig = Rig::new_as(&["a"], SWITCHED, person);
        rig.send("a", "FAIL").await;
        rig.until("the notice", |r| !r.texts("a", "notice").is_empty()).await;
        let said = rig.texts("a", "notice");
        if person.is_some() {
            let plain = "The agent couldn't finish. Try again in a moment; if it keeps happening, tell the owner.";
            assert!(said.iter().any(|t| t == plain), "{said:?}");
            assert!(!said.iter().any(|t| t.contains("/Users") || t.contains("boom")), "{said:?}");
        } else {
            assert!(said.iter().any(|t| t.starts_with("The agent failed: ") && t.contains("/Users")), "{said:?}");
        }
    }
}

/// No account left: the core's text names accounts, so an invited person or a room reads a fixed line.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_person_with_no_account_left_reads_no_account() {
    let rig = Rig::new_as(&["a"], SWITCHED, Some("room-r-1"));
    rig.w().exhausted = true;
    rig.send("a", "nothing").await;
    rig.until("the text", |r| r.noticed("a", "out of usage")).await;
    assert_eq!(rig.texts("a", "notice"), ["The agent is out of usage. Try again later."]);
}

// MARK: a wider session found before its claim, and the claim kept over a replacement

/// The sessions the fixture was asked to close.
fn closed(rig: &Rig) -> Vec<String> {
    let text = std::fs::read_to_string(rig.dir.join("a/closes.jsonl")).unwrap_or_default();
    text.lines().filter_map(|l| serde_json::from_str::<String>(l).ok()).collect()
}

fn parked(rig: &Rig) -> bool {
    rig.w().turns.iter().any(|t| t.1 == "parked")
}

/// The state of each claim on `conv`, oldest first.
fn claim_states(rig: &Rig, conv: &str) -> Vec<String> {
    rig.w().claims.iter().filter(|c| c.conv == conv).map(|c| c.state.clone()).collect()
}

/// A chat whose process is gone (`restart`: its actor too, as after a host restart; else the process alone, as after an
/// idle stop) and whose stored session loads wider while a terminal
/// holds it (`wider`; false is the control): the send waits with nothing of that session loaded, and goes out once, on
/// one session, when the terminal lets go.
async fn a_send_waits_for_the_terminal(person: Option<&str>, thread: bool, restart: bool, wider: bool) {
    let case = format!("person {person:?}, thread {thread}, restart {restart}, wider {wider}");
    let rig = Rig::new_as(&["a"], SWITCHED, person);
    flag(&rig, "can-close");
    // A main chat's actor lives as long as the host, so only a thread's is retired as a restart would.
    let restart = restart && thread;
    if restart {
        rig.hub.store.kv_set("host.retire_after_ms", "200").unwrap();
    }
    let root = if thread {
        Some(a_thread_to_reload(&rig).await)
    } else {
        rig.distinct_sessions("a");
        rig.send("a", "first").await;
        rig.until("its end", |r| r.turn_state(1) == "done").await;
        None
    };
    let session = |r: &Rig| match &root {
        Some(root) => r.thread_session("a", root),
        None => r.chat_session("a"),
    };
    let old = session(&rig).unwrap();
    let lane = root.as_ref().map_or_else(|| Lane::main("a"), |root| Lane::in_thread("a", root));
    let key = super::super::actor_key("a", &lane);
    drop_process(&rig).await;
    if restart {
        rig.until("the actor retires", |r| !r.hub.has_actor(&key)).await;
        rig.hub.store.kv_set("host.retire_after_ms", "600000").unwrap();
    }
    if wider {
        flag(&rig, "wider-load");
    }
    rig.seed(&old, "external", None);
    let (made, asked, before) = (sessions_made(&rig), prompts(&rig).len(), closed(&rig).len());
    match &root {
        Some(root) => rig.send_thread("a", root, "go on").await,
        None => rig.send("a", "go on").await,
    }
    rig.until("the park", parked).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(prompts(&rig).len(), asked, "{case}: nothing prompted");
    assert_eq!(session(&rig).as_deref(), Some(old.as_str()), "{case}: the chat stays on it");
    assert_eq!(sessions_made(&rig), made, "{case}: no other session");
    assert!(!a_lock_is_held(&rig), "{case}: nothing runs it");
    let loads = rig.loads("a").iter().filter(|s| **s == old).count();
    let closes = closed(&rig)[before..].iter().filter(|s| **s == old).count();
    // Every load while it waited was closed again; the control keeps its one loaded.
    assert_eq!(closes, if wider { loads } else { 0 }, "{case}: loads {loads}");
    assert!(!wider || closes > 0, "{case}");
    rig.end_seeded();
    let reply = |r: &Rig| match &root {
        Some(root) => r.replied_in("a", root, "go on"),
        None => r.replied("a", "go on"),
    };
    rig.until("the reply", reply).await;
    rig.until("its end", |r| r.live_claims() == 0).await;
    assert_eq!(prompts(&rig).len(), asked + 1, "{case}: once");
    assert_eq!(sessions_made(&rig), made + usize::from(wider), "{case}");
    assert_eq!(session(&rig) == Some(old), !wider, "{case}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_send_to_a_wider_main_chat_a_terminal_holds_waits_for_it() {
    a_send_waits_for_the_terminal(None, false, false, true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_send_to_a_wider_thread_a_terminal_holds_waits_for_it() {
    for restart in [true, false] {
        a_send_waits_for_the_terminal(None, true, restart, true).await;
    }
}

/// A guest's session is in no list a terminal resumes from, but its id can still be claimed as it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_guests_send_to_a_wider_session_a_terminal_holds_waits_for_it() {
    for (thread, restart) in [(false, false), (true, true), (true, false)] {
        a_send_waits_for_the_terminal(Some("u-1"), thread, restart, true).await;
    }
}

/// The control: the same without the wider load.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_send_to_a_thread_a_terminal_holds_waits_for_it() {
    a_send_waits_for_the_terminal(None, true, false, false).await;
}

/// A replacement under the claim holds the old session's claim until the new one is stored, then claims the new one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_old_sessions_claim_is_kept_until_the_new_one_is_stored() {
    let rig = test_rig();
    flag(&rig, "can-close");
    let root = a_thread_to_reload(&rig).await;
    let old = rig.thread_session("a", &root).unwrap();
    let made = sessions_made(&rig);
    flag(&rig, "hold-new");
    moves_under_the_claim(&rig, &root, turns_wider(&rig, "", "default"));
    rig.send_thread("a", &root, "go on").await;
    rig.until("the new session asked for", |r| r.dir.join("a/new-held").exists()).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(claim_states(&rig, &old).last().map(String::as_str), Some("running"));
    let (hub, at_release) = (rig.hub.clone(), Arc::new(Mutex::new(None)));
    let (said, lane_root) = (at_release.clone(), root.clone());
    rig.after("hostclaim.report", move || {
        let key = crate::store::lane_key("session", "a", &Lane::in_thread("a", &lane_root));
        *said.lock().unwrap() = hub.store.kv_get(&key);
    });
    std::fs::remove_file(rig.dir.join("a/hold-new")).unwrap();
    rig.until("the reply", |r| r.replied_in("a", &root, "go on")).await;
    rig.until("its end", |r| r.live_claims() == 0).await;
    let new = format!("sess-a-{made}");
    assert_eq!(at_release.lock().unwrap().as_deref(), Some(new.as_str()), "stored before the claim is given up");
    assert!(!claim_states(&rig, &new).is_empty(), "claimed under its own name before the prompt");
}

/// The new session is stored and another start takes it before this one claims it: the turn waits, and still counts
/// its one replacement.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_that_takes_the_new_session_first_makes_the_turn_wait() {
    let rig = test_rig();
    flag(&rig, "can-close");
    let root = a_thread_to_reload(&rig).await;
    let asked = prompts(&rig).len();
    let made = parks_after_the_replacement(&rig, &root);
    rig.send_thread("a", &root, "go on").await;
    rig.until("the park", parked).await;
    assert_eq!(prompts(&rig).len(), asked);
    // Whoever took it wrote it: the resumed start loads it.
    std::fs::write(rig.dir.join("a").join(format!("transcript-sess-a-{made}")), "").unwrap();
    say_mode(&rig, "wider-load", "default");
    rig.end_seeded();
    rig.until("the reply", |r| r.replied_in("a", &root, "go on")).await;
    rig.until("its end", |r| r.live_claims() == 0).await;
    assert_eq!(sessions_made(&rig), made + 1);
    assert_eq!(prompts(&rig).len(), asked + 1);
}

/// Whatever ends a replacement that keeps the claim gives the claim up, and the next message gets a reply.
async fn a_kept_claim_is_given_up(how: &str, person: Option<&str>) {
    let rig = Rig::new_as(&["a"], SWITCHED, person);
    flag(&rig, "can-close");
    let root = a_thread_to_reload(&rig).await;
    let old = rig.thread_session("a", &root).unwrap();
    let asked = prompts(&rig).len();
    let new = match how {
        "new-fails" => {
            flag(&rig, "fail-new");
            "default"
        }
        "still-wider" => "",
        _ => {
            flag(&rig, "hold-new");
            "default"
        }
    };
    moves_under_the_claim(&rig, &root, turns_wider(&rig, "", new));
    rig.send_thread("a", &root, "go on").await;
    if how == "stop" {
        rig.until("the new session asked for", |r| r.dir.join("a/new-held").exists()).await;
        let which = json!({"botId": "a", "threadId": root});
        crate::api::dispatch(&rig.hub, &Caller::Local, "stop", which).await.unwrap();
        std::fs::remove_file(rig.dir.join("a/hold-new")).unwrap();
    }
    let ended = match how {
        "new-fails" => "no session today",
        "still-wider" => "the request was not run",
        _ => "so it was dropped",
    };
    rig.until("the start's end", |r| thread_says(r, &root, ended)).await;
    rig.until("every claim given up", |r| {
        r.live_claims() == 0 && r.hub.runtime("a").status != crate::hub::BotStatus::Working
    })
    .await;
    assert_eq!(prompts(&rig).len(), asked, "{how}: nothing prompted");
    assert!(!a_lock_is_held(&rig), "{how}");
    let _ = std::fs::remove_file(rig.dir.join("a/wider-load"));
    let _ = std::fs::remove_file(rig.dir.join("a/wider-new"));
    rig.send_thread("a", &root, "again").await;
    rig.until("the reply", |r| r.replied_in("a", &root, "again")).await;
    rig.until("its end", |r| r.live_claims() == 0).await;
    assert!(
        claim_states(&rig, &old).iter().all(|s| s == "ended" || s == "released"),
        "{how}: {:?}",
        claim_states(&rig, &old)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_session_that_fails_gives_the_kept_claim_up() {
    a_kept_claim_is_given_up("new-fails", None).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_during_the_new_session_gives_the_kept_claim_up() {
    a_kept_claim_is_given_up("stop", None).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_guests_still_wider_new_session_gives_the_kept_claim_up() {
    a_kept_claim_is_given_up("still-wider", Some("u-1")).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_owners_still_wider_new_session_gives_the_kept_claim_up() {
    a_kept_claim_is_given_up("still-wider", None).await;
}

/// A close that fails: the claim is given up before the process is stopped and another starts.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_close_that_fails_stops_the_process_and_gives_the_claim_up() {
    let rig = test_rig();
    flag(&rig, "can-close");
    flag(&rig, "fail-close");
    let root = a_thread_to_reload(&rig).await;
    let old = rig.thread_session("a", &root).unwrap();
    let made = sessions_made(&rig);
    flag(&rig, "hold-new");
    moves_under_the_claim(&rig, &root, turns_wider(&rig, "", "default"));
    rig.send_thread("a", &root, "go on").await;
    rig.until("the new session asked for", |r| r.dir.join("a/new-held").exists()).await;
    assert!(!claim_states(&rig, &old).iter().any(|s| s == "running"), "{:?}", claim_states(&rig, &old));
    std::fs::remove_file(rig.dir.join("a/hold-new")).unwrap();
    rig.until("the reply", |r| r.replied_in("a", &root, "go on")).await;
    rig.until("its end", |r| r.live_claims() == 0).await;
    assert_eq!(sessions_made(&rig), made + 1);
}

/// A queued run whose session is replaced keeps its turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_queued_turn_replaced_with_close_keeps_its_id() {
    let rig = test_rig();
    flag(&rig, "can-close");
    a_wake_about_to_be_replaced(&rig).await;
    let asked = prompts(&rig).len();
    wake(&rig, 501);
    pull_until(&rig, "the run's end", |r| r.turn_state(501) == "done").await;
    rig.until("its end", |r| r.live_claims() == 0).await;
    assert_eq!(prompts(&rig).len(), asked + 1);
    let on: Vec<String> = claims_of(&rig.w(), 501).into_iter().map(|c| c.1).collect();
    assert!(on.len() >= 2 && on.first() != on.last(), "the same turn claimed the old session, then the new: {on:?}");
}

// MARK: a stopped start, a restart, then a new message
// A start is stopped, the host restarts, and then a new message comes. No message is left running across the
// restart, so this says nothing of what becomes of one that is.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Main,
    Thread,
    Room,
    Scheduled,
}

/// What was done to which session, in order.
fn events(rig: &Rig) -> Vec<String> {
    let text = std::fs::read_to_string(rig.dir.join("a/events.jsonl")).unwrap_or_default();
    text.lines().filter_map(|l| serde_json::from_str::<String>(l).ok()).collect()
}

/// A host that goes and a new one on the same store: nothing an actor held in memory is left. The old one's runtime
/// is dropped by the caller.
fn start_a_new_host(rig: &mut Rig) {
    let store = Store::open(&rig.dir.join("test.db")).unwrap();
    let identity = crate::remote::identity::Identity::load_or_create(&rig.dir).unwrap();
    let hub = Hub::new(store, "writer-test".into(), identity, "test-token".into(), 19223);
    hub.terminal.set_env(crate::terminal::Env { state: folders(&rig.dir).state, sessions: None });
    hub.start().unwrap();
    rig.hub = hub;
}

fn a_hosts_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().unwrap()
}

/// `restarts` times over: a turn finds its session wider, the new one is stored, another writer has it first, the
/// parked start is stopped, and a new host takes over before it was ever claimed. Then the next message is answered,
/// once, by a session the core was asked for, that is told of the chat as after any replacement; what was left behind
/// never got a prompt.
fn settles_after_a_stopped_start(place: Place, restarts: usize) {
    let case = format!("{place:?}, {restarts} restarts");
    let mut host = a_hosts_runtime();
    let (mut rig, group, root) = host.block_on(async {
        let rig = test_rig();
        flag(&rig, "can-close");
        rig.distinct_sessions("a");
        let auth = rig.dir.join("kith-auth");
        std::fs::write(&auth, "#!/bin/sh\necho '{\"allowed\": true, \"owner\": false}'\n").unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&auth, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let mut group = None;
        let mut root = None;
        match place {
            Place::Main | Place::Scheduled => {
                rig.send("a", "the blue door").await;
                rig.until("its end", |r| r.turn_state(1) == "done").await;
            }
            Place::Thread => root = Some(a_thread_to_reload(&rig).await),
            Place::Room => {
                rig.hub.store.kv_set(crate::chat::room_people::FLAG, "on").unwrap();
                *crate::remote::account::TEST_BIN.lock().unwrap() = Some(auth.clone());
                let cfg: BotConfig =
                    serde_json::from_value(json!({"id": "", "kind": "group", "name": "Crew", "members": ["a"]}))
                        .unwrap();
                let id = rig.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().to_owned();
                let joined = json!({"notice": "personJoined", "style": "info", "text": "personJoined"});
                rig.hub.store.join_room_person(&id, "ann", &joined).unwrap().unwrap();
                let say = json!({"botId": id, "text": "@a QUIET the blue door"});
                crate::api::dispatch(&rig.hub, &Caller::Local, "send", say).await.unwrap();
                rig.until("the first room turn's end", |r| r.ended_claims() == 1 && r.w().procs.is_empty()).await;
                group = Some(id);
            }
        }
        (rig, group, root)
    });
    let mut turn = 500;
    let mut say = |rig: &Rig, text: &str| {
        turn += 1;
        let (hub, text) = (rig.hub.clone(), text.to_owned());
        if place == Place::Scheduled {
            wake(rig, turn);
        } else {
            let send = match (&root, &group) {
                (Some(root), _) => json!({"botId": "a", "text": text, "threadId": root}),
                (_, Some(id)) => json!({"botId": id, "text": format!("@a QUIET {text}")}),
                _ => json!({"botId": "a", "text": text}),
            };
            tokio::task::block_in_place(|| {
                tokio::runtime::Handle::current()
                    .block_on(crate::api::dispatch(&hub, &Caller::Local, "send", send))
                    .unwrap();
            });
        }
        turn
    };
    host.block_on(async {
        drop_process(&rig).await;
        flag(&rig, "wider-load");
    });
    let mut left = Vec::new();
    for restart in 0..restarts {
        host.block_on(async {
            let made = sessions_made(&rig);
            // A room's restart first makes one in place of the unloadable one, then finds which session the room is on.
            let taken = format!("sess-a-{}", made + usize::from(place == Place::Room && restart > 0));
            // The other writer takes what is claimed next: by its session's name, or a room's or a lane's conversation, once
            // the old session's claim is given up.
            let conversation = match place {
                Place::Room => Some("epoch-1"),
                Place::Scheduled => Some("acp:a:"),
                _ => None,
            };
            match conversation {
                Some(conversation) => {
                    let world = rig.world.clone();
                    rig.after("hostclaim.report", move || {
                        seeded(&mut world.lock().unwrap(), conversation, "external", None);
                    });
                }
                None => rig.seed(&taken, "external", None),
            }
            say(&rig, "lost with the host");
            if place == Place::Scheduled {
                pull_until(&rig, "the park", parked).await;
            } else {
                rig.until("the park", parked).await;
            }
            let stop = match (&root, &group) {
                (Some(root), _) => json!({"botId": "a", "threadId": root}),
                (_, Some(id)) => json!({"botId": id}),
                _ => json!({"botId": "a"}),
            };
            crate::api::dispatch(&rig.hub, &Caller::Local, "stop", stop).await.unwrap();
            rig.until("the start gone", |r| !parked(r)).await;
            rig.end_seeded();
            drop_process(&rig).await;
            left.push(taken);
        });
        host.shutdown_background();
        host = a_hosts_runtime();
        host.block_on(async { start_a_new_host(&mut rig) });
    }
    host.block_on(async {
        let (made, before) = (sessions_made(&rig), events(&rig).len());
        let last = say(&rig, "go on");
        let answered = |r: &Rig| events(r)[before..].iter().any(|e| e.starts_with("prompt "));
        if place == Place::Scheduled {
            pull_until(&rig, "the answer", |r| r.turn_state(last) == "done").await;
        } else {
            rig.until("the answer", answered).await;
        }
        rig.until("its end", |r| r.live_claims() == 0).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        let after = events(&rig)[before..].to_vec();
        let all = events(&rig);
        let prompted: Vec<&str> = all.iter().filter_map(|e| e.strip_prefix("prompt ")).collect();
        let final_prompts: Vec<&str> = after.iter().filter_map(|e| e.strip_prefix("prompt ")).collect();
        assert_eq!(final_prompts.len(), 1, "{case}: answered once: {after:?}");
        let answers = final_prompts[0];
        // Never prompted: what each death left, and what a restart made and then dropped.
        let unused: Vec<String> = all
            .iter()
            .filter_map(|e| e.strip_prefix("new "))
            .filter(|s| !prompted.contains(s))
            .map(str::to_owned)
            .collect();
        for gone in &left {
            assert!(!prompted.contains(&gone.as_str()), "{case}: {gone} was prompted: {all:?}");
        }
        // The old one, too wide, got nothing after it was found so.
        let asked: Vec<String> = rig
            .w()
            .asked
            .iter()
            .filter(|(m, _)| m == "hostclaim.turn")
            .filter_map(|(_, p)| p["sessionId"].as_str().map(str::to_owned))
            .collect();
        assert_eq!(asked.last().map(String::as_str), Some(answers), "{case}: prompted under its own claim: {asked:?}");
        // Every session loaded since the last message that is not the one answering was closed before the prompt.
        let at = after.iter().position(|e| e.starts_with("prompt ")).unwrap();
        for (i, e) in after[..at].iter().enumerate() {
            let Some(sid) = e.strip_prefix("load ").filter(|s| *s != answers) else { continue };
            let closed = after[i..at].iter().any(|e| e == &format!("close {sid}"));
            let failed = !prompted.contains(&sid);
            assert!(closed || failed, "{case}: {sid} still loaded at the prompt: {after:?}");
        }
        let told = prompts(&rig).pop().unwrap();
        let preface = told.contains("the earlier one had more access than the agent has now");
        // A preface does not follow a room's reading rules, so a room is told by its own turn's text, as after any
        // replacement.
        assert_eq!(preface, place != Place::Room, "{case}: {told}");
        assert_eq!(sessions_made(&rig) - made, if place == Place::Room { 2 } else { 1 }, "{case}");
        assert_eq!(unused.len(), restarts * if place == Place::Room { 2 } else { 1 }, "{case}: {unused:?}");
        *crate::remote::account::TEST_BIN.lock().unwrap() = None;
    });
}

#[test]
fn a_main_chat_answers_the_message_after_a_stopped_start_and_a_restart() {
    settles_after_a_stopped_start(Place::Main, 1);
}

#[test]
fn a_thread_answers_the_message_after_a_stopped_start_and_a_restart() {
    settles_after_a_stopped_start(Place::Thread, 1);
}

#[test]
fn a_scheduled_run_answers_the_message_after_a_stopped_start_and_a_restart() {
    settles_after_a_stopped_start(Place::Scheduled, 1);
}

#[test]
fn a_room_answers_the_message_after_a_stopped_start_and_a_restart() {
    settles_after_a_stopped_start(Place::Room, 1);
}

#[test]
fn a_room_answers_the_message_after_two_stopped_starts_and_restarts() {
    settles_after_a_stopped_start(Place::Room, 2);
}

// MARK: a restart cuts a turn off, and the session it was in can't go on

/// The host goes: its runtime first, so that nothing of it writes again, then its agent processes. Its claims end.
fn host_dies(host: tokio::runtime::Runtime, rig: &Rig) {
    host.shutdown_background();
    std::thread::sleep(Duration::from_millis(300));
    for pid in rig.w().procs.clone() {
        kill_group(i32::try_from(pid).unwrap());
    }
    let mut w = rig.w();
    w.procs.clear();
    for claim in &mut w.claims {
        claim.state = "ended".into();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CutIn {
    Main,
    Thread,
    Wake,
    Room,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cut {
    /// The message is being answered, and the session loads wider after the restart.
    Answering,
    /// The message found its session wider, and the host goes before the new one is claimed.
    BeforeClaim,
    /// `Answering`, then a second death while the resume is at `BeforeClaim`.
    Twice,
}

const PLAIN_DROP: &str = "This chat's session ran in bypassPermissions, which allows more than a has now (default), \
                          so it was dropped.";
const UNFINISHED: &str = "Kith restarted before a finished your last message, and this chat had to start a new \
                          session. Check what was already done, then send it again as a new message if you still need \
                          it.";
const UNSTARTED: &str = "Kith restarted before a started on your last message, and this chat had to start a new \
                         session. Send it again as a new message if you still need it.";
const FOLLOW_UP_UNFINISHED: &str = "Kith restarted before a finished a follow-up in this chat, and the chat had to \
                                    start a new session. Check what was already done, then ask for it again if you \
                                    still need it.";
const FOLLOW_UP_UNSTARTED: &str = "Kith restarted before a started a follow-up in this chat, and the chat had to \
                                   start a new session. Ask for it again if you still need it.";

/// The notices in the chat, or in its thread under `root`, oldest first. A wake's own entry is not one.
fn said(rig: &Rig, chat: &str, root: Option<&str>) -> Vec<String> {
    let rows = match root {
        Some(root) => rig.hub.store.thread(chat, root, 300),
        None => rig.hub.store.history(chat, i64::MAX, 300),
    };
    rows.unwrap()
        .iter()
        .filter(|e| e.kind == "notice")
        .filter_map(|e| e.data["text"].as_str().map(str::to_owned))
        .filter(|t| !t.starts_with("wake "))
        .collect()
}

fn wake_saying(rig: &Rig, turn: i64, text: &str) {
    use crate::store::{EntryKind, Lane};
    rig.w().turns.push((turn, "queued".into(), None));
    let lane = Lane::main("a");
    let data = json!({"text": format!("wake {turn}"), "style": "info"});
    let entry = rig.hub.add_entry(&lane, EntryKind::Notice, 0, &data).unwrap();
    let pulled = crate::agent::bot::Pulled { conversation: "acp:a:".into(), person: "kai".into() };
    let items = vec![(entry.id, format!("[kith wake run-5] {text}"))];
    rig.hub.send_cmd("a", Cmd::WakeBatch { lane, items, by_id: Some((turn, pulled)) }).unwrap();
}

/// Whether the host has saved that the engine has a running turn's prompt (`sendrec`): a death from here on resumes it.
fn received(rig: &Rig) -> bool {
    let store = &rig.hub.store;
    store.kv_prefix("sendrec.turn.").iter().any(|k| store.kv_get(k).is_some_and(|v| v.contains("\"received\"")))
}

/// The host dies under a message in `place`, is started again, and the cut-off turn's session has to be a new one. One
/// notice of it, in the lane the message was in, saying `told`; the message is not sent again; nothing more after
/// another restart; and in a chat with a preface the next message carries it over.
fn a_cut_off_message_is_told_once(place: CutIn, cut: Cut, told: &str) {
    let case = format!("{place:?}, {cut:?}");
    let mut host = a_hosts_runtime();
    let auth = std::env::temp_dir().join(format!("kith-auth-{}", uuid::Uuid::new_v4()));
    let (died_tx, died_rx) = std::sync::mpsc::channel::<()>();
    let die_at_the_claim = move || {
        died_tx.send(()).unwrap();
        loop {
            std::thread::sleep(Duration::from_secs(3600));
        }
    };
    let second = die_at_the_claim.clone();
    let (mut rig, chat, root, before) = host.block_on(async {
        let rig = test_rig();
        flag(&rig, "can-close");
        rig.distinct_sessions("a");
        let mut chat = "a".to_owned();
        let mut root = None;
        match place {
            CutIn::Room => {
                std::fs::write(&auth, "#!/bin/sh\necho '{\"allowed\": true, \"owner\": false}'\n").unwrap();
                {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(&auth, std::fs::Permissions::from_mode(0o755)).unwrap();
                }
                rig.hub.store.kv_set(crate::chat::room_people::FLAG, "on").unwrap();
                *crate::remote::account::TEST_BIN.lock().unwrap() = Some(auth.clone());
                let cfg: BotConfig =
                    serde_json::from_value(json!({"id": "", "kind": "group", "name": "Crew", "members": ["a"]}))
                        .unwrap();
                rig.hub.create_bot(cfg).unwrap()["id"].as_str().unwrap().clone_into(&mut chat);
                let joined = json!({"notice": "personJoined", "style": "info", "text": "personJoined"});
                rig.hub.store.join_room_person(&chat, "ann", &joined).unwrap().unwrap();
                let say = json!({"botId": chat, "text": "@a QUIET the blue door"});
                crate::api::dispatch(&rig.hub, &Caller::Local, "send", say).await.unwrap();
                rig.until("the first room turn's end", |r| r.ended_claims() == 1 && r.w().procs.is_empty()).await;
            }
            CutIn::Thread => root = Some(a_thread_to_reload(&rig).await),
            CutIn::Main | CutIn::Wake => {
                rig.send("a", "the blue door").await;
                rig.until("its end", |r| r.turn_state(1) == "done").await;
                rig.until("its claim's end", |r| r.live_claims() == 0).await;
            }
        }
        let before = said(&rig, &chat, root.as_deref());
        match cut {
            Cut::BeforeClaim => {
                drop_process(&rig).await;
                flag(&rig, "wider-load");
                rig.after("hostclaim.report", die_at_the_claim);
            }
            Cut::Answering | Cut::Twice => flag(&rig, "hang-once"),
        }
        let asked = events(&rig).len();
        let mut send = json!({"botId": chat, "text": "cut off here"});
        if let Some(root) = &root {
            send["threadId"] = json!(root);
        }
        if place == CutIn::Wake {
            wake_saying(&rig, 501, "cut off here");
        } else {
            if place == CutIn::Room {
                send["text"] = json!("@a QUIET cut off here");
            }
            crate::api::dispatch(&rig.hub, &Caller::Local, "send", send).await.unwrap();
        }
        let by = Instant::now() + Duration::from_secs(30);
        loop {
            let there = match cut {
                Cut::BeforeClaim => died_rx.try_recv().is_ok(),
                _ => events(&rig)[asked..].iter().any(|e| e.starts_with("prompt ")) && received(&rig),
            };
            if there {
                break;
            }
            assert!(Instant::now() < by, "{case}: never got to the death");
            if place == CutIn::Wake {
                let hub = rig.hub.clone();
                tokio::task::spawn_blocking(move || hub.routines.pull_due(&hub, crate::store::now_ms(), true));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        (rig, chat, root, before)
    });
    host_dies(host, &rig);
    // A person's message cut off under a host that kept no send record, as at the first start after an update. With the record
    // the message says it on itself (`send_record_tests`).
    if matches!(place, CutIn::Main | CutIn::Thread) {
        for key in rig.hub.store.kv_prefix("sendrec.") {
            rig.hub.store.kv_delete(&key).unwrap();
        }
    }
    flag(&rig, "wider-load");
    if cut == Cut::Twice {
        rig.after("hostclaim.report", second);
        host = a_hosts_runtime();
        host.block_on(async {
            start_a_new_host(&mut rig);
            let by = Instant::now() + Duration::from_secs(30);
            while died_rx.try_recv().is_err() {
                assert!(Instant::now() < by, "{case}: the resume never got to the claim");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        });
        host_dies(host, &rig);
    }
    let prompted = prompts(&rig).len();
    host = a_hosts_runtime();
    let new = |rig: &Rig| said(rig, &chat, root.as_deref())[before.len()..].to_vec();
    host.block_on(async {
        start_a_new_host(&mut rig);
        rig.until("the notice", |r| new(r).iter().any(|t| t == told)).await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(new(&rig), [told], "{case}");
    });
    // A room's message is run again by the room; nothing else is.
    let again = usize::from(place == CutIn::Room);
    assert_eq!(prompts(&rig).len(), prompted + again, "{case}: not sent again");
    host_dies(host, &rig);
    host = a_hosts_runtime();
    host.block_on(async {
        start_a_new_host(&mut rig);
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert_eq!(new(&rig), [told], "{case}: after another restart");
        if matches!(place, CutIn::Main | CutIn::Thread) {
            let _ = std::fs::remove_file(rig.dir.join("a/wider-load"));
            let asked = prompts(&rig).len();
            let mut send = json!({"botId": chat, "text": "go on"});
            if let Some(root) = &root {
                send["threadId"] = json!(root);
            }
            crate::api::dispatch(&rig.hub, &Caller::Local, "send", send).await.unwrap();
            rig.until("the answer", |r| prompts(r).len() == asked + 1).await;
            rig.until("its end", |r| r.live_claims() == 0).await;
            let last = prompts(&rig).pop().unwrap();
            assert!(last.contains("cut off here"), "{case}: carried over: {last}");
            assert_eq!(new(&rig), [told], "{case}: the next message");
        }
    });
    *crate::remote::account::TEST_BIN.lock().unwrap() = None;
}

#[test]
fn a_message_being_answered_in_a_main_chat_is_told_once_after_a_restart() {
    a_cut_off_message_is_told_once(CutIn::Main, Cut::Answering, UNFINISHED);
}

#[test]
fn a_message_being_answered_in_a_thread_is_told_once_after_a_restart() {
    a_cut_off_message_is_told_once(CutIn::Thread, Cut::Answering, UNFINISHED);
}

#[test]
fn a_follow_up_being_answered_is_told_once_after_a_restart() {
    a_cut_off_message_is_told_once(CutIn::Wake, Cut::Answering, FOLLOW_UP_UNFINISHED);
}

#[test]
fn a_main_chat_message_not_yet_started_is_told_once_after_a_restart() {
    a_cut_off_message_is_told_once(CutIn::Main, Cut::BeforeClaim, UNSTARTED);
}

#[test]
fn a_thread_message_not_yet_started_is_told_once_after_a_restart() {
    a_cut_off_message_is_told_once(CutIn::Thread, Cut::BeforeClaim, UNSTARTED);
}

#[test]
fn a_follow_up_not_yet_started_is_told_once_after_a_restart() {
    a_cut_off_message_is_told_once(CutIn::Wake, Cut::BeforeClaim, FOLLOW_UP_UNSTARTED);
}

#[test]
fn a_message_started_before_two_deaths_is_told_once_after_a_restart() {
    a_cut_off_message_is_told_once(CutIn::Main, Cut::Twice, UNFINISHED);
}

#[test]
fn a_room_message_that_is_run_again_is_told_once_after_a_restart() {
    a_cut_off_message_is_told_once(CutIn::Room, Cut::BeforeClaim, PLAIN_DROP);
}

/// A main chat whose saved session is gone keeps the notice it had, also with a `moved-off` key that another account's
/// session left behind.
#[test]
fn a_lost_session_keeps_its_own_notice_beside_a_lingering_key() {
    // Another account's replacement, and another session of this one.
    for left in ["claude:backup\t*", "\ta-session-that-was-replaced"] {
        a_lost_session_beside(left);
    }
}

fn a_lost_session_beside(left: &str) {
    let mut host = a_hosts_runtime();
    let (mut rig, before) = host.block_on(async {
        let rig = test_rig();
        rig.distinct_sessions("a");
        rig.send("a", "the blue door").await;
        rig.until("its end", |r| r.turn_state(1) == "done").await;
        let before = said(&rig, "a", None);
        flag(&rig, "hang-once");
        let asked = prompts(&rig).len();
        crate::api::dispatch(&rig.hub, &Caller::Local, "send", json!({"botId": "a", "text": "cut off here"}))
            .await
            .unwrap();
        rig.until("the sign", |r| prompts(r).len() > asked && received(r)).await;
        (rig, before)
    });
    host_dies(host, &rig);
    for file in std::fs::read_dir(rig.dir.join("a")).unwrap().flatten() {
        if file.file_name().to_string_lossy().starts_with("transcript-") {
            std::fs::remove_file(file.path()).unwrap();
        }
    }
    let key = crate::store::lane_key("moved-off", "a", &Lane::main("a"));
    rig.hub.store.kv_set(&key, left).unwrap();
    host = a_hosts_runtime();
    host.block_on(async {
        start_a_new_host(&mut rig);
        rig.until("the notice", |r| said(r, "a", None).len() > before.len()).await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(
            said(&rig, "a", None)[before.len()..],
            ["Couldn't resume the previous session — starting a fresh one."]
        );
    });
}

/// A routine run is reported as one that could not finish, and that is all that is said.
#[test]
fn a_cut_off_routine_run_has_its_own_notice_and_no_other() {
    let mut host = a_hosts_runtime();
    let (mut rig, root, before) = host.block_on(async {
        let rig = test_rig();
        flag(&rig, "can-close");
        let root = a_thread_to_reload(&rig).await;
        let run: crate::routines::Run = serde_json::from_value(json!({
            "id": "run-1", "routineId": "routine-1", "botId": "a", "status": "running", "createdAt": 1,
            "finishedAt": null, "detail": null, "rootId": root, "event": null, "deliveryId": null,
        }))
        .unwrap();
        rig.hub
            .routines
            .change(&rig.hub.store, |s| {
                s.runs.push(run);
                Ok(())
            })
            .unwrap();
        let before = said(&rig, "a", None);
        let in_thread = said(&rig, "a", Some(&root));
        (rig, root, (before, in_thread))
    });
    host_dies(host, &rig);
    flag(&rig, "wider-load");
    host = a_hosts_runtime();
    host.block_on(async {
        start_a_new_host(&mut rig);
        let by = Instant::now() + Duration::from_secs(30);
        while said(&rig, "a", None).len() == before.0.len() {
            assert!(Instant::now() < by, "never reported");
            let hub = rig.hub.clone();
            tokio::task::spawn_blocking(move || hub.routines.pull_due(&hub, crate::store::now_ms(), true));
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(
            said(&rig, "a", None)[before.0.len()..],
            ["Routine could not finish: The agent could not reload this run's saved session; inspect before retrying"]
        );
        assert_eq!(said(&rig, "a", Some(&root))[before.1.len()..], [""; 0]);
    });
}

#[cfg(test)]
#[path = "writer_thread_backup_tests.rs"]
mod thread_backup_tests;

#[cfg(test)]
#[path = "writer_cross_engine_tests.rs"]
mod cross_engine_tests;

#[cfg(test)]
#[path = "writer_wake_wider_tests.rs"]
mod wake_wider_tests;

#[cfg(test)]
#[path = "writer_isolated_wider_tests.rs"]
mod isolated_wider_tests;

#[cfg(test)]
#[path = "writer_sendrec_tests.rs"]
mod send_record_tests;

macro_rules! gg_copies {
    ($($m:ident)*) => {$(
        mod $m {
            #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
            async fn gg_guest() {
                super::gg_guest().await;
            }
            #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
            async fn gg_engine() {
                super::replaced_under_the_claim_once(false, "none").await;
            }
        }
    )*};
}
gg_copies!(gg000 gg001 gg002 gg003 gg004 gg005 gg006 gg007 gg008 gg009 gg010 gg011 gg012 gg013 gg014 gg015 gg016 gg017 gg018 gg019 gg020 gg021 gg022 gg023 gg024 gg025 gg026 gg027 gg028 gg029 gg030 gg031 gg032 gg033 gg034 gg035 gg036 gg037 gg038 gg039 gg040 gg041 gg042 gg043 gg044 gg045 gg046 gg047 gg048 gg049 gg050 gg051 gg052 gg053 gg054 gg055 gg056 gg057 gg058 gg059 gg060 gg061 gg062 gg063 gg064 gg065 gg066 gg067 gg068 gg069 gg070 gg071 gg072 gg073 gg074 gg075 gg076 gg077 gg078 gg079 gg080 gg081 gg082 gg083 gg084 gg085 gg086 gg087 gg088 gg089 gg090 gg091 gg092 gg093 gg094 gg095 gg096 gg097 gg098 gg099 gg100 gg101 gg102 gg103 gg104 gg105 gg106 gg107 gg108 gg109 gg110 gg111 gg112 gg113 gg114 gg115 gg116 gg117 gg118 gg119 gg120 gg121 gg122 gg123 gg124 gg125 gg126 gg127 gg128 gg129 gg130 gg131 gg132 gg133 gg134 gg135 gg136 gg137 gg138 gg139 gg140 gg141 gg142 gg143 gg144 gg145 gg146 gg147 gg148 gg149 gg150 gg151 gg152 gg153 gg154 gg155 gg156 gg157 gg158 gg159 gg160 gg161 gg162 gg163 gg164 gg165 gg166 gg167 gg168 gg169 gg170 gg171 gg172 gg173 gg174 gg175 gg176 gg177 gg178 gg179 gg180 gg181 gg182 gg183 gg184 gg185 gg186 gg187 gg188 gg189 gg190 gg191 gg192 gg193 gg194 gg195 gg196 gg197 gg198 gg199 gg200 gg201 gg202 gg203 gg204 gg205 gg206 gg207 gg208 gg209 gg210 gg211 gg212 gg213 gg214 gg215 gg216 gg217 gg218 gg219 gg220 gg221 gg222 gg223 gg224 gg225 gg226 gg227 gg228 gg229 gg230 gg231 gg232 gg233 gg234 gg235 gg236 gg237 gg238 gg239 gg240 gg241 gg242 gg243 gg244 gg245 gg246 gg247 gg248 gg249 gg250 gg251 gg252 gg253 gg254 gg255 gg256 gg257 gg258 gg259 gg260 gg261 gg262 gg263 gg264 gg265 gg266 gg267 gg268 gg269 gg270 gg271 gg272 gg273 gg274 gg275 gg276 gg277 gg278 gg279 gg280 gg281 gg282 gg283 gg284 gg285 gg286 gg287 gg288 gg289 gg290 gg291 gg292 gg293 gg294 gg295 gg296 gg297 gg298 gg299 gg300 gg301 gg302 gg303 gg304 gg305 gg306 gg307 gg308 gg309 gg310 gg311 gg312 gg313 gg314 gg315 gg316 gg317 gg318 gg319 gg320 gg321 gg322 gg323 gg324 gg325 gg326 gg327 gg328 gg329 gg330 gg331 gg332 gg333 gg334 gg335 gg336 gg337 gg338 gg339 gg340 gg341 gg342 gg343 gg344 gg345 gg346 gg347 gg348 gg349 gg350 gg351 gg352 gg353 gg354 gg355 gg356 gg357 gg358 gg359 gg360 gg361 gg362 gg363 gg364 gg365 gg366 gg367 gg368 gg369 gg370 gg371 gg372 gg373 gg374 gg375 gg376 gg377 gg378 gg379 gg380 gg381 gg382 gg383 gg384 gg385 gg386 gg387 gg388 gg389 gg390 gg391 gg392 gg393 gg394 gg395 gg396 gg397 gg398 gg399 gg400 gg401 gg402 gg403 gg404 gg405 gg406 gg407 gg408 gg409 gg410 gg411 gg412 gg413 gg414 gg415 gg416 gg417 gg418 gg419 gg420 gg421 gg422 gg423 gg424 gg425 gg426 gg427 gg428 gg429 gg430 gg431 gg432 gg433 gg434 gg435 gg436 gg437 gg438 gg439 gg440 gg441 gg442 gg443 gg444 gg445 gg446 gg447 gg448 gg449 gg450 gg451 gg452 gg453 gg454 gg455 gg456 gg457 gg458 gg459 gg460 gg461 gg462 gg463 gg464 gg465 gg466 gg467 gg468 gg469 gg470 gg471 gg472 gg473 gg474 gg475 gg476 gg477 gg478 gg479 gg480 gg481 gg482 gg483 gg484 gg485 gg486 gg487 gg488 gg489 gg490 gg491 gg492 gg493 gg494 gg495 gg496 gg497 gg498 gg499 gg500 gg501 gg502 gg503 gg504 gg505 gg506 gg507 gg508 gg509 gg510 gg511 gg512 gg513 gg514 gg515 gg516 gg517 gg518 gg519 gg520 gg521 gg522 gg523 gg524 gg525 gg526 gg527 gg528 gg529 gg530 gg531 gg532 gg533 gg534 gg535 gg536 gg537 gg538 gg539 gg540 gg541 gg542 gg543 gg544 gg545 gg546 gg547 gg548 gg549 gg550 gg551 gg552 gg553 gg554 gg555 gg556 gg557 gg558 gg559 gg560 gg561 gg562 gg563 gg564 gg565 gg566 gg567 gg568 gg569 gg570 gg571 gg572 gg573 gg574 gg575 gg576 gg577 gg578 gg579 gg580 gg581 gg582 gg583 gg584 gg585 gg586 gg587 gg588 gg589 gg590 gg591 gg592 gg593 gg594 gg595 gg596 gg597 gg598 gg599);
