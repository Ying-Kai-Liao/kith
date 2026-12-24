//! A guest's routine tools against a fake host on a socket: who is offered them, what is sent, and that their words name
//! nothing of the owner's.
#![allow(clippy::unwrap_used)]

use super::person_routine;
use super::{Env, run};
use serde_json::{Value, json};
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};

fn world(name: &str) -> PathBuf {
    let root = PathBuf::from(format!("/tmp/kpr-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn host(path: &Path, reply: &'static str) -> std::thread::JoinHandle<Value> {
    let l = UnixListener::bind(path).unwrap();
    std::thread::spawn(move || {
        let (s, _) = l.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&s).read_line(&mut line).unwrap();
        (&s).write_all(reply.as_bytes()).unwrap();
        serde_json::from_str(&line).unwrap()
    })
}

const CHAT: [(&str, &str); 4] = [
    ("KITH_PERSON", "sam"),
    ("KITH_RUN_TOKEN", "run-tok"),
    ("KITH_RUN_SOCKET", "/nowhere"),
    ("KITH_RUN_ROUTINES", "key-1"),
];

fn chat(sock: &Path) -> Env {
    let mut vars = CHAT;
    vars[2].1 = sock.to_str().unwrap();
    Env::with(&vars)
}

fn lines(env: &Env, method: &str, params: Value) -> Value {
    let input = format!(
        "{}\n",
        json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
    );
    let (mut out, mut err) = (Vec::new(), Vec::new());
    run(
        &["--kernel".into(), "/nowhere".into()],
        env,
        &mut input.as_bytes(),
        &mut out,
        &mut err,
    );
    serde_json::from_slice(&out).unwrap()
}

fn listed(env: &Env) -> Vec<Value> {
    let all = lines(env, "tools/list", json!({}))["result"]["tools"]
        .as_array()
        .unwrap()
        .clone();
    all.into_iter()
        .filter(|t| t["name"].as_str().unwrap().starts_with("routine"))
        .collect()
}

fn said(env: &Env, name: &str, args: Value) -> String {
    let v = lines(env, "tools/call", json!({"name": name, "arguments": args}));
    v["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn only_a_persons_own_chat_is_offered_them() {
    let names: Vec<_> = listed(&Env::with(&CHAT))
        .iter()
        .map(|t| t["name"].clone())
        .collect();
    assert_eq!(names, ["routine_add", "routines", "routine_remove"]);
    for (name, value) in [
        // a helper or a scheduled run holds the token and no key
        ("KITH_RUN_ROUTINES", ""),
        ("KITH_RUN_TOKEN", ""),
        ("KITH_PERSON", "room-grp1-9"),
        ("KITH_PERSON", ""),
    ] {
        let vars = CHAT.map(|(k, v)| (k, if k == name { value } else { v }));
        let env = Env::with(&vars);
        assert!(!person_routine::available(&env), "{name}={value}");
        assert!(listed(&env).is_empty(), "{name}={value}");
        assert_eq!(
            said(&env, "routines", json!({})),
            "Routines are not available to this run."
        );
    }
}

#[test]
fn their_words_name_nothing_of_the_owners() {
    let words = serde_json::to_string(&person_routine::defs())
        .unwrap()
        .to_lowercase();
    for banned in ["kith", "owner", "agent", "mac", "~/", "/users/", "sydney"] {
        assert!(!words.contains(banned), "{banned}: {words}");
    }
    assert!(words.contains("arrive in this chat"));
}

#[test]
fn a_call_carries_the_key_and_drops_who() {
    let dir = world("add");
    let sock = dir.join("h.sock");
    let seen = host(
        &sock,
        "{\"ok\":true,\"id\":\"plants\",\"replaced\":false}\n",
    );
    let out = said(
        &chat(&sock),
        "routine_add",
        json!({"task": "water", "cron": "0 8 * * *", "tz": "Europe/Paris", "id": "plants",
               "person": "amy", "agent": "other", "caller": {"person": "amy"}}),
    );
    assert_eq!(
        out,
        "Routine plants set. Its results will arrive in this chat."
    );
    assert_eq!(
        seen.join().unwrap(),
        json!({"token": "run-tok", "method": "routineAdd", "key": "key-1", "task": "water", "cron": "0 8 * * *",
               "tz": "Europe/Paris", "id": "plants"})
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_refusal_is_the_hosts_sentence_and_a_list_reads_as_words() {
    let dir = world("list");
    let sock = dir.join("h.sock");
    let seen = host(
        &sock,
        "{\"ok\":false,\"reason\":\"off\",\"detail\":\"routines are not turned on for you\"}\n",
    );
    assert_eq!(
        said(&chat(&sock), "routines", json!({})),
        "Not listed: routines are not turned on for you."
    );
    seen.join().unwrap();
    std::fs::remove_file(&sock).unwrap();
    let seen = host(
        &sock,
        "{\"ok\":true,\"routines\":[{\"id\":\"plants\",\"name\":\"Plants\",\"paused\":false,\"next\":1800000000000,\
         \"schedule\":{\"type\":\"cron\",\"expr\":\"0 8 * * *\",\"tz\":\"Europe/Paris\"},\"last\":{\"state\":\"done\"}}]}\n",
    );
    assert_eq!(
        said(&chat(&sock), "routines", json!({})),
        "1 routine(s):\n- plants (cron 0 8 * * * Europe/Paris, next 2027-01-15 08:00 UTC, last run done): Plants"
    );
    seen.join().unwrap();
    let _ = std::fs::remove_dir_all(dir);
}
