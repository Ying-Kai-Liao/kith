//! The blocks contract (serve/contract/blocks/contract.json) as this crate reads it: the generated file is the
//! contract's, and every fixture decodes: a known block to its variant, a newer host's to what the contract says.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use kith_blocks::{Block, Body, CONTRACT_SHA256, ChartKind, LeadKind, LinkTo, Ratio, Tone};
use serde_json::Value;
use sha2::{Digest, Sha256};

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../serve/contract/blocks")
}

/// Each fixture of a folder: its name and the blocks of its body, as JSON.
fn fixtures(sub: &str) -> Vec<(String, Vec<Value>)> {
    let folder = dir().join("fixtures").join(sub);
    let mut names: Vec<_> = fs::read_dir(&folder)
        .unwrap_or_else(|e| panic!("{}: {e}", folder.display()))
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| Path::new(n).extension().is_some_and(|e| e == "json"))
        .collect();
    names.sort();
    assert!(!names.is_empty(), "{sub}: no fixtures");
    names
        .into_iter()
        .map(|n| {
            let file: Value =
                serde_json::from_slice(&fs::read(folder.join(&n)).expect("read")).expect("json");
            let body = file["body"].as_array().expect("a body list").clone();
            (format!("{sub}{n}"), body)
        })
        .collect()
}

fn one(sub: &str, name: &str) -> Block {
    let all = fixtures(sub);
    let (_, body) = all
        .iter()
        .find(|(n, _)| n == &format!("{sub}{name}.json"))
        .expect(name);
    Block::from_value(body[0].clone())
}

#[test]
fn the_generated_file_is_made_from_the_contract_as_it_is_now() {
    // Else: node serve/contract/gen.mjs
    let sum = Sha256::digest(fs::read(dir().join("contract.json")).expect("contract.json"));
    let mut hex = String::new();
    for b in sum {
        write!(hex, "{b:02x}").expect("write to a string");
    }
    assert_eq!(hex, CONTRACT_SHA256);
}

#[test]
fn a_known_block_reads_as_its_variant_and_writes_back_as_it_came() {
    for (name, body) in fixtures("") {
        for raw in body {
            let block = Block::from_value(raw.clone());
            assert_eq!(block.body.type_name(), raw["type"], "{name}");
            assert!(!matches!(block.body, Body::Unknown { .. }), "{name}");
            assert_eq!(block.to_value(), raw, "{name}");
            assert_eq!(
                serde_json::to_value(&block).expect("to_value"),
                raw,
                "{name}"
            );
        }
    }
}

#[test]
fn an_older_hosts_minimal_blocks_read() {
    for (name, body) in fixtures("compat/") {
        for raw in body {
            let block = Block::from_value(raw.clone());
            assert_eq!(block.body.type_name(), raw["type"], "{name}");
            assert_eq!(block.fallback, raw["fallback"], "{name}");
            assert_eq!(block.updated, None, "{name}: left out reads as none");
        }
    }
}

#[test]
fn a_newer_hosts_blocks_degrade_and_never_fail() {
    for (name, body) in fixtures("unknown/") {
        for raw in body {
            let block: Block =
                serde_json::from_value(raw.clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(
                block.fallback, raw["fallback"],
                "{name}: a block keeps its fallback"
            );
            if matches!(block.body, Body::Unknown { .. }) {
                assert_eq!(
                    block.to_value(),
                    raw,
                    "{name}: an unknown block is written back as it came"
                );
            }
        }
    }
    // A type this version doesn't know, a body that doesn't read and an unknown chart or field kind all draw the fallback.
    for name in [
        "type-new",
        "chart-kind-new",
        "field-kind-new",
        "variant-broken",
    ] {
        let block = one("unknown/", name);
        assert!(matches!(block.body, Body::Unknown { .. }), "{name}");
        assert!(!block.fallback.is_empty(), "{name}");
    }
    // Any other word this version doesn't know is read as the contract says, and the block stays what it is.
    let Body::Facts(facts) = one("unknown/", "tone-new").body else {
        panic!("tone-new is facts")
    };
    assert_eq!(facts.items[0].tone, Some(Tone::Neutral));
    let Body::Rows(rows) = one("unknown/", "lead-kind-new").body else {
        panic!("lead-kind-new is rows")
    };
    assert_eq!(
        rows.items[0].lead.as_ref().map(|l| l.kind),
        Some(LeadKind::NoLead)
    );
    let Body::Rows(rows) = one("unknown/", "icon-new").body else {
        panic!("icon-new is rows")
    };
    assert_eq!(
        rows.items[0].lead.as_ref().and_then(|l| l.icon),
        Some(kith_blocks::Icon::Unknown)
    );
    let Body::Image(image) = one("unknown/", "ratio-new").body else {
        panic!("ratio-new is an image")
    };
    assert_eq!(image.ratio, Some(Ratio::Wide));
    let Body::Link(link) = one("unknown/", "link-to-new").body else {
        panic!("link-to-new is a link")
    };
    assert_eq!(link.to, LinkTo::Unknown);
    let Body::Rows(rows) = one("unknown/", "field-new").body else {
        panic!("field-new is rows")
    };
    assert_eq!(
        rows.items.len(),
        1,
        "fields this version doesn't know are ignored"
    );
    // The chart kind is still readable as a word on a chart this version could draw.
    assert_eq!(ChartKind::default(), ChartKind::Unknown);
}

#[test]
fn one_bad_block_in_a_list_spoils_nothing_else() {
    let (_, body) = fixtures("unknown/")
        .into_iter()
        .find(|(n, _)| n == "unknown/variant-broken.json")
        .expect("fixture");
    let blocks: Vec<Block> = serde_json::from_value(Value::Array(body)).expect("a list of blocks");
    assert_eq!(blocks.len(), 2);
    assert!(matches!(blocks[0].body, Body::Unknown { .. }));
    assert!(matches!(blocks[1].body, Body::Text(_)));
}

#[test]
fn the_places_say_what_the_contract_does() {
    let page = kith_blocks::place_rules(kith_blocks::Place::Page).expect("page");
    assert_eq!(
        (page.max_blocks, page.per_page, page.shown),
        (4, Some(20), &[("rows", 6)][..])
    );
    assert!(kith_blocks::place_rules(kith_blocks::Place::Unknown).is_none());
    assert_eq!(kith_blocks::ROWS_BLOCK_ITEMS_MAX, 12);
}
