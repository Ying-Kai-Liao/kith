//! `{name}` placeholders in registry arguments, env values and header values: which
//! inputs they ask the user for, and how the user's answers fill them in.

use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::collections::HashSet;

/// One placeholder in an item's value, the input key that fills it, and its registry spec.
pub(super) struct Slot {
    pub placeholder: String,
    pub key: String,
    pub spec: Value,
}

/// A registry argument, env var or header with the slots its value has.
pub(super) struct Part<'a> {
    pub item: &'a Value,
    pub slots: Vec<Slot>,
}

/// The `{name}` words of `s`, in order, each once.
pub(super) fn placeholders(s: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut rest = s;
    while let Some((_, after)) = rest.split_once('{') {
        let Some((name, tail)) = after.split_once('}') else { break };
        let ident = !name.is_empty()
            && name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b));
        if ident && !out.iter().any(|o| o == name) {
            out.push(name.to_owned());
        }
        rest = tail;
    }
    out
}

/// Whether `s` still has a `{name}` placeholder nobody filled.
pub(super) fn has_unfilled(s: &str) -> bool {
    !placeholders(s).is_empty()
}

/// The slots of one item: its value's placeholders that the item's `variables` describe.
/// Input keys are unique across `taken`: a repeat becomes `name_2`, `name_3`, …
pub(super) fn part<'a>(item: &'a Value, taken: &mut HashSet<String>) -> Part<'a> {
    let slots = item["value"]
        .as_str()
        .map(placeholders)
        .into_iter()
        .flatten()
        .filter(|name| item["variables"][name.as_str()].is_object())
        .map(|name| {
            let mut key = name.clone();
            let mut n = 2;
            while !taken.insert(key.clone()) {
                key = format!("{name}_{n}");
                n += 1;
            }
            Slot { spec: item["variables"][name.as_str()].clone(), placeholder: name, key }
        })
        .collect();
    Part { item, slots }
}

/// The input a slot shows the user.
pub(super) fn input_for(part: &Part, slot: &Slot) -> Value {
    let hint = slot.spec["placeholder"].as_str().or(part.item["valueHint"].as_str());
    json!({"name": slot.key, "description": slot.spec["description"].as_str().or(part.item["description"].as_str()),
           "secret": slot.spec["isSecret"].as_bool().unwrap_or(false),
           "required": slot.spec["isRequired"].as_bool().unwrap_or(false),
           "default": slot.spec["default"], "placeholder": hint})
}

/// Puts `values` into every `{placeholder}` of `template`.
pub(super) fn fill_all(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = template.to_owned();
    for (name, value) in values {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

/// The item's value with the user's answers in. None when every variable is optional and
/// unanswered, so the whole item is left out. A required one unanswered is an error.
pub(super) fn fill_part(part: &Part, input: &dyn Fn(&str) -> Option<String>) -> Result<Option<String>> {
    let template = part.item["value"].as_str().unwrap_or_default();
    let mut values = vec![];
    for s in &part.slots {
        let got = input(&s.key).or_else(|| s.spec["default"].as_str().map(str::to_owned));
        if got.is_none() && s.spec["isRequired"].as_bool().unwrap_or(false) {
            bail!("{} is required", s.key);
        }
        values.push((s.placeholder.as_str(), got));
    }
    if values.iter().all(|(_, v)| v.is_none()) {
        if part.item["isRequired"].as_bool().unwrap_or(false) {
            bail!("{} is required", part.slots.first().map_or("a value", |s| s.key.as_str()));
        }
        return Ok(None);
    }
    let values: Vec<(&str, &str)> = values.iter().map(|(n, v)| (*n, v.as_deref().unwrap_or(""))).collect();
    Ok(Some(fill_all(template, &values)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_placeholders_but_not_other_braces() {
        assert_eq!(placeholders("a={x}&b={y}&c={x}"), ["x", "y"]);
        assert_eq!(placeholders("{\"a\":1} {{.Name}} {}").len(), 0);
        assert!(has_unfilled("T={token}"));
    }

    #[test]
    fn several_placeholders_fill_in_one_value() {
        let item = json!({"value": "{user}:{pass}@{host}", "variables": {"user": {}, "pass": {"isSecret": true}, "host": {"default": "h"}}});
        let part = part(&item, &mut HashSet::new());
        let input = |k: &str| match k {
            "user" => Some("u".to_owned()),
            "pass" => Some("p".to_owned()),
            _ => None,
        };
        assert_eq!(fill_part(&part, &input).unwrap().as_deref(), Some("u:p@h"));
    }

    #[test]
    fn optional_empty_variables_drop_the_item_and_required_ones_fail() {
        let optional = json!({"value": "T={token}", "variables": {"token": {"isSecret": true}}});
        assert_eq!(fill_part(&part(&optional, &mut HashSet::new()), &|_: &str| None).unwrap(), None);
        let required = json!({"value": "T={token}", "variables": {"token": {"isRequired": true}}});
        assert!(fill_part(&part(&required, &mut HashSet::new()), &|_: &str| None).is_err());
    }

    #[test]
    fn input_keys_stay_unique() {
        let a = json!({"value": "{token}", "variables": {"token": {}}});
        let b = json!({"value": "X={token}", "variables": {"token": {}}});
        let mut taken = HashSet::new();
        assert_eq!(part(&a, &mut taken).slots[0].key, "token");
        assert_eq!(part(&b, &mut taken).slots[0].key, "token_2");
    }
}
