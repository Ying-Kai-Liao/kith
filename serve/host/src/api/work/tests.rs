use super::*;
use crate::remote::identity::Identity;
use crate::store::{BotConfig, EntryKind, Lane, Store};
use std::sync::Arc;

const NOW: i64 = 1_800_000_000_000;
const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

struct Fixture {
    hub: Arc<Hub>,
    dir: std::path::PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("kith-workapi-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let hub = Hub::new(store, "work-api".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
        Self { hub, dir }
    }

    fn chat(&self, id: &str, project: Option<&str>, person: Option<&str>) {
        let config: BotConfig = serde_json::from_value(json!({
            "id": id, "name": id, "backend": "fixture", "cwd": self.dir, "hqAgent": id, "project": project,
            "person": person,
        }))
        .unwrap();
        self.hub.store.save_bot(&config).unwrap();
    }

    /// One line in the task thread `root` of `chat` (a new task when `root` is None); the id of the thread's root.
    fn say(&self, chat: &str, root: Option<&str>, who: &str, kind: EntryKind, text: &str, at: i64) -> String {
        let mut data = json!({"text": text});
        if kind == EntryKind::User {
            data["prompter"] = json!({"kind": who});
        }
        let lane = if let Some(r) = root {
            Lane::in_thread(chat, r)
        } else {
            data["task"] = true.into();
            Lane::main(chat)
        };
        let e = self.hub.store.insert_entry_at(&lane, kind, 1, &data, at).unwrap();
        root.map_or(e.id, str::to_owned)
    }

    fn items(&self, b: &Value) -> Value {
        work_items(&self.hub, b, NOW).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).unwrap();
    }
}

fn titles(section: &Value) -> Vec<String> {
    section["topics"].as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn sections_go_by_project_with_asks_first_then_newest_and_no_project_last() {
    let f = Fixture::new();
    f.chat("dev", Some("kith"), None);
    f.chat("pers", None, None);
    let a = f.say("dev", None, "app", EntryKind::User, "first", NOW - 5 * HOUR);
    let b = f.say("dev", None, "app", EntryKind::User, "second", NOW - 2 * HOUR);
    let c = f.say("pers", None, "terminal", EntryKind::User, "third", NOW - HOUR);
    // The older topic of the project has the question.
    f.say("dev", Some(&a), "", EntryKind::Agent, "Shall I go on?", NOW - 4 * HOUR);
    f.say("dev", Some(&b), "", EntryKind::Agent, "Done. Tests pass.", NOW - HOUR);
    let topic = |id: &str| f.hub.store.entry(id).unwrap().topic_id.unwrap();
    let out = f.items(&json!({}));
    let sections = out["sections"].as_array().unwrap();
    assert_eq!(sections.len(), 2);
    assert_eq!(sections[0]["project"], json!({"id": "kith", "name": "kith"}));
    assert!(sections[1]["project"].is_null(), "no project last");
    assert_eq!(titles(&sections[0]), [topic(&a), topic(&b)], "the ask first, then newest");
    assert_eq!(titles(&sections[1]), [topic(&c)]);
    let first = &sections[0]["topics"][0];
    assert_eq!(first["ask"]["text"], "Shall I go on?");
    assert_eq!(first["ask"]["chat"], "dev");
    assert_eq!(
        (first["kaiCount"].as_i64(), first["msgCount"].as_i64(), first["threadCount"].as_i64()),
        (Some(1), Some(2), Some(1))
    );
    assert_eq!(first["agents"], json!(["dev"]));
    assert_eq!(sections[0]["topics"][1]["lastLine"], "Done.");
    assert!(sections[0]["topics"][1].get("ask").is_none());
    assert!(out["rev"].as_i64().unwrap() > 0);
}

#[test]
fn an_ask_older_than_three_days_is_stale_and_not_the_owners_turn() {
    let f = Fixture::new();
    f.chat("dev", None, None);
    let fresh = f.say("dev", None, "app", EntryKind::User, "a", NOW - 4 * DAY);
    f.say("dev", Some(&fresh), "", EntryKind::Agent, "Is this right?", NOW - 2 * DAY);
    let old = f.say("dev", None, "app", EntryKind::User, "b", NOW - 6 * DAY);
    f.say("dev", Some(&old), "", EntryKind::Agent, "Which one?", NOW - 4 * DAY);
    let out = f.items(&json!({}));
    let topics = out["sections"][0]["topics"].as_array().unwrap();
    let by_id = |root: &str| {
        let id = f.hub.store.entry(root).unwrap().topic_id.unwrap();
        topics.iter().find(|t| t["id"] == id.as_str()).unwrap().clone()
    };
    assert_eq!(by_id(&fresh)["ask"]["text"], "Is this right?");
    let stale = by_id(&old);
    assert!(stale.get("ask").is_none());
    assert_eq!(stale["staleAsk"], "Which one?");
}

#[test]
fn every_topic_but_small_is_listed_and_small_ones_are_counted() {
    let f = Fixture::new();
    f.chat("dev", None, None);
    f.say("dev", None, "app", EntryKind::User, "mine", NOW - HOUR);
    // A manager's thread the owner never wrote in (listed), and a small chat (counted only).
    let run = f.say("dev", None, "manager", EntryKind::User, "build it", NOW - HOUR);
    f.say("dev", Some(&run), "", EntryKind::Agent, "built", NOW - HOUR);
    let chat = f.say("dev", None, "app", EntryKind::User, "hi", NOW - HOUR);
    let small = f.hub.store.entry(&chat).unwrap().topic_id.unwrap();
    f.hub.store.exec_for_test(&format!("UPDATE topics SET kind = 'small' WHERE id = '{small}'"));
    let out = f.items(&json!({}));
    assert_eq!(out["counts"], json!({"agentRunsWithoutYou": 0, "smallChats": 1}));
    let topics = out["sections"][0]["topics"].as_array().unwrap();
    assert_eq!(topics.len(), 2);
    assert!(topics.iter().any(|t| t["kaiCount"] == 1), "the owner's own topic keeps its kaiCount");
}

#[test]
fn a_merged_topic_adds_into_its_root_and_never_shows_as_its_own_row() {
    let f = Fixture::new();
    f.chat("dev", None, None);
    let a = f.say("dev", None, "app", EntryKind::User, "one", NOW - 3 * HOUR);
    let b = f.say("dev", None, "app", EntryKind::User, "two", NOW - 2 * HOUR);
    f.say("dev", Some(&b), "", EntryKind::Agent, "reply", NOW - HOUR);
    let (ta, tb) = (f.hub.store.entry(&a).unwrap().topic_id.unwrap(), f.hub.store.entry(&b).unwrap().topic_id.unwrap());
    f.hub.store.merge_topics(&tb, &ta).unwrap();
    let out = f.items(&json!({}));
    let topics = out["sections"][0]["topics"].as_array().unwrap();
    assert_eq!(topics.len(), 1);
    assert_eq!(topics[0]["id"], ta.as_str());
    assert_eq!(
        (topics[0]["msgCount"].as_i64(), topics[0]["kaiCount"].as_i64(), topics[0]["threadCount"].as_i64()),
        (Some(3), Some(2), Some(2))
    );
    // Entries read through the alias too, from either id, oldest first within the page.
    for id in [&ta, &tb] {
        let page = topic_entries(&f.hub, &json!({"topicId": id})).unwrap();
        let texts: Vec<&str> =
            page["entries"].as_array().unwrap().iter().map(|e| e["data"]["text"].as_str().unwrap()).collect();
        assert_eq!(texts, ["one", "two", "reply"]);
    }
}

#[test]
fn topic_entries_page_newest_first_and_leave_out_a_deleted_chat() {
    let f = Fixture::new();
    f.chat("dev", None, None);
    let root = f.say("dev", None, "app", EntryKind::User, "m0", NOW - 10 * HOUR);
    let topic = f.hub.store.entry(&root).unwrap().topic_id.unwrap();
    for n in 1..5 {
        f.say("dev", Some(&root), "", EntryKind::Agent, &format!("m{n}"), NOW - (10 - n) * HOUR);
    }
    let texts = |v: &Value| -> Vec<String> {
        v["entries"].as_array().unwrap().iter().map(|e| e["data"]["text"].as_str().unwrap().to_owned()).collect()
    };
    let first = topic_entries(&f.hub, &json!({"topicId": topic, "limit": 2})).unwrap();
    assert_eq!(texts(&first), ["m3", "m4"]);
    let before = first["entries"][0]["seq"].as_i64().unwrap();
    let second = topic_entries(&f.hub, &json!({"topicId": topic, "limit": 2, "before": before})).unwrap();
    assert_eq!(texts(&second), ["m1", "m2"]);
    f.hub.store.exec_for_test("UPDATE bots SET deleted = 1 WHERE id = 'dev'");
    assert_eq!(texts(&topic_entries(&f.hub, &json!({"topicId": topic})).unwrap()), Vec::<String>::new());
    assert!(f.items(&json!({}))["sections"].as_array().unwrap().is_empty(), "the topic drops out of Work");
}

#[test]
fn an_invitees_chat_is_left_out_and_the_filters_narrow_the_list() {
    let f = Fixture::new();
    f.chat("dev", Some("kith"), None);
    f.chat("other", None, None);
    f.chat("theirs", None, Some("sam"));
    f.say("dev", None, "app", EntryKind::User, "x", NOW - HOUR);
    f.say("other", None, "app", EntryKind::User, "y", NOW - HOUR);
    f.say("theirs", None, "app", EntryKind::User, "z", NOW - HOUR);
    assert_eq!(f.items(&json!({}))["sections"].as_array().unwrap().len(), 2, "the invitee's chat has no topic");
    let by_project = f.items(&json!({"project": "kith"}));
    assert_eq!(by_project["sections"].as_array().unwrap().len(), 1);
    let by_agent = f.items(&json!({"agent": "other"}));
    assert_eq!(by_agent["sections"][0]["topics"][0]["agents"], json!(["other"]));
    assert_eq!(by_agent["sections"].as_array().unwrap().len(), 1);
}

#[test]
fn the_agent_filter_counts_what_work_lists_for_that_agent() {
    let f = Fixture::new();
    f.chat("dev", None, None);
    f.chat("other", None, None);
    f.say("dev", None, "a", EntryKind::User, "x", NOW - HOUR);
    f.say("dev", None, "b", EntryKind::User, "y", NOW - 2 * HOUR);
    f.say("other", None, "c", EntryKind::User, "z", NOW - HOUR);
    let topics = |v: &Value| -> Vec<Value> {
        v["sections"].as_array().unwrap().iter().flat_map(|s| s["topics"].as_array().unwrap().clone()).collect()
    };
    let owned = |t: &Value, who: &str| t["agents"].as_array().unwrap().iter().any(|a| a == who);
    let all = topics(&f.items(&json!({})));
    let dev = topics(&f.items(&json!({"agent": "dev"})));
    assert!(!dev.is_empty() && dev.len() < all.len(), "the filter narrows to dev's topics");
    assert_eq!(dev.len(), all.iter().filter(|t| owned(t, "dev")).count(), "the filter and Work's list agree");
    assert_eq!(topics(&f.items(&json!({"agent": "nobody"}))).len(), 0);
}

#[test]
fn a_topic_event_follows_each_message_and_no_tool_line() {
    let f = Fixture::new();
    f.chat("dev", None, None);
    let mut rx = f.hub.events.subscribe();
    let lane = Lane::main("dev");
    let e = f
        .hub
        .add_entry(&lane, EntryKind::User, 1, &json!({"text": "go", "task": true, "prompter": {"kind": "app"}}))
        .unwrap();
    f.hub.add_entry(&Lane::in_thread("dev", &e.id), EntryKind::Tool, 1, &json!({"text": "ls"}));
    let mut types = vec![];
    while let Ok(v) = rx.try_recv() {
        types.push((v["type"].as_str().unwrap().to_owned(), v["id"].as_str().map(str::to_owned)));
    }
    let topic = e.topic_id.clone().unwrap();
    assert_eq!(
        types,
        [("entry".into(), None), ("topic".into(), Some(topic)), ("entry".into(), None)],
        "one topic event for the message, none for the tool line"
    );
}

#[test]
fn a_bot_an_agent_rename_folded_into_another_owns_no_topic() {
    let f = Fixture::new();
    f.chat("dev", None, None);
    f.chat("folded", None, None);
    f.say("dev", None, "app", EntryKind::User, "mine", NOW - HOUR);
    f.say("folded", None, "app", EntryKind::User, "left behind", NOW - HOUR);
    let mut cfg = f.hub.store.bot("folded").unwrap().unwrap().config;
    cfg.merged_into = Some("dev".into());
    f.hub.store.save_bot(&cfg).unwrap();

    let topics = |b: Value| -> Vec<Value> {
        f.items(&b)["sections"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|s| s["topics"].as_array().unwrap().clone())
            .collect()
    };
    let all = topics(json!({}));
    assert_eq!(all.len(), 1, "the folded bot is not a second Work owner");
    assert_eq!(all[0]["agents"], json!(["dev"]));
    assert!(topics(json!({"agent": "folded"})).is_empty(), "nor can it be asked for");
}
