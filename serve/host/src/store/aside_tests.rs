//! `aside`: which lines of the owner's agent chats are not Kai <-> the agent (designs/2026-12-01-clean-main-chat), the
//! insert rules a-e, the backfill of old rows, and the owner reads that leave aside lines out.

#![allow(clippy::unwrap_used, clippy::too_many_arguments, clippy::needless_pass_by_value)]

use super::{Entry, EntryKind, Lane, ReadScope, Store};
use rusqlite::Connection;
use serde_json::{Value, json};

fn store() -> Store {
    let s = Store::open(std::path::Path::new(":memory:")).unwrap();
    add_bots(&s);
    s
}

fn add_bots(s: &Store) {
    for (id, extra) in [("b", ""), ("sam", r#","person":"sam""#), ("room", r#","kind":"group","members":["b"]"#)] {
        s.exec_for_test(&format!(
            r#"INSERT INTO bots(id, rev, config) VALUES('{id}', 1, '{{"id":"{id}","name":"{id}","backend":"claude","cwd":"/"{extra}}}');"#
        ));
    }
}

fn put(s: &Store, id: &str, lane: &Lane, kind: EntryKind, data: Value, turn_aside: bool) -> Entry {
    s.insert_entry_stamped(id, lane, kind, 1, &data, 1, None, None, turn_aside).unwrap().0
}

fn says(who: &str) -> Value {
    json!({"text": "hello", "prompter": {"kind": who}})
}

#[test]
fn a_prompt_from_someone_other_than_kai_is_aside() {
    let s = store();
    let main = Lane::main("b");
    for who in ["manager", "schedule", "agent", "person"] {
        assert!(put(&s, &format!("u-{who}"), &main, EntryKind::User, says(who), false).aside, "{who}");
    }
    for who in ["app", "terminal"] {
        assert!(!put(&s, &format!("u-{who}"), &main, EntryKind::User, says(who), false).aside, "{who}");
    }
    assert!(!put(&s, "u-none", &main, EntryKind::User, json!({"text": "raw"}), true).aside, "no prompter, no mark");
}

#[test]
fn a_routine_or_bot_notice_is_aside_and_a_plain_one_follows_the_turn() {
    let s = store();
    let main = Lane::main("b");
    assert!(put(&s, "n1", &main, EntryKind::Notice, json!({"text": "Routine", "routineId": "r"}), false).aside);
    assert!(put(&s, "n2", &main, EntryKind::Notice, json!({"text": "Sched", "coreTurn": 4}), false).aside);
    assert!(put(&s, "n3", &main, EntryKind::Notice, json!({"botMessage": {"sourceBotId": "x"}}), false).aside);
    assert!(!put(&s, "n4", &main, EntryKind::Notice, json!({"text": "plain"}), false).aside);
    assert!(put(&s, "n5", &main, EntryKind::Notice, json!({"text": "plain"}), true).aside, "rule d");
}

#[test]
fn a_thread_line_takes_its_roots_mark_and_a_missing_root_gets_none() {
    let s = store();
    put(
        &s,
        "aside-root",
        &Lane::main("b"),
        EntryKind::User,
        json!({"task": true, "prompter": {"kind": "manager"}}),
        false,
    );
    put(&s, "kai-root", &Lane::main("b"), EntryKind::User, json!({"task": true, "prompter": {"kind": "app"}}), false);
    let room = Lane::in_thread("b", "aside-root");
    // Kai's own reply, the agent and a note all sit in the room.
    assert!(put(&s, "m1", &room, EntryKind::User, says("app"), false).aside);
    assert!(put(&s, "m2", &room, EntryKind::Agent, json!({"text": "ok"}), false).aside);
    let task = Lane::in_thread("b", "kai-root");
    assert!(!put(&s, "m3", &task, EntryKind::User, says("app"), true).aside, "a burst by Kai stays a task thread");
    assert!(!put(&s, "m4", &task, EntryKind::Agent, json!({"text": "ok"}), true).aside);
    assert!(!put(&s, "m5", &Lane::in_thread("b", "gone"), EntryKind::Agent, json!({"text": "ok"}), true).aside);
}

#[test]
fn a_main_lane_reply_takes_the_turn_and_a_turn_without_a_prompt_is_not_aside() {
    let s = store();
    let main = Lane::main("b");
    assert!(put(&s, "a1", &main, EntryKind::Agent, json!({"text": "x", "final": true}), true).aside);
    assert!(!put(&s, "a2", &main, EntryKind::Agent, json!({"text": "x", "final": true}), false).aside);
}

#[test]
fn a_routine_or_schedule_result_is_the_agent_telling_kai() {
    let s = store();
    let main = Lane::main("b");
    for id in ["routine-result-1", "schedule-result-9"] {
        assert!(!put(&s, id, &main, EntryKind::Agent, json!({"text": "found it", "final": true}), true).aside, "{id}");
    }
    // Its failure is a routine notice: aside, the Feed post is the telling.
    assert!(
        put(
            &s,
            "routine-result-2",
            &main,
            EntryKind::Notice,
            json!({"text": "no", "style": "error", "routineId": "r"}),
            true
        )
        .aside
    );
}

#[test]
fn the_once_writers_use_the_same_rule_and_a_replay_keeps_the_first_mark() {
    let s = store();
    let main = Lane::main("b");
    let (e, added) = s.insert_entry_once("routine-r1", &main, EntryKind::Notice, &json!({"routineId": "r"})).unwrap();
    assert!(added && e.aside);
    let (again, added) =
        s.insert_entry_once("routine-r1", &main, EntryKind::Notice, &json!({"text": "plain"})).unwrap();
    assert!(!added && again.aside);
    let (result, _) =
        s.insert_entry_once("routine-result-r1", &main, EntryKind::Agent, &json!({"text": "hi"})).unwrap();
    assert!(!result.aside);
}

#[test]
fn a_routines_root_and_result_are_in_the_job_topic_root_aside_result_the_one_plain_line() {
    let s = store();
    let main = Lane::main("b");
    let job = s.job_topic_in_chat("b", "r1", "Nightly").unwrap();
    let (root, _) = s
        .insert_entry_once_in("routine-run1", &main, EntryKind::Notice, &json!({"routineId": "r1"}), Some(&job))
        .unwrap();
    assert!(root.aside);
    assert_eq!(root.topic_id.as_deref(), Some(job.as_str()));
    let (result, _) = s
        .insert_entry_once_in("routine-result-run1", &main, EntryKind::Agent, &json!({"text": "hi"}), Some(&job))
        .unwrap();
    assert!(!result.aside);
    assert_eq!(result.kind, "agent");
    assert_eq!(result.topic_id.as_deref(), Some(job.as_str()));
    let (core, _) = s
        .insert_entry_once_in(
            "schedule-result-7",
            &main,
            EntryKind::Agent,
            &json!({"text": "hi", "coreTurn": 7}),
            Some(&job),
        )
        .unwrap();
    assert!(!core.aside);
    assert_eq!(core.topic_id.as_deref(), Some(job.as_str()));
    // A failure is aside, in the job topic.
    let (failed, _) = s
        .insert_entry_once_in(
            "routine-result-run2",
            &main,
            EntryKind::Notice,
            &json!({"text": "could not finish", "style": "error", "routineId": "r1"}),
            Some(&job),
        )
        .unwrap();
    assert!(failed.aside);
    assert_eq!(failed.topic_id.as_deref(), Some(job.as_str()));
    // Kai's reply in the run's thread stays in the job topic, and in the room (aside).
    let reply = put(&s, "k1", &Lane::in_thread("b", "routine-run1"), EntryKind::User, says("app"), false);
    assert_eq!(reply.topic_id.as_deref(), Some(job.as_str()));
    assert!(reply.aside);
}

#[test]
fn a_plain_once_notice_maps_no_thread_to_a_topic() {
    let s = store();
    s.insert_entry_once("plain-1", &Lane::main("b"), EntryKind::Notice, &json!({"text": "hi"})).unwrap();
    assert_eq!(s.thread_topic("b", "plain-1"), None);
}

#[test]
fn person_chats_and_group_rooms_never_get_the_mark_and_the_json_carries_it_only_when_set() {
    let s = store();
    for chat in ["sam", "room"] {
        let main = Lane::main(chat);
        assert!(!put(&s, &format!("p-{chat}"), &main, EntryKind::User, says("manager"), true).aside);
        assert!(!put(&s, &format!("n-{chat}"), &main, EntryKind::Notice, json!({"routineId": "r"}), true).aside);
        let e = put(&s, &format!("a-{chat}"), &main, EntryKind::Agent, json!({"text": "x"}), true);
        assert!(serde_json::to_value(&e).unwrap().get("aside").is_none());
    }
    let aside = put(&s, "x", &Lane::main("b"), EntryKind::User, says("manager"), false);
    assert_eq!(serde_json::to_value(&aside).unwrap()["aside"], true);
    let kai = put(&s, "y", &Lane::main("b"), EntryKind::User, says("app"), false);
    assert!(serde_json::to_value(&kai).unwrap().get("aside").is_none());
}

#[test]
fn the_owner_reads_leave_aside_lines_out_and_the_internal_history_does_not() {
    let s = store();
    let main = Lane::main("b");
    put(&s, "k1", &main, EntryKind::User, says("app"), false);
    put(&s, "k2", &main, EntryKind::Agent, json!({"text": "to kai", "final": true}), false);
    put(
        &s,
        "r1",
        &main,
        EntryKind::User,
        json!({"text": "brief", "task": true, "prompter": {"kind": "manager"}}),
        false,
    );
    put(&s, "t1", &Lane::in_thread("b", "r1"), EntryKind::Agent, json!({"text": "work", "final": true}), false);
    put(&s, "r2", &main, EntryKind::Agent, json!({"text": "quiet", "final": true}), true);
    let ids = |v: Vec<Entry>| v.into_iter().map(|e| e.id).collect::<Vec<_>>();
    assert_eq!(ids(s.history_owner("b", i64::MAX, 50).unwrap()), ["k1", "k2"]);
    assert_eq!(ids(s.history("b", i64::MAX, 50).unwrap()), ["k1", "k2", "r1", "r2"], "internal readers see all");
    // Only Kai's line counts for the badge: the room's reply and the quiet turn's are aside.
    assert_eq!(s.unread("b", 0, ReadScope::All), 1);
    assert_eq!(s.unread("b", 0, ReadScope::Chat), 1);
    // A thread under an aside root keeps its own count (a room still shows unread replies).
    assert_eq!(s.unread("b", 0, ReadScope::Thread("r1")), 1);
    let last = s.last_message("b").unwrap();
    assert_eq!(last.text, "to kai", "the roster preview skips aside lines");
}

fn old_db() -> (std::path::PathBuf, Store) {
    let dir = std::env::temp_dir().join(format!("kith-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("t.db");
    let s = Store::open(&db).unwrap();
    add_bots(&s);
    (db, s)
}

#[test]
fn the_backfill_marks_old_rows_once_and_leaves_person_chats_and_rooms_alone() {
    let (db, s) = old_db();
    let old = |id: &str, bot: &str, thread: Option<&str>, kind: &str, data: Value| {
        let thread = thread.map_or("NULL".to_owned(), |t| format!("'{t}'"));
        s.exec_for_test(&format!(
            "INSERT INTO entries(id, bot_id, thread_id, rev, kind, turn, data, created_at, updated_at)
             VALUES('{id}', '{bot}', {thread}, 1, '{kind}', 1, '{data}', 1, 1);"
        ));
    };
    old("kai", "b", None, "user", says("app"));
    old("mgr", "b", None, "user", json!({"prompter": {"kind": "manager"}, "task": true}));
    old("lbl", "b", None, "user", json!({"task": true, "thread": {"originLabel": "asked by architect"}}));
    old("lbl2", "b", None, "user", json!({"task": true, "thread": {"originLabel": "helper of coder"}}));
    old("lbl3", "b", None, "user", json!({"task": true, "thread": {"originLabel": "scheduled: nightly"}}));
    old("lbl4", "b", None, "user", json!({"task": true, "thread": {"originLabel": "asked from a terminal"}}));
    old("term", "b", None, "user", json!({"task": true, "thread": {"originLabel": "Kai terminal"}}));
    old("rt", "b", None, "notice", json!({"routineId": "r"}));
    old("ct", "b", None, "notice", json!({"coreTurn": 3}));
    old("bm", "b", None, "notice", json!({"botMessage": {"sourceBotId": "x"}}));
    old("plain", "b", None, "notice", json!({"text": "plain"}));
    old("in-mgr", "b", Some("mgr"), "agent", json!({"text": "work"}));
    old("in-kai", "b", Some("kai"), "agent", json!({"text": "work"}));
    old("reply", "b", None, "agent", json!({"text": "reply", "final": true}));
    old("sam-mgr", "sam", None, "user", json!({"prompter": {"kind": "manager"}}));
    old("room-n", "room", None, "notice", json!({"routineId": "r"}));
    drop(s);
    let rewind = || {
        let c = Connection::open(&db).unwrap();
        c.execute_batch("UPDATE kv SET v = '24' WHERE k = 'schema'; UPDATE entries SET aside = 0;").unwrap();
    };
    let marked = |db: &std::path::Path| -> Vec<String> {
        let c = Connection::open(db).unwrap();
        let mut st = c.prepare("SELECT id FROM entries WHERE aside = 1 ORDER BY id").unwrap();
        st.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
    };
    rewind();
    let s = Store::open(&db).unwrap();
    assert_eq!(s.kv_get("schema").as_deref(), Some(crate::store::schema::SCHEMA.to_string().as_str()));
    let first = marked(&db);
    assert_eq!(first, ["bm", "ct", "in-mgr", "lbl", "lbl2", "lbl3", "lbl4", "mgr", "rt"]);
    drop(s);
    // Run again: the same rows, nothing else, nothing deleted.
    Connection::open(&db).unwrap().execute_batch("UPDATE kv SET v = '24' WHERE k = 'schema';").unwrap();
    let s = Store::open(&db).unwrap();
    assert_eq!(marked(&db), first);
    assert_eq!(s.entry("reply").unwrap().thread_id, None, "main-lane replies stay where they were");
    assert!(!s.entry("reply").unwrap().aside, "no stored proof they share the prompt's turn");
    assert!(s.entry("in-mgr").unwrap().aside && !s.entry("in-kai").unwrap().aside);
    assert!(!s.entry("sam-mgr").unwrap().aside && !s.entry("room-n").unwrap().aside);
}
