//! What a new account's session is told of the conversation (the backup, account-change and recovery prefaces) follows
//! the room's reading rules: a turn that may not read a line is not handed it by a preface either. The agent is
//! `limit_agent.py` behind a stub kernel, as in `backups_e2e.rs`; a stay of a person in the room is written straight
//! into the host's database (the rig has no authority to grant `addRoomPerson` against), as in `hq_e2e.rs`.
//! Synthetic text only.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::host::Host;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct Setup {
    host: Host,
    home: PathBuf,
    bot: String,
    /// The agent's name, for an @-mention.
    name: String,
}

fn now() -> i64 {
    i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()).unwrap()
}

async fn start(chain: &[&str]) -> Setup {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let home = std::env::temp_dir().join(format!("kith-preface-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&home).unwrap();
    let acp = common::python_agent(&fixtures.join("limit_agent.py"));
    let auth = home.join("auth.json").to_string_lossy().into_owned();
    let host = Host::start_env(&[
        ("KITH_KERNEL_BIN", &fixtures.join("stub_hq.py").to_string_lossy()),
        ("STUB_HQ_HOME", &home.to_string_lossy()),
        ("KITH_SERVE_HQ_ACP_COMMAND", &acp),
        // `ann` may use the agent: a room person's turn asks the authority live.
        ("KITH_AUTH", &auth),
        ("STUB_AUTH_ALLOW", "ann"),
    ])
    .await;
    let chain: Vec<Value> = chain
        .iter()
        .map(|id| {
            let (harness, account) = id.split_once(':').map_or((*id, None), |(h, a)| (h, Some(a)));
            json!({"id": id, "harness": harness, "account": account, "kind": "subscription", "ready": true})
        })
        .collect();
    std::fs::write(home.join("chain.json"), json!(chain).to_string()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let house = loop {
        if let Some(bot) = host.roster().await.into_iter().find(|b| b["hqAgent"] == "house") {
            break bot;
        }
        assert!(Instant::now() < deadline, "house never appeared");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    let id = house["id"].as_str().unwrap().to_owned();
    host.call("updateBot", json!({"id": id, "tasks": false})).await;
    Setup { host, home, bot: id, name: house["name"].as_str().unwrap().to_owned() }
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

impl Setup {
    fn limit(&self, account: &str, limit: Option<Value>) {
        let path = self.home.join("limits.json");
        let mut all: serde_json::Map<String, Value> =
            std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        match limit {
            Some(limit) => all.insert(account.to_owned(), limit),
            None => all.remove(account),
        };
        std::fs::write(path, Value::Object(all).to_string()).unwrap();
    }

    /// The prompts `account` got, oldest first.
    fn prompts(&self, account: &str) -> Vec<String> {
        let text = std::fs::read_to_string(self.home.join("requests.jsonl")).unwrap_or_default();
        text.lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .filter(|r| r["account"] == account && r["method"] == "session/prompt")
            .map(|r| {
                let blocks = r["params"]["prompt"].as_array().unwrap();
                blocks.iter().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n")
            })
            .collect()
    }

    /// A room of the agent.
    async fn room(&self) -> String {
        let group = self.host.call("createBot", json!({"name": "Room", "kind": "group", "members": [self.bot]})).await;
        group["bot"]["id"].as_str().unwrap().to_owned()
    }

    async fn finals(&self, chat: &str) -> usize {
        let history = self.host.call("history", json!({"botId": chat})).await;
        let all = history["entries"].as_array().unwrap().iter();
        all.filter(|e| e["kind"] == "agent" && e["data"]["final"] == true).count()
    }

    /// Sends `text` to `chat` (one round of the room's conversation) and waits for one more final reply.
    async fn say(&self, chat: &str, text: &str) {
        let before = self.finals(chat).await;
        let nonce = uuid::Uuid::new_v4().to_string();
        self.host.call("send", json!({"botId": chat, "text": text, "clientNonce": nonce, "budget": 1})).await;
        let deadline = Instant::now() + Duration::from_secs(30);
        while self.finals(chat).await <= before {
            assert!(Instant::now() < deadline, "no answer to {text:?}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.host.home.join("serve.db")).unwrap()
    }

    /// A stay of `person` in `room`, open.
    fn join(&self, room: &str, person: &str, gen_: i64) {
        self.db()
            .execute(
                "INSERT INTO room_people(room, person, joined_gen, left_gen) VALUES(?1, ?2, ?3, NULL)",
                rusqlite::params![room, person, gen_],
            )
            .unwrap();
    }

    fn leave(&self, room: &str, person: &str, gen_: i64) {
        self.db()
            .execute(
                "UPDATE room_people SET left_gen = ?3 WHERE room = ?1 AND person = ?2",
                rusqlite::params![room, person, gen_],
            )
            .unwrap();
    }
}

fn limited(resets_in: i64) -> Value {
    json!({"kind": "rate_limit", "resetsAt": now() + resets_in, "via": "both"})
}

/// The preface of `prompt`: from its "[Kith]" line to the sentence that hands over to what follows.
fn preface(prompt: &str) -> String {
    let from = prompt.find("[Kith]").unwrap_or_else(|| panic!("no preface in {prompt}"));
    let tail = &prompt[from..];
    let end = tail.find("below.").map_or(tail.len(), |i| i + "below.".len());
    tail[..end].to_owned()
}

#[tokio::test]
async fn a_backup_in_a_room_is_not_told_what_was_said_before_a_person_joined() {
    let s = start(&["claude:work"]).await;
    let room = s.room().await;
    s.say(&room, "before-join one").await;
    s.join(&room, "ann", 1_000_000);
    s.limit("primary", Some(limited(3600)));

    s.say(&room, &format!("@{} after-join two", s.name)).await;

    let prompts = s.prompts("claude:work");
    let first = prompts.first().expect("the turn moved to the backup");
    let told = preface(first);
    assert!(!told.contains("before-join one") && !first.contains("before-join one"), "{first}");
    assert!(told.contains("backup account"), "{told}");
}

#[tokio::test]
async fn an_account_change_after_the_last_person_left_is_not_told_what_they_wrote() {
    let s = start(&[]).await;
    let room = s.room().await;
    s.say(&room, "owner-time one").await;
    s.join(&room, "ann", 1_000_000);
    s.say(&room, &format!("@{} person-time two", s.name)).await;
    s.leave(&room, "ann", 2_000_000);
    s.host.call("accountSet", json!({"agent": "house", "account": "claude:home"})).await;

    s.say(&room, "owner-time three").await;

    let prompts = s.prompts("claude:home");
    let told = preface(prompts.first().expect("the owner's turn ran on the new account"));
    assert!(told.contains("main account changed"), "{told}");
    assert!(
        told.contains("User: owner-time one"),
        "what the owner may read is still told, named as the room names it: {told}"
    );
    assert!(told.contains("house (you): answered by primary"), "{told}");
    assert!(told.ends_with("Continue from the prompt below."), "{told}");
    assert!(!told.contains("person-time two"), "{told}");
}

#[tokio::test]
async fn the_own_account_coming_back_is_not_told_what_a_person_wrote_in_between() {
    let s = start(&["claude:work"]).await;
    let room = s.room().await;
    s.say(&room, "owner-time one").await;
    s.limit("primary", Some(limited(8)));
    s.say(&room, "owner-time two").await;
    s.join(&room, "ann", 1_000_000);
    // The person's own turn is the backup's too, so the owner's account has no reply of its own after "one".
    s.say(&room, &format!("@{} person-time three", s.name)).await;
    s.leave(&room, "ann", 2_000_000);
    s.limit("primary", None);
    tokio::time::sleep(Duration::from_secs(9)).await;

    s.say(&room, "owner-time four").await;

    let owner_turn = s.prompts("primary");
    let told = preface(owner_turn.last().expect("the owner's turn ran on its own account"));
    assert!(told.contains("a backup account answered here"), "{told}");
    assert!(told.contains("owner-time two"), "{told}");
    assert!(!told.contains("person-time three"), "{told}");
    assert_eq!(told.matches("answered by claude:work").count(), 1, "only the backup's answer to the owner: {told}");
}

#[tokio::test]
async fn a_one_to_one_chats_preface_still_carries_the_latest_messages_in_the_same_words() {
    let s = start(&["claude:work"]).await;
    s.say(&s.bot, "plain one").await;
    s.limit("primary", Some(limited(3600)));

    s.say(&s.bot, "plain two").await;

    let told = preface(&s.prompts("claude:work")[0]);
    assert_eq!(
        told,
        "[Kith] You are picking this conversation up on a backup account: the usual one is out of usage. The latest \
         messages, oldest first:\nthe user: \"plain one\"\nyou: \"answered by primary\"\nContinue from the user's message below."
    );
}
