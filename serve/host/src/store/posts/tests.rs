use super::*;
use crate::feed::{By, Fold, PostSource};
use crate::store::tests::temp_store;
use crate::store::{BotConfig, EntryKind, Lane};

fn chat(s: &Store, id: &str, person: Option<&str>) {
    let cfg: BotConfig = serde_json::from_value(json!({
        "id": id, "name": id, "backend": "fixture", "cwd": "/tmp", "hqAgent": "ops", "person": person,
    }))
    .unwrap();
    s.save_bot(&cfg).unwrap();
}

fn tool(chat: &str, fold: &str, title: &str, at: i64, id: &str) -> PostWrite {
    PostWrite {
        fold: Fold::Tool { fold: Some(fold.into()) },
        agent: "ops".into(),
        kind: "file".into(),
        title: title.into(),
        line: String::new(),
        attachment: None,
        source: PostSource { chat: chat.into(), thread: Some("t1".into()), entry: Some("e1".into()) },
        by: By::Agent,
        fact_at: at,
        fact_id: id.into(),
        basis: None,
        until: None,
    }
}

fn set_updated(s: &Store, id: &str, at: i64) {
    s.exec_for_test(&format!("UPDATE posts SET updated_at = {at} WHERE id = '{id}'"));
}

#[test]
fn a_post_gets_an_id_a_rev_and_keeps_both_across_folds() {
    let s = temp_store();
    chat(&s, "c1", None);
    let a = s.put_post(&tool("c1", "daily", "One", 10, "a")).unwrap().unwrap();
    assert!(a.id.starts_with("p-") && a.rev > 0);
    assert_eq!(s.post(&a.id).unwrap().unwrap(), a);
    let rev = s.current_rev();
    assert_eq!(rev, a.rev, "the post took the shared rev");
    assert!(s.put_post(&tool("c1", "daily", "One", 10, "a")).unwrap().is_none(), "the same fact twice");
    assert_eq!(s.current_rev(), rev, "a no-op takes no rev");
    let b = s.put_post(&tool("c1", "daily", "Two", 20, "b")).unwrap().unwrap();
    assert_eq!((b.id.as_str(), b.created_at), (a.id.as_str(), a.created_at));
    assert!(b.rev > a.rev && b.title == "Two");
    assert_eq!(s.posts_page(None, 10).unwrap().len(), 1, "one row per fold key");
    let other = s.put_post(&tool("c1", "weekly", "Three", 30, "c")).unwrap().unwrap();
    assert_ne!(other.id, a.id);
}

#[test]
fn a_post_never_names_the_chat_of_an_invited_person() {
    let s = temp_store();
    chat(&s, "mine", None);
    chat(&s, "sams", Some("sam"));
    chat(&s, "gone", None);
    s.delete_bot("gone").unwrap();
    let rev = s.current_rev();
    for refused in ["sams", "gone", "nobody"] {
        assert!(s.put_post(&tool(refused, "daily", "T", 1, "a")).is_err(), "{refused}");
    }
    assert_eq!((s.current_rev(), s.posts_page(None, 10).unwrap().len()), (rev, 0), "nothing was written");
    assert!(s.put_post(&tool("mine", "daily", "T", 1, "a")).unwrap().is_some());
}

#[test]
fn a_page_of_the_feed_is_newest_first_without_hidden_ones() {
    let s = temp_store();
    chat(&s, "c1", None);
    let ids: Vec<String> = (0..4)
        .map(|n| {
            let p = s.put_post(&tool("c1", &format!("f{n}"), &format!("P{n}"), n, "x")).unwrap().unwrap();
            set_updated(&s, &p.id, 1000 + n);
            p.id
        })
        .collect();
    s.set_post_hidden(&ids[2], true).unwrap();
    let titles =
        |before, limit| -> Vec<String> { s.posts_page(before, limit).unwrap().into_iter().map(|p| p.title).collect() };
    assert_eq!(titles(None, 10), ["P3", "P1", "P0"]);
    assert_eq!(titles(Some(1003), 10), ["P1", "P0"], "before is exclusive");
    assert_eq!(titles(None, 2), ["P3", "P1"]);
}

#[test]
fn a_fresh_stream_gets_the_newest_not_hidden_and_a_returning_one_hears_of_a_hide() {
    let s = temp_store();
    chat(&s, "c1", None);
    let posts: Vec<Post> =
        (0..4).map(|n| s.put_post(&tool("c1", &format!("f{n}"), "T", n, "x")).unwrap().unwrap()).collect();
    let (hidden, _) = s.set_post_hidden(&posts[1].id, true).unwrap().unwrap();
    let revs = |since, cap| -> Vec<i64> { s.posts_since(since, cap).unwrap().iter().map(|p| p.rev).collect() };
    assert_eq!(revs(0, 100), [posts[0].rev, posts[2].rev, posts[3].rev], "no hidden for a fresh client");
    assert_eq!(revs(0, 2), [posts[2].rev, posts[3].rev], "the newest, in rev order");
    assert_eq!(revs(posts[2].rev, 100), [posts[3].rev, hidden.rev], "a hide reaches one that had it");
}

#[test]
fn hiding_takes_a_rev_once_and_a_missing_post_is_none() {
    let s = temp_store();
    chat(&s, "c1", None);
    let p = s.put_post(&tool("c1", "f", "T", 1, "a")).unwrap().unwrap();
    let (h, changed) = s.set_post_hidden(&p.id, true).unwrap().unwrap();
    assert!(changed && h.hidden_at.is_some() && h.rev > p.rev && h.json()["hidden"] == true);
    let (again, changed) = s.set_post_hidden(&p.id, true).unwrap().unwrap();
    assert!(!changed && again.rev == h.rev);
    let (back, changed) = s.set_post_hidden(&p.id, false).unwrap().unwrap();
    assert!(changed && back.hidden_at.is_none());
    assert!(s.set_post_hidden("p-missing", true).unwrap().is_none());
}

#[test]
fn a_changed_routine_post_comes_back_after_it_was_hidden_and_a_changed_topic_does_not() {
    let s = temp_store();
    chat(&s, "c1", None);
    let run = |at: i64, id: &str| PostWrite {
        fold: Fold::Routine { key: "job:x".into(), ok: true },
        kind: "number".into(),
        ..tool("c1", "x", &format!("run {id}"), at, id)
    };
    let p = s.put_post(&run(1, "a")).unwrap().unwrap();
    s.set_post_hidden(&p.id, true).unwrap();
    s.put_post(&run(2, "b")).unwrap();
    assert_eq!(s.posts_page(None, 10).unwrap().len(), 1);
    let t = s.put_post(&tool("c1", "f", "T", 1, "a")).unwrap().unwrap();
    s.set_post_hidden(&t.id, true).unwrap();
    s.put_post(&tool("c1", "f", "T2", 2, "b")).unwrap();
    assert_eq!(s.posts_page(None, 10).unwrap().len(), 1, "the topic stays hidden: only the routine card is shown");
}

#[test]
fn a_shot_lands_only_on_the_version_the_post_shows() {
    let s = temp_store();
    chat(&s, "c1", None);
    let page = |version: &str, at: i64| PostWrite {
        fold: Fold::Page { name: "p.html".into(), version: version.into() },
        kind: "page".into(),
        attachment: Some(json!({"type": "page", "file": {"name": "p.html"}, "shot": null, "version": version})),
        ..tool("c1", "x", "Page", at, version)
    };
    let p = s.put_post(&page("v1", 1)).unwrap().unwrap();
    s.put_post(&page("v2", 2)).unwrap();
    assert!(s.put_post_shot(&p.id, "v1", Some(json!({"name": "v1.png"}))).unwrap().is_none(), "a stale version");
    assert!(s.post(&p.id).unwrap().unwrap().attachment.unwrap()["shot"].is_null());
    let shown = s.put_post_shot(&p.id, "v2", Some(json!({"name": "v2.png"}))).unwrap().unwrap();
    assert_eq!(shown.attachment.unwrap()["shot"]["name"], "v2.png");
    assert!(s.put_post_shot("p-missing", "v2", None).unwrap().is_none());
    let note = s.put_post(&tool("c1", "n", "Note", 3, "n")).unwrap().unwrap();
    assert!(s.put_post_shot(&note.id, "v2", None).unwrap().is_none(), "a post that is no page");
}

#[test]
fn the_retention_pass_keeps_liked_posts_longer() {
    let s = temp_store();
    chat(&s, "c1", None);
    let day = 24 * 3600 * 1000;
    let now = 1_000 * day;
    let ids: Vec<String> =
        (0..4).map(|n| s.put_post(&tool("c1", &format!("f{n}"), "T", n, "x")).unwrap().unwrap().id).collect();
    for (id, age, liked) in [(&ids[0], 29, false), (&ids[1], 31, false), (&ids[2], 179, true), (&ids[3], 181, true)] {
        set_updated(&s, id, now - age * day);
        if liked {
            s.exec_for_test(&format!("UPDATE posts SET liked_at = 1 WHERE id = '{id}'"));
        }
    }
    assert_eq!(s.posts_purge(now).unwrap(), 2);
    assert!(s.post(&ids[0]).unwrap().is_some());
    assert!(s.post(&ids[1]).unwrap().is_none() && s.post(&ids[3]).unwrap().is_none());
    assert!(s.post(&ids[2]).unwrap().is_some());
}

#[test]
fn story_rows_name_the_newest_agent_entry_of_each_chat() {
    let s = temp_store();
    chat(&s, "c1", None);
    chat(&s, "c2", None);
    // Every entry shares one millisecond: the higher rev, the later write, is the newest.
    let say = |bot: &str, kind: EntryKind| {
        s.insert_entry_at(&Lane::main(bot), kind, 1, &json!({"text": "x"}), 5_000).unwrap()
    };
    say("c1", EntryKind::Agent);
    let last = say("c1", EntryKind::Agent);
    say("c2", EntryKind::User);
    let rows = s.story_rows(0).unwrap();
    assert_eq!(rows.len(), 1, "a chat with only the owner's words has no story");
    assert_eq!((rows[0].0.as_str(), rows[0].2.as_str()), ("c1", last.id.as_str()));
    assert_eq!(s.story_rows(last.created_at + 1_000).unwrap().len(), 0);
}

fn topic(s: &Store, fold: &str, title: &str, at: i64) -> Post {
    s.put_post(&tool("c1", fold, title, at, &format!("f{at}"))).unwrap().unwrap()
}

#[test]
fn content_rev_goes_up_with_each_changed_write_and_not_with_a_repeat_a_like_or_a_hide() {
    let s = temp_store();
    chat(&s, "c1", None);
    let a = topic(&s, "trip", "One", 10);
    assert_eq!((a.content_rev, a.life, a.ended_at, a.until_at), (1, 1, None, None));
    let b = topic(&s, "trip", "Two", 20);
    assert_eq!(b.content_rev, 2);
    // The same words again (a new fact id) are the hash no-op: no rev, no content_rev.
    let rev = s.current_rev();
    assert!(s.put_post(&tool("c1", "trip", "Two", 30, "again")).unwrap().is_none());
    assert_eq!((s.current_rev(), s.post(&a.id).unwrap().unwrap().content_rev), (rev, 2));
    s.set_post_liked(&a.id, true).unwrap();
    s.set_post_hidden(&a.id, true).unwrap();
    s.set_post_hidden(&a.id, false).unwrap();
    assert_eq!(s.post(&a.id).unwrap().unwrap().content_rev, 2, "a like and a hide are not a content change");
    assert_eq!(topic(&s, "trip", "Three", 40).content_rev, 3);
}

#[test]
fn a_row_from_before_migration_35_starts_at_content_rev_zero_and_its_first_write_makes_it_one() {
    let s = temp_store();
    chat(&s, "c1", None);
    let a = topic(&s, "trip", "One", 10);
    s.exec_for_test(&format!("UPDATE posts SET content_rev = 0, content_hash = NULL WHERE id = '{}'", a.id));
    let b = s.put_post(&tool("c1", "trip", "One", 20, "b")).unwrap().unwrap();
    assert_eq!((b.content_rev, b.life), (1, 1));
}

#[test]
fn a_basis_older_than_the_topic_is_refused_and_a_current_or_missing_one_goes_through() {
    let s = temp_store();
    chat(&s, "c1", None);
    topic(&s, "trip", "One", 10);
    let b = topic(&s, "trip", "Two", 20);
    let mut stale = tool("c1", "trip", "Three", 30, "x");
    stale.basis = Some(1);
    let why = s.put_post(&stale).unwrap_err().to_string();
    assert!(why.contains("the topic changed since you read it: read again") && why.contains("content_rev 2"), "{why}");
    assert_eq!(s.post(&b.id).unwrap().unwrap().title, "Two", "a refusal writes nothing");
    let mut current = tool("c1", "trip", "Three", 40, "y");
    current.basis = Some(2);
    assert_eq!(s.put_post(&current).unwrap().unwrap().content_rev, 3);
    assert_eq!(topic(&s, "trip", "Four", 50).content_rev, 4, "no basis is last writer wins");
}

#[test]
fn ending_a_topic_keeps_the_card_and_a_write_after_it_is_a_new_life_of_the_same_row() {
    let s = temp_store();
    chat(&s, "c1", None);
    let a = topic(&s, "trip", "One", 10);
    let Ended::Done(done) = s.end_topic("ops", "trip", 1_000).unwrap() else { panic!("not ended") };
    assert_eq!(done.ended_at, Some(1_000));
    assert_eq!(s.posts_page(None, 10).unwrap().len(), 1, "an ended topic stays in the Feed");
    assert!(matches!(s.end_topic("ops", "trip", 2_000).unwrap(), Ended::Already(_)), "a second end changes nothing");
    assert_eq!(s.post(&a.id).unwrap().unwrap().ended_at, Some(1_000));
    assert!(matches!(s.end_topic("ops", "nope", 2_000).unwrap(), Ended::Unknown));
    assert!(
        matches!(s.end_topic("other", "trip", 2_000).unwrap(), Ended::Unknown),
        "another agent's topic is not yours"
    );
    // The same words after the end are not a repeat: they start the next life.
    let again = s.put_post(&tool("c1", "trip", "One", 20, "later")).unwrap().unwrap();
    assert_eq!((again.id.as_str(), again.life, again.ended_at, again.until_at), (a.id.as_str(), 2, None, None));
    assert_eq!(again.content_rev, 2, "content_rev continues");
    assert_eq!(s.posts_page(None, 10).unwrap().len(), 1);
}

#[test]
fn a_topic_whose_until_has_passed_is_over_on_the_next_read_or_write() {
    let s = temp_store();
    chat(&s, "c1", None);
    let mut w = tool("c1", "trip", "One", 10, "a");
    w.until = Some(now_ms() + 3_600_000);
    let a = s.put_post(&w).unwrap().unwrap();
    assert_eq!(a.until_at, w.until);
    assert_eq!(s.agent_topics("ops", now_ms(), 0).unwrap().len(), 1);
    s.exec_for_test(&format!("UPDATE posts SET until_at = {} WHERE id = '{}'", now_ms() - 1, a.id));
    let listed = s.agent_topics("ops", now_ms(), 0).unwrap();
    assert!(listed[0].ended_by(now_ms()).is_some(), "read: the until has passed, so it is over");
    assert!(matches!(s.end_topic("ops", "trip", now_ms()).unwrap(), Ended::Already(_)));
    let next = s.put_post(&tool("c1", "trip", "Two", 20, "b")).unwrap().unwrap();
    assert_eq!((next.life, next.until_at), (2, None), "write: a new life, the old until is gone");
}

#[test]
fn a_new_until_on_an_unchanged_topic_moves_the_end_and_nothing_else() {
    let s = temp_store();
    chat(&s, "c1", None);
    let a = topic(&s, "trip", "One", 10);
    let rev = s.current_rev();
    let mut same = tool("c1", "trip", "One", 20, "b");
    same.until = Some(now_ms() + 3_600_000);
    assert!(s.put_post(&same).unwrap().is_none());
    let row = s.post(&a.id).unwrap().unwrap();
    assert_eq!((row.until_at, row.content_rev, s.current_rev()), (same.until, 1, rev));
}

#[test]
fn a_hidden_topic_stays_hidden_through_updates_and_comes_back_on_a_new_life() {
    let s = temp_store();
    chat(&s, "c1", None);
    let a = topic(&s, "trip", "One", 10);
    s.set_post_hidden(&a.id, true).unwrap();
    let b = topic(&s, "trip", "Two", 20);
    assert!(b.hidden_at.is_some(), "an update does not bring a hidden topic back");
    assert_eq!(s.posts_page(None, 10).unwrap().len(), 0);
    s.end_topic("ops", "trip", now_ms()).unwrap();
    let c = topic(&s, "trip", "Three", 30);
    assert_eq!((c.life, c.hidden_at), (2, None), "a new life does");
}

#[test]
fn an_agent_lists_its_own_open_topics_and_those_that_ended_within_the_window_and_no_other() {
    let s = temp_store();
    chat(&s, "c1", None);
    topic(&s, "open", "Open", 10);
    topic(&s, "recent", "Recent", 11);
    topic(&s, "old", "Old", 12);
    topic(&s, "gone", "Gone", 13);
    s.end_topic("ops", "recent", 9_000).unwrap();
    s.end_topic("ops", "old", 100).unwrap();
    s.put_post(&PostWrite { agent: "other".into(), ..tool("c1", "theirs", "Theirs", 14, "t") }).unwrap();
    s.put_post(&PostWrite { fold: Fold::Tool { fold: None }, ..tool("c1", "x", "No topic", 15, "n") }).unwrap();
    let names = |since: i64| -> Vec<String> {
        let mut v: Vec<String> = s
            .agent_topics("ops", 10_000, since)
            .unwrap()
            .iter()
            .map(|p| topic_of("ops", &p.fold_key).unwrap().to_owned())
            .collect();
        v.sort();
        v
    };
    assert_eq!(
        names(5_000),
        ["gone", "open", "recent"],
        "an old end, another agent's topic and a card with no topic are out"
    );
    assert_eq!(names(0), ["gone", "old", "open", "recent"]);
}
