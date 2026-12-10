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
        "feed" => Place::Feed,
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
    for p in [Place::Glance, Place::Page, Place::Ask, Place::Feed] {
        assert_eq!(validate(p, &json!([])).expect("valid"), vec![]);
    }
    assert_eq!(twin_all(&[]), "");
}

fn feed_stack() -> Value {
    json!([
        {"type": "weather", "place": "Hobart", "days": [{"day": "Wed 9", "sky": "sun", "hi": 24, "lo": 15}]},
        {"type": "checklist", "id": "bring", "items": [{"id": "jacket", "label": "Rain jacket"}]},
        {"type": "rows", "items": [{"title": "Fly out", "group": "Wed 9"}]},
        {"type": "message", "from": "Sam", "at": 1, "text": "Check-in is from 3pm."}
    ])
}

#[test]
fn a_feed_takes_a_stack_of_weather_checklist_rows_and_message() {
    let got = validate(Place::Feed, &feed_stack()).expect("valid");
    let types: Vec<_> = got.iter().map(|b| b.body.type_name()).collect();
    assert_eq!(types, ["weather", "checklist", "rows", "message"]);
    assert_eq!(got[0].fallback, "Weather in Hobart:\nWed 9: sunny, 24/15");
    assert_eq!(got[1].fallback, "[ ] Rain jacket");
    assert_eq!(got[3].fallback, "Sam: Check-in is from 3pm.");
}

#[test]
fn a_feed_refuses_an_ask_a_progress_and_a_chart() {
    let choice = json!({"type": "choice", "options": [{"label": "A"}, {"label": "B"}]});
    let form = json!({"type": "form", "fields": [{"id": "a", "label": "A", "kind": "text"}], "submit": "Send"});
    let progress = json!({"type": "progress", "label": "A", "done": 1, "total": 2});
    let chart = json!({"type": "chart", "kind": "bars", "series": [{"points": [{"x": "a", "y": 1}]}], "alt": "A"});
    for block in [choice, form, progress, chart] {
        assert_eq!(
            refused(Place::Feed, &json!([block])),
            vec![(Some(0), "type".to_string(), Code::TypeNotHere)]
        );
    }
}

#[test]
fn a_feed_holds_eight_blocks_and_not_nine() {
    let note = json!({"type": "text", "md": "A note"});
    assert_eq!(
        validate(Place::Feed, &json!(vec![note.clone(); 8]))
            .expect("eight")
            .len(),
        8
    );
    assert_eq!(
        refused(Place::Feed, &json!(vec![note; 9])),
        vec![(None, String::new(), Code::TooManyBlocks)]
    );
}

#[test]
fn the_new_types_stay_out_of_the_other_places() {
    for p in [Place::Glance, Place::Page, Place::Ask] {
        for i in [0, 1, 3] {
            let block = feed_stack()[i].clone();
            assert_eq!(
                refused(p, &json!([block])),
                vec![(Some(0), "type".to_string(), Code::TypeNotHere)],
                "{p:?} {i}"
            );
        }
    }
}

#[test]
fn a_row_group_is_optional_and_short() {
    let long = "x".repeat(25);
    let err = refused(
        Place::Page,
        &json!([{"type": "rows", "items": [{"title": "A", "group": long}]}]),
    );
    assert_eq!(
        err,
        vec![(Some(0), "items[0].group".to_string(), Code::TooLong)]
    );
    assert!(
        validate(
            Place::Page,
            &json!([{"type": "rows", "items": [{"title": "A"}]}])
        )
        .is_ok()
    );
}

#[test]
fn the_words_guard_reaches_the_new_text_fields() {
    let labelled =
        json!([{"type": "checklist", "id": "c", "items": [{"id": "a", "label": "Approve the access"}]}]);
    assert_eq!(
        refused(Place::Feed, &labelled),
        vec![(Some(0), "items[0].label".to_string(), Code::HostCardWords)]
    );
    // A sender is held to the card words only when the message is tapped.
    let from = json!([{"type": "message", "from": "Allow", "at": 1, "text": "Hi",
        "open": {"to": "url", "href": "https://example.com/m"}}]);
    assert_eq!(
        refused(Place::Feed, &from),
        vec![(Some(0), "from".to_string(), Code::HostCardWords)]
    );
}

#[test]
fn names_that_are_card_words_pass_where_nothing_is_tapped() {
    let ok = json!([
        {"type": "weather", "place": "Key West", "days": [{"day": "Wed 9", "sky": "sun", "hi": 29, "lo": 22}]},
        {"type": "message", "from": "Grant", "role": "Trust officer", "at": 1, "text": "Hi"},
        {"type": "checklist", "id": "a", "title": "Passcode cards", "items": [{"id": "x", "label": "Jacket"}]}
    ]);
    assert!(validate(Place::Feed, &ok).is_ok());
    // The look-alike check still holds on a name.
    let spoof = json!([{"type": "message", "from": "\u{410}llow", "at": 1, "text": "Hi"}]);
    assert_eq!(
        refused(Place::Feed, &spoof),
        vec![(Some(0), "from".to_string(), Code::BadChars)]
    );
}

#[test]
fn a_feed_checklist_names_its_own_id() {
    let bare = json!([{"type": "checklist", "items": [{"id": "a", "label": "Jacket"}]}]);
    assert_eq!(
        refused(Place::Feed, &bare),
        vec![(Some(0), "id".to_string(), Code::Missing)]
    );
}

#[test]
fn a_message_may_quote_the_persons_line_and_a_row_may_carry_a_time() {
    let reply = json!([{"type": "message", "from": "Sam", "at": 2, "text": "Hi",
        "yours": {"text": "Early check-in?", "at": 1}}]);
    let got = validate(Place::Feed, &reply).expect("valid");
    assert_eq!(got[0].fallback, "You: Early check-in?\nSam: Hi");
    let rows = json!([{"type": "rows", "items": [
        {"title": "Fly out", "group": "Wed 9", "at": 9_007_199_254_740_991_i64},
        {"title": "Hire car", "group": "Wed 9"},
        {"title": "Check-in", "group": "Thu 10"}]}]);
    let got = validate(Place::Page, &rows).expect("valid");
    assert_eq!(
        got[0].fallback,
        "Wed 9:\n1. Fly out\n2. Hire car\nThu 10:\n3. Check-in"
    );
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

fn option_refused(label: &str) -> bool {
    validate(
        Place::Ask,
        &json!([{"type": "choice", "options": [{"label": "Fine"}, {"label": label}]}]),
    )
    .is_err()
}

#[test]
fn look_alike_spellings_of_a_card_word_are_refused() {
    for bad in [
        "\u{43a}\u{435}\u{443}",                         // Cyrillic "key"
        "\u{430}\u{4cf}\u{4cf}\u{43e}\u{51d}", // Cyrillic "allow" with a palochka and a we
        "\u{1D400}\u{1D425}\u{1D425}\u{1D428}\u{1D430}", // mathematical bold
        "\u{24D0}\u{24DB}\u{24DB}\u{24DE}\u{24E6}", // circled
        "\u{1D00}\u{29F}\u{29F}\u{1D0F}\u{1D21}", // small caps
        "Al\u{034F}low",
        "Al\u{2062}low",
        "S\u{130}GN \u{130}N",
        "AIIow",
        "t0ken",
        "Al\u{3164}low",
        "Al\u{E0041}low",
    ] {
        assert!(option_refused(bad), "{bad:?}");
    }
}

#[test]
fn inflected_card_words_are_refused_and_other_words_are_not() {
    for bad in [
        "Keys",
        "API keys",
        "Passwords",
        "Tokens",
        "Allowing",
        "Granted",
        "Permissions",
        "Approves",
        "Denied",
        "Denies",
        "Approving",
    ] {
        assert!(option_refused(bad), "{bad}");
    }
    for fine in ["monkey", "Keyboard", "pine", "Keep it", "Pick two"] {
        assert!(!option_refused(fine), "{fine}");
    }
}

#[test]
fn a_secret_in_a_camel_case_id_is_found() {
    for id in ["apiKey", "accessToken", "passwd"] {
        let sent = json!([{"type": "form", "submit": "Send", "fields": [{"id": id, "label": "Name", "kind": "text"}]}]);
        assert_eq!(refused(Place::Ask, &sent)[0].2, Code::SecretField, "{id}");
    }
}

#[test]
fn mixed_scripts_are_only_judged_in_tappable_text() {
    let sent = json!([{"type": "metric", "items": [{"label": "50\u{3bc}s", "value": "1", "unit": "\u{394}t"}]}]);
    assert!(validate(Place::Page, &sent).is_ok());
}

#[test]
fn a_lone_star_is_not_emphasis() {
    let got = validate(
        Place::Page,
        &json!([{"type": "text", "md": "5 * 3 = 15, **ok** and 2 * 3 * 4"}]),
    )
    .expect("valid");
    assert_eq!(got[0].fallback, "5 * 3 = 15, ok and 2 * 3 * 4");
}

#[test]
fn oversize_input_is_cut_short() {
    let items = vec![json!({"title": "x"}); 5000];
    let err =
        validate(Place::Page, &json!([{"type": "rows", "items": items}])).expect_err("too many");
    assert_eq!(err.len(), 1);
    // A flood of bad rows reports a bounded number of them.
    let bad = vec![json!({"title": "x".repeat(500)}); 12];
    let many: Vec<Value> = (0..4)
        .map(|i| json!({"type": "rows", "id": format!("r{i}"), "items": bad}))
        .collect();
    assert!(
        validate(Place::Page, &Value::Array(many))
            .expect_err("refused")
            .len()
            <= 50
    );
}

/// Every string and number of every fixture, swapped for something hostile: the answer is Ok or Err, never a panic.
fn leaves(v: &Value, path: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                path.push(k.clone());
                leaves(x, path, out);
                path.pop();
            }
        }
        Value::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                path.push(i.to_string());
                leaves(x, path, out);
                path.pop();
            }
        }
        Value::String(_) | Value::Number(_) => out.push(path.clone()),
        _ => {}
    }
}

fn set(v: &mut Value, path: &[String], to: Value) {
    let Some((head, rest)) = path.split_first() else {
        *v = to;
        return;
    };
    let next = match v {
        Value::Object(m) => m.get_mut(head),
        Value::Array(a) => head.parse::<usize>().ok().and_then(|i| a.get_mut(i)),
        _ => None,
    };
    if let Some(next) = next {
        set(next, rest, to);
    }
}

#[test]
fn hostile_values_never_panic() {
    let strings = [
        String::new(),
        "\u{0}".into(),
        "x".repeat(10_000),
        "\u{1F600}".repeat(2000),
        "\u{1F600}".repeat(81),
        "\u{202E}\u{0307}\u{200B}".into(),
        "https://".into(),
        "-".into(),
    ];
    let numbers = [
        json!(i64::MIN),
        json!(i64::MAX),
        json!(0),
        json!(-1),
        json!(1.5),
        json!(u64::MAX),
    ];
    for (name, file) in json_files("fixtures") {
        let p = place(file["place"].as_str().expect("place"));
        let body = as_sent(&file["body"]);
        let mut all = Vec::new();
        leaves(&body, &mut Vec::new(), &mut all);
        assert!(!all.is_empty(), "{name}");
        for path in &all {
            for to in strings
                .iter()
                .map(|s| json!(s))
                .chain(numbers.iter().cloned())
            {
                let mut mutated = body.clone();
                set(&mut mutated, path, to);
                let _ = validate(p, &mutated);
            }
        }
    }
}

#[test]
fn capital_look_alikes_are_found_and_real_words_are_not() {
    for bad in [
        "\u{39A}\u{395}\u{3A5}",
        "\u{3A4}\u{39F}\u{39A}\u{395}\u{39D}",
    ] {
        assert!(option_refused(bad), "{bad:?}");
    }
    for label in ["\u{3A1}\u{399}\u{39D}", "\u{41E}\u{422}\u{420}"] {
        let sent = json!([{"type": "form", "submit": "Send", "fields": [{"id": "f", "label": label, "kind": "text"}]}]);
        assert_eq!(
            refused(Place::Ask, &sent)[0].2,
            Code::SecretField,
            "{label:?}"
        );
    }
    for fine in [
        "\u{39A}\u{391}\u{39B}\u{397}\u{39C}\u{395}\u{3A1}\u{391}",
        "\u{41F}\u{440}\u{438}\u{432}\u{435}\u{442}",
    ] {
        assert!(!option_refused(fine), "{fine:?}");
    }
}
