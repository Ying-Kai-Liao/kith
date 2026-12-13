//! `routine_add`, `routines` and `routine_remove`: an owner's agent that cannot reach Kith from Bash (a Codex run in its box: no
//! `owner.sock`, so `kith schedule add` cannot work) sets, lists and removes its own routines (schedules). Built like the
//! follow-up tools (`followup.rs`): one line on the owner's run socket (`KITH_ASK_TOKEN`, `KITH_ASK_SOCKET`); the host takes the
//! agent from the token, so no agent is ever sent from here, and it enforces the interval floor, the `rt-*` id rules and the
//! caps. Only a time schedule, a task and a few labels are carried: no person, harness, model, webhook or event.

use super::Env;
use super::followup::{offered, time};
use super::host::call_host_ask;
use serde_json::{Map, Value, json};
use std::time::Duration;

const CALL_S: u64 = 30;

pub const TOOLS: [&str; 3] = ["routine_add", "routines", "routine_remove"];

/// The tools are offered under the same rule as the follow-up tools: an owner pair and no person.
pub fn available(env: &Env) -> bool {
    offered(env)
}

#[allow(clippy::needless_pass_by_value)]
fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({"name": name, "description": description,
           "inputSchema": {"type": "object", "properties": properties, "required": required}})
}

/// The three tool definitions.
pub fn defs() -> Vec<Value> {
    vec![
        tool(
            "routine_add",
            "Create a routine: a job that runs on its own on a schedule, as you, with the task you give. This is Kith's own routine \
             (the same as `kith schedule add`); never send the person to another app's automations. Give exactly one schedule: \
             `cron` (a 5-field cron expression, with `tz` as an IANA zone if not the Mac's), `every` (seconds, at least 300), or \
             `at` (once: epoch milliseconds, or an ISO-8601 time with an offset). Write `task` self-contained: each run starts with \
             no memory of this conversation. Give a stable `id` (a-z, 0-9, -) to replace the same routine instead of adding a second \
             one. The answer says whether it was set; a refusal says what to do.",
            json!({"cron": {"type": "string", "description": "a 5-field cron expression, e.g. 0 9 * * 1-5"},
                   "tz": {"type": "string", "description": "IANA time zone for the cron, e.g. Australia/Sydney"},
                   "every": {"type": "integer", "description": "run every this many seconds (at least 300)"},
                   "at": {"description": "run once at this time: epoch milliseconds, or ISO-8601 with an offset, e.g. 2026-12-09T09:00:00+11:00"},
                   "task": {"type": "string", "description": "what to do on each run, self-contained, at most 2000 characters"},
                   "name": {"type": "string", "description": "a short label, at most 200 characters"},
                   "id": {"type": "string", "description": "a stable name (a-z, 0-9, -): the same id replaces instead of adding"},
                   "timeout": {"type": "integer", "description": "stop a run after this many seconds (1 to 86400)"}}),
            &["task"],
        ),
        tool(
            "routines",
            "List your own routines (id, schedule, task). Use it before adding one, to replace or remove what is already there.",
            json!({}),
            &[],
        ),
        tool(
            "routine_remove",
            "Remove one of your routines by its id (routines lists them).",
            json!({"id": {"type": "string", "description": "the id from routines"}}),
            &["id"],
        ),
    ]
}

fn text(a: &Map<String, Value>, k: &str, max: usize) -> Result<Option<String>, String> {
    match a.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if !s.trim().is_empty() => {
            let s = s.trim();
            if s.chars().count() > max {
                Err(format!("{k} is at most {max} characters."))
            } else {
                Ok(Some(s.to_owned()))
            }
        }
        _ => Err(format!("{k} is text.")),
    }
}

fn whole(a: &Map<String, Value>, k: &str) -> Result<Option<i64>, String> {
    let bad = || format!("{k} is a whole number of seconds.");
    match a.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n.as_i64().map(Some).ok_or_else(bad),
        Some(Value::String(s)) => s.trim().parse::<i64>().map(Some).map_err(|_| bad()),
        _ => Err(bad()),
    }
}

/// The tool's arguments as the host's line. Only the fields the host reads are carried; whatever else the model passes (an agent,
/// a person, a harness, a model, an effort, a webhook, an event) is dropped here.
pub fn create_body(a: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let task = text(a, "task", 2000)?.ok_or("Give the routine its task, as text.")?;
    let present = |k: &str| a.get(k).is_some_and(|v| !v.is_null());
    if ["cron", "every", "at"]
        .into_iter()
        .filter(|k| present(k))
        .count()
        != 1
    {
        return Err(
            "give exactly one schedule: cron (with tz), every (seconds), or at (once).".to_owned(),
        );
    }
    let mut out = Map::new();
    if let Some(c) = text(a, "cron", 200)? {
        out.insert("cron".to_owned(), c.into());
        if let Some(tz) = text(a, "tz", 100)? {
            out.insert("tz".to_owned(), tz.into());
        }
    } else if let Some(e) = whole(a, "every")? {
        if e < 1 {
            return Err("every is a positive number of seconds.".to_owned());
        }
        out.insert("every".to_owned(), e.into());
    } else if let Some(at) = a.get("at").filter(|v| !v.is_null()) {
        out.insert("at".to_owned(), time(at, "at")?.into());
    }
    out.insert("task".to_owned(), task.into());
    if let Some(n) = text(a, "name", 200)? {
        out.insert("name".to_owned(), n.into());
    }
    if let Some(id) = text(a, "id", 100)? {
        if !id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            return Err("id uses only a-z, 0-9 and -.".to_owned());
        }
        out.insert("id".to_owned(), id.into());
    }
    if let Some(t) = whole(a, "timeout")? {
        if !(1..=86400).contains(&t) {
            return Err("timeout is between 1 and 86400 seconds.".to_owned());
        }
        out.insert("timeout".to_owned(), t.into());
    }
    Ok(out)
}

/// A refusal `{ok: false, reason, detail}` as one plain sentence for the model. `what` is "set", "listed" or "removed".
pub fn refusal(reply: &Map<String, Value>, what: &str) -> String {
    let detail = reply
        .get("detail")
        .or_else(|| reply.get("error"))
        .and_then(Value::as_str)
        .map(|d| d.trim().trim_end_matches('.'))
        .filter(|d| !d.is_empty());
    let reason = reply.get("reason").and_then(Value::as_str).unwrap_or("");
    let not = format!("Not {what}");
    match reason {
        "not-owner" => format!(
            "{not}: only the owner's own agent can use routines, and this run is not that. Carry on without one."
        ),
        "bad-input" => format!(
            "{not}: {}. Fix the request and try again.",
            detail.unwrap_or("the request was not understood")
        ),
        "cap" => format!(
            "{not}: {}. Look at routines and remove one with routine_remove.",
            detail.unwrap_or("too many routines")
        ),
        _ => format!(
            "{not}: {}.",
            detail.unwrap_or(if reason.is_empty() {
                "the host refused it"
            } else {
                reason
            })
        ),
    }
}

fn ask(
    method: &str,
    body: &Map<String, Value>,
    env: &Env,
    what: &str,
) -> Result<Map<String, Value>, String> {
    call_host_ask(env, method, body, Duration::from_secs(CALL_S)).ok_or_else(|| {
        format!(
            "Not {what}: this run has no owner token (or the host did not answer). Tell the person what you would have scheduled, and carry on."
        )
    })
}

fn ok(r: &Map<String, Value>) -> bool {
    r.get("ok") == Some(&Value::Bool(true))
}

/// The text the agent is told for one `routine_add` call.
pub fn routine_add(a: &Map<String, Value>, env: &Env) -> String {
    let body = match create_body(a) {
        Ok(b) => b,
        Err(why) => return format!("Not set: {why}"),
    };
    match ask("routineAdd", &body, env, "set") {
        Ok(r) if ok(&r) => {
            let id = r.get("id").and_then(Value::as_str).unwrap_or("?");
            let replaced = if r.get("replaced") == Some(&Value::Bool(true)) {
                ", replacing the earlier one with the same id"
            } else {
                ""
            };
            format!(
                "Routine {id} set{replaced}. It will run on its schedule with the task you gave."
            )
        }
        Ok(r) => refusal(&r, "set"),
        Err(why) => why,
    }
}

/// The text the agent is told for one `routines` call.
pub fn routines(_: &Map<String, Value>, env: &Env) -> String {
    match ask("routines", &Map::new(), env, "listed") {
        Ok(r) if ok(&r) => {
            let rows = r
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
                    let s = |k: &str| r.get(k).and_then(Value::as_str).unwrap_or("");
                    // the host says the schedule as text or as its own object; either is shown as it came
                    let sched = match r.get("schedule") {
                        Some(Value::String(t)) => t.clone(),
                        Some(v) if !v.is_null() => v.to_string(),
                        _ => String::new(),
                    };
                    let paused = if r.get("paused") == Some(&Value::Bool(true)) {
                        ", paused"
                    } else {
                        ""
                    };
                    format!("- {} ({sched}{paused}): {}", s("id"), s("name"))
                })
                .collect();
            format!("{} routine(s):\n{}", lines.len(), lines.join("\n"))
        }
        Ok(r) => refusal(&r, "listed"),
        Err(why) => why,
    }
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
    let mut body = Map::new();
    body.insert("id".to_owned(), id.into());
    match ask("routineRemove", &body, env, "removed") {
        Ok(r) if ok(&r) => format!("Routine {id} removed."),
        Ok(r) => refusal(&r, "removed"),
        Err(why) => why,
    }
}
