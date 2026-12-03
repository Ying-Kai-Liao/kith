//! The checks of a kind folder (design 1): `kind.json`, then the rules over the whole kind, then `sample.json`.
//! Run by `kith kind check <path>` and at every load.

use std::collections::BTreeSet;
use std::path::Path;

use kith_blocks::{Place, files, place_rules, words};
use serde_json::{Map, Value};

use super::load::Folder;
use super::{Error, Input, Kind, Pattern, section};

const FORMAT: u64 = 1;

/// `^[a-z][a-z0-9-]{0,31}$`: a kind, a section and an input id.
pub fn name_ok(s: &str) -> bool {
    let mut it = s.bytes();
    s.len() <= 32
        && it.next().is_some_and(|b| b.is_ascii_lowercase())
        && it.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn clean(s: &str, min: usize, max: usize) -> bool {
    let n = s.chars().count();
    (min..=max).contains(&n)
        && s == s.trim()
        && !s
            .chars()
            .any(|c| words::control(c, false) || words::refused_char(c))
}

/// A block title's rules (kith-blocks `Str::label`): words first, no control or bidi characters.
pub fn label_ok(s: &str, min: usize, max: usize) -> bool {
    clean(s, min, max) && !words::starts_with_emoji(s)
}

/// Text with no control or bidi characters.
pub fn plain_ok(s: &str, max: usize) -> bool {
    clean(s, 1, max)
}

pub fn unknown_keys(m: &Map<String, Value>, known: &[&str], at: &str, errs: &mut Vec<String>) {
    for k in m.keys().filter(|k| !known.contains(&k.as_str())) {
        let at = at.trim_end_matches(": ");
        errs.push(format!("{at}: no such field {k}"));
    }
}

/// The kind in `folder`, named `name` by its folder; every problem at once.
pub fn check(folder: &Folder, name: &str, dir: &Path) -> Result<Kind, Error> {
    let raw = folder.get("kind.json").unwrap_or_default();
    let v: Value =
        serde_json::from_slice(raw).map_err(|e| Error::Refused(vec![format!("kind.json: {e}")]))?;
    let Some(m) = v.as_object() else {
        return Err(Error::Refused(vec!["kind.json is an object".into()]));
    };
    match m.get("format").and_then(Value::as_u64) {
        Some(FORMAT) => {}
        Some(n) if n > FORMAT => return Err(Error::Newer(n)),
        _ => return Err(Error::Refused(vec!["format is 1".into()])),
    }
    let mut errs = Vec::new();
    unknown_keys(
        m,
        &[
            "format", "name", "title", "when", "about", "inputs", "sections",
        ],
        "kind.json",
        &mut errs,
    );
    if !name_ok(name) {
        errs.push(format!("{name:?} is not a kind name"));
    } else if m.get("name").and_then(Value::as_str) != Some(name) {
        errs.push(format!("name is the folder's name ({name})"));
    }
    let title = m.get("title").and_then(Value::as_str).unwrap_or("");
    if !label_ok(title, 1, 40) {
        errs.push("title is 1-40 characters of words".into());
    }
    let when = optional(m.get("when"), "when", 40, &mut errs);
    let about = optional(m.get("about"), "about", 160, &mut errs);
    let inputs = inputs(m.get("inputs"), &mut errs);
    let sections = sections(m.get("sections"), folder, &mut errs);
    let kind = Kind {
        name: name.to_owned(),
        title: title.to_owned(),
        when,
        about,
        inputs,
        sections,
        hash: super::hash::kind_hash(&folder.files),
        dir: dir.to_path_buf(),
        flow: folder.get("flow.md").is_some(),
    };
    if errs.is_empty() {
        whole(&kind, &mut errs);
        samples(&kind, folder, &mut errs);
    }
    if errs.is_empty() {
        Ok(kind)
    } else {
        Err(Error::Refused(errs))
    }
}

fn optional(v: Option<&Value>, key: &str, max: usize, errs: &mut Vec<String>) -> Option<String> {
    match v {
        None => None,
        Some(Value::String(s)) if plain_ok(s, max) => Some(s.clone()),
        Some(_) => {
            errs.push(format!("{key} is text of at most {max} characters"));
            None
        }
    }
}

fn inputs(v: Option<&Value>, errs: &mut Vec<String>) -> Vec<Input> {
    let Some(v) = v else { return Vec::new() };
    let Some(list) = v.as_array().filter(|l| l.len() <= 8) else {
        errs.push("inputs is a list of at most 8".into());
        return Vec::new();
    };
    let mut seen = BTreeSet::new();
    list.iter()
        .filter_map(|i| input(i, &mut seen, errs))
        .collect()
}

fn input(v: &Value, seen: &mut BTreeSet<String>, errs: &mut Vec<String>) -> Option<Input> {
    let Some(m) = v.as_object() else {
        errs.push("an input is an object".into());
        return None;
    };
    let id = m.get("id").and_then(Value::as_str).unwrap_or("");
    let at = format!("input {id}");
    let before = errs.len();
    unknown_keys(
        m,
        &[
            "id", "label", "kind", "required", "maxChars", "pattern", "default",
        ],
        &at,
        errs,
    );
    if !name_ok(id) || !seen.insert(id.to_owned()) {
        errs.push(format!("{at}: the id is a-z, 0-9 and -, and used once"));
    }
    let label = m.get("label").and_then(Value::as_str).unwrap_or("");
    if !label_ok(label, 1, 40) {
        errs.push(format!("{at}: label is 1-40 characters of words"));
    }
    if m.get("kind").and_then(Value::as_str) != Some("text") {
        errs.push(format!("{at}: kind is text"));
    }
    let required = match m.get("required") {
        None => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => {
            errs.push(format!("{at}: required is true or false"));
            false
        }
    };
    let max_chars = m
        .get("maxChars")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok());
    let max_chars = max_chars
        .filter(|n| (1..=500).contains(n))
        .unwrap_or_else(|| {
            errs.push(format!("{at}: maxChars is 1 to 500"));
            0
        });
    let pattern = match m.get("pattern").map(Value::as_str) {
        None => None,
        Some(Some("repo")) => Some(Pattern::Repo),
        Some(_) => {
            errs.push(format!("{at}: pattern is one of: repo"));
            None
        }
    };
    let default = match m.get("default") {
        None => None,
        Some(Value::String(s))
            if plain_ok(s, max_chars) && pattern.is_none_or(|p| p.matches(s)) =>
        {
            Some(s.clone())
        }
        Some(_) => {
            errs.push(format!(
                "{at}: default is text within maxChars and the pattern"
            ));
            None
        }
    };
    (errs.len() == before).then(|| Input {
        id: id.to_owned(),
        label: label.to_owned(),
        required,
        max_chars,
        pattern,
        default,
    })
}

fn sections(v: Option<&Value>, folder: &Folder, errs: &mut Vec<String>) -> Vec<super::Section> {
    let Some(list) = v.and_then(Value::as_array) else {
        errs.push("sections is a list".into());
        return Vec::new();
    };
    let mut seen = BTreeSet::new();
    list.iter()
        .filter_map(|s| section::parse(s, folder, &mut seen, errs))
        .collect()
}

/// The rules over the sections together.
fn whole(kind: &Kind, errs: &mut Vec<String>) {
    if kind
        .sections
        .iter()
        .filter(|s| s.place == Place::Glance)
        .count()
        > 1
    {
        errs.push("at most one glance section".into());
    }
    let per_page = place_rules(Place::Page)
        .and_then(|p| p.per_page)
        .unwrap_or(0);
    let sum: usize = kind
        .sections
        .iter()
        .filter(|s| s.place == Place::Page)
        .map(|s| s.max)
        .sum();
    if sum > per_page {
        errs.push(format!(
            "the page sections take up to {sum} blocks; a page holds {per_page}"
        ));
    }
}

/// `sample.json` is `{"<section>": [blocks]}`: each must pass its section's rules and name no file.
fn samples(kind: &Kind, folder: &Folder, errs: &mut Vec<String>) {
    let Some(raw) = folder.get("sample.json") else {
        return;
    };
    let Some(m) = serde_json::from_slice::<Value>(raw)
        .ok()
        .and_then(|v| v.as_object().cloned())
    else {
        errs.push("sample.json is an object of block lists".into());
        return;
    };
    for (id, blocks) in &m {
        let Some(section) = kind.section(id) else {
            errs.push(format!("sample.json: {id} names no section"));
            continue;
        };
        match section.validate(blocks) {
            Err(refusals) => {
                for r in refusals {
                    errs.push(format!(
                        "sample.json {id}: {} {}: {}",
                        r.index.map_or(String::new(), |i| format!("[{i}]")),
                        r.path,
                        r.message
                    ));
                }
            }
            Ok(blocks) if !files(&blocks).is_empty() => {
                errs.push(format!("sample.json {id}: a fill names no files"));
            }
            Ok(_) => {}
        }
    }
}
