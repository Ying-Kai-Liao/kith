//! `kith-permit issue AGENT SESSION PID`: ask the host for an owner ask token bound to PID and print export lines for sh.

use super::host::{HOST_START_S, host_call, host_status, restart_host};
use super::pyval::{self, repr_str, str_of, truthy};
use super::{Env, Out};
use crate::cost::pyfmt::shell_quote;
use crate::hostlocal::{OLDER_HOST, Status, which::NOT_MINE};
use serde_json::{Map, Value, json};
use std::path::Path;
use std::time::Duration;

/// The agent whose `kith ask` mid is (its registration), '' for a terminal.
fn asked_by(env: &Env, kernel: &Path, mid: &str) -> String {
    let reg = env
        .paths(kernel)
        .machine
        .join("live/ask")
        .join(format!("{mid}.reg"));
    let Ok(text) = std::fs::read_to_string(reg) else {
        return String::new();
    };
    let Ok(Value::Object(reg)) = serde_json::from_str::<Value>(&text) else {
        return String::new();
    };
    match reg.get("agent") {
        Some(Value::String(who)) if is_agent_name(who) => who.clone(),
        _ => String::new(),
    }
}

/// `[a-z0-9][a-z0-9._-]{0,63}`, the whole string.
pub(super) fn is_agent_name(s: &str) -> bool {
    let b = s.as_bytes();
    (1..=64).contains(&b.len())
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b[1..].iter().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-')
        })
}

/// `[A-Za-z0-9._-]{1,64}`, the whole string.
pub fn is_ask_id(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}

/// What a run is told when the host answered but gave no ask token.
#[cfg(unix)]
fn no_token() -> String {
    "kith: no approval cards for this run (the Kith host gave no ask token); asks are refused\n"
        .to_owned()
}

/// The same on Windows, with the likely reason named: the host gives no token when it has no run pipe, which is what happens
/// when another process already holds the pipe's name (the host refuses to share it and says so only in its log).
#[cfg(windows)]
fn no_token() -> String {
    "kith: no approval cards for this run (the Kith host gave no ask token: its run pipe is not listening, for instance because \
     another process holds the pipe's name; see the host's log); asks are refused\n"
        .to_owned()
}

/// What a run is told when the host is down and was not brought back.
#[cfg(unix)]
fn not_running(_: &Env, _: &Path) -> String {
    "kith: no approval cards for this run: the Kith host isn't running; asks are refused\n"
        .to_owned()
}

/// The same on Windows, with the reason: a host that cannot be reached or restarted is named, never just "not running". A
/// terminal start (`KITH_PERMIT_NO_RESTART`) never tried a restart, so it is not blamed on one.
#[cfg(windows)]
fn not_running(env: &Env, kernel: &Path) -> String {
    let why = if super::host::endpoint(env, kernel).is_none() {
        super::host::ENDPOINT_UNKNOWN
    } else if env.get("KITH_PERMIT_NO_RESTART").is_some() {
        "the host is not up"
    } else {
        super::host::RESTART_REFUSED
    };
    format!(
        "kith: no approval cards for this run: the Kith host isn't running ({why}); asks are refused\n"
    )
}

/// `<agent>:<job>:<engine>` of the job this run is a turn of (`KITH_SCHED_SESSION` is `schedule:` and that).
pub fn scheduled(env: &Env) -> Option<String> {
    env.get("KITH_SCHED_SESSION")
        .and_then(|s| s.strip_prefix("schedule:"))
        .filter(|s| s.split(':').count() == 3 && s.len() <= 200)
        .map(str::to_owned)
}

/// export lines for sh, or exit 1 with one stderr line. Never raises: an owner run goes on without a prompt tool.
pub fn issue(env: &Env, kernel: &Path, agent: &str, session: &str, pid: &str) -> Out {
    issue_with(env, kernel, agent, session, pid, false)
}

/// The room an owner run started inside one names (`KITH_ROOM`), for the host to put in its token: a group's text is other
/// people's, so what refuses a room run (a key card, the Feed, a follow-up) refuses this one too. An owner-only room
/// (`KITH_ROOM_OWNER_ONLY=1`) is the owner's own and names none; the host drops a one-to-one (`1:1:...`).
pub(super) fn group_room(env: &Env) -> Option<&str> {
    if env.get("KITH_ROOM_OWNER_ONLY") == Some("1") {
        return None;
    }
    env.get("KITH_ROOM").filter(|r| !r.is_empty())
}

/// [`issue`], with `interactive` for a tty launch (`issue ... --interactive`: only the owner's own terminal, never a task, a
/// nested run, a `kith ask` or a schedule). The host takes it as one of the signals that the owner asked (follow-ups).
pub fn issue_with(
    env: &Env,
    kernel: &Path,
    agent: &str,
    session: &str,
    pid: &str,
    interactive: bool,
) -> Out {
    let Some(pid) = pyval::int(pid) else {
        // Python dies on `int(pid)` with a traceback; this is its last line
        return Out {
            stderr: format!(
                "ValueError: invalid literal for int() with base 10: {}\n",
                repr_str(pid)
            ),
            code: 1,
            ..Out::default()
        };
    };
    let mut body = Map::new();
    body.insert("agent".to_owned(), json!(agent));
    body.insert("session".to_owned(), json!(session));
    body.insert("pid".to_owned(), json!(pid));
    // A run `kith ask` started: its cards remember that ask, and who asked (its registration), so a later answer goes back
    // to it (kith-ask).
    let mid = env.get("KITH_ASK_ID").unwrap_or("");
    if is_ask_id(mid) {
        body.insert("replyTo".to_owned(), json!(mid));
        body.insert("askedBy".to_owned(), json!(asked_by(env, kernel, mid)));
    }
    // A job's run (sched_turn sets it, exec.rs drops it for a nested run): the token keeps the session it always had, which a
    // card's resume needs, and names the job's conversation beside it for the follow-ups' routine signal.
    if let Some(job) = scheduled(env) {
        body.insert("schedule".to_owned(), json!(job));
    }
    if interactive {
        body.insert("interactive".to_owned(), json!(true));
    }
    if let Some(room) = group_room(env) {
        body.insert("room".to_owned(), json!(room));
    }
    let body = Value::Object(body);
    let ask = || host_call(env, kernel, "issueAskToken", &body, Duration::from_secs(8));
    let mut r = ask().filter(|v| !v.is_null());
    let status = if r.is_none() {
        host_status(env, kernel)
    } else {
        Status::Up
    };
    if status == Status::NotMine {
        // Before any restart: another home's run must never touch the live host.
        return Out {
            stderr: format!("kith: no approval cards for this run: {NOT_MINE}; asks are refused\n"),
            code: 1,
            ..Out::default()
        };
    }
    if status == Status::Older {
        // Up, but with no local endpoint: restarting it would end its running turns, so it is named instead.
        return Out {
            stderr: format!(
                "kith: no approval cards for this run: {OLDER_HOST}; asks are refused\n"
            ),
            code: 1,
            ..Out::default()
        };
    }
    if r.is_none() && status == Status::Down {
        // The host is down: its job is restarted once (rule 5) and asked again, else nothing can show a card. A terminal
        // start (KITH_PERMIT_NO_RESTART) never waits for that: the run starts, the hook prints nothing.
        let restarted = env.get("KITH_PERMIT_NO_RESTART").is_none()
            && restart_host(
                env,
                kernel,
                cfg!(target_os = "macos"),
                Duration::from_secs(HOST_START_S),
            );
        if !restarted {
            return Out {
                stderr: not_running(env, kernel),
                code: 1,
                ..Out::default()
            };
        }
        r = ask().filter(|v| !v.is_null());
    }
    let vars = r
        .as_ref()
        .and_then(|v| v.get("env"))
        .and_then(Value::as_object);
    let given = |k: &str| vars.and_then(|e| e.get(k)).filter(|v| truthy(v));
    let (Some(token), Some(socket)) = (given("KITH_ASK_TOKEN"), given("KITH_ASK_SOCKET")) else {
        return Out {
            stderr: no_token(),
            code: 1,
            ..Out::default()
        };
    };
    Out {
        stdout: format!(
            "export KITH_ASK_TOKEN={}\nexport KITH_ASK_SOCKET={}\n",
            shell_quote(&str_of(token)),
            shell_quote(&str_of(socket))
        ),
        ..Out::default()
    }
}

/// Ends an owner ask token with the run it was issued for (`revokeAskToken`). Best effort: the host ends it with the process anyway.
pub fn revoke_ask_token(env: &Env, kernel: &Path, token: &str) {
    let _ = host_call(
        env,
        kernel,
        "revokeAskToken",
        &json!({"token": token}),
        Duration::from_secs(4),
    );
}
