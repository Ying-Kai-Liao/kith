//! `follow_up`, `follow_ups` and `follow_up_cancel`: an owner's agent sets, lists and cancels its own one-time follow-ups while it
//! works (designs/2026-12-08-follow-ups 5). Each is one line on the owner's run socket (`KITH_ASK_TOKEN`, `KITH_ASK_SOCKET`), as
//! `feed_post` is: the host takes the agent and the source (chat, message) from the token, so neither is ever sent from here, and
//! it judges the owner, the caps and the times again. A guest's, a bot's, a room's and a nested run's env has no owner pair, so
//! none of them is offered the tools (`offered`).

use super::Env;
use super::host::{ask_credentials, call_host_ask};
use serde_json::{Map, Value, json};
use std::time::Duration;

/// The host runs a core call before it answers; the engine's own tool timeout is believed to be 60 s.
const CALL_S: u64 = 30;
/// A number below this is seconds, not milliseconds (it would be 1973 in ms): said, not guessed at.
const MS_MIN: i64 = 100_000_000_000;

pub const TOOLS: [&str; 3] = ["follow_up", "follow_ups", "follow_up_cancel"];

/// Whether this run is offered the tools: it holds an owner pair, and is no person's run (a guest's token is another pair, and
/// a person's env is never given the owner's). The host refuses any other token whatever the listing says.
pub fn offered(env: &Env) -> bool {
    ask_credentials(env).is_some()
        && env.get("KITH_PERSON").is_none()
        && env.get("KITH_RUN_TOKEN").is_none()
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
            "follow_up",
            "Set a one-time follow-up: you will be started again at that time, on your own, to do the task. Set one only for a real \
             promise you made or a real deadline (\"I'll check the bank at 9 tomorrow\", a bill due Friday), never to keep busy. Write \
             `reason` as the promise in plain words, as the person would read it (\"Check whether the parcel arrived\"); write `task` \
             as what you will do then, self-contained: you start with no memory of this conversation. Give a stable `key` for the \
             same promise: setting it again with that key moves or rewrites the follow-up instead of adding a second one (without a \
             key one is made from the task). `urgent` is only for what must reach the person in time, like a wake-up call or a \
             check-in. Prefer not to notify between 22:00 and 07:00 unless it is due early (before 09:00); avoid more than 2 a day on \
             one topic unless it is due soon (within 3 hours). Agent-set follow-ups are limited (a few pending, a few days ahead); when the person asked for the follow-up \
             in this conversation the limits are wider, and you do not have to say so (`requestedBy: \"self\"` only ever lowers \
             them). The answer says whether it was set; a refusal says what to do.",
            json!({"at": {"description": "when to run: epoch milliseconds (a number), or an ISO-8601 time with an offset, e.g. 2026-12-09T09:00:00+11:00. At least a few minutes ahead."},
                   "reason": {"type": "string", "description": "the promise, in plain words, at most 200 characters"},
                   "task": {"type": "string", "description": "what to do then, self-contained, at most 2000 characters"},
                   "key": {"type": "string", "description": "a stable name for this promise (a-z, 0-9, -): the same key replaces instead of adding"},
                   "topic": {"type": "string", "description": "a short topic this belongs to, if any"},
                   "urgent": {"type": "boolean", "description": "must reach the person in time (default false)"},
                   "requestedBy": {"type": "string", "enum": ["owner", "self"], "description": "`self` if you chose it; leave out when the person asked"},
                   "expires": {"description": "drop it after this time if it has not run: epoch ms or ISO-8601 with an offset"},
                   "untilCard": {"type": "string", "description": "id of a card: drop the follow-up once the person has answered it"}}),
            &["at", "reason", "task"],
        ),
        tool(
            "follow_ups",
            "List your own pending follow-ups (id, key, time, reason). Use it before setting one, to move or cancel what is already waiting.",
            json!({}),
            &[],
        ),
        tool(
            "follow_up_cancel",
            "Cancel one of your pending follow-ups, by its id or key, when the reason is gone (the promise was kept another way).",
            json!({"id": {"type": "string", "description": "the id or key from follow_ups"}}),
            &["id"],
        ),
    ]
}

/// A time as epoch milliseconds: a number, digits in text, or an ISO-8601 time with an offset.
pub(super) fn time(v: &Value, name: &str) -> Result<i64, String> {
    let bad = || {
        format!(
            "{name} is epoch milliseconds, or an ISO-8601 time with an offset like 2026-12-09T09:00:00+11:00."
        )
    };
    let ms = match v {
        Value::Number(n) => n.as_i64().ok_or_else(bad)?,
        Value::String(s) => {
            let s = s.trim();
            match s.parse::<i64>() {
                Ok(n) => n,
                Err(_) => chrono::DateTime::parse_from_rfc3339(s)
                    .map_err(|_| bad())?
                    .timestamp_millis(),
            }
        }
        _ => return Err(bad()),
    };
    if (0..MS_MIN).contains(&ms) {
        return Err(format!(
            "{name} {ms} looks like seconds; give milliseconds, or an ISO-8601 time with an offset."
        ));
    }
    Ok(ms)
}

/// The tool's arguments as the host's line. Only the fields the host reads are carried: whatever else the model passes
/// (an agent, a chat, `ownerRequested`) is dropped here, and the host ignores it anyway.
pub fn create_body(a: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let text = |k: &str, need: bool| match a.get(k) {
        None | Some(Value::Null) if !need => Ok(None),
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(Some(s.trim().to_owned())),
        _ if need => Err(format!("Give the follow-up its {k}, as text.")),
        _ => Err(format!("{k} is text.")),
    };
    let at = a
        .get("at")
        .filter(|v| !v.is_null())
        .ok_or("Give the follow-up a time (at).")?;
    let mut out = Map::new();
    out.insert("at".to_owned(), time(at, "at")?.into());
    for k in ["reason", "task"] {
        out.insert(k.to_owned(), text(k, true)?.into());
    }
    for k in ["key", "topic", "untilCard"] {
        if let Some(v) = text(k, false)? {
            out.insert(k.to_owned(), v.into());
        }
    }
    match a.get("urgent") {
        None | Some(Value::Null) => {}
        Some(Value::Bool(b)) => {
            out.insert("urgent".to_owned(), (*b).into());
        }
        _ => return Err("urgent is true or false.".to_owned()),
    }
    match a.get("requestedBy") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) if matches!(s.as_str(), "owner" | "self") => {
            out.insert("requestedBy".to_owned(), s.clone().into());
        }
        _ => return Err("requestedBy is \"owner\" or \"self\".".to_owned()),
    }
    if let Some(e) = a.get("expires").filter(|v| !v.is_null()) {
        out.insert("expires".to_owned(), time(e, "expires")?.into());
    }
    Ok(out)
}

/// A refusal `{ok: false, reason, detail}` as one plain sentence for the model, with what to do. `what` is "set" or "cancelled".
pub fn refusal(reply: &Map<String, Value>, what: &str) -> String {
    let detail = reply
        .get("detail")
        .and_then(Value::as_str)
        .map(|d| d.trim().trim_end_matches('.'))
        .filter(|d| !d.is_empty());
    let detail = |fallback: &str| detail.unwrap_or(fallback).to_owned();
    let reason = reply.get("reason").and_then(Value::as_str).unwrap_or("");
    let not = format!("Not {what}");
    match reason {
        "cap" => {
            let why = detail("too many follow-ups");
            // the daily cap clears by itself; a full list needs one cancelled
            if why.contains("today") {
                format!("{not}: {why}. Do it tomorrow, or tell the person instead.")
            } else {
                format!(
                    "{not}: {why}. Look at follow_ups and cancel one with follow_up_cancel, or wait for one to run."
                )
            }
        }
        "past" => format!(
            "{not}: {}. Pick a time at least a few minutes ahead.",
            detail("that time is too soon or already past")
        ),
        "horizon" => format!(
            "{not}: {}. Pick a nearer time, or tell the person you will ask again closer to it.",
            detail("that time is too far ahead")
        ),
        "room" => {
            format!("{not}: follow-ups can't be set from a group room. Tell the person instead.")
        }
        "not-owner" => format!(
            "{not}: only the owner's own agent can use follow-ups, and this run is not that. Carry on without one."
        ),
        "schedules-off" => format!(
            "{not}: {}. Say what you would have followed up on, and carry on.",
            detail("schedules are not running on this Mac yet")
        ),
        "bad-input" => format!(
            "{not}: {}. Fix the request and try again.",
            detail("the request was not understood")
        ),
        _ => format!(
            "{not}: {}.",
            detail(if reason.is_empty() {
                "the host refused it"
            } else {
                reason
            })
        ),
    }
}

fn when(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms).map_or_else(
        || ms.to_string(),
        |t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
    )
}

/// The host's reply to a create, as the sentence the model is told.
fn created(reply: &Map<String, Value>) -> String {
    let id = reply.get("id").and_then(Value::as_str).unwrap_or("?");
    let at = reply
        .get("at")
        .and_then(Value::as_i64)
        .map_or_else(String::new, |t| format!(" for {} (UTC)", when(t)));
    let replaced = if reply.get("replaced") == Some(&Value::Bool(true)) {
        ", replacing the earlier one with the same key"
    } else {
        ""
    };
    format!("Follow-up {id} set{at}{replaced}. You will be started then, with the task you gave.")
}

fn listed(reply: &Map<String, Value>) -> String {
    let rows = reply
        .get("followUps")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if rows.is_empty() {
        return "No follow-ups are pending.".to_owned();
    }
    let lines: Vec<String> = rows
        .iter()
        .map(|r| {
            let s = |k: &str| r.get(k).and_then(Value::as_str).unwrap_or("");
            let at = r
                .get("at")
                .and_then(Value::as_i64)
                .map_or_else(String::new, when);
            let urgent = if r.get("urgent") == Some(&Value::Bool(true)) {
                " [urgent]"
            } else {
                ""
            };
            format!(
                "- {} (key {}) at {at}{urgent}: {}",
                s("id"),
                s("key"),
                s("reason")
            )
        })
        .collect();
    format!(
        "{} pending follow-up(s):\n{}",
        lines.len(),
        lines.join("\n")
    )
}

/// One call to the host: its reply, or the sentence for no reply.
fn ask(
    method: &str,
    body: &Map<String, Value>,
    env: &Env,
    what: &str,
) -> Result<Map<String, Value>, String> {
    call_host_ask(env, method, body, Duration::from_secs(CALL_S)).ok_or_else(|| {
        format!(
            "Not {what}: this run has no owner token (or the host did not answer). Say what you would have followed up on, and carry on."
        )
    })
}

/// The text the agent is told for one `follow_up` call.
pub fn follow_up(a: &Map<String, Value>, env: &Env) -> String {
    let body = match create_body(a) {
        Ok(b) => b,
        Err(why) => return format!("Not set: {why}"),
    };
    match ask("followUp", &body, env, "set") {
        Ok(r) if r.get("ok") == Some(&Value::Bool(true)) => created(&r),
        Ok(r) => refusal(&r, "set"),
        Err(why) => why,
    }
}

/// The text the agent is told for one `follow_ups` call.
pub fn follow_ups(_: &Map<String, Value>, env: &Env) -> String {
    match ask("followUps", &Map::new(), env, "listed") {
        Ok(r) if r.get("ok") == Some(&Value::Bool(true)) => listed(&r),
        Ok(r) => refusal(&r, "listed"),
        Err(why) => why,
    }
}

/// The text the agent is told for one `follow_up_cancel` call.
pub fn follow_up_cancel(a: &Map<String, Value>, env: &Env) -> String {
    let Some(id) = a
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|i| !i.is_empty())
    else {
        return "Not cancelled: give the id or key of the follow-up (follow_ups lists them)."
            .to_owned();
    };
    let mut body = Map::new();
    body.insert("id".to_owned(), id.into());
    match ask("followUpCancel", &body, env, "cancelled") {
        Ok(r) if r.get("ok") == Some(&Value::Bool(true)) => format!("Follow-up {id} cancelled."),
        Ok(r) => refusal(&r, "cancelled"),
        Err(why) => why,
    }
}
