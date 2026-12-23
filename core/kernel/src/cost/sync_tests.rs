//! The ledger with several callers at once: an invited person's message must not be refused because someone else was
//! writing. The overlaps are made with a lock the test holds itself, never left to a race.
#![allow(clippy::unwrap_used)]

use super::tests::{args, fixed_clock, hook_env, world};
use super::{Env, Out, Paths, ledger, run};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Longer than the five seconds SQLite waits unless told otherwise.
const HELD: Duration = Duration::from_millis(6500);

/// One request of a million input tokens at sonnet-5: $2.
fn request(id: &str) -> String {
    json!({"type": "assistant", "sessionId": "big", "timestamp": "2026-11-04T10:00:00.000Z", "cwd": "/w",
           "message": {"id": id, "model": "claude-sonnet-5", "usage": {"input_tokens": 1_000_000, "output_tokens": 0}}})
    .to_string()
}

fn prompt(text: &str) -> String {
    json!({"type": "user", "sessionId": "big", "message": {"content": text}}).to_string()
}

/// A tool result: a `user` line that is nobody's turn.
fn filler(bytes: usize) -> String {
    json!({"type": "user", "sessionId": "big",
           "message": {"content": [{"type": "tool_result", "content": "x".repeat(bytes)}]}})
    .to_string()
}

fn append(file: &Path, text: &str) {
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
        .unwrap();
    f.write_all(text.as_bytes()).unwrap();
}

/// `world` plus sam's session `big`: request `b1` ($2), then a megabyte of tool results; all of it in the ledger.
fn synced(name: &str) -> (Paths, PathBuf, PathBuf) {
    let (p, root) = world(name);
    let file = p.home.join(".claude/projects/-w/big.jsonl");
    append(
        &file,
        &format!("{}\n{}\n", prompt("the job"), request("b1")),
    );
    for _ in 0..16 {
        append(&file, &format!("{}\n", filler(64 * 1024)));
    }
    assert_eq!(run(&p, &fixed_clock(), &args(&["sync"])).code, 0);
    let c = ledger::open(&p).unwrap();
    c.execute(
        "insert into runs (session, agent, person) values ('big', 'alpha', 'sam')",
        [],
    )
    .unwrap();
    (p, root, file)
}

/// Another program in the middle of a write: it has the write lock, so readers go on and writers wait. It lets go after
/// `held`, or (with none) when the sender says so.
fn lock(p: &Paths, held: Option<Duration>) -> (JoinHandle<()>, mpsc::Sender<()>) {
    let db = p.machine.join("cost.db");
    let (locked, ready) = mpsc::channel();
    let (done, release) = mpsc::channel::<()>();
    let holder = thread::spawn(move || {
        let c = Connection::open(db).unwrap();
        c.execute_batch("begin immediate").unwrap();
        locked.send(()).unwrap();
        match held {
            Some(t) => thread::sleep(t),
            None => drop(release.recv()),
        }
        c.execute_batch("rollback").unwrap();
    });
    ready.recv().unwrap();
    (holder, done)
}

fn together(p: &Paths, calls: Vec<(Env, Vec<String>)>) -> Vec<(Vec<String>, Out)> {
    let threads: Vec<_> = calls
        .into_iter()
        .map(|(env, a)| {
            let p = p.clone();
            thread::spawn(move || {
                let out = run(&p, &env, &a);
                (a, out)
            })
        })
        .collect();
    threads.into_iter().map(|t| t.join().unwrap()).collect()
}

fn spent(p: &Paths) -> Out {
    run(p, &fixed_clock(), &args(&["spent", "sam"]))
}

#[test]
fn every_launch_reads_the_new_spend_while_another_writer_holds_the_ledger() {
    let (p, root, file) = synced("contend-spent");
    append(&file, &format!("{}\n", request("b2")));
    let (holder, _done) = lock(&p, Some(HELD));
    let mut calls: Vec<_> = (0..8)
        .map(|_| (fixed_clock(), args(&["spent", "sam"])))
        .collect();
    // the owner's screens read at the same time
    calls.push((fixed_clock(), args(&["usage", "--json"])));
    calls.push((fixed_clock(), args(&["members", "alpha"])));
    calls.push((fixed_clock(), args(&["sync"])));
    for (a, out) in together(&p, calls) {
        assert_eq!(out.code, 0, "{a:?}: {}", out.stderr);
        if a[0] == "spent" {
            assert_eq!(out.stdout, "4.0000\n");
        }
    }
    holder.join().unwrap();
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn tag_and_record_lose_no_row_while_another_writer_holds_the_ledger() {
    let (p, root, _) = synced("contend-tag");
    let (holder, _done) = lock(&p, Some(HELD));
    let calls: Vec<_> = (0..8)
        .flat_map(|n| {
            let tag = hook_env(
                &[("KITH_AGENT", "alpha")],
                &format!(r#"{{"session_id": "t{n}"}}"#),
            );
            let record = hook_env(&[], &format!(r#"{{"id": "r{n}", "session": "s{n}"}}"#));
            [(tag, args(&["tag"])), (record, args(&["record"]))]
        })
        .collect();
    for (a, out) in together(&p, calls) {
        assert_eq!((out.code, out.stderr.as_str()), (0, ""), "{a:?}");
    }
    holder.join().unwrap();
    let c = ledger::open(&p).unwrap();
    let count = |sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
    assert_eq!(
        count("select count(*) from runs where session like 't%'"),
        8
    );
    assert_eq!(
        count("select count(*) from runs where session glob 's[0-7]'"),
        8
    );
    assert_eq!(count("select count(*) from req where id like 'r%'"), 8);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn nothing_new_needs_no_write_lock() {
    let (p, root, _) = synced("contend-idle");
    // with a limit set, `limit` reads the ledger too
    std::fs::write(
        p.machine.join("settings.json"),
        r#"{"agents": {"alpha": {"limit": 10}}}"#,
    )
    .unwrap();
    // held until the reads are over: anything that asks for the write lock can only fail
    let (holder, done) = lock(&p, None);
    for line in [
        &["spent", "sam"][..],
        &["usage", "--json"],
        &["sync"],
        &["limit", "alpha"],
    ] {
        let out = run(&p, &fixed_clock(), &args(line));
        assert_eq!(out.code, 0, "{line:?}: {}", out.stderr);
    }
    done.send(()).unwrap();
    holder.join().unwrap();
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_spend_that_cant_be_read_is_an_error_never_a_number() {
    let (p, root, file) = synced("closed");
    // something new to write, and a writer that does not let go: no answer, not the spend from before
    append(&file, &format!("{}\n", request("b2")));
    let (holder, done) = lock(&p, None);
    let out = spent(&p);
    assert_eq!((out.code, out.stdout.as_str()), (1, ""), "{}", out.stderr);
    done.send(()).unwrap();
    holder.join().unwrap();
    assert_eq!(spent(&p).stdout, "4.0000\n");
    // not a database
    std::fs::write(p.machine.join("cost.db"), "not a database ".repeat(100)).unwrap();
    let out = spent(&p);
    assert_eq!((out.code, out.stdout.as_str()), (1, ""), "{}", out.stderr);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn only_the_new_end_of_a_grown_transcript_is_read() {
    let (p, root, file) = synced("tail");
    // Claude Code only appends. A changed early line shows whether it was read a second time.
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replacen("1000000", "9000000", 1)).unwrap();
    append(&file, &format!("{}\n", request("b2")));
    let out = run(&p, &fixed_clock(), &args(&["sync"]));
    assert_eq!(out.stdout, "synced 2 transcripts, 1 requests updated\n");
    assert_eq!(spent(&p).stdout, "4.0000\n");
    // the turn is still the last prompt, far back in the part that was not parsed again
    let c = ledger::open(&p).unwrap();
    let turn: String = c
        .query_row("select turn from req where id = 'b2'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(turn, "the job");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_half_written_line_is_read_again_and_a_shrunk_file_from_the_start() {
    let (p, root, file) = synced("half");
    let line = request("b2");
    let (head, rest) = line.split_at(line.len() / 2);
    append(&file, head);
    assert_eq!(spent(&p).stdout, "2.0000\n");
    append(&file, &format!("{rest}\n"));
    assert_eq!(spent(&p).stdout, "4.0000\n");
    // cut back to less than was read: all of it is read again, once
    std::fs::write(&file, format!("{}\n{}\n", request("b3"), request("b4"))).unwrap();
    let out = run(&p, &fixed_clock(), &args(&["sync"]));
    assert_eq!(out.stdout, "synced 2 transcripts, 2 requests updated\n");
    let again = run(&p, &fixed_clock(), &args(&["sync"]));
    assert_eq!(again.stdout, "synced 2 transcripts, 0 requests updated\n");
    let c = ledger::open(&p).unwrap();
    let n: i64 = c
        .query_row("select count(*) from req where id glob 'b[1-4]'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(n, 4);
    let v: Value =
        serde_json::from_str(&run(&p, &fixed_clock(), &args(&["usage", "--json"])).stdout).unwrap();
    assert!(v["total"].as_f64().unwrap() >= 8.0);
    let _ = std::fs::remove_dir_all(root);
}
