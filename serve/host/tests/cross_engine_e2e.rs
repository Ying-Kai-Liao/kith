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

/// Whether the `accounts` module is switched to the core besides `claims` (the user's install has both).
#[derive(Clone, Copy, PartialEq)]
enum Switched {
    Claims,
    Accounts,
    /// `Accounts`, and the core's own pick puts `claude:main` first for the Codex agent (a pin; not an out mark).
    AccountsPinned,
}

/// Switches the `accounts` module in the temp core as the real step leaves it where the gate looks (`cutover/same_answer.rs`
/// `may_serve`): the switch file, the marker row in this core.db with the same `at`, and the tombstone over `state.json`; and puts
/// the chain in the core's own settings (`<machine>/settings.json`, the agent's `agent.md`), which is what its pick reads.
/// Left out: the import (the core's `account_state` is empty: no mark, no usage, which is the live state of a fresh account set),
/// the snapshot, the seed beside the marker, and the stopped host. `meta.accounts_core_writes` is NOT set: the real step does not
/// set it, `core_writes` is true by the switch alone. Only ever in a throwaway folder.
fn switch_accounts(paths: &Paths, own: Own, pinned: bool) {
    assert!(paths.machine.to_string_lossy().starts_with("/tmp/kce-"), "never mark a real Mac's modules");
    let at = 1_800_000_000_i64;
    let core = paths.machine.join("core");
    std::fs::write(core.join("cutover/accounts.switch"), format!("state=switched\nat={at}\n")).unwrap();
    rusqlite::Connection::open(core.join("core.db"))
        .unwrap()
        .execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('cutover:accounts', ?1)",
            [format!("at={at};digest=")],
        )
        .unwrap();
    let state = kith_kernel::accounts::state_file(&paths.machine);
    std::fs::create_dir_all(state.parent().unwrap()).unwrap();
    let note = json!({"kith_tombstone": 1, "module": "accounts", "message": "this data moved to the Kith core (module accounts)",
                      "rollback": "kith rollback accounts"});
    std::fs::write(state, note.to_string()).unwrap();
    // The chain in the core's own settings: policy fill, cross-harness on, the agent's accounts as the user's configuration has them.
    let settings = match own {
        Own::Codex if pinned => json!({"account_policy": "fill", "account_cross_harness": true,
                             "agents": {"house": {"accounts": ["claude:main", "codex"],
                                                  "pin": {"id": "claude:main", "only": false}}}}),
        Own::Codex => json!({"account_policy": "fill", "account_cross_harness": true,
                             "agents": {"house": {"accounts": ["claude:main", "codex"]}}}),
        Own::Claude => {
            json!({"account_policy": "fill", "account_cross_harness": true, "accounts": ["claude", "codex"]})
        }
    };
    std::fs::write(paths.machine.join("settings.json"), settings.to_string()).unwrap();
    if matches!(own, Own::Codex) {
        // The named account `claude:main` exists (its folder; the pick does not ask Claude whether it is logged in).
        std::fs::create_dir_all(paths.machine.join("accounts/claude/main")).unwrap();
        let role = paths.agents.join("house");
        std::fs::create_dir_all(&role).unwrap();
        std::fs::write(role.join("agent.md"), "---\nharness: codex\n---\nA synthetic agent.\n").unwrap();
    }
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
    /// The id the kernel's launch gives the agent's own account (`account_id` of the plain launch), which the host names to the core.
    fn own_id(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
        }
    }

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
    async fn start(own: Own, switched: Switched) -> Self {
        Self::start_with(own, switched, None).await
    }

    /// `host_home`: another `HOME` for the host process alone (the core of this test is started here, with the real one: the
    /// core's key store reads the login keychain through it).
    async fn start_with(own: Own, switched: Switched, host_home: Option<&Path>) -> Self {
        let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let home = std::env::temp_dir().join(format!("kith-cross-e2e-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&home).unwrap();
        if matches!(own, Own::Codex) {
            std::fs::write(home.join("harness"), "codex").unwrap();
        }
        // UUID session ids, as the real engines' (the core's lock key refuses the `:` of `claude:main-s1`).
        std::fs::write(home.join("uuid-ids"), "").unwrap();
        let (harness, account) = own.other().split_once(':').map_or((own.other(), None), |(h, a)| (h, Some(a)));
        let chain =
            json!([{"id": own.other(), "harness": harness, "account": account, "kind": "subscription", "ready": true}]);
        std::fs::write(home.join("chain.json"), chain.to_string()).unwrap();
        // A short folder: the core's owner socket lives under it.
        let state = PathBuf::from("/tmp").join(format!("kce-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        std::fs::create_dir_all(&state).unwrap();
        let given = state.display().to_string();
        // The folders the host and this core both read, named: the machine's own `~/kith` is never the answer.
        let agents_given = state.join("agents").display().to_string();
        let env = |k: &str| match k {
            "KITH_STATE" | "KITH_HOME" => Some(given.clone()),
            "KITH_AGENTS" => Some(agents_given.clone()),
            _ => None,
        };
        let paths = kith_kernel::paths::paths(&state, &state.join("kernel"), &env);
        drop(kith_core::start(&paths).expect("the core starts"));
        mark_switched(&paths);
        if switched != Switched::Claims {
            switch_accounts(&paths, own, switched == Switched::AccountsPinned);
        }
        let acp = common::python_agent(&fixtures.join("limit_agent.py"));
        let host_home = host_home.map(|h| h.to_string_lossy().into_owned());
        let mut vars = vec![
            ("KITH_KERNEL_BIN", fixtures.join("stub_hq.py").to_string_lossy().into_owned()),
            ("STUB_HQ_HOME", home.to_string_lossy().into_owned()),
            ("KITH_SERVE_HQ_ACP_COMMAND", acp),
            ("KITH_STATE", given.clone()),
            ("KITH_HOME", given.clone()),
            ("KITH_AGENTS", agents_given.clone()),
            ("KITH_STUB_BIN", stub_bin().display().to_string()),
            ("KITH_HOLDER_BIN", holder_bin().display().to_string()),
        ];
        if let Some(h) = host_home {
            vars.push(("HOME", h));
        }
        let vars: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let host = Host::start_env(&vars).await;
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

    /// The notices of the thread `root` (a failed start shows there, not in the chat).
    async fn thread_notices(&self, root: &str) -> Vec<String> {
        let body = self.host.call("thread", json!({"botId": self.bot, "rootId": root})).await;
        let all = body["entries"].as_array().unwrap().iter();
        all.filter(|e| e["kind"] == "notice").filter_map(|e| e["data"]["text"].as_str().map(str::to_owned)).collect()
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
                self.dump(root),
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

    /// The own account is out by the host's 95% mark (the value the host writes for it, `backups.json`), and the other engine answers
    /// from the next turn on. `restart`: the host is started again to read it, as it must when it has read the file already (a turn ran).
    async fn own_out(&mut self, restart: bool) {
        let id = match self.own {
            Own::Codex => "codex",
            Own::Claude => "claude",
        };
        let out = json!({id: {"out_until": now() + 3600, "reason": "usage_95", "since": now()}});
        if restart {
            self.host.restart(|home| std::fs::write(home.join("backups.json"), out.to_string()).unwrap()).await;
        } else {
            std::fs::write(self.host.home.join("backups.json"), out.to_string()).unwrap();
        }
    }

    /// The sessions `account`'s process made (`sessions.jsonl` of `limit_agent.py`).
    fn made_by(&self, account: &str) -> Vec<String> {
        let text = std::fs::read_to_string(self.home.join("sessions.jsonl")).unwrap_or_default();
        let all = text.lines().map(|l| serde_json::from_str::<Value>(l).unwrap());
        all.filter(|r| r["account"] == account).map(|r| r["session"].as_str().unwrap().to_owned()).collect()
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

    fn ask_core(&self, method: &str, params: &Value) -> Value {
        match kith_core::reach(&self.paths, method, params, true) {
            kith_core::Reached::Answered(v) => v,
            other => panic!("{method} was not answered: {other:?}"),
        }
    }

    /// The accounts module is the core's here and the core's own settings hold the chain: its pick is the live one.
    fn assert_core_owns_accounts(&self) {
        let served = self.ask_core("cutover.mayServe", &json!({"module": "accounts"}));
        assert_eq!(served["ok"], true, "the accounts module is switched: {served}");
        let pick = self.ask_core("account.pick", &json!({"agent": "house"}));
        assert_eq!(
            pick["candidates"],
            json!([self.own.own_id(), self.own.other()]),
            "the core's chain is the agent's own account, then the other engine's: {pick}"
        );
    }

    /// The accounts the core recorded on its turn claims, in order.
    fn claim_accounts(&self) -> Vec<String> {
        self.core("SELECT account FROM claims WHERE kind = 'turn' ORDER BY claim_id")
            .into_iter()
            .map(|r| r.trim_start_matches("Text(\"").trim_end_matches("\")").to_owned())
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

    fn dump(&self, root: Option<&str>) -> String {
        let file = |name: &str| std::fs::read_to_string(self.host.home.join(name)).unwrap_or_default();
        let launches = std::fs::read_to_string(self.home.join("calls.jsonl")).unwrap_or_default();
        let launches: Vec<&str> = launches.lines().filter(|l| l.contains("--launch-json")).collect();
        let requests = std::fs::read_to_string(self.home.join("requests.jsonl")).unwrap_or_default();
        let requests: Vec<String> = requests
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .map(|r| format!("{} {} {}", r["account"], r["method"], r["params"]["sessionId"]))
            .collect();
        let all = |body: Value| -> Vec<String> {
            body["entries"]
                .as_array()
                .map(|a| {
                    a.iter().map(|e| format!("{} {} {}", e["kind"], e["data"]["text"], e["data"]["error"])).collect()
                })
                .unwrap_or_default()
        };
        let chat = tokio::task::block_in_place(|| {
            tokio::runtime::Handle::current().block_on(self.host.call("history", json!({"botId": self.bot})))
        });
        let thread = root.map(|root| {
            tokio::task::block_in_place(|| {
                tokio::runtime::Handle::current()
                    .block_on(self.host.call("thread", json!({"botId": self.bot, "rootId": root})))
            })
        });
        format!(
            "\nthe thread's entries {:?}\nthe chat's entries {:?}\nbackups.json {}\nlaunches {launches:?}\nrequests {requests:?}\nthe host's log: {}\nconversations {:?}\nturns {:?}",
            thread.map(all),
            all(chat),
            file("backups.json"),
            self.host.log_tail(),
            self.core("SELECT id, agent, engine FROM conversations"),
            self.core("SELECT id, state, conversation, parked_reason FROM turns")
        )
    }

    /// What the core holds, after the thread's turns: every turn finished, none given up, and every conversation is the agent's, on
    /// the engine the host names (`turn_engine`: `claude`, whatever engine answered).
    async fn core_is_whole(&self, turns: usize) {
        // The host reports a turn's end on a blocking thread after the answer is shown, so the last turn may still read `running`.
        let end = Instant::now() + Duration::from_secs(30);
        let mut states = self.core("SELECT state FROM turns");
        while !(states.len() == turns && states.iter().all(|s| s.contains("done"))) && Instant::now() < end {
            tokio::time::sleep(Duration::from_millis(100)).await;
            states = self.core("SELECT state FROM turns");
        }
        assert_eq!(states.len(), turns, "one turn per message: {}", self.dump(None));
        assert!(states.iter().all(|s| s.contains("done")), "every turn done: {}", self.dump(None));
        for row in self.core("SELECT engine FROM conversations") {
            assert!(row.contains("claude"), "the conversation's engine is the one the host names: {}", self.dump(None));
        }
    }
}

/// When the own account's mark is made: before the chat's first message (the incident: the first turn already starts on the other
/// engine) or after the own account answered it (the host is started again to read the mark).
#[derive(Clone, Copy, PartialEq)]
enum When {
    Before,
    After,
}

/// A new thread (nothing stored for it): its first message arrives while the other engine's account answers; then a second one.
async fn a_new_thread(own: Own, when: When, switched: Switched) {
    let mut s = Rig::start(own, switched).await;
    if switched != Switched::Claims {
        s.assert_core_owns_accounts();
    }
    if when == When::Before {
        s.own_out(false).await;
    }
    s.say(None, "first").await;
    let other = own.other();
    let first = s.answers(None).await.remove(0).1;
    if when == When::After {
        assert_eq!(first, Value::Null, "the agent's own account answered the chat's first message");
        s.own_out(true).await;
    } else {
        assert_eq!(first, json!(other), "the mark was read: the other engine answered the chat's first message");
    }
    let root = s.root().await;

    s.say(Some(&root), "one in the thread").await;
    s.say(Some(&root), "two in the thread").await;

    // The chat's own first message ran on the other engine too when the mark came first: one more session and prompt there.
    let early = usize::from(when == When::Before);
    let answers = s.answers(Some(&root)).await;
    assert_eq!(answers.len(), 2, "{answers:?}");
    assert!(
        answers.iter().all(|a| a.1 == json!(other)),
        "both answered by {other}: {answers:?}{}",
        s.dump(Some(&root))
    );
    assert_eq!(s.requests(other, "session/new").len(), 1 + early, "one session/new for the switch (and the chat's)");
    let made = s.requests(other, "session/new").pop().unwrap();
    assert_eq!(
        made["params"].get("_meta").is_some(),
        own.other_engine() == "claude",
        "the engine's own session parameters: {made}"
    );
    let prompts = s.requests(other, "session/prompt");
    assert_eq!(prompts.len(), 2 + early, "one prompt per message, none cancelled and retried");
    let n = prompts.len();
    assert_eq!(
        prompts[n - 2]["params"]["sessionId"],
        prompts[n - 1]["params"]["sessionId"],
        "the second message on the same session"
    );
    assert!(
        s.made_by(other).contains(&prompts[n - 1]["params"]["sessionId"].as_str().unwrap().to_owned()),
        "the session the other engine's process made: {prompts:?}"
    );
    assert_eq!(s.requests(other, "session/load"), Vec::<Value>::new(), "nothing loaded on the other engine");
    assert_eq!(
        s.requests(own.account(), "session/prompt").len(),
        1 - early,
        "the own account answered the first message only, if at all"
    );
    assert!(
        s.requests(own.account(), "session/load")
            .iter()
            .all(|l| !s.made_by(other).iter().any(|m| *l["params"]["sessionId"].as_str().unwrap() == **m)),
        "no session of the other engine was loaded by the own"
    );
    // Asked for each session the entry starts or loads: the chat's own (when the mark came first) and the thread's.
    assert_eq!(
        s.backup_launches(),
        vec![other.to_owned(); 1 + early],
        "hq was asked for the entry once per session started"
    );
    let notices = [s.notices().await, s.thread_notices(&root).await].concat();
    assert!(notices.is_empty(), "no notice in the chat or the thread: {notices:?}");
    s.core_is_whole(3).await;
    // The account the core recorded on each turn's claim is the entry that answered it.
    let expected = if when == When::Before { vec![other; 3] } else { vec![own.own_id(), other, other] };
    assert_eq!(s.claim_accounts(), expected, "claims.account{}", s.dump(Some(&root)));
}

macro_rules! cases {
    ($($name:ident: $own:expr, $when:expr, $switched:expr;)*) => {$(
        #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
        async fn $name() {
            a_new_thread($own, $when, $switched).await;
        }
    )*};
}

cases! {
    a_new_thread_of_a_codex_agent_that_starts_on_claude_runs_once_on_a_real_core: Own::Codex, When::Before, Switched::Claims;
    a_new_thread_of_a_claude_agent_that_starts_on_codex_runs_once_on_a_real_core: Own::Claude, When::Before, Switched::Claims;
    a_new_thread_of_a_codex_agent_moved_to_claude_after_a_turn_runs_once_on_a_real_core: Own::Codex, When::After, Switched::Claims;
    a_new_thread_of_a_claude_agent_moved_to_codex_after_a_turn_runs_once_on_a_real_core: Own::Claude, When::After, Switched::Claims;
    accounts_switched_a_new_thread_of_a_codex_agent_that_starts_on_claude_runs_once: Own::Codex, When::Before, Switched::Accounts;
    accounts_switched_a_new_thread_of_a_claude_agent_that_starts_on_codex_runs_once: Own::Claude, When::Before, Switched::Accounts;
    accounts_switched_a_new_thread_of_a_codex_agent_moved_to_claude_after_a_turn_runs_once: Own::Codex, When::After, Switched::Accounts;
    accounts_switched_a_new_thread_of_a_claude_agent_moved_to_codex_after_a_turn_runs_once: Own::Claude, When::After, Switched::Accounts;
}

/// The core's own pick puts `claude:main` first, and the Codex agent's own account (no mark) answers all the same: the chat and a
/// new thread answer once per message, the claims name `codex`, each conversation made one session on `codex`, and nothing is noticed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn accounts_switched_a_codex_agent_whose_own_account_answers_while_the_core_pins_claude_runs_once() {
    let s = Rig::start(Own::Codex, Switched::AccountsPinned).await;
    let pick = s.ask_core("account.pick", &json!({"agent": "house"}));
    assert_eq!(pick["candidates"], json!(["claude:main", "codex"]), "the pin puts claude:main first: {pick}");
    s.say(None, "first").await;
    let root = s.root().await;
    s.say(Some(&root), "one in the thread").await;
    s.say(Some(&root), "two in the thread").await;
    let chat = s.answers(None).await;
    let thread = s.answers(Some(&root)).await;
    assert_eq!((chat.len(), thread.len()), (1, 2), "one answer per message: {chat:?} {thread:?}");
    assert!(
        chat.iter().chain(thread.iter()).all(|a| a.1 == Value::Null),
        "the agent's own account answered: {chat:?} {thread:?}{}",
        s.dump(Some(&root))
    );
    assert_eq!(s.requests("codex", "session/prompt").len(), 3, "one prompt per message{}", s.dump(Some(&root)));
    let conversations = s.core("SELECT id FROM conversations").len();
    assert_eq!(s.requests("codex", "session/new").len(), conversations, "one session/new per conversation");
    assert_eq!(s.requests("claude:main", "session/prompt"), Vec::<Value>::new(), "claude:main answered nothing");
    let notices = [s.notices().await, s.thread_notices(&root).await].concat();
    assert!(notices.is_empty(), "no notice in the chat or the thread: {notices:?}");
    s.core_is_whole(3).await;
    assert_eq!(s.claim_accounts(), vec!["codex"; 3], "claims.account{}", s.dump(Some(&root)));
}

/// The core of a test host reads the test's agents folder, not `<HOME>/kith/agents` of the machine: a `house` with another
/// `agent.md` is in the host's own `HOME` here, and the pick still follows the test's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_core_of_a_test_host_reads_the_tests_agents_folder_and_not_the_homes() {
    let decoy_home = std::env::temp_dir().join(format!("kith-decoy-home-{}", uuid::Uuid::new_v4()));
    let decoy = decoy_home.join("kith/agents/house");
    std::fs::create_dir_all(&decoy).unwrap();
    std::fs::write(decoy.join("agent.md"), "---\nharness: claude\n---\nAnother synthetic agent.\n").unwrap();
    let _gone = Folder(decoy_home.clone());
    let s = Rig::start_with(Own::Codex, Switched::Accounts, Some(&decoy_home)).await;
    assert_ne!(s.paths.agents, decoy_home.join("kith/agents"));
    assert!(s.paths.agents.join("house/agent.md").is_file(), "the test's own agent.md");
    s.assert_core_owns_accounts();
    s.say(None, "first").await;
    assert_eq!(s.answers(None).await.remove(0).1, Value::Null, "the codex agent of the test's folder answered");
    assert_eq!(s.claim_accounts(), vec!["codex"], "claims.account{}", s.dump(None));
}
