//! `feed_post` and its `feed-post` verb, against a fake host on a socket: the line it sends, the socket it sends it on,
//! and what it says when there is no owner token.
#![allow(clippy::unwrap_used)]

use super::{Env, run};
use serde_json::{Value, json};
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixListener;
use std::path::Path;

fn world(name: &str) -> std::path::PathBuf {
    let root = std::path::PathBuf::from(format!("/tmp/kpf-{}-{name}", std::process::id()));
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

fn call(args: &Value) -> String {
    json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "feed_post", "arguments": args}}).to_string()
}

fn said(out: &str) -> String {
    let r: Value = serde_json::from_str(out.lines().next().unwrap()).unwrap();
    r["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn the_tool_sends_feed_post_on_the_owner_socket_and_says_what_the_host_said() {
    let root = world("tool");
    let sock = root.join("ask.sock");
    let h = host(
        &sock,
        "{\"ok\": true, \"message\": \"Posted to the Feed: Done\"}\n",
    );
    let args = json!({"kind": "file", "title": " Done ", "line": "x", "file": "/abs/report.pdf", "fold": "daily"});
    let out = run(
        &owner(&sock),
        &root,
        &[],
        &mut format!("{}\n", call(&args)).as_bytes(),
    );
    assert_eq!(said(&out.stdout), "Posted to the Feed: Done");
    let seen = h.join().unwrap();
    assert_eq!(seen["method"], "feedPost");
    assert_eq!(seen["token"], "ask-tok");
    assert_eq!(seen["title"], "Done");
    assert_eq!(seen["file"], "/abs/report.pdf");
    assert_eq!(seen["fold"], "daily");
}

#[test]
fn a_relative_file_is_made_absolute_from_the_runs_folder() {
    let a = json!({"kind": "file", "title": "t", "file": "out/report.pdf"});
    let body = super::feed::body(a.as_object().unwrap()).unwrap();
    let file = body["file"].as_str().unwrap();
    assert!(
        Path::new(file).is_absolute() && file.ends_with("out/report.pdf"),
        "{file}"
    );
}

#[test]
fn a_guest_run_never_sends_it_and_two_attachments_are_refused_before_asking() {
    let root = world("guest");
    let sock = root.join("run.sock");
    let l = UnixListener::bind(&sock).unwrap();
    l.set_nonblocking(true).unwrap();
    let env = Env::with(&[
        ("KITH_RUN_TOKEN", "run-tok"),
        ("KITH_RUN_SOCKET", sock.to_str().unwrap()),
    ]);
    let args = json!({"kind": "file", "title": "t"});
    let out = run(
        &env,
        &root,
        &[],
        &mut format!("{}\n", call(&args)).as_bytes(),
    );
    assert!(
        said(&out.stdout).starts_with("No Feed for this run"),
        "{}",
        out.stdout
    );
    assert_eq!(
        l.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock,
        "the guest socket never hears of it"
    );
    let both = json!({"kind": "file", "title": "t", "url": "https://x.y", "number": {"value": 1}});
    assert_eq!(
        super::feed::body(both.as_object().unwrap()).unwrap_err(),
        "Give at most one of file, url, number and blocks."
    );
}

#[test]
fn the_verb_posts_and_prints_the_answer_or_its_json() {
    let root = world("verb");
    let sock = root.join("ask.sock");
    let h = host(&sock, "{\"ok\": true, \"message\": \"Posted\"}\n");
    let args: Vec<String> = [
        "feed-post",
        "--kind",
        "number",
        "--title",
        "Users",
        "--number",
        "12",
        "--unit",
        "k",
        "--json",
    ]
    .map(String::from)
    .to_vec();
    assert!(super::is_verb(&args));
    let out = run(&owner(&sock), &root, &args, &mut std::io::empty());
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(
        serde_json::from_str::<Value>(out.stdout.trim()).unwrap()["ok"],
        true
    );
    let seen = h.join().unwrap();
    assert_eq!(seen["number"], json!({"value": 12.0, "unit": "k"}));
    // no owner token: exit 1 and the reason, nothing sent
    let none = run(&Env::default(), &root, &args[..5], &mut std::io::empty());
    assert_eq!(none.code, 1);
    assert!(none.stdout.starts_with("No Feed for this run"));
}

fn names(out: &str) -> Vec<String> {
    let r: Value = serde_json::from_str(out.lines().next().unwrap()).unwrap();
    r["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn an_entry_limited_to_feed_post_lists_it_alone_and_refuses_any_other_call() {
    let root = world("limited");
    let sock = root.join("ask.sock");
    let mut env = owner(&sock);
    env.set("KITH_PERMIT_TOOLS", "feed_post");
    let list = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}).to_string();
    let out = run(&env, &root, &[], &mut format!("{list}\n").as_bytes());
    assert_eq!(names(&out.stdout), ["feed_post"]);
    // unlimited, the same token lists the rest
    let out = run(
        &owner(&sock),
        &root,
        &[],
        &mut format!("{list}\n").as_bytes(),
    );
    assert!(names(&out.stdout).len() > 1);
    // a call of another tool never reaches the host (no listener: it would fail)
    let other = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": {"name": "report_bug", "arguments": {"title": "x"}}})
    .to_string();
    let out = run(&env, &root, &[], &mut format!("{other}\n").as_bytes());
    assert_eq!(said(&out.stdout), "This tool is not offered to this run.");
}

fn call_env(data: &Path) -> Env {
    Env::with(&[
        ("KITH_CALL_CHAT", "chat-1"),
        ("KITH_CALL_KEY", "key-1"),
        ("KITH_AGENT", "personal"),
        ("KITH_SERVE_DIR", data.to_str().unwrap()),
        ("KITH_SERVE_PORT", "1"),
    ])
}

fn call_tool(args: &Value) -> String {
    json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "call_person", "arguments": args}}).to_string()
}

#[test]
fn call_person_posts_the_pair_to_the_hosts_local_api_and_says_the_status() {
    let data = crate::hostlocal::testkit::data_dir("cp1");
    let h = crate::hostlocal::testkit::serve_once(
        &data,
        "200 OK",
        "{\"status\":\"rate-limited\",\"retryAfterSeconds\":42}",
    );
    let out = run(
        &call_env(&data),
        &data,
        &[],
        &mut format!("{}\n", call_tool(&json!({"reason": " Wake up "}))).as_bytes(),
    );
    assert_eq!(said(&out.stdout), "rate-limited (try again in 42 s)");
    let seen = h.join().unwrap();
    assert!(seen.starts_with("POST /api/callPerson "), "{seen}");
    let body: Value = serde_json::from_str(seen.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(body["chat"], "chat-1");
    assert_eq!(body["key"], "key-1");
    assert_eq!(body["reason"], "Wake up");
    assert_eq!(body["wait"], true);
    assert_eq!(body["from"], "personal");
    let _ = std::fs::remove_dir_all(&data);
}

#[test]
fn the_tool_list_follows_the_pairs_present_and_a_run_without_the_call_pair_cannot_ring() {
    let root = world("calllist");
    let list = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}).to_string();
    let mut both = call_env(&root);
    both.set("KITH_ASK_TOKEN", "t");
    both.set("KITH_ASK_SOCKET", "/nope.sock");
    for (limit, want) in [
        ("call_person", vec!["call_person"]),
        ("feed_post,call_person", vec!["feed_post", "call_person"]),
        ("feed_post", vec!["feed_post"]),
    ] {
        let mut env = both.clone();
        env.set("KITH_PERMIT_TOOLS", limit);
        let out = run(&env, &root, &[], &mut format!("{list}\n").as_bytes());
        assert_eq!(names(&out.stdout), want, "{limit}");
    }
    // no pair: not offered, and a call is told it cannot ring
    let mut bare = Env::with(&[("KITH_ASK_TOKEN", "t"), ("KITH_ASK_SOCKET", "/nope.sock")]);
    let out = run(&bare, &root, &[], &mut format!("{list}\n").as_bytes());
    assert!(!names(&out.stdout).contains(&"call_person".to_owned()));
    bare.set("KITH_PERMIT_TOOLS", "call_person");
    let out = run(
        &bare,
        &root,
        &[],
        &mut format!("{}\n", call_tool(&json!({"reason": "x"}))).as_bytes(),
    );
    assert!(said(&out.stdout).starts_with("This run cannot place calls"));
}

#[test]
fn blocks_go_through_as_a_list_alone_and_the_verb_reads_them_from_a_file() {
    let list = json!([{"type": "text", "md": "Pack the jacket"}]);
    let a = json!({"kind": "plain", "title": "Trip", "blocks": list});
    let body = super::feed::body(a.as_object().unwrap()).unwrap();
    assert_eq!(body["blocks"], list);
    let not_list = json!({"kind": "plain", "title": "t", "blocks": {"type": "text"}});
    assert_eq!(
        super::feed::body(not_list.as_object().unwrap()).unwrap_err(),
        "blocks is a list of blocks."
    );
    let two = json!({"kind": "plain", "title": "t", "blocks": [], "url": "https://x.y"});
    assert!(super::feed::body(two.as_object().unwrap()).is_err());

    let root = world("blocks");
    let sock = root.join("ask.sock");
    let file = root.join("b.json");
    std::fs::write(&file, list.to_string()).unwrap();
    let h = host(&sock, "{\"ok\": true, \"message\": \"Posted\"}\n");
    let args: Vec<String> = [
        "feed-post",
        "--kind",
        "plain",
        "--title",
        "Trip",
        "--blocks",
        file.to_str().unwrap(),
    ]
    .map(String::from)
    .to_vec();
    let out = run(&owner(&sock), &root, &args, &mut std::io::empty());
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(h.join().unwrap()["blocks"], list);
    let missing: Vec<String> = [
        "feed-post",
        "--kind",
        "k",
        "--title",
        "t",
        "--blocks",
        "/nope.json",
    ]
    .map(String::from)
    .to_vec();
    assert_eq!(
        run(&owner(&sock), &root, &missing, &mut std::io::empty()).code,
        2
    );
}

/// The host's owner API (local endpoint, serve token `tok`) answering `issueAskToken` with a token on `ask`, then one more
/// request (the revoke); returns both requests as they came.
fn owner_api(data: &Path, ask: &Path) -> std::thread::JoinHandle<Vec<String>> {
    let l = crate::hostlocal::testkit::listen(data);
    let issued = json!({"token": "issued-tok", "socket": ask.to_str().unwrap()}).to_string();
    std::thread::spawn(move || {
        let mut seen = Vec::new();
        for body in [issued.as_str(), "{}"] {
            let (mut c, _) = l.accept().unwrap();
            let mut got = vec![0u8; 4096];
            let n = std::io::Read::read(&mut c, &mut got).unwrap();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            c.write_all(resp.as_bytes()).unwrap();
            seen.push(String::from_utf8_lossy(&got[..n]).into_owned());
        }
        seen
    })
}

fn http_body(req: &str) -> Value {
    serde_json::from_str(req.split("\r\n\r\n").nth(1).unwrap()).unwrap()
}

const POST: [&str; 7] = [
    "feed-post",
    "--kind",
    "page",
    "--title",
    "T",
    "--url",
    "https://claude.ai/artifact/x",
];

#[test]
fn the_owners_terminal_with_no_token_posts_as_kith_agent_through_the_owner_api() {
    let data = crate::hostlocal::testkit::data_dir("fpo");
    let ask = data.join("ask.sock");
    let api = owner_api(&data, &ask);
    let sock = host(
        &ask,
        "{\"ok\": true, \"message\": \"Posted to the Feed: T\"}\n",
    );
    let env = Env::with(&[
        ("KITH_AGENT", "designer"),
        ("KITH_SERVE_DIR", data.to_str().unwrap()),
        ("KITH_SERVE_PORT", "1"),
    ]);
    let args: Vec<String> = POST.map(String::from).to_vec();
    let out = run(&env, &data, &args, &mut std::io::empty());
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    assert_eq!(out.stdout, "Posted to the Feed: T\n");
    let seen = api.join().unwrap();
    assert!(
        seen[0].starts_with("POST /api/issueAskToken ") && seen[0].contains("Bearer tok\r\n"),
        "{}",
        seen[0]
    );
    let issue = http_body(&seen[0]);
    assert_eq!(issue["agent"], "designer", "the post is the agent's");
    assert_eq!(issue["pid"], std::process::id(), "bound to this process");
    let post = sock.join().unwrap();
    assert_eq!(post["method"], "feedPost");
    assert_eq!(post["token"], "issued-tok");
    assert_eq!(post["url"], "https://claude.ai/artifact/x");
    assert!(
        seen[1].starts_with("POST /api/revokeAskToken "),
        "{}",
        seen[1]
    );
    assert_eq!(http_body(&seen[1])["token"], "issued-tok");
    let _ = std::fs::remove_dir_all(&data);
}

#[test]
fn a_guest_run_without_the_owner_token_is_refused_and_the_owner_api_never_asked() {
    let data = crate::hostlocal::testkit::data_dir("fpg");
    let l = crate::hostlocal::testkit::listen(&data);
    l.set_nonblocking(true).unwrap();
    let base = [
        ("KITH_AGENT", "designer"),
        ("KITH_SERVE_DIR", data.to_str().unwrap()),
        ("KITH_SERVE_PORT", "1"),
    ];
    let args: Vec<String> = POST.map(String::from).to_vec();
    let guests: [&[(&str, &str)]; 3] = [
        &[("KITH_PERSON", "sam")],
        &[
            ("KITH_RUN_TOKEN", "run-tok"),
            ("KITH_RUN_SOCKET", "/nope.sock"),
        ],
        &[("KITH_RUN_TOKEN", "run-tok")],
    ];
    for guest in guests {
        let env = Env::with(&[&base[..], guest].concat());
        let out = run(&env, &data, &args, &mut std::io::empty());
        assert_eq!(out.code, 1, "{guest:?}");
        assert!(
            out.stdout.starts_with("No Feed for this run"),
            "{guest:?}: {}",
            out.stdout
        );
        assert_eq!(
            l.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock,
            "{guest:?}: the owner API never hears of it"
        );
    }
    // no agent to post as: refused, nothing asked
    let no_agent = Env::with(&base[1..]);
    let out = run(&no_agent, &data, &args, &mut std::io::empty());
    assert_eq!(out.code, 1);
    assert!(out.stdout.contains("no KITH_AGENT"), "{}", out.stdout);
    assert!(
        out.stdout
            .contains("KITH_AGENT=<your agent name> kith feed post"),
        "the refusal says how to post: {}",
        out.stdout
    );
    assert_eq!(
        l.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    let _ = std::fs::remove_dir_all(&data);
}
