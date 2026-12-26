//! The consolidation's units, protections and audit on fixed plans, and that a preview writes nothing.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::units::owner_names;
use super::*;
use crate::hqmem::{Layout, forget, oneshot, open};
use std::path::{Path, PathBuf};

const LONG: &str = "- The export job needs `PAPER=a4` because the print driver falls back to letter size on its own,\n  which cut the footer off every page on 2026-11-02 until the setting was added, and the same is true of\n  any new printer: set it in forms/print.md before the first export of an invoice or a delivery note.\n";
const SHORTER: &str = "Exports need `PAPER=a4`; the print driver falls back to letter size.";

fn names() -> Vec<String> {
    vec!["robin".into()]
}

fn material(index: &str, shared: &str) -> Material {
    Material { index: Some(index.into()), shared: Some(shared.into()), names: names(), ..Material::default() }
}

fn drop(unit: usize, by: usize, why: &str) -> Plan {
    Plan { drop: vec![DropStep { unit, by, why: why.into() }], moves: Vec::new() }
}

fn moved(unit: usize, summary: &str, topic: &str) -> Plan {
    Plan { drop: Vec::new(), moves: vec![MoveStep { unit, summary: summary.into(), topic: topic.into() }] }
}

fn run(material: &Material, plan: &Plan) -> Outcome {
    consolidate(material, plan, &|_| false)
}

fn refused(material: &Material, plan: &Plan) -> String {
    let out = run(material, plan);
    assert!(out.changes.is_empty() && out.files.is_empty(), "{out:?}");
    out.rejected[0].reason.clone()
}

fn file<'a>(out: &'a Outcome, name: &str) -> &'a str {
    &out.files.iter().find(|f| f.file == name).unwrap_or_else(|| panic!("no {name}: {out:?}")).after
}

#[test]
fn a_unit_is_the_bullet_with_its_wrapped_and_nested_lines() {
    let text = "---\n- not: a bullet\n---\n# Memory\n\nProse - with a dash.\n\n- First line\n  wraps here\n  - nested\n\n  and after a blank\n- Second\n```\n- code\n```\n1. numbered\n* * *\n";
    let m = material(text, "");
    let units = m.units();
    let texts: Vec<&str> = units.iter().map(|n| m.text(n)).collect();
    assert_eq!(texts, ["- First line\n  wraps here\n  - nested\n\n  and after a blank\n", "- Second\n"]);
    assert_eq!(units[0].unit.line, 8);
    assert!(units.iter().all(|n| n.unit.unclear.is_none() && n.unit.protected.is_none()));
}

#[test]
fn a_unit_of_unclear_shape_is_protected() {
    let m =
        material("1. Step one\n   - under a number\n\n- runs on\ninto the margin\n\n- opens\n  ```\n- in code\n", "");
    let why: Vec<Option<&str>> = m.units().iter().map(|n| n.unit.unclear).collect();
    assert_eq!(why.len(), 3, "{why:?}");
    assert!(why.iter().all(Option::is_some));
    assert!(material("---\nnever closed\n- a\n", "").units().is_empty());
}

#[test]
fn what_speaks_for_the_person_is_protected() {
    let kept = [
        "## Rules from the user\n- Ship small\n",
        "## From the user (Robin)\n- Ship small\n",
        "## Preferences\n- Ship small\n",
        "## Robin's machine\n- Ship small\n",
        "## 用户偏好\n- Ship small\n",
        "Rules:\n- Ship small\n",
        "## Learned skills\n### Build\n- Ship small\n",
        "Rules from the user\n---\n- Ship small\n",
        "- Robin wants small PRs\n",
        "- the user asked for small PRs\n",
        "- Small PRs (owner said, 2026-11-02)\n",
        "- It is the owner's machine\n",
        "- user asked for tabs\n",
        "- She told me to wait\n",
    ];
    for text in kept {
        let m = material(text, "");
        assert!(m.units()[0].unit.protected.is_some(), "{text}");
        assert!(!m.open_to_change(), "{text}");
    }
    for text in ["- The route is owner-only\n", "- Test as a user-facing change\n", "## Lessons\n- Read user.md\n"] {
        assert!(material(text, "").units()[0].unit.protected.is_none(), "{text}");
    }
}

#[test]
fn a_protected_unit_is_never_dropped_or_moved() {
    let long = LONG.replace("any new printer", "any new printer Robin buys");
    let m = material(&format!("{long}- Same\n- Same\n## Rules\n- Same\n"), "");
    assert!(refused(&m, &drop(4, 2, "duplicate")).starts_with("protected"));
    assert!(refused(&m, &moved(1, SHORTER, "build.md")).starts_with("protected"));
    // It may still cover another line.
    assert_eq!(run(&m, &drop(2, 4, "duplicate")).changes.len(), 1);
}

#[test]
fn the_owners_names_come_from_user_md() {
    let user = "# The user\n\n- Robin-Lee Park, goes by Robin (GitHub: x). Builds things.\n- Works Late, a lot\n\n## Bo's presence\n";
    let names = owner_names(user);
    for name in ["robin", "robin-lee", "park"] {
        assert!(names.iter().any(|n| n == name), "{names:?}");
    }
    assert!(!names.iter().any(|n| n == "works" || n == "the"), "{names:?}");
}

#[test]
fn a_duplicate_is_archived_verbatim_and_the_rest_is_untouched() {
    let index = "---\nnote: x\n---\r\n# T\r\n\r\n- Port is 8080 for `serve`\r\n  in dev\r\n- Other\r\n- `serve` listens on port 8080 in dev\r\n  and staging";
    let m = material(index, "");
    let out = run(&m, &drop(1, 3, "duplicate"));
    assert_eq!(out.rejected.len(), 0, "{out:?}");
    assert_eq!(file(&out, "memory/MEMORY.md"), index.replace("- Port is 8080 for `serve`\r\n  in dev\r\n", ""));
    assert_eq!(file(&out, "memory/archive/MEMORY.md"), "- Port is 8080 for `serve`\r\n  in dev\r\n");
    // The last unit of a file with no ending newline leaves what is before it as it was.
    let out = run(&material("- a b\n- a b", ""), &drop(2, 1, "duplicate"));
    assert_eq!(file(&out, "memory/MEMORY.md"), "- a b\n");
    assert_eq!(file(&out, "memory/archive/MEMORY.md"), "- a b\n");
}

#[test]
fn an_archive_is_added_to_and_stays_beside_its_file() {
    let mut m = material("", "- Same\n- Same\n");
    m.shared_archive = Some("- older".into());
    let out = run(&m, &drop(1, 2, "duplicate"));
    assert_eq!(file(&out, "memory/shared/archive/MEMORY.md"), "- older\n- Same\n");
}

#[test]
fn the_covering_unit_must_be_there_and_stay() {
    let m = material("- Same\n- Same\n- Same\n", "");
    assert!(refused(&m, &drop(1, 9, "duplicate")).contains("doesn't exist"));
    assert!(refused(&m, &drop(1, 1, "duplicate")).contains("itself"));
    assert!(refused(&m, &drop(9, 1, "duplicate")).contains("no such line"));
    assert!(refused(&m, &drop(1, 2, "old")).contains("neither"));
    let mut both = drop(1, 2, "duplicate");
    both.drop.push(DropStep { unit: 2, by: 1, why: "duplicate".into() });
    let out = run(&m, &both);
    assert!(out.changes.is_empty() && out.rejected.len() == 2, "{out:?}");
    let mut twice = drop(1, 2, "duplicate");
    twice.drop.push(DropStep { unit: 1, by: 3, why: "duplicate".into() });
    assert_eq!(run(&m, &twice).changes.len(), 1);
}

#[test]
fn a_duplicate_may_not_lose_a_number_date_path_or_code() {
    for (old, lacking) in [
        ("Build takes 40 minutes", "40"),
        ("Broke on 2026-11-02", "2026-11-02"),
        ("See notes/build.md", "notes/build.md"),
        ("Run `cargo fmt` first", "cargo fmt"),
    ] {
        let m = material(&format!("- {old}\n- Build notes, 400 of them\n"), "");
        assert!(refused(&m, &drop(1, 2, "duplicate")).contains(lacking), "{old}");
    }
}

#[test]
fn superseded_needs_a_later_date() {
    let m = |a: &str, b: &str| material(&format!("- {a}\n- {b}\n"), "");
    for (old, new) in [
        ("Port 80 (2026-11-02)", "Port 90"),
        ("Port 80", "Port 90 (2026-11-02)"),
        ("Port 80 (2026-11-02)", "Port 90 (2026-11-02)"),
        ("Port 80 (3 Dec 2026)", "Port 90 (2026-11-02)"),
        ("Port 80 (11-02)", "Port 90 (12-02)"),
    ] {
        assert!(refused(&m(old, new), &drop(1, 2, "superseded")).contains("later date"), "{old} / {new}");
    }
    for (old, new) in [("Port 80 (2026-11-02)", "Port 90 since Dec 3, 2026"), ("A 2026/01/01", "B 2 Jan 2026")] {
        assert_eq!(run(&m(old, new), &drop(1, 2, "superseded")).changes.len(), 1, "{old} / {new}");
    }
}

#[test]
fn a_shared_line_is_covered_only_by_a_shared_line() {
    let m = material("- Same\n", "- Same\n");
    assert!(refused(&m, &drop(2, 1, "duplicate")).contains("guests"));
    assert_eq!(run(&m, &drop(1, 2, "duplicate")).changes.len(), 1);
}

#[test]
fn a_line_from_conversations_goes_only_for_another_of_that_section() {
    let m = material("- Likes tea\n## From conversations\n- Robin likes tea\n- Robin likes tea a lot\n", "");
    assert!(refused(&m, &drop(2, 1, "duplicate")).contains("person's words"));
    assert_eq!(run(&m, &drop(2, 3, "duplicate")).changes.len(), 1);
    let long = format!("## From conversations\n{LONG}");
    assert!(refused(&material(&long, ""), &moved(1, SHORTER, "build.md")).contains("never moved"));
}

#[test]
fn a_move_takes_the_unit_to_its_topic_and_leaves_a_linked_line() {
    let index = format!("# T\n\n{LONG}- tail\n");
    let out = run(&material(&index, ""), &moved(1, SHORTER, "build.md"));
    assert_eq!(out.rejected.len(), 0, "{out:?}");
    assert_eq!(file(&out, "memory/MEMORY.md"), format!("# T\n\n- {SHORTER} ([build.md](build.md))\n- tail\n"));
    assert_eq!(file(&out, "memory/build.md"), format!("# build\n\n{LONG}"));
    let marked = run(&material(&index, ""), &moved(1, &format!("- {SHORTER}"), "build.md"));
    assert_eq!(file(&marked, "memory/MEMORY.md"), file(&out, "memory/MEMORY.md"));
    let mut m = material(&index, "");
    m.notes.insert("build.md".into(), Note { content: Some("# Build\nkept\n".into()) });
    let out = run(&m, &moved(1, SHORTER, "build.md"));
    assert_eq!(file(&out, "memory/build.md"), format!("# Build\nkept\n{LONG}"));
}

#[test]
fn a_move_is_refused_when_it_could_lose_or_leak() {
    let m = material(&format!("{LONG}- short\n"), LONG);
    assert!(refused(&m, &moved(2, "s", "a.md")).contains("short enough"));
    assert!(refused(&m, &moved(3, SHORTER, "a.md")).contains("only lines of memory/MEMORY.md"));
    assert!(refused(&m, &moved(1, "", "a.md")).contains("plain line"));
    assert!(refused(&m, &moved(1, "two\nlines", "a.md")).contains("plain line"));
    assert!(refused(&m, &moved(1, "audience: shared", "a.md")).contains("plain line"));
    for (summary, lacking) in [("Takes 9 builds", "9"), ("See notes/x.md", "notes/x.md"), ("Run `make`", "make")] {
        assert!(refused(&m, &moved(1, summary, "a.md")).contains(lacking), "{summary}");
    }
    assert!(refused(&m, &moved(1, &"build ".repeat(40), "a.md")).contains("clearly shorter"));
    for topic in ["../a.md", "a/b.md", ".a.md", "A.md", "a.txt", "memory.md", "a b.md"] {
        assert!(refused(&m, &moved(1, SHORTER, topic)).contains("plain topic file name"), "{topic}");
    }
}

#[test]
fn a_summary_brings_no_rule_word_of_its_own() {
    let m = material(LONG, "");
    assert!(refused(&m, &moved(1, "Never export without `PAPER=a4`.", "a.md")).contains("never"));
    let ruled = material(&LONG.replace("set it in", "always set it in"), "");
    assert_eq!(run(&ruled, &moved(1, "Always export with `PAPER=a4`.", "a.md")).changes.len(), 1);
}

#[test]
fn the_counts_say_what_holds_each_unit() {
    let m = material(&format!("{LONG}- short\n## Rules\n- Ship small\n## From conversations\n- tea\n"), "- craft\n");
    let inputs = run(&m, &Plan::default()).inputs;
    let index = &inputs[0];
    assert_eq!((index.all.units, index.open.units, index.short.units), (4, 2, 1));
    let held: Vec<&str> = index.held.keys().copied().collect();
    assert_eq!(held, ["it is from conversations", "its heading is about the person, rules or preferences"]);
    assert_eq!((inputs[1].all.units, inputs[1].open.units), (1, 1));
}

#[test]
fn a_topic_file_must_have_the_readers_of_memory_md() {
    let mut m = material(LONG, "");
    for (name, content) in [
        ("shared.md", Some("---\naudience: shared\n---\n")),
        ("bot.md", Some("---\nfrom: bot\n---\n")),
        ("odd.md", None),
        ("Case.md", Some("x")),
    ] {
        m.notes.insert(name.into(), Note { content: content.map(str::to_owned) });
    }
    assert!(refused(&m, &moved(1, SHORTER, "shared.md")).contains("other readers"));
    assert!(refused(&m, &moved(1, SHORTER, "bot.md")).contains("other readers"));
    assert!(refused(&m, &moved(1, SHORTER, "odd.md")).contains("can't be added to"));
    assert!(refused(&m, &moved(1, SHORTER, "case.md")).contains("can't be added to"));
}

#[test]
fn a_summary_with_a_forgotten_fact_is_refused() {
    let out = consolidate(&material(LONG, ""), &moved(1, SHORTER, "a.md"), &|t| t.contains("driver"));
    assert!(out.rejected[0].reason.contains("forget"), "{out:?}");
}

#[test]
fn a_reply_without_a_plan_is_not_one() {
    for reply in ["", "no changes", "{\"add\": []}", "{broken"] {
        assert!(parse_plan(reply).is_none(), "{reply}");
    }
    let plan =
        parse_plan("Here:\n```json\n{\"drop\": [{\"unit\": 1, \"by\": 2, \"why\": \"duplicate\"}]}\n```").unwrap();
    assert_eq!((plan.drop.len(), plan.moves.len()), (1, 0));
    assert!(parse_plan("{\"move\": []}").is_some());
}

struct Home {
    root: PathBuf,
    layout: Layout,
}

impl Home {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("kith-consolidate-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("state")).unwrap();
        std::fs::create_dir_all(root.join("agents/builder/memory")).unwrap();
        let root = root.canonicalize().unwrap();
        let layout = Layout::new(root.join("state"), root.join("agents"));
        Self { root, layout }
    }

    fn set(&self, path: &str, text: &str) {
        let path = self.root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// Every entry under the home: name, contents and modification time.
    fn snapshot(&self) -> BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)> {
        fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)>) {
            for e in std::fs::read_dir(dir).unwrap().map(Result::unwrap) {
                let path = e.path();
                let meta = std::fs::symlink_metadata(&path).unwrap();
                let bytes = if meta.is_file() { std::fs::read(&path).unwrap() } else { Vec::new() };
                out.insert(path.clone(), (bytes, meta.modified().unwrap()));
                if meta.is_dir() {
                    walk(&path, out);
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(&self.root, &mut out);
        out
    }

    fn preview(&self, reply: &str) -> anyhow::Result<Outcome> {
        preview::preview(&self.layout, "builder", "2026-12-27", |_, _| Ok(reply.to_owned()))
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

const DUPLICATE: &str = r#"{"drop": [{"unit": 1, "by": 2, "why": "duplicate"}]}"#;

#[test]
fn a_preview_writes_nothing_with_or_without_a_history() {
    let home = Home::new();
    home.set("agents/builder/memory/MEMORY.md", &format!("- Same\n- Same\n{LONG}"));
    home.set("agents/builder/memory/shared/MEMORY.md", "- Craft\n");
    home.set("state/user.md", "# The user\n");
    let plan = format!(
        r#"{{"drop": [{{"unit": 1, "by": 2, "why": "duplicate"}}], "move": [{{"unit": 3, "summary": "{SHORTER}", "topic": "build.md"}}]}}"#
    );
    let before = home.snapshot();
    assert_eq!(home.preview(&plan).unwrap().changes.len(), 2);
    assert!(home.snapshot() == before, "a preview without a history wrote something");

    let conn = open(&home.layout).unwrap();
    forget(&conn, SHORTER).unwrap();
    std::mem::drop(conn);
    let before = home.snapshot();
    let out = home.preview(&plan).unwrap();
    assert!(out.rejected[0].reason.contains("forget"), "{out:?}");
    assert!(home.snapshot() == before, "a preview with a history wrote something");
}

#[test]
fn the_model_is_asked_only_when_there_is_something_to_change() {
    let home = Home::new();
    let none = |_: &str, _: &str| -> anyhow::Result<String> { panic!("asked") };
    let run = || preview::preview(&home.layout, "builder", "2026-12-27", none).unwrap();
    assert!(run().changes.is_empty());
    home.set("agents/builder/memory/MEMORY.md", "");
    home.set("agents/builder/memory/shared/MEMORY.md", "## Rules\n- keep\n");
    assert!(run().changes.is_empty());
    assert!(preview::preview(&home.layout, "nobody", "2026-12-27", none).unwrap_err().to_string().contains("no agent"));
    home.set("agents/builder/memory/MEMORY.md", "- Same\n- Same\n");
    assert!(home.preview("I would not change anything.").unwrap_err().to_string().contains("without a plan"));
    let out = home.preview(DUPLICATE).unwrap();
    let text = preview::to_text("builder", &out);
    assert!(text.contains("memory/MEMORY.md: 2 -> 1 lines"), "{text}");
    let json = preview::to_json("builder", &out);
    assert_eq!(json["changes"][0]["coveredBy"]["line"], 2);
    assert_eq!(json["files"][0]["after"]["bytes"], 7);
}

#[cfg(unix)]
#[test]
fn a_named_command_stands_in_for_the_model() {
    let login = oneshot::Login::default();
    let reply = oneshot::terminal("sonnet", "the system", "the material", &login, Some("cat")).unwrap();
    assert_eq!(reply, "the system\n\n---\n\nthe material");
    let failed = oneshot::terminal("sonnet", "s", "u", &login, Some("echo nope >&2; exit 3")).unwrap_err();
    assert!(failed.to_string().contains("nope"), "{failed}");
}

#[test]
fn a_line_the_person_wrote_is_protected() {
    use crate::hqmem::{Target, Who, record, sync};
    let plan = format!(
        r#"{{"drop": [{{"unit": 1, "by": 2, "why": "duplicate"}}], "move": [{{"unit": 3, "summary": "{SHORTER}", "topic": "build.md"}}]}}"#
    );
    for (who, kept) in [(Who::Kai, true), (Who::Agent("builder"), false)] {
        for heading in ["", "## From conversations\n"] {
            let home = Home::new();
            let path = home.root.join("agents/builder/memory/MEMORY.md");
            let target = Target { bot: Some("builder".into()), name: "MEMORY.md".into(), path };
            let conn = open(&home.layout).unwrap();
            home.set("agents/builder/memory/MEMORY.md", &format!("{heading}- Old line\n"));
            sync(&conn, &target).unwrap();
            home.set("agents/builder/memory/MEMORY.md", &format!("{heading}- Same\n- Same\n{LONG}- Old line\n"));
            record(&conn, &target, who).unwrap();
            std::mem::drop(conn);
            let asked = std::cell::Cell::new(false);
            let out = preview::preview(&home.layout, "builder", "2026-12-27", |_, _| {
                asked.set(true);
                Ok(plan.clone())
            })
            .unwrap();
            if kept {
                // The line that was there before is still open to change, so the model is asked.
                assert!(asked.get() && out.changes.is_empty(), "{out:?}");
                assert!(out.rejected.iter().all(|r| r.reason.contains("the person wrote it")), "{out:?}");
                assert_eq!(out.rejected.len(), 2);
            } else {
                // Under the tidy-up's heading nothing moves, whoever wrote it.
                assert_eq!(out.changes.len(), if heading.is_empty() { 2 } else { 1 }, "{out:?}");
            }
        }
    }
}

#[test]
fn the_archive_is_not_tidied_again() {
    let home = Home::new();
    for path in ["MEMORY.md", "archive/MEMORY.md", "shared/archive/MEMORY.md", "projects/archive/a.md"] {
        home.set(&format!("agents/builder/memory/{path}"), "- x\n");
    }
    let files = super::super::memory_files(&home.root.join("agents/builder/memory"));
    assert_eq!(files, ["MEMORY.md", "projects/archive/a.md"]);
}
