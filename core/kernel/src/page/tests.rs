#![allow(
    clippy::unwrap_used,
    clippy::assert_is_empty,
    reason = "tests: a panic is the failure report"
)]

use std::cell::RefCell;

use serde_json::{Value, json};

use super::run;
use crate::permit::Env;
use crate::wake::{Call, Fail};

/// What a run printed, and every call the client made.
struct Said {
    code: i32,
    out: String,
    err: String,
    calls: Vec<(String, Value)>,
}

fn go(args: &[&str], env: &Env, stdin: &[u8], answer: Result<Value, Fail>) -> Said {
    let calls = RefCell::new(Vec::new());
    let answer = RefCell::new(Some(answer));
    let call = |m: &str, p: &Value| -> Result<Value, Fail> {
        calls.borrow_mut().push((m.to_owned(), p.clone()));
        answer.borrow_mut().take().unwrap_or(Ok(json!({})))
    };
    let c: &Call = &call;
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(&args, env, c, &mut &stdin[..], &mut out, &mut err);
    Said {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
        calls: calls.into_inner(),
    }
}

fn shell() -> Env {
    Env::with(&[("HOME", "/h")])
}

fn page() -> Value {
    json!({
        "project": "kith", "bound": true, "kind": "kith/release", "title": "Release", "rev": 2, "agent": "coder",
        "from": "/k/kinds", "inputs": {"repo": "me/kith"},
        "sections": [
            {"id": "glance", "place": "glance", "schema": "aaaaaaaaaaaaaaaa"},
            {"id": "next", "place": "page", "schema": "bbbbbbbbbbbbbbbb",
             "data": {"filledBy": "coder", "at": 5, "rev": 3, "blocks": [{"fallback": "Since v1: 2 of 5 PRs."}]}},
        ],
    })
}

#[test]
fn show_prints_the_page_and_one_sections_schema() {
    let said = go(&["show", "kith"], &shell(), b"", Ok(page()));
    assert_eq!(said.code, 0, "{}", said.err);
    assert_eq!(
        said.calls,
        [("page.get".to_owned(), json!({"project": "kith"}))]
    );
    assert!(
        said.out
            .contains("kith/release (Release), bound, rev 2, filled by coder"),
        "{}",
        said.out
    );
    assert!(
        said.out.contains("kinds read from /k/kinds"),
        "{}",
        said.out
    );
    assert!(
        said.out
            .contains("next [page] schema bbbbbbbbbbbbbbbb - filled by coder"),
        "{}",
        said.out
    );
    let schema = go(
        &["show", "kith", "--section", "next", "--schema"],
        &shell(),
        b"",
        Ok(page()),
    );
    assert_eq!(
        (schema.code, schema.out.as_str()),
        (0, "bbbbbbbbbbbbbbbb\n")
    );
    let one = go(
        &["show", "kith", "--section", "next"],
        &shell(),
        b"",
        Ok(page()),
    );
    assert!(one.out.contains("Since v1: 2 of 5 PRs."), "{}", one.out);
    assert!(!one.out.contains("glance"), "{}", one.out);
    let json_out = go(&["show", "kith", "--json"], &shell(), b"", Ok(page()));
    assert_eq!(
        serde_json::from_str::<Value>(&json_out.out).unwrap(),
        page()
    );
    let missing = go(
        &["show", "kith", "--section", "nope"],
        &shell(),
        b"",
        Ok(page()),
    );
    assert_eq!(missing.code, 1);
    assert!(
        missing
            .err
            .contains("has no section nope (it has: glance, next)"),
        "{}",
        missing.err
    );
}

#[test]
fn usage_mistakes_are_exit_two_and_send_nothing() {
    for args in [
        &[][..],
        &["show"],
        &["show", "kith", "--schema"],
        &["show", "kith", "--json", "--section", "a", "--schema"],
        &["bind", "kith"],
        &["bind", "kith", "kith/release", "--input", "noequals"],
        &["fill", "kith", "next", "--json", "-"],
        &["fill", "kith", "next", "--schema", "x"],
        &[
            "fill", "kith", "next", "--schema", "x", "--json", "-", "--file", "f",
        ],
        &["nope"],
    ] {
        let said = go(args, &shell(), b"[]", Ok(json!({})));
        assert_eq!(said.code, 2, "{args:?}: {}", said.err);
        assert!(said.calls.is_empty(), "{args:?}");
    }
}

#[test]
fn bind_sends_the_agent_the_inputs_and_the_dry_run() {
    let reply = json!({"ok": true, "project": "kith", "kind": "kith/release", "rev": 1, "sections": ["glance", "next"], "jobs": []});
    let said = go(
        &[
            "bind",
            "kith",
            "kith/release",
            "--agent",
            "coder",
            "--input",
            "repo=me/kith",
            "--dry-run",
        ],
        &shell(),
        b"",
        Ok(reply),
    );
    assert_eq!(said.code, 0, "{}", said.err);
    assert_eq!(
        said.calls,
        [(
            "page.bind".to_owned(),
            json!({"project": "kith", "kind": "kith/release", "agent": "coder", "inputs": {"repo": "me/kith"}, "dryRun": true})
        )]
    );
    assert!(
        said.out.contains("Dry run")
            && said
                .out
                .contains("kith is bound to kith/release (rev 1); sections: glance, next"),
        "{}",
        said.out
    );
    let refused = go(
        &["bind", "kith", "kith/x"],
        &shell(),
        b"",
        Err(Fail::Refused("kith-core: kith/x: no such kind".into())),
    );
    assert_eq!(
        (refused.code, refused.err.as_str()),
        (1, "kith page: kith/x: no such kind\n")
    );
}

#[test]
fn an_owner_shell_fills_on_the_owner_socket_with_the_text_as_it_is() {
    let said = go(
        &[
            "fill",
            "kith",
            "next",
            "--schema",
            "bbbbbbbbbbbbbbbb",
            "--json",
            "-",
        ],
        &shell(),
        b"[ not even json ",
        Ok(json!({"ok": true, "code": "filled", "rev": 4})),
    );
    assert_eq!(said.code, 0, "{}", said.err);
    assert_eq!(
        said.calls,
        [(
            "page.fill".to_owned(),
            json!({"project": "kith", "section": "next", "schema": "bbbbbbbbbbbbbbbb", "blocksJson": "[ not even json "})
        )]
    );
    assert_eq!(said.out, "filled kith/next (rev 4)\n");
    let dry = go(
        &[
            "fill",
            "kith",
            "next",
            "--schema",
            "s",
            "--json",
            "-",
            "--dry-run",
        ],
        &shell(),
        b"[]",
        Ok(json!({"ok": true, "code": "checked", "twin": ""})),
    );
    assert_eq!(dry.code, 0);
    assert_eq!(dry.calls[0].1["dryRun"], true);
}

#[test]
fn every_code_but_filled_and_checked_is_exit_one_with_its_lines() {
    let refused = json!({"ok": false, "code": "refused", "refusals": [
        {"index": 1, "path": "items[0].title", "code": "TooLong", "message": "at most 80 characters"},
        {"index": null, "path": "", "code": "TooManyBlocks", "message": "at most 2 blocks here"}]});
    let said = go(
        &["fill", "kith", "next", "--schema", "s", "--json", "-"],
        &shell(),
        b"[]",
        Ok(refused),
    );
    assert_eq!(said.code, 1);
    assert!(
        said.err
            .contains("block 1 items[0].title: TooLong at most 80 characters\n"),
        "{}",
        said.err
    );
    assert!(
        said.err
            .contains("  : TooManyBlocks at most 2 blocks here\n"),
        "{}",
        said.err
    );
    for code in ["stale", "notBound", "notFiller", "tooLarge", "files"] {
        let said = go(
            &["fill", "kith", "next", "--schema", "s", "--json", "-"],
            &shell(),
            b"[]",
            Ok(json!({"ok": false, "code": code, "schema": "cccccccccccccccc"})),
        );
        assert_eq!(said.code, 1, "{code}");
        assert!(said.err.starts_with(code), "{code}: {}", said.err);
    }
}

#[test]
fn more_than_32_kib_is_refused_before_anything_is_sent_or_parsed() {
    let big = vec![b'x'; crate::kinds::FILL_MAX_BYTES + 1];
    let said = go(
        &["fill", "kith", "next", "--schema", "s", "--json", "-"],
        &shell(),
        &big,
        Ok(json!({})),
    );
    assert_eq!(said.code, 1);
    assert!(
        said.err.contains("over 32 KiB") && said.err.contains("tooLarge"),
        "{}",
        said.err
    );
    assert!(said.calls.is_empty());
    let exact = vec![b' '; crate::kinds::FILL_MAX_BYTES];
    let ok = go(
        &["fill", "kith", "next", "--schema", "s", "--json", "-"],
        &shell(),
        &exact,
        Ok(json!({"code": "checked"})),
    );
    assert_eq!(ok.calls.len(), 1, "exactly 32 KiB goes through");
}

#[test]
fn a_file_is_read_with_the_same_cap() {
    let dir = std::env::temp_dir().join(format!("kith-page-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (small, big) = (dir.join("small.json"), dir.join("big.json"));
    std::fs::write(&small, "[]").unwrap();
    std::fs::write(&big, vec![b'x'; crate::kinds::FILL_MAX_BYTES + 1]).unwrap();
    let run_with = |f: &std::path::Path| {
        let args = [
            "fill",
            "kith",
            "next",
            "--schema",
            "s",
            "--file",
            f.to_str().unwrap(),
        ];
        go(
            &args,
            &shell(),
            b"",
            Ok(json!({"code": "filled", "rev": 1})),
        )
    };
    assert_eq!(run_with(&small).code, 0);
    let refused = run_with(&big);
    assert_eq!((refused.code, refused.calls.len()), (1, 0));
    let gone = run_with(&dir.join("nope.json"));
    assert_eq!((gone.code, gone.calls.len()), (1, 0));
    assert!(gone.err.contains("cannot read"), "{}", gone.err);
}

#[test]
fn a_guests_run_is_refused_here_and_nothing_is_sent_anywhere() {
    // A guest token, even with an owner ask token beside it: still a guest.
    for pairs in [
        vec![("KITH_RUN_TOKEN", "t")],
        vec![
            ("KITH_RUN_TOKEN", "t"),
            ("KITH_ASK_TOKEN", "a"),
            ("KITH_ASK_SOCKET", "/no/such.sock"),
        ],
    ] {
        let env = Env::with(&pairs);
        let said = go(
            &["fill", "kith", "next", "--schema", "s", "--json", "-"],
            &env,
            b"[]",
            Ok(json!({})),
        );
        assert_eq!(said.code, 1);
        assert_eq!(
            said.err,
            "kith page: a guest's run can't fill a project page\n"
        );
        assert!(said.calls.is_empty());
    }
}

#[test]
fn an_owner_run_never_falls_back_to_the_owner_socket() {
    // The host's socket does not answer: the run's fill is not made, and owner.sock is never tried.
    let env = Env::with(&[
        ("KITH_ASK_TOKEN", "a"),
        ("KITH_ASK_SOCKET", "/no/such/host.sock"),
    ]);
    let said = go(
        &["fill", "kith", "next", "--schema", "s", "--json", "-"],
        &env,
        b"[]",
        Ok(json!({"code": "filled"})),
    );
    assert_eq!(said.code, 1);
    assert!(said.err.contains("host did not answer"), "{}", said.err);
    assert!(said.calls.is_empty(), "owner.sock was called");
}

#[cfg(unix)]
#[test]
fn an_owner_run_fills_through_the_host_socket_and_reads_its_answer() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    let dir = std::env::temp_dir().join(format!("kith-page-sock-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let sock = dir.join("h.sock");
    let _ = std::fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock).unwrap();
    let server = std::thread::spawn(move || {
        let mut replies = Vec::new();
        for reply in [
            r#"{"ok":true,"code":"filled","rev":7}"#,
            r#"{"ok":false,"error":"no such method pageFill"}"#,
        ] {
            let (mut s, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&s).read_line(&mut line).unwrap();
            replies.push(serde_json::from_str::<Value>(&line).unwrap());
            writeln!(s, "{reply}").unwrap();
        }
        replies
    });
    let env = Env::with(&[
        ("KITH_ASK_TOKEN", "tok"),
        ("KITH_ASK_SOCKET", sock.to_str().unwrap()),
    ]);
    let args = ["fill", "kith", "next", "--schema", "s", "--json", "-"];
    let filled = go(&args, &env, b"[]", Ok(json!({})));
    assert_eq!(
        (filled.code, filled.out.as_str()),
        (0, "filled kith/next (rev 7)\n"),
        "{}",
        filled.err
    );
    let old = go(&args, &env, b"[]", Ok(json!({})));
    assert_eq!(old.code, 1);
    assert_eq!(
        old.err,
        "kith page: this Mac's core has no project pages yet (update kith, then kith serve restart)\n"
    );
    assert!(filled.calls.is_empty() && old.calls.is_empty());
    let sent = server.join().unwrap();
    assert_eq!(sent[0]["method"], "pageFill");
    assert_eq!(sent[0]["token"], "tok");
    assert_eq!(
        (
            sent[0]["project"].as_str(),
            sent[0]["section"].as_str(),
            sent[0]["schema"].as_str(),
            sent[0]["blocksJson"].as_str()
        ),
        (Some("kith"), Some("next"), Some("s"), Some("[]"))
    );
    assert!(
        sent[0].get("agent").is_none() && sent[0].get("run").is_none(),
        "the host reads who from the token"
    );
}

#[test]
fn an_older_core_is_told_to_update() {
    let said = go(
        &["show", "kith"],
        &shell(),
        b"",
        Err(Fail::Refused("kith-core: no method page.get".into())),
    );
    assert_eq!(said.code, 1);
    assert_eq!(
        said.err,
        "kith page: this Mac's core has no project pages yet (update kith, then kith serve restart)\n"
    );
    let none = go(
        &["show", "kith"],
        &shell(),
        b"",
        Err(Fail::NoAnswer("no core daemon answers".into())),
    );
    assert_eq!(none.code, 1);
    assert!(none.err.contains("did not answer"), "{}", none.err);
}

#[test]
fn an_ask_token_without_a_socket_has_no_route_and_never_uses_the_owner_socket() {
    for pairs in [
        vec![("KITH_ASK_TOKEN", "a")],
        vec![("KITH_ASK_TOKEN", "a"), ("KITH_ASK_SOCKET", "")],
    ] {
        let env = Env::with(&pairs);
        let said = go(
            &["fill", "kith", "next", "--schema", "s", "--json", "-"],
            &env,
            b"[]",
            Ok(json!({"code": "filled"})),
        );
        assert_eq!(said.code, 1);
        assert!(said.err.contains("no host socket"), "{}", said.err);
        assert!(said.calls.is_empty());
    }
}
