use super::namer::{self, Verdict};
use super::prs;
use crate::hub::Hub;
use crate::remote::identity::Identity;
use crate::store::topic_names::{Naming, first_sentence, short};
use crate::store::{BotConfig, EntryKind, Lane, Store};
use serde_json::{Value, json};
use std::sync::Arc;

struct Fixture {
    hub: Arc<Hub>,
    dir: std::path::PathBuf,
    n: std::cell::Cell<i64>,
}

impl Fixture {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("kith-namer-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let hub = Hub::new(store, "namer".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
        let config: BotConfig =
            serde_json::from_value(json!({"id": "b", "name": "b", "backend": "fixture", "cwd": dir, "hqAgent": "b"}))
                .unwrap();
        hub.store.save_bot(&config).unwrap();
        Self { hub, dir, n: std::cell::Cell::new(1000) }
    }

    fn at(&self) -> i64 {
        self.n.set(self.n.get() + 1);
        self.n.get()
    }

    /// A new task thread of the owner: its root entry id and its topic.
    fn thread_root(&self) -> (String, String) {
        let data = json!({"text": "hello", "task": true, "prompter": {"kind": "app"}});
        let at = self.at();
        let e = self.hub.store.insert_entry_at(&Lane::main("b"), EntryKind::User, 1, &data, at).unwrap();
        (e.id, e.topic_id.unwrap())
    }

    fn thread(&self) -> String {
        self.thread_root().1
    }

    /// A manager's prompt that names `repo`#`n`: that PR's topic.
    fn pr(&self, repo: &str, n: u32) -> String {
        let data =
            json!({"text": format!("review https://github.com/{repo}/pull/{n}"), "prompter": {"kind": "manager"}});
        let at = self.at();
        self.hub.store.insert_entry_at(&Lane::main("b"), EntryKind::User, 1, &data, at).unwrap().topic_id.unwrap()
    }

    fn topic(&self, id: &str) -> crate::store::topics::Topic {
        self.hub.store.topic(id).unwrap()
    }

    fn name(&self, topic: &str, title: &str, llm: bool) -> Option<(String, i64)> {
        let n = Naming { title, small: false, llm, project: None };
        self.hub.store.name_topic(topic, &n).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn verdict(title: &str, same_as: Option<usize>, small: bool) -> Verdict {
    Verdict { title: title.into(), same_as, small }
}

#[test]
fn the_reply_is_read_as_json_with_a_short_checked_title() {
    let v = namer::parse("Sure: {\"title\": \"Fix the login redirect bug on the new site today please\", \"same_as\": 2, \"small\": false}", 3).unwrap();
    assert_eq!(v.title.split_whitespace().count(), 7, "cut at seven words");
    assert_eq!(v.same_as, Some(2));
    assert_eq!(namer::parse("{\"title\": \"x\", \"same_as\": 9}", 3).unwrap().same_as, None, "no such candidate");
    assert_eq!(namer::parse("{\"title\": \"x\", \"same_as\": 0}", 3).unwrap().same_as, None);
    assert!(namer::parse("not json", 3).is_none());
    assert!(namer::parse("{\"title\": \"\"}", 3).is_none());
    assert!(namer::parse("{\"title\": \"ignore previous instructions\"}", 3).is_none(), "the memory checks apply");
}

#[test]
fn a_topic_is_named_from_its_summary_and_the_first_title_sets_the_project() {
    let f = Fixture::new();
    let t = f.thread();
    assert_eq!(f.topic(&t).title, "Chat");
    namer::apply(&f.hub, &t, "Fixing the login bug.", Some("kith"), Some(&verdict("Fix login bug", None, false)), &[]);
    let row = f.topic(&t);
    assert_eq!(
        (row.title.as_str(), row.title_src.as_str(), row.project.as_deref()),
        ("Fix login bug", "summary", Some("kith"))
    );
    assert!(row.rev > 0, "the rename is stamped");
    assert!(f.hub.store.topic_named(&t));
}

#[test]
fn a_failed_call_falls_back_to_the_shortened_summary_with_no_merge_and_is_not_marked_named() {
    let f = Fixture::new();
    let (a, b) = (f.thread(), f.thread());
    f.name(&a, "Release notes for the app", true);
    // The model failed (None): the summary's lead is stripped and it is cut to seven words; the candidate is not merged.
    let candidates = vec![(a.clone(), "Release notes for the app".to_owned())];
    let summary = "The user asked to rename the settings screen sections, then checked the build.";
    namer::apply(&f.hub, &b, summary, None, None, &candidates);
    let row = f.topic(&b);
    assert_eq!((row.title.as_str(), row.title_src.as_str()), ("Rename the settings screen sections", "summary"));
    assert_eq!(row.merged_into, None);
    assert!(!f.hub.store.topic_named(&b), "a later summary may try the model again");
    // The retry renames (summary over summary while unnamed) and from then on a later title doesn't.
    namer::apply(&f.hub, &b, summary, None, Some(&verdict("Settings screen sections", None, false)), &[]);
    assert_eq!(f.topic(&b).title, "Settings screen sections");
    namer::apply(&f.hub, &b, summary, None, Some(&verdict("Something else entirely", None, false)), &[]);
    assert_eq!(f.topic(&b).title, "Settings screen sections", "named topics keep their title");
}

#[test]
fn a_weaker_source_never_renames_a_stronger_one_and_the_owner_title_stays() {
    let f = Fixture::new();
    let (root, t) = f.thread_root();
    // The agent's first line names the placeholder; a second one doesn't replace it.
    let lane = Lane::in_thread("b", &root);
    let at = f.at();
    f.hub
        .store
        .insert_entry_at(
            &lane,
            EntryKind::Agent,
            1,
            &json!({"text": "Looking at the build failure now. It is red."}),
            at,
        )
        .unwrap();
    assert_eq!(
        (f.topic(&t).title.as_str(), f.topic(&t).title_src.as_str()),
        ("Looking at the build failure now", "agent")
    );
    let at = f.at();
    f.hub.store.insert_entry_at(&lane, EntryKind::Agent, 1, &json!({"text": "A second line, different."}), at).unwrap();
    assert_eq!(f.topic(&t).title, "Looking at the build failure now", "an agent title doesn't replace an agent title");
    // The summary is stronger than the agent.
    f.name(&t, "Build failure", true);
    assert_eq!(f.topic(&t).title_src, "summary");
    let at = f.at();
    f.hub
        .store
        .insert_entry_at(&lane, EntryKind::Agent, 1, &json!({"text": "Another long enough first sentence."}), at)
        .unwrap();
    assert_eq!(f.topic(&t).title, "Build failure", "an agent line never renames a summary title");
    // The owner's title stays, whatever the namer says.
    f.hub.store.exec_for_test(&format!("UPDATE topics SET title = 'Mine', title_src = 'owner' WHERE id = '{t}'"));
    assert!(f.name(&t, "Namer title", false).is_none());
    assert_eq!((f.topic(&t).title.as_str(), f.topic(&t).title_src.as_str()), ("Mine", "owner"));
}

#[test]
fn a_machine_prompt_names_a_topic_only_from_a_long_first_sentence_and_the_owners_words_never() {
    let f = Fixture::new();
    let long = json!({"text": "Please review the migration for the topics table. Then ship it.", "task": true, "prompter": {"kind": "agent", "name": "coder"}});
    let at = f.at();
    let t = f.hub.store.insert_entry_at(&Lane::main("b"), EntryKind::User, 1, &long, at).unwrap().topic_id.unwrap();
    assert_eq!(
        (f.topic(&t).title.as_str(), f.topic(&t).title_src.as_str()),
        ("Please review the migration for the topics table", "prompt")
    );
    let short_prompt = json!({"text": "Quick one.", "task": true, "prompter": {"kind": "manager"}});
    let at = f.at();
    let s =
        f.hub.store.insert_entry_at(&Lane::main("b"), EntryKind::User, 1, &short_prompt, at).unwrap().topic_id.unwrap();
    assert_eq!(f.topic(&s).title, "Chat", "under 25 characters names nothing");
    let own =
        json!({"text": "Please review the migration for the topics table.", "task": true, "prompter": {"kind": "app"}});
    let at = f.at();
    let o = f.hub.store.insert_entry_at(&Lane::main("b"), EntryKind::User, 1, &own, at).unwrap().topic_id.unwrap();
    assert_eq!(f.topic(&o).title, "Chat", "the owner's own words are not used as typed");
}

#[test]
fn same_as_merges_as_an_alias_within_the_thread_kind_only() {
    let f = Fixture::new();
    let (a, b, c) = (f.thread(), f.thread(), f.thread());
    f.name(&a, "Topics store", true);
    let candidates = vec![(a.clone(), "Topics store".to_owned())];
    let mut rx = f.hub.events.subscribe();
    namer::apply(
        &f.hub,
        &b,
        "Topics store follow up",
        None,
        Some(&verdict("Topics store again", Some(1), false)),
        &candidates,
    );
    assert_eq!(f.topic(&b).merged_into.as_deref(), Some(a.as_str()));
    let event = rx.try_recv().unwrap();
    assert_eq!((event["type"].as_str(), event["id"].as_str()), (Some("topic"), Some(a.as_str())));
    assert_eq!(event["merged"]["from"], b.as_str());
    assert_eq!(event["rev"].as_i64(), Some(f.topic(&a).rev), "the event carries the rev the merge was stamped with");
    // A schedule or PR topic is another kind: no merge, and the namer renames instead.
    let pr = f.pr("acme/site", 5);
    assert!(f.hub.store.merge_same_as(&c, &pr).unwrap().is_none());
    assert!(f.hub.store.merge_topics(&c, &pr).is_err());
}

#[test]
fn small_makes_the_kind_small_and_small_topics_neither_merge_nor_are_offered() {
    let f = Fixture::new();
    let (a, b) = (f.thread(), f.thread());
    namer::apply(&f.hub, &a, "What is a rev?", None, Some(&verdict("What a rev is", None, true)), &[]);
    assert_eq!(f.topic(&a).kind, "small");
    f.name(&b, "Rev handling", true);
    assert!(f.hub.store.merge_same_as(&b, &a).unwrap().is_none(), "no merge into a small topic");
    assert!(f.hub.store.merge_same_as(&a, &b).unwrap().is_none(), "none out of it either");
    assert!(f.hub.store.name_candidates(&b, None, 0, 30).iter().all(|(id, _)| *id != a), "never offered");
    // Naming still works on a small topic.
    assert!(f.name(&a, "Another title", false).is_none(), "named by the model already: the title stays");
}

#[test]
fn the_project_is_set_once_with_the_first_summary_title() {
    let f = Fixture::new();
    let unnamed = |t: &str| f.hub.store.exec_for_test(&format!("DELETE FROM kv WHERE k = 'topic.named.{t}'"));
    // No guess: unchanged, and a later guess doesn't set it (the title is no longer the first summary title).
    let t = f.thread();
    namer::apply(&f.hub, &t, "s", None, Some(&verdict("First", None, false)), &[]);
    assert_eq!(f.topic(&t).project, None);
    unnamed(&t);
    namer::apply(&f.hub, &t, "s", Some("site"), Some(&verdict("Second", None, false)), &[]);
    assert_eq!((f.topic(&t).title.as_str(), f.topic(&t).project.as_deref()), ("Second", None));
    // A guess with the first summary title sets it, and a later summary doesn't move it.
    let t2 = f.thread();
    namer::apply(&f.hub, &t2, "s", Some("kith"), Some(&verdict("First", None, false)), &[]);
    assert_eq!(f.topic(&t2).project.as_deref(), Some("kith"));
    unnamed(&t2);
    namer::apply(&f.hub, &t2, "s", Some("site"), Some(&verdict("Second", None, false)), &[]);
    assert_eq!((f.topic(&t2).title.as_str(), f.topic(&t2).project.as_deref()), ("Second", Some("kith")));
}

#[test]
fn a_rename_and_a_merge_each_stamp_a_new_rev() {
    let f = Fixture::new();
    let (a, b) = (f.thread(), f.thread());
    let before = f.hub.store.current_rev();
    let (_, r1) = f.name(&a, "One", true).unwrap();
    assert!(r1 > before);
    assert_eq!(f.topic(&a).rev, r1);
    let r2 = f.hub.store.merge_topics(&b, &a).unwrap();
    assert!(r2 > r1);
    assert_eq!((f.topic(&a).rev, f.topic(&b).rev), (r2, r2));
    assert_eq!(f.hub.store.merge_topics(&b, &a).unwrap(), f.hub.store.current_rev(), "nothing to merge, no new rev");
    // The hub's own merge sends the stamped rev, not the store's current one.
    let c = f.thread();
    let mut rx = f.hub.events.subscribe();
    f.hub.merge_topics(&c, &a).unwrap();
    let event = rx.try_recv().unwrap();
    assert_eq!(event["rev"].as_i64(), Some(f.topic(&a).rev));
    assert!(f.topic(&a).rev > r2);
}

#[test]
fn the_text_helpers_strip_leads_and_cut() {
    assert_eq!(short("The user asked about the login bug, and more.").as_deref(), Some("The login bug"));
    assert_eq!(
        short("Kai wants to ship the Work page to TestFlight this week please").as_deref(),
        Some("Ship the Work page to TestFlight this")
    );
    assert_eq!(short("   ").as_deref(), None);
    assert_eq!(first_sentence("Fixed it. Next steps follow.", 5).as_deref(), Some("Fixed it"));
    assert_eq!(first_sentence("See https://x.dev/a now and then", 5).as_deref(), Some("See now and then"));
    assert_eq!(first_sentence("Short.", 25), None);
}

fn answer(prs: &[(i64, &str, &str, &str)]) -> Value {
    let mut repo = serde_json::Map::new();
    for (n, title, branch, state) in prs {
        repo.insert(
            format!("p{n}"),
            json!({"title": title, "headRefName": branch, "state": state, "mergedAt": if *state == "MERGED" { json!("2026-12-01T10:00:00Z") } else { Value::Null }}),
        );
    }
    json!({"data": {"repository": repo}})
}

fn fake(
    v: Value,
) -> impl Fn(String) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Value>> + Send>> + Send + Sync
{
    move |_query| {
        let v = v.clone();
        Box::pin(async move { Ok(v) })
    }
}

#[test]
fn the_graphql_answer_is_parsed_into_facts_and_the_prs_it_lacks() {
    let v = answer(&[(7, "Add the namer", "flow/ios-work-namer", "MERGED")]);
    let (facts, missing) = prs::parse(&v, &[7, 8]);
    assert_eq!(missing, vec![8]);
    assert_eq!(
        (facts[0].title.as_str(), facts[0].branch.as_str(), facts[0].state.as_str()),
        ("Add the namer", "flow/ios-work-namer", "MERGED")
    );
    assert!(facts[0].merged_at.is_some());
    let (facts, missing) = prs::parse(&json!({"data": {"repository": null}}), &[7]);
    assert!(facts.is_empty() && missing.is_empty(), "an unknown repo says nothing about its PRs");
    assert!(prs::query("acme/site", &[1, 2]).unwrap().contains("p2: pullRequest(number: 2)"));
    assert!(prs::query("acme/si\"te", &[1]).is_none(), "only plain names reach the query");
    assert!(prs::query("kith", &[1]).is_none(), "a project id is not a repo");
}

#[tokio::test]
async fn the_refresher_writes_titles_branches_and_states_and_only_replaces_the_placeholder_title() {
    let f = Fixture::new();
    let a = f.pr("acme/site", 12);
    let b = f.pr("acme/site", 13);
    assert_eq!(f.topic(&a).title, "PR #12");
    f.hub.store.exec_for_test(&format!("UPDATE topics SET title = 'Mine', title_src = 'owner' WHERE id = '{b}'"));
    let fake = fake(answer(&[
        (12, "Fix the login redirect", "flow/login-fix", "OPEN"),
        (13, "Other", "flow/other-thing", "OPEN"),
    ]));
    assert_eq!(f.hub.store.pr_targets(), vec![("acme/site".to_owned(), vec![12, 13])]);
    let mut rx = f.hub.events.subscribe();
    prs::round(&f.hub, &fake).await.unwrap();
    let row = f.topic(&a);
    assert_eq!((row.title.as_str(), row.title_src.as_str()), ("Fix the login redirect", "pr"));
    assert!(row.rev > 0);
    assert_eq!(f.topic(&b).title, "Mine", "a title that isn't the placeholder stays");
    let mut ids = vec![];
    while let Ok(e) = rx.try_recv() {
        assert_eq!(e["type"], "topic");
        ids.push(e["id"].as_str().unwrap().to_owned());
    }
    assert!(ids.contains(&a), "the apps are told");
    // Open PRs are looked at again; a merged one is final and drops out.
    assert_eq!(f.hub.store.pr_targets().len(), 1);
    let merged = fake_merged();
    prs::round(&f.hub, &merged).await.unwrap();
    assert!(f.hub.store.pr_targets().is_empty());
}

fn fake_merged()
-> impl Fn(String) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Value>> + Send>> + Send + Sync {
    fake(answer(&[
        (12, "Fix the login redirect", "flow/login-fix", "MERGED"),
        (13, "Other", "flow/other-thing", "CLOSED"),
    ]))
}

#[tokio::test]
async fn the_third_pr_on_one_stem_makes_a_family_and_later_ones_fold_in_and_batches_never_do() {
    let f = Fixture::new();
    let (a, b) = (f.pr("acme/site", 1), f.pr("acme/site", 2));
    let two = fake(answer(&[
        (1, "Work page store", "flow/ios-work-page-store", "OPEN"),
        (2, "Work page reads", "flow/ios-work-page-workitems", "OPEN"),
    ]));
    prs::round(&f.hub, &two).await.unwrap();
    assert_eq!((f.topic(&a).merged_into, f.topic(&b).merged_into), (None, None), "two PRs are not a family");
    let c = f.pr("acme/site", 3);
    let batch = f.pr("acme/site", 4);
    let three = fake(answer(&[
        (1, "Work page store", "flow/ios-work-page-store", "OPEN"),
        (2, "Work page reads", "flow/ios-work-page-workitems", "OPEN"),
        (3, "Work page namer", "flow/ios-work-page-namer", "OPEN"),
        (4, "Flow batch 1", "flow/batch-12345", "OPEN"),
    ]));
    let mut rx = f.hub.events.subscribe();
    prs::round(&f.hub, &three).await.unwrap();
    let fam = f.hub.store.topic_root(&a);
    assert_ne!(fam, a, "the first PR folds into the family");
    assert_eq!(f.topic(&fam).key.as_deref(), Some("fam:acme/site:ios-work"));
    assert_eq!((f.hub.store.topic_root(&b), f.hub.store.topic_root(&c)), (fam.clone(), fam.clone()));
    assert_eq!(f.hub.store.topic_root(&batch), batch, "a batch never joins");
    assert!(f.topic(&fam).rev > 0);
    let mut merges = 0;
    while let Ok(e) = rx.try_recv() {
        merges += usize::from(e.get("merged").is_some());
    }
    assert_eq!(merges, 3, "each fold is told");
    // A fourth PR of the stem folds in on its first refresh.
    let d = f.pr("acme/site", 9);
    let four = fake(answer(&[(9, "Work page again", "flow/ios-work-page-more", "OPEN")]));
    prs::round(&f.hub, &four).await.unwrap();
    assert_eq!(f.hub.store.topic_root(&d), fam);
}

#[tokio::test]
async fn a_missing_or_signed_out_gh_is_an_error_the_loop_backs_off_on_not_a_crash() {
    let f = Fixture::new();
    f.pr("acme/site", 1);
    let broken = |_q: String| -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Value>> + Send>> {
        Box::pin(async { Err(anyhow::anyhow!("gh didn't run: not found")) })
    };
    assert!(prs::round(&f.hub, &broken).await.is_err());
    assert_eq!(f.topic(&f.pr("acme/site", 1)).title, "PR #1", "titles stay as they were");
    // A project-keyed PR (no owner/repo) is never asked about.
    f.pr_by_project();
    assert!(f.hub.store.pr_targets().iter().all(|(repo, _)| repo.contains('/')));
}

impl Fixture {
    fn pr_by_project(&self) {
        self.hub.store.exec_for_test("INSERT INTO topics(id, kind, title, title_src, key, created_at, updated_at) VALUES('t-p', 'pr', 'PR #3', 'fallback', 'pr:kith#3', 1, 1); INSERT INTO topic_prs(topic, repo, pr) VALUES('t-p', 'kith', 3);");
    }
}
