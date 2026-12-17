//! The routine tools against a fake host on a socket: the body they send (and what they drop), who is offered them, and the
//! sentences they answer with.
#![allow(clippy::unwrap_used)]

use super::routine;
use super::{Env, run};
use serde_json::{Map, Value, json};
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixListener;
use std::path::Path;

fn world(name: &str) -> std::path::PathBuf {
    let root = std::path::PathBuf::from(format!("/tmp/krt-{}-{name}", std::process::id()));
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

fn owner(sock: &Path) -> Env {
    Env::with(&[
        ("KITH_ASK_TOKEN", "ask-tok"),
        ("KITH_ASK_SOCKET", sock.to_str().unwrap()),
    ])
}

fn call(name: &str, args: &Value) -> String {
    format!(
        "{}\n",
        json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}})
    )
}

fn said(out: &str) -> String {
    let v: Value = serde_json::from_str(out.lines().next().unwrap()).unwrap();
    v["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[allow(clippy::needless_pass_by_value)]
fn body(v: Value) -> Result<Map<String, Value>, String> {
    routine::create_body(v.as_object().unwrap())
}

#[test]
fn the_body_carries_only_a_schedule_a_task_and_labels() {
    let got = body(json!({
        "cron": "0 9 * * 1-5", "tz": "Australia/Sydney", "task": " check mail ", "name": "Mail", "id": "mail-1", "timeout": 600,
        "agent": "devops", "person": "sam", "harness": "claude", "model": "opus", "effort": "high",
        "webhook": "x", "event": "y"
    }))
    .unwrap();
    assert_eq!(
        Value::Object(got),
        json!({"cron": "0 9 * * 1-5", "tz": "Australia/Sydney", "task": "check mail", "name": "Mail", "id": "mail-1", "timeout": 600})
    );
}

#[test]
fn exactly_one_schedule_is_required() {
    assert!(
        body(json!({"task": "t"}))
            .unwrap_err()
            .contains("exactly one schedule")
    );
    assert!(
        body(json!({"task": "t", "cron": "* * * * *", "every": 600}))
            .unwrap_err()
            .contains("exactly one schedule")
    );
    assert_eq!(
        body(json!({"task": "t", "every": 600})).unwrap()["every"],
        600
    );
    assert!(
        body(json!({"cron": "* * * * *"}))
            .unwrap_err()
            .contains("task")
    );
}

#[test]
fn a_once_time_is_epoch_ms_or_iso_with_an_offset() {
    let ms = 1_796_000_000_000_i64;
    assert_eq!(body(json!({"task": "t", "at": ms})).unwrap()["at"], ms);
    assert_eq!(
        body(json!({"task": "t", "at": "2026-12-09T09:00:00+11:00"})).unwrap()["at"],
        chrono::DateTime::parse_from_rfc3339("2026-12-08T22:00:00Z")
            .unwrap()
            .timestamp_millis()
    );
    assert!(
        body(json!({"task": "t", "at": 1_796_000_000}))
            .unwrap_err()
            .contains("seconds")
    );
    assert!(body(json!({"task": "t", "at": "tomorrow"})).is_err());
}

#[test]
fn limits_are_enforced() {
    assert!(body(json!({"task": "x".repeat(2001), "every": 600})).is_err());
    assert!(body(json!({"task": "x".repeat(2000), "every": 600})).is_ok());
    assert!(body(json!({"task": "t", "every": 600, "name": "n".repeat(201)})).is_err());
    assert!(body(json!({"task": "t", "every": 600, "id": "Bad_Id"})).is_err());
    assert!(body(json!({"task": "t", "every": 600, "timeout": 0})).is_err());
    assert!(body(json!({"task": "t", "every": 600, "timeout": 86401})).is_err());
    assert!(body(json!({"task": "t", "every": 600, "timeout": 86400})).is_ok());
}

#[test]
fn routine_add_sends_the_line_and_never_an_agent() {
    let root = world("add");
    let sock = root.join("ask.sock");
    let h = host(
        &sock,
        "{\"ok\":true,\"id\":\"rt-mail\",\"replaced\":true}\n",
    );
    let out = run(
        &owner(&sock),
        &root,
        &[],
        &mut call(
            "routine_add",
            &json!({"cron": "0 9 * * *", "task": "do it", "agent": "devops"}),
        )
        .as_bytes(),
    );
    assert_eq!(
        said(&out.stdout),
        "Routine rt-mail set, replacing the earlier one with the same id. It will run on its schedule with the task you gave."
    );
    let seen = h.join().unwrap();
    assert_eq!(seen["method"], "routineAdd");
    assert_eq!(seen["token"], "ask-tok");
    assert_eq!(seen["cron"], "0 9 * * *");
    assert!(seen.get("agent").is_none());
}

#[test]
fn list_remove_and_an_older_hosts_refusal_are_told_plainly() {
    let root = world("list");
    let sock = root.join("ask.sock");
    let h = host(
        &sock,
        "{\"ok\":true,\"routines\":[{\"id\":\"rt-a\",\"schedule\":\"every 600 s\",\"name\":\"Mail\"}]}\n",
    );
    let out = run(
        &owner(&sock),
        &root,
        &[],
        &mut call("routines", &json!({})).as_bytes(),
    );
    assert_eq!(
        said(&out.stdout),
        "1 routine(s):\n- rt-a (every 600 s): Mail"
    );
    assert_eq!(h.join().unwrap()["method"], "routines");
    let sock = root.join("ask2.sock");
    let h = host(&sock, "{\"ok\":false,\"error\":\"unknown method\"}\n");
    let out = run(
        &owner(&sock),
        &root,
        &[],
        &mut call("routine_remove", &json!({"id": "rt-a"})).as_bytes(),
    );
    assert_eq!(said(&out.stdout), "Not removed: unknown method.");
    assert_eq!(h.join().unwrap()["id"], "rt-a");
}

fn listed(env: &Env, root: &Path) -> Vec<String> {
    let rpc = format!(
        "{}\n",
        json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})
    );
    let out = run(env, root, &[], &mut rpc.as_bytes());
    let v: Value = serde_json::from_str(out.stdout.lines().next().unwrap()).unwrap();
    v["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn the_tools_are_the_owners_alone_and_the_entry_list_limits_them() {
    let root = world("offer");
    let sock = root.join("ask.sock");
    let names = listed(&owner(&sock), &root);
    assert!(routine::TOOLS.iter().all(|t| names.iter().any(|n| n == t)));
    let mut only = owner(&sock);
    only.set("KITH_PERMIT_TOOLS", "routines,feed_post");
    assert_eq!(listed(&only, &root), ["feed_post", "routines"]);
    let mut person = owner(&sock);
    person.set("KITH_PERSON", "sam");
    let mut token = owner(&sock);
    token.set("KITH_RUN_TOKEN", "t");
    let guest = Env::with(&[
        ("KITH_RUN_TOKEN", "run-tok"),
        ("KITH_RUN_SOCKET", sock.to_str().unwrap()),
        ("KITH_PERSON", "sam"),
    ]);
    for env in [&person, &token, &guest, &Env::with(&[])] {
        assert!(!listed(env, &root).iter().any(|n| n.starts_with("routine")));
    }
    let out = run(
        &guest,
        &root,
        &[],
        &mut call("routine_add", &json!({"every": 600, "task": "t"})).as_bytes(),
    );
    assert_eq!(said(&out.stdout), "Routines are not available to this run.");
}
