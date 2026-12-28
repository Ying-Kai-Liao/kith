//! `feed_post`: one card on the owner's Feed, from an owner run (or a room person's: a turn of a group room with people). The MCP tool (`mcp.rs`) and the `feed-post` verb (what
//! `kith feed post` runs, so a tool such as kith-merge can post as a child of an owner run) are the same call: one
//! `feedPost` line on the owner's socket (`KITH_ASK_TOKEN`, `KITH_ASK_SOCKET`); only a room person's run sends it on its guest
//! token (`KITH_RUN_TOKEN`), and no other guest does. The host judges it:
//! the token's scope, the author, the chat and the daily cap are its, so nothing here is authority.
//!
//! The verb alone also serves an owner's run that holds no token at all (a plain Claude Code session, a `kith:<agent>`
//! helper inside one): see [`owner_call`].
//!
//! A post with a `fold` is a topic: `feed_topics` (`kith feed topics`) reads the agent's own, `feed_end` (`kith feed end
//! --topic X`) ends one, and `basis` / `until` on a post guard it against a stale read and end it by itself. Those three are the
//! owner's alone (`feedTopics`, `feedEnd` on the owner's socket): a room person's run holds no such pair and is told so.

use super::access::said;
use super::host::{call_host, call_host_ask, credentials, found, host_call};
use super::issue::{is_agent_name, revoke_ask_token};
use super::{Env, Out};
use crate::hostlocal::which::{Find, NOT_MINE};
use serde_json::{Map, Value, json};
use std::path::Path;
use std::time::Duration;

/// A post may copy a file of 100 MiB; the host answers when it is done.
const CALL_S: u64 = 60;

/// The tool's arguments as the host's line (`kind`, `title`, `line`, `file`, `url`, `number`, `blocks`, `fold`, `pr`, `basis`,
/// `until`), or what is wrong
/// with them. A relative `file` is made absolute here, from the run's folder: the host does not know it.
pub fn body(a: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let text = |k: &str| match a.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(Some(s.trim().to_owned())),
        _ => Err(format!("{k} is text")),
    };
    let (Some(kind), Some(title)) = (text("kind")?, text("title")?) else {
        return Err("Give the post a kind and a title.".to_owned());
    };
    let mut out = Map::new();
    out.insert("kind".to_owned(), kind.into());
    out.insert("title".to_owned(), title.into());
    for k in ["line", "url", "fold", "pr"] {
        if let Some(v) = text(k)? {
            out.insert(k.to_owned(), v.into());
        }
    }
    let number = a.get("number").filter(|n| !n.is_null());
    let blocks = a.get("blocks").filter(|b| !b.is_null());
    let file = text("file")?;
    if usize::from(file.is_some())
        + usize::from(out.contains_key("url"))
        + usize::from(number.is_some())
        + usize::from(blocks.is_some())
        > 1
    {
        return Err("Give at most one of file, url, number and blocks.".to_owned());
    }
    if let Some(b) = a.get("basis").filter(|b| !b.is_null()) {
        let n = b
            .as_i64()
            .or_else(|| b.as_str().and_then(|s| s.trim().parse().ok()))
            .filter(|n| *n >= 0);
        let Some(n) = n else {
            return Err(
                "basis is the contentRev you read from feed_topics: a whole number.".to_owned(),
            );
        };
        out.insert("basis".to_owned(), n.into());
    }
    if let Some(u) = a.get("until").filter(|u| !u.is_null()) {
        // The host reads the time (epoch seconds or milliseconds, or an RFC 3339 time) and says what is wrong with it.
        if !(u.is_number() || u.is_string()) {
            return Err(
                "until is a time: epoch seconds, or an ISO-8601 time with an offset.".to_owned(),
            );
        }
        out.insert("until".to_owned(), u.clone());
    }
    if let Some(b) = blocks {
        // The host holds them to the Feed's rules and says what is wrong; here only that it is a list.
        if !b.is_array() {
            return Err("blocks is a list of blocks.".to_owned());
        }
        out.insert("blocks".to_owned(), b.clone());
    }
    if let Some(f) = file {
        let path = Path::new(&f);
        let abs = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .map_err(|e| format!("no folder to find {f} in: {e}"))?
                .join(path)
        };
        out.insert("file".to_owned(), abs.to_string_lossy().into_owned().into());
    }
    if let Some(n) = number {
        let n = n
            .as_object()
            .filter(|n| n.get("value").is_some_and(Value::is_number));
        let Some(n) = n else {
            return Err(
                "number is {value, unit?, delta?} with a value that is a number.".to_owned(),
            );
        };
        let keep: Map<String, Value> = ["value", "unit", "delta"]
            .iter()
            .filter_map(|k| Some(((*k).to_owned(), n.get(*k)?.clone())))
            .collect();
        out.insert("number".to_owned(), Value::Object(keep));
    }
    Ok(out)
}

/// Whether this is a room person's run: a guest token and a person that is a room's (`room-...`). The host judges it again.
pub fn room_run(env: &Env) -> bool {
    credentials(env).is_some()
        && env
            .get("KITH_PERSON")
            .is_some_and(crate::launch::room::is_room_person)
}

/// The host's reply, or why there is none.
fn ask(a: &Map<String, Value>, env: &Env) -> Result<Map<String, Value>, String> {
    let body = body(a)?;
    let timeout = Duration::from_secs(CALL_S);
    // A room person's run holds the guest's token only; the host reads the room and the message from it, not from here.
    let reply = if room_run(env) {
        call_host(env, "feedPost", &body, timeout)
    } else {
        call_host_ask(env, "feedPost", &body, timeout)
    };
    reply.ok_or_else(no_feed)
}

fn no_feed() -> String {
    "No Feed for this run (it has no owner token): nothing was posted. Say what you would have posted and carry on.".to_owned()
}

/// The verb in an owner's run with no token (a terminal session not started by kith, a helper inside one): it asks the host's
/// owner API for a token bound to this process (`issueAskToken`, as `kith-permit issue` does at a launch) for `KITH_AGENT`,
/// sends `method` on it and ends it, so the call is the agent's (a post goes to its chat with the owner). The owner API is this Mac's
/// local endpoint with the serve token, which no other machine reaches and no guest's sandbox can read; and a run that holds
/// a guest's token or names a person (`KITH_PERSON`) is refused here without asking.
pub(super) fn owner_call(
    method: &str,
    body: &Map<String, Value>,
    env: &Env,
    kernel: &Path,
) -> Result<Map<String, Value>, String> {
    if env.get("KITH_RUN_TOKEN").is_some() || env.get("KITH_PERSON").is_some() {
        return Err(no_feed());
    }
    let Some(agent) = env.get("KITH_AGENT").filter(|a| is_agent_name(a)) else {
        return Err("No Feed for this run (it has no owner token and no KITH_AGENT to post as): nothing was posted. \
                    Run it again with your agent name: `KITH_AGENT=<your agent name> kith feed post ...`."
            .to_owned());
    };
    let pid = std::process::id();
    let issued = host_call(
        env,
        kernel,
        "issueAskToken",
        &json!({"agent": agent, "session": format!("feed-post:{pid}"), "pid": pid,
                "room": super::issue::group_room(env)}),
        Duration::from_secs(8),
    );
    let pair = issued.as_ref().and_then(|v| {
        Some((
            v.get("token")?.as_str()?.to_owned(),
            v.get("socket")?.as_str()?.to_owned(),
        ))
    });
    let Some((token, socket)) = pair else {
        if found(env, kernel) == Find::NotMine {
            return Err(format!(
                "No Feed for this run: {NOT_MINE}. Nothing was posted."
            ));
        }
        return Err(
            "No Feed for this run: it has no owner token and this Mac's Kith host gave none (is it running?). \
             Nothing was posted."
                .to_owned(),
        );
    };
    let owner = Env::with(&[("KITH_ASK_TOKEN", &token), ("KITH_ASK_SOCKET", &socket)]);
    let reply = call_host_ask(&owner, method, body, Duration::from_secs(CALL_S));
    revoke_ask_token(env, kernel, &token);
    reply.ok_or_else(|| "The Kith host gave no answer; nothing was done.".to_owned())
}

/// The text the agent is told for one `feed_post` call.
pub fn feed_post(a: &Map<String, Value>, env: &Env) -> String {
    match ask(a, env) {
        Ok(reply) => said(&reply, "The Feed gave no clear answer; nothing was posted."),
        Err(why) => why,
    }
}

/// `feed-post --kind K --title T [--line L] [--file P | --url U | --number V [--unit U] [--delta D] | --blocks F.json] [--fold F] [--basis N] [--until T] [--pr R] [--json]`:
/// prints the host's answer (with `--json`, its reply line), exits 1 when nothing was posted. A run with no token posts as the
/// owner's `KITH_AGENT` ([`owner_call`]).
pub fn cli(args: &[&str], env: &Env, kernel: &Path) -> Out {
    let (mut a, mut json_out) = (Map::new(), false);
    let mut number = Map::new();
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        if *flag == "--json" {
            json_out = true;
            continue;
        }
        let Some(name) = flag.strip_prefix("--") else {
            return usage(&format!("unexpected {flag}"));
        };
        let Some(value) = it.next() else {
            return usage(&format!("{flag} needs a value"));
        };
        match name {
            "kind" | "title" | "line" | "file" | "url" | "fold" | "pr" | "basis" | "until" => {
                a.insert(name.to_owned(), json!(value));
            }
            "number" | "delta" => match value.parse::<f64>() {
                Ok(v) if v.is_finite() => {
                    number.insert(
                        if name == "number" { "value" } else { name }.to_owned(),
                        json!(v),
                    );
                }
                _ => return usage(&format!("{flag} is a number")),
            },
            "unit" => {
                number.insert("unit".to_owned(), json!(value));
            }
            "blocks" => match std::fs::read_to_string(value)
                .map_err(|e| e.to_string())
                .and_then(|t| serde_json::from_str::<Value>(&t).map_err(|e| e.to_string()))
            {
                Ok(list) if list.is_array() => {
                    a.insert("blocks".to_owned(), list);
                }
                Ok(_) => return usage(&format!("{value} holds a list of blocks")),
                Err(e) => return usage(&format!("{value} could not be read as JSON: {e}")),
            },
            _ => return usage(&format!("unknown {flag}")),
        }
    }
    if !number.is_empty() {
        a.insert("number".to_owned(), Value::Object(number));
    }
    let asked = body(&a).and_then(|b| {
        if credentials(env).is_some() {
            ask(&a, env)
        } else {
            owner_call("feedPost", &b, env, kernel)
        }
    });
    let (ok, shown) = match asked {
        Ok(reply) => {
            let ok = reply.get("ok") == Some(&Value::Bool(true));
            let shown = if json_out {
                crate::secrets::pyjson::dumps(&Value::Object(reply))
            } else {
                said(&reply, "The Feed gave no clear answer; nothing was posted.")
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

/// The usage of `kith feed topics` and `kith feed end` (`feed_topics.rs`), for a command line that is wrong.
pub(super) fn usage_of(verb: &str, why: &str) -> Out {
    let line = if verb == "feed-end" {
        "kith feed end --topic NAME [--json]"
    } else {
        "kith feed topics [--json]"
    };
    Out {
        stdout: String::new(),
        stderr: format!("{line}: {why}\nusage: {line}\n"),
        code: 2,
    }
}

fn usage(why: &str) -> Out {
    Out {
        stdout: String::new(),
        stderr: format!(
            "kith feed post: {why}\nusage: kith feed post --kind K --title T [--line L] [--file PATH | --url https://... | --number V \
             [--unit U] [--delta D] | --blocks FILE.json] [--fold NAME [--basis REV] [--until TIME]] [--pr owner/repo#N] [--json]\n"
        ),
        code: 2,
    }
}
