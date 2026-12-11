//! The thirteen block types, each checked field by field in the contract's order. Every limit is a generated const.

#![allow(
    clippy::many_single_char_names,
    reason = "m, o, s, l: the map, the output, a string spec, a list spec"
)]

use std::collections::BTreeSet;

use serde_json::Value;

use crate::cx::{Cx, Lst, M, Str, at, n, nth, present};
#[allow(
    clippy::wildcard_imports,
    reason = "the contract's limits are a const each"
)]
use crate::r#gen::*;
use crate::validate::Code;

/// The fields of a type, in the contract's order (the shared ones aside).
#[allow(
    clippy::match_same_arms,
    reason = "one arm a type, in the contract's order"
)]
pub fn fields(sent: &str) -> Option<&'static [&'static str]> {
    Some(match sent {
        "text" => &["md", "style"],
        "rows" => &["items"],
        "facts" => &["items"],
        "metric" => &["items"],
        "chart" => &["kind", "series", "prefix", "suffix", "decimals", "alt"],
        "image" => &["file", "alt", "caption", "ratio", "video", "seconds"],
        "choice" => &["ask", "options", "multi", "until"],
        "form" => &["title", "fields", "submit"],
        "progress" => &["label", "done", "total", "unit"],
        "link" => &["to", "ref", "href", "label", "thumb"],
        "weather" => &["place", "days"],
        "checklist" => &["title", "items"],
        "message" => &["from", "role", "service", "at", "yours", "text", "open"],
        _ => return None,
    })
}

pub fn body(cx: &mut Cx, sent: &str, m: &M) -> M {
    match sent {
        "text" => text(cx, m),
        "rows" => rows(cx, m),
        "facts" => facts(cx, m),
        "metric" => metric(cx, m),
        "chart" => chart(cx, m),
        "image" => image(cx, m),
        "choice" => choice(cx, m),
        "form" => form(cx, m),
        "progress" => progress(cx, m),
        "weather" => weather(cx, m),
        "checklist" => checklist(cx, m),
        "message" => message(cx, m),
        _ => link(cx, m),
    }
}

fn put<T: Into<Value>>(o: &mut M, key: &str, v: Option<T>) {
    if let Some(v) = v {
        o.insert(key.into(), v.into());
    }
}

fn put_all(o: &mut M, key: &str, items: Option<Vec<Value>>) {
    if let Some(items) = items {
        o.insert(key.into(), Value::Array(items));
    }
}

/// Each item of a list through `f`, with its path.
fn each(
    cx: &mut Cx,
    path: &str,
    items: Option<&[Value]>,
    mut f: impl FnMut(&mut Cx, &str, &Value) -> Value,
) -> Option<Vec<Value>> {
    items.map(|items| {
        items
            .iter()
            .enumerate()
            .map(|(i, v)| f(cx, &nth(path, i), v))
            .collect()
    })
}

/// A good or bad tone colours a word; with none to colour it is refused.
fn tone(cx: &mut Cx, path: &str, m: &M, has_word: bool) -> Option<Tone> {
    let t = cx.word(path, m, "tone", false, Tone::as_str);
    if matches!(t, Some(Tone::Good | Tone::Bad)) && !has_word {
        cx.refuse(
            &at(path, "tone"),
            Code::ToneWithoutWord,
            "a good or bad tone needs a word to colour",
        );
    }
    t
}

fn text(cx: &mut Cx, m: &M) -> M {
    let mut o = M::new();
    let s = Str::new(
        "md",
        "TextBlock.md",
        TEXT_BLOCK_MD_MIN_CHARS,
        TEXT_BLOCK_MD_MAX_CHARS,
        true,
    )
    .md();
    put(&mut o, "md", cx.string("", m, &s));
    put(
        &mut o,
        "style",
        cx.word("", m, "style", false, TextStyle::as_str)
            .map(TextStyle::as_str),
    );
    o
}

fn rows(cx: &mut Cx, m: &M) -> M {
    let mut o = M::new();
    let l = Lst {
        key: "items",
        lim: "RowsBlock.items",
        min: ROWS_BLOCK_ITEMS_MIN,
        max: ROWS_BLOCK_ITEMS_MAX,
        req: true,
    };
    let items = cx.list("", m, &l);
    put_all(&mut o, "items", each(cx, "items", items, row));
    o
}

fn row(cx: &mut Cx, path: &str, v: &Value) -> Value {
    let Some(m) = cx.object(
        path,
        v,
        &[
            "lead", "title", "sub", "trail", "tone", "open", "group", "at",
        ],
    ) else {
        return Value::Null;
    };
    let mut o = M::new();
    if let Some(l) = present(m, "lead") {
        o.insert("lead".into(), lead(cx, &at(path, "lead"), l));
    }
    let title = cx.string(
        path,
        m,
        &Str::new(
            "title",
            "Row.title",
            ROW_TITLE_MIN_CHARS,
            ROW_TITLE_MAX_CHARS,
            true,
        )
        .label(),
    );
    // A row that opens something is tapped, so its title is tappable text.
    if present(m, "open").is_some() {
        cx.tappable(path, "title", title.as_ref());
    }
    put(&mut o, "title", title);
    put(
        &mut o,
        "sub",
        cx.string(
            path,
            m,
            &Str::new("sub", "Row.sub", 0, ROW_SUB_MAX_CHARS, false),
        ),
    );
    let trail = cx.string(
        path,
        m,
        &Str::new("trail", "Row.trail", 0, ROW_TRAIL_MAX_CHARS, false),
    );
    let t = tone(cx, path, m, trail.is_some());
    put(&mut o, "trail", trail);
    put(&mut o, "tone", t.map(Tone::as_str));
    if let Some(t) = present(m, "open") {
        o.insert("open".into(), target(cx, &at(path, "open"), t));
    }
    put(
        &mut o,
        "group",
        cx.string(
            path,
            m,
            &Str::new("group", "Row.group", 0, ROW_GROUP_MAX_CHARS, false).label(),
        ),
    );
    put(
        &mut o,
        "at",
        cx.int(path, m, "at", false, n(ROW_AT_MIN), n(ROW_AT_MAX)),
    );
    Value::Object(o)
}

fn lead(cx: &mut Cx, path: &str, v: &Value) -> Value {
    let Some(m) = cx.object(
        path,
        v,
        &["kind", "icon", "agent", "service", "file", "text"],
    ) else {
        return Value::Null;
    };
    let mut o = M::new();
    let kind = cx.word(path, m, "kind", true, LeadKind::as_str);
    put(&mut o, "kind", kind.map(LeadKind::as_str));
    // The kind picks the one payload field; any other is refused, and the one it needs must be there.
    let payload = match kind {
        Some(LeadKind::Icon) => Some("icon"),
        Some(LeadKind::Face) => Some("agent"),
        Some(LeadKind::Logo) => Some("service"),
        Some(LeadKind::Thumb) => Some("file"),
        Some(LeadKind::Time | LeadKind::Letter) => Some("text"),
        Some(LeadKind::NoLead) | None => None,
    };
    for key in ["icon", "agent", "service", "file", "text"] {
        if kind.is_some() && payload != Some(key) && present(m, key).is_some() {
            cx.refuse(
                &at(path, key),
                Code::LeadPayload,
                "the lead's kind doesn't use that field",
            );
        }
    }
    let Some(key) = payload else {
        return Value::Object(o);
    };
    if present(m, key).is_none() {
        cx.refuse(
            &at(path, key),
            Code::LeadPayload,
            "the lead's kind needs that field",
        );
        return Value::Object(o);
    }
    match key {
        "icon" => put(
            &mut o,
            "icon",
            cx.word(path, m, "icon", true, Icon::as_str)
                .map(Icon::as_str),
        ),
        "agent" | "service" => put(
            &mut o,
            key,
            cx.ident(path, m, key, true, Code::LeadPayload, BLOCK_ID_MAX_CHARS),
        ),
        "file" => put(&mut o, "file", cx.file(path, m, "file", true)),
        _ => {
            let s = if kind == Some(LeadKind::Time) {
                Str::new(
                    "text",
                    "Lead[kind=time].text",
                    1,
                    LEAD_TIME_TEXT_MAX_CHARS,
                    true,
                )
            } else {
                Str::new(
                    "text",
                    "Lead[kind=letter].text",
                    LEAD_LETTER_TEXT_MIN_CHARS,
                    LEAD_LETTER_TEXT_MAX_CHARS,
                    true,
                )
            };
            put(&mut o, "text", cx.string(path, m, &s));
        }
    }
    Value::Object(o)
}

/// `to`, `ref` and `href` of a target, written into `o`. A url has an `href` and no `ref`; the rest have a `ref`.
fn target_into(cx: &mut Cx, path: &str, m: &M, o: &mut M, href_lim: &'static str, max: [usize; 2]) {
    let to = cx.word(path, m, "to", true, LinkTo::as_str);
    put(o, "to", to.map(LinkTo::as_str));
    let Some(to) = to else { return };
    let url = to == LinkTo::Url;
    if url && present(m, "ref").is_some() {
        cx.refuse(
            &at(path, "ref"),
            Code::BadRef,
            "an address has an href, not a ref",
        );
    } else if !url {
        put(
            o,
            "ref",
            cx.ident(path, m, "ref", true, Code::BadRef, max[0]),
        );
    }
    if !url && present(m, "href").is_some() {
        cx.refuse(&at(path, "href"), Code::BadHref, "only a url has an href");
    } else if url {
        put(o, "href", cx.href(path, m, "href", true, href_lim, max[1]));
    }
}

fn target(cx: &mut Cx, path: &str, v: &Value) -> Value {
    let Some(m) = cx.object(path, v, &["to", "ref", "href"]) else {
        return Value::Null;
    };
    let mut o = M::new();
    target_into(
        cx,
        path,
        m,
        &mut o,
        "Target.href",
        [TARGET_REF_MAX_CHARS, TARGET_HREF_MAX_CHARS],
    );
    Value::Object(o)
}

fn facts(cx: &mut Cx, m: &M) -> M {
    let mut o = M::new();
    let l = Lst {
        key: "items",
        lim: "FactsBlock.items",
        min: FACTS_BLOCK_ITEMS_MIN,
        max: FACTS_BLOCK_ITEMS_MAX,
        req: true,
    };
    let items = cx.list("", m, &l);
    put_all(&mut o, "items", each(cx, "items", items, fact));
    o
}

fn fact(cx: &mut Cx, path: &str, v: &Value) -> Value {
    let Some(m) = cx.object(path, v, &["label", "value", "tone"]) else {
        return Value::Null;
    };
    let mut o = M::new();
    put(
        &mut o,
        "label",
        cx.string(
            path,
            m,
            &Str::new("label", "Fact.label", 0, FACT_LABEL_MAX_CHARS, true).label(),
        ),
    );
    let value = cx.string(
        path,
        m,
        &Str::new(
            "value",
            "Fact.value",
            FACT_VALUE_MIN_CHARS,
            FACT_VALUE_MAX_CHARS,
            true,
        ),
    );
    let t = tone(cx, path, m, value.is_some());
    put(&mut o, "value", value);
    put(&mut o, "tone", t.map(Tone::as_str));
    Value::Object(o)
}

fn metric(cx: &mut Cx, m: &M) -> M {
    let mut o = M::new();
    let l = Lst {
        key: "items",
        lim: "MetricBlock.items",
        min: METRIC_BLOCK_ITEMS_MIN,
        max: METRIC_BLOCK_ITEMS_MAX,
        req: true,
    };
    let items = cx.list("", m, &l);
    put_all(&mut o, "items", each(cx, "items", items, one_metric));
    o
}

fn one_metric(cx: &mut Cx, path: &str, v: &Value) -> Value {
    let Some(m) = cx.object(
        path,
        v,
        &["label", "value", "unit", "delta", "tone", "spark"],
    ) else {
        return Value::Null;
    };
    let mut o = M::new();
    put(
        &mut o,
        "label",
        cx.string(
            path,
            m,
            &Str::new("label", "Metric.label", 0, METRIC_LABEL_MAX_CHARS, true).label(),
        ),
    );
    put(
        &mut o,
        "value",
        cx.string(
            path,
            m,
            &Str::new(
                "value",
                "Metric.value",
                METRIC_VALUE_MIN_CHARS,
                METRIC_VALUE_MAX_CHARS,
                true,
            ),
        ),
    );
    put(
        &mut o,
        "unit",
        cx.string(
            path,
            m,
            &Str::new("unit", "Metric.unit", 0, METRIC_UNIT_MAX_CHARS, false),
        ),
    );
    let delta = cx.string(
        path,
        m,
        &Str::new("delta", "Metric.delta", 0, METRIC_DELTA_MAX_CHARS, false),
    );
    let t = tone(cx, path, m, delta.is_some());
    put(&mut o, "delta", delta);
    put(&mut o, "tone", t.map(Tone::as_str));
    let l = Lst {
        key: "spark",
        lim: "Metric.spark",
        min: METRIC_SPARK_MIN,
        max: METRIC_SPARK_MAX,
        req: false,
    };
    let spark = cx.list(path, m, &l);
    let spark = each(cx, &at(path, "spark"), spark, |cx, p, v| {
        v.as_i64()
            .filter(|y| y.unsigned_abs() <= METRIC_SPARK_ABS_MAX as u64)
            .map_or_else(
                || {
                    cx.refuse(
                        p,
                        Code::BadNumber,
                        "a whole number within the limit is expected",
                    );
                    Value::Null
                },
                Value::from,
            )
    });
    put_all(&mut o, "spark", spark);
    Value::Object(o)
}

fn chart(cx: &mut Cx, m: &M) -> M {
    let mut o = M::new();
    let kind = cx.word("", m, "kind", true, ChartKind::as_str);
    put(&mut o, "kind", kind.map(ChartKind::as_str));
    // A bar chart draws one series; each kind has its own count of points.
    let bars = kind == Some(ChartKind::Bars);
    let series_max = if bars {
        CHART_BLOCK_SERIES_MAX.min(CHART_BLOCK_BARS_SERIES_MAX)
    } else {
        CHART_BLOCK_SERIES_MAX
    };
    let l = Lst {
        key: "series",
        lim: "ChartBlock.series",
        min: CHART_BLOCK_SERIES_MIN,
        max: series_max,
        req: true,
    };
    let series = cx.list("", m, &l);
    let (pmin, pmax) = if bars {
        (
            CHART_BLOCK_BARS_SERIES_POINTS_MIN,
            CHART_BLOCK_BARS_SERIES_POINTS_MAX,
        )
    } else {
        (
            CHART_BLOCK_LINE_SERIES_POINTS_MIN,
            CHART_BLOCK_LINE_SERIES_POINTS_MAX,
        )
    };
    put_all(
        &mut o,
        "series",
        each(cx, "series", series, |cx, p, v| {
            one_series(cx, p, v, pmin, pmax)
        }),
    );
    put(
        &mut o,
        "prefix",
        cx.string(
            "",
            m,
            &Str::new(
                "prefix",
                "ChartBlock.prefix",
                0,
                CHART_BLOCK_PREFIX_MAX_CHARS,
                false,
            ),
        ),
    );
    put(
        &mut o,
        "suffix",
        cx.string(
            "",
            m,
            &Str::new(
                "suffix",
                "ChartBlock.suffix",
                0,
                CHART_BLOCK_SUFFIX_MAX_CHARS,
                false,
            ),
        ),
    );
    put(
        &mut o,
        "decimals",
        cx.int(
            "",
            m,
            "decimals",
            false,
            n(CHART_BLOCK_DECIMALS_MIN),
            n(CHART_BLOCK_DECIMALS_MAX),
        ),
    );
    put(
        &mut o,
        "alt",
        cx.string(
            "",
            m,
            &Str::new(
                "alt",
                "ChartBlock.alt",
                CHART_BLOCK_ALT_MIN_CHARS,
                CHART_BLOCK_ALT_MAX_CHARS,
                true,
            ),
        ),
    );
    o
}

fn one_series(cx: &mut Cx, path: &str, v: &Value, pmin: usize, pmax: usize) -> Value {
    let Some(m) = cx.object(path, v, &["name", "points"]) else {
        return Value::Null;
    };
    let mut o = M::new();
    put(
        &mut o,
        "name",
        cx.string(
            path,
            m,
            &Str::new("name", "Series.name", 0, SERIES_NAME_MAX_CHARS, false),
        ),
    );
    let l = Lst {
        key: "points",
        lim: "ChartBlock.series.points",
        min: pmin,
        max: pmax,
        req: true,
    };
    let points = cx.list(path, m, &l);
    put_all(
        &mut o,
        "points",
        each(cx, &at(path, "points"), points, point),
    );
    Value::Object(o)
}

fn point(cx: &mut Cx, path: &str, v: &Value) -> Value {
    let Some(m) = cx.object(path, v, &["x", "y"]) else {
        return Value::Null;
    };
    let mut o = M::new();
    put(
        &mut o,
        "x",
        cx.string(
            path,
            m,
            &Str::new("x", "Point.x", 0, POINT_X_MAX_CHARS, true),
        ),
    );
    put(
        &mut o,
        "y",
        cx.int(path, m, "y", true, -n(POINT_Y_ABS_MAX), n(POINT_Y_ABS_MAX)),
    );
    Value::Object(o)
}

fn image(cx: &mut Cx, m: &M) -> M {
    let mut o = M::new();
    put(&mut o, "file", cx.file("", m, "file", true));
    put(
        &mut o,
        "alt",
        cx.string(
            "",
            m,
            &Str::new(
                "alt",
                "ImageBlock.alt",
                IMAGE_BLOCK_ALT_MIN_CHARS,
                IMAGE_BLOCK_ALT_MAX_CHARS,
                true,
            ),
        ),
    );
    put(
        &mut o,
        "caption",
        cx.string(
            "",
            m,
            &Str::new(
                "caption",
                "ImageBlock.caption",
                0,
                IMAGE_BLOCK_CAPTION_MAX_CHARS,
                false,
            ),
        ),
    );
    put(
        &mut o,
        "ratio",
        cx.word("", m, "ratio", false, Ratio::as_str)
            .map(Ratio::as_str),
    );
    let video = cx.boolean("", m, "video");
    put(&mut o, "video", video);
    if present(m, "seconds").is_some() && video != Some(true) {
        cx.refuse(
            "seconds",
            Code::BadNumber,
            "seconds is the length of a video",
        );
    } else {
        put(
            &mut o,
            "seconds",
            cx.int(
                "",
                m,
                "seconds",
                false,
                n(IMAGE_BLOCK_SECONDS_MIN),
                n(IMAGE_BLOCK_SECONDS_MAX),
            ),
        );
    }
    o
}

/// Options of a choice or a pickOne field: each with an id (a missing one is `o1`, `o2` ...), a label and a line. The
/// words of a card (allow, deny ...) are refused in a label or a line. Returns the options and the ids they ended with.
fn options(cx: &mut Cx, path: &str, m: &M, l: &Lst) -> (Option<Vec<Value>>, Vec<String>) {
    let items = cx.list(path, m, l);
    let base = at(path, l.key);
    let mut seen = BTreeSet::new();
    let mut ids = Vec::new();
    let out = items.map(|items| {
        items
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let p = nth(&base, i);
                let Some(m) = cx.object(&p, v, &["id", "label", "line"]) else {
                    return Value::Null;
                };
                let id = cx.id(
                    &p,
                    m,
                    &format!("o{}", i + 1),
                    CHOICE_OPTION_ID_MAX_CHARS,
                    &mut seen,
                );
                ids.push(id.clone());
                let mut o = M::new();
                o.insert("id".into(), id.into());
                let label = cx.string(
                    &p,
                    m,
                    &Str::new(
                        "label",
                        "ChoiceOption.label",
                        CHOICE_OPTION_LABEL_MIN_CHARS,
                        CHOICE_OPTION_LABEL_MAX_CHARS,
                        true,
                    )
                    .label(),
                );
                cx.tappable(&p, "label", label.as_ref());
                put(&mut o, "label", label);
                let line = cx.string(
                    &p,
                    m,
                    &Str::new(
                        "line",
                        "ChoiceOption.line",
                        0,
                        CHOICE_OPTION_LINE_MAX_CHARS,
                        false,
                    ),
                );
                cx.tappable(&p, "line", line.as_ref());
                put(&mut o, "line", line);
                Value::Object(o)
            })
            .collect()
    });
    (out, ids)
}

fn choice(cx: &mut Cx, m: &M) -> M {
    let mut o = M::new();
    let ask = cx.string(
        "",
        m,
        &Str::new(
            "ask",
            "ChoiceBlock.ask",
            0,
            CHOICE_BLOCK_ASK_MAX_CHARS,
            false,
        ),
    );
    cx.tappable("", "ask", ask.as_ref());
    put(&mut o, "ask", ask);
    let l = Lst {
        key: "options",
        lim: "ChoiceBlock.options",
        min: CHOICE_BLOCK_OPTIONS_MIN,
        max: CHOICE_BLOCK_OPTIONS_MAX,
        req: true,
    };
    put_all(&mut o, "options", options(cx, "", m, &l).0);
    put(&mut o, "multi", cx.boolean("", m, "multi"));
    // Whether `until` is past is the caller's: it has the clock.
    put(
        &mut o,
        "until",
        cx.int(
            "",
            m,
            "until",
            false,
            n(CHOICE_BLOCK_UNTIL_MIN),
            n(CHOICE_BLOCK_UNTIL_MAX),
        ),
    );
    o
}

fn form(cx: &mut Cx, m: &M) -> M {
    let mut o = M::new();
    let title = cx.string(
        "",
        m,
        &Str::new(
            "title",
            "FormBlock.title",
            0,
            FORM_BLOCK_TITLE_MAX_CHARS,
            false,
        )
        .label(),
    );
    cx.tappable("", "title", title.as_ref());
    put(&mut o, "title", title);
    let l = Lst {
        key: "fields",
        lim: "FormBlock.fields",
        min: FORM_BLOCK_FIELDS_MIN,
        max: FORM_BLOCK_FIELDS_MAX,
        req: true,
    };
    let items = cx.list("", m, &l);
    let mut seen = BTreeSet::new();
    put_all(
        &mut o,
        "fields",
        each(cx, "fields", items, |cx, p, v| field(cx, p, v, &mut seen)),
    );
    let submit = cx.string(
        "",
        m,
        &Str::new(
            "submit",
            "FormBlock.submit",
            FORM_BLOCK_SUBMIT_MIN_CHARS,
            FORM_BLOCK_SUBMIT_MAX_CHARS,
            true,
        )
        .label(),
    );
    cx.tappable("", "submit", submit.as_ref());
    put(&mut o, "submit", submit);
    o
}

fn field(cx: &mut Cx, path: &str, v: &Value, seen: &mut BTreeSet<String>) -> Value {
    let Some(m) = cx.object(
        path,
        v,
        &["id", "label", "kind", "value", "options", "required"],
    ) else {
        return Value::Null;
    };
    let mut o = M::new();
    let id = cx.string(path, m, &Str::new("id", "", 0, usize::MAX, true));
    if let Some(id) = &id {
        if !crate::cx::ident_ok(id, BLOCK_ID_MAX_CHARS) {
            cx.refuse(
                &at(path, "id"),
                Code::BadId,
                "letters, digits and : _ . - only, within the limit",
            );
        } else if !seen.insert(id.clone()) {
            cx.refuse(&at(path, "id"), Code::DuplicateId, "ids are unique");
        }
    }
    let secret_id = cx.secret(path, "id", id.as_ref());
    put(&mut o, "id", id);
    let label = cx.string(
        path,
        m,
        &Str::new(
            "label",
            "Field.label",
            FIELD_LABEL_MIN_CHARS,
            FIELD_LABEL_MAX_CHARS,
            true,
        )
        .label(),
    );
    if !secret_id && !cx.secret(path, "label", label.as_ref()) {
        cx.tappable(path, "label", label.as_ref());
    }
    put(&mut o, "label", label);
    let kind = cx.word(path, m, "kind", true, FieldKind::as_str);
    put(&mut o, "kind", kind.map(FieldKind::as_str));
    let value = cx.string(
        path,
        m,
        &Str::new("value", "Field.value", 0, FIELD_VALUE_MAX_CHARS, false),
    );
    cx.secret(path, "value", value.as_ref());
    // The options only a pickOne has: it needs them, and the others may not.
    let pick = kind == Some(FieldKind::PickOne);
    let mut ids = Vec::new();
    if pick {
        let l = Lst {
            key: "options",
            lim: "Field.options",
            min: FIELD_OPTIONS_MIN,
            max: FIELD_OPTIONS_MAX,
            req: true,
        };
        let (opts, got) = options(cx, path, m, &l);
        put_all(&mut o, "options", opts);
        ids = got;
    } else if kind.is_some() && present(m, "options").is_some() {
        cx.refuse(
            &at(path, "options"),
            Code::UnknownField,
            "only a pickOne has options",
        );
    }
    if let (Some(kind), Some(value)) = (kind, &value)
        && !value_ok(kind, value, &ids)
    {
        let code = if pick { Code::BadId } else { Code::BadNumber };
        cx.refuse(&at(path, "value"), code, "not of the field kind's format");
    }
    put(&mut o, "value", value);
    put(&mut o, "required", cx.boolean(path, m, "required"));
    Value::Object(o)
}

/// A field's value in its kind's format (see the Field doc of the contract).
fn value_ok(kind: FieldKind, v: &str, ids: &[String]) -> bool {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    match kind {
        FieldKind::Text | FieldKind::Unknown => true,
        FieldKind::Number => {
            let s = v.strip_prefix('-').unwrap_or(v);
            s.split_once('.')
                .map_or_else(|| digits(s), |(a, b)| digits(a) && digits(b))
        }
        FieldKind::Date => {
            let p: Vec<&str> = v.split('-').collect();
            let [y, mo, d] = p.as_slice() else {
                return false;
            };
            if y.len() != 4
                || mo.len() != 2
                || d.len() != 2
                || !(digits(y) && digits(mo) && digits(d))
            {
                return false;
            }
            let (y, mo, d): (u32, u32, u32) = (
                y.parse().unwrap_or(0),
                mo.parse().unwrap_or(0),
                d.parse().unwrap_or(0),
            );
            let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
            let days = match mo {
                1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
                4 | 6 | 9 | 11 => 30,
                2 if leap => 29,
                2 => 28,
                _ => return false,
            };
            (1..=days).contains(&d)
        }
        FieldKind::Time => {
            let Some((h, mi)) = v.split_once(':') else {
                return false;
            };
            h.len() == 2 && mi.len() == 2 && digits(h) && digits(mi) && h < "24" && mi < "60"
        }
        FieldKind::Toggle => v == "true" || v == "false",
        FieldKind::PickOne => ids.iter().any(|i| i == v),
    }
}

fn progress(cx: &mut Cx, m: &M) -> M {
    let mut o = M::new();
    put(
        &mut o,
        "label",
        cx.string(
            "",
            m,
            &Str::new(
                "label",
                "ProgressBlock.label",
                PROGRESS_BLOCK_LABEL_MIN_CHARS,
                PROGRESS_BLOCK_LABEL_MAX_CHARS,
                true,
            )
            .label(),
        ),
    );
    let done = cx.int("", m, "done", true, 0, i64::MAX);
    let total = cx.int(
        "",
        m,
        "total",
        true,
        n(PROGRESS_BLOCK_TOTAL_MIN),
        n(PROGRESS_BLOCK_TOTAL_MAX),
    );
    if let (Some(d), Some(t)) = (done, total)
        && d > t
    {
        cx.refuse("done", Code::BadNumber, "done is at most total");
    }
    put(&mut o, "done", done);
    put(&mut o, "total", total);
    put(
        &mut o,
        "unit",
        cx.string(
            "",
            m,
            &Str::new(
                "unit",
                "ProgressBlock.unit",
                0,
                PROGRESS_BLOCK_UNIT_MAX_CHARS,
                false,
            ),
        ),
    );
    o
}

fn link(cx: &mut Cx, m: &M) -> M {
    let mut o = M::new();
    target_into(
        cx,
        "",
        m,
        &mut o,
        "LinkBlock.href",
        [LINK_BLOCK_REF_MAX_CHARS, LINK_BLOCK_HREF_MAX_CHARS],
    );
    // The validator can't resolve a name, so a target that isn't a url comes with the words to show for it.
    let url = o.get("to").and_then(Value::as_str) == Some("url");
    let label = cx.string(
        "",
        m,
        &Str::new(
            "label",
            "LinkBlock.label",
            0,
            LINK_BLOCK_LABEL_MAX_CHARS,
            !url && o.contains_key("to"),
        )
        .label(),
    );
    cx.tappable("", "label", label.as_ref());
    put(&mut o, "label", label);
    put(&mut o, "thumb", cx.file("", m, "thumb", false));
    o
}

fn weather(cx: &mut Cx, m: &M) -> M {
    let mut o = M::new();
    let place = cx.string(
        "",
        m,
        &Str::new(
            "place",
            "WeatherBlock.place",
            WEATHER_BLOCK_PLACE_MIN_CHARS,
            WEATHER_BLOCK_PLACE_MAX_CHARS,
            true,
        )
        .label(),
    );
    cx.name("", "place", place.as_ref());
    put(&mut o, "place", place);
    let l = Lst {
        key: "days",
        lim: "WeatherBlock.days",
        min: WEATHER_BLOCK_DAYS_MIN,
        max: WEATHER_BLOCK_DAYS_MAX,
        req: true,
    };
    let days = cx.list("", m, &l);
    put_all(&mut o, "days", each(cx, "days", days, weather_day));
    o
}

fn weather_day(cx: &mut Cx, path: &str, v: &Value) -> Value {
    let Some(m) = cx.object(path, v, &["day", "sky", "hi", "lo", "rain"]) else {
        return Value::Null;
    };
    let mut o = M::new();
    let day = cx.string(
        path,
        m,
        &Str::new(
            "day",
            "WeatherDay.day",
            WEATHER_DAY_DAY_MIN_CHARS,
            WEATHER_DAY_DAY_MAX_CHARS,
            true,
        )
        .label(),
    );
    cx.name(path, "day", day.as_ref());
    put(&mut o, "day", day);
    put(
        &mut o,
        "sky",
        cx.word(path, m, "sky", true, Sky::as_str).map(Sky::as_str),
    );
    let deg = n(WEATHER_DAY_HI_ABS_MAX);
    put(&mut o, "hi", cx.int(path, m, "hi", true, -deg, deg));
    let deg = n(WEATHER_DAY_LO_ABS_MAX);
    put(&mut o, "lo", cx.int(path, m, "lo", true, -deg, deg));
    put(
        &mut o,
        "rain",
        cx.int(
            path,
            m,
            "rain",
            false,
            n(WEATHER_DAY_RAIN_MIN),
            n(WEATHER_DAY_RAIN_MAX),
        ),
    );
    Value::Object(o)
}

fn checklist(cx: &mut Cx, m: &M) -> M {
    let mut o = M::new();
    let title = cx.string(
        "",
        m,
        &Str::new(
            "title",
            "ChecklistBlock.title",
            0,
            CHECKLIST_BLOCK_TITLE_MAX_CHARS,
            false,
        )
        .label(),
    );
    cx.name("", "title", title.as_ref());
    put(&mut o, "title", title);
    let l = Lst {
        key: "items",
        lim: "ChecklistBlock.items",
        min: CHECKLIST_BLOCK_ITEMS_MIN,
        max: CHECKLIST_BLOCK_ITEMS_MAX,
        req: true,
    };
    let items = cx.list("", m, &l);
    let mut seen = BTreeSet::new();
    put_all(
        &mut o,
        "items",
        each(cx, "items", items, |cx, p, v| {
            checklist_item(cx, p, v, &mut seen)
        }),
    );
    o
}

/// `[a-z0-9-]{1,max}`: an item's id is what a tick is recorded against, so it is plain.
fn item_id_ok(s: &str, max: usize) -> bool {
    (1..=max).contains(&s.chars().count())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn checklist_item(cx: &mut Cx, path: &str, v: &Value, seen: &mut BTreeSet<String>) -> Value {
    let Some(m) = cx.object(path, v, &["id", "label", "sub", "done"]) else {
        return Value::Null;
    };
    let mut o = M::new();
    let id = cx.string(path, m, &Str::new("id", "", 0, usize::MAX, true));
    if let Some(id) = &id {
        if !item_id_ok(id, CHECKLIST_ITEM_ID_MAX_CHARS) {
            cx.refuse(
                &at(path, "id"),
                Code::BadId,
                "lower-case letters, digits and - only, within the limit",
            );
        } else if !seen.insert(id.clone()) {
            cx.refuse(&at(path, "id"), Code::DuplicateId, "ids are unique");
        }
    }
    put(&mut o, "id", id);
    let label = cx.string(
        path,
        m,
        &Str::new(
            "label",
            "ChecklistItem.label",
            CHECKLIST_ITEM_LABEL_MIN_CHARS,
            CHECKLIST_ITEM_LABEL_MAX_CHARS,
            true,
        )
        .label(),
    );
    cx.tappable(path, "label", label.as_ref());
    put(&mut o, "label", label);
    put(
        &mut o,
        "sub",
        cx.string(
            path,
            m,
            &Str::new(
                "sub",
                "ChecklistItem.sub",
                0,
                CHECKLIST_ITEM_SUB_MAX_CHARS,
                false,
            ),
        ),
    );
    put(&mut o, "done", cx.boolean(path, m, "done"));
    Value::Object(o)
}

fn quote(cx: &mut Cx, path: &str, v: &Value) -> Value {
    let Some(m) = cx.object(path, v, &["text", "at"]) else {
        return Value::Null;
    };
    let mut o = M::new();
    put(
        &mut o,
        "text",
        cx.string(
            path,
            m,
            &Str::new(
                "text",
                "Quote.text",
                QUOTE_TEXT_MIN_CHARS,
                QUOTE_TEXT_MAX_CHARS,
                true,
            ),
        ),
    );
    put(
        &mut o,
        "at",
        cx.int(path, m, "at", true, n(QUOTE_AT_MIN), n(QUOTE_AT_MAX)),
    );
    Value::Object(o)
}

fn message(cx: &mut Cx, m: &M) -> M {
    let mut o = M::new();
    let from = cx.string(
        "",
        m,
        &Str::new(
            "from",
            "MessageBlock.from",
            MESSAGE_BLOCK_FROM_MIN_CHARS,
            MESSAGE_BLOCK_FROM_MAX_CHARS,
            true,
        )
        .label(),
    );
    // Who a message is from reads as a name a person trusts: no look-alike spelling. Card words only matter when
    // the message is tapped (`open`), so a sender named Grant passes otherwise.
    if present(m, "open").is_some() {
        cx.tappable("", "from", from.as_ref());
    } else {
        cx.name("", "from", from.as_ref());
    }
    put(&mut o, "from", from);
    for (key, lim, max) in [
        ("role", "MessageBlock.role", MESSAGE_BLOCK_ROLE_MAX_CHARS),
        (
            "service",
            "MessageBlock.service",
            MESSAGE_BLOCK_SERVICE_MAX_CHARS,
        ),
    ] {
        let s = cx.string("", m, &Str::new(key, lim, 0, max, false));
        cx.name("", key, s.as_ref());
        put(&mut o, key, s);
    }
    put(
        &mut o,
        "at",
        cx.int(
            "",
            m,
            "at",
            true,
            n(MESSAGE_BLOCK_AT_MIN),
            n(MESSAGE_BLOCK_AT_MAX),
        ),
    );
    if let Some(q) = present(m, "yours") {
        o.insert("yours".into(), quote(cx, "yours", q));
    }
    put(
        &mut o,
        "text",
        cx.string(
            "",
            m,
            &Str::new(
                "text",
                "MessageBlock.text",
                MESSAGE_BLOCK_TEXT_MIN_CHARS,
                MESSAGE_BLOCK_TEXT_MAX_CHARS,
                true,
            ),
        ),
    );
    if let Some(t) = present(m, "open") {
        o.insert("open".into(), target(cx, "open", t));
    }
    o
}
