//! The `ask_agent` tool against a fake host on a socket: the body it sends (and what it drops), who is offered it, and the
//! sentences it answers with.
#![allow(clippy::unwrap_used)]

use super::ask_agent;
use super::{Env, run};
use serde_json::{Map, Value, json};
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixListener;
use std::path::Path;

fn world(name: &str) -> std::path::PathBuf {
    let root = std::path::PathBuf::from(format!("/tmp/kaa-{}-{name}", std::process::id()));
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

fn call(args: &Value) -> String {
    format!(
        "{}\n",
        json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "ask_agent", "arguments": args}})
    )
}

fn said(out: &str) -> String {
    let v: Value = serde_json::from_str(out.lines().next().unwrap()).unwrap();
    v["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned()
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

#[allow(clippy::needless_pass_by_value)]
fn body(v: Value) -> Result<Map<String, Value>, String> {
    ask_agent::body(v.as_object().unwrap())
}

#[test]
fn the_body_carries_only_an_agent_a_task_and_wait() {
    let got = body(json!({
        "agent": " coder ", "task": " fix it ", "caller": "personal", "person": "sam", "harness": "claude", "model": "opus",
        "project": "p", "token": "x"
    }))
    .unwrap();
    assert_eq!(
        Value::Object(got),
        json!({"agent": "coder", "task": "fix it", "wait": false})
    );
    let got = body(json!({"agent": "coder", "task": "t", "wait": true})).unwrap();
    assert_eq!(got["wait"], true);
}

#[test]
fn limits_are_enforced() {
    assert!(body(json!({"task": "t"})).is_err());
    assert!(body(json!({"agent": "coder"})).is_err());
    assert!(body(json!({"agent": "../x", "task": "t"})).is_err());
    assert!(body(json!({"agent": "coder", "task": "  "})).is_err());
    assert!(body(json!({"agent": "coder", "task": "t", "wait": "yes"})).is_err());
    assert!(body(json!({"agent": "coder", "task": "x".repeat(4001)})).is_err());
    assert!(body(json!({"agent": "coder", "task": "x".repeat(4000)})).is_ok());
}

#[test]
fn the_call_sends_the_line_and_never_a_caller() {
    let root = world("send");
    let sock = root.join("ask.sock");
    let h = host(
        &sock,
        "{\"ok\":true,\"state\":\"started\",\"id\":\"bg-1\"}\n",
    );
    let out = run(
        &owner(&sock),
        &root,
        &[],
        &mut call(&json!({"agent": "coder", "task": "do it", "caller": "devops", "agent_as": "x"}))
            .as_bytes(),
    );
    assert_eq!(
        said(&out.stdout),
        "Asked coder in the background (ask bg-1); its answer will arrive in this conversation when it is ready. Carry on."
    );
    let seen = h.join().unwrap();
    assert_eq!(seen["method"], "askAgent");
    assert_eq!(seen["token"], "ask-tok");
    assert_eq!(
        (seen["agent"].as_str(), seen["task"].as_str()),
        (Some("coder"), Some("do it"))
    );
    assert_eq!(seen["wait"], false);
    let keys: Vec<&String> = seen.as_object().unwrap().keys().collect();
    assert_eq!(keys.len(), 5, "token, method, agent, task, wait: {keys:?}");
}

#[test]
fn the_hosts_answers_are_told_plainly() {
    let root = world("answers");
    let ask = |n: &str, reply: &'static str| {
        let sock = root.join(format!("{n}.sock"));
        let h = host(&sock, reply);
        let out = run(
            &owner(&sock),
            &root,
            &[],
            &mut call(&json!({"agent": "coder", "task": "t", "wait": true})).as_bytes(),
        );
        h.join().unwrap();
        said(&out.stdout)
    };
    assert_eq!(
        ask(
            "a",
            "{\"ok\":true,\"state\":\"answered\",\"id\":\"bg-1\",\"answer\":\"done: PR 5\"}\n"
        ),
        "done: PR 5"
    );
    assert!(
        ask("b", "{\"ok\":true,\"state\":\"running\",\"id\":\"bg-1\"}\n").contains("still working")
    );
    let carded = ask("c", "{\"ok\":true,\"state\":\"carded\"}\n");
    assert!(
        carded.contains("on a card")
            && carded.contains(
                "call \
             ask_agent again with the same agent and task"
            ),
        "{carded}"
    );
    assert_eq!(
        ask(
            "d",
            "{\"ok\":false,\"reason\":\"declined\",\"detail\":\"the owner said no\"}\n"
        ),
        "Not asked: the owner said no."
    );
    assert!(
        ask("e", "{\"ok\":false,\"reason\":\"not-owner\"}\n")
            .starts_with("Not asked: only the owner's own agent")
    );
    assert_eq!(
        ask("f", "{\"ok\":false,\"reason\":\"self\"}\n"),
        "Not asked: you can't ask yourself; ask another agent."
    );
    assert_eq!(
        ask("g", "{\"ok\":false,\"error\":\"unknown method\"}\n"),
        "Not asked: unknown method."
    );
}

#[test]
fn the_tool_is_the_owners_alone_and_the_entry_list_limits_it() {
    let root = world("offer");
    let sock = root.join("ask.sock");
    assert!(listed(&owner(&sock), &root).contains(&"ask_agent".to_owned()));
    let mut only = owner(&sock);
    only.set("KITH_PERMIT_TOOLS", "ask_agent,feed_post");
    assert_eq!(listed(&only, &root), ["feed_post", "ask_agent"]);
    let mut without = owner(&sock);
    without.set("KITH_PERMIT_TOOLS", "feed_post,routines");
    assert!(!listed(&without, &root).contains(&"ask_agent".to_owned()));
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
        assert!(!listed(env, &root).contains(&"ask_agent".to_owned()));
    }
    let out = run(
        &guest,
        &root,
        &[],
        &mut call(&json!({"agent": "coder", "task": "t"})).as_bytes(),
    );
    assert_eq!(
        said(&out.stdout),
        "Asking other agents is not available to this run."
    );
}
