//! What a person's scheduled run sends: into their own chat with the agent, made if there is none, with one push to
//! them, and never into the owner's. A run file the host does not understand posts nothing anywhere.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use crate::LockExt;
use crate::remote::identity::Identity;
use crate::remote::push::PUSHED;
use crate::store::{BotConfig, Device, DeviceSource, Scope, Store, now_ms};

struct Rig {
    hub: Arc<Hub>,
    dir: PathBuf,
    root: PathBuf,
    /// The owner's chat with `echo`, and the template a person's chat is made from.
    own: String,
    /// `create_bot` and a push both spawn: the drain runs off the runtime, as in the host.
    rt: tokio::runtime::Runtime,
}

/// Chat ids are fresh: the push recorder and its throttle are shared by every test of the process.
fn rig() -> Rig {
    let dir = std::env::temp_dir().join(format!("kith-run-outbox-person-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir.join("db")).unwrap();
    let own = uuid::Uuid::new_v4().to_string();
    let cfg: BotConfig = serde_json::from_value(json!({
        "id": own, "name": "Echo", "backend": "claude", "cwd": dir.to_string_lossy(), "hqAgent": "echo", "kind": "agent",
    }))
    .unwrap();
    store.save_bot(&cfg).unwrap();
    let hub = Hub::new(store, "t".into(), Identity::load_or_create(&dir).unwrap(), "t".into(), 0);
    // Without a relay `notify` stops before it picks devices. Nothing listens there.
    hub.store.kv_set("relay_url", "https://127.0.0.1:9").unwrap();
    for (key, person) in [("owner-phone", None), ("sam-phone", Some("sam"))] {
        hub.store
            .put_device(&Device {
                key: key.into(),
                name: "Phone".into(),
                platform: "ios".into(),
                source: DeviceSource::Account,
                grant_id: None,
                scopes: vec![Scope::Control],
                lease_until: None,
                created_at: now_ms(),
                last_seen_at: None,
                person_id: person.map(str::to_owned),
            })
            .unwrap();
        hub.store.add_push_ticket(&format!("t-{key}"), key, None, None, "Phone").unwrap();
    }
    allow(&hub, "echo sam");
    let rt = tokio::runtime::Runtime::new().unwrap();
    Rig { hub, root: dir.join("outbox"), dir, own, rt }
}

/// Who may use which agent, in place of kith-auth (`deliver`).
fn allow(hub: &Hub, pairs: &str) {
    hub.store.kv_set("test_access", pairs).unwrap();
}

fn run(r: &Rig, hub: &Arc<Hub>) {
    let _on = r.rt.enter();
    drain(hub, &r.root, &|_| None);
}

/// A scheduled run's box, as its starter leaves it.
fn sched(r: &Rig, run: &str, meta: &Value) -> PathBuf {
    let dir = r.root.join(run);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(r.root.join(format!("{run}.json")), meta.to_string()).unwrap();
    dir
}

fn sams(person: &str, job: &str) -> Value {
    json!({"agent": "echo", "person": person, "via": "schedule", "job": job, "cron": "0 7 * * *", "at": 1})
}

fn item(dir: &Path, stem: &str, body: &Value) {
    std::fs::write(dir.join(format!("{stem}.json")), body.to_string()).unwrap();
}

fn said(dir: &Path, stem: &str, text: &str) {
    item(dir, stem, &json!({"as": "echo", "text": text}));
}

fn chats_of(hub: &Hub, person: &str) -> Vec<String> {
    hub.store
        .bots()
        .unwrap()
        .into_iter()
        .filter(|b| !b.deleted && b.config.person.as_deref() == Some(person))
        .map(|b| b.config.id)
        .collect()
}

fn texts(hub: &Hub, chat: &str) -> Vec<String> {
    let mut all = hub.store.history(chat, i64::MAX, 100).unwrap();
    all.sort_by_key(|e| e.seq);
    all.into_iter().filter_map(|e| e.data["text"].as_str().map(str::to_owned)).collect()
}

fn pushed(chat: &str) -> Vec<String> {
    PUSHED.locked().iter().filter(|(c, _)| c == chat).map(|(_, k)| k.clone()).collect()
}

fn owner_is_quiet(r: &Rig) {
    assert_eq!(texts(&r.hub, &r.own), Vec::<String>::new(), "the owner's chat");
    assert_eq!(r.hub.store.posts_page(None, 10).unwrap().len(), 0, "the Feed");
    assert_eq!(pushed(&r.own), Vec::<String>::new(), "no push for the owner's chat");
}

#[test]
fn a_persons_run_makes_their_chat_posts_in_it_and_pushes_them_once() {
    let r = rig();
    let dir = sched(&r, "sched-echo-news-1", &sams("sam", "news"));
    said(&dir, "1", "the news");
    assert_eq!(chats_of(&r.hub, "sam"), Vec::<String>::new());
    run(&r, &r.hub);
    run(&r, &r.hub);

    let chats = chats_of(&r.hub, "sam");
    assert_eq!(chats.len(), 1, "their own 1:1 chat was made, once");
    assert_eq!(texts(&r.hub, &chats[0]), ["the news"]);
    assert_eq!(pushed(&chats[0]), ["sam-phone"], "one push, to them");
    let made = r.hub.store.bot(&chats[0]).unwrap().unwrap().config;
    assert_eq!((made.hq_agent.as_deref(), made.name.as_str()), (Some("echo"), "Echo"));
    assert!(made.tasks != Some(true) && !made.is_group());
    owner_is_quiet(&r);
}

#[test]
fn a_retry_and_a_restart_between_the_entry_and_the_push_post_and_push_nothing_new() {
    let r = rig();
    let dir = sched(&r, "sched-echo-news-2", &sams("sam", "news"));
    said(&dir, "1", "once");
    run(&r, &r.hub);
    let chat = chats_of(&r.hub, "sam")[0].clone();
    // The host stopped before it removed the item: the next start finds it again.
    said(&dir, "1", "once");
    let hub = Hub::new(
        Store::open(&r.dir.join("db")).unwrap(),
        "t".into(),
        Identity::load_or_create(&r.dir).unwrap(),
        "t".into(),
        0,
    );
    run(&r, &hub);
    assert_eq!(texts(&hub, &chat), ["once"]);
    assert_eq!(chats_of(&hub, "sam").len(), 1);
    assert_eq!(pushed(&chat), ["sam-phone"]);
    assert!(std::fs::read_dir(&dir).unwrap().next().is_none(), "the box is empty");
}

#[test]
fn a_person_who_may_no_longer_use_the_agent_gets_nothing_and_the_item_is_dropped() {
    let r = rig();
    allow(&r.hub, "");
    let dir = sched(&r, "sched-echo-news-3", &sams("sam", "news"));
    said(&dir, "1", "too late");
    run(&r, &r.hub);
    assert_eq!(chats_of(&r.hub, "sam"), Vec::<String>::new(), "no chat for a share that is gone");
    assert!(!root_has(&r, "sched-echo-news-3"), "dropped");
    owner_is_quiet(&r);
}

fn root_has(r: &Rig, run: &str) -> bool {
    std::fs::read_dir(r.root.join(run)).is_ok_and(|mut d| d.next().is_some())
        || std::fs::read_dir(r.root.join(TAKEN).join(run)).is_ok_and(|mut d| d.next().is_some())
}

#[test]
fn a_persons_run_file_written_before_and_with_a_share_number_both_work() {
    let r = rig();
    let old = sched(&r, "sched-echo-a-1", &json!({"agent": "echo", "person": "sam", "via": "schedule", "job": "a"}));
    said(&old, "1", "old file");
    let mut meta = sams("sam", "b");
    meta["share"] = json!(7);
    r.hub.store.kv_set("test_share", "echo sam 7").unwrap();
    let new = sched(&r, "sched-echo-b-1", &meta);
    said(&new, "1", "new file");
    run(&r, &r.hub);
    let chat = chats_of(&r.hub, "sam")[0].clone();
    let mut got = texts(&r.hub, &chat);
    got.sort();
    assert_eq!(got, ["new file", "old file"]);
}

#[test]
fn the_jobs_share_number_is_copied_into_the_run_file() {
    let job = json!({"id": "news", "person": "sam", "share": 7});
    assert_eq!(schedule_meta("echo", &job, Some("sam"), None, 1)["share"], 7);
    assert!(schedule_meta("echo", &json!({"id": "news"}), Some("sam"), None, 1).get("share").is_none());
}

/// A room is reached only through `Dest::Room`, which only the group routines build (`room_routines::clock`): a run file that
/// names that very room, a real one, is still set aside, and the room path posts once, as a line only the owner reads.
#[test]
fn a_run_file_naming_a_room_or_anything_unknown_posts_nothing_anywhere() {
    let r = rig();
    let room: BotConfig =
        serde_json::from_value(json!({"id": "room-1", "kind": "group", "name": "Crew", "members": [r.own]})).unwrap();
    r.hub.store.save_bot(&room).unwrap();
    let cases = [
        ("sched-echo-r-1", json!({"agent": "echo", "via": "schedule", "job": "r", "room": "room-1"})),
        ("sched-echo-r-2", json!({"agent": "echo", "person": "sam", "via": "schedule", "job": "r", "room": "room-1"})),
        ("sched-echo-r-3", json!({"agent": "echo", "via": "schedule", "job": "r", "dest": {"room": "room-1"}})),
        ("sched-echo-r-4", json!({"agent": "echo", "via": "room", "job": "r"})),
    ];
    let dirs: Vec<PathBuf> = cases
        .iter()
        .map(|(name, meta)| {
            let dir = sched(&r, name, meta);
            said(&dir, "1", "for a room");
            dir
        })
        .collect();
    run(&r, &r.hub);
    run(&r, &r.hub);
    owner_is_quiet(&r);
    assert_eq!(chats_of(&r.hub, "sam"), Vec::<String>::new(), "nor the person's");
    for ((name, _), dir) in cases.iter().zip(dirs) {
        assert!(dir.join("1.json").exists(), "{name}: nothing was taken");
        assert!(!r.root.join(format!("{name}.json")).exists(), "{name}: set aside, not asked again");
    }
    assert_eq!(texts(&r.hub, "room-1"), Vec::<String>::new(), "nor the room, through the person path");
    // The room path: the owner's line, once.
    let _on = r.rt.enter();
    let dest = Dest::Room { room: "room-1".into(), agent: Some(r.own.clone()) };
    let line = |chat: &BotConfig| {
        Ok(Some(deliver::Post {
            lane: Lane::main(&chat.id),
            kind: EntryKind::Notice,
            data: json!({"text": "Routine \"Brief\" did not run."}),
            alert: AlertKind::Failed,
        }))
    };
    let sent = deliver::deliver(&r.hub, &dest, "room-routine-run1", line).unwrap();
    let deliver::Sent::Added { chat, entry } = sent else { panic!("posted in the room") };
    assert_eq!(chat, "room-1");
    assert_eq!(r.hub.store.origin_gen(&entry.id), None, "unstamped: no person in the room is shown it");
    assert!(matches!(deliver::deliver(&r.hub, &dest, "room-routine-run1", line).unwrap(), deliver::Sent::Already));
    let gone = Dest::Room { room: r.own.clone(), agent: None };
    assert!(
        matches!(deliver::deliver(&r.hub, &gone, "room-routine-run2", line).unwrap(), deliver::Sent::Gone),
        "a 1:1 is no room"
    );
}

#[test]
fn a_persons_scheduled_page_and_brief_put_nothing_in_the_owners_feed() {
    let r = rig();
    let dir = sched(&r, "sched-echo-brief-1", &sams("sam", "morning-brief"));
    std::fs::write(dir.join("9-0"), "<html></html>").unwrap();
    item(&dir, "1", &json!({"as": "echo", "caption": "a page", "files": [{"file": "9-0", "name": "page.html"}]}));
    said(&dir, "2", "Your morning:\n- **Rain by noon** — take a coat (BOM, https://bom.gov.au/nsw)\n");
    run(&r, &r.hub);
    let chat = chats_of(&r.hub, "sam")[0].clone();
    assert_eq!(texts(&r.hub, &chat).len(), 2);
    owner_is_quiet(&r);
}

#[test]
fn a_persons_app_chat_item_and_the_owners_scheduled_run_send_no_push() {
    let r = rig();
    let cfg: BotConfig = serde_json::from_value(json!({
        "id": uuid::Uuid::new_v4().to_string(), "name": "Echo", "backend": "claude", "cwd": r.dir.to_string_lossy(),
        "hqAgent": "echo", "kind": "agent", "person": "sam",
    }))
    .unwrap();
    r.hub.store.save_bot(&cfg).unwrap();
    let app = make(&r.root, "echo", Some("sam")).unwrap();
    said(&app, "1", "a chat reply");
    let owners =
        sched(&r, "sched-echo-mine-1", &json!({"agent": "echo", "person": null, "via": "schedule", "job": "m"}));
    said(&owners, "1", "the owner's");
    run(&r, &r.hub);
    assert_eq!(texts(&r.hub, &cfg.id), ["a chat reply"]);
    assert_eq!(texts(&r.hub, &r.own), ["the owner's"]);
    assert_eq!(pushed(&cfg.id), Vec::<String>::new());
    assert_eq!(pushed(&r.own), Vec::<String>::new());
}

/// A job names a later id than the one their chat was made under: it is one person, with one chat.
#[test]
fn a_renamed_persons_old_and_new_id_both_reach_their_one_chat() {
    let r = rig();
    r.hub.store.kv_set("test_ids", "sam samuel").unwrap();
    let cfg: BotConfig = serde_json::from_value(json!({
        "id": uuid::Uuid::new_v4().to_string(), "name": "Echo", "backend": "claude", "cwd": r.dir.to_string_lossy(),
        "hqAgent": "echo", "kind": "agent", "person": "sam",
    }))
    .unwrap();
    r.hub.store.save_bot(&cfg).unwrap();
    for (run_name, person, text) in [("sched-echo-o-1", "sam", "old id"), ("sched-echo-n-1", "samuel", "new id")] {
        said(&sched(&r, run_name, &sams(person, "news")), "1", text);
        // One at a time: two alerts of one chat within five seconds are one push.
        run(&r, &r.hub);
    }
    let mut got = texts(&r.hub, &cfg.id);
    got.sort();
    assert_eq!(got, ["new id", "old id"]);
    assert_eq!(chats_of(&r.hub, "samuel"), Vec::<String>::new(), "no second chat");
    assert_eq!(chats_of(&r.hub, "sam"), std::slice::from_ref(&cfg.id));
}

#[test]
fn a_renamed_persons_run_pushes_the_chat_they_open_once() {
    let r = rig();
    r.hub.store.kv_set("test_ids", "sam samuel").unwrap();
    r.hub.store.put_person("sam", "Sam").unwrap();
    said(&sched(&r, "sched-echo-n-2", &sams("samuel", "news")), "1", "hello");
    run(&r, &r.hub);
    let chats = chats_of(&r.hub, "sam");
    assert_eq!(chats.len(), 1, "made under the id the host knows them by");
    assert_eq!(chats_of(&r.hub, "samuel"), Vec::<String>::new());
    assert_eq!(texts(&r.hub, &chats[0]), ["hello"]);
    assert_eq!(pushed(&chats[0]), ["sam-phone"]);
}

#[test]
fn ids_that_cannot_be_read_keep_the_item_for_later_and_make_no_chat() {
    let r = rig();
    r.hub.store.kv_set("test_ids", "?").unwrap();
    let dir = sched(&r, "sched-echo-q-1", &sams("sam", "news"));
    said(&dir, "1", "later");
    run(&r, &r.hub);
    assert_eq!(chats_of(&r.hub, "sam"), Vec::<String>::new());
    r.hub.store.kv_set("test_ids", "").unwrap();
    run(&r, &r.hub);
    let chats = chats_of(&r.hub, "sam");
    assert_eq!(texts(&r.hub, &chats[0]), ["later"]);
}

fn of_share(share: &Value) -> Value {
    let mut meta = sams("sam", "news");
    meta["share"] = share.clone();
    meta
}

#[test]
fn a_result_of_an_ended_share_is_dropped_for_good() {
    // Sam may still use the agent in both: shared again (share 8 stands), or their own share ended and the agent is
    // shared with everyone (none stands).
    for standing in ["echo sam 8", ""] {
        let r = rig();
        r.hub.store.kv_set("test_share", standing).unwrap();
        let dir = sched(&r, "sched-echo-news-7", &of_share(&json!(7)));
        said(&dir, "1", "from the old share");
        run(&r, &r.hub);
        assert!(!root_has(&r, "sched-echo-news-7"), "{standing}: dropped");
        r.hub.store.kv_set("test_share", "echo sam 7").unwrap();
        run(&r, &r.hub);
        assert_eq!(chats_of(&r.hub, "sam"), Vec::<String>::new(), "{standing}: no chat, then or later");
        owner_is_quiet(&r);
    }
}

#[test]
fn a_result_waits_while_the_share_cant_be_asked_and_lands_once() {
    let r = rig();
    r.hub.store.kv_set("test_share", "?").unwrap();
    let dir = sched(&r, "sched-echo-news-8", &of_share(&json!(7)));
    said(&dir, "1", "waited");
    run(&r, &r.hub);
    run(&r, &r.hub);
    assert_eq!(chats_of(&r.hub, "sam"), Vec::<String>::new());
    assert!(root_has(&r, "sched-echo-news-8"), "kept");
    r.hub.store.kv_set("test_share", "echo sam 7").unwrap();
    run(&r, &r.hub);
    run(&r, &r.hub);
    let chat = chats_of(&r.hub, "sam")[0].clone();
    assert_eq!(texts(&r.hub, &chat), ["waited"]);
    assert_eq!(pushed(&chat), ["sam-phone"]);
}

#[test]
fn a_job_with_no_share_asks_nothing_and_a_broken_one_refuses_the_file() {
    let r = rig();
    r.hub.store.kv_set("test_share", "?").unwrap();
    let dir = sched(&r, "sched-echo-news-9", &sams("sam", "news"));
    said(&dir, "1", "the owner made this job");
    for (n, broken) in [json!(null), json!("7"), json!(7.5)].iter().enumerate() {
        let run = format!("sched-echo-broken-{n}");
        said(&sched(&r, &run, &of_share(broken)), "1", "never");
    }
    run(&r, &r.hub);
    let chats = chats_of(&r.hub, "sam");
    assert_eq!(texts(&r.hub, &chats[0]), ["the owner made this job"]);
    for n in 0..3 {
        assert!(r.root.join(format!("sched-echo-broken-{n}.json.refused")).is_file(), "{n}: set aside");
    }
}

#[test]
fn a_renamed_person_gets_their_result_under_a_share_that_stands() {
    let r = rig();
    allow(&r.hub, "echo sam");
    r.hub.store.kv_set("test_ids", "sam samuel").unwrap();
    r.hub.store.kv_set("test_share", "echo samuel 7").unwrap();
    let mut meta = of_share(&json!(7));
    meta["person"] = json!("samuel");
    said(&sched(&r, "sched-echo-news-10", &meta), "1", "renamed");
    run(&r, &r.hub);
    assert_eq!(texts(&r.hub, &chats_of(&r.hub, "sam")[0]), ["renamed"]);
}
