//! `kith team` argument parsing and body shaping, and the call against a fake host.
#![allow(clippy::unwrap_used)]

use super::Env;
use super::team::{Call, cli, parse, table};
use serde_json::{Value, json};
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixListener;

fn p(args: &[&str]) -> Result<Call, String> {
    parse(args, &mut "".as_bytes())
}

#[test]
fn goal_takes_a_title_and_an_optional_project() {
    let c = p(&["goal", " Ship it "]).unwrap();
    assert_eq!(c.method, "teamGoal");
    assert_eq!(Value::Object(c.body), json!({"title": "Ship it"}));
    let c = p(&["goal", "T", "-p", "kith", "--json"]).unwrap();
    assert!(c.json);
    assert_eq!(
        Value::Object(c.body),
        json!({"title": "T", "project": "kith"})
    );
    assert!(p(&["goal", "  "]).is_err());
}

#[test]
fn hand_joins_the_words_after_the_dashes_and_reads_stdin_for_a_dash() {
    let c = p(&["hand", "coder", "Fix", "--", "do", "the", "--flag", "thing"]).unwrap();
    assert_eq!(
        Value::Object(c.body),
        json!({"member": "coder", "title": "Fix", "brief": "do the --flag thing"})
    );
    let c = parse(
        &["hand", "coder", "Fix", "--", "-"],
        &mut "long brief\n".as_bytes(),
    )
    .unwrap();
    assert_eq!(c.body["brief"], "long brief");
    assert!(p(&["hand", "coder", "Fix"]).is_err());
    assert!(p(&["hand", "coder", "Fix", "--"]).is_err());
}

#[test]
fn the_other_verbs_shape_their_lines() {
    assert_eq!(
        p(&["more", "i1", "--", "also", "x"]).unwrap().body["text"],
        "also x"
    );
    assert_eq!(p(&["drop", "i1"]).unwrap().method, "teamDrop");
    assert_eq!(p(&["done", "Shipped"]).unwrap().body["outcome"], "Shipped");
    assert_eq!(p(&["ask-kai", "Which?"]).unwrap().method, "teamAskKai");
    assert_eq!(p(&["show"]).unwrap().body.len(), 0);
    let c = p(&["track", "i1", "--pr", "o/r#3"]).unwrap();
    assert_eq!(Value::Object(c.body), json!({"item": "i1", "pr": "o/r#3"}));
    assert!(p(&["nope"]).is_err());
    assert!(p(&[]).is_err());
}

#[test]
fn show_prints_a_table() {
    let r = json!({"goal": {"id": "g1", "title": "T", "state": "open", "project": "kith"},
        "items": [{"id": "i1", "member": "coder", "title": "Fix", "state": "done", "result": "PR 5\nmore",
                    "pr": {"ref": "o/r#5", "state": "PR red"}},
                   {"id": "i2", "member": "coder", "title": "Plain", "state": "working", "pr": null}],
        "kaiLines": [{"seq": 4, "text": "go on"}]});
    let t = table(r.as_object().unwrap());
    assert!(t.starts_with("goal g1 [open] T (kith)\n"));
    assert!(t.contains("  i1 coder done Fix [PR red o/r#5] -> PR 5\n"));
    assert!(t.contains("  i2 coder working Plain\n"));
    assert!(t.contains("  4 go on"));
}

#[test]
fn a_guest_token_is_refused_locally_and_a_host_refusal_goes_to_stderr() {
    let guest = Env::with(&[("KITH_RUN_TOKEN", "g"), ("KITH_RUN_SOCKET", "/x")]);
    let out = cli(&["drop", "i1"], &guest, &mut "".as_bytes());
    assert_eq!(
        (out.code, out.stderr.as_str()),
        (1, "kith team runs only in a team lead's room turn\n")
    );

    let sock = std::path::PathBuf::from(format!("/tmp/ktm-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&sock);
    let l = UnixListener::bind(&sock).unwrap();
    let h = std::thread::spawn(move || {
        let (s, _) = l.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&s).read_line(&mut line).unwrap();
        (&s).write_all(b"{\"ok\": false, \"error\": \"You do not lead this room.\"}\n")
            .unwrap();
        serde_json::from_str::<Value>(&line).unwrap()
    });
    let env = Env::with(&[
        ("KITH_ASK_TOKEN", "t"),
        ("KITH_ASK_SOCKET", sock.to_str().unwrap()),
    ]);
    let out = cli(&["done", "x"], &env, &mut "".as_bytes());
    let sent = h.join().unwrap();
    assert_eq!(sent["method"], "teamDone");
    assert_eq!(sent["token"], "t");
    assert_eq!(
        (out.code, out.stderr.as_str()),
        (1, "You do not lead this room.\n")
    );
    let _ = std::fs::remove_file(&sock);
}
