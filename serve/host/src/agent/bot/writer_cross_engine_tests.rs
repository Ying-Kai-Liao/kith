//! A thread whose answering account is of the other ENGINE than the agent's own (a Codex agent answered by Claude, a Claude agent
//! answered by Codex), in Writer mode, against the scripted core. The same cases as `writer_thread_backup_tests.rs`, but the account
//! that answers is another engine's, which is another process with its own session ids.
//!
//! Real here: the launch. The stand-in kernel (`tests/fixtures/kernel_engines.py`) launches the entry the host picks as the engine it
//! names, the host starts that process by the launch (Codex takes ACP's own session parameters, no Claude `_meta`), and
//! `writer_agent.py` answers as that engine: its session ids are its own, and it cannot load the other engine's. What is a
//! stand-in: both engines are the same script (one `command`, as the whole rig has), and the core is scripted: it records the engine
//! and the account each call named but does not refuse a conversation whose engine differs (the real core does: see
//! `serve/host/tests/cross_engine_e2e.rs`). Synthetic text and names only.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::{Rig, SWITCHED};
use crate::agent::backups::{ChainEntry, USAGE_95};
use serde_json::Value;

/// The engine of the agent's own account.
#[derive(Clone, Copy, Debug)]
enum Own {
    /// `harness: codex`, accounts `["claude:main", "codex"]`.
    Codex,
    /// `harness: claude`, accounts `["claude", "codex"]`, cross-harness on.
    Claude,
}

impl Own {
    fn engine(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
        }
    }

    /// The account the agent's plain launch starts on.
    fn id(self) -> &'static str {
        self.engine()
    }

    fn other_engine(self) -> &'static str {
        match self {
            Self::Codex => "claude",
            Self::Claude => "codex",
        }
    }

    /// The entry that answers while the agent's own account is out.
    fn other_id(self) -> &'static str {
        match self {
            Self::Codex => "claude:main",
            Self::Claude => "codex",
        }
    }
}

/// The chain the kernel gives for each configuration (`core/kernel/src/accounts.rs`, `layout` and `static_order`: the accounts of the
/// agent's own harness family first, then the other harnesses', which the agent's own list or cross-harness lets in; the host marks
/// `primary` the entry `main`, the first of that order, `backups.rs` `KernelAccounts::parse`). A Codex agent with
/// `["claude:main", "codex"]` is `codex` (primary), then `claude:main`: the list's order is not the chain's.
fn chain(own: Own) -> Vec<ChainEntry> {
    let entry = |id: &str, kind: &str| ChainEntry {
        id: id.to_owned(),
        harness: Some(id.split(':').next().unwrap().to_owned()),
        account: id.split_once(':').map(|(_, a)| a.to_owned()),
        kind: kind.to_owned(),
        ready: true,
        why: None,
    };
    vec![entry(own.id(), "primary"), entry(own.other_id(), "subscription")]
}

/// Clears both accounts' out marks when the test ends, also by a panic: the marks live in the data folder's `backups.json`, which
/// every hub of this test process reads.
struct Marks(std::sync::Arc<crate::agent::backups::Backups>, Own);

impl Drop for Marks {
    fn drop(&mut self) {
        self.0.clear_local(self.1.id());
        self.0.clear_local(self.1.other_id());
    }
}

/// A rig with an agent `a` of the engine `own` and the other engine's account in its chain.
struct Cross {
    rig: Rig,
    own: Own,
    _marks: Marks,
}

impl Drop for Cross {
    fn drop(&mut self) {
        // SAFETY: see `Cross::new`; the rig (and its hold of `ONE_AT_A_TIME`) is dropped after this.
        unsafe { std::env::remove_var(crate::agent::hq::ACP_COMMAND_ENV) };
    }
}

impl Cross {
    fn new(own: Own) -> Self {
        let rig = Rig::new(&["a"], SWITCHED);
        // The stand-in kernel of this test, held with the rig (`ONE_AT_A_TIME`); the next rig sets its own.
        *crate::agent::hq::TEST_KERNEL_BIN.lock().unwrap() =
            Some(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/kernel_engines.py"));
        // A Codex launch (the agent's own, or an entry's) starts "that engine's adapter" (`ensure_hq_session_marked`): here the
        // fixture agent, named as a test host names it. The variable is the process's, like the stand-in kernel, and is held the same
        // way: every test that starts an hq agent holds `ONE_AT_A_TIME`, which this rig does until it is dropped (`Drop for Cross`).
        let agent = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/writer_agent.py");
        // SAFETY: set and removed while holding `ONE_AT_A_TIME`; no other test of the process starts an hq agent meanwhile.
        unsafe { std::env::set_var(crate::agent::hq::ACP_COMMAND_ENV, crate::shell::python(&agent)) };
        let marks = Marks(rig.hub.backups.clone(), own);
        rig.hub.backups.clear_local(own.id());
        rig.hub.backups.clear_local(own.other_id());
        rig.distinct_sessions("a");
        if matches!(own, Own::Codex) {
            std::fs::write(rig.dir.join("a").join("own-engine"), "codex").unwrap();
        }
        let name = format!("{}.a", rig.dir.file_name().unwrap().to_string_lossy());
        rig.hub.backups.set_chain(&name, chain(own));
        rig.w().account = own.id().into();
        Self { rig, own, _marks: marks }
    }

    /// The agent's own account is out by the host's 95% mark (the incident's trigger), and the other engine's answers.
    fn own_out(&self) {
        self.rig.w().account = self.own.other_id().into();
        self.rig.hub.backups.mark_out(self.own.id(), Some(self.rig.hub.backups.now() + 3600), USAGE_95);
    }

    /// The mark clears (the window reset): the agent's own account answers again.
    fn own_back(&self) {
        self.rig.w().account = self.own.id().into();
        self.rig.hub.backups.clear_local(self.own.id());
    }

    fn done(&self) -> usize {
        self.rig.w().turns.iter().filter(|t| t.1 == "done").count()
    }

    /// A message into the chat, waited for to its reply and end; returns the thread root (the chat's first message).
    async fn first(&self) -> String {
        self.rig.send("a", "first").await;
        self.rig.until("the first reply", |r| r.replied("a", "first")).await;
        self.rig.until("its end", |_| self.done() == 1).await;
        self.rig.first_message("a")
    }

    /// A message into the thread, waited for to its reply and end.
    async fn say(&self, root: &str, text: &str) {
        let before = self.done();
        self.rig.send_thread("a", root, text).await;
        self.rig.until(text, |r| r.replied_in("a", root, text)).await;
        self.rig.until("its end", |_| self.done() == before + 1).await;
    }

    /// What the agent's processes were asked, in order (`calls.jsonl` of `writer_agent.py`): the engine each ran as.
    fn calls(&self, method: &str) -> Vec<Value> {
        let text = std::fs::read_to_string(self.rig.dir.join("a").join("calls.jsonl")).unwrap_or_default();
        let all = text.lines().map(|l| serde_json::from_str::<Value>(l).unwrap());
        all.filter(|c| c["method"] == method).collect()
    }

    fn on(&self, method: &str, engine: &str) -> Vec<Value> {
        self.calls(method).into_iter().filter(|c| c["engine"] == engine).collect()
    }

    /// The launches the host asked the kernel for, in order: the entry named (none for the agent's own) and the engine it ran as.
    fn launches(&self) -> Vec<(Option<String>, String)> {
        let text = std::fs::read_to_string(self.rig.dir.join("a").join("launches.jsonl")).unwrap_or_default();
        text.lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .map(|l| (l["backup"].as_str().map(str::to_owned), l["engine"].as_str().unwrap().to_owned()))
            .collect()
    }

    /// The `engine` and `account` every `hostclaim.enqueue` and `hostclaim.turn` was sent with, in order.
    fn named(&self, method: &str, field: &str) -> Vec<Option<String>> {
        let w = self.rig.w();
        w.asked.iter().filter(|(m, _)| m == method).map(|(_, p)| p[field].as_str().map(str::to_owned)).collect()
    }

    fn cancelled(&self) -> usize {
        self.rig.w().turns.iter().filter(|t| t.1 == "cancelled").count()
    }

    /// No session of one engine was loaded by the process of the other (the fixture refuses it, and this says it was not tried).
    fn no_cross_loads(&self) {
        for load in self.calls("session/load") {
            let id = load["session"].as_str().unwrap();
            assert_eq!(id.starts_with("codex-"), load["engine"] == "codex", "{id} was loaded by {}", load["engine"]);
        }
    }

    /// No notice in the chat, nor in the thread `root`: a thread turn says its notices in the thread, which `history` leaves out.
    fn no_notice(&self, root: &str) {
        let chat = self.rig.texts("a", "notice");
        assert!(chat.is_empty(), "no notice in the chat: {chat:?}");
        let entries = self.rig.hub.store.thread("a", root, 500).unwrap();
        let thread: Vec<&str> =
            entries.iter().filter(|e| e.kind == "notice").filter_map(|e| e.data["text"].as_str()).collect();
        assert!(thread.is_empty(), "no notice in the thread: {thread:?}");
    }

    /// The turn that just ended was claimed once, prompted once, on one new session of the other engine, which the claim names.
    fn on_the_other_engine_once(&self, root: &str, before: (usize, usize, usize)) -> String {
        let now = self.counts();
        let other = self.own.other_engine();
        assert_eq!(now.0 - before.0, 1, "one new session: {:?}", self.rig.claimed());
        assert_eq!(now.1 - before.1, 1, "one claim: {:?}", self.rig.claimed());
        assert_eq!(now.2 - before.2, 1, "one prompt");
        assert_eq!(self.cancelled(), 0, "no turn given up");
        self.no_notice(root);
        let session = self.rig.claimed().pop().unwrap();
        // The launch was the other engine's: its process answered, not the agent's own under another name.
        let made = self.on("session/new", other).pop().unwrap();
        assert_eq!(made["backup"], self.own.other_id(), "the process of the entry's launch made it");
        assert_eq!(made["meta"], other == "claude", "Claude's `_meta` for Claude, ACP's own parameters for Codex");
        assert_eq!(made["session"], Value::Null);
        assert_eq!(
            self.on("session/prompt", other).pop().unwrap()["session"],
            session.as_str(),
            "prompted on the claimed session"
        );
        assert!(self.rig.replied_in("a", root, "ok"), "answered");
        session
    }

    /// `(sessions made, claims, prompts)` so far.
    fn counts(&self) -> (usize, usize, usize) {
        (self.calls("session/new").len(), self.rig.w().claims.len(), self.calls("session/prompt").len())
    }
}

/// A new thread (nothing stored for it) whose first message arrives while the other engine's account answers: one session of that
/// engine, one claim and one prompt, then a second message on the same session.
async fn a_new_thread(own: Own) {
    let x = Cross::new(own);
    let root = x.first().await;
    assert_eq!(x.launches(), [(None, own.engine().to_owned())], "the first turn is the agent's own engine's launch");
    assert_eq!(x.rig.thread_session("a", &root), None);
    x.own_out();
    let before = x.counts();
    x.say(&root, "one in the thread").await;
    let session = x.on_the_other_engine_once(&root, before);
    assert_eq!(x.launches().len(), 2, "one launch for the switch: {:?}", x.launches());
    assert_eq!(x.launches()[1], (Some(own.other_id().to_owned()), own.other_engine().to_owned()));
    let before = x.counts();
    x.say(&root, "two in the thread").await;
    let now = x.counts();
    assert_eq!(
        (now.0 - before.0, now.1 - before.1, now.2 - before.2),
        (0, 1, 1),
        "a claim and a prompt, no new session"
    );
    assert_eq!(x.rig.claimed().pop().unwrap(), session, "the same session");
    assert_eq!(x.on("session/prompt", own.other_engine()).len(), 2, "both prompts went to the other engine's process");
    assert_eq!(
        x.on("session/prompt", own.engine()).len(),
        1,
        "the own engine answered only the first message of the chat"
    );
    assert_eq!(x.launches().len(), 2, "the second message reused the process");
    assert_eq!(x.cancelled(), 0);
    x.no_notice(&root);
    assert_eq!(x.rig.thread_session("a", &root), None, "the thread's stored session is not the backup's");
    x.no_cross_loads();
    assert!(x.on("session/load", own.other_engine()).is_empty(), "nothing to load on the other engine");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_thread_of_a_codex_agent_answered_by_claude_runs_once_then_again_on_the_same_session() {
    a_new_thread(Own::Codex).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_thread_of_a_claude_agent_answered_by_codex_runs_once_then_again_on_the_same_session() {
    a_new_thread(Own::Claude).await;
}

/// A thread with a stored session of the agent's own engine; then the own account is out and the other engine answers the thread
/// twice; the stored session stays the own's and is loaded again, by the own engine's process, when the own account is back.
async fn a_thread_with_a_stored_session(own: Own) {
    let x = Cross::new(own);
    let root = x.first().await;
    x.say(&root, "in thread").await;
    let stored = x.rig.thread_session("a", &root).expect("the thread has a session of its own engine");
    assert_eq!(stored.starts_with("codex-"), matches!(own, Own::Codex), "made by the own engine: {stored}");
    x.own_out();
    let before = x.counts();
    x.say(&root, "one on the other engine").await;
    let session = x.on_the_other_engine_once(&root, before);
    assert_ne!(session, stored);
    assert_eq!(x.rig.thread_session("a", &root), Some(stored.clone()), "the stored session stays the own account's");
    let before = x.counts();
    x.say(&root, "two on the other engine").await;
    let now = x.counts();
    assert_eq!((now.0 - before.0, now.1 - before.1, now.2 - before.2), (0, 1, 1));
    assert_eq!(x.rig.claimed().pop().unwrap(), session, "the same session");
    assert_eq!(x.rig.thread_session("a", &root), Some(stored.clone()));
    assert!(
        x.on("session/load", own.other_engine()).is_empty(),
        "the stored session was not offered to the other engine"
    );
    // The way back: the own engine's process loads the own session, and it is the one the claim names.
    x.own_back();
    let before = x.counts();
    x.say(&root, "own again").await;
    assert_eq!(x.rig.claimed().pop().unwrap(), stored, "the claim names the stored session");
    assert_eq!(x.counts().0, before.0, "no session made");
    assert!(
        x.on("session/load", own.engine()).iter().any(|c| c["session"] == stored.as_str()),
        "loaded by the own engine"
    );
    assert_eq!(x.launches().last().unwrap(), &(None, own.engine().to_owned()), "the own engine's launch again");
    assert_eq!(x.cancelled(), 0);
    x.no_cross_loads();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_codex_thread_with_a_stored_session_answered_by_claude_keeps_its_session() {
    a_thread_with_a_stored_session(Own::Codex).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_claude_thread_with_a_stored_session_answered_by_codex_keeps_its_session() {
    a_thread_with_a_stored_session(Own::Claude).await;
}

/// What the host names to the core while another engine answers. The real core refuses a conversation whose engine differs from the
/// one it holds (`conversations/claims.rs`); the host names the engine from the bot's backend, which is `claude` for every kith
/// agent, so no conversation of a thread that changes engine ever meets another engine's name.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_host_names_the_agents_engine_and_the_answering_account_to_the_core() {
    for own in [Own::Codex, Own::Claude] {
        let x = Cross::new(own);
        let root = x.first().await;
        x.own_out();
        x.say(&root, "one in the thread").await;
        let engines = x.named("hostclaim.enqueue", "engine");
        // The bot of every kith agent is `claude` to the host (`hub/hq.rs` `new_bot`), so is the engine it names, whatever answers.
        assert!(engines.iter().all(|e| e.as_deref() == Some("claude")), "{own:?}: {engines:?}");
        let accounts = x.named("hostclaim.turn", "account");
        assert_eq!(accounts.last().unwrap().as_deref(), Some(own.other_id()), "{own:?}: {accounts:?}");
    }
}

/// The other side of the "no notice" above: a Codex session that reports a wider mode (`agent`, where codex-acp starts one by
/// itself) than the one asked, and does not take the asked one, is refused in the thread and never prompted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_codex_session_wider_than_asked_answering_a_claude_agents_thread_is_refused() {
    let x = Cross::new(Own::Claude);
    let root = x.first().await;
    x.own_out();
    // Only the Codex process makes a session from here on.
    std::fs::write(x.rig.dir.join("a").join("wider-new"), "agent").unwrap();
    let prompted = x.counts().2;
    x.rig.send_thread("a", &root, "one in the thread").await;
    let said = || {
        let entries = x.rig.hub.store.thread("a", &root, 500).unwrap();
        let notices = entries.into_iter().filter(|e| e.kind == "notice");
        notices.filter_map(|e| e.data["text"].as_str().map(str::to_owned)).collect::<Vec<_>>()
    };
    x.rig.until("the refusal", |_| !said().is_empty()).await;
    x.rig.until("the claim given up", |r| r.live_claims() == 0).await;
    assert_eq!(x.on("session/new", "codex").len(), 1);
    assert_eq!(x.counts().2, prompted, "never prompted");
    let said = said();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("permission mode read-only, but the engine would run this chat in agent,"), "{said:?}");
}
