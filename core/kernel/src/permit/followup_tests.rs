//! The follow-up tools against a fake host on a socket: who is offered them, the line they send, what a refusal is told as, and
//! the `interactive` flag of `issue`.
#![allow(clippy::unwrap_used)]

use super::followup;
use super::{Env, run};
use serde_json::{Map, Value, json};
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixListener;
use std::path::Path;

fn world(name: &str) -> std::path::PathBuf {
    let root = std::path::PathBuf::from(format!("/tmp/kfu-{}-{name}", std::process::id()));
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

fn rpc(method: &str, params: &Value) -> String {
    format!(
        "{}\n",
        json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
    )
}

fn call(name: &str, args: &Value) -> String {
    rpc("tools/call", &json!({"name": name, "arguments": args}))
}

fn reply(out: &str) -> Value {
    serde_json::from_str(out.lines().next().unwrap()).unwrap()
}

fn said(out: &str) -> String {
    reply(out)["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn listed(env: &Env, root: &Path) -> Vec<String> {
    let out = run(
        env,
        root,
        &[],
        &mut rpc("tools/list", &json!({})).as_bytes(),
    );
    reply(&out.stdout)["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect()
}

fn offers_all(names: &[String]) -> bool {
    followup::TOOLS.iter().all(|t| names.iter().any(|n| n == t))
}

#[test]
fn the_tools_are_offered_to_an_owner_pair_alone_and_never_to_a_person_or_guest_run() {
    let root = world("list");
    let sock = root.join("ask.sock");
    assert!(offers_all(&listed(&owner(&sock), &root)));
    // the entry's list limits them, as for feed_post
    let mut only = owner(&sock);
    only.set("KITH_PERMIT_TOOLS", "follow_up,feed_post");
    assert_eq!(listed(&only, &root), ["feed_post", "follow_up"]);
    // no token at all: a nested run, whose pair is dropped
    assert!(
        !listed(&Env::with(&[]), &root)
            .iter()
            .any(|n| n.starts_with("follow_up"))
    );
    // an invited person's or a bot guest's run: the guest pair, and a person
    let guest = Env::with(&[
        ("KITH_RUN_TOKEN", "run-tok"),
        ("KITH_RUN_SOCKET", sock.to_str().unwrap()),
        ("KITH_PERSON", "sam"),
    ]);
    assert!(
        !listed(&guest, &root)
            .iter()
            .any(|n| n.starts_with("follow_up"))
    );
    // a room's person
    let in_room = Env::with(&[
        ("KITH_RUN_TOKEN", "run-tok"),
        ("KITH_RUN_SOCKET", sock.to_str().unwrap()),
        ("KITH_PERSON", "room-1"),
    ]);
    assert!(
        !listed(&in_room, &root)
            .iter()
            .any(|n| n.starts_with("follow_up"))
    );
    // an owner pair next to a person (it is never given, but if it were) still gets none
    let mut person = owner(&sock);
    person.set("KITH_PERSON", "sam");
    assert!(
        !listed(&person, &root)
            .iter()
            .any(|n| n.starts_with("follow_up"))
    );
    // and a call of one is told so, without reaching any socket
    let out = run(
        &guest,
        &root,
        &[],
        &mut call("follow_up", &json!({"at": 1})).as_bytes(),
    );
    assert_eq!(
        said(&out.stdout),
        "Follow-ups are not available to this run."
    );
}

#[test]
fn follow_up_sends_the_normalized_line_and_never_an_agent_or_a_source() {
    let root = world("create");
    let sock = root.join("ask.sock");
    let h = host(
        &sock,
        "{\"ok\": true, \"id\": \"fu-1\", \"jobId\": \"fu-abc\", \"at\": 1796770800000, \"ownerRequested\": false, \"replaced\": true}\n",
    );
    let args = json!({"at": "2026-12-09T09:00:00+11:00", "reason": " Check the parcel ", "task": "look it up",
        "key": "parcel", "urgent": true, "requestedBy": "self", "expires": 1_796_857_200_000_i64,
        "agent": "other", "chat": "c1", "ownerRequested": true, "source": {"chat": "c1"}});
    let out = run(
        &owner(&sock),
        &root,
        &[],
        &mut call("follow_up", &args).as_bytes(),
    );
    let seen = h.join().unwrap();
    assert_eq!(seen["method"], "followUp");
    assert_eq!(seen["token"], "ask-tok");
    assert_eq!(seen["at"], 1_796_767_200_000_i64);
    assert_eq!(seen["reason"], "Check the parcel");
    assert_eq!(seen["task"], "look it up");
    assert_eq!(seen["key"], "parcel");
    assert_eq!(seen["urgent"], true);
    assert_eq!(seen["requestedBy"], "self");
    assert_eq!(seen["expires"], 1_796_857_200_000_i64);
    for k in ["agent", "chat", "ownerRequested", "source"] {
        assert!(
            seen.get(k).is_none(),
            "{k} is the host's to know, not the tool's to say"
        );
    }
    let r = reply(&out.stdout);
    assert!(r.get("error").is_none());
    let said = said(&out.stdout);
    assert!(said.starts_with("Follow-up fu-1 set for "), "{said}");
    assert!(said.contains("replacing the earlier one"), "{said}");
}

#[test]
fn at_is_epoch_ms_or_iso_with_an_offset_and_nothing_else() {
    let at = |v: Value| {
        followup::create_body(
            json!({"at": v, "reason": "r", "task": "t"})
                .as_object()
                .unwrap(),
        )
    };
    assert_eq!(
        at(json!(1_796_770_800_000_i64)).unwrap()["at"],
        1_796_770_800_000_i64
    );
    assert_eq!(
        at(json!("1796770800000")).unwrap()["at"],
        1_796_770_800_000_i64
    );
    assert_eq!(
        at(json!("2026-12-09T09:00:00+11:00")).unwrap()["at"],
        at(json!("2026-12-08T22:00:00Z")).unwrap()["at"]
    );
    assert!(
        at(json!("2026-12-09T09:00:00"))
            .unwrap_err()
            .contains("offset"),
        "no offset"
    );
    assert!(at(json!("tomorrow")).is_err());
    assert!(at(json!(1_796_770_800)).unwrap_err().contains("seconds"));
    assert!(at(json!(true)).is_err());
    let none = followup::create_body(json!({"reason": "r", "task": "t"}).as_object().unwrap());
    assert!(none.unwrap_err().contains("time"));
    let no_task = followup::create_body(
        json!({"at": 1_796_770_800_000_i64, "reason": "r"})
            .as_object()
            .unwrap(),
    );
    assert!(no_task.unwrap_err().contains("task"));
    let by = |v: Value| {
        followup::create_body(
            json!({"at": 1_796_770_800_000_i64, "reason": "r", "task": "t", "requestedBy": v})
                .as_object()
                .unwrap(),
        )
    };
    assert!(by(json!("owner")).is_ok() && by(json!("self")).is_ok());
    assert!(by(json!("admin")).is_err());
}

fn refused(reason: &str, detail: &str, what: &str) -> String {
    let m: Map<String, Value> = json!({"ok": false, "reason": reason, "detail": detail})
        .as_object()
        .unwrap()
        .clone();
    followup::refusal(&m, what)
}

#[test]
fn a_refusal_is_one_plain_sentence_that_says_what_to_do() {
    let cap = refused(
        "cap",
        "too many follow-ups are waiting; cancel one or let one run first",
        "set",
    );
    assert!(
        cap.starts_with("Not set: too many follow-ups are waiting"),
        "{cap}"
    );
    assert!(cap.contains("follow_up_cancel"), "{cap}");
    let day = refused(
        "cap",
        "too many follow-ups were set today; try again tomorrow",
        "set",
    );
    assert!(
        day.contains("tomorrow") && !day.contains("follow_up_cancel"),
        "{day}"
    );
    assert!(refused("past", "that time is too soon", "set").contains("a few minutes ahead"));
    assert!(refused("horizon", "that time is too far ahead", "set").contains("nearer"));
    assert!(refused("room", "x", "set").contains("group room"));
    assert!(refused("not-owner", "x", "set").contains("owner's own agent"));
    assert!(
        refused(
            "schedules-off",
            "schedules aren't running on this Mac yet",
            "set"
        )
        .contains("schedules aren't running")
    );
    assert!(
        refused(
            "bad-input",
            "no pending follow-up of this agent has that id",
            "cancelled"
        )
        .starts_with("Not cancelled: no pending")
    );
    // a reason this tool does not know is still said
    assert_eq!(refused("odd", "", "set"), "Not set: odd.");
    for s in [&cap, &day] {
        assert_eq!(s.lines().count(), 1);
    }
}

#[test]
fn a_host_refusal_is_a_normal_tool_result_not_an_mcp_error() {
    let root = world("refuse");
    let sock = root.join("ask.sock");
    let h = host(
        &sock,
        "{\"ok\": false, \"reason\": \"cap\", \"detail\": \"too many follow-ups are waiting; cancel one or let one run first\"}\n",
    );
    let args = json!({"at": 1_796_770_800_000_i64, "reason": "r", "task": "t"});
    let out = run(
        &owner(&sock),
        &root,
        &[],
        &mut call("follow_up", &args).as_bytes(),
    );
    h.join().unwrap();
    let r = reply(&out.stdout);
    assert!(
        r.get("error").is_none() && r["result"].get("isError").is_none(),
        "{r}"
    );
    assert!(said(&out.stdout).contains("follow_up_cancel"));
    // no host at all: also a sentence
    let down = run(
        &owner(&root.join("none.sock")),
        &root,
        &[],
        &mut call("follow_up", &args).as_bytes(),
    );
    assert!(
        said(&down.stdout).starts_with("Not set: this run has no owner token"),
        "{}",
        said(&down.stdout)
    );
}

#[test]
fn follow_ups_lists_and_follow_up_cancel_sends_the_id() {
    let root = world("listcancel");
    let sock = root.join("ask.sock");
    let h = host(
        &sock,
        "{\"ok\": true, \"followUps\": [{\"id\": \"fu-1\", \"key\": \"parcel\", \"at\": 1796770800000, \"reason\": \"Check the parcel\", \"urgent\": true, \"ownerRequested\": false}]}\n",
    );
    let out = run(
        &owner(&sock),
        &root,
        &[],
        &mut call("follow_ups", &json!({})).as_bytes(),
    );
    let seen = h.join().unwrap();
    assert_eq!(seen["method"], "followUps");
    assert_eq!(seen["token"], "ask-tok");
    let text = said(&out.stdout);
    assert!(
        text.contains("fu-1 (key parcel)")
            && text.contains("[urgent]")
            && text.contains("Check the parcel"),
        "{text}"
    );
    let h = host(&root.join("ask2.sock"), "{\"ok\": true}\n");
    let out = run(
        &owner(&root.join("ask2.sock")),
        &root,
        &[],
        &mut call("follow_up_cancel", &json!({"id": " parcel "})).as_bytes(),
    );
    let seen = h.join().unwrap();
    assert_eq!(
        (seen["method"].as_str(), seen["id"].as_str()),
        (Some("followUpCancel"), Some("parcel"))
    );
    assert_eq!(said(&out.stdout), "Follow-up parcel cancelled.");
    let out = run(
        &owner(&sock),
        &root,
        &[],
        &mut call("follow_up_cancel", &json!({})).as_bytes(),
    );
    assert!(said(&out.stdout).starts_with("Not cancelled: give the id"));
}

#[test]
fn the_tool_descriptions_teach_the_use() {
    let defs = followup::defs();
    let d = defs[0]["description"].as_str().unwrap();
    for must in [
        "real promise",
        "real deadline",
        "plain words",
        "stable `key`",
        "urgent",
        "epoch",
    ] {
        assert!(
            d.contains(must)
                || defs[0]["inputSchema"]["properties"]["at"]["description"]
                    .as_str()
                    .unwrap()
                    .contains(must),
            "{must}"
        );
    }
    assert!(
        defs[0]["inputSchema"]["properties"]["at"]["description"]
            .as_str()
            .unwrap()
            .contains("ISO-8601 time with an offset")
    );
    assert_eq!(defs.len(), 3);
}

/// `issue` against a fake local API: the body it sent.
fn issued_body(args: &[&str], name: &str, extra: &[(&str, &str)]) -> Value {
    let data = crate::hostlocal::testkit::data_dir(name);
    let h = crate::hostlocal::testkit::serve_once(
        &data,
        "200 OK",
        r#"{"env": {"KITH_ASK_TOKEN": "t", "KITH_ASK_SOCKET": "/tmp/s"}}"#,
    );
    let mut env = Env::with(&[]);
    env.set("KITH_SERVE_DIR", data.to_str().unwrap());
    env.set("KITH_SERVE_PORT", "1");
    for (k, v) in extra {
        env.set(k, v);
    }
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let out = run(&env, &data, &args, &mut std::io::empty());
    assert_eq!(out.code, 0, "{}", out.stderr);
    let seen = h.join().unwrap();
    let _ = std::fs::remove_dir_all(&data);
    serde_json::from_str(seen.split("\r\n\r\n").nth(1).unwrap()).unwrap()
}

#[test]
fn interactive_is_sent_only_when_the_verb_says_so() {
    let tty = issued_body(
        &["issue", "personal", "sess", "42", "--interactive"],
        "fu-tty",
        &[],
    );
    assert_eq!(tty["interactive"], true);
    assert_eq!(tty["agent"], "personal");
    // the plain verb (a `-p` run, a nested run, `kith ask`, a schedule) never says it
    let plain = issued_body(&["issue", "personal", "sess", "42"], "fu-plain", &[]);
    assert!(plain.get("interactive").is_none(), "{plain}");
}

#[test]
fn call_person_sends_the_runs_token_when_it_holds_one_and_none_when_it_does_not() {
    let data = crate::hostlocal::testkit::data_dir("fu-call");
    let call_env = |token: bool| {
        let mut env = Env::with(&[
            ("KITH_CALL_CHAT", "chat-1"),
            ("KITH_CALL_KEY", "key-1"),
            ("KITH_AGENT", "personal"),
            ("KITH_SERVE_DIR", data.to_str().unwrap()),
            ("KITH_SERVE_PORT", "1"),
        ]);
        if token {
            env.set("KITH_ASK_TOKEN", "ask-tok");
            env.set("KITH_ASK_SOCKET", "/nope.sock");
        }
        env
    };
    for (token, want) in [(true, Some("ask-tok")), (false, None)] {
        let h = crate::hostlocal::testkit::serve_once(&data, "200 OK", "{\"status\":\"accepted\"}");
        run(
            &call_env(token),
            &data,
            &[],
            &mut call("call_person", &json!({"reason": "x"})).as_bytes(),
        );
        let seen = h.join().unwrap();
        let body: Value = serde_json::from_str(seen.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(body["ask"].as_str(), want);
        assert_eq!(body["key"], "key-1");
    }
    let _ = std::fs::remove_dir_all(&data);
}

#[test]
fn a_scheduled_runs_token_keeps_its_session_and_names_the_job_beside_it() {
    // the session stays what a card's resume reads (a Claude session id); the job rides in its own field
    let job = issued_body(
        &[
            "issue",
            "personal",
            "3f2a9c1e-0000-4000-8000-000000000000",
            "42",
        ],
        "fu-sched",
        &[("KITH_SCHED_SESSION", "schedule:personal:fu-abc:claude")],
    );
    assert_eq!(job["session"], "3f2a9c1e-0000-4000-8000-000000000000");
    assert_eq!(job["schedule"], "personal:fu-abc:claude");
    assert!(job.get("interactive").is_none());
    // nothing that is not a job's conversation is taken for one
    for bad in ["", "tg:7#house", "schedule:a:b", "schedule:a:b:c:d"] {
        let b = issued_body(
            &["issue", "personal", "s", "42"],
            "fu-nosched",
            &[("KITH_SCHED_SESSION", bad)],
        );
        assert!(b.get("schedule").is_none(), "{bad}");
    }
}
