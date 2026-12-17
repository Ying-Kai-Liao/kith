//! `host.jsonl`: the host's log for programs and agents, beside `host.log`, which stays the text for people.
//!
//! One JSON object per line, one per event: `ts` (UTC, milliseconds), `level` (lowercase), `module` (the tracing
//! target, the Rust module path), `message`, and the event's own tracing fields as keys, typed as they were logged
//! (numbers stay numbers, `true` stays a boolean, everything else is a string). `kith logs` reads it.
//!
//! **The ids.** The same thing has the same key everywhere, so one filter finds a person, a room or a run across the
//! log: `person`, `room`, `bot`, `run`, `goal`, `device`. A call site that spelled one `bot_id` or
//! `run_id` is written under the plain name ([`canonical`]); new call sites use the plain name themselves. A bot's
//! turn is one `run`: `bot run started` and `bot run ended` (or `bot run failed`, with `error`) carry the same `run`.
//!
//! **What never goes in.** This layer is fed by the same events as `host.log`, through the same filter, and writes
//! only what an event itself carries: no spans, no environment, no message text of its own. So it holds what the text
//! log holds and nothing more: a call site that must not log a secret or a person's words does not log it to either
//! file, and the rule stays where it always was, at the call site (`the_json_log_holds_nothing_the_text_log_does_not`
//! checks the one thing this layer could add). Values are cut at [`MAX_VALUE`] bytes so a line stays small.
//!
//! **Size.** The file is rotated by size ([`MAX_BYTES`]): at the limit it becomes `host.jsonl.1` (replacing the one
//! before) and a new one starts, so the two together never pass twice the limit.

use serde_json::{Map, Number, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tracing::field::{Field, Visit};
use tracing::{Event, Subscriber};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::{Context, SubscriberExt};
use tracing_subscriber::{EnvFilter, Layer};

/// The file's name in the host's data folder.
pub const FILE: &str = "host.jsonl";
/// The size at which the file is rotated.
pub const MAX_BYTES: u64 = 20 * 1024 * 1024;
/// The longest a string value goes in, in bytes.
pub const MAX_VALUE: usize = 4096;
/// Spellings call sites used before the plain keys (`person`, `room`, `bot`, `run`, `goal`, `device`), and the key each
/// is written under.
const ALIASES: [(&str, &str); 6] = [
    ("person_id", "person"),
    ("room_id", "room"),
    ("bot_id", "bot"),
    ("run_id", "run"),
    ("goal_id", "goal"),
    ("device_id", "device"),
];
/// The keys of the line itself: a field of the same name is written as `field_<name>`.
const RESERVED: [&str; 4] = ["ts", "level", "module", "message"];

/// The key an event field is written under.
fn canonical(name: &str) -> String {
    if RESERVED.contains(&name) {
        return format!("field_{name}");
    }
    ALIASES.iter().find(|(alias, _)| *alias == name).map_or_else(|| name.to_owned(), |(_, key)| (*key).to_owned())
}

fn cut(text: &str) -> String {
    if text.len() <= MAX_VALUE {
        return text.to_owned();
    }
    let mut end = MAX_VALUE;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

/// An event's fields, typed.
#[derive(Default)]
struct Fields {
    message: Option<String>,
    values: Vec<(String, Value)>,
}

impl Fields {
    fn put(&mut self, field: &Field, value: Value) {
        if field.name() == "message" {
            self.message = Some(match value {
                Value::String(s) => s,
                other => other.to_string(),
            });
        } else {
            self.values.push((field.name().to_owned(), value));
        }
    }
}

impl Visit for Fields {
    fn record_i64(&mut self, field: &Field, value: i64) {
        self.put(field, Value::from(value));
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.put(field, Value::from(value));
    }
    fn record_i128(&mut self, field: &Field, value: i128) {
        self.put(field, i64::try_from(value).map_or_else(|_| Value::String(value.to_string()), Value::from));
    }
    fn record_u128(&mut self, field: &Field, value: u128) {
        self.put(field, u64::try_from(value).map_or_else(|_| Value::String(value.to_string()), Value::from));
    }
    fn record_f64(&mut self, field: &Field, value: f64) {
        self.put(field, Number::from_f64(value).map_or(Value::Null, Value::Number));
    }
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.put(field, Value::Bool(value));
    }
    fn record_str(&mut self, field: &Field, value: &str) {
        self.put(field, Value::String(cut(value)));
    }
    fn record_error(&mut self, field: &Field, value: &(dyn std::error::Error + 'static)) {
        self.put(field, Value::String(cut(&value.to_string())));
    }
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.put(field, Value::String(cut(&format!("{value:?}"))));
    }
}

/// One event as its line (without the newline).
fn line(event: &Event<'_>, now: chrono::DateTime<chrono::Utc>) -> String {
    let meta = event.metadata();
    let mut fields = Fields::default();
    event.record(&mut fields);
    let mut object = Map::new();
    object.insert("ts".into(), now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true).into());
    object.insert("level".into(), meta.level().as_str().to_lowercase().into());
    object.insert("module".into(), meta.target().into());
    object.insert("message".into(), cut(&fields.message.unwrap_or_default()).into());
    // The plain keys first, so one that came with its old spelling keeps its own value and the old one stays as written.
    let (aliased, plain): (Vec<_>, Vec<_>) =
        fields.values.into_iter().partition(|(name, _)| ALIASES.iter().any(|(alias, _)| *alias == name.as_str()));
    for (name, value) in plain {
        object.insert(canonical(&name), value);
    }
    for (name, value) in aliased {
        let key = canonical(&name);
        object.entry(key).or_insert_with(|| value.clone());
        if object[&canonical(&name)] != value {
            object.insert(name, value);
        }
    }
    Value::Object(object).to_string()
}

/// The layer: every event of the subscriber it is added to, as a line in `out`.
pub struct JsonLayer<W> {
    out: W,
}

impl<W> JsonLayer<W> {
    pub fn new(out: W) -> Self {
        Self { out }
    }
}

impl<S, W> Layer<S> for JsonLayer<W>
where
    S: Subscriber,
    W: for<'a> MakeWriter<'a> + 'static,
{
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let mut text = line(event, chrono::Utc::now());
        text.push('\n');
        // One write per event; a failed write is dropped: a log line must never take a task down.
        let _ = self.out.make_writer().write_all(text.as_bytes());
    }
}

/// A file that is replaced by a new one at `max` bytes, the old one kept as `<name>.1`.
pub struct RotatingFile {
    path: PathBuf,
    max: u64,
    state: Mutex<State>,
}

struct State {
    file: Option<std::fs::File>,
    written: u64,
}

impl RotatingFile {
    /// Opens `path` for appending; None when it can't be opened (the host goes on without the file).
    pub fn open(path: &Path, max: u64) -> Option<Self> {
        let file = std::fs::OpenOptions::new().create(true).append(true).open(path).ok()?;
        let written = file.metadata().map_or(0, |m| m.len());
        Some(Self { path: path.to_owned(), max, state: Mutex::new(State { file: Some(file), written }) })
    }

    fn rotate(&self, state: &mut State) {
        state.file = None;
        let old = self.path.with_extension("jsonl.1");
        let _ = std::fs::remove_file(&old);
        let _ = std::fs::rename(&self.path, &old);
        state.file = std::fs::OpenOptions::new().create(true).append(true).open(&self.path).ok();
        state.written = 0;
    }
}

/// What a `MakeWriter` hands the layer for one event.
pub struct Handle<'a>(&'a RotatingFile);

impl Write for Handle<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let mut state = self.0.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.written > 0 && state.written + buf.len() as u64 > self.0.max {
            self.0.rotate(&mut state);
        }
        if state.file.is_none() {
            // A rotation that could not open the new file is tried again with the next line, not at the next start.
            state.file = std::fs::OpenOptions::new().create(true).append(true).open(&self.0.path).ok();
            state.written = 0;
        }
        let Some(file) = state.file.as_mut() else { return Ok(buf.len()) };
        file.write_all(buf)?;
        state.written += buf.len() as u64;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for RotatingFile {
    type Writer = Handle<'a>;

    fn make_writer(&'a self) -> Self::Writer {
        Handle(self)
    }
}

/// The host's subscriber: `text` (the host.log lines, as before) and, when there is one, the JSON file, both fed by
/// the same events through one `filter`.
pub fn subscriber<T, J>(filter: EnvFilter, text: T, json: Option<JsonLayer<J>>) -> impl Subscriber + Send + Sync
where
    T: for<'a> MakeWriter<'a> + Send + Sync + 'static,
    J: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    tracing_subscriber::registry()
        .with(filter)
        // A failed log write would be reported with `eprintln!`, which panics when stderr is gone too (a closed
        // terminal, a full disk): a log line must never take a task down.
        .with(tracing_subscriber::fmt::layer().with_writer(text).log_internal_errors(false))
        .with(json)
}

/// The file in `dir`, ready to be added to the host's subscriber.
pub fn open(dir: &Path) -> Option<JsonLayer<RotatingFile>> {
    RotatingFile::open(&dir.join(FILE), MAX_BYTES).map(JsonLayer::new)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Arc;

    #[derive(Clone, Default)]
    struct Tap(Arc<Mutex<Vec<u8>>>);

    impl Write for Tap {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> MakeWriter<'a> for Tap {
        type Writer = Tap;
        fn make_writer(&'a self) -> Tap {
            self.clone()
        }
    }

    impl Tap {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }
    }

    fn capture(emit: impl FnOnce()) -> (String, Vec<Value>) {
        let (text, json) = (Tap::default(), Tap::default());
        let filter = EnvFilter::new("debug");
        let subscriber = subscriber(filter, text.clone(), Some(JsonLayer::new(json.clone())));
        tracing::subscriber::with_default(subscriber, emit);
        let lines = json.text().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        (text.text(), lines)
    }

    #[test]
    fn an_event_is_one_object_with_its_fields_typed_and_the_ids_under_their_plain_keys() {
        let (_, lines) = capture(|| {
            tracing::warn!(
                bot_id = "b1",
                person = "kai",
                run_id = "r9",
                total_ms = 42_u64,
                ok = false,
                "it went wrong"
            );
        });
        assert_eq!(lines.len(), 1);
        let e = &lines[0];
        assert_eq!(e["level"], "warn");
        assert_eq!(e["module"], module_path!());
        assert_eq!(e["message"], "it went wrong");
        assert_eq!((&e["bot"], &e["person"], &e["run"]), (&json!("b1"), &json!("kai"), &json!("r9")));
        assert_eq!(e["total_ms"], 42, "a number stays a number");
        assert_eq!(e["ok"], false, "a boolean stays a boolean");
        assert!(e.get("bot_id").is_none() && e.get("run_id").is_none());
        let ts = e["ts"].as_str().unwrap();
        assert!(ts.ends_with('Z') && ts.len() == 24, "{ts}");
    }

    #[test]
    fn a_field_named_like_a_key_of_the_line_does_not_replace_it() {
        let (_, lines) = capture(|| tracing::info!(level = "x", ts = 1_u64, "m"));
        assert_eq!(lines[0]["level"], "info");
        assert_eq!(lines[0]["field_level"], "x");
        assert_eq!(lines[0]["field_ts"], 1);
    }

    #[test]
    fn the_plain_key_wins_over_an_alias_that_came_with_it() {
        let (_, lines) = capture(|| tracing::info!(bot_id = "old", bot = "new", "m"));
        assert_eq!(lines[0]["bot"], "new");
        assert_eq!(lines[0]["bot_id"], "old");
    }

    #[test]
    fn a_long_value_is_cut_on_a_character_boundary() {
        let long = "é".repeat(MAX_VALUE);
        let (_, lines) = capture(|| tracing::info!(error = long.as_str(), "m"));
        let cut = lines[0]["error"].as_str().unwrap();
        assert!(cut.len() <= MAX_VALUE + '…'.len_utf8() && cut.ends_with('…'));
    }

    #[test]
    fn the_json_log_holds_nothing_the_text_log_does_not() {
        // Both files are fed by one subscriber's events. Every string value of the JSON line is in the text line of
        // the same event, so what a call site keeps out of host.log (a token, a person's words) is out of both.
        let (text, lines) = capture(|| {
            tracing::info!(person = "kai", room = "r1", error = "refused: no access", "a person was turned away");
            tracing::debug!(bot = "b2", "a debug line");
        });
        assert_eq!(lines.len(), 2);
        let text_lines: Vec<&str> = text.lines().collect();
        assert_eq!(text_lines.len(), 2);
        for (event, text) in lines.iter().zip(text_lines) {
            for (key, value) in event.as_object().unwrap() {
                if let (Some(value), "message" | "person" | "room" | "bot" | "error") = (value.as_str(), key.as_str()) {
                    assert!(text.contains(value), "{key}={value} is in the JSON line but not in the text: {text}");
                }
            }
        }
        assert!(!text.contains("\"ts\""), "the text log is still text");
    }

    #[test]
    fn the_file_is_replaced_at_its_size_and_the_old_one_kept() {
        let dir = std::env::temp_dir().join(format!("kith-jsonlog-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        let file = RotatingFile::open(&path, 300).unwrap();
        let subscriber = tracing_subscriber::registry().with(JsonLayer::new(file));
        tracing::subscriber::with_default(subscriber, || {
            for n in 0..20 {
                tracing::info!(n, "a line of some length to fill the file up");
            }
        });
        let now = std::fs::read_to_string(&path).unwrap();
        let before = std::fs::read_to_string(dir.join("host.jsonl.1")).unwrap();
        assert!(now.len() <= 300 && before.len() <= 300, "{} {}", now.len(), before.len());
        let last: Value = serde_json::from_str(now.lines().last().unwrap()).unwrap();
        assert_eq!(last["n"], 19, "the newest line is in the new file");
        assert!(now.lines().chain(before.lines()).all(|l| serde_json::from_str::<Value>(l).is_ok()), "whole lines");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_lost_at_a_rotation_is_opened_again_with_the_next_line() {
        let dir = std::env::temp_dir().join(format!("kith-jsonlog-lost-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        let file = RotatingFile::open(&path, 1000).unwrap();
        // What a failed reopen leaves: no file, and nothing to write to.
        file.state.lock().unwrap().file = None;
        std::fs::remove_dir_all(&dir).unwrap();
        file.make_writer().write_all(b"lost\n").unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        file.make_writer().write_all(b"kept\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "kept\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_that_cannot_be_opened_is_no_file() {
        assert!(RotatingFile::open(Path::new("/nonexistent-dir-for-test/host.jsonl"), 10).is_none());
    }
}
