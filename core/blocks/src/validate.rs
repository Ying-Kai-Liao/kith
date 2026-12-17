//! The validator: what an agent sends for a place becomes blocks, or every reason it can't (docs/plans/dynamic-ui.md,
//! section 5.4). Pure: no clock and no I/O, so whether a file or a ref exists, or an `until` is past, is the caller's.
//! All or nothing: one refusal and no block is returned. Idempotent: its output, with `fallback` taken out, validates
//! to itself.

use std::collections::BTreeSet;

use serde_json::Value;

use crate::cx::{Cx, M, at};
use crate::r#gen::{BLOCK_ID_MAX_CHARS, Block, Body, Place, PlaceRules, place_rules};
use crate::kinds;
use crate::twin::twin;

/// Why a block was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Code {
    /// The input is not a list.
    NotList,
    TooManyBlocks,
    /// A known type that the place doesn't take.
    TypeNotHere,
    UnknownType,
    UnknownField,
    /// A field only the host writes (`agent`, `topic`, `updated`, `answered`).
    HostField,
    Missing,
    /// A value of the wrong JSON type.
    WrongType,
    TooShort,
    TooLong,
    TooFew,
    TooMany,
    BadEnum,
    BadId,
    DuplicateId,
    LeadPayload,
    RemoteImage,
    BadFile,
    BadHref,
    BadRef,
    HostCardWords,
    SecretField,
    BadChars,
    Markup,
    ToneWithoutWord,
    /// A number out of range or out of order, or a value that isn't of its field's kind's format.
    BadNumber,
}

impl Code {
    /// The word fixtures and logs use.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotList => "NotList",
            Self::TooManyBlocks => "TooManyBlocks",
            Self::TypeNotHere => "TypeNotHere",
            Self::UnknownType => "UnknownType",
            Self::UnknownField => "UnknownField",
            Self::HostField => "HostField",
            Self::Missing => "Missing",
            Self::WrongType => "WrongType",
            Self::TooShort => "TooShort",
            Self::TooLong => "TooLong",
            Self::TooFew => "TooFew",
            Self::TooMany => "TooMany",
            Self::BadEnum => "BadEnum",
            Self::BadId => "BadId",
            Self::DuplicateId => "DuplicateId",
            Self::LeadPayload => "LeadPayload",
            Self::RemoteImage => "RemoteImage",
            Self::BadFile => "BadFile",
            Self::BadHref => "BadHref",
            Self::BadRef => "BadRef",
            Self::HostCardWords => "HostCardWords",
            Self::SecretField => "SecretField",
            Self::BadChars => "BadChars",
            Self::Markup => "Markup",
            Self::ToneWithoutWord => "ToneWithoutWord",
            Self::BadNumber => "BadNumber",
        }
    }
}

/// One reason a block was refused: which block, where in it (`items[1].title`), why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// The block's place in the list; none for a refusal of the list.
    pub index: Option<usize>,
    pub path: String,
    pub code: Code,
    pub message: String,
}

/// A bound a place or a kind narrows a limit to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Limit {
    pub min: Option<usize>,
    pub max: Option<usize>,
}

/// What a fill is held to: a place's own rules, and what a kind of section narrows further (it may never widen).
#[derive(Clone, Debug)]
pub struct Rules {
    pub place: Place,
    /// Only these types, among the place's own.
    pub types: Option<Vec<&'static str>>,
    /// Limit keys (`MetricBlock.items`) narrowed.
    pub narrow: Vec<(&'static str, Limit)>,
}

impl Rules {
    pub const fn for_place(place: Place) -> Self {
        Self {
            place,
            types: None,
            narrow: Vec::new(),
        }
    }
}

/// The fields every block may carry; the host writes the last four.
const SHARED: [&str; 3] = ["type", "id", "fallback"];
const HOST_ONLY: [&str; 4] = ["agent", "topic", "updated", "answered"];

/// Blocks for a place, or every refusal. An empty list is valid and gives no blocks.
pub fn validate(place: Place, raw: &Value) -> Result<Vec<Block>, Vec<Refusal>> {
    validate_with(&Rules::for_place(place), raw)
}

pub fn validate_with(rules: &Rules, raw: &Value) -> Result<Vec<Block>, Vec<Refusal>> {
    let Some(place) = place_rules(rules.place) else {
        return Err(vec![Refusal {
            index: None,
            path: "place".into(),
            code: Code::BadEnum,
            message: "a place this version doesn't know".into(),
        }]);
    };
    let mut cx = Cx::new(rules, place);
    let Some(list) = raw.as_array() else {
        cx.refuse("", Code::NotList, "a list of blocks is expected");
        return Err(cx.out);
    };
    if list.len() > place.max_blocks {
        cx.refuse(
            "",
            Code::TooManyBlocks,
            format!("at most {} blocks here", place.max_blocks),
        );
    }
    let mut seen = BTreeSet::new();
    let blocks: Vec<Option<Block>> = list
        .iter()
        .enumerate()
        .map(|(i, v)| {
            cx.index = Some(i);
            block(&mut cx, rules, &place, i, v, &mut seen)
        })
        .collect();
    cx.index = None;
    if !cx.out.is_empty() {
        return Err(cx.out);
    }
    let mut blocks: Vec<Block> = blocks.into_iter().flatten().collect();
    for b in &mut blocks {
        b.fallback = twin(b);
    }
    Ok(blocks)
}

fn block(
    cx: &mut Cx,
    rules: &Rules,
    place: &PlaceRules,
    i: usize,
    v: &Value,
    seen: &mut BTreeSet<String>,
) -> Option<Block> {
    let sent = v.get("type").and_then(Value::as_str);
    let Some(sent) = sent else {
        let code = if v.is_object() {
            Code::Missing
        } else {
            Code::WrongType
        };
        cx.refuse("type", code, "a block names its type");
        return None;
    };
    let Some(fields) = kinds::fields(sent) else {
        cx.refuse("type", Code::UnknownType, "not a type of the contract");
        return None;
    };
    let allowed =
        place.types.contains(&sent) && rules.types.as_ref().is_none_or(|t| t.contains(&sent));
    if !allowed {
        cx.refuse(
            "type",
            Code::TypeNotHere,
            format!("{sent} doesn't go in this place"),
        );
    }
    let mut known: Vec<&str> = SHARED.to_vec();
    known.extend(HOST_ONLY);
    known.extend(fields);
    let m = cx.object("", v, &known)?;
    for key in HOST_ONLY.iter().filter(|k| m.contains_key(**k)) {
        cx.refuse(key, Code::HostField, "the host writes that, not the agent");
    }
    // A tick is kept against a checklist's id (post, block, item), so in the Feed the agent names it: a filled
    // `b{i}` would move when a block is put above it and the ticks would be lost.
    if rules.place == Place::Feed && sent == "checklist" && !m.contains_key("id") {
        cx.refuse(
            "id",
            Code::Missing,
            "a Feed checklist needs an id of its own",
        );
    }
    let id = cx.id("", m, &format!("b{i}"), BLOCK_ID_MAX_CHARS, seen);
    let mut o: M = kinds::body(cx, sent, m);
    o.insert("type".into(), sent.into());
    o.insert("id".into(), id.into());
    o.insert("fallback".into(), "".into());
    if !allowed || !cx.out.is_empty() {
        return None;
    }
    let block = Block::from_value(Value::Object(o));
    if matches!(block.body, Body::Unknown { .. }) {
        cx.refuse(
            &at("", "type"),
            Code::WrongType,
            "the block doesn't read as its type",
        );
        return None;
    }
    Some(block)
}
