//! Project pages (P2 of docs/plans/dynamic-ui.md; architect's design p2, section 2): `page.get`, `page.glances`,
//! `page.fill` and `page.bind` over `project_pages` and `section_data`.
//!
//! A section's data is stored with the schema it was validated under (`Kind::schema`: kind, section, place, block rules
//! and the resolved filler) and shown only while that schema equals the section's current one. So a kind edit, a rebind
//! or an agent's rename hides data with no write, and no ordering of those can show data under other rules (A2).
//!
//! The lock lesson of 2026-11-21: `with_core` reads the store and nothing else. The kinds folder, projects.json and the
//! agents folder are read between the lock phases, never inside one. The kinds come from the core's own kernel folder
//! (`Where::kernel`), never from a call's `kernel` param: a run on another CLI version must not fill under schemas the
//! host's reads never show.

use std::path::{Path, PathBuf};

use kith_api::Principal;
use kith_kernel::kinds::{self, Kind};
use kith_kernel::paths::Paths;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};

use crate::error::{Error, Result};
use crate::wake::CoreLock;

mod bind;
mod fill;
mod get;
#[cfg(test)]
mod tests;

/// The default kind: no binding row means this one.
pub(crate) const DEFAULT_KIND: &str = "kith/topics";

/// The rows this module answers.
pub(crate) fn serves(method: &str) -> bool {
    matches!(
        method,
        "page.get" | "page.glances" | "page.fill" | "page.bind"
    )
}

/// The folders a call reads between its lock phases.
#[derive(Clone, Debug)]
pub(crate) struct Where {
    /// The core's own kernel folder; its `kinds/` is the only place kinds are read from.
    pub kernel: PathBuf,
    pub agents: PathBuf,
    /// Where projects.json is.
    pub state: PathBuf,
}

impl Where {
    /// The folders the core was opened with, and the kernel it reads kinds from (see [`kernel_of`]).
    pub(crate) fn of(own: &Paths) -> Self {
        Self {
            kernel: kernel_of(
                std::env::var_os("KITH_KERNEL"),
                &own.machine,
                &own.home.join("kernel"),
            ),
            agents: own.agents.clone(),
            state: own.state.clone(),
        }
    }

    pub(crate) fn kinds_dir(&self) -> String {
        kinds::dir(&self.kernel).display().to_string()
    }
}

/// The kernel folder the core's kinds come from, as the host finds its own (`find_kernel`): a set `$KITH_KERNEL` alone,
/// else the installed CLI's `cli/current`, else the flat install, and only then `fallback` (`<home>/kernel`, which on a
/// dev Mac follows a checkout). One answer for every call, never the call's own `kernel` param: a run on another CLI
/// version must not fill under schemas the host's reads never show. Looked up per call, so `kith update` applies at once.
fn kernel_of(env: Option<std::ffi::OsString>, machine: &Path, fallback: &Path) -> PathBuf {
    if let Some(k) = env.filter(|k| !k.is_empty()) {
        return PathBuf::from(k);
    }
    let shipped = "share/kith/kernel";
    [
        machine.join("cli/current").join(shipped),
        machine.join(shipped),
    ]
    .into_iter()
    .find(|k| kinds::dir(k).is_dir())
    .unwrap_or_else(|| fallback.to_path_buf())
}

/// One call. `who` is the connection's principal: `page.fill` reads it (the Host carries a run's agent).
pub(crate) fn call(
    lock: &impl CoreLock,
    who: Principal,
    method: &str,
    params: &Value,
    at: &Where,
) -> Result<Value> {
    match method {
        "page.get" => get::get(lock, params, at),
        "page.glances" => get::glances(lock, at),
        "page.fill" => fill::fill(lock, who, params, at, &|| {}),
        "page.bind" => bind::bind(lock, params, at),
        _ => Err(Error::NotServed(format!(
            "kith-core: {method} is not answered in the core yet"
        ))),
    }
}

/// A project's binding row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Binding {
    pub kind: String,
    pub agent: Option<String>,
    pub kind_hash: String,
    pub inputs: String,
    pub rev: i64,
    pub at: i64,
}

/// What a fill left in one section.
#[derive(Clone, Debug)]
pub(super) struct Data {
    pub section: String,
    pub schema: String,
    pub blocks: String,
    pub filled_by: String,
    pub run: Option<String>,
    pub rev: i64,
    pub at: i64,
}

pub(super) fn read_binding(conn: &Connection, project: &str) -> Result<Option<Binding>> {
    Ok(conn
        .query_row(
            "SELECT kind, agent, kind_hash, inputs, rev, at FROM project_pages WHERE project = ?1",
            [project],
            |r| {
                Ok(Binding {
                    kind: r.get(0)?,
                    agent: r.get(1)?,
                    kind_hash: r.get(2)?,
                    inputs: r.get(3)?,
                    rev: r.get(4)?,
                    at: r.get(5)?,
                })
            },
        )
        .optional()?)
}

pub(super) fn read_data(conn: &Connection, project: &str) -> Result<Vec<Data>> {
    let mut st = conn.prepare(
        "SELECT section, schema, blocks, filled_by, run, rev, at FROM section_data
         WHERE project = ?1 ORDER BY section",
    )?;
    let rows = st
        .query_map([project], |r| {
            Ok(Data {
                section: r.get(0)?,
                schema: r.get(1)?,
                blocks: r.get(2)?,
                filled_by: r.get(3)?,
                run: r.get(4)?,
                rev: r.get(5)?,
                at: r.get(6)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// The kind a binding names, read from the core's own kernel folder.
pub(super) fn load(at: &Where, full: &str) -> std::result::Result<Kind, kinds::Error> {
    kinds::load(&at.kernel, full)
}

/// The agent a section's schema is taken for: the binding's, or none for a kind that has no agent sections.
pub(super) fn filler(b: Option<&Binding>) -> &str {
    b.and_then(|b| b.agent.as_deref()).unwrap_or("")
}

/// A required, non-empty text param.
pub(super) fn text<'a>(p: &'a Value, key: &str) -> Result<&'a str> {
    match p.get(key) {
        Some(Value::String(s)) if !s.is_empty() => Ok(s),
        _ => Err(Error::BadParams(format!(
            "kith-core: {key} is required text"
        ))),
    }
}

/// An optional text param: absent or null is none, anything but text is refused.
pub(super) fn opt_text<'a>(p: &'a Value, key: &str) -> Result<Option<&'a str>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if !s.is_empty() => Ok(Some(s)),
        _ => Err(Error::BadParams(format!("kith-core: {key} is text"))),
    }
}

pub(super) fn flag(p: &Value, key: &str) -> Result<bool> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        _ => Err(Error::BadParams(format!(
            "kith-core: {key} is true or false"
        ))),
    }
}

/// A project id as a call names it: bounded text with no control characters.
pub(super) fn project_of(p: &Value) -> Result<&str> {
    let id = text(p, "project")?;
    if id.chars().count() > 128 || id.chars().any(char::is_control) {
        return Err(Error::BadParams(
            "kith-core: project is a project id (up to 128 characters)".into(),
        ));
    }
    Ok(id)
}

pub(super) fn now_ms() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// An answer that is a refusal as data: `{ok: false, code, ...extra}`.
pub(super) fn said(code: &str, extra: Value) -> Value {
    let mut v = json!({"ok": false, "code": code});
    if let (Some(o), Value::Object(x)) = (v.as_object_mut(), extra) {
        o.extend(x);
    }
    v
}

/// The text a store holds JSON in, back as a value (a damaged column reads as `default`).
pub(super) fn parse_or(text: &str, default: Value) -> Value {
    serde_json::from_str(text).unwrap_or(default)
}
