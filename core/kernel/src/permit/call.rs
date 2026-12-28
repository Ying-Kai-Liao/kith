//! `call_person`: ring the person this run is for, as `kith-call` does for a shell. A codex run's shell reaches no socket, so
//! the tool is the only way for it (`launch/exec.rs` `codex_feed` puts the host's call pair, `KITH_CALL_CHAT` and
//! `KITH_CALL_KEY`, in the env of this server's entry alone). The host judges the pair and holds the wait.

use super::Env;
use super::host::{ask_credentials, endpoint, found};
use crate::hostlocal::{
    self, LocalErr,
    which::{Find, NOT_MINE},
};
use serde_json::{Map, Value, json};
use std::path::Path;
use std::time::Duration;

/// The client's wait: the host holds a `wait` ring up to 50 s, and the engine's own tool timeout is believed to be 60 s, so the
/// answer must come under it.
const WAIT_S: u64 = 55;
const NO_PAIR: &str = "This run cannot place calls (it has no call key); nothing was rung. Say what you would have said.";

/// The call pair of the run: the `KITH_` name, else its old `HQ_` twin.
fn pair(env: &Env) -> Option<(String, String)> {
    let get = |n: &str| {
        env.get(&format!("KITH_{n}"))
            .or_else(|| env.get(&format!("HQ_{n}")))
    };
    Some((get("CALL_CHAT")?.to_owned(), get("CALL_KEY")?.to_owned()))
}

/// Whether the run holds a call pair, so the tool is offered.
pub fn has_pair(env: &Env) -> bool {
    pair(env).is_some()
}

/// The text the agent is told for one `call_person` call: the host's `status` (and when to retry a rate-limited one).
pub fn call_person(a: &Map<String, Value>, env: &Env, kernel: &Path) -> String {
    let Some((chat, key)) = pair(env) else {
        return NO_PAIR.to_owned();
    };
    let Some(reason) = a
        .get("reason")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|r| !r.is_empty())
    else {
        return "Give the reason for the call.".to_owned();
    };
    let wait = a.get("wait") != Some(&Value::Bool(false));
    let mut body = json!({"chat": chat, "key": key, "reason": reason, "wait": wait,
                          "from": env.get("KITH_AGENT").unwrap_or_default()});
    // The run's own token, when its entry holds one: the host reads from it whether this is a follow-up's run (a call it
    // may hold back or let through). The call pair stays what authorizes the ring.
    if let Some((token, _)) = ask_credentials(env) {
        body["ask"] = json!(token);
    }
    if found(env, kernel) == Find::NotMine {
        return format!("No call: {NOT_MINE}; nothing was rung.");
    }
    let Some((data, _)) = endpoint(env, kernel) else {
        return "The Kith host could not be found; nothing was rung.".to_owned();
    };
    let Ok(token) = std::fs::read_to_string(Path::new(&data).join("token")) else {
        return "The Kith host's token could not be read; nothing was rung.".to_owned();
    };
    let secs = if wait { WAIT_S } else { 10 };
    match hostlocal::post(
        Path::new(&data),
        "/api/callPerson",
        token.trim(),
        &crate::secrets::pyjson::dumps(&body),
        Duration::from_secs(secs),
    ) {
        // The ring went out and nobody answered in time: it is still ringing.
        Err(LocalErr::TimedOut) if wait => "ringing".to_owned(),
        Err(e) => format!("{e}; nothing was rung."),
        Ok(r) if !(200..300).contains(&r.status) => {
            let why = serde_json::from_slice::<Value>(&r.body)
                .ok()
                .and_then(|v| v["error"].as_str().map(str::to_owned))
                .unwrap_or_else(|| r.status.to_string());
            format!("The host refused the call: {why}")
        }
        Ok(r) => {
            let v: Value = serde_json::from_slice(&r.body).unwrap_or_default();
            let status = v["status"].as_str().unwrap_or("unknown");
            match v["retryAfterSeconds"].as_u64() {
                Some(s) if status == "rate-limited" => format!("{status} (try again in {s} s)"),
                _ => status.to_owned(),
            }
        }
    }
}
