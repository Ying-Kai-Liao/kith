//! What a chat on Codex is set to, end to end: the mode, the model and the effort of the launch this start uses reach
//! the session it prompts, after `session/new` and after `session/load`, across a restart and a move between accounts
//! and engines. The kernel is the stub `kith`; the agent is `limit_agent.py`, a stand-in for the adapters.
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
