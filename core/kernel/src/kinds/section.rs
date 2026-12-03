//! One section of `kind.json` (design 1, "Each section's fields"). Every problem is a line; nothing panics.

use std::collections::{BTreeMap, BTreeSet};

use kith_blocks::{
    FACTS_BLOCK_ITEMS_MAX, METRIC_BLOCK_ITEMS_MAX, Place, ROWS_BLOCK_ITEMS_MAX, place_rules,
};
use serde_json::{Map, Value};

use super::check::{label_ok, name_ok, plain_ok, unknown_keys};
use super::load::Folder;
use super::{Audience, Refresh, Section};
use crate::schedule::CronSpec;

/// The limits a section may narrow, with the type each belongs to and that type's own maximum. Static, so a name in
/// `kind.json` maps onto one of these and never into a leaked string.
const NARROWABLE: [(&str, &str, usize); 3] = [
    ("RowsBlock.items", "rows", ROWS_BLOCK_ITEMS_MAX),
    ("FactsBlock.items", "facts", FACTS_BLOCK_ITEMS_MAX),
    ("MetricBlock.items", "metric", METRIC_BLOCK_ITEMS_MAX),
];

const DEFAULT_FRESH_FOR: u64 = 24 * 60 * 60;

pub fn parse(
    v: &Value,
    folder: &Folder,
    seen: &mut BTreeSet<String>,
    errs: &mut Vec<String>,
) -> Option<Section> {
    let Some(m) = v.as_object() else {
        errs.push("a section is an object".into());
        return None;
    };
    let id = m.get("id").and_then(Value::as_str).unwrap_or("");
    let at = |what: &str| format!("section {id}: {what}");
    let before = errs.len();
    if !name_ok(id) {
        errs.push("a section id is a-z, 0-9 and -, starting with a letter, at most 32".into());
    } else if !seen.insert(id.to_owned()) {
        errs.push(at("the id is used twice"));
    }
    unknown_keys(
        m,
        &[
            "id", "title", "place", "blocks", "fill", "refresh", "freshFor", "audience", "empty",
        ],
        &at(""),
        errs,
    );
    let title = m.get("title").and_then(Value::as_str).unwrap_or("");
    if !label_ok(title, 1, 40) {
        errs.push(at(
            "title is 1-40 characters of words (no emoji first, no control characters)",
        ));
    }
    let place = place_of(m.get("place"), &at("place"), errs);
    let (types, max, narrow) = place.map_or_else(Default::default, |p| {
        blocks(m.get("blocks"), p, &at("blocks"), errs)
    });
    let script = fill(m.get("fill"), folder, &at("fill"), errs);
    let (refresh, cron) = refresh(m.get("refresh"), &at("refresh"), errs);
    let fresh_for = fresh_for(m.get("freshFor"), &at("freshFor"), errs);
    let audience = match m.get("audience").map(Value::as_str) {
        None | Some(Some("owner")) => Audience::Owner,
        Some(Some("shared")) => Audience::Shared,
        _ => {
            errs.push(at("audience is owner or shared"));
            Audience::Owner
        }
    };
    let empty = match m.get("empty") {
        None => None,
        Some(Value::String(s)) if plain_ok(s, 80) => Some(s.clone()),
        Some(_) => {
            errs.push(at("empty is text of at most 80 characters"));
            None
        }
    };
    if errs.len() > before {
        return None;
    }
    Some(Section {
        id: id.to_owned(),
        title: title.to_owned(),
        place: place?,
        types,
        max,
        narrow,
        script,
        refresh,
        cron,
        fresh_for,
        audience,
        empty,
    })
}

fn place_of(v: Option<&Value>, at: &str, errs: &mut Vec<String>) -> Option<Place> {
    match v.and_then(Value::as_str) {
        Some("page") => Some(Place::Page),
        Some("glance") => Some(Place::Glance),
        Some("ask") => {
            errs.push(format!("{at}: ask comes with flows in a later version"));
            None
        }
        _ => {
            errs.push(format!("{at}: page or glance"));
            None
        }
    }
}

/// `types`, `max` and `narrow` after defaults. A name that is not one of the place's own types is refused.
fn blocks(
    v: Option<&Value>,
    place: Place,
    at: &str,
    errs: &mut Vec<String>,
) -> (Vec<&'static str>, usize, BTreeMap<&'static str, usize>) {
    let Some(rules) = place_rules(place) else {
        return Default::default();
    };
    let empty = Map::new();
    let m = match v {
        None => &empty,
        Some(Value::Object(m)) => m,
        Some(_) => {
            errs.push(format!("{at}: an object"));
            &empty
        }
    };
    unknown_keys(m, &["types", "max", "narrow"], at, errs);
    let mut types: Vec<&'static str> = rules.types.to_vec();
    if let Some(t) = m.get("types") {
        let mut chosen: Vec<&'static str> = Vec::new();
        for name in t.as_array().map_or(&[][..], Vec::as_slice) {
            match rules.types.iter().find(|r| name.as_str() == Some(**r)) {
                Some(r) => chosen.push(r),
                None => errs.push(format!("{at}: {name} is not a type of this place")),
            }
        }
        // The place's own order, so the same set is the same list however it was written.
        types = rules
            .types
            .iter()
            .copied()
            .filter(|r| chosen.contains(r))
            .collect();
        if types.is_empty() || !t.is_array() {
            errs.push(format!(
                "{at}: types is a non-empty list of the place's types"
            ));
        }
    }
    let max = match m.get("max") {
        None => rules.max_blocks,
        Some(n) => match n.as_u64().and_then(|n| usize::try_from(n).ok()) {
            Some(n) if (1..=rules.max_blocks).contains(&n) => n,
            _ => {
                errs.push(format!("{at}: max is 1 to {}", rules.max_blocks));
                rules.max_blocks
            }
        },
    };
    let narrow = narrow(m.get("narrow"), &types, at, errs);
    (types, max, narrow)
}

fn narrow(
    v: Option<&Value>,
    types: &[&str],
    at: &str,
    errs: &mut Vec<String>,
) -> BTreeMap<&'static str, usize> {
    let mut out = BTreeMap::new();
    let Some(v) = v else { return out };
    let Some(m) = v.as_object() else {
        errs.push(format!("{at}: narrow is an object"));
        return out;
    };
    for (key, limit) in m {
        let Some((name, ty, own)) = NARROWABLE.iter().find(|(k, ..)| k == key) else {
            errs.push(format!("{at}: {key} can't be narrowed"));
            continue;
        };
        if !types.contains(ty) {
            errs.push(format!(
                "{at}: {key} narrows a type the section doesn't take"
            ));
        }
        let max = limit
            .as_object()
            .filter(|l| l.len() == 1)
            .and_then(|l| l.get("max"))
            .and_then(Value::as_u64)
            .and_then(|n| usize::try_from(n).ok());
        match max {
            Some(n) if (1..=*own).contains(&n) => {
                out.insert(*name, n);
            }
            _ => errs.push(format!("{at}: {key} is {{\"max\": 1 to {own}}}")),
        }
    }
    out
}

/// The script of `{"agent":"@owner"[,"script":"<file>"]}`. Anything else (a host filler too) is refused.
fn fill(v: Option<&Value>, folder: &Folder, at: &str, errs: &mut Vec<String>) -> Option<String> {
    let Some(m) = v.and_then(Value::as_object) else {
        errs.push(format!("{at}: {{\"agent\":\"@owner\"}} is needed"));
        return None;
    };
    if m.contains_key("host") {
        errs.push(format!("{at}: a host filler is not supported yet"));
        return None;
    }
    unknown_keys(m, &["agent", "script"], at, errs);
    if m.get("agent").and_then(Value::as_str) != Some("@owner") {
        errs.push(format!(
            "{at}: agent is \"@owner\" (the agent is given at bind)"
        ));
    }
    let script = m.get("script")?;
    let Some(name) = script.as_str() else {
        errs.push(format!("{at}: script is a file name"));
        return None;
    };
    let plain = !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    let path = format!("fill/{name}");
    if !plain {
        errs.push(format!("{at}: {name:?} is not a plain file name"));
    } else if folder.get(&path).is_none() {
        errs.push(format!("{at}: {path} is not in the folder"));
    } else if !folder.executable.contains(&path) {
        errs.push(format!("{at}: {path} is not executable"));
    }
    Some(name.to_owned())
}

fn refresh(v: Option<&Value>, at: &str, errs: &mut Vec<String>) -> (Refresh, Option<String>) {
    let mut out = Refresh::default();
    let Some(v) = v else { return (out, None) };
    let Some(m) = v.as_object() else {
        errs.push(format!("{at}: an object"));
        return (out, None);
    };
    unknown_keys(m, &["onOpen", "onChange", "cron"], at, errs);
    for (key, slot) in [
        ("onOpen", &mut out.on_open),
        ("onChange", &mut out.on_change),
    ] {
        match m.get(key) {
            None => {}
            Some(Value::Bool(b)) => *slot = *b,
            Some(_) => errs.push(format!("{at}: {key} is true or false")),
        }
    }
    let cron = match m.get("cron") {
        None => None,
        Some(Value::String(s))
            if s.split_whitespace().count() == 5 && CronSpec::parse(s).is_ok() =>
        {
            Some(s.clone())
        }
        Some(_) => {
            errs.push(format!(
                "{at}: cron is a 5-field cron the schedule parser reads"
            ));
            None
        }
    };
    (out, cron)
}

/// `^[1-9][0-9]{0,3}[mhdw]$` as seconds; one day when absent.
fn fresh_for(v: Option<&Value>, at: &str, errs: &mut Vec<String>) -> u64 {
    let Some(v) = v else { return DEFAULT_FRESH_FOR };
    let parsed = v.as_str().and_then(|s| {
        // Not ASCII: a multi-byte last character would split inside it.
        if !s.is_ascii() {
            return None;
        }
        let (digits, unit) = s.split_at(s.len().checked_sub(1)?);
        let ok = (1..=4).contains(&digits.len())
            && !digits.starts_with('0')
            && digits.bytes().all(|b| b.is_ascii_digit());
        let per = match unit {
            "m" => 60,
            "h" => 3600,
            "d" => 86_400,
            "w" => 604_800,
            _ => return None,
        };
        ok.then(|| digits.parse::<u64>().ok().map(|n| n * per))
            .flatten()
    });
    parsed.unwrap_or_else(|| {
        errs.push(format!(
            "{at}: freshFor is a number and m, h, d or w (such as 1h)"
        ));
        DEFAULT_FRESH_FOR
    })
}
