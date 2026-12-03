#![allow(
    clippy::unwrap_used,
    clippy::needless_pass_by_value,
    clippy::assert_is_empty,
    clippy::single_char_pattern,
    reason = "tests: a panic is the failure report"
)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};

use super::*;

fn kernel() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../kernel")
}

/// A fresh empty folder to build a kind in; the test removes nothing, the OS temp folder does.
fn scratch(name: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "kith-kinds-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let kind = dir.join(name);
    std::fs::create_dir_all(&kind).unwrap();
    kind
}

fn put(dir: &Path, rel: &str, text: &str) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A kind named `demo` with the given sections; `edit` can change the whole kind.json first.
fn demo(sections: Value, edit: impl FnOnce(&mut Value)) -> Result<Kind, Error> {
    let dir = scratch("demo");
    let mut v = json!({"format": 1, "name": "demo", "title": "Demo", "sections": sections});
    edit(&mut v);
    put(&dir, "kind.json", &v.to_string());
    load_path(&dir)
}

fn section(extra: Value) -> Value {
    let mut s = json!({"id": "a", "title": "A", "place": "page", "fill": {"agent": "@owner"}});
    for (k, v) in extra.as_object().unwrap() {
        s[k] = v.clone();
    }
    s
}

fn refused(r: Result<Kind, Error>) -> String {
    match r {
        Err(Error::Refused(lines)) => lines.join("; "),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn every_shipped_kind_checks_and_its_samples_validate() {
    // `load` runs the kind-wide checks and validates every sample against its section's rules.
    for name in ["topics", "release", "bug-hunt"] {
        let k = load(&kernel(), &format!("kith/{name}")).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(k.name, name);
    }
    assert!(load(&kernel(), "kith/topics").unwrap().sections.is_empty());
    let listed: Vec<String> = list(&kernel())
        .into_iter()
        .map(|(n, k)| {
            k.unwrap_or_else(|e| panic!("{n}: {e}"));
            n
        })
        .collect();
    assert_eq!(listed, ["bug-hunt", "release", "topics"]);
}

#[test]
fn every_agent_section_of_a_shipped_kind_has_a_sample() {
    for name in ["release", "bug-hunt"] {
        let dir = dir(&kernel()).join(name);
        let sample: Value =
            serde_json::from_slice(&std::fs::read(dir.join("sample.json")).unwrap()).unwrap();
        for s in &load(&kernel(), &format!("kith/{name}")).unwrap().sections {
            assert!(sample.get(&s.id).is_some(), "{name}/{} has no sample", s.id);
        }
    }
}

#[test]
fn release_has_the_designed_sections() {
    let k = load(&kernel(), "kith/release").unwrap();
    let ids: Vec<&str> = k.sections.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["glance", "next", "changes", "checks", "released"]);
    let changes = k.section("changes").unwrap();
    assert_eq!(
        (
            changes.types.clone(),
            changes.max,
            changes.narrow["RowsBlock.items"]
        ),
        (vec!["text", "rows"], 2, 12)
    );
    assert_eq!(k.section("glance").unwrap().place, Place::Glance);
    assert_eq!(
        k.section("released").unwrap().cron.as_deref(),
        Some("0 9 * * *")
    );
    assert_eq!(k.section("next").unwrap().fresh_for, 3600);
    assert_eq!(k.section("glance").unwrap().fresh_for, 86_400);
    assert_eq!(k.inputs[0].pattern, Some(Pattern::Repo));
}

#[test]
fn the_script_of_release_is_a_regular_executable_file() {
    let k = load(&kernel(), "kith/release").unwrap();
    let script = k.script_path("release");
    assert!(std::fs::symlink_metadata(&script).unwrap().is_file());
    assert_eq!(
        k.section("changes").unwrap().script.as_deref(),
        Some("release")
    );
}

/// The golden schemas: a change here means every stored section of a bound release page goes blank (design 0.2). If a
/// rule changed on purpose, replace the hashes.
#[test]
fn golden_schema_hash_of_each_release_section() {
    let k = load(&kernel(), "kith/release").unwrap();
    let got: Vec<(String, String)> = k
        .sections
        .iter()
        .map(|s| (s.id.clone(), k.schema(&s.id, "coder").unwrap()))
        .collect();
    let want = [
        ("glance", "1d3dfb7bb5e0ca04"),
        ("next", "b2b303ed10db1bbd"),
        ("changes", "1817752d3e835e8f"),
        ("checks", "9f29ab120562353b"),
        ("released", "ac3b9d887c0cbf12"),
    ];
    let want: Vec<(String, String)> = want
        .iter()
        .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
        .collect();
    assert_eq!(got, want);
}

#[test]
fn schema_follows_the_rules_and_the_filler_but_not_the_words() {
    let a = demo(json!([section(json!({}))]), |_| {}).unwrap();
    let schema = a.schema("a", "coder").unwrap();
    assert_eq!(schema.len(), 16);
    assert_eq!(schema, a.schema("a", "coder").unwrap());
    assert_ne!(schema, a.schema("a", "designer").unwrap());
    assert!(a.schema("nope", "coder").is_none());
    // A new title, an `empty` sentence and a refresh keep the data.
    let words = demo(
        json!([section(json!({"title": "Other", "empty": "Nothing.", "refresh": {"onOpen": true}, "freshFor": "2h"}))]),
        |_| {},
    )
    .unwrap();
    assert_eq!(schema, words.schema("a", "coder").unwrap());
    // Narrower rules, a script or another place do not.
    let narrower = demo(json!([section(json!({"blocks": {"max": 1}}))]), |_| {}).unwrap();
    assert_ne!(schema, narrower.schema("a", "coder").unwrap());
    let glance = demo(json!([section(json!({"place": "glance"}))]), |_| {}).unwrap();
    assert_ne!(schema, glance.schema("a", "coder").unwrap());
}

#[test]
fn the_hash_is_the_same_on_every_run_and_changes_with_any_byte() {
    let a = load(&kernel(), "kith/release").unwrap();
    assert_eq!(a.hash, load(&kernel(), "kith/release").unwrap().hash);
    assert_eq!(a.hash.len(), 16);
    let dir = scratch("demo");
    put(
        &dir,
        "kind.json",
        r#"{"format":1,"name":"demo","title":"Demo","sections":[]}"#,
    );
    let one = load_path(&dir).unwrap().hash;
    put(&dir, "flow.md", "x");
    assert_ne!(one, load_path(&dir).unwrap().hash);
}

#[test]
fn a_missing_kind_and_a_foreign_name_are_refusals() {
    assert!(matches!(
        load(&kernel(), "kith/nope"),
        Err(Error::Missing(_))
    ));
    assert!(matches!(
        load(&kernel(), "coder/release"),
        Err(Error::Refused(_))
    ));
    assert!(matches!(
        load(&kernel(), "kith/../release"),
        Err(Error::Refused(_))
    ));
    assert!(matches!(
        load(&kernel(), "kith/Release"),
        Err(Error::Refused(_))
    ));
}

#[test]
fn a_newer_format_says_so() {
    let r = demo(json!([]), |v| v["format"] = json!(2));
    assert_eq!(r, Err(Error::Newer(2)));
    assert_eq!(
        r.unwrap_err().to_string(),
        "made for a newer kith (format 2)"
    );
    assert!(refused(demo(json!([]), |v| v["format"] = json!(0))).contains("format"));
    assert!(
        refused(demo(json!([]), |v| {
            v.as_object_mut().unwrap().remove("format");
        }))
        .contains("format")
    );
}

#[test]
fn bad_json_and_a_name_that_is_not_the_folders_are_refusals() {
    let dir = scratch("demo");
    put(&dir, "kind.json", "{not json");
    assert!(refused(load_path(&dir)).contains("kind.json"));
    assert!(refused(demo(json!([]), |v| v["name"] = json!("other"))).contains("folder's name"));
    assert!(refused(demo(json!([]), |v| v["title"] = json!(""))).contains("title"));
    assert!(refused(demo(json!([]), |v| v["title"] = json!("x".repeat(41)))).contains("title"));
    assert!(refused(demo(json!([]), |v| v["when"] = json!("x".repeat(41)))).contains("when"));
    assert!(refused(demo(json!([]), |v| v["about"] = json!("x".repeat(161)))).contains("about"));
    assert!(refused(demo(json!([]), |v| v["extra"] = json!(1))).contains("extra"));
}

#[cfg(unix)]
#[test]
fn a_symlink_anywhere_in_the_folder_is_refused() {
    let dir = scratch("demo");
    put(
        &dir,
        "kind.json",
        r#"{"format":1,"name":"demo","title":"Demo","sections":[]}"#,
    );
    put(&dir, "fill/run", "x");
    std::os::unix::fs::symlink("/etc/hosts", dir.join("fill/link")).unwrap();
    assert!(refused(load_path(&dir)).contains("symlink"));
    // The folder itself too.
    let outer = scratch("real");
    put(
        &outer,
        "kind.json",
        r#"{"format":1,"name":"demo","title":"Demo","sections":[]}"#,
    );
    let link = outer.parent().unwrap().join("demo");
    std::os::unix::fs::symlink(&outer, &link).unwrap();
    assert!(refused(load_path(&link)).contains("symlink"));
}

#[test]
fn size_and_file_count_limits_are_refusals() {
    let dir = scratch("demo");
    put(
        &dir,
        "kind.json",
        &format!(
            r#"{{"format":1,"name":"demo","title":"Demo","sections":[],"about":"{}"}}"#,
            "x".repeat(70_000)
        ),
    );
    assert!(refused(load_path(&dir)).contains("kind.json"));

    let dir = scratch("demo");
    put(
        &dir,
        "kind.json",
        r#"{"format":1,"name":"demo","title":"Demo","sections":[]}"#,
    );
    put(
        &dir,
        "sample.json",
        &format!("{{\"pad\":\"{}\"}}", "x".repeat(262_144)),
    );
    assert!(refused(load_path(&dir)).contains("sample.json"));

    let dir = scratch("demo");
    put(
        &dir,
        "kind.json",
        r#"{"format":1,"name":"demo","title":"Demo","sections":[]}"#,
    );
    for i in 0..32 {
        put(&dir, &format!("fill/f{i}"), "x");
    }
    assert!(refused(load_path(&dir)).contains("more than 32 files"));
}

#[test]
fn sections_are_checked_field_by_field() {
    assert!(refused(demo(json!([section(json!({"id": "A"}))]), |_| {})).contains("id"));
    assert!(
        refused(demo(
            json!([section(json!({})), section(json!({}))]),
            |_| {}
        ))
        .contains("used twice")
    );
    assert!(refused(demo(json!([section(json!({"title": ""}))]), |_| {})).contains("title"));
    assert!(
        refused(demo(
            json!([section(json!({"title": "\u{1F600} hi"}))]),
            |_| {}
        ))
        .contains("title")
    );
    assert!(
        refused(demo(json!([section(json!({"audience": "all"}))]), |_| {})).contains("audience")
    );
    assert!(
        refused(demo(json!([section(json!({"freshFor": "0h"}))]), |_| {})).contains("freshFor")
    );
    assert!(
        refused(demo(json!([section(json!({"freshFor": "1y"}))]), |_| {})).contains("freshFor")
    );
    assert!(
        refused(demo(
            json!([section(json!({"refresh": {"cron": "every day"}}))]),
            |_| {}
        ))
        .contains("cron")
    );
    assert!(
        refused(demo(
            json!([section(json!({"refresh": {"cron": "99 * * * *"}}))]),
            |_| {}
        ))
        .contains("cron")
    );
    assert!(
        refused(demo(
            json!([section(json!({"refresh": {"daily": true}}))]),
            |_| {}
        ))
        .contains("daily")
    );
    assert!(
        refused(demo(
            json!([section(json!({"empty": "x".repeat(81)}))]),
            |_| {}
        ))
        .contains("empty")
    );
    let ok = demo(
        json!([section(
            json!({"freshFor": "3w", "audience": "shared", "refresh": {"cron": "*/5 * * * *"}})
        )]),
        |_| {},
    )
    .unwrap();
    assert_eq!(ok.sections[0].fresh_for, 3 * 604_800);
}

#[test]
fn the_ask_place_is_refused() {
    assert!(refused(demo(json!([section(json!({"place": "ask"}))]), |_| {})).contains("ask"));
    assert!(refused(demo(json!([section(json!({"place": "board"}))]), |_| {})).contains("place"));
}

#[test]
fn a_host_filler_and_any_filler_but_the_owner_are_refused() {
    assert!(
        refused(demo(
            json!([section(json!({"fill": {"host": "topics"}}))]),
            |_| {}
        ))
        .contains("host")
    );
    assert!(
        refused(demo(
            json!([section(json!({"fill": {"agent": "coder"}}))]),
            |_| {}
        ))
        .contains("@owner")
    );
    assert!(refused(demo(json!([section(json!({"fill": {}}))]), |_| {})).contains("@owner"));
    assert!(
        refused(demo(
            json!([{"id": "a", "title": "A", "place": "page"}]),
            |_| {}
        ))
        .contains("fill")
    );
}

#[test]
fn a_script_must_be_a_regular_executable_file_in_fill() {
    let with = |script: &str| {
        demo(
            json!([section(
                json!({"fill": {"agent": "@owner", "script": script}})
            )]),
            |_| {},
        )
    };
    assert!(refused(with("nope")).contains("not in the folder"));
    assert!(refused(with("../kind.json")).contains("plain file name"));
    assert!(refused(with(".hidden")).contains("plain file name"));
}

#[cfg(unix)]
#[test]
fn a_script_that_is_not_executable_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("demo");
    put(
        &dir,
        "kind.json",
        &json!({"format": 1, "name": "demo", "title": "Demo",
        "sections": [section(json!({"fill": {"agent": "@owner", "script": "go"}}))]})
        .to_string(),
    );
    put(&dir, "fill/go", "#!/bin/sh\n");
    std::fs::set_permissions(dir.join("fill/go"), std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(refused(load_path(&dir)).contains("not executable"));
    std::fs::set_permissions(dir.join("fill/go"), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(load_path(&dir).is_ok());
}

#[test]
fn bad_block_rules_are_refused() {
    let blocks = |b: Value| refused(demo(json!([section(json!({"blocks": b}))]), |_| {}));
    assert!(blocks(json!({"types": ["choice"]})).contains("not a type of this place"));
    assert!(blocks(json!({"types": ["nope"]})).contains("nope"));
    assert!(blocks(json!({"types": []})).contains("types"));
    assert!(blocks(json!({"types": "rows"})).contains("types"));
    assert!(blocks(json!({"max": 0})).contains("max"));
    assert!(blocks(json!({"max": 5})).contains("max"));
    assert!(blocks(json!({"colour": 1})).contains("colour"));
}

#[test]
fn a_bad_narrow_is_refused() {
    let narrow = |n: Value| {
        refused(demo(
            json!([section(
                json!({"blocks": {"types": ["rows", "text"], "narrow": n}})
            )]),
            |_| {},
        ))
    };
    assert!(narrow(json!({"RowsBlock.items": {"max": 13}})).contains("RowsBlock.items"));
    assert!(narrow(json!({"RowsBlock.items": {"max": 0}})).contains("RowsBlock.items"));
    assert!(narrow(json!({"RowsBlock.items": {"min": 1}})).contains("RowsBlock.items"));
    assert!(narrow(json!({"RowsBlock.items": {"max": 3, "min": 1}})).contains("RowsBlock.items"));
    assert!(narrow(json!({"Row.title": {"max": 3}})).contains("can't be narrowed"));
    assert!(narrow(json!({"FactsBlock.items": {"max": 3}})).contains("doesn't take"));
    let ok = demo(
        json!([section(
            json!({"blocks": {"types": ["rows"], "narrow": {"RowsBlock.items": {"max": 3}}}})
        )]),
        |_| {},
    )
    .unwrap();
    assert_eq!(ok.sections[0].narrow["RowsBlock.items"], 3);
}

#[test]
fn a_narrowed_section_holds_a_fill_to_it() {
    let k = demo(
        json!([section(json!({"blocks": {"types": ["rows"], "max": 1, "narrow": {"RowsBlock.items": {"max": 2}}}}))]),
        |_| {},
    )
    .unwrap();
    let s = k.section("a").unwrap();
    let row = |n: usize| json!({"title": format!("t{n}")});
    assert!(
        s.validate(&json!([{"type": "rows", "items": [row(1), row(2)]}]))
            .is_ok()
    );
    assert!(
        s.validate(&json!([{"type": "rows", "items": [row(1), row(2), row(3)]}]))
            .is_err()
    );
    assert!(s.validate(&json!([{"type": "text", "md": "x"}])).is_err());
    assert!(
        s.validate(
            &json!([{"type": "rows", "items": [row(1)]}, {"type": "rows", "items": [row(2)]}])
        )
        .is_err()
    );
}

#[test]
fn at_most_one_glance_and_the_page_sections_fit_a_page() {
    let two = demo(
        json!([
            section(json!({"place": "glance"})),
            section(json!({"id": "b", "place": "glance"}))
        ]),
        |_| {},
    );
    assert!(refused(two).contains("one glance"));
    // 5 sections of 4 blocks are 20, which a page holds; a sixth section tips it over.
    let sections = |n: usize| {
        (0..n)
            .map(|i| section(json!({"id": format!("s{i}")})))
            .collect::<Vec<_>>()
    };
    assert!(demo(json!(sections(5)), |_| {}).is_ok());
    assert!(refused(demo(json!(sections(6)), |_| {})).contains("a page holds 20"));
}

#[test]
fn inputs_are_checked() {
    let with = |i: Value| demo(json!([]), move |v| v["inputs"] = json!([i]));
    let input = |extra: Value| {
        let mut i = json!({"id": "repo", "label": "Repo", "kind": "text", "required": true, "maxChars": 100});
        for (k, v) in extra.as_object().unwrap() {
            i[k] = v.clone();
        }
        i
    };
    assert!(with(input(json!({"pattern": "repo"}))).is_ok());
    assert!(refused(with(input(json!({"pattern": "email"})))).contains("pattern"));
    assert!(refused(with(input(json!({"kind": "file"})))).contains("kind"));
    assert!(refused(with(input(json!({"maxChars": 501})))).contains("maxChars"));
    assert!(refused(with(input(json!({"label": ""})))).contains("label"));
    assert!(
        refused(demo(json!([]), |v| v["inputs"] = json!(["repo"])))
            .contains("an input is an object")
    );
    assert!(
        refused(with(input(
            json!({"default": "not a repo", "pattern": "repo"})
        )))
        .contains("default")
    );
    assert!(
        refused(demo(json!([]), |v| v["inputs"] =
            json!(vec![input(json!({})); 9])))
        .contains("at most 8")
    );
    assert!(
        refused(demo(json!([]), |v| v["inputs"] =
            json!([input(json!({})), input(json!({}))])))
        .contains("used once")
    );
    assert!(
        Pattern::Repo.matches("owner/name")
            && !Pattern::Repo.matches("owner")
            && !Pattern::Repo.matches("a/b/c")
    );
    assert!(!Pattern::Repo.matches("a b/c"));
}

#[test]
fn samples_must_name_sections_and_validate() {
    let kind = |sample: Value| {
        let dir = scratch("demo");
        put(
            &dir,
            "kind.json",
            &json!({"format": 1, "name": "demo", "title": "Demo",
            "sections": [section(json!({"blocks": {"types": ["text"], "max": 1}}))]})
            .to_string(),
        );
        put(&dir, "sample.json", &sample.to_string());
        load_path(&dir)
    };
    assert!(kind(json!({"a": [{"type": "text", "md": "hello"}]})).is_ok());
    assert!(refused(kind(json!({"zzz": []}))).contains("names no section"));
    assert!(
        refused(kind(
            json!({"a": [{"type": "rows", "items": [{"title": "x"}]}]})
        ))
        .contains("a")
    );
    assert!(
        refused(kind(
            json!({"a": [{"type": "text", "md": "x"}, {"type": "text", "md": "y"}]})
        ))
        .contains("at most 1")
    );
    assert!(refused(kind(json!({"a": "not a list"}))).contains("sample.json"));
    assert!(refused(kind(json!([]))).contains("sample.json"));
    assert!(
        refused(kind(
            json!({"a": [{"type": "image", "file": "f1", "alt": "x"}]})
        ))
        .contains("sample.json")
    );
}

/// What `kith kind ...` prints and answers; the verbs read only the kernel folder they are given.
#[test]
fn the_cli_verbs() {
    let run = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = crate::kind_cli::run(&args, &mut out, &mut err);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    };
    let k = kernel();
    let k = k.to_str().unwrap();
    let (code, out, _) = run(&["list", "--kernel", k]);
    assert_eq!(code, 0);
    assert!(out.contains("kith/release\tRelease\t5 sections"), "{out}");
    assert!(out.contains("kith/topics\tTopics\t0 sections"), "{out}");
    let (code, out, _) = run(&["show", "kith/release", "--json", "--kernel", k]);
    assert_eq!(code, 0);
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        v["sections"][2]["blocks"]["narrow"]["RowsBlock.items"]["max"],
        12
    );
    let (code, out, _) = run(&["show", "kith/bug-hunt", "--kernel", k]);
    assert!(
        code == 0 && out.contains("section glance: Bugs [glance]"),
        "{out}"
    );
    let (code, out, _) = run(&["path", "kith/release", "--kernel", k]);
    assert!(
        code == 0 && Path::new(out.trim_end()).ends_with("kinds/release"),
        "{out}"
    );
    let (code, _, err) = run(&["path", "kith/nope", "--kernel", k]);
    assert!(code == 1 && err.contains("no such kind"), "{err}");
    let shipped = dir(&kernel()).join("release");
    let (code, out, _) = run(&["check", shipped.to_str().unwrap(), "--kernel", k]);
    assert!(code == 0 && out.starts_with("ok: kith/release"), "{out}");
    let bad = scratch("demo");
    put(
        &bad,
        "kind.json",
        r#"{"format":1,"name":"other","title":"Demo","sections":[]}"#,
    );
    let (code, _, err) = run(&["check", bad.to_str().unwrap(), "--kernel", k]);
    assert!(code == 1 && err.contains("folder's name"), "{err}");
    assert_eq!(run(&["bogus", "--kernel", k]).0, 2);
    assert_eq!(run(&["list"]).0, 2);
}

#[test]
fn fill_limit_is_32_kib() {
    assert_eq!(FILL_MAX_BYTES, 32 * 1024);
}

/// A3: a kind is read, never run. Nothing that loads or checks one may start a process.
#[test]
fn nothing_in_kinds_or_the_kind_cli_starts_a_process() {
    let sources = [
        include_str!("mod.rs"),
        include_str!("load.rs"),
        include_str!("check.rs"),
        include_str!("section.rs"),
        include_str!("hash.rs"),
        include_str!("../kind_cli.rs"),
    ];
    for (i, src) in sources.iter().enumerate() {
        for needle in ["std::process", "Command::new", "spawn", "exec(", "libc::"] {
            assert!(!src.contains(needle), "source {i} mentions {needle}");
        }
    }
}
