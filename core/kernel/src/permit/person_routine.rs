//! `routine_add`, `routines` and `routine_remove` for a guest's own chat: their routines on this agent, in words that name
//! nothing of the owner's. Sent on the run's own socket with the key the host gave this chat's process (`KITH_RUN_ROUTINES`;
//! the launch drops it from every run started from here). The host takes who is asking from the run token, reads no person or
//! agent from the line, and decides every call whatever was listed (`serve/host/src/runauth/person_routines.rs`).

use super::Env;
use super::host::call_host;
use super::routine::create_body;
use crate::launch::room::is_room_person;
use serde_json::{Map, Value, json};
use std::time::Duration;

const CALL_S: u64 = 30;
const KEY_ENV: &str = "KITH_RUN_ROUTINES";

/// Offered to a person's own chat alone: the host's key, the run's pair, and no owner pair.
pub fn available(env: &Env) -> bool {
    env.get("KITH_PERSON").is_some_and(|p| !is_room_person(p))
        && env.get(KEY_ENV).is_some()
        && env.get("KITH_RUN_TOKEN").is_some()
        && env.get("KITH_RUN_SOCKET").is_some()
        && env.get("KITH_ASK_TOKEN").is_none()
}

#[allow(clippy::needless_pass_by_value)]
fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({"name": name, "description": description,
           "inputSchema": {"type": "object", "properties": properties, "required": required}})
}

/// The three tool definitions, under the owner's names.
pub fn defs() -> Vec<Value> {
    vec![
        tool(
            "routine_add",
            "Set a reminder or a watch for the person you are talking with: a task you run on your own on a schedule, whose \
             results arrive in this chat. Give exactly one schedule: `cron` (a 5-field cron expression) with `tz`, `every` \
             (seconds, at least 300), or `at` (once: epoch milliseconds, or an ISO-8601 time with an offset). A cron needs the \
             person's own time zone: ask them where they are if you don't know. Write `task` self-contained: each run starts \
             with no memory of this conversation. Give a stable `id` to replace the same routine instead of adding a second one. \
             A refusal says why; tell the person.",
            json!({"cron": {"type": "string", "description": "a 5-field cron expression, e.g. 0 9 * * 1-5"},
                   "tz": {"type": "string", "description": "the person's IANA time zone, e.g. Europe/Paris; needed with cron"},
                   "every": {"type": "integer", "description": "run every this many seconds (at least 300)"},
                   "at": {"description": "run once at this time: epoch milliseconds, or ISO-8601 with an offset, e.g. 2026-12-09T09:00:00+01:00"},
                   "task": {"type": "string", "description": "what to do on each run, self-contained, at most 2000 characters"},
                   "name": {"type": "string", "description": "a short label, at most 200 characters"},
                   "id": {"type": "string", "description": "a stable name (a-z, 0-9, -), at most 40: the same id replaces"},
                   "timeout": {"type": "integer", "description": "stop a run after this many seconds (1 to 86400)"}}),
            &["task"],
        ),
        tool(
            "routines",
            "List the routines of the person you are talking with. Use it before adding one, to replace or remove what is \
             already there.",
            json!({}),
            &[],
        ),
        tool(
            "routine_remove",
            "Remove one of this person's routines by its id (routines lists them).",
            json!({"id": {"type": "string", "description": "the id from routines"}}),
            &["id"],
        ),
    ]
}

/// One line to the host with the key, and its answer. `what` is "set", "listed" or "removed": the refusal the agent reads.
fn ask(
    method: &str,
    mut body: Map<String, Value>,
    env: &Env,
    what: &str,
) -> Result<Map<String, Value>, String> {
    let key = env.get(KEY_ENV).unwrap_or_default();
    body.insert("key".to_owned(), key.into());
    let Some(reply) = call_host(env, method, &body, Duration::from_secs(CALL_S)) else {
        return Err(format!(
            "Not {what}: routines can't be reached right now. Tell the person, and carry on."
        ));
    };
    if reply.get("ok") == Some(&Value::Bool(true)) {
        return Ok(reply);
    }
    let why = reply
        .get("detail")
        .or_else(|| reply.get("error"))
        .and_then(Value::as_str)
        .map(|d| d.trim().trim_end_matches('.'))
        .filter(|d| !d.is_empty())
        .unwrap_or("it was refused");
    Err(format!("Not {what}: {why}."))
}

/// The text the agent is told for one `routine_add` call.
pub fn routine_add(a: &Map<String, Value>, env: &Env) -> String {
    let body = match create_body(a) {
        Ok(b) => b,
        Err(why) => return format!("Not set: {why}"),
    };
    match ask("routineAdd", body, env, "set") {
        Ok(r) => {
            let id = r.get("id").and_then(Value::as_str).unwrap_or("?");
            let replaced = if r.get("replaced") == Some(&Value::Bool(true)) {
                ", replacing the earlier one with the same id"
            } else {
                ""
            };
            format!("Routine {id} set{replaced}. Its results will arrive in this chat.")
        }
        Err(why) => why,
    }
}

fn when(ms: &Value) -> Option<String> {
    let at = chrono::DateTime::from_timestamp_millis(ms.as_i64()?)?;
    Some(at.format("%Y-%m-%d %H:%M UTC").to_string())
}

/// The host's trigger object in words.
fn schedule(t: &Value) -> String {
    match t["type"].as_str() {
        Some("cron") => format!(
            "cron {} {}",
            t["expr"].as_str().unwrap_or(""),
            t["tz"].as_str().unwrap_or("")
        ),
        Some("interval") => format!("every {} seconds", t["every"]),
        Some("once") => {
            when(&t["at"]).map_or_else(|| "once".to_owned(), |at| format!("once, {at}"))
        }
        _ => String::new(),
    }
}

/// The text the agent is told for one `routines` call.
pub fn routines(_: &Map<String, Value>, env: &Env) -> String {
    let reply = match ask("routines", Map::new(), env, "listed") {
        Ok(r) => r,
        Err(why) => return why,
    };
    let rows = reply
        .get("routines")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if rows.is_empty() {
        return "No routines are set.".to_owned();
    }
    let lines: Vec<String> = rows
        .iter()
        .map(|r| {
            let s = |k: &str| r[k].as_str().unwrap_or("");
            let paused = if r["paused"] == true { ", paused" } else { "" };
            let next = when(&r["next"]).map_or_else(String::new, |at| format!(", next {at}"));
            let last = r["last"]["state"]
                .as_str()
                .map_or_else(String::new, |state| format!(", last run {state}"));
            format!(
                "- {} ({}{paused}{next}{last}): {}",
                s("id"),
                schedule(&r["schedule"]),
                s("name")
            )
        })
        .collect();
    format!("{} routine(s):\n{}", lines.len(), lines.join("\n"))
}

/// The text the agent is told for one `routine_remove` call.
pub fn routine_remove(a: &Map<String, Value>, env: &Env) -> String {
    let Some(id) = a
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|i| !i.is_empty())
    else {
        return "Not removed: give the id of the routine (routines lists them).".to_owned();
    };
    let body = Map::from_iter([("id".to_owned(), id.into())]);
    match ask("routineRemove", body, env, "removed") {
        Ok(_) => format!("Routine {id} removed."),
        Err(why) => why,
    }
}
