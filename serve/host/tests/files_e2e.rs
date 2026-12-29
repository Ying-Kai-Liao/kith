//! Generated file publication through real ACP/MCP and authenticated HTTP.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::Child;
use std::time::Duration;

struct Host {
    child: Child,
    home: PathBuf,
    base: String,
    token: String,
}

impl Drop for Host {
    fn drop(&mut self) {
        common::stop(&mut self.child);
        let _ = std::fs::remove_dir_all(&self.home);
        common::forget_home(&self.home);
    }
}

impl Host {
    async fn start() -> Self {
        let home = std::env::temp_dir().join(format!("kith-files-e2e-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&home).unwrap();
        let agents = Self::env(&home);
        let env: Vec<(&str, &str)> = agents.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let (child, base) = common::serve_env(&home, &env).await;
        let mut host = Self { child, home, base, token: String::new() };
        common::read_token(&host.home).trim().clone_into(&mut host.token);
        host
    }

    /// The kith agents' kernel (see `common::agents_env`); the agents' folders are beside the host's data folder, never
    /// inside it: a run's folder in there is the host's secrets (N1), as a real run's never is.
    fn env(home: &std::path::Path) -> Vec<(&'static str, String)> {
        common::agents_env(home)
    }

    async fn restart(&mut self) {
        common::stop(&mut self.child);
        let agents = Self::env(&self.home);
        let env: Vec<(&str, &str)> = agents.iter().map(|(k, v)| (*k, v.as_str())).collect();
        (self.child, self.base) = common::serve_env(&self.home, &env).await;
    }

    /// The folder of the kith agent `name`.
    fn dir(&self, name: &str) -> PathBuf {
        common::agents_dir(&self.home).join(name)
    }

    /// A kith agent `name` running the file fixture, once its bot is there: its id.
    async fn agent(&self, name: &str, fixture: &str) -> String {
        common::agent_bot(&self.base, &self.token, &self.home, name, fixture, "").await
    }

    async fn call(&self, method: &str, body: Value) -> Value {
        let response_result = reqwest::Client::new()
            .post(format!("{}/api/{method}", self.base))
            .bearer_auth(&self.token)
            .json(&body)
            .timeout(Duration::from_secs(10))
            .send()
            .await;
        let response = response_result.unwrap();
        let status = response.status();
        let decoded = response.json().await;
        let value: Value = decoded.unwrap();
        assert!(status.is_success(), "{method}: {value}");
        value
    }
}

async fn ready(host: &Host, bot: &str, expected_files: usize) -> Vec<Value> {
    let waited = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let history = host.call("history", json!({"botId": bot})).await;
            let entries = history["entries"].as_array().unwrap();
            let files = entries.iter().filter(|e| e["data"]["files"].is_array()).count();
            if files == expected_files
                && entries.iter().any(|e| e["data"]["text"] == "The files are ready." && e["data"]["final"] == true)
            {
                return entries.clone();
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    waited.unwrap()
}

#[cfg_attr(
    windows,
    ignore = "the host execs the kernel stand-in tests/fixtures/kernel_agents.py directly and Windows cannot exec a .py (os error 193); returns with retire-python P1-12 (one run path, no Python kernel)"
)]
#[tokio::test]
async fn publishes_all_types_with_final_text_and_survives_restart_workspace_changes_and_threads() {
    use base64::Engine as _;
    let mut host = Host::start().await;
    let cwd = host.dir("files");
    std::fs::create_dir_all(&cwd).unwrap();
    let data = [0, 255, 128, 17].repeat(150_000);
    for (name, bytes) in [
        ("binary.dat", data.clone()),
        (".hidden", vec![13]),
        ("empty", vec![]),
        ("report.pdf", b"%PDF-example".to_vec()),
    ] {
        std::fs::write(cwd.join(name), bytes).unwrap();
    }
    let bot = host.agent("files", "file_agent.py").await;
    let bot = bot.as_str();
    let root = host.call("send", json!({"botId":bot,"text":"share-files"})).await;
    let entries = ready(&host, bot, 4).await;
    let file_entry = entries.iter().find(|e| e["data"]["files"][0]["name"] == "binary.dat").unwrap();
    let entry_id = file_entry["id"].as_str().unwrap();
    let file_id = file_entry["data"]["files"][0]["id"].as_str().unwrap();
    std::fs::remove_file(cwd.join("binary.dat")).unwrap();
    host.restart().await;
    let mut received = Vec::new();
    while received.len() < data.len() {
        let response =
            host.call("readFile", json!({"entryId":entry_id,"fileId":file_id,"offset":received.len()})).await;
        assert_eq!(response["size"], data.len());
        let bytes = base64::engine::general_purpose::STANDARD.decode(response["data"].as_str().unwrap()).unwrap();
        received.extend(bytes);
    }
    assert_eq!(received, data);
    let response_result = reqwest::Client::new()
        .post(format!("{}/api/readFile", host.base))
        .json(&json!({"entryId":entry_id,"fileId":file_id,"offset":0}))
        .send()
        .await;
    let response = response_result.unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
    for body in [
        json!({"entryId":root["entry"]["id"],"fileId":file_id,"offset":0}),
        json!({"entryId":entry_id,"fileId":"../escape","offset":0}),
        json!({"entryId":entry_id,"fileId":file_id,"offset":-1}),
        json!({"entryId":entry_id,"fileId":file_id,"offset":data.len()+1}),
    ] {
        let response_result = reqwest::Client::new()
            .post(format!("{}/api/readFile", host.base))
            .bearer_auth(&host.token)
            .json(&body)
            .send()
            .await;
        let response = response_result.unwrap();
        assert!(!response.status().is_success());
    }
    std::fs::write(cwd.join("binary.dat"), &data).unwrap();
    host.call("send", json!({"botId":bot,"text":"share-files resumed"})).await;
    ready(&host, bot, 8).await;
    assert!(cwd.join("resumed").exists());
    host.call("send", json!({"botId":bot,"text":"share-files in a thread", "threadId":root["entry"]["id"]})).await;
    let waited = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let response = host.call("thread", json!({"botId":bot,"rootId":root["entry"]["id"]})).await;
            let files: Vec<_> = response["entries"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|e| e["data"]["files"].is_array())
                .cloned()
                .collect();
            if files.len() == 4 {
                let file = &files[0];
                host.call("readFile", json!({"entryId":file["id"],"fileId":file["data"]["files"][0]["id"],"offset":0}))
                    .await;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    waited.unwrap();
    std::fs::create_dir_all(host.dir("elsewhere")).unwrap();
    host.call("updateBot", json!({"id": bot, "cwd": host.dir("elsewhere")})).await;
    host.call("readFile", json!({"entryId":entry_id,"fileId":file_id,"offset":0})).await;
    host.call("deleteBot", json!({"botId":bot})).await;
    let response_result = reqwest::Client::new()
        .post(format!("{}/api/readFile", host.base))
        .bearer_auth(&host.token)
        .json(&json!({"entryId":entry_id,"fileId":file_id,"offset":0}))
        .send()
        .await;
    let response = response_result.unwrap();
    assert!(!response.status().is_success());
}

#[cfg_attr(
    windows,
    ignore = "the host execs the kernel stand-in tests/fixtures/kernel_agents.py directly and Windows cannot exec a .py (os error 193); returns with retire-python P1-12 (one run path, no Python kernel)"
)]
#[tokio::test]
async fn rejects_invalid_sources_without_a_file_entry() {
    let host = Host::start().await;
    std::fs::create_dir_all(host.dir("errors")).unwrap();
    let large = std::fs::File::create(host.dir("errors").join("oversized")).unwrap();
    large.set_len(100 * 1024 * 1024 + 1).unwrap();
    let bot = host.agent("errors", "file_agent.py").await;
    let bot = bot.as_str();
    host.call("send", json!({"botId":bot,"text":"invalid-files"})).await;
    ready(&host, bot, 0).await;
    let results: Value =
        serde_json::from_slice(&std::fs::read(host.dir("errors").join("file-results.json")).unwrap()).unwrap();
    assert!(results.as_array().unwrap().iter().all(|r| r["isError"] == true));
}

#[cfg_attr(
    windows,
    ignore = "the host execs the kernel stand-in tests/fixtures/kernel_agents.py directly and Windows cannot exec a .py (os error 193); returns with retire-python P1-12 (one run path, no Python kernel)"
)]
#[tokio::test]
async fn several_paths_publish_one_entry_in_order_and_a_bad_path_publishes_nothing() {
    let host = Host::start().await;
    let cwd = host.dir("multi");
    std::fs::create_dir_all(&cwd).unwrap();
    for (name, bytes) in [("report.pdf", b"%PDF".to_vec()), (".hidden", vec![13]), ("empty", vec![])] {
        std::fs::write(cwd.join(name), bytes).unwrap();
    }
    let bot = host.agent("multi", "file_agent.py").await;
    let bot = bot.as_str();
    host.call("send", json!({"botId":bot,"text":"multi-files"})).await;
    let entries = ready(&host, bot, 1).await;
    let entry = entries.iter().find(|e| e["data"]["files"].is_array()).unwrap();
    let names: Vec<_> =
        entry["data"]["files"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["report.pdf", ".hidden", "empty"]);
    assert_eq!(entry["data"]["text"], "3 files: report.pdf, .hidden, empty");
    let results: Value = serde_json::from_slice(&std::fs::read(cwd.join("file-results.json")).unwrap()).unwrap();
    let results = results.as_array().unwrap();
    assert!(results[0]["isError"] != true, "{results:?}");
    assert_eq!(results[1]["isError"], true);
    assert!(results[1]["content"][0]["text"].as_str().unwrap().contains("missing"));
}

async fn rejected(path: &std::path::Path) {
    let waited = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            // A file that doesn't parse yet is still being written by the agent.
            if let Ok(data) = std::fs::read(path)
                && let Ok(results) = serde_json::from_slice::<Value>(&data)
            {
                assert!(
                    results.as_array().unwrap().iter().all(|result| result["isError"] == true
                        && result["content"][0]["text"].as_str().unwrap().contains("routine's run")),
                    "{results}"
                );
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    waited.unwrap();
}

#[cfg_attr(
    windows,
    ignore = "the host execs the kernel stand-in tests/fixtures/kernel_agents.py directly and Windows cannot exec a .py (os error 193); returns with retire-python P1-12 (one run path, no Python kernel)"
)]
#[tokio::test]
async fn a_group_turn_publishes_in_the_room_and_a_routines_run_publishes_nothing() {
    let host = Host::start().await;
    let bot = host.agent("recipient", "file_agent.py").await;
    let bot = bot.as_str();
    let cwd = host.dir("recipient");
    for name in ["binary.dat", ".hidden", "empty", "report.pdf"] {
        std::fs::write(cwd.join(name), [7]).unwrap();
    }
    let results_path = cwd.join("file-results.json");
    let group = host.call("createBot", json!({"name":"Group", "kind":"group", "members":[bot]})).await;
    host.call("send", json!({"botId":group["bot"]["id"],"text":"share-files"})).await;
    // The count is final only once the room's conversation is over: until then another turn could post more, and a
    // count seen in passing can be gone before the next look.
    let mut history = Value::Null;
    let waited = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            history = host.call("history", json!({"botId":group["bot"]["id"]})).await;
            if !history["conversation"].is_null() && history["conversation"]["state"] != "open" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    let files: Vec<_> =
        history["entries"].as_array().unwrap().iter().filter(|e| e["data"]["files"].is_array()).collect();
    let seen = || {
        format!(
            "{} file entries; history: {history}; the agent's send_file results: {}{}",
            files.len(),
            std::fs::read_to_string(&results_path).unwrap_or_default(),
            common::host_log_tail(&host.home)
        )
    };
    assert!(waited.is_ok(), "the room never finished: {}", seen());
    // Ended by the pass, not by a spent budget.
    assert_eq!(history["conversation"]["endedWhy"], "quiet", "{}", seen());
    assert_eq!(files.len(), 4, "{}", seen());
    host.call("readFile", json!({"entryId":files[0]["id"],"fileId":files[0]["data"]["files"][0]["id"],"offset":0}))
        .await;
    let _ = std::fs::remove_file(&results_path);
    let routine = host
        .call(
            "saveRoutine",
            json!({"botId":bot,"name":"Files","instruction":"share-files","triggers":[{"type":"webhook"}]}),
        )
        .await;
    host.call("runRoutine", json!({"botId":bot,"id":routine["routine"]["id"]})).await;
    rejected(&results_path).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    std::fs::remove_file(&results_path).unwrap();
    // (A delegated ask went through the team tool, which kith agents are never given: nothing delegates to them.)
    let history = host.call("history", json!({"botId":bot})).await;
    assert!(history["entries"].as_array().unwrap().iter().all(|entry| entry["data"]["files"].is_null()));
}

#[cfg_attr(
    windows,
    ignore = "the host execs the kernel stand-in tests/fixtures/kernel_agents.py directly and Windows cannot exec a .py (os error 193); returns with retire-python P1-12 (one run path, no Python kernel)"
)]
#[tokio::test]
async fn files_only_turns_finish_without_duplicate_text_and_input_uploads_still_work() {
    use base64::Engine as _;
    let host = Host::start().await;
    std::fs::create_dir_all(host.dir("files-only")).unwrap();
    for name in ["binary.dat", ".hidden", "empty", "report.pdf"] {
        std::fs::write(host.dir("files-only").join(name), []).unwrap();
    }
    let bot = host.agent("files-only", "file_agent.py").await;
    let bot = bot.as_str();
    let upload_id = uuid::Uuid::new_v4().to_string();
    host.call(
        "upload",
        json!({"botId":bot,"uploadId":upload_id,"name":"input.txt","offset":0,"data":"aGVsbG8=","done":true}),
    )
    .await;
    let sent = host.call("send", json!({"botId":bot,"text":"files-only","attachments":[upload_id]})).await;
    assert_eq!(sent["entry"]["data"]["attachments"][0]["id"], upload_id);
    let response = host.call("readUpload", json!({"botId":bot,"uploadId":upload_id,"offset":0})).await;
    assert_eq!(base64::engine::general_purpose::STANDARD.decode(response["data"].as_str().unwrap()).unwrap(), b"hello");
    let waited = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let history = host.call("history", json!({"botId":bot})).await;
            let final_entries: Vec<_> = history["entries"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|e| e["kind"] == "agent" && e["data"]["final"] == true)
                .collect();
            let sync = common::snapshot(&host.base, &host.token).await;
            if final_entries.len() == 4
                && sync["bots"].as_array().unwrap().iter().any(|b| b["id"] == bot && b["status"] == "idle")
            {
                assert!(final_entries.iter().all(|e| e["data"]["files"].is_array()));
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    waited.unwrap();
}
