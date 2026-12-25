//! What a chat on Codex is set to, end to end: the mode, the model and the effort of the launch this start uses reach
//! the session it prompts, after `session/new` and after `session/load`, across a restart and a move between accounts
//! and engines. A loaded session that is wider than the agent's mode is replaced (`session_mode`). The kernel is the stub `kith`; the agent is `limit_agent.py`, a stand-in for the adapters.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::host::Host;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct Setup {
    host: Host,
    /// The agent's folder: the stub's files and the agent's logs are in it.
    home: PathBuf,
    bot: String,
}

/// `settings` are the agent's own (`harness`, `model`, `effort`); `backups` the entries after its own account.
async fn start(settings: &[(&str, &str)], backups: &[&str]) -> Setup {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let home = std::env::temp_dir().join(format!("kith-setup-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&home).unwrap();
    for (name, value) in settings {
        std::fs::write(home.join(name), value).unwrap();
    }
    let chain: Vec<Value> = backups
        .iter()
        .map(|id| {
            let harness = id.split([':', '@']).next().unwrap();
            json!({"id": id, "harness": harness, "kind": "subscription", "ready": true})
        })
        .collect();
    std::fs::write(home.join("chain.json"), json!(chain).to_string()).unwrap();
    let acp = common::python_agent(&fixtures.join("limit_agent.py"));
    let host = Host::start_env(&[
        ("KITH_KERNEL_BIN", &fixtures.join("stub_hq.py").to_string_lossy()),
        ("STUB_HQ_HOME", &home.to_string_lossy()),
        ("KITH_SERVE_HQ_ACP_COMMAND", &acp),
    ])
    .await;
    let mut s = Setup { host, home, bot: String::new() };
    s.bot = s.house().await;
    s.host.call("updateBot", json!({"id": s.bot, "tasks": false})).await;
    s
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

impl Setup {
    async fn house(&self) -> String {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(bot) = self.host.roster().await.into_iter().find(|b| b["hqAgent"] == "house") {
                return bot["id"].as_str().unwrap().to_owned();
            }
            assert!(Instant::now() < deadline, "house never appeared");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn ask(&self, text: &str) {
        self.host.reply(&self.bot, text).await;
    }

    /// Sends `text` and waits for the turn to end without an answer: a new error notice in the chat.
    async fn ask_and_fail(&self, text: &str) {
        let errors = || async {
            let history = self.host.call("history", json!({"botId": self.bot})).await;
            let all = history["entries"].as_array().unwrap().iter();
            all.filter(|e| e["kind"] == "notice" && e["data"]["style"] == "error").count()
        };
        let before = errors().await;
        let nonce = uuid::Uuid::new_v4().to_string();
        self.host.call("send", json!({"botId": self.bot, "text": text, "clientNonce": nonce})).await;
        let deadline = Instant::now() + Duration::from_secs(30);
        while errors().await <= before {
            assert!(Instant::now() < deadline, "{text:?} never failed: {:?}", self.requests());
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// `account`'s next prompts run out of usage, for `resets_in` seconds.
    fn limit(&self, account: &str, resets_in: i64) {
        let now = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()).unwrap();
        let limit = json!({"kind": "rate_limit", "resetsAt": now + resets_in, "via": "both"});
        std::fs::write(self.home.join("limits.json"), json!({ account: limit }).to_string()).unwrap();
    }

    fn unlimit(&self) {
        std::fs::remove_file(self.home.join("limits.json")).unwrap();
    }

    fn requests(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(self.home.join("requests.jsonl")).unwrap_or_default();
        text.lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    /// What `account` was asked from request `from` on, in order, each as `(what, session, process)`: the session
    /// starts, what they were set to and the prompts.
    fn calls(&self, account: &str, from: usize) -> Vec<(String, String, i64)> {
        let what = |r: &Value| {
            let p = &r["params"];
            Some(match r["method"].as_str()? {
                "session/new" => "new".to_owned(),
                "session/load" => "load".to_owned(),
                "session/set_mode" => format!("mode={}", p["modeId"].as_str()?),
                "session/set_config_option" => format!("{}={}", p["configId"].as_str()?, p["value"].as_str()?),
                "session/prompt" => "prompt".to_owned(),
                "session/close" => "close".to_owned(),
                _ => return None,
            })
        };
        let all = self.requests();
        all[from..]
            .iter()
            .filter(|r| r["account"] == account)
            .filter_map(|r| {
                let sid = r["params"]["sessionId"].as_str().unwrap_or_default().to_owned();
                Some((what(r)?, sid, r["pid"].as_i64()?))
            })
            .collect()
    }
}

/// The session was started by `how`, set to `set` in that order and then prompted, all of it on one session of one
/// process. Returns that session and process.
fn set_up_then_prompted(calls: &[(String, String, i64)], how: &str, set: &[&str]) -> (String, i64) {
    let names: Vec<&str> = calls.iter().map(|c| c.0.as_str()).collect();
    let mut want = vec![how];
    want.extend(set);
    want.push("prompt");
    assert_eq!(names, want, "{calls:?}");
    let (sid, pid) = (calls.last().unwrap().1.clone(), calls.last().unwrap().2);
    // `session/new` names no session: its answer is the one the rest must carry.
    for call in &calls[usize::from(how == "new")..] {
        assert_eq!((&call.1, call.2), (&sid, pid), "{calls:?}");
    }
    (sid, pid)
}

const CODEX: [(&str, &str); 3] = [("harness", "codex"), ("model", "gpt-a"), ("effort", "max")];

#[tokio::test]
async fn a_codex_chat_takes_its_mode_model_and_effort_after_new_and_after_load() {
    let mut s = start(&CODEX, &[]).await;
    s.ask("one").await;
    let set = ["mode=read-only", "model=gpt-a", "reasoning_effort=max"];
    let (sid, pid) = set_up_then_prompted(&s.calls("codex", 0), "new", &set);

    // The agent's model changed: the loaded session takes it, and its mode too, with no box to set it.
    std::fs::write(s.home.join("model"), "gpt-b").unwrap();
    let from = s.requests().len();
    s.host.restart(|_| {}).await;
    s.house().await;
    s.ask("two").await;
    let set = ["mode=read-only", "model=gpt-b", "reasoning_effort=max"];
    let (loaded, again) = set_up_then_prompted(&s.calls("codex", from), "load", &set);
    assert_eq!(loaded, sid);
    assert_ne!(again, pid);
}

/// One turn starts on the agent's own account, runs out and is run again on another of the same engine.
#[tokio::test]
async fn a_retry_on_another_codex_account_takes_that_launchs_values() {
    let s = start(&CODEX, &["codex:work@gpt-b"]).await;
    s.ask("one").await;
    let from = s.requests().len();
    s.limit("codex", 3600);

    s.ask("two").await;

    // Nothing but the failed prompt reaches the old process.
    let old: Vec<String> = s.calls("codex", from).into_iter().map(|c| c.0).collect();
    assert_eq!(old, ["prompt"]);
    let backup = s.calls("codex:work@gpt-b", from);
    // New today; a backup whose session is kept would load it instead.
    let how = backup[0].0.clone();
    set_up_then_prompted(&backup, &how, &["mode=read-only", "model=gpt-b", "reasoning_effort=max"]);
}

/// Claude, then a Codex backup entry that names its own model, back to Claude, and to the backup again.
#[tokio::test]
async fn a_chat_that_moves_from_claude_to_a_codex_backup_and_back() {
    let entry = "codex@gpt-5:high";
    let s = start(&[("effort", "high")], &[entry]).await;
    s.ask("one").await;
    s.limit("primary", 3);
    let set = ["mode=read-only", "model=gpt-5:high", "reasoning_effort=high"];

    let from = s.requests().len();
    s.ask("two").await;
    let backup = s.calls(entry, from);
    let how = backup[0].0.clone();
    set_up_then_prompted(&backup, &how, &set);

    s.unlimit();
    tokio::time::sleep(Duration::from_secs(4)).await;
    let from = s.requests().len();
    s.ask("three").await;
    // Claude takes its model and effort in `_meta`: nothing is set on its session.
    let claude: Vec<String> = s.calls("primary", from).into_iter().map(|c| c.0).collect();
    assert_eq!(claude, ["load", "prompt"]);
    assert_eq!(s.calls(entry, from), Vec::new());

    s.limit("primary", 3600);
    let from = s.requests().len();
    s.ask("four").await;
    let backup = s.calls(entry, from);
    // Whichever session the backup answers on: a kept one that is still warm is not set again.
    let started: Vec<&str> = backup.iter().map(|c| c.0.as_str()).collect();
    if started != ["prompt"] {
        set_up_then_prompted(&backup, started[0], &set);
    }
}

/// The backup's setup fails after `session/new`: what is forgotten is the backup's new session, never the agent's own.
#[tokio::test]
async fn a_failed_setup_on_a_backup_keeps_the_agents_own_session() {
    let entry = "codex@gpt-b";
    let s = start(&[], &[entry]).await;
    s.ask("one").await;
    let own = s.calls("primary", 0).last().unwrap().1.clone();
    s.limit("primary", 3);
    std::fs::write(s.home.join("die"), entry).unwrap();
    let from = s.requests().len();
    s.ask_and_fail("two").await;
    let backup: Vec<String> = s.calls(entry, from).into_iter().map(|c| c.0).collect();
    assert_eq!(backup, ["new", "mode=read-only", "model=gpt-b"]);

    // The backup's next start makes its session again.
    std::fs::remove_file(s.home.join("die")).unwrap();
    let from = s.requests().len();
    s.ask("three").await;
    set_up_then_prompted(&s.calls(entry, from), "new", &["mode=read-only", "model=gpt-b"]);

    s.unlimit();
    tokio::time::sleep(Duration::from_secs(4)).await;
    let from = s.requests().len();
    s.ask("four").await;
    let (loaded, _) = set_up_then_prompted(&s.calls("primary", from), "load", &[]);
    assert_eq!(loaded, own);
}

#[tokio::test]
async fn a_new_session_whose_setup_failed_is_not_kept() {
    let s = start(&CODEX, &[]).await;
    std::fs::write(s.home.join("die"), "codex").unwrap();
    s.ask_and_fail("one").await;

    std::fs::remove_file(s.home.join("die")).unwrap();
    let from = s.requests().len();
    s.ask("two").await;
    set_up_then_prompted(&s.calls("codex", from), "new", &["mode=read-only", "model=gpt-a", "reasoning_effort=max"]);
}

/// What the sessions report and whether `session/set_mode` is taken (see `limit_agent.py`).
impl Setup {
    fn modes(&self, control: &Value) {
        std::fs::write(self.home.join("modes.json"), control.to_string()).unwrap();
    }

    /// Stops the host and starts it again, so the next turn loads the stored session.
    async fn reload(&mut self) -> usize {
        let from = self.requests().len();
        self.host.restart(|_| {}).await;
        self.house().await;
        from
    }

    async fn notices(&self, containing: &str) -> usize {
        let history = self.host.call("history", json!({"botId": self.bot})).await;
        let all = history["entries"].as_array().unwrap().iter();
        all.filter(|e| e["kind"] == "notice" && e["data"]["text"].as_str().is_some_and(|t| t.contains(containing)))
            .count()
    }

    /// The text of each prompt `account` was sent from request `from` on.
    fn prompts(&self, account: &str, from: usize) -> Vec<String> {
        let all = self.requests();
        all[from..]
            .iter()
            .filter(|r| r["account"] == account && r["method"] == "session/prompt")
            .map(|r| r["params"]["prompt"][0]["text"].as_str().unwrap().to_owned())
            .collect()
    }
}

fn names(calls: &[(String, String, i64)]) -> Vec<&str> {
    calls.iter().map(|c| c.0.as_str()).collect()
}

const MOVED: &str = "the earlier one had more access";

#[tokio::test]
async fn a_loaded_session_that_is_no_wider_is_kept_though_the_mode_is_refused() {
    let mut s = start(&[], &[]).await;
    s.ask("one").await;
    let own = s.calls("primary", 0).last().unwrap().1.clone();
    s.modes(&json!({"load": "plan", "refuse": true}));
    let from = s.reload().await;
    s.ask("two").await;
    let (loaded, _) = set_up_then_prompted(&s.calls("primary", from), "load", &["mode=default"]);
    assert_eq!(loaded, own);
    assert_eq!(s.notices("so it was dropped").await, 0);
}

/// An engine that can close a session: the wide one is closed and the process goes on.
#[tokio::test]
async fn a_loaded_session_that_is_wider_gets_one_fresh_session_told_the_latest_messages() {
    let mut s = start(&[], &[]).await;
    s.ask("remember the blue door").await;
    let own = s.calls("primary", 0).last().unwrap().1.clone();
    s.modes(&json!({"load": "bypassPermissions", "refuse": true, "close": true}));
    let from = s.reload().await;
    s.ask("two").await;
    let calls = s.calls("primary", from);
    assert_eq!(names(&calls), ["load", "mode=default", "close", "new", "prompt"], "{calls:?}");
    assert_eq!((&calls[0].1, &calls[2].1), (&own, &own));
    assert_eq!(calls[4].2, calls[0].2, "the same process");
    let prompt = &s.prompts("primary", from)[0];
    assert!(prompt.contains(MOVED) && prompt.contains("remember the blue door") && prompt.ends_with("two"), "{prompt}");
    assert_eq!(s.notices("so it was dropped").await, 1);

    // Told once.
    let from = s.requests().len();
    s.ask("three").await;
    assert_eq!(names(&s.calls("primary", from)), ["prompt"]);
    assert!(!s.prompts("primary", from)[0].contains(MOVED));
}

/// An engine that can't close one: the process is stopped, so nothing wakes on the wide session. Codex starts in the
/// agent's mode, and a changed mode starts its process again.
#[tokio::test]
async fn a_wide_session_an_engine_cannot_close_goes_with_its_process_on_codex_too() {
    let mut s = start(&CODEX, &[]).await;
    s.ask("one").await;
    let started = |s: &Setup| s.requests().last().unwrap()["initialMode"].clone();
    assert_eq!(started(&s), "read-only");
    s.modes(&json!({"load": "full-access", "refuse": true}));
    let from = s.reload().await;
    s.ask("two").await;
    let calls = s.calls("codex", from);
    assert_eq!(
        names(&calls),
        ["load", "mode=read-only", "new", "mode=read-only", "model=gpt-a", "reasoning_effort=max", "prompt"]
    );
    assert_ne!(calls[0].2, calls[6].2, "another process");
    assert!(s.prompts("codex", from)[0].contains(MOVED));
    assert_eq!(started(&s), "read-only");

    s.modes(&json!({}));
    std::fs::write(s.home.join("permission"), "acceptEdits").unwrap();
    let from = s.reload().await;
    s.ask("three").await;
    assert_eq!(started(&s), "workspace-write");
    assert!(s.calls("codex", from).iter().any(|c| c.0 == "mode=auto"), "the adapter's own id is still asked for");
}

/// The owner's chat too: a session that is still wider than the agent's mode is never prompted.
#[tokio::test]
async fn an_owners_chat_stops_when_even_a_new_session_is_wider() {
    let s = start(&[], &[]).await;
    s.modes(&json!({"new": "bypassPermissions", "load": "bypassPermissions", "refuse": true}));
    s.ask_and_fail("one").await;
    assert_eq!(names(&s.calls("primary", 0)), ["new", "mode=default"]);
    let said =
        "but the engine would run this chat in bypassPermissions, which allows more, so the request was not run.";
    assert_eq!(s.notices(said).await, 1);

    // A new message is one new attempt, on a session of its own: the refused one is not kept.
    let from = s.requests().len();
    s.ask_and_fail("two").await;
    assert_eq!(names(&s.calls("primary", from)), ["new", "mode=default"]);
    assert_eq!(s.notices(said).await, 2);
}

#[tokio::test]
async fn an_agent_that_exits_on_set_mode_ends_the_start() {
    let mut s = start(&[], &[]).await;
    s.ask("one").await;
    s.modes(&json!({"load": "bypassPermissions", "exit": "primary"}));
    let from = s.reload().await;
    s.ask_and_fail("two").await;
    assert_eq!(names(&s.calls("primary", from)), ["load", "mode=default"], "no prompt, and no new session");
    assert_eq!(s.notices("so it was dropped").await, 0);
}

/// A backup whose mode step fails: its own new session is forgotten, the agent's own is loaded as before.
#[tokio::test]
async fn a_failed_mode_step_on_a_backup_keeps_the_agents_own_session() {
    let entry = "codex@gpt-b";
    let s = start(&[], &[entry]).await;
    s.ask("one").await;
    let own = s.calls("primary", 0).last().unwrap().1.clone();
    s.limit("primary", 3);
    s.modes(&json!({"exit": entry}));
    s.ask_and_fail("two").await;

    s.modes(&json!({}));
    s.unlimit();
    tokio::time::sleep(Duration::from_secs(4)).await;
    let from = s.requests().len();
    s.ask("three").await;
    let (loaded, _) = set_up_then_prompted(&s.calls("primary", from), "load", &[]);
    assert_eq!(loaded, own);
}

/// The main account and the default login's session: the new account's first session is refused as wider. The old id
/// stays, also over a restart of the host, so the session that goes through later is told the earlier messages.
#[tokio::test]
async fn a_refused_session_after_an_account_change_is_still_told_later() {
    let mut s = start(&[], &[]).await;
    s.ask("remember the blue door").await;
    std::fs::write(s.home.join("main"), "claude:home").unwrap();
    s.modes(&json!({"new": "bypassPermissions", "refuse": true}));
    let from = s.reload().await;
    let said = "so the request was not run.";
    for (n, text) in [(1, "one"), (2, "two")] {
        s.ask_and_fail(text).await;
        assert_eq!(s.notices(said).await, n);
        assert_eq!(s.notices("main account changed").await, 0);
    }
    assert_eq!(names(&s.calls("claude:home", from)), ["new", "mode=default", "new", "mode=default"]);

    s.modes(&json!({}));
    let from = s.reload().await;
    s.ask("three").await;
    assert_eq!(names(&s.calls("claude:home", from)), ["new", "prompt"]);
    let prompt = &s.prompts("claude:home", from)[0];
    assert!(prompt.contains("main account changed") && prompt.contains("remember the blue door"), "{prompt}");
    assert_eq!(s.notices("main account changed").await, 1);
}

/// The same when the engine changed and the set-up of the new, non-Claude session failed.
#[tokio::test]
async fn a_failed_setup_after_an_engine_change_is_still_told_later() {
    let mut s = start(&[], &[]).await;
    s.ask("remember the blue door").await;
    for (name, value) in CODEX {
        std::fs::write(s.home.join(name), value).unwrap();
    }
    std::fs::write(s.home.join("die"), "codex").unwrap();
    s.reload().await;
    s.ask_and_fail("one").await;
    assert_eq!(s.notices("main account changed").await, 0);

    std::fs::remove_file(s.home.join("die")).unwrap();
    let from = s.requests().len();
    s.ask("two").await;
    let calls = s.calls("codex", from);
    assert_eq!(names(&calls), ["new", "mode=read-only", "model=gpt-a", "reasoning_effort=max", "prompt"], "{calls:?}");
    let prompt = &s.prompts("codex", from)[0];
    assert!(prompt.contains("main account changed") && prompt.contains("remember the blue door"), "{prompt}");
    assert_eq!(s.notices("main account changed").await, 1);
}
