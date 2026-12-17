//! `feed_topics` and `feed_end` (and their verbs `feed-topics` and `feed-end`, what `kith feed topics` and `kith feed end`
//! run): an owner's agent reads its own Feed topics before it writes, and ends one. Each is one line on the owner's run
//! socket (`feedTopics`, `feedEnd`), as `feed_post` is: the agent comes from the token, so it is never sent from here,
//! and the host judges the owner again. Only an owner's pair is used: a room person's run (a guest token) has no topics
//! and is told so without a call.

use super::access::said;
use super::feed::{owner_call, usage_of};
use super::host::{ask_credentials, call_host_ask};
use super::{Env, Out};
use serde_json::{Map, Value, json};
use std::path::Path;
use std::time::Duration;

const CALL_S: u64 = 30;

pub const TOOLS: [&str; 2] = ["feed_topics", "feed_end"];

#[allow(clippy::needless_pass_by_value)]
fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({"name": name, "description": description,
           "inputSchema": {"type": "object", "properties": properties, "required": required}})
}

/// The two tool definitions.
pub fn defs() -> Vec<Value> {
    vec![
        tool(
            "feed_topics",
            "List your own topics on the owner's Feed: the posts you made with a `fold`, that are open, or that ended in the last 14 \
             days. Read them before you write, so you update a topic instead of starting a twin: each has its `topic` (the fold), \
             title, line, `contentRev`, `life`, `ended`, `until`, `hidden`, `liked` and the blocks it shows. Pass `contentRev` as \
             `basis` when you post to a topic, and the post is refused if the topic changed since you read it.",
            json!({}),
            &[],
        ),
        tool(
            "feed_end",
            "End one of your topics on the owner's Feed: it is over (the trip is done, the thing is settled). It stays in the Feed as \
             history and is no longer listed as open; a later post with the same fold starts it again. Ending a topic that is not \
             there, or is ended already, changes nothing.",
            json!({"topic": {"type": "string", "description": "the fold of the topic: a-z, 0-9 and -, at most 40"}}),
            &["topic"],
        ),
    ]
}

/// The topic's slug in the arguments, or what is wrong.
fn topic_arg(a: &Map<String, Value>) -> Result<String, String> {
    match a.get("topic") {
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(s.trim().to_owned()),
        _ => Err("Give the topic to end: the fold it was posted under.".to_owned()),
    }
}

/// The host's reply for `method` on the owner's pair, or why there is none. A run that holds only a guest's pair (a room
/// person's) is refused here: it has no topics.
fn ask(method: &str, body: &Map<String, Value>, env: &Env) -> Result<Map<String, Value>, String> {
    if ask_credentials(env).is_none() {
        return Err(
            "No Feed topics for this run (it has no owner token): they are your own runs' alone."
                .to_owned(),
        );
    }
    call_host_ask(env, method, body, Duration::from_secs(CALL_S))
        .ok_or_else(|| "The Kith host gave no answer.".to_owned())
}

/// The text the agent is told for one `feed_topics` call: what the host says as JSON, so the stack of a topic can be
/// edited and posted back.
pub fn feed_topics(_a: &Map<String, Value>, env: &Env) -> String {
    match ask("feedTopics", &Map::new(), env) {
        Ok(reply) => topics_text(&reply),
        Err(why) => why,
    }
}

/// The text the agent is told for one `feed_end` call.
pub fn feed_end(a: &Map<String, Value>, env: &Env) -> String {
    let body = topic_arg(a).map(|t| Map::from_iter([("topic".to_owned(), Value::String(t))]));
    match body.and_then(|b| ask("feedEnd", &b, env)) {
        Ok(reply) => said(&reply, "The Feed gave no clear answer; nothing was ended."),
        Err(why) => why,
    }
}

fn topics_text(reply: &Map<String, Value>) -> String {
    let Some(list) = reply.get("topics").and_then(Value::as_array) else {
        return said(reply, "The Feed gave no clear answer.");
    };
    if list.is_empty() {
        return "You have no topics on the Feed.".to_owned();
    }
    crate::secrets::pyjson::dumps(&Value::Array(list.clone()))
}

/// The same for a person at a terminal: one line a topic; `--json` is the host's reply.
fn human(reply: &Map<String, Value>) -> String {
    let Some(list) = reply.get("topics").and_then(Value::as_array) else {
        return said(reply, "The Feed gave no clear answer.");
    };
    if list.is_empty() {
        return "You have no topics on the Feed.".to_owned();
    }
    let lines: Vec<String> = list
        .iter()
        .map(|t| {
            let s = |k: &str| t.get(k).and_then(Value::as_str).unwrap_or("");
            let n = |k: &str| t.get(k).and_then(Value::as_i64).unwrap_or(0);
            let state = if t.get("ended") == Some(&Value::Bool(true)) {
                "ended"
            } else {
                "open"
            };
            let hidden = if t.get("hidden") == Some(&Value::Bool(true)) {
                ", hidden"
            } else {
                ""
            };
            format!(
                "{} ({state}{hidden}, life {}, contentRev {}): {}",
                s("topic"),
                n("life"),
                n("contentRev"),
                s("title")
            )
        })
        .collect();
    lines.join("\n")
}

/// `feed-topics [--json]` and `feed-end --topic X [--json]`: the host's answer (with `--json`, its reply line); exits 1 when
/// it said no. A run with no token reaches the host as the owner's `KITH_AGENT` (`owner_call`).
pub fn cli(verb: &str, args: &[&str], env: &Env, kernel: &Path) -> Out {
    let (mut topic, mut json_out) = (None, false);
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        match *flag {
            "--json" => json_out = true,
            "--topic" if verb == "feed-end" => match it.next() {
                Some(t) => topic = Some((*t).to_owned()),
                None => return usage_of(verb, "--topic needs a value"),
            },
            other => return usage_of(verb, &format!("unexpected {other}")),
        }
    }
    let (method, body) = if verb == "feed-end" {
        let Some(t) = topic else {
            return usage_of(verb, "give the topic to end: --topic NAME");
        };
        (
            "feedEnd",
            Map::from_iter([("topic".to_owned(), Value::String(t))]),
        )
    } else {
        ("feedTopics", Map::new())
    };
    let asked = if ask_credentials(env).is_some() {
        ask(method, &body, env)
    } else {
        owner_call(method, &body, env, kernel)
    };
    let (ok, shown) = match asked {
        Ok(reply) => {
            let ok = reply.get("ok") == Some(&Value::Bool(true));
            let shown = if json_out {
                crate::secrets::pyjson::dumps(&Value::Object(reply))
            } else if method == "feedTopics" && ok {
                human(&reply)
            } else {
                said(&reply, "The Feed gave no clear answer.")
            };
            (ok, shown)
        }
        Err(why) if json_out => (false, json!({"ok": false, "error": why}).to_string()),
        Err(why) => (false, why),
    };
    Out {
        stdout: format!("{shown}\n"),
        stderr: String::new(),
        code: i32::from(!ok),
    }
}
