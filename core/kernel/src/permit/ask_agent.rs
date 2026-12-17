//! `ask_agent`: an owner's agent that cannot reach Kith from Bash (a Codex run in its box: no `owner.sock`, so `kith ask` cannot
//! work) asks another agent. Built like the routine tools (`routine.rs`): one line on the owner's run socket
//! (`KITH_ASK_TOKEN`, `KITH_ASK_SOCKET`); the host takes the asking agent from the token, so no caller is ever sent from here.
//! The host decides whether the target runs at once or first needs the owner's yes on a card (an agent that works with full
//! access is not started by text that may have come from a stranger), and starts it as `kith ask --bg` does. Only an agent, a
//! task and `wait` are carried.

use super::Env;
use super::followup::offered;
use super::host::call_host_ask;
use serde_json::{Map, Value, json};
use std::time::Duration;

/// How long this call waits for the host: longer than the host's longest hold (a card's live window of at most ten
/// minutes, the start of `kith ask --bg`, then the `wait` for the answer; the host's test checks this against its own
/// limits), so a slow answer never reads as "not asked" here and makes the agent ask twice.
pub const CALL_S: u64 = 1080;
const TASK_MAX: usize = 4000;

pub const TOOLS: [&str; 1] = ["ask_agent"];

/// Offered under the same rule as the follow-up and routine tools: an owner pair and no person.
pub fn available(env: &Env) -> bool {
    offered(env)
}

pub fn defs() -> Vec<Value> {
    vec![json!({
        "name": "ask_agent",
        "description": "Ask another agent to do a task, as `kith ask --bg AGENT \"task\"` does; use this tool when your shell cannot \
             run it. The agent sees nothing of this conversation: give the whole task, self-contained. By default it runs in the \
             background and its answer arrives in this conversation when it is ready; set `wait` to hold for the answer for a few \
             minutes instead. An agent that works with full access first needs the owner's OK on a card: the answer then says so; \
             end your turn, and when you are woken call ask_agent again with the same agent and task.",
        "inputSchema": {"type": "object",
            "properties": {
                "agent": {"type": "string", "description": "the agent to ask, e.g. coder"},
                "task": {"type": "string", "description": "what to ask it, self-contained, at most 4000 characters"},
                "wait": {"type": "boolean", "description": "hold for the answer (default false: it comes back to you later)"}},
            "required": ["agent", "task"]}
    })]
}

fn is_agent(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 64
        && b[0].is_ascii_alphanumeric()
        && b[1..]
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}

/// The tool's arguments as the host's line: the agent, the task and `wait`; whatever else the model passes is dropped.
pub fn body(a: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let agent = match a.get("agent") {
        Some(Value::String(s)) if is_agent(s.trim()) => s.trim().to_owned(),
        _ => return Err("give the agent to ask (its name, as `kith ask` takes it).".to_owned()),
    };
    let task = match a.get("task") {
        Some(Value::String(s)) if !s.trim().is_empty() => s.trim().to_owned(),
        _ => return Err("give the task, as text.".to_owned()),
    };
    if task.chars().count() > TASK_MAX {
        return Err(format!("task is at most {TASK_MAX} characters."));
    }
    let wait = match a.get("wait") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        _ => return Err("wait is true or false.".to_owned()),
    };
    let mut out = Map::new();
    out.insert("agent".to_owned(), agent.into());
    out.insert("task".to_owned(), task.into());
    out.insert("wait".to_owned(), wait.into());
    Ok(out)
}

/// A refusal `{ok: false, reason, detail}` as one plain sentence for the model.
pub fn refusal(reply: &Map<String, Value>) -> String {
    let detail = reply
        .get("detail")
        .or_else(|| reply.get("error"))
        .and_then(Value::as_str)
        .map(|d| d.trim().trim_end_matches('.'))
        .filter(|d| !d.is_empty());
    let reason = reply.get("reason").and_then(Value::as_str).unwrap_or("");
    match reason {
        "not-owner" | "room" => "Not asked: only the owner's own agent can ask other agents from here, and this run is not \
             that. Carry on without it."
            .to_owned(),
        "bad-input" => format!(
            "Not asked: {}. Fix the request and try again.",
            detail.unwrap_or("the request was not understood")
        ),
        "self" => "Not asked: you can't ask yourself; ask another agent.".to_owned(),
        "declined" => format!(
            "Not asked: {}.",
            detail.unwrap_or("the owner said no on the card")
        ),
        _ => format!(
            "Not asked: {}.",
            detail.unwrap_or(if reason.is_empty() {
                "the host refused it"
            } else {
                reason
            })
        ),
    }
}

/// The text the agent is told for one `ask_agent` call.
pub fn ask_agent(a: &Map<String, Value>, env: &Env) -> String {
    let body = match body(a) {
        Ok(b) => b,
        Err(why) => return format!("Not asked: {why}"),
    };
    let agent = body["agent"].as_str().unwrap_or("").to_owned();
    let Some(r) = call_host_ask(env, "askAgent", &body, Duration::from_secs(CALL_S)) else {
        return "Not asked: this run has no owner token (or the host did not answer). Tell the person what you would have asked, \
                and carry on."
            .to_owned();
    };
    if r.get("ok") != Some(&Value::Bool(true)) {
        return refusal(&r);
    }
    let id = r.get("id").and_then(Value::as_str).unwrap_or("?");
    match r.get("state").and_then(Value::as_str) {
        Some("carded") => format!(
            "Asked the owner on a card, because {agent} works with full access. You'll be woken when they answer; then call \
             ask_agent again with the same agent and task. End your turn now."
        ),
        Some("answered") => {
            let said = r.get("answer").and_then(Value::as_str).unwrap_or("").trim();
            if said.is_empty() {
                format!("{agent} gave no answer.")
            } else {
                said.to_owned()
            }
        }
        Some("running") => format!(
            "{agent} is still working (ask {id}); its answer will arrive in this conversation when it is ready. Carry on."
        ),
        _ => format!(
            "Asked {agent} in the background (ask {id}); its answer will arrive in this conversation when it is ready. Carry on."
        ),
    }
}
