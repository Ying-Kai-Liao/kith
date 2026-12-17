//! `feed_topics`, `feed_end`, their verbs, and a post's `basis` and `until`, against a fake host on a socket.
#![allow(clippy::unwrap_used)]

use super::{Env, run};
use serde_json::{Value, json};
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixListener;
use std::path::Path;

fn world(name: &str) -> std::path::PathBuf {
    let root = std::path::PathBuf::from(format!("/tmp/kft-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

/// A host answering one request with `reply`; returns the request.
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

fn tool(name: &str, args: &Value) -> String {
    format!(
        "{}\n",
        json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}})
    )
}

fn said(out: &str) -> String {
    let r: Value = serde_json::from_str(out.lines().next().unwrap()).unwrap();
    r["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

const TOPICS: &str = "{\"ok\": true, \"topics\": [{\"topic\": \"trip\", \"title\": \"Trip\", \"line\": \"Wed\", \"contentRev\": 3, \"life\": 1, \"ended\": false, \"hidden\": false, \"liked\": false, \"attachment\": {\"type\": \"blocks\", \"blocks\": [{\"type\": \"text\", \"md\": \"x\"}], \"twin\": \"x\"}}]}\n";

#[test]
fn the_topics_tool_sends_feed_topics_alone_on_the_owner_socket_and_hands_back_the_stacks() {
    let root = world("topics");
    let sock = root.join("ask.sock");
    let h = host(&sock, TOPICS);
    // whatever else the model passes (an agent, say) is not sent: the host takes the agent from the token
    let out = run(
        &owner(&sock),
        &root,
        &[],
        &mut tool("feed_topics", &json!({"agent": "other"})).as_bytes(),
    );
    let told: Value = serde_json::from_str(&said(&out.stdout)).unwrap();
    assert_eq!(
        (told[0]["topic"].as_str(), told[0]["contentRev"].as_i64()),
        (Some("trip"), Some(3))
    );
    assert_eq!(told[0]["attachment"]["blocks"][0]["md"], "x");
    let seen = h.join().unwrap();
    assert_eq!(
        (seen["method"].as_str(), seen["token"].as_str()),
        (Some("feedTopics"), Some("ask-tok"))
    );
    assert!(seen.get("agent").is_none());
}

#[test]
fn the_end_tool_sends_the_topic_and_says_what_the_host_said_and_wants_a_topic() {
    let root = world("end");
    let sock = root.join("ask.sock");
    let h = host(
        &sock,
        "{\"ok\": true, \"ended\": true, \"message\": \"Ended the topic trip.\"}\n",
    );
    let out = run(
        &owner(&sock),
        &root,
        &[],
        &mut tool("feed_end", &json!({"topic": " trip "})).as_bytes(),
    );
    assert_eq!(said(&out.stdout), "Ended the topic trip.");
    let seen = h.join().unwrap();
    assert_eq!(
        (seen["method"].as_str(), seen["topic"].as_str()),
        (Some("feedEnd"), Some("trip"))
    );
    let none = run(
        &owner(&sock),
        &root,
        &[],
        &mut tool("feed_end", &json!({})).as_bytes(),
    );
    assert!(
        said(&none.stdout).starts_with("Give the topic to end"),
        "{}",
        none.stdout
    );
}

#[test]
fn the_tools_are_offered_to_an_owner_run_alone_and_a_room_person_is_told_there_are_none() {
    let root = world("offer");
    let listed = |env: &Env| -> Vec<String> {
        let line = format!(
            "{}\n",
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})
        );
        let out = run(env, &root, &[], &mut line.as_bytes());
        let r: Value = serde_json::from_str(out.stdout.lines().next().unwrap()).unwrap();
        r["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect()
    };
    let sock = root.join("ask.sock");
    let owner_env = owner(&sock);
    assert!(
        listed(&owner_env).iter().any(|n| n == "feed_topics")
            && listed(&owner_env).iter().any(|n| n == "feed_end")
    );
    let mut in_room = Env::with(&[
        ("KITH_RUN_TOKEN", "t"),
        ("KITH_RUN_SOCKET", sock.to_str().unwrap()),
    ]);
    in_room.set("KITH_PERSON", "room-grp1-9");
    let names = listed(&in_room);
    assert!(
        names.iter().any(|n| n == "feed_post"),
        "a room person still posts"
    );
    assert!(!names.iter().any(|n| n == "feed_topics" || n == "feed_end"));
    // a call anyway is answered without asking the host
    let l = UnixListener::bind(&sock).unwrap();
    l.set_nonblocking(true).unwrap();
    let out = run(
        &in_room,
        &root,
        &[],
        &mut tool("feed_topics", &json!({})).as_bytes(),
    );
    assert_eq!(
        said(&out.stdout),
        "Feed topics are not available to this run."
    );
    assert_eq!(
        l.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn the_verbs_print_the_topics_or_end_one_and_exit_one_when_the_host_said_no() {
    let root = world("verbs");
    let sock = root.join("ask.sock");
    let h = host(&sock, TOPICS);
    let args: Vec<String> = ["feed-topics"].map(String::from).to_vec();
    assert!(super::is_verb(&args));
    let out = run(&owner(&sock), &root, &args, &mut std::io::empty());
    assert_eq!(
        (out.code, out.stdout.trim()),
        (0, "trip (open, life 1, contentRev 3): Trip")
    );
    h.join().unwrap();
    let h = host(&root.join("b.sock"), "{\"ok\": true, \"topics\": []}\n");
    let json_args: Vec<String> = ["feed-topics", "--json"].map(String::from).to_vec();
    let out = run(
        &owner(&root.join("b.sock")),
        &root,
        &json_args,
        &mut std::io::empty(),
    );
    assert_eq!(
        serde_json::from_str::<Value>(out.stdout.trim()).unwrap()["topics"],
        json!([])
    );
    h.join().unwrap();

    let sock = root.join("c.sock");
    let h = host(
        &sock,
        "{\"ok\": true, \"ended\": false, \"message\": \"You have no topic x: nothing to end.\"}\n",
    );
    let end: Vec<String> = ["feed-end", "--topic", "x"].map(String::from).to_vec();
    assert!(super::is_verb(&end));
    let out = run(&owner(&sock), &root, &end, &mut std::io::empty());
    assert_eq!(
        (out.code, out.stdout.trim()),
        (0, "You have no topic x: nothing to end.")
    );
    assert_eq!(h.join().unwrap()["topic"], "x");
    let sock = root.join("d.sock");
    let h = host(&sock, "{\"ok\": false, \"error\": \"not authorized\"}\n");
    assert_eq!(
        run(&owner(&sock), &root, &end, &mut std::io::empty()).code,
        1
    );
    h.join().unwrap();
    // no topic, and no owner token: usage and a plain refusal, nothing sent
    let bare: Vec<String> = ["feed-end"].map(String::from).to_vec();
    assert_eq!(
        run(&owner(&sock), &root, &bare, &mut std::io::empty()).code,
        2
    );
    let none = run(&Env::default(), &root, &end, &mut std::io::empty());
    assert_eq!(none.code, 1);
    assert!(
        none.stdout.starts_with("No Feed for this run"),
        "{}",
        none.stdout
    );
    let mut in_room = Env::with(&[("KITH_RUN_TOKEN", "t"), ("KITH_RUN_SOCKET", "/nope")]);
    in_room.set("KITH_PERSON", "room-grp1-9");
    assert_eq!(
        run(&in_room, &root, &end, &mut std::io::empty()).code,
        1,
        "a room run has no topics"
    );
}

#[test]
fn a_post_carries_basis_and_until_and_refuses_what_is_no_number_or_time() {
    let a = json!({"kind": "k", "title": "t", "fold": "trip", "basis": 3, "until": "2026-12-20T00:00:00+11:00"});
    let body = super::feed::body(a.as_object().unwrap()).unwrap();
    assert_eq!(
        (body["basis"].as_i64(), body["until"].as_str()),
        (Some(3), Some("2026-12-20T00:00:00+11:00"))
    );
    let text = super::feed::body(
        json!({"kind": "k", "title": "t", "basis": "4", "until": 1_800_000_000})
            .as_object()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        (text["basis"].as_i64(), text["until"].as_i64()),
        (Some(4), Some(1_800_000_000))
    );
    for bad in [
        json!({"basis": -1}),
        json!({"basis": "x"}),
        json!({"basis": 1.5}),
        json!({"until": true}),
        json!({"until": [1]}),
    ] {
        let mut a = json!({"kind": "k", "title": "t"});
        a.as_object_mut()
            .unwrap()
            .extend(bad.as_object().unwrap().clone());
        assert!(super::feed::body(a.as_object().unwrap()).is_err(), "{bad}");
    }
    let root = world("post");
    let sock = root.join("ask.sock");
    let h = host(&sock, "{\"ok\": true, \"message\": \"Posted\"}\n");
    let args: Vec<String> = [
        "feed-post",
        "--kind",
        "k",
        "--title",
        "t",
        "--fold",
        "trip",
        "--basis",
        "2",
        "--until",
        "1800000000",
    ]
    .map(String::from)
    .to_vec();
    assert_eq!(
        run(&owner(&sock), &root, &args, &mut std::io::empty()).code,
        0
    );
    let seen = h.join().unwrap();
    assert_eq!(
        (seen["basis"].as_i64(), seen["until"].as_str()),
        (Some(2), Some("1800000000"))
    );
}
