//! The twin: a block's plain-text fallback, which only the host writes (docs/plans/dynamic-ui.md, section 5.5).
//! Deterministic: it reads the typed block in the contract's field order and nothing else.

use std::fmt::Write as _;

use crate::r#gen::{
    Block, Body, ChecklistBlock, ChoiceBlock, FALLBACK_MAX_CHARS, Field, FieldKind, FormBlock,
    ImageBlock, LeadKind, LinkBlock, LinkTo, MessageBlock, Row, Sky, WeatherBlock,
};

/// How many rows a twin lists before "(k more)".
const ROWS_LISTED: usize = 5;
/// How much of a url's path a link's twin shows.
const PATH_CHARS: usize = 30;

/// The twin of one block: what `fallback` holds after `validate`. A body this version can't read keeps its fallback.
pub fn twin(block: &Block) -> String {
    let text = match &block.body {
        Body::Text(b) => text(&b.md),
        Body::Rows(b) => rows(&b.items),
        Body::Facts(b) => lines(b.items.iter().map(|f| format!("{}: {}", f.label, f.value))),
        Body::Metric(b) => lines(b.items.iter().map(|m| {
            let mut s = format!("{}: {}", m.label, m.value);
            if let Some(unit) = &m.unit {
                s.push(' ');
                s.push_str(unit);
            }
            if let Some(delta) = &m.delta {
                let _ = write!(s, " ({delta})");
            }
            s
        })),
        Body::Chart(b) => b.alt.clone(),
        Body::Image(b) => image(b),
        Body::Choice(b) => choice(b),
        Body::Form(b) => form(b),
        Body::Progress(b) => {
            let unit = b
                .unit
                .as_deref()
                .map(|u| format!(" {u}"))
                .unwrap_or_default();
            format!("{}: {} of {}{unit}.", b.label, b.done, b.total)
        }
        Body::Link(b) => link(b),
        Body::Weather(b) => weather(b),
        Body::Checklist(b) => checklist(b),
        Body::Message(b) => message(b),
        Body::Unknown { .. } => block.fallback.clone(),
    };
    cap(&text)
}

/// The twins of a list of blocks, a blank line between.
pub fn twin_all(blocks: &[Block]) -> String {
    blocks.iter().map(twin).collect::<Vec<_>>().join("\n\n")
}

/// The ids of the files a list of blocks draws (an image, a thumb lead, a link's thumb), in block order: the caller
/// checks that each exists.
pub fn files(blocks: &[Block]) -> Vec<&str> {
    let mut out = Vec::new();
    for block in blocks {
        match &block.body {
            Body::Image(b) => out.push(b.file.as_str()),
            Body::Rows(b) => out.extend(
                b.items
                    .iter()
                    .filter_map(|r| r.lead.as_ref())
                    .filter(|l| l.kind == LeadKind::Thumb)
                    .filter_map(|l| l.file.as_deref()),
            ),
            Body::Link(b) => out.extend(b.thumb.as_deref()),
            _ => {}
        }
    }
    out
}

fn lines(it: impl Iterator<Item = String>) -> String {
    it.collect::<Vec<_>>().join("\n")
}

fn cap(text: &str) -> String {
    if text.chars().count() <= FALLBACK_MAX_CHARS {
        return text.to_string();
    }
    let mut out: String = text.chars().take(FALLBACK_MAX_CHARS - 1).collect();
    out.push('…');
    out
}

fn text(md: &str) -> String {
    let mut out = strip_pairs(&strip_pairs(&strip_pairs(md, "**"), "*"), "`");
    while out.contains("\n\n\n") {
        out = out.replace("\n\n\n", "\n\n");
    }
    out
}

/// The host of an address: what sits between `://` and the next `/`, `?` or `#`.
fn host(href: &str) -> &str {
    let rest = href.split_once("://").map_or(href, |(_, r)| r);
    rest.split(['/', '?', '#']).next().unwrap_or_default()
}

fn rows(items: &[Row]) -> String {
    // A row's `group` (a day of an itinerary) is printed once, on the first row of each run, so a whole-trip
    // twin still shows its days.
    let mut group: Option<&str> = None;
    let mut out: Vec<String> = items
        .iter()
        .take(ROWS_LISTED)
        .enumerate()
        .map(|(i, r)| {
            let mut s = String::new();
            if let Some(g) = r.group.as_deref().filter(|g| Some(*g) != group) {
                let _ = writeln!(s, "{g}:");
            }
            group = r.group.as_deref().or(group);
            let _ = write!(s, "{}. {}", i + 1, r.title);
            if let Some(trail) = &r.trail {
                let _ = write!(s, " · {trail}");
            }
            if let Some(href) = r.open.as_ref().and_then(|o| o.href.as_deref()) {
                let _ = write!(s, " · {}", host(href));
            }
            s
        })
        .collect();
    if items.len() > ROWS_LISTED {
        out.push(format!("({} more)", items.len() - ROWS_LISTED));
    }
    out.join("\n")
}

fn image(b: &ImageBlock) -> String {
    if b.video == Some(true) {
        let s = b.seconds.unwrap_or(0);
        format!("[video {}:{:02}] {}", s / 60, s % 60, b.alt)
    } else {
        format!("[image] {}", b.alt)
    }
}

fn choice(b: &ChoiceBlock) -> String {
    let multi = b.multi == Some(true);
    let mut out = vec![
        b.ask
            .clone()
            .unwrap_or_else(|| if multi { "Pick any:" } else { "Pick one:" }.to_string()),
    ];
    out.extend(
        b.options
            .iter()
            .enumerate()
            .map(|(i, o)| format!("{}. {}", i + 1, o.label)),
    );
    out.push(if multi {
        "Reply with one or more numbers.".to_string()
    } else {
        let n: Vec<String> = (1..=b.options.len()).map(|i| i.to_string()).collect();
        match n.split_last() {
            Some((last, [])) => format!("Reply {last}."),
            Some((last, rest)) => format!("Reply {} or {last}.", rest.join(", ")),
            None => "Reply with a number.".to_string(),
        }
    });
    out.join("\n")
}

fn field_value(f: &Field) -> String {
    let Some(v) = f.value.as_deref() else {
        return "-".to_string();
    };
    match f.kind {
        FieldKind::Toggle => if v == "true" { "on" } else { "off" }.to_string(),
        FieldKind::PickOne => f
            .options
            .iter()
            .flatten()
            .find(|o| o.id == v)
            .map_or_else(|| v.to_string(), |o| o.label.clone()),
        _ => v.to_string(),
    }
}

fn form(b: &FormBlock) -> String {
    let mut out: Vec<String> = b.title.iter().cloned().collect();
    out.extend(
        b.fields
            .iter()
            .map(|f| format!("{}: {}", f.label, field_value(f))),
    );
    out.push(format!(
        "Reply \"{}\" or tell me what to change.",
        b.submit.to_lowercase()
    ));
    out.join("\n")
}

fn sky(s: Sky) -> &'static str {
    match s {
        Sky::Sun => "sunny",
        Sky::PartSun => "part sun",
        Sky::Cloud => "cloudy",
        Sky::Drizzle => "drizzle",
        Sky::Rain => "rain",
        Sky::Storm => "storms",
        Sky::Wind => "windy",
        Sky::Fog => "fog",
        Sky::Snow => "snow",
        Sky::Unknown => "",
    }
}

fn weather(b: &WeatherBlock) -> String {
    let mut out = vec![format!("Weather in {}:", b.place)];
    out.extend(b.days.iter().map(|d| {
        let mut s = format!("{}: {}, {}/{}", d.day, sky(d.sky), d.hi, d.lo);
        if let Some(rain) = d.rain {
            let _ = write!(s, ", {rain}% rain");
        }
        s
    }));
    out.join("\n")
}

fn checklist(b: &ChecklistBlock) -> String {
    let mut out: Vec<String> = b.title.iter().cloned().collect();
    out.extend(b.items.iter().map(|i| {
        let mark = if i.done == Some(true) { "[x]" } else { "[ ]" };
        match &i.sub {
            Some(sub) => format!("{mark} {} ({sub})", i.label),
            None => format!("{mark} {}", i.label),
        }
    }));
    out.join("\n")
}

fn message(b: &MessageBlock) -> String {
    let mut who = b.from.clone();
    if let Some(role) = &b.role {
        let _ = write!(who, ", {role}");
    }
    if let Some(service) = &b.service {
        let _ = write!(who, " ({service})");
    }
    match &b.yours {
        Some(q) => format!("You: {}\n{who}: {}", q.text, b.text),
        None => format!("{who}: {}", b.text),
    }
}

fn link(b: &LinkBlock) -> String {
    let label = b.label.clone();
    if b.to != LinkTo::Url {
        return label.or_else(|| b.r#ref.clone()).unwrap_or_default();
    }
    let href = b.href.as_deref().unwrap_or_default();
    let rest = href.split_once("://").map_or(href, |(_, r)| r);
    let (h, path) = rest
        .split_once(['/', '?', '#'])
        .map_or((rest, ""), |(h, _)| (h, &rest[h.len()..]));
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let path = if path == "/" { "" } else { path };
    let shown: String = path.chars().take(PATH_CHARS).collect();
    let cut = if path.chars().count() > PATH_CHARS {
        "…"
    } else {
        ""
    };
    let address = format!("{h}{shown}{cut}");
    match label {
        Some(l) => format!("{l}\n{address}"),
        None => address,
    }
}

/// `text` without the markers that come in pairs: one opens at a non-space and one closes after a non-space, with
/// something between. A lone `*` ("5 * 3 = 15") stays.
fn strip_pairs(text: &str, marker: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(marker) {
        let after = &rest[i + marker.len()..];
        let opens = after.chars().next().is_some_and(|c| !c.is_whitespace());
        let close = opens
            .then(|| {
                after.match_indices(marker).map(|(j, _)| j).find(|&j| {
                    j > 0
                        && after[..j]
                            .chars()
                            .next_back()
                            .is_some_and(|c| !c.is_whitespace())
                })
            })
            .flatten();
        if let Some(j) = close {
            out.push_str(&rest[..i]);
            out.push_str(&after[..j]);
            rest = &after[j + marker.len()..];
        } else {
            out.push_str(&rest[..i + marker.len()]);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}
