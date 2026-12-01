//! `topic_names`: thread topics named from the summary, the agent's first line or a machine prompt.

#![allow(clippy::unwrap_used, clippy::too_many_arguments)]

use super::topic_names::{agent_title, prompt_title, summary_title};
use super::{Entry, EntryKind, Lane, Store};
use serde_json::{Value, json};

fn store() -> Store {
    let s = Store::open(std::path::Path::new(":memory:")).unwrap();
    s.exec_for_test(
        r#"INSERT INTO bots(id, rev, config) VALUES('b', 1, '{"id":"b","name":"b","backend":"claude","cwd":"/"}');"#,
    );
    s
}

#[allow(clippy::needless_pass_by_value)]
fn put(s: &Store, id: &str, lane: &Lane, kind: EntryKind, data: Value, at: i64) -> Entry {
    s.insert_entry_stamped(id, lane, kind, 1, &data, at, None, None, false).unwrap().0
}

fn task(s: &Store, id: &str, who: &str, text: &str) -> String {
    let data = json!({"text": text, "task": true, "prompter": {"kind": who}});
    put(s, id, &Lane::main("b"), EntryKind::User, data, 1).topic_id.unwrap()
}

#[test]
fn a_summary_title_is_its_first_sentence_without_the_lead_in_seven_words() {
    assert_eq!(
        summary_title("The user asked to fix the flaky login test in the cloud worker today. Then more.").as_deref(),
        Some("Fix the flaky login test in the")
    );
    assert_eq!(
        summary_title("Kai wants a dark mode for the Work page.").as_deref(),
        Some("A dark mode for the Work page")
    );
    assert_eq!(summary_title("This thread is about the invite flow!").as_deref(), Some("The invite flow"));
    assert_eq!(summary_title("Kaizen board cleanup done.").as_deref(), Some("Kaizen board cleanup done"));
    assert_eq!(summary_title("ok").as_deref(), None);
    assert_eq!(summary_title("   ").as_deref(), None);
}

#[test]
fn a_weaker_source_never_renames_a_stronger_one_and_a_newer_summary_wins() {
    let s = store();
    let topic = task(&s, "r1", "app", "fix it");
    let t = Lane::in_thread("b", "r1");
    // The agent's first line names the fallback topic.
    put(&s, "a1", &t, EntryKind::Agent, json!({"text": "Looking at the login worker now."}), 2);
    let row = s.topic(&topic).unwrap();
    assert_eq!((row.title.as_str(), row.title_src.as_str()), ("Looking at the login worker now", "agent"));
    // A later agent line doesn't rename it.
    put(&s, "a2", &t, EntryKind::Agent, json!({"text": "Done with the second part of it."}), 3);
    assert_eq!(s.topic(&topic).unwrap().title, "Looking at the login worker now");
    // A summary beats the agent, and a newer summary beats an older one.
    assert!(s.name_thread_from_summary("b", "r1", "The user asked for a login fix. More.").unwrap().is_some());
    assert_eq!(s.topic(&topic).unwrap().title_src, "summary");
    assert!(s.name_thread_from_summary("b", "r1", "Login fix shipped and checked.").unwrap().is_some());
    assert_eq!(s.topic(&topic).unwrap().title, "Login fix shipped and checked");
    // An agent line can't undo it.
    put(&s, "a3", &t, EntryKind::Agent, json!({"text": "Another line entirely different."}), 4);
    assert_eq!(s.topic(&topic).unwrap().title, "Login fix shipped and checked");
}

#[test]
fn an_owner_title_stays() {
    let s = store();
    let topic = task(&s, "r1", "app", "fix it");
    s.set_owner_title_for_test(&topic, "Mine");
    assert!(s.name_thread_from_summary("b", "r1", "Login fix shipped and checked.").unwrap().is_none());
    put(&s, "a1", &Lane::in_thread("b", "r1"), EntryKind::Agent, json!({"text": "Looking at the login worker."}), 2);
    let row = s.topic(&topic).unwrap();
    assert_eq!((row.title.as_str(), row.title_src.as_str()), ("Mine", "owner"));
}

#[test]
fn a_main_summary_and_a_thread_without_a_topic_name_nothing() {
    let s = store();
    let topic = task(&s, "r1", "app", "fix it");
    assert!(s.name_thread_from_summary("b", "main:b", "Login fix shipped and checked.").unwrap().is_none());
    assert!(s.name_thread_from_summary("b", "nope", "Login fix shipped and checked.").unwrap().is_none());
    assert!(s.name_thread_from_summary("b", "r1", "ok").unwrap().is_none());
    assert_eq!(s.topic(&topic).unwrap().title, "Chat");
}

#[test]
fn a_prompt_title_comes_only_from_a_long_enough_non_owner_prompt() {
    let s = store();
    let long = "Review the open PR for the invite flow. It is big.";
    let theirs = put(
        &s,
        "m1",
        &Lane::main("b"),
        EntryKind::User,
        json!({"text": long, "prompter": {"kind": "manager", "name": "m"}}),
        1,
    );
    let row = s.topic(&theirs.topic_id.unwrap()).unwrap();
    assert_eq!((row.title.as_str(), row.title_src.as_str()), ("Review the open PR for the invite", "prompt"));
    let data = json!({"text": "Do it now please", "prompter": {"kind": "agent", "name": "z"}});
    let short = put(&s, "m2", &Lane::main("b"), EntryKind::User, data, 2);
    assert_eq!(s.topic(&short.topic_id.unwrap()).unwrap().title_src, "fallback");
    let kai = task(&s, "r9", "app", "Review the open PR for the invite flow please");
    let row = s.topic(&kai).unwrap();
    assert_eq!((row.title.as_str(), row.title_src.as_str()), ("Chat", "fallback"));
    assert_eq!(prompt_title("too short"), None);
    assert_eq!(agent_title("\n").as_deref(), None);
}

#[test]
fn an_alias_topic_resolves_to_its_root() {
    let s = store();
    let a = task(&s, "r1", "app", "one");
    let b = task(&s, "r2", "app", "two");
    s.merge_topics(&b, &a).unwrap();
    assert!(s.name_thread_from_summary("b", "r2", "Invite flow rework shipped.").unwrap().is_some());
    assert_eq!(s.topic(&a).unwrap().title, "Invite flow rework shipped");
    assert_eq!(s.topic(&b).unwrap().title, "Chat");
}
