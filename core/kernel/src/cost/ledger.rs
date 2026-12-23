//! The cost ledger (`<machine>/cost.db`): `db()` and `sync()` of `kernel/bin/kith-cost`. One row per API request, copied
//! out of Claude Code's transcripts so it outlives their cleanup; `runs` says which kith agent (and person) a session was.
//! Sync is the only write this module makes besides the schema.
//!
//! Every launch of a person with a limit syncs here first, and several start at once, so no caller may hold the ledger for
//! long: transcripts are read with no lock held, only what is new in them is read, the write is one short transaction that
//! begins as a writer, and a run that finds nothing new writes nothing. It stays a rollback journal (no WAL): other
//! programs open `cost.db` read-only.

use super::Paths;
use rusqlite::{
    Connection, OptionalExtension as _, TransactionBehavior, params, types::Value as Sql,
};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long a connection waits for another writer before it gives up (SQLite's own default is 5 s). A writer here takes
/// well under a second; the wait is for a first sync of everything or an older kith holding the file while it parses. It
/// stays under the host's 20 s for `cost limit` (`limits.rs`, `CHECK`), so the caller hears the answer rather than none.
pub(super) const WAIT: Duration = Duration::from_secs(15);

/// The wait of `tag`, the `SessionStart` hook, which Claude Code ends after 10 s (`launch/settings.rs`).
pub(super) const HOOK_WAIT: Duration = Duration::from_secs(9);

/// The tables, indexes and the person/provider columns exactly as `kith-cost` creates them (the text is what `sqlite_master`
/// keeps, and the difftest compares it).
const SCHEMA: &str = include_str!("schema.sql");
const VIEW: &str = include_str!("view.sql");

/// Dollars per `MTok`: input, output, cache read, cache write 5m, cache write 1h. First matching key wins.
const PRICES: [(&str, [f64; 5]); 8] = [
    ("fable", [10.0, 50.0, 0.25, 12.5, 20.0]),
    ("mythos", [10.0, 50.0, 0.25, 12.5, 20.0]),
    ("opus-5-5", [4.0, 20.0, 0.20, 5.0, 8.0]),
    ("opus", [5.0, 25.0, 0.50, 6.25, 10.0]),
    ("sonnet-5", [2.0, 10.0, 0.20, 2.5, 4.0]),
    ("sonnet", [3.0, 15.0, 0.30, 3.75, 6.0]),
    ("haiku-5", [0.10, 0.50, 0.01, 0.125, 0.20]),
    ("haiku", [1.0, 5.0, 0.10, 1.25, 2.0]),
];

/// The columns `runs` got after it was first made: the person a run was for (`KITH_PERSON`; null is the owner), then
/// which harness and which login answered, and the login's whole id.
const ADDED: [&str; 4] = ["person", "provider", "account", "account_id"];

/// Opens the ledger, creating what is missing (`db()`).
pub fn open(p: &Paths) -> rusqlite::Result<Connection> {
    open_waiting(p, WAIT)
}

/// `open` with the caller's own wait for other writers.
pub(super) fn open_waiting(p: &Paths, wait: Duration) -> rusqlite::Result<Connection> {
    let path = p.db();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut c = Connection::open(path)?;
    c.busy_timeout(wait)?;
    if !complete(&c)? {
        create(&mut c)?;
    }
    Ok(c)
}

fn run_columns(c: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut st = c.prepare("pragma table_info(runs)")?;
    st.query_map([], |r| r.get::<_, String>(1))?.collect()
}

/// A view's text from its name on: SQLite keeps the words before it in its own spelling.
fn view_body(sql: &str) -> &str {
    let body = sql.split_once("hq_req").map_or("", |(_, body)| body);
    body.trim_end().trim_end_matches(';')
}

fn view_is_current(c: &Connection) -> rusqlite::Result<bool> {
    let sql: Option<String> = c
        .query_row(
            "select sql from sqlite_master where name = 'hq_req'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(sql.is_some_and(|sql| view_body(&sql) == view_body(VIEW)))
}

/// Whether there is nothing to create. Asked first because creating takes the write lock.
fn complete(c: &Connection) -> rusqlite::Result<bool> {
    let tables: i64 = c.query_row(
        "select count(*) from sqlite_master where name in ('req', 'seen', 'runs', 'req_ts', 'req_session')",
        [],
        |r| r.get(0),
    )?;
    if tables != 5 || !view_is_current(c)? {
        return Ok(false);
    }
    let columns = run_columns(c)?;
    Ok(ADDED.iter().all(|a| columns.iter().any(|c| c == a)))
}

/// Creates what is missing, looking again under the write lock: another process may have just done it.
fn create(c: &mut Connection) -> rusqlite::Result<()> {
    let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute_batch(SCHEMA)?;
    let columns = run_columns(&tx)?;
    for col in ADDED {
        if !columns.iter().any(|c| c == col) {
            tx.execute(&format!("alter table runs add column {col} text"), [])?;
        }
    }
    if !view_is_current(&tx)? {
        tx.execute_batch("drop view if exists hq_req")?;
        tx.execute_batch(VIEW)?;
    }
    tx.commit()
}

/// What Python's `bool(x)` says of a JSON value.
pub fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// The whitespace of Python's `str.strip()` and `str.split()`: Unicode `White_Space`, plus the four separators Python adds (U+001C to U+001F).
fn py_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// `' '.join(t.split())[:100]`
fn turn_text(t: &str) -> String {
    let words: Vec<&str> = t.split(py_space).filter(|w| !w.is_empty()).collect();
    words.join(" ").chars().take(100).collect()
}

/// A number from a transcript: `0` when it is missing, an integer or a float as it is.
fn count(u: &Value, key: &str) -> Sql {
    match u.get(key) {
        Some(Value::Number(n)) => n
            .as_i64()
            .map(Sql::Integer)
            .or_else(|| n.as_f64().map(Sql::Real))
            .unwrap_or(Sql::Integer(0)),
        _ => Sql::Integer(0),
    }
}

fn num(u: Option<&Value>) -> f64 {
    u.and_then(Value::as_f64).unwrap_or(0.0)
}

/// `price(model, u)`: list price in dollars of one request; `None` for a model with no price.
pub fn price(model: Option<&str>, u: &Value) -> Option<f64> {
    let model = model.unwrap_or("");
    let p = PRICES
        .iter()
        .find(|(k, _)| model.contains(k))
        .map(|(_, p)| *p)?;
    let cc = u.get("cache_creation").filter(|c| c.is_object());
    let cc_get = |k: &str| cc.and_then(|c| c.get(k));
    let w1h = num(cc_get("ephemeral_1h_input_tokens"));
    let w5m = match cc_get("ephemeral_5m_input_tokens") {
        Some(v) => num(Some(v)),
        None => num(u.get("cache_creation_input_tokens")) - w1h,
    };
    let c = (num(u.get("input_tokens")) * p[0]
        + num(u.get("output_tokens")) * p[1]
        + num(u.get("cache_read_input_tokens")) * p[2]
        + w5m * p[3]
        + w1h * p[4])
        / 1e6;
    Some(
        c * if u.get("speed").and_then(Value::as_str) == Some("fast") {
            2.0
        } else {
            1.0
        },
    )
}

/// A transcript field as the text the ledger keeps: a string as it is, a number as its digits, else nothing.
fn text_of(v: Option<&Value>) -> Option<String> {
    match v {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

type Row = Vec<Sql>;

/// The turn a transcript line starts, when it is something a person typed: not a meta line, a tool's result or a command.
fn prompt_of(d: &serde_json::Map<String, Value>) -> Option<String> {
    if d.get("type").and_then(Value::as_str) != Some("user") || truthy(d.get("isMeta")) {
        return None;
    }
    let t = match d.get("message").and_then(|m| m.get("content")) {
        Some(Value::Array(blocks)) => blocks
            .iter()
            .find(|b| b.is_object() && b.get("type").and_then(Value::as_str) == Some("text"))
            .and_then(|b| b.get("text")),
        other => other,
    };
    match t {
        Some(Value::String(t))
            if !t.trim_matches(py_space).is_empty()
                && !t.trim_start_matches(py_space).starts_with('<') =>
        {
            Some(turn_text(t))
        }
        _ => None,
    }
}

/// A transcript line that is a request: its message id, the message and its usage.
fn request_of(d: &serde_json::Map<String, Value>) -> Option<(String, &Value, &Value)> {
    let m = d.get("message")?;
    let u = m.get("usage");
    if d.get("type").and_then(Value::as_str) != Some("assistant")
        || !truthy(u)
        || !truthy(m.get("id"))
        || m.get("model").and_then(Value::as_str) == Some("<synthetic>")
    {
        return None;
    }
    Some((text_of(m.get("id"))?, m, u.filter(|u| u.is_object())?))
}

/// The requests in a stretch of a transcript, by message id (a streamed message is logged once per content block; the last
/// copy has the final usage), in the order the ids first appeared. `turn` is the prompt in force where the stretch starts.
fn requests(
    file: impl BufRead,
    sub: bool,
    agent: &str,
    mut turn: Option<String>,
) -> std::io::Result<Vec<Row>> {
    let mut order: Vec<String> = Vec::new();
    let mut rows: HashMap<String, Row> = HashMap::new();
    // One line at a time, decoded as it is read: a transcript can be hundreds of megabytes.
    let mut file = file;
    let mut buf = Vec::new();
    loop {
        buf.clear();
        if file.read_until(b'\n', &mut buf)? == 0 {
            break;
        }
        let line = String::from_utf8_lossy(&buf);
        let Ok(Value::Object(d)) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if !sub && let Some(t) = prompt_of(&d) {
            turn = Some(t);
        }
        let Some((id, m, u)) = request_of(&d) else {
            continue;
        };
        let model = m.get("model").and_then(Value::as_str);
        let opt = |s: Option<String>| s.map_or(Sql::Null, Sql::Text);
        let row = vec![
            Sql::Text(id.clone()),
            opt(text_of(d.get("sessionId"))),
            opt(text_of(d.get("timestamp"))),
            Sql::Text(if truthy(d.get("cwd")) {
                text_of(d.get("cwd")).unwrap_or_default()
            } else {
                String::new()
            }),
            opt(model.map(str::to_owned)),
            Sql::Text(agent.to_owned()),
            opt(turn.clone()),
            count(u, "input_tokens"),
            count(u, "output_tokens"),
            count(u, "cache_read_input_tokens"),
            count(u, "cache_creation_input_tokens"),
            price(model, u).map_or(Sql::Null, Sql::Real),
        ];
        if rows.insert(id.clone(), row).is_none() {
            order.push(id);
        }
    }
    Ok(order
        .into_iter()
        .filter_map(|id| rows.remove(&id))
        .collect())
}

/// How far before the last size read a grown transcript is read again. Claude Code appends, but may cut its last lines off
/// and write others in their place (a reply that failed half way); re-read rows replace themselves. A file changed further
/// back than that is told by the ledger not holding the requests that were in this stretch (`ids_before`), and is read
/// whole. What that can't tell: a change before the stretch in a file whose requests in the stretch (or the nearest one
/// before it) the ledger already has, as when a copy of a session is put over it.
const REREAD: u64 = 256 * 1024;

/// How much of a transcript is read at a time going backwards.
const BACK: u64 = 1 << 20;

/// The bytes before `end`, at most `BACK` of them, and where they begin.
fn chunk_before(f: &mut File, end: u64) -> std::io::Result<(u64, Vec<u8>)> {
    let from = end.saturating_sub(BACK);
    f.seek(SeekFrom::Start(from))?;
    let mut bytes = Vec::new();
    f.by_ref().take(end - from).read_to_end(&mut bytes)?;
    Ok((from, bytes))
}

/// Where the line holding byte `at` begins.
fn line_start(f: &mut File, at: u64) -> std::io::Result<u64> {
    let mut end = at;
    while end > 0 {
        let (from, bytes) = chunk_before(f, end)?;
        if let Some(i) = bytes.iter().rposition(|b| *b == b'\n') {
            return Ok(from + i as u64 + 1);
        }
        end = from;
    }
    Ok(0)
}

/// What `pick` makes of the last line before `end` (the start of a line) that it makes anything of. Only lines holding
/// `word` are parsed.
fn last_before<T>(
    f: &mut File,
    end: u64,
    word: &str,
    pick: impl Fn(&serde_json::Map<String, Value>) -> Option<T>,
) -> std::io::Result<Option<T>> {
    let mut end = end;
    // the end of a line whose beginning is in an earlier chunk
    let mut cut: Vec<u8> = Vec::new();
    while end > 0 {
        let (from, mut bytes) = chunk_before(f, end)?;
        bytes.append(&mut cut);
        let first_newline = bytes.iter().position(|b| *b == b'\n');
        let whole = match first_newline {
            _ if from == 0 => 0,
            Some(i) => i + 1,
            None => {
                cut = bytes;
                end = from;
                continue;
            }
        };
        for line in bytes[whole..].split(|b| *b == b'\n').rev() {
            let line = String::from_utf8_lossy(line);
            // most lines don't hold the word: don't parse them to find out
            if line.contains(word)
                && let Ok(Value::Object(d)) = serde_json::from_str::<Value>(&line)
                && let Some(found) = pick(&d)
            {
                return Ok(Some(found));
            }
        }
        bytes.truncate(whole);
        cut = bytes;
        end = from;
    }
    Ok(None)
}

/// The message ids that must be in the ledger if the file still holds what was read of it, up to `read` bytes: those of the
/// requests on the whole lines between `from` (a line start) and `read`, else that of the nearest request before `from`.
/// A line that was only half written then is not among them.
fn ids_before(f: &mut File, from: u64, read: u64) -> std::io::Result<Vec<String>> {
    f.seek(SeekFrom::Start(from))?;
    let mut lines = BufReader::new(f.by_ref().take(read - from));
    let mut ids = Vec::new();
    let mut buf = Vec::new();
    while lines.read_until(b'\n', &mut buf)? > 0 && buf.ends_with(b"\n") {
        if let Ok(Value::Object(d)) = serde_json::from_str::<Value>(&String::from_utf8_lossy(&buf))
            && let Some((id, ..)) = request_of(&d)
        {
            ids.push(id);
        }
        buf.clear();
    }
    if ids.is_empty() {
        ids.extend(last_before(f, from, "\"usage\"", |d| {
            request_of(d).map(|(id, ..)| id)
        })?);
    }
    Ok(ids)
}

/// Where to start reading a transcript of `size` bytes that had `read` when it was last read, and the ids that must be in
/// the ledger for that to hold (`ids_before`). A new or shrunk file, or one with no request to tell by, is read whole.
fn tail_of(f: &mut File, read: Option<i64>, size: u64) -> std::io::Result<(u64, Vec<String>)> {
    let Some(read) = read
        .and_then(|r| u64::try_from(r).ok())
        .filter(|read| *read <= size)
    else {
        return Ok((0, Vec::new()));
    };
    let from = line_start(f, read.saturating_sub(REREAD))?;
    if from == 0 {
        return Ok((0, Vec::new()));
    }
    let ids = ids_before(f, from, read)?;
    Ok((if ids.is_empty() { 0 } else { from }, ids))
}

/// Whether the ledger holds every one of these requests.
fn holds(c: &Connection, ids: &[String]) -> rusqlite::Result<bool> {
    let mut st = c.prepare_cached("select 1 from req where id = ?")?;
    for id in ids {
        if !st.exists([id])? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The requests of a transcript from `from` (a line start) up to its first `size` bytes.
fn requests_from(
    mut f: File,
    from: u64,
    size: u64,
    sub: bool,
    agent: &str,
) -> std::io::Result<Vec<Row>> {
    let turn = if sub {
        None
    } else {
        last_before(&mut f, from, "\"user\"", prompt_of)?
    };
    f.seek(SeekFrom::Start(from))?;
    requests(BufReader::new(f.take(size - from)), sub, agent, turn)
}

/// Python's `str(x)` for the two fields of a subagent's `.meta.json` that name it.
fn py_str(v: Option<&Value>, default: &str) -> String {
    match v {
        None => default.to_owned(),
        Some(Value::Null) => "None".to_owned(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => if *b { "True" } else { "False" }.to_owned(),
        Some(other) => crate::secrets::pyjson::dumps(other),
    }
}

/// `glob.glob(pattern)` for the three shapes the ledger reads: each `*` is one path part that does not start with a dot.
fn list(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}

fn jsonl_in(dir: &Path) -> Vec<PathBuf> {
    list(dir)
        .into_iter()
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect()
}

/// Every transcript under the Claude config folders: the main one and each extra account's own.
fn transcripts(p: &Paths) -> Vec<PathBuf> {
    let mut roots = vec![p.projects()];
    roots.extend(
        list(&p.accounts_claude())
            .into_iter()
            .map(|d| d.join("projects")),
    );
    let mut files = Vec::new();
    for root in roots {
        for project in list(&root) {
            files.extend(jsonl_in(&project));
            for session in list(&project) {
                files.extend(jsonl_in(&session.join("subagents")));
            }
        }
    }
    files
}

/// One transcript's new requests, and what `seen` said of it before it was read.
pub(super) struct Parsed {
    pub(super) path: String,
    pub(super) read: Option<i64>,
    pub(super) size: i64,
    pub(super) rows: Vec<Row>,
}

/// Rows gathered before they are written, so a first sync of everything does not hold them all, or the lock, at once.
const BATCH: usize = 5_000;

/// Writes what was read, in one transaction that only writes; how many requests it wrote. It begins as a writer: one that
/// reads first and writes later can be told "busy" at once, with no wait.
pub(super) fn store(
    c: &mut Connection,
    files: &[Parsed],
    bridge: &[(String, String)],
) -> rusqlite::Result<usize> {
    let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut updated = 0;
    for f in files {
        let now: Option<i64> = tx
            .query_row("select size from seen where path = ?", [&f.path], |r| {
                r.get(0)
            })
            .optional()?;
        // Someone else wrote this file while we read it, at least as far as we got: an older read must not put back an
        // earlier copy of a reply or move `seen` backwards. A size nobody changed is ours to replace, also with a smaller
        // one (the file shrank).
        if now != f.read && now.is_some_and(|n| n >= f.size) {
            continue;
        }
        for row in &f.rows {
            tx.execute(
                "insert or replace into req values (?,?,?,?,?,?,?,?,?,?,?,?)",
                rusqlite::params_from_iter(row),
            )?;
        }
        tx.execute(
            "insert or replace into seen values (?, ?)",
            params![f.path, f.size],
        )?;
        updated += f.rows.len();
    }
    for (session, agent) in bridge {
        let _ = tx.execute(
            "insert or ignore into runs (session, agent, via) values (?, ?, 'discord')",
            params![session, agent],
        );
    }
    tx.commit()?;
    Ok(updated)
}

/// `sync(c, quiet)`: copies new usage into the ledger; the line `kith-cost sync` prints (`None` when quiet).
pub fn sync(c: &mut Connection, p: &Paths, quiet: bool) -> rusqlite::Result<Option<String>> {
    let seen: HashMap<String, i64> = {
        let mut st = c.prepare("select path, size from seen")?;
        st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
            .collect::<Result<_, _>>()?
    };
    let files = transcripts(p);
    let mut pending: Vec<Parsed> = Vec::new();
    let mut updated = 0;
    for f in &files {
        let Ok(size) = std::fs::metadata(f).map(|m| m.len()) else {
            continue;
        };
        let key = f.to_string_lossy().into_owned();
        let read = seen.get(&key).copied();
        let stored = i64::try_from(size).unwrap_or(i64::MAX);
        if read == Some(stored) {
            continue;
        }
        let sub = key.contains("/subagents/");
        let agent = if sub {
            let meta = PathBuf::from(format!(
                "{}.meta.json",
                key.strip_suffix(".jsonl").unwrap_or(&key)
            ));
            match std::fs::read_to_string(&meta)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            {
                Some(m) if m.is_object() => format!(
                    "{}: {}",
                    py_str(m.get("agentType"), "agent"),
                    py_str(m.get("description"), "")
                ),
                _ => "subagent".to_owned(),
            }
        } else {
            "main".to_owned()
        };
        // a file that can't be read keeps its `seen`, so it is tried again
        let Ok(mut file) = File::open(f) else {
            continue;
        };
        let Ok((mut from, ids)) = tail_of(&mut file, read, size) else {
            continue;
        };
        // not the file that was read: replaced, or cut back and written anew
        if !holds(c, &ids)? {
            from = 0;
        }
        let Ok(rows) = requests_from(file, from, size, sub, &agent) else {
            continue;
        };
        pending.push(Parsed {
            path: key,
            read,
            size: stored,
            rows,
        });
        if pending.iter().map(|f| f.rows.len()).sum::<usize>() >= BATCH {
            updated += store(c, &pending, &[])?;
            pending.clear();
        }
    }
    let bridge = untagged(c, bridge_runs(p))?;
    if !pending.is_empty() || !bridge.is_empty() {
        updated += store(c, &pending, &bridge)?;
    }
    Ok((!quiet).then(|| {
        format!(
            "synced {} transcripts, {updated} requests updated",
            files.len()
        )
    }))
}

/// The sessions of `runs` that have no row yet.
fn untagged(
    c: &Connection,
    runs: Vec<(String, String)>,
) -> rusqlite::Result<Vec<(String, String)>> {
    let mut st = c.prepare("select 1 from runs where session = ?")?;
    let mut new = Vec::new();
    for run in runs {
        if !st.exists([&run.0])? {
            new.push(run);
        }
    }
    Ok(new)
}

/// Discord runs before tagging: the bridge's thread table names the session of each agent (`BRIDGE_STATE`). Any trouble
/// reading it skips all of it, as the `try` around the Python does.
fn bridge_runs(p: &Paths) -> Vec<(String, String)> {
    let Some(state) = std::fs::read_to_string(p.bridge_state())
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
    else {
        return Vec::new();
    };
    let Some(top) = state.as_object() else {
        return Vec::new();
    };
    let Some(Value::Object(threads)) = top.get("threads") else {
        return Vec::new();
    };
    let mut rows: Vec<(String, String)> = Vec::new();
    let mut v2: Vec<(String, String)> = Vec::new();
    for t in threads.values() {
        let Some(t) = t.as_object() else {
            return Vec::new();
        };
        if truthy(t.get("session_id"))
            && truthy(t.get("agent"))
            && let (Some(s), Some(a)) = (text_of(t.get("session_id")), text_of(t.get("agent")))
        {
            rows.push((s, a));
        }
        match t.get("sessions") {
            Some(Value::Object(m)) => {
                for (a, sid) in m {
                    if truthy(Some(sid))
                        && let Some(s) = text_of(Some(sid))
                    {
                        v2.push((s, a.clone()));
                    }
                }
            }
            Some(other) if truthy(Some(other)) => return Vec::new(),
            _ => {}
        }
    }
    rows.extend(v2);
    rows
}
