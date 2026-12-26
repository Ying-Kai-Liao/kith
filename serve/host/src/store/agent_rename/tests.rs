//! `apply_agent_rename` on Kai's data (design 2026-12-01-agent-rename, section 4): the old bots move to the new name, the
//! fresh bot is folded into the old bot of the same principal, the host tables follow, and nothing widens.

#![allow(clippy::unwrap_used)]

use super::*;
use crate::store::model::{BotKind, EntryKind, Lane};
use crate::store::tests::temp_store;
use serde_json::json;

const OWNER_OLD: &str = "c8c53b7b";
const TOMMY_OLD: &str = "25a266bc";
const OWNER_FRESH: &str = "5ca4abbe";
const VERALYN: &str = "a43b056f";
const GROUP: &str = "c88e2d4a";

fn bot(s: &Store, id: &str, agent: Option<&str>, person: Option<&str>, extra: &Value) {
    let mut v = json!({"id": id, "name": agent.unwrap_or(id), "backend": "claude", "cwd": format!("/agents/{}", agent.unwrap_or("none")),
        "createdAt": 1});
    if let Some(a) = agent {
        v["hqAgent"] = a.into();
    }
    if let Some(p) = person {
        v["person"] = p.into();
    }
    for (k, x) in extra.as_object().unwrap() {
        v[k] = x.clone();
    }
    s.save_bot(&serde_json::from_value(v).unwrap()).unwrap();
}

fn say(s: &Store, bot: &str, id: &str, who: &str) {
    let data = json!({"text": id, "prompter": {"kind": who}});
    s.insert_entry_stamped(id, &Lane::main(bot), EntryKind::User, 1, &data, 10, None, None, false).unwrap();
}

fn rows(s: &Store, sql: &str) -> Vec<String> {
    let c = s.db.locked();
    let mut st = c.prepare(sql).unwrap();
    st.query_map([], |r| r.get::<_, String>(0)).unwrap().map(Result::unwrap).collect()
}

fn cfg(s: &Store, id: &str) -> crate::store::BotConfig {
    s.bot(id).unwrap().unwrap().config
}

/// When the core recorded the rename in these tests: the fixtures' rows (times 1 and 1 000) are older.
const RENAMED_AT: i64 = 5_000;

fn rec(hand_moved: bool) -> RenameRec {
    RenameRec { seq: 1, old: "ask-kai".into(), new: "whos-kai".into(), at: RENAMED_AT, hand_moved }
}

fn homes() -> Homes {
    Homes { old: "/agents/ask-kai".into(), new: "/agents/whos-kai".into() }
}

fn never_busy(_: &str) -> bool {
    false
}

/// Kai's Mac after the hand move: the owner's and tommy's bots on the dead name (the owner's hidden as gone, in a group),
/// a fresh owner bot on the new name with a thread and aside lines, and veralyn's bot on the new name.
fn kai() -> Store {
    let s = temp_store();
    bot(&s, OWNER_OLD, Some("ask-kai"), None, &json!({"hidden": true, "createdAt": 1}));
    bot(&s, TOMMY_OLD, Some("ask-kai"), Some("tommy"), &json!({"createdAt": 2}));
    bot(&s, OWNER_FRESH, Some("whos-kai"), None, &json!({"createdAt": 3, "cwd": "/agents/whos-kai"}));
    bot(&s, VERALYN, Some("whos-kai"), Some("veralyn"), &json!({"createdAt": 4, "cwd": "/agents/whos-kai"}));
    bot(&s, GROUP, None, None, &json!({"kind": "group", "name": "ask-kai", "members": [OWNER_OLD]}));
    s.kv_set(&crate::hub::hq::gone_key(OWNER_OLD), "1").unwrap();
    say(&s, OWNER_OLD, "old-1", "app");
    say(&s, TOMMY_OLD, "tommy-1", "person");
    say(&s, OWNER_FRESH, "fresh-1", "app");
    say(&s, OWNER_FRESH, "fresh-aside", "manager");
    say(&s, VERALYN, "ver-1", "person");
    // A thread of the fresh bot: its root, a line in it, its lane state, engine and topic.
    let root = s
        .insert_entry_as("fresh-root", &Lane::main(OWNER_FRESH), EntryKind::User, 2, &json!({"text": "t"}), 11)
        .unwrap()
        .0;
    s.insert_entry_as(
        "fresh-reply",
        &Lane::in_thread(OWNER_FRESH, &root.id),
        EntryKind::Agent,
        2,
        &json!({"text": "r", "final": true}),
        12,
    )
    .unwrap();
    for (key, v) in [
        (crate::store::lane_key("session", OWNER_FRESH, &Lane::in_thread(OWNER_FRESH, &root.id)), "thread-session"),
        (crate::store::lane_key("session", OWNER_FRESH, &Lane::main(OWNER_FRESH)), "main-session"),
        (format!("thread-engine:{OWNER_FRESH}:{}", root.id), "engine"),
    ] {
        s.kv_set(&key, v).unwrap();
    }
    s.set_session(OWNER_FRESH, Some("fresh-main")).unwrap();
    s.set_session(OWNER_OLD, Some("old-main")).unwrap();
    s.exec_for_test(&format!(
        "INSERT INTO thread_topics(bot, thread, topic) VALUES('{OWNER_FRESH}', 'fresh-root', 'tp1');"
    ));
    s
}

fn aside_ids(s: &Store, bot: &str) -> Vec<String> {
    rows(s, &format!("SELECT id FROM entries WHERE bot_id = '{bot}' AND aside = 1 ORDER BY id"))
}

fn applied(o: Outcome) -> Applied {
    match o {
        Outcome::Applied(a) => a,
        other => panic!("expected an apply, got {other:?}"),
    }
}

#[test]
fn kais_bots_move_and_the_fresh_owner_bot_folds_into_the_old_one() {
    let s = kai();
    let aside_before = aside_ids(&s, OWNER_FRESH);
    assert_eq!(aside_before, ["fresh-aside"], "the fixture has an aside line");
    // An app that had caught up to here asks for what is newer than this.
    let cursor: i64 = rows(&s, "SELECT CAST(MAX(rev) AS TEXT) FROM entries")[0].parse().unwrap();
    let done = applied(s.apply_agent_rename(&rec(true), Some(&homes()), &never_busy).unwrap());

    // The old ids are on the new name, folder and name follow, and the principal never changes.
    let (owner, tommy) = (cfg(&s, OWNER_OLD), cfg(&s, TOMMY_OLD));
    assert_eq!(owner.hq_agent.as_deref(), Some("whos-kai"));
    assert_eq!((owner.cwd.as_str(), owner.name.as_str(), owner.person.clone()), ("/agents/whos-kai", "whos-kai", None));
    assert_eq!((tommy.hq_agent.as_deref(), tommy.person.as_deref()), (Some("whos-kai"), Some("tommy")));
    assert!(!owner.hidden, "hidden for a missing folder: back");
    assert!(s.kv_get(&crate::hub::hq::gone_key(OWNER_OLD)).is_none());
    assert_eq!(done.unhidden, [OWNER_OLD]);

    // All the entries are on the old id, `aside` untouched, and the thread resumes there.
    let on_old = rows(&s, &format!("SELECT id FROM entries WHERE bot_id = '{OWNER_OLD}' ORDER BY id"));
    assert_eq!(on_old, ["fresh-1", "fresh-aside", "fresh-reply", "fresh-root", "old-1"]);
    assert_eq!(aside_ids(&s, OWNER_OLD), aside_before, "aside rows stay aside, never recomputed");
    let seen: Vec<String> =
        s.entries_since(cursor, 100).unwrap().into_iter().map(|e| format!("{}@{}", e.id, e.bot_id)).collect();
    for id in ["fresh-1", "fresh-aside", "fresh-reply", "fresh-root"] {
        assert!(seen.contains(&format!("{id}@{OWNER_OLD}")), "{id} reaches an app that caught up before: {seen:?}");
    }
    assert_eq!(rows(&s, &format!("SELECT id FROM entries WHERE bot_id = '{OWNER_FRESH}'")).len(), 0);
    let moved_lane = crate::store::lane_key("session", OWNER_OLD, &Lane::in_thread(OWNER_OLD, "fresh-root"));
    assert_eq!(s.kv_get(&moved_lane).as_deref(), Some("thread-session"));
    assert_eq!(s.kv_get(&format!("thread-engine:{OWNER_OLD}:fresh-root")).as_deref(), Some("engine"));
    assert_eq!(s.thread_topic(OWNER_OLD, "fresh-root").as_deref(), Some("tp1"));
    // The fresh bot's main lane and session stay with it; the old bot keeps its own.
    let main_lane = crate::store::lane_key("session", OWNER_FRESH, &Lane::main(OWNER_FRESH));
    assert_eq!(s.kv_get(&main_lane).as_deref(), Some("main-session"));
    assert_eq!(s.bot(OWNER_FRESH).unwrap().unwrap().session_id.as_deref(), Some("fresh-main"));
    assert_eq!(s.bot(OWNER_OLD).unwrap().unwrap().session_id.as_deref(), Some("old-main"));

    // The fresh bot is hidden and merged, never deleted.
    let fresh = s.bot(OWNER_FRESH).unwrap().unwrap();
    assert!(!fresh.deleted && fresh.config.hidden && !fresh.is_hq_live());
    assert_eq!(fresh.config.merged_into.as_deref(), Some(OWNER_OLD));
    assert_eq!(done.merged, [(OWNER_FRESH.to_owned(), OWNER_OLD.to_owned(), 4)]);

    // Veralyn's bot, a bot of another principal, is not touched; the group keeps its members.
    let v = s.bot(VERALYN).unwrap().unwrap();
    assert_eq!(
        (v.config.hq_agent.as_deref(), v.config.merged_into.clone(), v.config.hidden),
        (Some("whos-kai"), None, false)
    );
    assert_eq!(rows(&s, &format!("SELECT id FROM entries WHERE bot_id = '{VERALYN}'")), ["ver-1"]);
    assert_eq!(cfg(&s, GROUP).members, [OWNER_OLD]);
    assert_eq!(cfg(&s, GROUP).kind, BotKind::Group);
    assert_eq!(s.renames_seen(), 1);
}

/// Lines the fresh bot had read are still read under the old bot after the fold; the ones it had not stay unread.
#[test]
fn lines_read_before_the_rename_are_still_read_after_it() {
    let s = temp_store();
    bot(&s, OWNER_OLD, Some("ask-kai"), None, &json!({"createdAt": 1}));
    bot(&s, OWNER_FRESH, Some("whos-kai"), None, &json!({"createdAt": 3, "cwd": "/agents/whos-kai"}));
    let final_line = |lane: &Lane, id: &str| {
        s.insert_entry_as(id, lane, EntryKind::Agent, 2, &json!({"text": id, "final": true}), 10).unwrap().0
    };
    let root =
        s.insert_entry_as("t-root", &Lane::main(OWNER_FRESH), EntryKind::User, 2, &json!({"text": "t"}), 9).unwrap().0;
    let thread = Lane::in_thread(OWNER_FRESH, &root.id);
    final_line(&thread, "thread-read");
    final_line(&Lane::main(OWNER_FRESH), "main-read");
    s.mark_read(OWNER_FRESH).unwrap();
    s.mark_thread_read(OWNER_FRESH, &root.id).unwrap();
    final_line(&thread, "thread-unread");
    final_line(&Lane::main(OWNER_FRESH), "main-unread");
    let count = |id: &str| {
        let read_rev = s.bot(id).unwrap().unwrap().read_rev;
        s.unread(id, read_rev, crate::store::ReadScope::All)
    };
    assert_eq!(count(OWNER_FRESH), 2, "the fixture: one thread line and one main line unread");

    applied(s.apply_agent_rename(&rec(true), None, &never_busy).unwrap());
    assert_eq!(count(OWNER_OLD), 2, "the same two lines unread, the two read ones still read");
    let main_only = s.unread(OWNER_OLD, s.bot(OWNER_OLD).unwrap().unwrap().read_rev, crate::store::ReadScope::Chat);
    assert_eq!(main_only, 1);
}

#[test]
fn leftover_approved_cards_do_not_survive_a_normal_rename() {
    let s = temp_store();
    bot(&s, OWNER_OLD, Some("ask-kai"), None, &json!({"createdAt": 1}));
    let now = 1_000;
    for (id, state) in [("c-pending", "pending"), ("c-approved", "approved"), ("c-used", "used")] {
        s.exec_for_test(&format!(
            "INSERT INTO cards(id, session, source, approver, tool, input, agent, state, resource, created_at, deadline) \
             VALUES('{id}', 's-{id}', 'run', 'owner', 'Bash', '{{}}', 'whos-kai', '{state}', 'r-{id}', {now}, {});",
            now + 100_000
        ));
    }
    let done = applied(s.apply_agent_rename(&rec(false), None, &never_busy).unwrap());
    let state = |id: &str| rows(&s, &format!("SELECT state FROM cards WHERE id = '{id}'"));
    assert_eq!(state("c-pending"), ["withdrawn"]);
    assert_eq!(state("c-approved"), ["withdrawn"], "a leftover grant can't act for the renamed agent");
    assert_eq!(state("c-used"), ["used"], "a spent one is history");
    assert_eq!(done.withdrawn_cards.len(), 2);
}

#[test]
fn a_leftover_secret_card_with_a_key_being_written_holds_the_rename_back_until_the_write_ends() {
    let s = temp_store();
    bot(&s, OWNER_OLD, Some("ask-kai"), None, &json!({"createdAt": 1}));
    let card = "c-rename-secret-claimed";
    s.exec_for_test(&format!(
        "INSERT INTO cards(id, session, source, approver, tool, input, agent, state, resource, created_at, deadline) \
         VALUES('{card}', 's-1', 'run', 'owner', '{}', '{{}}', 'whos-kai', 'pending', 'secret:github', 1000, 101000);",
        crate::cards::secret::TOOL
    ));
    let state = || rows(&s, &format!("SELECT state FROM cards WHERE id = '{card}'"));
    let writing = crate::cards::secret::hold_for_test(card);
    assert_eq!(s.apply_agent_rename(&rec(false), None, &never_busy).unwrap(), Outcome::Claimed(vec![card.into()]));
    assert_eq!(state(), ["pending"], "not withdrawn under the writer");
    assert_eq!(s.renames_seen(), 0, "nothing was applied; the next pass tries again");
    assert_eq!(cfg(&s, OWNER_OLD).hq_agent.as_deref(), Some("ask-kai"));
    drop(writing);
    let done = applied(s.apply_agent_rename(&rec(false), None, &never_busy).unwrap());
    assert_eq!(state(), ["withdrawn"]);
    assert_eq!(done.withdrawn_cards, [card]);
    assert_eq!(s.renames_seen(), 1);
}

#[test]
fn a_secret_card_made_after_the_rename_with_a_key_being_written_does_not_hold_a_late_follow_back() {
    let s = temp_store();
    bot(&s, OWNER_OLD, Some("ask-kai"), None, &json!({"createdAt": 1}));
    let card = "c-rename-secret-late";
    s.exec_for_test(&format!(
        "INSERT INTO cards(id, session, source, approver, tool, input, agent, state, resource, created_at, deadline) \
         VALUES('{card}', 's-1', 'run', 'owner', '{}', '{{}}', 'whos-kai', 'pending', 'secret:github', {}, 101000);",
        crate::cards::secret::TOOL,
        RENAMED_AT + 1
    ));
    let _writing = crate::cards::secret::hold_for_test(card);
    applied(s.apply_agent_rename(&rec(false), None, &never_busy).unwrap());
    assert_eq!(rows(&s, &format!("SELECT state FROM cards WHERE id = '{card}'")), ["pending"]);
}

#[test]
fn a_hand_moved_rename_keeps_a_secret_card_being_written_and_does_not_wait() {
    let s = temp_store();
    bot(&s, OWNER_OLD, Some("ask-kai"), None, &json!({"createdAt": 1}));
    let card = "c-rename-secret-hand";
    s.exec_for_test(&format!(
        "INSERT INTO cards(id, session, source, approver, tool, input, agent, state, resource, created_at, deadline) \
         VALUES('{card}', 's-1', 'run', 'owner', '{}', '{{}}', 'whos-kai', 'pending', 'secret:github', 1000, 101000);",
        crate::cards::secret::TOOL
    ));
    let _writing = crate::cards::secret::hold_for_test(card);
    applied(s.apply_agent_rename(&rec(true), None, &never_busy).unwrap());
    assert_eq!(rows(&s, &format!("SELECT state FROM cards WHERE id = '{card}'")), ["pending"]);
}

#[test]
fn a_second_apply_changes_nothing() {
    let s = kai();
    applied(s.apply_agent_rename(&rec(true), Some(&homes()), &never_busy).unwrap());
    let dump = |s: &Store| {
        (
            rows(s, "SELECT id || config || rev FROM bots ORDER BY id"),
            rows(s, "SELECT id || bot_id || rev FROM entries ORDER BY id"),
            rows(s, "SELECT k || v FROM kv WHERE k NOT IN ('rev') ORDER BY k"),
        )
    };
    let before = dump(&s);
    assert_eq!(s.apply_agent_rename(&rec(true), Some(&homes()), &never_busy).unwrap(), Outcome::Already);
    assert_eq!(dump(&s), before);
}

#[test]
fn a_fresh_bot_with_a_turn_in_flight_applies_nothing_and_the_next_pass_does() {
    let s = kai();
    let before = rows(&s, "SELECT id || config FROM bots ORDER BY id");
    let busy = |id: &str| id == OWNER_FRESH;
    assert_eq!(
        s.apply_agent_rename(&rec(true), Some(&homes()), &busy).unwrap(),
        Outcome::Busy(vec![OWNER_FRESH.into()])
    );
    assert_eq!(rows(&s, "SELECT id || config FROM bots ORDER BY id"), before, "nothing was applied");
    assert_eq!(s.renames_seen(), 0);
    applied(s.apply_agent_rename(&rec(true), Some(&homes()), &never_busy).unwrap());
    assert_eq!(s.renames_seen(), 1);
}

#[test]
fn a_new_agent_named_like_the_old_one_gets_its_own_bot_and_tommy_none() {
    let s = kai();
    applied(s.apply_agent_rename(&rec(true), Some(&homes()), &never_busy).unwrap());
    // What the roster sync sees for a new `ask-kai`: no live bot of that name, for any principal.
    let live: Vec<_> = s
        .bots()
        .unwrap()
        .into_iter()
        .filter(|r| r.is_hq_live() && r.config.hq_agent.as_deref() == Some("ask-kai"))
        .collect();
    assert!(
        live.is_empty(),
        "nothing stays keyed to the old name: {:?}",
        live.iter().map(|r| &r.config.id).collect::<Vec<_>>()
    );
}

#[test]
fn the_merge_is_per_principal_and_only_where_both_sides_exist() {
    let s = temp_store();
    // Tommy has a bot on the old name and a fresh one on the new; the owner has only an old bot; veralyn only a fresh one.
    bot(&s, "o-old", Some("ask-kai"), None, &json!({}));
    bot(&s, "t-old", Some("ask-kai"), Some("tommy"), &json!({"createdAt": 2}));
    bot(&s, "t-new", Some("whos-kai"), Some("tommy"), &json!({"createdAt": 5}));
    bot(&s, "v-new", Some("whos-kai"), Some("veralyn"), &json!({"createdAt": 6}));
    say(&s, "t-new", "t-new-1", "person");
    let done = applied(s.apply_agent_rename(&rec(true), None, &never_busy).unwrap());
    assert_eq!(done.merged, [("t-new".to_owned(), "t-old".to_owned(), 1)]);
    assert!(s.bot("o-old").unwrap().unwrap().is_hq_live());
    assert!(s.bot("v-new").unwrap().unwrap().is_hq_live());
    assert!(!s.bot("t-new").unwrap().unwrap().is_hq_live());
    assert_eq!(cfg(&s, "t-new").person.as_deref(), Some("tommy"));
}

#[test]
fn a_hide_the_user_made_stays_but_a_gone_hide_is_lifted() {
    let s = temp_store();
    bot(&s, "mine", Some("ask-kai"), None, &json!({"hidden": true}));
    bot(&s, "tommy-hid", Some("ask-kai"), Some("tommy"), &json!({"hidden": true}));
    s.kv_set(&crate::hub::hq::gone_key("mine"), "1").unwrap();
    applied(s.apply_agent_rename(&rec(true), None, &never_busy).unwrap());
    assert!(!cfg(&s, "mine").hidden);
    assert!(cfg(&s, "tommy-hid").hidden, "the user's own hide is theirs");
}

/// The host tables of a person, an invite, a bot guest and a contact, with a leftover on the new name.
fn tables() -> Store {
    let s = temp_store();
    let ts = "created_at";
    for (id, agents) in [
        ("tommy", r#"{"ask-kai":"member","house":"guest"}"#),
        ("sam", r#"{"ask-kai":"guest"}"#),
        ("veralyn", r#"{"whos-kai":"guest"}"#),
        ("dana", r#"{"house":"guest"}"#),
    ] {
        s.exec_for_test(&format!(
            "INSERT INTO people(person_id, name, agents, {ts}) VALUES('{id}', '{id}', '{agents}', 1);"
        ));
    }
    s.exec_for_test(
        "INSERT INTO invites(invite_id, person_id, token_hash, agents, created_at, expires_at) VALUES
           ('i1', 'sam', 'h', '{\"ask-kai\":\"guest\"}', 1, 2), ('i2', 'veralyn', 'h', '{\"whos-kai\":\"guest\"}', 1, 2);
         INSERT INTO suspended_invites(invite_id, person_id, token_hash, agents, created_at, expires_at) VALUES
           ('s1', 'sam', 'h', '{\"ask-kai\":\"guest\"}', 1, 2);
         INSERT INTO bot_guests(bot_id, person_id, name, agents, state, created_at) VALUES
           ('bg1', 'bgp1', 'Bot', '[\"ask-kai\",\"house\"]', 'active', 1), ('bg2', 'bgp2', 'Bot2', '[\"whos-kai\"]', 'active', 1);
         INSERT INTO pc_agents(contact_id, agent, level, joined_at) VALUES
           ('c1', 'ask-kai', 'ask', 1), ('c2', 'whos-kai', 'ask', 1), ('c3', 'ask-kai', 'ask', 1), ('c3', 'whos-kai', 'work', 1);
         INSERT INTO bot_conversations(conversation_id, bot_id, agent, chat_bot_id, thread_root, origin_label, created_at, last_at) VALUES
           ('bc1', 'bg1', 'ask-kai', 'x', 'r', 'o', 1, 1);
         INSERT INTO topics(id, kind, title, title_src, key, created_at, updated_at) VALUES
           ('tp-a', 'schedule', 'A', 'fallback', 'job:ask-kai:daily', 1, 1), ('tp-b', 'schedule', 'B', 'fallback', 'job:ask-kai:weekly', 1, 1),
           ('tp-c', 'schedule', 'C', 'fallback', 'job:whos-kai:weekly', 1, 1);",
    );
    s
}

fn guests_of(s: &Store, agent: &str) -> BTreeSet<String> {
    rows(s, &format!("SELECT person_id FROM people WHERE json_extract(agents, '$.\"{agent}\"') IS NOT NULL"))
        .into_iter()
        .collect()
}

#[test]
fn the_guest_set_carries_over_and_a_normal_rename_drops_the_leftovers() {
    let s = tables();
    let before_old = guests_of(&s, "ask-kai");
    let before_other = (guests_of(&s, "house"), guests_of(&s, "elsewhere"));
    let done = applied(s.apply_agent_rename(&rec(false), None, &never_busy).unwrap());
    // The new name has exactly the old name's guests; veralyn's grant was a leftover of an earlier whos-kai, and went.
    assert_eq!(guests_of(&s, "whos-kai"), before_old);
    assert!(guests_of(&s, "ask-kai").is_empty(), "nothing stays on the old name");
    assert!(done.dropped.iter().any(|d| d.contains("people veralyn")), "{:?}", done.dropped);
    // Tommy reaches whos-kai only through his carried grant, with the role he had; no one else gained anything.
    let tommy: Value =
        serde_json::from_str(&rows(&s, "SELECT agents FROM people WHERE person_id = 'tommy'")[0]).unwrap();
    assert_eq!(tommy, json!({"whos-kai": "member", "house": "guest"}));
    assert_eq!((guests_of(&s, "house"), guests_of(&s, "elsewhere")), before_other);
    assert_eq!(rows(&s, "SELECT agents FROM people WHERE person_id = 'dana'"), [r#"{"house":"guest"}"#]);
    // Invites and suspended invites follow the same rule; a bot guest's list too.
    assert_eq!(rows(&s, "SELECT agents FROM invites WHERE invite_id = 'i1'"), [r#"{"whos-kai":"guest"}"#]);
    assert_eq!(rows(&s, "SELECT agents FROM invites WHERE invite_id = 'i2'"), ["{}"], "a leftover");
    assert_eq!(rows(&s, "SELECT agents FROM suspended_invites"), [r#"{"whos-kai":"guest"}"#]);
    assert_eq!(rows(&s, "SELECT agents FROM bot_guests WHERE bot_id = 'bg1'"), [r#"["house","whos-kai"]"#]);
    assert_eq!(rows(&s, "SELECT agents FROM bot_guests WHERE bot_id = 'bg2'"), ["[]"], "a leftover");
    // A contact's agents: the leftover rows under the new name are dropped, the old ones move.
    assert_eq!(
        rows(&s, "SELECT contact_id || agent || level FROM pc_agents ORDER BY contact_id"),
        ["c1whos-kaiask", "c3whos-kaiask"]
    );
    assert_eq!(rows(&s, "SELECT agent FROM bot_conversations"), ["whos-kai"]);
    // A routine's topic follows its name; the one the new name had is an alias target, never two topics for a job.
    assert_eq!(rows(&s, "SELECT key FROM topics WHERE id = 'tp-a'"), ["job:whos-kai:daily"]);
    assert_eq!(rows(&s, "SELECT merged_into FROM topics WHERE id = 'tp-b'"), ["tp-c"]);
}

#[test]
fn a_hand_moved_rename_keeps_what_the_new_name_already_has() {
    let s = tables();
    let done = applied(s.apply_agent_rename(&rec(true), None, &never_busy).unwrap());
    let ask_kai = guests_of(&s, "ask-kai");
    assert!(ask_kai.is_empty());
    assert_eq!(guests_of(&s, "whos-kai"), ["sam", "tommy", "veralyn"].map(String::from).into_iter().collect());
    // Only a contact that had both: the new name's row stays, the old one is dropped and listed.
    assert_eq!(done.dropped.len(), 1, "{:?}", done.dropped);
    assert_eq!(
        rows(&s, "SELECT contact_id || agent || level FROM pc_agents ORDER BY contact_id, level"),
        ["c1whos-kaiask", "c2whos-kaiask", "c3whos-kaiwork"]
    );
}

#[test]
fn a_dry_run_on_a_copy_changes_nothing_in_the_original() {
    let s = tables();
    let before = rows(&s, "SELECT person_id || agents FROM people ORDER BY person_id");
    let dir = std::env::temp_dir().join(format!("kith-rename-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let Outcome::Applied(preview) = s.preview_agent_rename(&rec(false), None, &dir).unwrap() else { panic!() };
    assert!(preview.rekeyed.iter().any(|(t, _)| t == "people"));
    assert_eq!(rows(&s, "SELECT person_id || agents FROM people ORDER BY person_id"), before);
    assert_eq!(s.renames_seen(), 0);
    assert!(std::fs::read_dir(&dir).unwrap().next().is_none(), "the copy is gone");
}

#[test]
fn a_preview_copy_a_killed_run_left_is_removed_by_the_next_one() {
    let s = tables();
    let dir = std::env::temp_dir().join(format!("kith-rename-stale-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let stale = dir.join("preview-left-behind.db");
    std::fs::write(&stale, b"a copy").unwrap();
    let other = dir.join("keep-me.txt");
    std::fs::write(&other, b"not ours").unwrap();
    s.preview_agent_rename(&rec(false), None, &dir).unwrap();
    assert!(!stale.exists(), "the stale copy is gone");
    assert!(other.exists(), "nothing else is touched");
}

#[test]
fn a_record_waits_unless_it_is_done() {
    assert!(RenameRec::done_from(&json!({"seq": 3, "old": "a", "new": "b", "state": "moving"})).is_none());
    let rec =
        RenameRec::done_from(&json!({"seq": 3, "old": "a", "new": "b", "state": "done", "handMoved": true})).unwrap();
    assert_eq!((rec.seq, rec.hand_moved), (3, true));
    assert_eq!(rec.at, i64::MAX, "a record without a time takes every row as older");
    let rec = RenameRec::done_from(&json!({"seq": 3, "old": "a", "new": "b", "state": "done", "at": 42})).unwrap();
    assert_eq!(rec.at, 42);
}

/// A late apply (the host was down, or a bot was busy): what was made on the new name after the rename is the renamed
/// agent's own and stays; what was there before is a leftover of an earlier agent of that name and goes.
#[test]
fn a_late_apply_keeps_what_the_new_name_made_after_the_rename() {
    let s = tables();
    let (before, after) = (1_000, RENAMED_AT + 10);
    for (id, at) in [("c-before", before), ("c-after", after)] {
        s.exec_for_test(&format!(
            "INSERT INTO cards(id, session, source, approver, tool, input, agent, state, resource, created_at, deadline) \
             VALUES('{id}', 's-{id}', 'run', 'owner', 'Bash', '{{}}', 'whos-kai', 'approved', 'r-{id}', {at}, {});
             INSERT INTO session_grants(id, agent, run_session, kind, rule, card_id, state, created_at, expires_at) \
             VALUES('g-{id}', 'whos-kai', 'run', 'tool', 'Bash', 'gc-{id}', 'live', {at}, {});
             INSERT INTO room_secrets(id, room, sender_kind, sender, recipient_kind, recipient, agent, created_at, expires_at, state) \
             VALUES('r-{id}', 'room', 'owner', 'kai', 'agent', 'whos-kai', 'whos-kai', {at}, {}, 'pending');",
            at + 100_000,
            at + 100_000,
            at + 100_000
        ));
    }
    s.exec_for_test(&format!(
        "INSERT INTO people(person_id, name, agents, created_at) VALUES('nora', 'nora', '{{\"whos-kai\":\"guest\"}}', {after});
         INSERT INTO invites(invite_id, person_id, token_hash, agents, created_at, expires_at) VALUES
           ('i3', 'nora', 'h', '{{\"whos-kai\":\"guest\"}}', {after}, {after});
         INSERT INTO bot_guests(bot_id, person_id, name, agents, state, created_at) VALUES
           ('bg3', 'bgp3', 'Bot3', '[\"whos-kai\"]', 'active', {after});
         INSERT INTO pc_agents(contact_id, agent, level, joined_at) VALUES ('c4', 'whos-kai', 'work', {after});"
    ));
    let done = applied(s.apply_agent_rename(&rec(false), None, &never_busy).unwrap());
    let state = |table: &str, id: &str| rows(&s, &format!("SELECT state FROM {table} WHERE id = '{id}'"));
    assert_eq!(state("cards", "c-before"), ["withdrawn"]);
    assert_eq!(state("cards", "c-after"), ["approved"]);
    assert_eq!(done.withdrawn_cards, ["c-before"]);
    assert_eq!(state("session_grants", "g-c-before"), ["ended"]);
    assert_eq!(state("session_grants", "g-c-after"), ["live"]);
    assert_eq!(state("room_secrets", "r-c-before"), ["dropped"]);
    assert_eq!(state("room_secrets", "r-c-after"), ["pending"]);
    // Rows made after the rename keep their entry; the fixtures' older leftovers still go.
    assert!(guests_of(&s, "whos-kai").contains("nora"));
    assert!(!guests_of(&s, "whos-kai").contains("veralyn"), "a leftover");
    assert_eq!(rows(&s, "SELECT agents FROM invites WHERE invite_id = 'i3'"), [r#"{"whos-kai":"guest"}"#]);
    assert_eq!(rows(&s, "SELECT agents FROM invites WHERE invite_id = 'i2'"), ["{}"], "a leftover");
    assert_eq!(rows(&s, "SELECT agents FROM bot_guests WHERE bot_id = 'bg3'"), [r#"["whos-kai"]"#]);
    assert_eq!(rows(&s, "SELECT agents FROM bot_guests WHERE bot_id = 'bg2'"), ["[]"], "a leftover");
    assert_eq!(
        rows(&s, "SELECT contact_id || agent || level FROM pc_agents ORDER BY contact_id"),
        ["c1whos-kaiask", "c3whos-kaiask", "c4whos-kaiwork"]
    );
}

#[test]
fn two_renames_in_a_row_apply_in_seq_order() {
    let s = kai();
    applied(s.apply_agent_rename(&rec(true), Some(&homes()), &never_busy).unwrap());
    let second = RenameRec { seq: 2, old: "whos-kai".into(), new: "kai-two".into(), at: RENAMED_AT, hand_moved: false };
    let done = applied(s.apply_agent_rename(&second, None, &never_busy).unwrap());
    // Both live bots of the first rename and veralyn's move; the merged one moves along and stays merged.
    assert_eq!(done.moved.len(), 4);
    assert!(s.bot(OWNER_OLD).unwrap().unwrap().is_hq_live());
    assert_eq!(cfg(&s, OWNER_OLD).hq_agent.as_deref(), Some("kai-two"));
    assert!(!s.bot(OWNER_FRESH).unwrap().unwrap().is_hq_live());
    assert_eq!(s.renames_seen(), 2);
}

#[test]
fn a_room_led_by_the_renamed_agent_follows_it_to_the_new_name() {
    let s = kai();
    bot(&s, "led", None, None, &json!({"kind": "group", "name": "Crew", "members": [OWNER_OLD], "lead": "ask-kai"}));
    bot(&s, "other", None, None, &json!({"kind": "group", "name": "Other", "members": [OWNER_OLD], "lead": "someone"}));
    applied(s.apply_agent_rename(&rec(false), Some(&homes()), &never_busy).unwrap());
    assert_eq!(cfg(&s, "led").lead.as_deref(), Some("whos-kai"));
    assert_eq!(cfg(&s, "other").lead.as_deref(), Some("someone"), "another agent's room is not touched");
}
