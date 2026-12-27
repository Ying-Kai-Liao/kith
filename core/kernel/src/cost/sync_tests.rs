//! The ledger with several callers at once: an invited person's message must not be refused because someone else was
//! writing. The overlaps are made with a lock the test holds itself, never left to a race.
#![allow(clippy::unwrap_used)]

use super::ledger::{Parsed, store};
use super::tests::{args, fixed_clock, hook_env, world};
use super::{Env, Out, Paths, ledger, run};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Longer than the five seconds SQLite waits unless told otherwise, with room to spare: SQLite counts only the time it
/// asked to sleep, so a loaded Mac's "5 s" wait was measured at up to 5.5 s. Not much longer, because what `tag` has
/// left of its `HOOK_WAIT` after the release is all the time a slow machine gets.
const HELD: Duration = Duration::from_millis(6000);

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
    // two of each, so they still compete with each other after the release, and no more: SQLite's busy wait polls with no
    // queue and every commit is an fsync, so with eight of each a slow runner could leave a `tag` out past its wait
    let calls: Vec<_> = (0..2)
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
        2
    );
    assert_eq!(
        count("select count(*) from runs where session glob 's[0-1]'"),
        2
    );
    assert_eq!(count("select count(*) from req where id like 'r%'"), 2);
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

#[test]
fn a_reply_logged_again_past_the_last_read_ends_as_its_last_copy() {
    let (p, root, file) = synced("straddle");
    append(&file, &format!("{}\n", request("b2")));
    assert_eq!(spent(&p).stdout, "4.0000\n");
    // the same message id with its final usage, three million tokens
    let last = request("b2").replace("1000000", "3000000");
    append(&file, &format!("{last}\n"));
    assert_eq!(spent(&p).stdout, "8.0000\n");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_read_someone_else_overtook_is_not_written() {
    let (p, root) = world("overtaken");
    let mut c = ledger::open(&p).unwrap();
    let mut write = |read: Option<i64>, size: i64| -> i64 {
        let file = Parsed {
            path: "t".to_owned(),
            read,
            size,
            rows: Vec::new(),
        };
        store(&mut c, &[file], &[]).unwrap();
        c.query_row("select size from seen where path = 't'", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(write(None, 200), 200);
    // two that read it when it was new: the shorter one arrives second
    assert_eq!(write(None, 100), 200);
    assert_eq!(write(None, 200), 200);
    assert_eq!(write(None, 300), 300);
    // nobody has written since this one looked: the file shrank
    assert_eq!(write(Some(300), 50), 50);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn several_first_callers_make_one_ledger() {
    let (p, root) = world("first");
    let calls = (0..8)
        .map(|_| (fixed_clock(), args(&["spent", "sam"])))
        .collect();
    for (a, out) in together(&p, calls) {
        assert_eq!(out.code, 0, "{a:?}: {}", out.stderr);
    }
    // a view from another version is replaced, once
    let c = Connection::open(p.machine.join("cost.db")).unwrap();
    c.execute_batch("drop view hq_req; create view hq_req as select 1;")
        .unwrap();
    assert_eq!(spent(&p).code, 0);
    let sql: String = c
        .query_row(
            "select sql from sqlite_master where name = 'hq_req'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(sql.contains("runs.person as person"), "{sql}");
    let _ = std::fs::remove_dir_all(root);
}

/// Two requests, more than the old file's megabyte of tool results, and a third: every one of them is new, and the first two
/// lie far before the size last read.
fn other_requests(ids: [&str; 3]) -> String {
    let mut text = format!("{}\n{}\n", request(ids[0]), request(ids[1]));
    for _ in 0..20 {
        text += &(filler(64 * 1024) + "\n");
    }
    text + &format!("{}\n", request(ids[2]))
}

#[test]
fn a_transcript_replaced_by_a_longer_one_is_read_whole() {
    let (p, root, file) = synced("replaced");
    let before = std::fs::metadata(&file).unwrap().len();
    std::fs::write(&file, other_requests(["c1", "c2", "c3"])).unwrap();
    assert!(std::fs::metadata(&file).unwrap().len() > before);
    let out = run(&p, &fixed_clock(), &args(&["sync"]));
    assert_eq!(out.stdout, "synced 2 transcripts, 3 requests updated\n");
    // b1, which was already counted, and the three
    assert_eq!(spent(&p).stdout, "8.0000\n");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_transcript_cut_back_and_grown_again_is_read_whole() {
    let (p, root, file) = synced("regrown");
    let before = std::fs::metadata(&file).unwrap().len();
    std::fs::write(&file, format!("{}\n{}\n", prompt("the job"), request("b1"))).unwrap();
    append(&file, &other_requests(["d1", "d2", "d3"]));
    assert!(std::fs::metadata(&file).unwrap().len() > before);
    assert_eq!(spent(&p).stdout, "8.0000\n");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_line_half_written_at_the_last_read_does_not_cost_a_whole_read() {
    let (p, root, file) = synced("half-tail");
    let line = request("b2");
    let (head, rest) = line.split_at(line.len() / 2);
    append(&file, head);
    let out = run(&p, &fixed_clock(), &args(&["sync"]));
    assert_eq!(out.stdout, "synced 2 transcripts, 0 requests updated\n");
    append(&file, &format!("{rest}\n"));
    let out = run(&p, &fixed_clock(), &args(&["sync"]));
    assert_eq!(out.stdout, "synced 2 transcripts, 1 requests updated\n");
    let _ = std::fs::remove_dir_all(root);
}
