//! A thread that changes ENGINE (a Codex agent answered by Claude, a Claude agent answered by Codex) on a real host in Writer mode
//! against its real core (the host's own core daemon with its holder, a throwaway state folder marked switched for `claims` by hand,
//! as `direct_park_e2e.rs` does), with the account chain and one launch per entry of `backups_e2e.rs` (`stub_hq.py`, the ACP
//! agent `limit_agent.py`). What is real: the host, its actor, the resident `kith-stub`, the core's claims, turns and conversations
//! (the core refuses a conversation whose stored agent or engine differs from the turn's: `conversations/claims.rs`), one agent
//! process per launch. What is a stand-in: the kernel (`kith`) and both engines' agent (one script, which names the account it
//! runs as from the launch's `KITH_BACKUP` and answers as Codex or Claude by `KITH_PROVIDER`).
//!
//! The chain is the one the kernel gives for the configuration (`core/kernel/src/accounts.rs`, `layout`): a Codex agent with
//! `["claude:main", "codex"]` is `codex` (primary), then `claude:main`; a Claude agent with `["claude", "codex"]` and cross-harness on
//! is `claude` (primary), then `codex`. The agent's own account is out by the host's 95% mark, as in the incident: a Claude agent by
//! the usage its own turn reported (`FILL95`, the real path), a Codex agent by the mark in `backups.json` (the host's usage poll
//! of Codex reads files this test cannot make; the mark is the same value the host writes).
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::host::Host;
use kith_kernel::paths::Paths;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const WAIT: Duration = Duration::from_secs(90);

fn stub_bin() -> &'static PathBuf {
    static BUILT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    BUILT.get_or_init(|| {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../core/stub/Cargo.toml");
        let built = Command::new(cargo).args(["build", "--manifest-path"]).arg(&manifest).status().unwrap();
        assert!(built.success(), "kith-stub did not build");
        let stub = std::env::current_exe().unwrap().parent().unwrap().parent().unwrap().join("kith-stub");
        assert!(stub.is_file(), "no {}", stub.display());
        stub
    })
}

fn holder_bin() -> PathBuf {
    let beside = Path::new(env!("CARGO_BIN_EXE_kith")).parent().unwrap().join("kith-holder");
    if !beside.is_file() {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        let built =
            Command::new(cargo).args(["build", "--manifest-path", manifest, "-p", "kith-holder"]).status().unwrap();
        assert!(built.success() && beside.is_file(), "kith-holder is not built");
    }
    beside
}

struct Holder(u32);

impl Drop for Holder {
    fn drop(&mut self) {
        let _ = Command::new("kill").args(["-s", "KILL", &self.0.to_string()]).status();
    }
}

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Marks the `claims` module switched in the core of `paths` (see `direct_park_e2e.rs`). Only ever in a throwaway folder.
fn mark_switched(paths: &Paths) {
    assert!(paths.machine.to_string_lossy().starts_with("/tmp/kce-"), "never mark a real Mac's modules");
    let at = 1_800_000_000_i64;
    let core = paths.machine.join("core");
    std::fs::create_dir_all(core.join("cutover")).unwrap();
    std::fs::write(core.join("cutover/claims.switch"), format!("state=switched\nat={at}\n")).unwrap();
    rusqlite::Connection::open(core.join("core.db"))
        .unwrap()
        .execute("INSERT OR REPLACE INTO meta (key, value) VALUES ('cutover:claims', ?1)", [format!("at={at};digest=")])
        .unwrap();
}

fn now() -> i64 {
    i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()).unwrap()
}

#[derive(Clone, Copy, Debug)]
enum Own {
    Codex,
    Claude,
}

impl Own {
    /// The account `limit_agent.py` names for the agent's own launch.
    fn account(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "primary",
        }
    }

    /// The chain entry that answers while the own account is out, and the account `limit_agent.py` names for it.
    fn other(self) -> &'static str {
        match self {
            Self::Codex => "claude:main",
            Self::Claude => "codex",
        }
    }

    fn other_engine(self) -> &'static str {
        match self {
            Self::Codex => "claude",
            Self::Claude => "codex",
        }
    }
}

struct Rig {
    host: Host,
    _holder: Holder,
    paths: Paths,
    /// The agent's folder: the stub's files and the agent processes' logs are in it.
    home: PathBuf,
    bot: String,
    own: Own,
    _state: Folder,
    _home: Folder,
}

impl Rig {
    async fn start(own: Own) -> Self {
        let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let home = std::env::temp_dir().join(format!("kith-cross-e2e-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&home).unwrap();
        if matches!(own, Own::Codex) {
            std::fs::write(home.join("harness"), "codex").unwrap();
        }
        let (harness, account) = own.other().split_once(':').map_or((own.other(), None), |(h, a)| (h, Some(a)));
        let chain =
            json!([{"id": own.other(), "harness": harness, "account": account, "kind": "subscription", "ready": true}]);
        std::fs::write(home.join("chain.json"), chain.to_string()).unwrap();
        // A short folder: the core's owner socket lives under it.
        let state = PathBuf::from("/tmp").join(format!("kce-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        std::fs::create_dir_all(&state).unwrap();
        let given = state.display().to_string();
        let env = |k: &str| (k == "KITH_STATE").then(|| given.clone());
        let paths = kith_kernel::paths::paths(&state, &state.join("kernel"), &env);
        drop(kith_core::start(&paths).expect("the core starts"));
        mark_switched(&paths);
        let acp = common::python_agent(&fixtures.join("limit_agent.py"));
        let host = Host::start_env(&[
            ("KITH_KERNEL_BIN", &fixtures.join("stub_hq.py").to_string_lossy()),
            ("STUB_HQ_HOME", &home.to_string_lossy()),
            ("KITH_SERVE_HQ_ACP_COMMAND", &acp),
            ("KITH_STATE", &given),
            ("KITH_STUB_BIN", &stub_bin().display().to_string()),
            ("KITH_HOLDER_BIN", &holder_bin().display().to_string()),
        ])
        .await;
        let end = Instant::now() + WAIT;
        let pid = loop {
            let said = kith_core::status(&paths);
            if said["holder"]["state"] == "connected" {
                break said["holder"]["pid"].as_u64().unwrap();
            }
            assert!(Instant::now() < end, "the holder never connected: {said}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        let bot = loop {
            if let Some(bot) = host.roster().await.into_iter().find(|b| b["hqAgent"] == "house") {
                break bot;
            }
            assert!(Instant::now() < end, "house never appeared");
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        // Every kith agent's bot is `claude` to the host, whatever engine its launches run (`hub/hq.rs` `new_bot`): that is the engine
        // `turn_engine()` names to the core, so a thread that changes engine never meets a conversation of another one.
        assert_eq!(bot["backend"], "claude", "{bot}");
        let bot = bot["id"].as_str().unwrap().to_owned();
        host.call("updateBot", json!({"id": bot, "tasks": false})).await;
        Self {
            host,
            _holder: Holder(u32::try_from(pid).unwrap()),
            paths,
            home: home.clone(),
            bot,
            own,
            _state: Folder(state),
            _home: Folder(home),
        }
    }

    /// The final answers of `root`'s thread (or of the chat), oldest first: text and who answered.
    async fn answers(&self, root: Option<&str>) -> Vec<(String, Value)> {
        let body = match root {
            Some(root) => self.host.call("thread", json!({"botId": self.bot, "rootId": root})).await,
            None => self.host.call("history", json!({"botId": self.bot})).await,
        };
        let all = body["entries"].as_array().unwrap().iter();
        all.filter(|e| e["kind"] == "agent" && e["data"]["final"] == true)
            .map(|e| (e["data"]["text"].as_str().unwrap().to_owned(), e["data"]["answeredBy"].clone()))
            .collect()
    }

    async fn notices(&self) -> Vec<String> {
        let history = self.host.call("history", json!({"botId": self.bot})).await;
        let all = history["entries"].as_array().unwrap().iter();
        all.filter(|e| e["kind"] == "notice").filter_map(|e| e["data"]["text"].as_str().map(str::to_owned)).collect()
    }

    /// A message into the chat (`root` none) or the thread, waited for to its final answer.
    async fn say(&self, root: Option<&str>, text: &str) {
        let before = self.answers(root).await.len();
        let nonce = uuid::Uuid::new_v4().to_string();
        let mut body = json!({"botId": self.bot, "text": text, "clientNonce": nonce});
        if let Some(root) = root {
            body["threadId"] = json!(root);
        }
        self.host.call("send", body).await;
        let end = Instant::now() + WAIT;
        while self.answers(root).await.len() <= before {
            assert!(
                Instant::now() < end,
                "no answer to {text:?} in {WAIT:?}; notices {:?}; the core:{}\nthe host's log: {}",
                self.notices().await,
                self.dump(),
                self.host.log_tail()
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// The first message of the chat: a thread's root.
    async fn root(&self) -> String {
        let history = self.host.call("history", json!({"botId": self.bot})).await;
        let user = history["entries"].as_array().unwrap().iter().find(|e| e["kind"] == "user").unwrap().clone();
        user["id"].as_str().unwrap().to_owned()
    }

    /// The own account is out by the host's 95% mark and the other engine answers from the next turn on.
    async fn own_out(&mut self) {
        match self.own {
            // The turn that said so was the agent's own (`FILL95`); the host marked the account from its usage.
            Own::Claude => {}
            Own::Codex => {
                let out = json!({"codex": {"out_until": now() + 3600, "reason": "usage_95", "since": now()}});
                self.host.restart(|home| std::fs::write(home.join("backups.json"), out.to_string()).unwrap()).await;
            }
        }
    }

    fn requests(&self, account: &str, method: &str) -> Vec<Value> {
        let text = std::fs::read_to_string(self.home.join("requests.jsonl")).unwrap_or_default();
        let all = text.lines().map(|l| serde_json::from_str::<Value>(l).unwrap());
        all.filter(|r| r["account"] == account && r["method"] == method).collect()
    }

    /// The `--launch-json` calls that named a backup entry.
    fn backup_launches(&self) -> Vec<String> {
        let text = std::fs::read_to_string(self.home.join("calls.jsonl")).unwrap_or_default();
        text.lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .filter_map(|c| {
                let args = c["args"].as_array().unwrap();
                let at = args.iter().position(|a| a == "--backup")?;
                Some(args[at + 1].as_str().unwrap().to_owned())
            })
            .collect()
    }

    /// A query of the core's database, rows as text.
    fn core(&self, sql: &str) -> Vec<String> {
        let db = rusqlite::Connection::open(self.paths.machine.join("core/core.db")).unwrap();
        let mut q = db.prepare(sql).unwrap();
        let n = q.column_count();
        q.query_map([], |r| {
            (0..n)
                .map(|i| r.get::<_, rusqlite::types::Value>(i).map(|v| format!("{v:?}")))
                .collect::<Result<Vec<_>, _>>()
                .map(|c| c.join(","))
        })
        .unwrap()
        .flatten()
        .collect()
    }

    fn dump(&self) -> String {
        let file = |name: &str| std::fs::read_to_string(self.host.home.join(name)).unwrap_or_default();
        let launches = std::fs::read_to_string(self.home.join("calls.jsonl")).unwrap_or_default();
        let launches: Vec<&str> = launches.lines().filter(|l| l.contains("--launch-json")).collect();
        let requests = std::fs::read_to_string(self.home.join("requests.jsonl")).unwrap_or_default();
        let requests: Vec<String> = requests
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .map(|r| format!("{} {} {}", r["account"], r["method"], r["params"]["sessionId"]))
            .collect();
        format!(
            "\nbackups.json {}\nlaunches {launches:?}\nrequests {requests:?}\nthe host's log: {}\nconversations {:?}\nturns {:?}",
            file("backups.json"),
            self.host.log_tail(),
            self.core("SELECT id, agent, engine FROM conversations"),
            self.core("SELECT id, state, conversation, parked_reason FROM turns")
        )
    }

    /// What the core holds, after the thread's turns: every turn finished, none given up, and every conversation is the agent's, on
    /// the engine the host names (`turn_engine`: `claude`, whatever engine answered).
    fn core_is_whole(&self, turns: usize) {
        let states = self.core("SELECT state FROM turns");
        assert_eq!(states.len(), turns, "one turn per message: {}", self.dump());
        assert!(states.iter().all(|s| s.contains("done")), "every turn done: {}", self.dump());
        for row in self.core("SELECT engine FROM conversations") {
            assert!(row.contains("claude"), "the conversation's engine is the one the host names: {}", self.dump());
        }
    }
}

/// A new thread (nothing stored for it): its first message arrives while the other engine's account answers; then a second one.
async fn a_new_thread(own: Own) {
    let mut s = Rig::start(own).await;
    let first = if matches!(own, Own::Claude) { "FILL95 first" } else { "first" };
    s.say(None, first).await;
    assert_eq!(s.answers(None).await[0].1, Value::Null, "the agent's own account answered the chat's first message");
    s.own_out().await;
    let root = s.root().await;

    s.say(Some(&root), "one in the thread").await;
    s.say(Some(&root), "two in the thread").await;

    let other = own.other();
    let answers = s.answers(Some(&root)).await;
    assert_eq!(answers.len(), 2, "{answers:?}");
    assert!(answers.iter().all(|a| a.1 == json!(other)), "both answered by {other}: {answers:?}{}", s.dump());
    assert_eq!(s.requests(other, "session/new").len(), 1, "one session/new for the switch");
    let made = &s.requests(other, "session/new")[0];
    assert_eq!(
        made["params"].get("_meta").is_some(),
        own.other_engine() == "claude",
        "the engine's own session parameters: {made}"
    );
    let prompts = s.requests(other, "session/prompt");
    assert_eq!(prompts.len(), 2, "one prompt per message, none cancelled and retried");
    assert_eq!(
        prompts[0]["params"]["sessionId"], prompts[1]["params"]["sessionId"],
        "the second message on the same session"
    );
    assert!(
        prompts[0]["params"]["sessionId"].as_str().unwrap().starts_with(&format!("{other}-")),
        "the session the other engine's process made: {prompts:?}"
    );
    assert_eq!(s.requests(other, "session/load"), Vec::<Value>::new(), "nothing loaded on the other engine");
    assert_eq!(s.requests(own.account(), "session/prompt").len(), 1, "the own account answered the first message only");
    assert!(
        s.requests(own.account(), "session/load")
            .iter()
            .all(|l| !l["params"]["sessionId"].as_str().unwrap().starts_with(other)),
        "no session of the other engine was loaded by the own"
    );
    assert_eq!(s.backup_launches(), vec![other.to_owned()], "hq was asked for the entry once");
    let notices = s.notices().await;
    assert!(notices.iter().all(|n| !n.contains("moved under the turn")), "{notices:?}");
    s.core_is_whole(3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_thread_of_a_codex_agent_answered_by_claude_runs_once_on_a_real_core() {
    a_new_thread(Own::Codex).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_thread_of_a_claude_agent_answered_by_codex_runs_once_on_a_real_core() {
    a_new_thread(Own::Claude).await;
}
