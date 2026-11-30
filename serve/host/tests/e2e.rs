//! End to end: a real `kith-serve serve` driving a scripted ACP agent
//! (`fake_agent.py`) through a full turn with an approval in the middle.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code: failing loudly is the point

mod common;

/// The shared wire crypto doubles as this test's device implementation.
use kith_wire::crypto;

use ed25519_dalek::SigningKey;
use futures::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

struct Host {
    child: Child,
    base: String,
    token: String,
    home: PathBuf,
}

impl Drop for Host {
    fn drop(&mut self) {
        common::stop(&mut self.child);
        let _ = std::fs::remove_dir_all(&self.home);
        common::forget_home(&self.home);
    }
}

async fn start_host() -> Host {
    let home = std::env::temp_dir().join(format!("kith-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&home).unwrap();
    let agents = common::agents_env(&home);
    let env: Vec<(&str, &str)> = agents.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let (child, base) = common::serve_env(&home, &env).await;
    let token = common::read_token(&home).trim().to_owned();
    Host { child, base, token, home }
}

/// A kith agent on the scripted agent `tests/fake_agent.py` (it asks to edit a file, then says it is done).
async fn tester(host: &Host) -> String {
    common::agent_bot(&host.base, &host.token, &host.home, "tester", "../fake_agent.py", "").await
}

impl Host {
    async fn call(&self, method: &str, body: Value) -> Value {
        let res = reqwest::Client::new()
            .post(format!("{}/api/{method}", self.base))
            .bearer_auth(&self.token)
            .json(&body)
            .send()
            .await
            .unwrap();
        let status = res.status();
        let v: Value = res.json().await.unwrap();
        assert!(status.is_success(), "{method} failed: {v}");
        v
    }

    /// Polls the bot's history until `pred` matches an entry.
    async fn wait_for(&self, bot: &str, pred: impl Fn(&Value) -> bool) -> Value {
        self.wait_in(bot, None, pred).await
    }

    /// [`Self::wait_for`] in the thread rooted at `thread` (a task's turn runs there), or the main chat.
    async fn wait_in(&self, bot: &str, thread: Option<&Value>, pred: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let h = match thread {
                Some(root) => self.call("thread", json!({"botId": bot, "rootId": root})).await,
                None => self.call("history", json!({"botId": bot})).await,
            };
            if let Some(e) = h["entries"].as_array().unwrap().iter().rev().find(|e| pred(e)) {
                return e.clone();
            }
            assert!(Instant::now() < deadline, "timed out; history: {h}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

#[tokio::test]
async fn health_names_this_binary() {
    let host = start_host().await;
    let health: Value = reqwest::get(format!("{}/health", host.base)).await.unwrap().json().await.unwrap();
    assert!(health["binaryHash"].as_str().is_some_and(|hash| hash.len() == 64));
    // The apps compare it with the path they resolve, which on Windows has no `\\?\` prefix.
    let exe = std::fs::canonicalize(env!("CARGO_BIN_EXE_kith-serve")).unwrap();
    let exe = exe.to_str().unwrap();
    assert_eq!(health["binaryPath"], exe.strip_prefix(r"\\?\").unwrap_or(exe));
}

// SIGTERM is Unix only; Windows stops the host by ending its process.
#[cfg(unix)]
#[tokio::test]
async fn termination_exits_with_an_open_event_stream() {
    let mut host = start_host().await;
    let stream =
        reqwest::Client::new().get(format!("{}/events", host.base)).bearer_auth(&host.token).send().await.unwrap();
    assert!(stream.status().is_success());
    assert!(Command::new("/bin/kill").args(["-TERM", &host.child.id().to_string()]).status().unwrap().success());
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = host.child.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        assert!(Instant::now() < deadline, "open SSE prevented host shutdown");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    drop(stream);
}

#[cfg_attr(
    windows,
    ignore = "the host execs the kernel stand-in tests/fixtures/kernel_agents.py directly and Windows cannot exec a .py (os error 193); returns with retire-python P1-12 (one run path, no Python kernel)"
)]
#[tokio::test]
async fn turn_with_approval_reaches_a_final_reply() {
    if Command::new(common::python()).arg("--version").output().is_err() {
        eprintln!("skipping: Python not available");
        return;
    }
    let host = start_host().await;
    let bot = tester(&host).await;

    host.call("send", json!({"botId": bot, "text": "go", "clientNonce": "n1"})).await;
    // Retrying with the same nonce must not queue a second turn.
    host.call("send", json!({"botId": bot, "text": "go", "clientNonce": "n1"})).await;

    let card = host.wait_for(&bot, |e| e["kind"] == "permission" && e["data"]["status"] == "pending").await;
    assert_eq!(card["data"]["title"], "Edit a.txt");
    let bots = common::snapshot(&host.base, &host.token).await;
    assert_eq!(bots["bots"][0]["status"], "needsInput");

    host.call("respondPermission", json!({"entryId": card["id"], "optionId": "allow"})).await;
    let reply = host.wait_for(&bot, |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert!(reply["data"]["text"].as_str().unwrap().contains("\"allow\""), "{reply}");

    // The narration before the tool call stays out of the chat.
    let history = host.call("history", json!({"botId": bot})).await;
    let entries = history["entries"].as_array().unwrap();
    let finals = entries.iter().filter(|e| e["kind"] == "agent" && e["data"]["final"] == true).count();
    assert_eq!(finals, 1);
    assert_eq!(entries.iter().filter(|e| e["kind"] == "user").count(), 1);
    let tool = entries.iter().find(|e| e["kind"] == "tool").unwrap();
    assert_eq!(tool["data"]["status"], "completed");
    assert_eq!(tool["data"]["diffs"][0]["added"], 1);

    let synced = common::snapshot(&host.base, &host.token).await;
    assert_eq!(synced["bots"][0]["status"], "idle");
    assert_eq!(synced["bots"][0]["unread"], 1);
}

#[cfg_attr(
    windows,
    ignore = "the host execs the kernel stand-in tests/fixtures/kernel_agents.py directly and Windows cannot exec a .py (os error 193); returns with retire-python P1-12 (one run path, no Python kernel)"
)]
#[tokio::test]
async fn a_turn_carries_the_topic_of_the_message_that_started_it() {
    if Command::new(common::python()).arg("--version").output().is_err() {
        eprintln!("skipping: Python not available");
        return;
    }
    let host = start_host().await;
    let bot = tester(&host).await;
    // The test agents run without tasks; a topic is a task thread's, and the owner's words in the main chat have none.
    host.call("updateBot", json!({"id": bot, "tasks": true})).await;

    // The host decides the topic (the task thread's own); the turn's card and reply carry the message's.
    let sent = host.call("send", json!({"botId": bot, "text": "go"})).await;
    let topic = sent["entry"]["topicId"].clone();
    assert!(topic.as_str().is_some_and(|t| !t.is_empty()), "the first message has a topic: {sent}");
    let root = sent["entry"]["id"].clone();
    let card = host.wait_in(&bot, Some(&root), |e| e["kind"] == "permission" && e["data"]["status"] == "pending").await;
    assert_eq!(card["topicId"], topic, "a card raised in the turn: {card}");
    host.call("respondPermission", json!({"entryId": card["id"], "optionId": "allow"})).await;
    let reply = host.wait_in(&bot, Some(&root), |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(reply["topicId"], topic, "the reply: {reply}");

    // A new task is a new turn with a topic of its own; the first turn's never stamps it.
    let sent = host.call("send", json!({"botId": bot, "text": "again", "newTask": true})).await;
    let second = sent["entry"]["topicId"].clone();
    assert!(second.is_string(), "the second message has a topic: {sent}");
    assert_ne!(second, topic, "a new task, a new topic");
    let root2 = sent["entry"]["id"].clone();
    let card2 = host
        .wait_in(&bot, Some(&root2), |e| {
            e["kind"] == "permission" && e["data"]["status"] == "pending" && e["id"] != card["id"]
        })
        .await;
    assert_eq!(card2["topicId"], second, "the second turn's card: {card2}");
}

#[tokio::test]
async fn rejects_requests_without_the_token() {
    let host = start_host().await;
    let res = reqwest::Client::new().post(format!("{}/api/hello", host.base)).json(&json!({})).send().await.unwrap();
    assert_eq!(res.status(), 401);
    let res = reqwest::Client::new()
        .post(format!("{}/api/hello", host.base))
        .bearer_auth("wrong")
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 401);
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// A phone talking to the host over the direct E2E channel.
struct Phone {
    ws: Ws,
    sealer: crypto::Sealer,
    opener: crypto::Opener,
}

enum Frame {
    Inner(Value),
    Closed(u16),
}

impl Phone {
    /// Connects and completes the handshake, verifying the host against the pinned `sk`.
    async fn connect(host: &Host, key: &SigningKey, sk: &[u8; 32], pair: bool) -> Self {
        let url = format!("{}/channel?v=1", host.base.replace("http://", "ws://"));
        let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
        let cid = crypto::computer_id_raw(sk);
        let dk = key.verifying_key().to_bytes();
        let ek = x25519_dalek::StaticSecret::from(crypto::random::<32>());
        let ek_pub = crypto::x25519_pub(&ek);
        let n = crypto::random::<32>();
        let sig = crypto::sign(key, &crypto::hs1_input(crypto::Labels::Kith, &cid, &dk, &ek_pub, &n));
        let hello = json!({"t": "hello", "v": 1, "dk": crypto::b64(&dk), "ek": crypto::b64(&ek_pub),
            "n": crypto::b64(&n), "sig": crypto::b64(&sig), "pair": pair});
        ws.send(hello.to_string().into()).await.unwrap();
        let welcome: Value = serde_json::from_str(ws.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
        assert_eq!(welcome["t"], "welcome", "{welcome}");
        let ek_h: [u8; 32] = crypto::unb64_n(welcome["ek"].as_str().unwrap()).unwrap();
        let th = crypto::transcript_hash(crypto::Labels::Kith, &cid, &dk, &ek_pub, &n, &ek_h);
        crypto::verify(sk, &th, &crypto::unb64_n(welcome["sig"].as_str().unwrap()).unwrap()).unwrap();
        let keys = crypto::channel_keys(crypto::Labels::Kith, &crypto::x25519(&ek, &ek_h).unwrap(), &th);
        Self {
            ws,
            sealer: crypto::Sealer::new(crypto::Labels::Kith, keys.d2h),
            opener: crypto::Opener::new(crypto::Labels::Kith, keys.h2d, 16 << 20),
        }
    }

    async fn send(&mut self, v: Value) {
        for f in self.sealer.seal(v.to_string().as_bytes()).unwrap() {
            self.ws.send(f.to_string().into()).await.unwrap();
        }
    }

    async fn recv(&mut self) -> Frame {
        use tokio_tungstenite::tungstenite::Message;
        loop {
            let msg = tokio::time::timeout(Duration::from_secs(20), self.ws.next()).await.expect("host answers");
            match msg.unwrap().unwrap() {
                Message::Text(t) => {
                    let f: Value = serde_json::from_str(t.as_str()).unwrap();
                    if let Some(bytes) = self.opener.open(&f).unwrap() {
                        return Frame::Inner(serde_json::from_slice(&bytes).unwrap());
                    }
                }
                Message::Close(c) => return Frame::Closed(c.map_or(1005, |c| c.code.into())),
                _ => {}
            }
        }
    }

    async fn inner(&mut self) -> Value {
        match self.recv().await {
            Frame::Inner(v) => v,
            Frame::Closed(code) => panic!("closed with {code}"),
        }
    }

    async fn call(&mut self, id: u64, m: &str, b: Value) -> Value {
        self.send(json!({"id": id, "m": m, "b": b})).await;
        loop {
            let v = self.inner().await;
            if v["id"] == id && v.get("ev").is_none() {
                assert!(v["ok"].is_object(), "{m}: {v}");
                return v["ok"].clone();
            }
        }
    }
}

fn query_param(url: &str, name: &str) -> String {
    url.split(['?', '&']).find_map(|p| p.strip_prefix(&format!("{name}="))).unwrap().to_owned()
}

#[cfg_attr(
    windows,
    ignore = "the host execs the kernel stand-in tests/fixtures/kernel_agents.py directly and Windows cannot exec a .py (os error 193); returns with retire-python P1-12 (one run path, no Python kernel)"
)]
#[tokio::test]
async fn phone_pairs_and_chats_over_the_direct_channel() {
    if Command::new(common::python()).arg("--version").output().is_err() {
        eprintln!("skipping: Python not available");
        return;
    }
    let host = start_host().await;
    let old = tokio_tungstenite::connect_async(format!("{}/channel?v=2", host.base.replace("http://", "ws://"))).await;
    let Err(tokio_tungstenite::tungstenite::Error::Http(res)) = old else {
        panic!("an unknown version must be refused")
    };
    assert_eq!(res.status(), 426);

    let qr = host.call("pairing", json!({})).await;
    let url = qr["pairingUrl"].as_str().unwrap();
    let sk: [u8; 32] = crypto::unb64_n(&query_param(url, "sk")).unwrap();
    assert_eq!(query_param(url, "id"), crypto::computer_id(&sk));
    let key = SigningKey::from_bytes(&crypto::random());

    let mut phone = Phone::connect(&host, &key, &sk, true).await;
    let code = query_param(url, "code");
    phone.send(json!({"id": 1, "m": "pair", "b": {"code": code, "name": "Test iPhone", "platform": "ios"}})).await;
    assert_eq!(phone.inner().await["ok"]["computerId"], crypto::computer_id(&sk));
    assert!(matches!(phone.recv().await, Frame::Closed(4100)));

    let mut phone = Phone::connect(&host, &key, &sk, false).await;
    let hello = phone.call(1, "hello", json!({})).await;
    assert_eq!(hello["boxKey"], query_param(url, "bk"));
    // Phones check themselves against it (docs/reference/compatibility.md).
    assert!(hello["protocol"].as_u64().is_some_and(|v| v >= 1));
    assert!(hello["minProtocol"].as_u64().is_some_and(|v| v >= 1));
    let bot = tester(&host).await;
    phone.send(json!({"id": 3, "sub": "events", "b": {"since": 0, "client": "ios"}})).await;
    assert_eq!(phone.inner().await["ev"]["type"], "hello");
    phone.call(4, "send", json!({"botId": bot, "text": "go", "clientNonce": "n1"})).await;
    loop {
        let v = phone.inner().await;
        let e = &v["ev"]["entry"];
        // The agent asks first: no host-side auto-approval any more, so the card is answered.
        if v["id"] == 3 && e["kind"] == "permission" && e["data"]["status"] == "pending" {
            host.call("respondPermission", json!({"entryId": e["id"], "optionId": "allow"})).await;
        }
        if v["id"] == 3 && e["kind"] == "agent" && e["data"]["final"] == true {
            assert!(e["data"]["text"].as_str().unwrap().starts_with("Done"), "{e}");
            break;
        }
    }

    let devices = host.call("devices", json!({})).await;
    assert_eq!(devices["devices"][0]["name"], "Test iPhone");
    assert_eq!(devices["devices"][0]["connected"], true);
}

#[cfg_attr(
    windows,
    ignore = "the host execs the kernel stand-in tests/fixtures/kernel_agents.py directly and Windows cannot exec a .py (os error 193); returns with retire-python P1-12 (one run path, no Python kernel)"
)]
/// What is left of "personal workspaces": a room has no folder of its own, and deleting a kith agent's bot never
/// touches the agent's folder (the agent is the kernel's, not the host's).
#[tokio::test]
async fn a_room_has_no_workspace_and_deleting_an_agents_bot_keeps_its_files() {
    let host = start_host().await;
    let bot = tester(&host).await;
    let dir = common::agents_dir(&host.home).join("tester");
    std::fs::write(dir.join("keep.txt"), "persistent output").unwrap();
    let group = host.call("createBot", json!({"name": "Group", "kind": "group", "members": [bot]})).await;
    assert_eq!(group["bot"]["cwd"], "");
    assert_eq!(group["bot"]["managedWorkspace"], false);
    // The host removes a bot's own folders on a background task: give it one to remove, and wait for that before
    // checking the agent's files are still there.
    let shared = host.home.join("bots").join(&bot).join("files");
    std::fs::create_dir_all(&shared).unwrap();
    host.call("deleteBot", json!({"botId": bot})).await;
    for _ in 0..100 {
        if !shared.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!shared.exists(), "the deleted bot's own folder goes");
    assert!(dir.join("keep.txt").is_file(), "deleting a bot must retain its files");
}

// ---------- wire shape snapshot (docs/reference/compatibility.md) ----------

/// Snapshot of what clients decode: field paths and JSON types of `hello` and the event
/// stream after a full turn. Values aren't kept, only the shape.
const WIRE_SHAPE: &str = "tests/fixtures/wire-shape.json";
/// Re-records the snapshot (refused while a field is removed or retyped without a new `minProtocol`).
const UPDATE_ENV: &str = "KITH_SERVE_UPDATE_WIRE_SHAPE";
/// Depends on the machine (installed harnesses, displays, addresses, local usage), not the code.
const MACHINE_DEPENDENT: [&str; 4] = ["backends", "screen", "urls", "usage"];

fn json_type(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// Every field path under `v` with its type; array elements merge under `[]`.
fn shape(v: &Value, path: &str, out: &mut std::collections::BTreeMap<String, String>) {
    out.insert(path.to_owned(), json_type(v).to_owned());
    match v {
        Value::Object(map) => {
            for (k, child) in map {
                if !MACHINE_DEPENDENT.contains(&k.as_str()) {
                    shape(child, &format!("{path}.{k}"), out);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                shape(item, &format!("{path}[]"), out);
            }
        }
        _ => {}
    }
}

/// The shape of a stream event, keyed by its type (and an entry's kind: their data differ).
fn event_shape(ev: &Value, out: &mut std::collections::BTreeMap<String, String>) {
    let ty = ev["type"].as_str().unwrap_or("?");
    let key = match ev["entry"]["kind"].as_str() {
        Some(kind) if ty == "entry" => format!("event:entry({kind})"),
        _ => format!("event:{ty}"),
    };
    shape(ev, &key, out);
}

/// What changed between the recorded and the current shape: (breaking, additions).
/// A field that was `null` on either side can't be judged by its type.
fn shape_diff(
    recorded: &std::collections::BTreeMap<String, String>,
    current: &std::collections::BTreeMap<String, String>,
) -> (Vec<String>, Vec<String>) {
    let mut breaking = vec![];
    for (path, ty) in recorded {
        match current.get(path) {
            None => breaking.push(format!("removed {path} ({ty})")),
            Some(now) if now != ty && now != "null" && ty != "null" => {
                breaking.push(format!("retyped {path}: {ty} → {now}"));
            }
            Some(_) => {}
        }
    }
    let added = current
        .iter()
        .filter(|(path, ty)| recorded.get(*path).is_none_or(|old| old == "null" && *ty != "null"))
        .map(|(path, ty)| format!("{path} ({ty})"))
        .collect();
    (breaking, added)
}

#[test]
fn shape_diff_tells_breaking_from_additive() {
    let map = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
    let recorded = map(&[("a", "object"), ("a.x", "string"), ("a.y", "null"), ("a.z", "number")]);
    let current = map(&[("a", "object"), ("a.x", "number"), ("a.y", "string"), ("a.w", "bool")]);
    let (breaking, added) = shape_diff(&recorded, &current);
    assert_eq!(breaking, ["retyped a.x: string → number", "removed a.z (number)"]);
    assert_eq!(added, ["a.w (bool)", "a.y (string)"]);
}

/// Reads the event stream's catch-up until it goes quiet.
async fn catch_up(host: &Host) -> Vec<Value> {
    let res = reqwest::Client::new()
        .get(format!("{}/events?since=0&client=test", host.base))
        .bearer_auth(&host.token)
        .send()
        .await
        .unwrap();
    let mut body = res.bytes_stream();
    let (mut buf, mut events) = (String::new(), vec![]);
    while let Ok(Some(Ok(chunk))) = tokio::time::timeout(Duration::from_millis(1500), body.next()).await {
        buf.push_str(&String::from_utf8_lossy(&chunk));
        while let Some(i) = buf.find('\n') {
            let line: String = buf.drain(..=i).collect();
            if let Some(data) = line.trim_end().strip_prefix("data:")
                && let Ok(v) = serde_json::from_str::<Value>(data.trim_start())
            {
                events.push(v);
            }
        }
    }
    events
}

#[cfg_attr(
    windows,
    ignore = "the host execs the kernel stand-in tests/fixtures/kernel_agents.py directly and Windows cannot exec a .py (os error 193); returns with retire-python P1-12 (one run path, no Python kernel)"
)]
/// Older apps read what the host sends: a removed or retyped field breaks them. This fails
/// until the field is kept, or `MIN_PROTOCOL` is raised the two-release way and the snapshot
/// re-recorded. New fields only need recording (`KITH_SERVE_UPDATE_WIRE_SHAPE=1`).
#[tokio::test]
async fn wire_shape_matches_the_snapshot() {
    if Command::new(common::python()).arg("--version").output().is_err() {
        eprintln!("skipping: Python not available");
        return;
    }
    let mut host = start_host().await;
    // A host-native row an old release left (nothing can make one now): it keeps `needsKithAgent` and `hello.nativeBots`
    // on the wire, which older apps read.
    common::stop(&mut host.child);
    let db = rusqlite::Connection::open(host.home.join("serve.db")).unwrap();
    let config =
        json!({"id": "old-native", "name": "Old", "backend": "custom", "command": "unused", "cwd": "", "tasks": false});
    db.execute("INSERT INTO bots(id, rev, deleted, config) VALUES ('old-native', 1, 0, ?1)", [config.to_string()])
        .unwrap();
    drop(db);
    let agents = common::agents_env(&host.home);
    let env: Vec<(&str, &str)> = agents.iter().map(|(k, v)| (*k, v.as_str())).collect();
    (host.child, host.base) = common::serve_env(&host.home, &env).await;
    host.token = common::read_token(&host.home).trim().to_owned();
    let bot = tester(&host).await;
    host.call("send", json!({"botId": bot, "text": "go", "clientNonce": "n1"})).await;
    let card = host.wait_for(&bot, |e| e["kind"] == "permission" && e["data"]["status"] == "pending").await;
    host.call("respondPermission", json!({"entryId": card["id"], "optionId": "allow"})).await;
    host.wait_for(&bot, |e| e["kind"] == "agent" && e["data"]["final"] == true).await;

    let hello = host.call("hello", json!({})).await;
    let min_protocol = hello["minProtocol"].as_u64().unwrap();
    let mut current = std::collections::BTreeMap::new();
    shape(&hello, "hello", &mut current);
    for ev in catch_up(&host).await {
        event_shape(&ev, &mut current);
    }
    assert!(current.keys().any(|k| k.starts_with("event:entry(tool)")), "the turn's entries are missing");

    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(WIRE_SHAPE);
    let recorded: Value = std::fs::read_to_string(&file).map_or(Value::Null, |s| serde_json::from_str(&s).unwrap());
    let recorded_shapes: std::collections::BTreeMap<String, String> =
        serde_json::from_value(recorded["shapes"].clone()).unwrap_or_default();
    let (breaking, added) = shape_diff(&recorded_shapes, &current);
    let floor_raised = recorded["minProtocol"].as_u64() != Some(min_protocol);
    assert!(
        breaking.is_empty() || floor_raised,
        "Older apps would break: {breaking:#?}\nKeep these fields, or follow the two-release rule \
         in docs/reference/compatibility.md: raise MIN_PROTOCOL (host/src/compat.rs) once the \
         apps on that protocol are out, then re-record with {UPDATE_ENV}=1 cargo test --test e2e wire_shape"
    );
    if std::env::var_os(UPDATE_ENV).is_some() {
        let json = json!({"minProtocol": min_protocol, "shapes": current});
        std::fs::write(&file, serde_json::to_string_pretty(&json).unwrap() + "\n").unwrap();
        return;
    }
    assert!(
        breaking.is_empty() && added.is_empty() && !floor_raised,
        "The wire shape changed.\nAdded: {added:#?}\nRemoved or retyped (minProtocol was raised): {breaking:#?}\n\
         Record it with {UPDATE_ENV}=1 cargo test --test e2e wire_shape"
    );
}
