//! `topic_assign`: which topic each writer's line gets, by rule (designs/2026-11-29-work-topics, v52).

#![allow(clippy::unwrap_used, clippy::too_many_arguments, clippy::needless_pass_by_value)]

use super::{Entry, EntryKind, Lane, Store};
use serde_json::{Value, json};
use std::sync::Arc;

fn store() -> Store {
    let s = Store::open(std::path::Path::new(":memory:")).unwrap();
    for (id, extra) in [
        ("b", ""),
        ("proj", r#","project":"kith""#),
        ("sp", r#","project":"site-proj""#),
        ("sam", r#","person":"sam""#),
        ("room", r#","kind":"group","members":["b"]"#),
    ] {
        s.exec_for_test(&format!(
            r#"INSERT INTO bots(id, rev, config) VALUES('{id}', 1, '{{"id":"{id}","name":"{id}","backend":"claude","cwd":"/"{extra}}}');"#
        ));
    }
    s
}

fn put(s: &Store, id: &str, lane: &Lane, kind: EntryKind, data: Value, at: i64, hint: Option<&str>) -> Entry {
    s.insert_entry_stamped(id, lane, kind, 1, &data, at, None, hint, false).unwrap().0
}

fn says(who: &str, text: &str) -> Value {
    json!({"text": text, "prompter": {"kind": who}})
}

fn task_root(who: &str) -> Value {
    json!({"text": "fix it", "task": true, "prompter": {"kind": who}})
}

fn from_manager(text: &str) -> Value {
    says("manager", text)
}

#[test]
fn a_task_thread_is_one_topic_for_the_owner_and_the_agent() {
    let s = store();
    let root = put(&s, "r1", &Lane::main("b"), EntryKind::User, task_root("app"), 1, None);
    let topic = root.topic_id.clone().expect("a task root starts a topic");
    let t = Lane::in_thread("b", "r1");
    assert_eq!(put(&s, "m2", &t, EntryKind::User, says("app", "and"), 2, None).topic_id.as_ref(), Some(&topic));
    assert_eq!(put(&s, "a1", &t, EntryKind::Agent, json!({"text": "ok"}), 3, None).topic_id.as_ref(), Some(&topic));
    let row = s.topic(&topic).unwrap();
    assert_eq!((row.kind.as_str(), row.title_src.as_str()), ("thread", "fallback"));
    // The owner's own words in a chat with no task are in no topic; nor is a notice, or a line nobody stamped.
    assert_eq!(put(&s, "x", &Lane::main("b"), EntryKind::User, says("app", "hi"), 4, None).topic_id, None);
    assert_eq!(put(&s, "n", &Lane::main("b"), EntryKind::Notice, json!({"text": "n"}), 5, None).topic_id, None);
    assert_eq!(put(&s, "u", &t, EntryKind::User, json!({"text": "raw"}), 6, None).topic_id, None);
}

#[test]
fn two_fast_inserts_into_a_new_thread_make_one_topic() {
    let s = Arc::new(store());
    let handles: Vec<_> = (0..4)
        .map(|i| {
            let s = s.clone();
            std::thread::spawn(move || {
                let lane = Lane::in_thread("b", "t");
                put(&s, &format!("m{i}"), &lane, EntryKind::User, from_manager("go"), i, None).topic_id
            })
        })
        .collect();
    let topics: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert!(topics.iter().all(|t| t.is_some() && *t == topics[0]), "{topics:?}");
    assert_eq!(s.topic_count_for_test(), 1);
}

#[test]
fn a_running_turns_topic_beats_a_prompt_that_lands_meanwhile() {
    let s = store();
    let a = put(&s, "r1", &Lane::main("b"), EntryKind::User, task_root("app"), 1, None).topic_id.unwrap();
    let other = s.job_topic("b", "daily", "daily").unwrap();
    let t = Lane::in_thread("b", "r1");
    // The turn runs in `other`; a prompt that lands meanwhile is in the thread's topic and doesn't move the replies.
    let prompt = put(&s, "m2", &t, EntryKind::User, says("app", "also"), 2, Some(&other));
    assert_eq!(prompt.topic_id.as_deref(), Some(a.as_str()), "a prompt never takes the turn's hint");
    let reply = put(&s, "a1", &t, EntryKind::Agent, json!({}), 3, Some(&other));
    assert_eq!(reply.topic_id.as_deref(), Some(other.as_str()));
    let card = put(&s, "a2", &t, EntryKind::Permission, json!({}), 4, Some(&other));
    assert_eq!(card.topic_id.as_deref(), Some(other.as_str()));
    // With no turn running, the thread's topic.
    assert_eq!(put(&s, "a3", &t, EntryKind::Agent, json!({}), 5, None).topic_id.as_deref(), Some(a.as_str()));
}

#[test]
fn a_schedule_has_one_topic_per_job_and_the_owner_in_its_thread_gets_his_own() {
    let s = store();
    let job = |id: &str| {
        let d = json!({"text": "run", "prompter": {"kind": "schedule", "name": "daily"}});
        put(&s, id, &Lane::main("b"), EntryKind::User, d, 1, None).topic_id.unwrap()
    };
    let (j1, j2) = (job("s1"), job("s2"));
    assert_eq!(j1, j2);
    let t = s.topic(&j1).unwrap();
    assert_eq!((t.kind.as_str(), t.key.as_deref()), ("schedule", Some("job:b:daily")));
    assert_eq!(s.job_topic("b", "daily", "daily").unwrap(), j1, "the routine's own start finds the same topic");
    // The owner writes in a thread the schedule opened: a thread topic of his own.
    let kai = put(&s, "k1", &Lane::in_thread("b", "s1"), EntryKind::User, says("app", "why?"), 2, None);
    let kai = s.topic(kai.topic_id.as_deref().unwrap()).unwrap();
    assert_eq!(kai.kind, "thread");
    assert_ne!(kai.id, j1);
}

#[test]
fn a_machine_prompt_naming_a_pr_goes_to_the_prs_topic_unless_the_owner_started_the_thread() {
    let s = store();
    let url = from_manager("see https://github.com/acme/site/pull/12 please");
    let pr = put(&s, "p1", &Lane::main("b"), EntryKind::User, url, 1, None).topic_id.unwrap();
    let t = s.topic(&pr).unwrap();
    assert_eq!((t.kind.as_str(), t.key.as_deref(), t.title.as_str()), ("pr", Some("pr:acme/site#12"), "PR #12"));
    // The same URL again is the same topic; without a URL or a project there is no repo, so no PR topic.
    let again =
        put(&s, "p2", &Lane::main("b"), EntryKind::User, from_manager("https://github.com/acme/site/pull/12"), 2, None);
    assert_eq!(again.topic_id.as_deref(), Some(pr.as_str()));
    // (Another sender, so the manager's recent main-lane topic isn't just continued.)
    let bare = put(&s, "p3", &Lane::main("b"), EntryKind::User, says("agent", "review PR #12"), 3, None);
    assert_ne!(bare.topic_id.as_deref(), Some(pr.as_str()));
    // With the agent's project the repo is the project, and the key carries it.
    let by_project = put(&s, "p4", &Lane::main("proj"), EntryKind::User, from_manager("review PR #12"), 4, None);
    assert_eq!(s.topic(by_project.topic_id.as_deref().unwrap()).unwrap().key.as_deref(), Some("pr:kith#12"));
    // A thread the owner started: a PR number never moves a message.
    let mine = put(&s, "r1", &Lane::main("b"), EntryKind::User, task_root("app"), 5, None).topic_id.unwrap();
    let url = from_manager("https://github.com/acme/site/pull/12");
    let m = put(&s, "p5", &Lane::in_thread("b", "r1"), EntryKind::User, url, 6, None);
    assert_eq!(m.topic_id.as_deref(), Some(mine.as_str()));
    // Only a machine's prompt matches: the owner's own mention is just his thread.
    let own = json!({"text": "PR #12 https://github.com/acme/site/pull/12", "task": true, "prompter": {"kind": "app"}});
    let own = put(&s, "p6", &Lane::main("b"), EntryKind::User, own, 7, None);
    assert_ne!(own.topic_id.as_deref(), Some(pr.as_str()));
}

#[test]
fn a_main_lane_prompt_from_another_sender_is_a_topic_that_goes_on_while_it_is_recent() {
    let s = store();
    let from = |id: &str, name: &str, at: i64| {
        let d = json!({"text": "hello", "prompter": {"kind": "agent", "name": name}});
        put(&s, id, &Lane::main("b"), EntryKind::User, d, at, None).topic_id.unwrap()
    };
    let a1 = from("a1", "coder", 1_000);
    assert_eq!(from("a2", "coder", 2_000), a1, "the same sender within the idle time");
    assert_ne!(from("b1", "designer", 3_000), a1, "another sender is another topic");
    assert_ne!(from("a3", "coder", 2_000 + 11 * 60 * 1000), a1, "after the idle time it is a new topic");
}

#[test]
fn a_merge_is_an_alias_one_hop_deep_and_entries_keep_their_ids() {
    let s = store();
    let root = |id: &str, at: i64| put(&s, id, &Lane::main("b"), EntryKind::User, task_root("app"), at, None);
    let (ta, tb, tc) =
        (root("r1", 1).topic_id.unwrap(), root("r2", 2).topic_id.unwrap(), root("r3", 3).topic_id.unwrap());
    s.merge_topics(&tc, &ta).unwrap();
    s.merge_topics(&ta, &tb).unwrap();
    // The root's aliases moved with it, in one hop.
    assert_eq!(s.topic(&tc).unwrap().merged_into.as_deref(), Some(tb.as_str()));
    assert_eq!(s.topic(&ta).unwrap().merged_into.as_deref(), Some(tb.as_str()));
    assert_eq!(s.topic_root(&tc), tb);
    // The thread, the hint and a new line resolve through it; the old lines keep what they were written with.
    assert_eq!(s.thread_topic("b", "r1").as_deref(), Some(tb.as_str()));
    let line = put(&s, "m", &Lane::in_thread("b", "r1"), EntryKind::Agent, json!({}), 4, Some(&tc));
    assert_eq!(line.topic_id.as_deref(), Some(tb.as_str()));
    assert_eq!(s.entry("r1").unwrap().topic_id.as_deref(), Some(ta.as_str()));
    // A different kind is refused, and so is an unknown id.
    let job = s.job_topic("b", "daily", "daily").unwrap();
    assert!(s.merge_topics(&job, &tb).is_err());
    assert!(s.merge_topics("nope", &tb).is_err());
}

#[test]
fn invitee_and_room_chats_never_get_a_topic() {
    let s = store();
    for bot in ["sam", "room"] {
        let root = put(&s, &format!("r-{bot}"), &Lane::main(bot), EntryKind::User, task_root("app"), 1, None);
        assert_eq!(root.topic_id, None, "{bot}");
        let t = Lane::in_thread(bot, &root.id);
        assert_eq!(put(&s, &format!("a-{bot}"), &t, EntryKind::Agent, json!({}), 2, Some("any")).topic_id, None);
    }
    assert_eq!(s.topic_count_for_test(), 0);
}

/// What hq knows, always the same list, so tests that read it can run side by side.
fn seed_projects() {
    let site = kith_wire::kernel::Project {
        id: "site-proj".into(),
        remotes: vec!["git@github.com:acme/site.git".into()],
        ..Default::default()
    };
    crate::agent::project::remember(&[site]);
}

#[test]
fn an_imported_threads_replies_and_later_briefs_stay_in_the_prs_topic() {
    let s = store();
    let brief = from_manager("review https://github.com/acme/site/pull/12");
    let pr = put(&s, "p1", &Lane::main("b"), EntryKind::User, brief, 1, None).topic_id.unwrap();
    let t = Lane::in_thread("b", "p1");
    // No actor turn here, so no hint: the reply falls back to the thread's topic.
    assert_eq!(
        put(&s, "a1", &t, EntryKind::Agent, json!({"text": "ok"}), 2, None).topic_id.as_deref(),
        Some(pr.as_str())
    );
    // A follow-up that names no PR is still the PR's.
    let more = put(&s, "p2", &t, EntryKind::User, from_manager("and the tests?"), 3, None);
    assert_eq!(more.topic_id.as_deref(), Some(pr.as_str()));
    assert_eq!(s.topic_count_for_test(), 1);
}

#[test]
fn a_schedule_threads_replies_are_the_jobs_and_the_owners_words_there_start_his_own_topic() {
    let s = store();
    let d = json!({"text": "run", "prompter": {"kind": "schedule", "name": "nightly-1"}});
    let job = put(&s, "s1", &Lane::main("b"), EntryKind::User, d, 1, None).topic_id.unwrap();
    let t = Lane::in_thread("b", "s1");
    assert_eq!(put(&s, "a1", &t, EntryKind::Agent, json!({}), 2, None).topic_id.as_deref(), Some(job.as_str()));
    let kai = put(&s, "k1", &t, EntryKind::User, says("app", "why?"), 3, None).topic_id.unwrap();
    assert_ne!(kai, job);
    // The thread is his from here on, and what the agent says next with it.
    assert_eq!(put(&s, "a2", &t, EntryKind::Agent, json!({}), 4, None).topic_id.as_deref(), Some(kai.as_str()));
    // A routine whose id is not its name is one topic whichever way it starts.
    assert_eq!(s.job_topic("b", "nightly-1", "Nightly").unwrap(), job);
}

#[test]
fn a_pr_named_by_url_and_by_number_is_one_topic() {
    seed_projects();
    let s = store();
    let url = from_manager("see https://github.com/Acme/Site/pull/12");
    let a = put(&s, "p1", &Lane::main("b"), EntryKind::User, url, 1, None).topic_id.unwrap();
    // Another sender, so it is the PR rule and not the last topic going on.
    let by_number = put(&s, "p2", &Lane::main("sp"), EntryKind::User, from_manager("review PR #12"), 2, None);
    assert_eq!(by_number.topic_id.as_deref(), Some(a.as_str()));
    assert_eq!(s.topic(&a).unwrap().key.as_deref(), Some("pr:acme/site#12"));
}

#[test]
fn a_bare_hash_with_a_small_number_is_not_a_pr() {
    seed_projects();
    let s = store();
    let d = from_manager("#1 priority: the build");
    let t = put(&s, "p1", &Lane::main("sp"), EntryKind::User, d, 1, None).topic_id.unwrap();
    assert_eq!(s.topic(&t).unwrap().kind, "thread");

    let t = put(&s, "p2", &Lane::main("sp"), EntryKind::User, says("agent", "fix #123"), 2, None);
    assert_eq!(s.topic(t.topic_id.as_deref().unwrap()).unwrap().kind, "pr");
}
