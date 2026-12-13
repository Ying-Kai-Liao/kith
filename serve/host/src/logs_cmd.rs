//! `kith logs`: reads the host's JSON log (`host.jsonl`, see `jsonlog`) and nothing else. It opens the file for reading
//! only, never starts or asks the host, and works with the host down.
//!
//! ```text
//! kith logs --since 10m --level warn --bot b1        the matching events, oldest first, the last 100
//! kith logs --run 3f9a…                              one bot run, from `bot run started` to its end
//! kith logs --summary --since 1d                     groups: how often each message came, first and last time
//! ```
//!
//! A filter keeps an event only when it matches (all of them together): `--person`, `--room`, `--bot`, `--run` equal
//! the event's key of that name; `--level` is that level and above; `--module` is a part of the module path; `--grep`
//! is a part of the message or of any text field (not case sensitive); `--since` is a span (`30s`, `10m`, `2h`, `1d`)
//! or a time (`2026-12-13T03:00:00Z`).
//!
//! `--summary` groups by module and message with the numbers and ids in it replaced (`<n>`, `<id>`), so a message that
//! differs only by a count, an address or a bot id is one row.

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::BufRead;
use std::path::{Path, PathBuf};

/// How many events are shown when `--limit` is not given.
pub const DEFAULT_LIMIT: usize = 100;

#[derive(Debug, Default)]
pub struct Filter {
    pub since: Option<DateTime<Utc>>,
    pub person: Option<String>,
    pub room: Option<String>,
    pub bot: Option<String>,
    pub run: Option<String>,
    /// The lowest level shown, as a rank (see [`rank`]).
    pub level: Option<u8>,
    pub module: Option<String>,
    pub grep: Option<String>,
}

/// error 4, warn 3, info 2, debug 1, trace 0; None for a word that is no level.
pub fn rank(level: &str) -> Option<u8> {
    match level.to_ascii_lowercase().as_str() {
        "error" => Some(4),
        "warn" | "warning" => Some(3),
        "info" => Some(2),
        "debug" => Some(1),
        "trace" => Some(0),
        _ => None,
    }
}

/// `30s`, `10m`, `2h`, `1d` before `now`, or an RFC 3339 time.
pub fn parse_since(text: &str, now: DateTime<Utc>) -> Result<DateTime<Utc>> {
    let text = text.trim();
    if let Some(unit) = text.chars().last().filter(|c| matches!(c, 's' | 'm' | 'h' | 'd'))
        && let Ok(n) = text[..text.len() - 1].parse::<i64>()
        && n >= 0
    {
        let seconds = match unit {
            's' => 1,
            'm' => 60,
            'h' => 3600,
            _ => 86_400,
        };
        return chrono::Duration::try_seconds(n.saturating_mul(seconds))
            .and_then(|span| now.checked_sub_signed(span))
            .ok_or_else(|| anyhow::anyhow!("--since {text:?}: that is further back than any time there is"));
    }
    DateTime::parse_from_rfc3339(text).map(|t| t.with_timezone(&Utc)).map_err(|_| {
        anyhow::anyhow!("--since {text:?}: use a span like 30s, 10m, 2h, 1d or a time like 2026-12-13T03:00:00Z")
    })
}

impl Filter {
    pub fn matches(&self, event: &Value) -> bool {
        let text = |key: &str| event.get(key).and_then(Value::as_str);
        let same = |want: &Option<String>, key: &str| want.as_deref().is_none_or(|w| text(key) == Some(w));
        if !(same(&self.person, "person")
            && same(&self.room, "room")
            && same(&self.bot, "bot")
            && same(&self.run, "run"))
        {
            return false;
        }
        if let Some(least) = self.level
            && text("level").and_then(rank).is_none_or(|r| r < least)
        {
            return false;
        }
        if let Some(module) = &self.module
            && !text("module").is_some_and(|m| m.contains(module.as_str()))
        {
            return false;
        }
        if let Some(since) = self.since
            && text("ts").and_then(|t| DateTime::parse_from_rfc3339(t).ok()).is_none_or(|t| t < since)
        {
            return false;
        }
        if let Some(grep) = &self.grep {
            let grep = grep.to_lowercase();
            let found = event.as_object().is_some_and(|o| {
                o.iter().any(|(k, v)| k != "ts" && v.as_str().is_some_and(|s| s.to_lowercase().contains(&grep)))
            });
            if !found {
                return false;
            }
        }
        true
    }
}

/// The files to read, oldest first: the rotated one, then the current.
pub fn files(dir: &Path) -> Vec<PathBuf> {
    let current = dir.join(crate::jsonlog::FILE);
    [current.with_extension("jsonl.1"), current].into_iter().filter(|p| p.is_file()).collect()
}

/// The events of `files` that pass `filter`, in file order. A line that is not an event is skipped.
pub fn read(files: &[PathBuf], filter: &Filter) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    for path in files {
        let file = std::fs::File::open(path).with_context(|| format!("reading {}", path.display()))?;
        for line in std::io::BufReader::new(file).lines() {
            let Ok(line) = line else { continue };
            if let Ok(event @ Value::Object(_)) = serde_json::from_str::<Value>(&line)
                && filter.matches(&event)
            {
                out.push(event);
            }
        }
    }
    Ok(out)
}

/// One event as a line for a person: time, level, module, message, then the other fields as `key=value`.
pub fn show(event: &Value) -> String {
    let get = |k: &str| event.get(k).and_then(Value::as_str).unwrap_or_default();
    let mut line = format!("{} {:<5} {} {}", get("ts"), get("level").to_uppercase(), get("module"), get("message"));
    for (key, value) in event.as_object().into_iter().flatten() {
        if matches!(key.as_str(), "ts" | "level" | "module" | "message") {
            continue;
        }
        match value {
            Value::String(s) => _ = write!(line, " {key}={s:?}"),
            other => _ = write!(line, " {key}={other}"),
        }
    }
    line
}

/// A message with what varies replaced: a number by `<n>`, a uuid or a long hex run by `<id>`.
pub fn template(message: &str) -> String {
    let mut out = String::new();
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if word.is_empty() {
            return;
        }
        let hex = word.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
        if word.len() >= 8 && hex && word.chars().any(|c| c.is_ascii_digit()) {
            out.push_str("<id>");
        } else if word.chars().all(|c| c.is_ascii_digit()) {
            out.push_str("<n>");
        } else {
            out.push_str(word);
        }
        word.clear();
    };
    for c in message.chars() {
        if c.is_ascii_alphanumeric() || c == '-' {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// A group of the summary.
#[derive(Debug, PartialEq, Eq)]
pub struct Group {
    pub count: usize,
    pub level: String,
    pub module: String,
    pub message: String,
    pub first: String,
    pub last: String,
}

/// The events grouped by level, module and message template, the most frequent first.
pub fn summarize(events: &[Value]) -> Vec<Group> {
    let mut groups: BTreeMap<(String, String, String), Group> = BTreeMap::new();
    for event in events {
        let get = |k: &str| event.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
        let (level, module, message, ts) = (get("level"), get("module"), template(&get("message")), get("ts"));
        let group = groups.entry((level.clone(), module.clone(), message.clone())).or_insert_with(|| Group {
            count: 0,
            level,
            module,
            message,
            first: ts.clone(),
            last: ts.clone(),
        });
        group.count += 1;
        if ts < group.first {
            group.first.clone_from(&ts);
        }
        if ts > group.last {
            group.last = ts;
        }
    }
    let mut groups: Vec<Group> = groups.into_values().collect();
    groups.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.module.cmp(&b.module)));
    groups
}

fn show_group(g: &Group) -> String {
    format!(
        "{:>6}  {:<5} {}  {}\n        first {}  last {}",
        g.count,
        g.level.to_uppercase(),
        g.module,
        g.message,
        g.first,
        g.last
    )
}

/// What the command was asked for.
pub struct Request {
    pub filter: Filter,
    pub summary: bool,
    pub json: bool,
    pub limit: usize,
}

/// Prints lines to stdout; a reader that closed the pipe (`| head`) ends the output quietly.
fn print_lines(lines: impl Iterator<Item = String>) -> Result<()> {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    for line in lines {
        match writeln!(out, "{line}") {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => return Ok(()),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// Runs the command over `dir` (the host's data folder), printing to stdout.
pub fn run(dir: &Path, request: &Request) -> Result<()> {
    let files = files(dir);
    if files.is_empty() {
        bail!(
            "no {} in {}: the host writes it once it runs a version that has this command",
            crate::jsonlog::FILE,
            dir.display()
        );
    }
    let events = read(&files, &request.filter)?;
    if request.summary {
        let groups = summarize(&events);
        if request.json {
            return print_lines(groups.iter().map(|g| {
                serde_json::json!({"count": g.count, "level": g.level, "module": g.module, "message": g.message, "first": g.first, "last": g.last}).to_string()
            }));
        }
        let head = format!("{} events in {} groups", events.len(), groups.len());
        return print_lines(std::iter::once(head).chain(groups.iter().map(show_group)));
    }
    let shown = &events[events.len().saturating_sub(request.limit)..];
    print_lines(shown.iter().map(|event| if request.json { event.to_string() } else { show(event) }))?;
    if shown.len() < events.len() {
        eprintln!("{} earlier events not shown (--limit {})", events.len() - shown.len(), request.limit);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn event(ts: &str, level: &str, module: &str, message: &str, extra: Value) -> Value {
        let mut e = json!({"ts": ts, "level": level, "module": module, "message": message});
        if let Value::Object(map) = extra {
            for (k, v) in map {
                e[k] = v;
            }
        }
        e
    }

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-13T04:00:00Z").unwrap().with_timezone(&Utc)
    }

    #[test]
    fn since_is_a_span_back_from_now_or_a_time() {
        assert_eq!(parse_since("10m", now()).unwrap().to_rfc3339(), "2026-12-13T03:50:00+00:00");
        assert_eq!(parse_since("1d", now()).unwrap().to_rfc3339(), "2026-12-12T04:00:00+00:00");
        assert_eq!(parse_since("2026-12-13T03:00:00Z", now()).unwrap().to_rfc3339(), "2026-12-13T03:00:00+00:00");
        assert!(parse_since("soon", now()).is_err());
        assert!(parse_since("-5m", now()).is_err());
        assert!(parse_since("100000000d", now()).is_err(), "too far back is an error, not a crash");
        assert!(parse_since("9223372036854775807d", now()).is_err());
    }

    #[test]
    fn filters_keep_an_event_only_when_all_of_them_match() {
        let e = event(
            "2026-12-13T03:55:00.000Z",
            "warn",
            "kith::agent::bot::hq",
            "Couldn't start the agent",
            json!({"bot": "b1", "person": "kai", "run": "r1", "error": "EACCES"}),
        );
        let f = |f: Filter| f.matches(&e);
        assert!(f(Filter::default()));
        assert!(f(Filter { bot: Some("b1".into()), person: Some("kai".into()), ..Filter::default() }));
        assert!(!f(Filter { bot: Some("b1".into()), person: Some("jasmine".into()), ..Filter::default() }));
        assert!(!f(Filter { room: Some("r".into()), ..Filter::default() }), "no room on the event");
        assert!(f(Filter { level: rank("warn"), ..Filter::default() }));
        assert!(f(Filter { level: rank("info"), ..Filter::default() }), "info and up includes a warn");
        assert!(!f(Filter { level: rank("error"), ..Filter::default() }));
        assert!(f(Filter { module: Some("bot::hq".into()), ..Filter::default() }));
        assert!(!f(Filter { module: Some("telegram".into()), ..Filter::default() }));
        assert!(f(Filter { grep: Some("eacces".into()), ..Filter::default() }), "any text field, not case sensitive");
        assert!(!f(Filter { grep: Some("2026".into()), ..Filter::default() }), "the time is not searched");
        assert!(f(Filter { since: Some(now() - chrono::Duration::minutes(10)), ..Filter::default() }));
        assert!(!f(Filter { since: Some(now() - chrono::Duration::minutes(2)), ..Filter::default() }));
    }

    #[test]
    fn a_message_that_differs_by_a_number_or_an_id_is_one_template() {
        assert_eq!(
            template("telegram/hq: poll failed: 429 (too many requests); waiting 5s"),
            "telegram/hq: poll failed: <n> (too many requests); waiting 5s"
        );
        assert_eq!(template("bot 15462285-e997-4f77-95d7-3fc726816256 started"), "bot <id> started");
        assert_eq!(template("tidying failed; it retries later"), "tidying failed; it retries later");
        assert_eq!(template("push-to-talk"), "push-to-talk", "a word is not an id");
    }

    #[test]
    fn the_summary_counts_each_group_with_its_first_and_last_time_most_frequent_first() {
        let m = "kith::channels::telegram";
        let events = vec![
            event("2026-12-13T03:00:00.000Z", "warn", m, "poll failed: 429", json!({})),
            event("2026-12-13T03:05:00.000Z", "warn", m, "poll failed: 500", json!({})),
            event("2026-12-13T03:02:00.000Z", "warn", m, "poll failed: 429", json!({})),
            event("2026-12-13T03:01:00.000Z", "info", "kith", "start-up", json!({})),
        ];
        let groups = summarize(&events);
        assert_eq!(groups.len(), 2);
        assert_eq!(
            groups[0],
            Group {
                count: 3,
                level: "warn".into(),
                module: m.into(),
                message: "poll failed: <n>".into(),
                first: "2026-12-13T03:00:00.000Z".into(),
                last: "2026-12-13T03:05:00.000Z".into(),
            }
        );
        assert_eq!(groups[1].count, 1);
    }

    #[test]
    fn it_reads_the_rotated_file_then_the_current_one_and_skips_lines_that_are_not_events() {
        let dir = std::env::temp_dir().join(format!("kith-logs-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let line = |n: u32| event("2026-12-13T03:00:00.000Z", "info", "m", &format!("n{n}"), json!({})).to_string();
        std::fs::write(dir.join("host.jsonl.1"), format!("{}\n", line(1))).unwrap();
        std::fs::write(dir.join("host.jsonl"), format!("{}\nnot json\n[1]\n{}\n", line(2), line(3))).unwrap();
        let events = read(&files(&dir), &Filter::default()).unwrap();
        let said: Vec<&str> = events.iter().map(|e| e["message"].as_str().unwrap()).collect();
        assert_eq!(said, ["n1", "n2", "n3"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_log_that_is_not_there_says_so() {
        let dir = std::env::temp_dir().join(format!("kith-logs-none-{}", uuid::Uuid::new_v4()));
        let request = Request { filter: Filter::default(), summary: false, json: false, limit: 10 };
        let said = run(&dir, &request).unwrap_err().to_string();
        assert!(said.contains("host.jsonl"), "{said}");
    }

    #[test]
    fn a_person_sees_the_fields_after_the_message() {
        let e = event("2026-12-13T03:00:00.000Z", "warn", "m", "failed", json!({"bot": "b1", "ms": 12}));
        assert_eq!(show(&e), "2026-12-13T03:00:00.000Z WARN  m failed bot=\"b1\" ms=12");
    }
}
