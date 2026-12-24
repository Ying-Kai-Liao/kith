//! The stdio MCP server (`kith-permit` with no verb): one JSON-RPC message per line in, one reply per line out. It is the
//! permission prompt tool of every `claude -p` run kith starts, and offers `approve`, `request_access`, `report_bug` and, to a run
//! with a host to ask, `request_secret`; to an owner's run with no `KITH_PERSON`, `request_connection`; to a guest's run, `ask_helper` and `run_door`, and in their own chat their routine tools (`person_routine.rs`); to an owner's run with no `KITH_PERSON`, `feed_post` and the follow-up tools.

use super::Env;
use super::access::{connection_offered, request_access, request_connection, request_secret};
use super::ask_agent;
#[cfg(unix)]
use super::bug::report_bug;
use super::call::{call_person, has_pair};
use super::decide::{decide, deny};
#[cfg(unix)]
use super::door::run_door;
use super::feed::{self, feed_post};
use super::feed_topics;
use super::followup;
#[cfg(unix)]
use super::helper::ask_helper;
use super::host::{ask_credentials, credentials};
#[cfg(unix)]
use super::person_routine;
use super::pyval::{truthy, type_name};
#[cfg(windows)]
use super::refused::{ask_helper, report_bug, run_door};
use super::routine;
use crate::secrets::pyjson::dumps;
use serde_json::{Map, Value, json};
use std::io::{BufRead, Write};
use std::path::Path;

const SERVER: &str = "kithpermit";
const APPROVE: &str = "approve";

/// Where Python would have died with a traceback (a `.get` on something that is no dict).
pub struct Crash(pub String);

fn no_get(v: &Value) -> Crash {
    Crash(format!(
        "AttributeError: '{}' object has no attribute 'get'",
        type_name(v)
    ))
}

/// `x or {}`, then the dict it must be for `.get` to work.
fn dict_or_empty(v: Option<&Value>) -> Result<Map<String, Value>, Crash> {
    match v {
        None => Ok(Map::new()),
        Some(x) if !truthy(x) => Ok(Map::new()),
        Some(Value::Object(m)) => Ok(m.clone()),
        Some(x) => Err(no_get(x)),
    }
}

#[allow(clippy::needless_pass_by_value)]
fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({"name": name, "description": description,
           "inputSchema": {"type": "object", "properties": properties, "required": required}})
}

fn approve_def() -> Value {
    tool(
        APPROVE,
        "Ask for approval of a tool call that needs a permission prompt.",
        json!({"tool_name": {"type": "string"}, "input": {"type": "object"}, "tool_use_id": {"type": "string"}}),
        &["tool_name", "input"],
    )
}

fn access_def() -> Value {
    tool(
        "request_access",
        "Ask the owner for a folder, file or website your sandbox blocks (a command failed with \"Operation not permitted\", or the \
         network was refused). Give the absolute path, or the host name, and why. The answer comes at your next turn: after this call, \
         end your turn and say what you are waiting for.",
        json!({"path": {"type": "string", "description": "absolute path of the file or folder"},
               "domain": {"type": "string", "description": "host name, e.g. pypi.org"},
               "reason": {"type": "string"},
               "write": {"type": "boolean", "description": "also write there (default: read only)"}}),
        &["reason"],
    )
}

fn secret_def() -> Value {
    tool(
        "request_secret",
        "Ask the owner for a key or token of a service you need (one the service declares) and are not allowed to use yet. The owner \
         picks an existing account or types the key into a card; you never see it. The answer comes at your next turn: after this \
         call, end your turn and say what you are waiting for.",
        json!({"service": {"type": "string", "description": "service name, e.g. github"},
               "purpose": {"type": "string", "description": "what you need it for"}}),
        &["service", "purpose"],
    )
}

fn connection_def() -> Value {
    tool(
        "request_connection",
        "Ask the owner to connect an app or service for you, as a card with a Connect button. Call it right away when a connector or \
         app call fails because it is not connected, signed out, or missing a permission or scope (\"missing permissions or scopes\", \
         \"please reconnect\", an auth error): never tell the person in plain text to reconnect. Prefer Kith's own connector for the \
         app (service `googlecalendar` for Google Calendar, `gmail`, `github`, ...) over a built-in app of your harness. `service` \
         is a connector id from Kith's catalog, `composio-<toolkit>`, or a bare toolkit name. The card is the person's to answer; \
         the answer comes at your next turn: after this call, end your turn and say what you are waiting for. `kith ask builder` is \
         only for package changes (declaring a new service on an agent, adding a skill), not for connecting.",
        json!({"service": {"type": "string", "description": "connector id, `composio-<toolkit>` or a toolkit name, e.g. googlecalendar"},
               "why": {"type": "string", "description": "one line: what you need it for"}}),
        &["service", "why"],
    )
}

fn feed_def() -> Value {
    tool(
        "feed_post",
        "Put one card on the owner's Feed: something they would want to look at (a result, a number that moved, a page or video you \
         made, a link). One line of what and why, not a log. Give at most one of file, url, number or blocks. `fold` names a card of yours \
         that this replaces (a later post with the same fold updates it instead of adding another). Use kind `merges` with `pr` for a PR you merged.",
        json!({"kind": {"type": "string", "description": "a short word: file, number, page, video, link, failing, ..."},
               "title": {"type": "string", "description": "one line, at most 80 characters"},
               "line": {"type": "string", "description": "one more line, at most 200 characters"},
               "file": {"type": "string", "description": "path of a file to show (.html makes a page, .mp4/.mov a video), up to 100 MiB"},
               "url": {"type": "string", "description": "an https link"},
               "number": {"type": "object", "description": "a figure: value, unit?, delta? (the change)",
                          "properties": {"value": {"type": "number"}, "unit": {"type": "string"}, "delta": {"type": "number"}},
                          "required": ["value"]},
               "blocks": {"type": "array", "description": "up to 8 blocks drawn in the card: text, rows, metric, link, image, weather, checklist, message (the same shapes as a page's blocks, each {type, ...}). Refused with the reasons when one is wrong",
                          "items": {"type": "object"}},
               "fold": {"type": "string", "description": "a-z, 0-9 and -, at most 40: posts with the same fold are one card, a topic (see feed_topics)"},
               "basis": {"type": "integer", "description": "with fold: the contentRev of the topic you read in feed_topics; refused if it changed since"},
               "until": {"type": "string", "description": "with fold: when the topic ends by itself (epoch seconds, or an ISO-8601 time with an offset); it stays in the Feed as history"},
               "pr": {"type": "string", "description": "owner/repo#number, with kind merges"}}),
        &["kind", "title"],
    )
}

fn call_def() -> Value {
    tool(
        "call_person",
        "Ring the person you work for on their phone, for something that cannot wait for them to look at the Feed (a wake-up, \
         something urgent). With wait (the default) the answer is `accepted`, `declined`, `missed`, `busy` or `rate-limited` (an invited person: once per 10 minutes, 6 a day), or \
         `ringing` when no answer came yet; do not ring again on `ringing`. Give one short reason: they see it on the call.",
        json!({"reason": {"type": "string", "description": "short, what the call is for"},
               "wait": {"type": "boolean", "description": "hold for the answer (default true)"}}),
        &["reason"],
    )
}

fn bug_def() -> Value {
    tool(
        "report_bug",
        "Report a bug in Kith itself (not in the person's own work). Give a short title and what happened. It is scrubbed of secrets \
         and personal details, shown to the owner on a card, and filed on GitHub only if they say yes. Tell the person what you \
         reported and that it waits on the owner.",
        json!({"title": {"type": "string"},
               "details": {"type": "string", "description": "what happened, what you expected"}}),
        &["title"],
    )
}

#[cfg(unix)]
fn helper_def() -> Value {
    tool(
        "ask_helper",
        "Ask a helper agent your membership grants and get its answer, as `kith ask AGENT \"task\"` does for an owner. A shell in \
         this run cannot start another agent, so use this tool. Give the helper agent and the whole task; it sees nothing of this \
         conversation. A helper you are not granted asks the owner first, and runs only if they say yes.",
        json!({"agent": {"type": "string", "description": "the helper agent, e.g. personal"},
               "task": {"type": "string", "description": "what to ask it, self-contained"}}),
        &["agent", "task"],
    )
}

#[cfg(unix)]
fn door_def() -> Value {
    tool(
        "run_door",
        "Run a door your agent declares (a fixed command, such as a video render, that your shell cannot run) on one folder of your \
         person's files, and wait for it to end. It has no internet: download assets into the project first. A door the person's \
         jobs don't turn on asks the owner first.",
        json!({"door": {"type": "string", "description": "the door, e.g. render"},
               "path": {"type": "string", "description": "the project folder, absolute"}}),
        &["door", "path"],
    )
}

/// The tools this server entry is limited to (`KITH_PERMIT_TOOLS`, comma separated), `None` when it is not limited.
fn only_tools(env: &Env) -> Option<Vec<&str>> {
    env.get("KITH_PERMIT_TOOLS").map(|l| {
        l.split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .collect()
    })
}

fn text(t: &str) -> Value {
    json!({"content": [{"type": "text", "text": t}]})
}

/// One JSON-RPC message in, the reply out (`None` for a notification).
pub fn handle(msg: &Map<String, Value>, env: &Env, kernel: &Path) -> Result<Option<Value>, Crash> {
    let mid = match msg.get("id") {
        None | Some(Value::Null) => return Ok(None),
        Some(m) => m.clone(),
    };
    let method = msg.get("method").and_then(Value::as_str);
    let result = match method {
        Some("initialize") => {
            let params = dict_or_empty(msg.get("params"))?;
            let ver = match params.get("protocolVersion") {
                Some(v) if truthy(v) => v.clone(),
                _ => Value::String("2024-11-05".to_owned()),
            };
            json!({"protocolVersion": ver, "capabilities": {"tools": {}},
                   "serverInfo": {"name": SERVER, "version": "1"}})
        }
        Some("tools/list") => {
            let mut tools = vec![approve_def(), access_def(), bug_def()];
            // a key card needs a host to ask, so request_secret is only offered to a run that has a token
            if credentials(env).is_some() {
                tools.push(secret_def());
            }
            // a connect card is the owner's, like the Feed: an owner pair and no person; the host judges the token again
            if connection_offered(env) {
                tools.push(connection_def());
            }
            // the Feed is the owner's: only a run with an owner token (and no person) is offered the tool. A convenience;
            // the host refuses any other token whatever the listing says
            // or a room person's run (a turn of a group room with people), which holds a guest token and posts as the room
            if (ask_credentials(env).is_some() && env.get("KITH_PERSON").is_none())
                || feed::room_run(env)
            {
                tools.push(feed_def());
            }
            // an owner's own run reads and ends its own Feed topics; a room person's has none (the host judges the token again)
            if followup::offered(env) {
                tools.extend(feed_topics::defs());
            }
            // an owner's own run (an owner pair, no person) may set its follow-ups; the host judges the token again
            if followup::offered(env) {
                tools.extend(followup::defs());
            }
            // and its routines (schedules), for a run that cannot reach Kith from Bash; the host judges the token again
            if routine::available(env) {
                tools.extend(routine::defs());
            }
            // a guest's own chat has the same three for that guest's routines, under its own words (`person_routine.rs`)
            #[cfg(unix)]
            if person_routine::available(env) {
                tools.extend(person_routine::defs());
            }
            // and to ask another agent (`kith ask`), for a run that cannot reach Kith from Bash; the host judges the token again
            if ask_agent::available(env) {
                tools.extend(ask_agent::defs());
            }
            // the call pair is only in the entry of an owner's codex run (exec.rs `codex_feed`); the host judges it again
            if has_pair(env) {
                tools.push(call_def());
            }
            // a guest's tools: guests are refused on Windows, so no run there is offered them
            #[cfg(unix)]
            if let Some(person) = env.get("KITH_PERSON") {
                if !crate::launch::room::is_room_person(person) {
                    tools.push(helper_def());
                }
                tools.push(door_def());
            }
            // an entry that lists its tools (KITH_PERMIT_TOOLS, exec.rs `other_engine`) offers only those
            if let Some(only) = only_tools(env) {
                tools.retain(|t| t["name"].as_str().is_some_and(|n| only.contains(&n)));
            }
            json!({"tools": tools})
        }
        Some("ping") => json!({}),
        Some("tools/call") => call(msg, env, kernel)?,
        _ => {
            return Ok(Some(
                json!({"jsonrpc": "2.0", "id": mid, "error": {"code": -32601, "message": "method not found"}}),
            ));
        }
    };
    Ok(Some(json!({"jsonrpc": "2.0", "id": mid, "result": result})))
}

fn call(msg: &Map<String, Value>, env: &Env, kernel: &Path) -> Result<Value, Crash> {
    let p = dict_or_empty(msg.get("params"))?;
    let a = match p.get("arguments") {
        Some(x) if truthy(x) => x.clone(),
        _ => Value::Object(Map::new()),
    };
    let name = p.get("name").and_then(Value::as_str);
    if let Some(only) = only_tools(env)
        && !name.is_some_and(|n| only.contains(&n))
    {
        return Ok(text("This tool is not offered to this run."));
    }
    // every tool but a malformed approve reads its arguments with `.get`
    let args = |f: fn(&Map<String, Value>, &Env, &Path) -> String| -> Result<Value, Crash> {
        match &a {
            Value::Object(m) => Ok(text(&f(m, env, kernel))),
            other => Err(no_get(other)),
        }
    };
    match name {
        Some("request_access") => args(|m, e, _| request_access(m, e)),
        Some("request_secret") => args(|m, e, _| request_secret(m, e)),
        Some("request_connection") => args(|m, e, _| request_connection(m, e)),
        Some("feed_post") => args(|m, e, _| feed_post(m, e)),
        Some("feed_topics") if followup::offered(env) => {
            args(|m, e, _| feed_topics::feed_topics(m, e))
        }
        Some("feed_end") if followup::offered(env) => args(|m, e, _| feed_topics::feed_end(m, e)),
        Some(n) if feed_topics::TOOLS.contains(&n) => {
            Ok(text("Feed topics are not available to this run."))
        }
        Some("call_person") => args(call_person),
        Some(n) if followup::TOOLS.contains(&n) && !followup::offered(env) => {
            Ok(text("Follow-ups are not available to this run."))
        }
        Some("follow_up") if followup::offered(env) => args(|m, e, _| followup::follow_up(m, e)),
        Some("follow_ups") if followup::offered(env) => args(|m, e, _| followup::follow_ups(m, e)),
        Some("follow_up_cancel") if followup::offered(env) => {
            args(|m, e, _| followup::follow_up_cancel(m, e))
        }
        #[cfg(unix)]
        Some("routine_add") if person_routine::available(env) => {
            args(|m, e, _| person_routine::routine_add(m, e))
        }
        #[cfg(unix)]
        Some("routines") if person_routine::available(env) => {
            args(|m, e, _| person_routine::routines(m, e))
        }
        #[cfg(unix)]
        Some("routine_remove") if person_routine::available(env) => {
            args(|m, e, _| person_routine::routine_remove(m, e))
        }
        Some(n) if routine::TOOLS.contains(&n) && !routine::available(env) => {
            Ok(text("Routines are not available to this run."))
        }
        Some("routine_add") => args(|m, e, _| routine::routine_add(m, e)),
        Some("routines") => args(|m, e, _| routine::routines(m, e)),
        Some("routine_remove") => args(|m, e, _| routine::routine_remove(m, e)),
        Some(n) if ask_agent::TOOLS.contains(&n) && !ask_agent::available(env) => {
            Ok(text("Asking other agents is not available to this run."))
        }
        Some("ask_agent") => args(|m, e, _| ask_agent::ask_agent(m, e)),
        Some("ask_helper") => args(ask_helper),
        Some("run_door") => args(run_door),
        Some("report_bug") => args(report_bug),
        _ => {
            if name != Some(APPROVE) {
                return Ok(text(&dumps(&deny("Malformed permission request."))));
            }
            let Value::Object(m) = &a else {
                return Err(no_get(&a));
            };
            let d = match (m.get("tool_name"), m.get("input")) {
                (Some(Value::String(t)), Some(input @ Value::Object(_))) => {
                    decide(env, kernel, t, input)
                }
                _ => deny("Malformed permission request."),
            };
            Ok(text(&dumps(&d)))
        }
    }
}

/// Reads lines until the end of `stdin`, answering each on `out` (flushed). The exit code: 0, or 1 where Python would have died.
pub fn serve(
    env: &Env,
    kernel: &Path,
    stdin: &mut dyn BufRead,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let mut raw = Vec::new();
    loop {
        raw.clear();
        match stdin.read_until(b'\n', &mut raw) {
            Ok(0) | Err(_) => return 0,
            Ok(_) => {}
        }
        let line = String::from_utf8_lossy(&raw);
        let line = super::pyval::strip(&line);
        if line.is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(line) {
            Ok(Value::Object(m)) => match handle(&m, env, kernel) {
                Ok(r) => r,
                Err(Crash(why)) => {
                    let _ = writeln!(err, "{why}");
                    return 1;
                }
            },
            Ok(_) => None,
            Err(_) => Some(
                json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "parse error"}}),
            ),
        };
        if let Some(r) = reply {
            let _ = writeln!(out, "{}", dumps(&r));
            let _ = out.flush();
        }
    }
}
