//! The validator against the contract's fixtures: every good fixture comes back as it was written (twin included),
//! every refused fixture is refused for the reasons it names, and the rules that hold for any input hold.

use std::fs;
use std::path::{Path, PathBuf};

use kith_blocks::{Block, Code, Place, Rules, files, twin, twin_all, validate, validate_with};
use serde_json::{Value, json};

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../serve/contract/blocks")
}

fn json_files(sub: &str) -> Vec<(String, Value)> {
    let folder = dir().join(sub);
    let mut names: Vec<String> = fs::read_dir(&folder)
        .unwrap_or_else(|e| panic!("{}: {e}", folder.display()))
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| Path::new(n).extension().is_some_and(|e| e == "json"))
        .collect();
    names.sort();
    assert!(!names.is_empty(), "{sub}: nothing there");
    names
        .into_iter()
        .map(|n| {
            let v =
                serde_json::from_slice(&fs::read(folder.join(&n)).expect("read")).expect("json");
            (n, v)
        })
        .collect()
}

fn place(word: &str) -> Place {
    match word {
        "glance" => Place::Glance,
        "page" => Place::Page,
        "ask" => Place::Ask,
        other => panic!("place {other}"),
    }
}

const HOST_ONLY: [&str; 4] = ["agent", "topic", "updated", "answered"];

/// What an agent would have sent for a stored block: the host's fields and the fallback taken out.
fn as_sent(body: &Value) -> Value {
    let mut body = body.clone();
    for block in body.as_array_mut().expect("a body list") {
        let map = block.as_object_mut().expect("a block");
        map.remove("fallback");
        for key in HOST_ONLY {
            map.remove(key);
        }
    }
    body
}

fn as_stored(body: &Value) -> Value {
    let mut body = body.clone();
    for block in body.as_array_mut().expect("a body list") {
        let map = block.as_object_mut().expect("a block");
        for key in HOST_ONLY {
            map.remove(key);
        }
    }
    body
}

fn out(blocks: &[Block]) -> Value {
    Value::Array(blocks.iter().map(Block::to_value).collect())
}

fn refused(place: Place, input: &Value) -> Vec<(Option<usize>, String, Code)> {
    validate(place, input)
        .expect_err("refused")
        .into_iter()
        .map(|r| (r.index, r.path, r.code))
        .collect()
}

#[test]
fn every_fixture_comes_back_as_written() {
    // The host's own fields (agent, topic, updated, answered) are the host's to write, so a fixture that has them is
    // compared without them; the fallback is compared whole, and so is the twin of the list.
    for (name, file) in json_files("fixtures") {
        let p = place(file["place"].as_str().expect("place"));
        let body = &file["body"];
        let got = validate(p, &as_sent(body)).unwrap_or_else(|e| panic!("{name}: {e:#?}"));
        assert_eq!(out(&got), as_stored(body), "{name}");
        assert_eq!(
            twin_all(&got),
            file["twin"].as_str().expect("twin"),
            "{name}"
        );
        for (block, raw) in got.iter().zip(body.as_array().expect("list")) {
            assert_eq!(
                block.fallback,
                raw["fallback"].as_str().expect("fallback"),
                "{name}"
            );
            assert_eq!(twin(block), block.fallback, "{name}");
        }
    }
}

#[test]
fn a_fixture_with_the_hosts_fields_is_refused_as_input() {
    for (name, file) in json_files("fixtures") {
        let body = &file["body"];
        let has_host = body
            .as_array()
            .expect("list")
            .iter()
            .any(|b| HOST_ONLY.iter().any(|k| b.get(k).is_some()));
        if !has_host {
            continue;
        }
        let err = validate(place(file["place"].as_str().expect("place")), body).expect_err(&name);
        assert!(
            err.iter().all(|r| r.code == Code::HostField),
            "{name}: {err:#?}"
        );
        assert!(!err.is_empty(), "{name}");
    }
}

#[test]
fn every_refused_fixture_is_refused_for_the_reasons_it_names() {
    let mut codes = std::collections::BTreeSet::new();
    let mut bad = Vec::new();
    for (name, file) in json_files("refused") {
        let want: Vec<(Option<usize>, String, String)> = file["refusals"]
            .as_array()
            .expect("refusals")
            .iter()
            .map(|r| {
                (
                    r["index"]
                        .as_u64()
                        .map(|i| usize::try_from(i).expect("index")),
                    r["path"].as_str().expect("path").to_string(),
                    r["code"].as_str().expect("code").to_string(),
                )
            })
            .collect();
        let got: Vec<_> = match validate(
            place(file["place"].as_str().expect("place")),
            &file["input"],
        ) {
            Ok(_) => vec![],
            Err(e) => e
                .into_iter()
                .map(|r| (r.index, r.path, r.code.as_str().to_string()))
                .collect(),
        };
        codes.extend(want.iter().map(|w| w.2.clone()));
        if got != want {
            bad.push(format!("{name}\n  want {want:?}\n  got  {got:?}"));
        }
    }
    assert!(
        bad.is_empty(),
        "{} refused fixtures differ:\n{}",
        bad.len(),
        bad.join("\n")
    );
    // One fixture at least for every reason a block can be refused.
    for code in [
        Code::NotList,
        Code::TooManyBlocks,
        Code::TypeNotHere,
        Code::UnknownType,
        Code::UnknownField,
        Code::HostField,
        Code::Missing,
        Code::WrongType,
        Code::TooShort,
        Code::TooLong,
        Code::TooFew,
        Code::TooMany,
        Code::BadEnum,
        Code::BadId,
        Code::DuplicateId,
        Code::LeadPayload,
        Code::RemoteImage,
        Code::BadFile,
        Code::BadHref,
        Code::BadRef,
        Code::HostCardWords,
        Code::SecretField,
        Code::BadChars,
        Code::Markup,
        Code::ToneWithoutWord,
        Code::BadNumber,
    ] {
        assert!(
            codes.contains(code.as_str()),
            "no refused fixture for {code:?}"
        );
    }
}

#[test]
fn an_empty_list_is_valid_and_gives_no_blocks() {
    for p in [Place::Glance, Place::Page, Place::Ask] {
        assert_eq!(validate(p, &json!([])).expect("valid"), vec![]);
    }
    assert_eq!(twin_all(&[]), "");
}

#[test]
fn an_unknown_place_takes_nothing() {
    assert_eq!(
        refused(Place::Unknown, &json!([])),
        vec![(None, "place".to_string(), Code::BadEnum)]
    );
}

#[test]
fn the_fallback_an_agent_sends_is_ignored_and_a_missing_id_is_filled() {
    let sent = json!([
        {"type": "text", "md": "  one  ", "fallback": "something else"},
        {"type": "text", "id": "keep", "md": "two"},
        {"type": "text", "md": "three", "fallback": 5},
    ]);
    let got = validate_with(&Rules::for_place(Place::Page), &sent);
    // Four blocks at most in a page: three here.
    let got = got.expect("valid");
    assert_eq!(
        got.iter()
            .map(|b| (b.id.as_str(), b.fallback.as_str()))
            .collect::<Vec<_>>(),
        vec![("b0", "one"), ("keep", "two"), ("b2", "three")]
    );
}

#[test]
fn missing_option_ids_are_o1_to_o4() {
    let sent = json!([{"type": "choice", "options": [{"label": "A"}, {"id": "mine", "label": "B"}, {"label": "C"}, {"label": "D"}]}]);
    let got = validate(Place::Ask, &sent).expect("valid");
    let ids: Vec<&str> = match &got[0].body {
        kith_blocks::Body::Choice(c) => c.options.iter().map(|o| o.id.as_str()).collect(),
        other => panic!("{other:?}"),
    };
    assert_eq!(ids, ["o1", "mine", "o3", "o4"]);
    assert_eq!(
        got[0].fallback,
        "Pick one:\n1. A\n2. B\n3. C\n4. D\nReply 1, 2, 3 or 4."
    );
}

#[test]
fn validating_the_output_again_changes_nothing() {
    let mut all = Vec::new();
    for (name, file) in json_files("fixtures") {
        let p = place(file["place"].as_str().expect("place"));
        let first = validate(p, &as_sent(&file["body"])).expect(&name);
        all.push((p, first));
    }
    // Also an input that needed fixing: ids, trimming, an empty optional string.
    all.push((
        Place::Ask,
        validate(
            Place::Ask,
            &json!([{"type": "choice", "ask": "  Pick  ", "options": [{"label": " A "}, {"label": "B", "line": ""}]}]),
        )
        .expect("valid"),
    ));
    for (p, first) in all {
        let again = as_sent(&out(&first));
        let second = validate(p, &again).expect("valid again");
        assert_eq!(out(&second), out(&first));
    }
}

#[test]
fn a_kind_may_narrow_a_place_and_never_widen_it() {
    let two = json!([{"type": "metric", "items": [{"label": "A", "value": "1"}, {"label": "B", "value": "2"}]}]);
    let mut rules = Rules::for_place(Place::Page);
    assert!(validate_with(&rules, &two).is_ok());
    rules.narrow.push((
        "MetricBlock.items",
        kith_blocks::Limit {
            min: None,
            max: Some(1),
        },
    ));
    assert_eq!(
        validate_with(&rules, &two).expect_err("narrowed")[0].code,
        Code::TooMany
    );
    // Wider than the contract's own three: no effect.
    let four = json!([{"type": "metric", "items": vec![json!({"label": "A", "value": "1"}); 4]}]);
    let mut rules = Rules::for_place(Place::Page);
    rules.narrow.push((
        "MetricBlock.items",
        kith_blocks::Limit {
            min: None,
            max: Some(9),
        },
    ));
    assert_eq!(
        validate_with(&rules, &four).expect_err("not widened")[0].code,
        Code::TooMany
    );
    // Types too: only those of the place.
    let rules = Rules {
        place: Place::Page,
        types: Some(vec!["text", "choice"]),
        narrow: vec![],
    };
    let both = json!([{"type": "text", "md": "x"}, {"type": "choice", "options": [{"label": "A"}, {"label": "B"}]}, {"type": "rows", "items": [{"title": "t"}]}]);
    let err = validate_with(&rules, &both).expect_err("types");
    assert_eq!(
        err.iter().map(|r| (r.index, r.code)).collect::<Vec<_>>(),
        vec![(Some(1), Code::TypeNotHere), (Some(2), Code::TypeNotHere)]
    );
}

#[test]
fn refusals_come_in_block_order() {
    let sent = json!([{"type": "text", "md": "# a"}, {"type": "text", "md": "ok"}, {"type": "rows", "items": []}]);
    assert_eq!(
        refused(Place::Page, &sent),
        vec![
            (Some(0), "md".to_string(), Code::Markup),
            (Some(2), "items".to_string(), Code::TooFew),
        ]
    );
}

#[test]
fn a_twin_is_capped_with_an_ellipsis() {
    // A chart's twin is its alt, which the contract caps below the fallback's own limit; a long list of rows is the
    // way past it.
    let items: Vec<Value> = (0..12)
        .map(|i| json!({"title": format!("{i} {}", "x".repeat(70)), "trail": "t".repeat(20)}))
        .collect();
    let got = validate(Place::Page, &json!([{"type": "rows", "items": items}])).expect("valid");
    assert!(got[0].fallback.chars().count() <= kith_blocks::FALLBACK_MAX_CHARS);
    assert!(got[0].fallback.ends_with("(7 more)"), "{}", got[0].fallback);
    let long = "w ".repeat(600);
    let text = validate(Place::Page, &json!([{"type": "text", "md": long}])).expect("valid");
    assert_eq!(
        text[0].fallback.chars().count(),
        kith_blocks::FALLBACK_MAX_CHARS
    );
    assert!(text[0].fallback.ends_with('…'));
}

#[test]
fn text_twins_drop_the_emphasis_and_keep_the_bullets() {
    let got = validate(
        Place::Page,
        &json!([{"type": "text", "md": "**Done** and *dusted* `ok`\n\n\n\n- one\n- two"}]),
    )
    .expect("valid");
    assert_eq!(got[0].fallback, "Done and dusted ok\n\n- one\n- two");
}

#[test]
fn files_lists_what_the_blocks_draw() {
    let sent = json!([
        {"type": "image", "file": "img_abc_0001", "alt": "a"},
        {"type": "rows", "items": [{"title": "t", "lead": {"kind": "thumb", "file": "thumb_00001"}}, {"title": "u"}]},
        {"type": "link", "to": "topic", "ref": "t", "label": "L", "thumb": "link_thumb_1"},
    ]);
    let got = validate(Place::Page, &sent).expect("valid");
    assert_eq!(files(&got), ["img_abc_0001", "thumb_00001", "link_thumb_1"]);
}
