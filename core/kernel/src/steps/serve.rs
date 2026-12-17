//! `kith kernel steps serve --agent A`: the broker (design 2026-12-07-sandboxed-service-steps, package B2). An MCP server on
//! stdio that the owner's launch adds to a codex run of an agent whose pinned package declares `steps:` or `calls:`.
//!
//! codex starts MCP servers outside its box, so this process can read the grant and the secret the run's box keeps out. It holds
//! nothing between requests (S10): each tool call reads the grant again, starts the role's fixed program with the secret in that
//! child's environment alone, waits, redacts and answers. What the run chooses is only the arguments:
//!
//! - `step_<service>`: the declared step now, under the same per-agent lock as the host's timer (`run::step_now`); a pass that
//!   holds the lock answers `busy` with the step's last status, and nothing waits. A step that started less than [`STEP_GAP`]
//!   ago (by this server, another or the timer) is not run again: it answers `recent` with that status, so a run that loops on
//!   the tool does not push again and again with the key;
//! - `call_<service>` with `args: [string]`: the declared program, from the PINNED snapshot's `tools/`, as `PROGRAM DECLARED... --
//!   ARGS...`. The program maps the arguments onto its own grammar (S9); this server only bounds them (eight, 500 bytes each, no
//!   NUL or newline), starts it with a fixed environment and working folder (S2), gives it 60 s, returns at most 32 KB of each
//!   of stdout and stderr with every secret value replaced (S6).
//!
//! Both start their program the way the runner does (S4, TLC P4): under the agent's lock, which the program's group inherits, and
//! recorded in the agent's `run.json` before it may exec. So a call is busy while a step runs (and the other way round), and a
//! server killed in the middle of one leaves a recorded group that the next pass finding the lock held kills once its deadline
//! is past. Each tool call of either kind counts: the session answers [`MAX_CALLS`] and refuses the rest.
//!
//! Only the owner has this server (the launch adds it for owner runs, never a guest's, a bot guest's, a room's or a helper's, S5),
//! and it refuses to start when its own environment names a run or a person.

use std::ffi::OsString;
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{Map, Value, json};

use super::cli::in_a_run;
use super::run::{self, Ctx, Opts};
use super::status::{self, Outcome};
use super::{Step, program_in};
use crate::secrets::{self, StepRefusal};

/// The capability token of this server in `kernel version`.
pub const MODULE: &str = "steps-broker-v1";
/// The broker's name among a run's MCP servers (its tools are `mcp__kith-steps__step_notion` and the like).
pub const SERVER: &str = "kith-steps";
/// Tool calls (steps and calls alike) one broker session answers; the next is refused. A call holds the agent's lock while it
/// runs, so a run that loops on calls can make the host's timer passes answer busy, for at most this many calls a session.
pub const MAX_CALLS: u32 = 40;
/// A call that runs past this is killed, with everything it started.
pub const CALL_DEADLINE: Duration = Duration::from_secs(60);
/// Between TERM and KILL for a call at its deadline.
const CALL_GRACE: Duration = Duration::from_secs(2);
/// How long a call waits for the agent's lock before it answers `busy`.
const LOCK_WAIT: Duration = Duration::from_secs(1);
/// A `step_<service>` asked less than this after the step last started answers `recent` instead of running it.
pub const STEP_GAP: Duration = Duration::from_secs(60);
const MAX_ARGS: usize = 8;
const MAX_ARG_BYTES: usize = 500;
/// What a call answers of each of stdout and stderr (the last of it).
const MAX_OUT: usize = 32 * 1024;
/// Read beyond [`MAX_OUT`] before redacting, so a secret cut by the window's front edge is still whole in what is redacted.
const SLACK: usize = 1024;
const PROTOCOL: &str = "2025-06-18";

/// One server session: who it serves, the package it reads its declarations from, and what it has answered.
pub struct Broker<'a> {
    ctx: &'a Ctx,
    agent: String,
    snap: PathBuf,
    version: String,
    steps: Vec<Step>,
    calls: Vec<Step>,
    calls_made: u32,
    deadline: Duration,
}

impl<'a> Broker<'a> {
    /// The session for `agent`: its pinned snapshot's declarations, read once. A refusal says why there is nothing to serve.
    pub fn open(ctx: &'a Ctx, agent: &str) -> Result<Self, String> {
        let (snap, version) = run::snapshot_of(ctx, agent)?;
        let d = run::declared_in(&snap);
        if !d.errors.is_empty() {
            return Err(d.errors.join("; "));
        }
        if d.steps.is_empty() && d.calls.is_empty() {
            return Err(format!("{agent}@{version} declares no steps and no calls"));
        }
        // A run is recorded in the snapshot so `gc` keeps the version while this server answers from it.
        let _ = std::fs::create_dir_all(snap.join(".runs"));
        let _ = std::fs::write(
            snap.join(".runs")
                .join(format!("{}.broker", std::process::id())),
            "",
        );
        Ok(Broker {
            ctx,
            agent: agent.to_owned(),
            snap,
            version,
            steps: d.steps,
            calls: d.calls,
            calls_made: 0,
            deadline: CALL_DEADLINE,
        })
    }

    /// A shorter call deadline (tests).
    #[must_use]
    pub fn with_deadline(mut self, d: Duration) -> Self {
        self.deadline = d;
        self
    }

    /// Reads JSON-RPC lines until the input ends; every answer is one line.
    pub fn serve(&mut self, input: impl BufRead, mut out: impl Write) {
        for line in input.lines() {
            let Ok(line) = line else { break };
            if line.trim().is_empty() {
                continue;
            }
            let answer = match serde_json::from_str::<Value>(&line) {
                Ok(req) => self.handle(&req),
                Err(e) => Some(error(&Value::Null, -32700, &format!("parse error: {e}"))),
            };
            if let Some(a) = answer {
                let _ = writeln!(out, "{a}");
                let _ = out.flush();
            }
        }
        let _ = std::fs::remove_file(
            self.snap
                .join(".runs")
                .join(format!("{}.broker", std::process::id())),
        );
    }

    /// The answer to one message, or `None` for a notification.
    pub fn handle(&mut self, req: &Value) -> Option<Value> {
        let id = req.get("id")?;
        let method = req["method"].as_str().unwrap_or_default();
        Some(match method {
            "initialize" => {
                let theirs = req["params"]["protocolVersion"]
                    .as_str()
                    .unwrap_or(PROTOCOL);
                result(
                    id,
                    &json!({
                        "protocolVersion": theirs,
                        "capabilities": {"tools": {}},
                        "serverInfo": {"name": "kith-steps", "version": "1"},
                    }),
                )
            }
            "ping" => result(id, &json!({})),
            "tools/list" => result(id, &json!({"tools": self.tools()})),
            "tools/call" => {
                let name = req["params"]["name"].as_str().unwrap_or_default();
                let args = &req["params"]["arguments"];
                result(id, &self.call_tool(name, args))
            }
            other => error(
                id,
                -32601,
                &format!("{other} is not a method of this server"),
            ),
        })
    }

    fn tools(&self) -> Vec<Value> {
        let mut tools = Vec::new();
        for s in &self.steps {
            tools.push(json!({
                "name": tool_name("step", &s.service),
                "description": format!(
                    "Run {}'s declared step for {} now (it holds the service's secret, you never see it). Answers how it ended and what it printed, or busy with the last status when another pass is running it, or recent with the last status when it started less than {}s ago. Counts toward the {MAX_CALLS} calls a session.",
                    self.agent, s.service, STEP_GAP.as_secs()
                ),
                "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
            }));
        }
        for c in &self.calls {
            tools.push(json!({
                "name": tool_name("call", &c.service),
                "description": format!(
                    "Call {}'s declared {} program with these arguments (it holds the service's secret, you never see it). The program checks the arguments against its own grammar. At most {MAX_ARGS} arguments of {MAX_ARG_BYTES} bytes, {MAX_CALLS} calls a session; busy while a step of this agent runs.",
                    self.agent, c.service
                ),
                "inputSchema": {
                    "type": "object",
                    "properties": {"args": {"type": "array", "items": {"type": "string"}, "maxItems": MAX_ARGS}},
                    "required": ["args"],
                    "additionalProperties": false,
                },
            }));
        }
        tools
    }

    fn call_tool(&mut self, name: &str, args: &Value) -> Value {
        let known = self
            .steps
            .iter()
            .any(|s| tool_name("step", &s.service) == name)
            || self
                .calls
                .iter()
                .any(|c| tool_name("call", &c.service) == name);
        if known {
            self.calls_made += 1;
            if self.calls_made > MAX_CALLS {
                return text(
                    true,
                    &format!("refused: {MAX_CALLS} calls are the most one session makes"),
                );
            }
        }
        if let Some(s) = self
            .steps
            .iter()
            .find(|s| tool_name("step", &s.service) == name)
        {
            let service = s.service.clone();
            return self.step(&service);
        }
        if let Some(c) = self
            .calls
            .iter()
            .find(|c| tool_name("call", &c.service) == name)
            .cloned()
        {
            return self.call(&c, args);
        }
        text(true, &format!("{name} is not a tool of this server"))
    }

    fn step(&self, service: &str) -> Value {
        let opts = Opts {
            min_gap: Some(STEP_GAP),
            ..Opts::default()
        };
        let row = run::step_now(self.ctx, &self.agent, service, &opts);
        let mut answer = row.json();
        if matches!(row.outcome, Outcome::Busy | Outcome::Recent) {
            // not an error: another pass or a call is running (busy) or the step just ran (recent), and what it last did is
            // what there is to say
            answer["last"] = status::last_row(self.ctx.pkg.state.as_path(), &self.agent, service)
                .unwrap_or(Value::Null);
        }
        let bad = matches!(
            row.outcome,
            Outcome::Failed | Outcome::Timeout | Outcome::NotGranted | Outcome::Gone
        );
        text(bad, &answer.to_string())
    }

    fn call(&self, call: &Step, args: &Value) -> Value {
        let args = match args_of(args) {
            Ok(a) => a,
            Err(why) => return text(true, &format!("refused: {why}")),
        };
        let Some(program) = program_in(&self.snap, &call.program) else {
            return text(
                true,
                &format!(
                    "{} is not a file under tools/ of {}@{}",
                    call.program, self.agent, self.version
                ),
            );
        };
        let state = self.ctx.pkg.state.as_path();
        let lock = match take_lock_soon(state, &self.agent) {
            Ok(Some(l)) => l,
            Ok(None) => {
                run::kill_overdue(state, &self.agent, CALL_GRACE);
                return text(
                    true,
                    &json!({"outcome": "busy", "why": format!("a step or call of {} is running; ask again in a minute", self.agent)})
                        .to_string(),
                );
            }
            Err(e) => {
                return text(
                    true,
                    &json!({"outcome": "failed", "why": format!("the lock: {e}")}).to_string(),
                );
            }
        };
        // The lock is ours, so nothing of this agent runs: a record that is left is from a process that died.
        status::clear_running(state, &self.agent);
        // The grant is read again on every call, and nothing of the service is read before it answers.
        let grant = match secrets::step_grant(
            &self.ctx.secrets,
            self.ctx.env.clone(),
            &self.agent,
            &call.service,
        ) {
            Ok(g) => g,
            Err(StepRefusal::NotGranted(why)) => {
                return text(
                    true,
                    &json!({"outcome": "not-granted", "why": why}).to_string(),
                );
            }
            Err(StepRefusal::Failed(why)) => {
                return text(true, &json!({"outcome": "failed", "why": why}).to_string());
            }
        };
        let mut env = run::child_env(self.ctx, &self.agent, &call.service, &grant.own);
        env.retain(|(k, _)| k != "KITH_STEP");
        env.push(("KITH_CALL".into(), call.service.clone().into()));
        let mut command: Vec<OsString> = vec![program.into_os_string()];
        command.extend(call.args.iter().map(OsString::from));
        command.push("--".into());
        command.extend(args);
        let opts = Opts {
            deadline: self.deadline,
            grace: CALL_GRACE,
            min_gap: None,
        };
        let job = run::Job {
            ctx: self.ctx,
            agent: &self.agent,
            service: &call.service,
            version: &self.version,
            snap: &self.snap,
            argv: command,
            env,
            secrets: grant.secrets,
            opts: &opts,
        };
        let ran = run::spawn_parked(&job, &lock, true).and_then(|s| {
            let out = reader(s.capture_fd);
            let err = reader(s.err_fd.unwrap_or(-1));
            let (exit, late) = run::go_and_wait(&job, &s)?;
            let take = |rx: mpsc::Receiver<Vec<u8>>| {
                rx.recv_timeout(Duration::from_secs(3))
                    .map(|b| shown(&b, &job.secrets))
                    .unwrap_or_default()
            };
            Ok((exit, late, take(out), take(err)))
        });
        drop(job);
        drop(lock);
        match ran {
            Ok((exit, late, stdout, stderr)) => {
                let outcome = match (late, exit) {
                    (true, _) => "timeout",
                    (false, Some(0)) => "ok",
                    _ => "failed",
                };
                text(
                    outcome != "ok",
                    &json!({"outcome": outcome, "exit": exit, "stdout": stdout, "stderr": stderr})
                        .to_string(),
                )
            }
            Err(why) => text(true, &json!({"outcome": "failed", "why": why}).to_string()),
        }
    }
}

/// The agent's lock, waiting up to [`LOCK_WAIT`] for a holder that is just letting go (a pass at its end, a fork elsewhere in this
/// process that has the descriptor until it execs); `None` when it is still held.
fn take_lock_soon(state: &Path, agent: &str) -> std::io::Result<Option<std::fs::File>> {
    let end = std::time::Instant::now() + LOCK_WAIT;
    loop {
        match run::take_lock(state, agent)? {
            Some(l) => return Ok(Some(l)),
            None if std::time::Instant::now() >= end => return Ok(None),
            None => std::thread::sleep(Duration::from_millis(25)),
        }
    }
}

/// `step_notion`, `call_treg`: a tool name holds letters, digits, `_` and `-` only, so a service's dot becomes `_`.
pub fn tool_name(kind: &str, service: &str) -> String {
    format!("{kind}_{}", service.replace('.', "_"))
}

/// The call's arguments: an array of at most [`MAX_ARGS`] strings of at most [`MAX_ARG_BYTES`] bytes with no NUL and no newline.
fn args_of(v: &Value) -> Result<Vec<OsString>, String> {
    let Some(list) = v.get("args").and_then(Value::as_array) else {
        return Err("args must be an array of strings".to_owned());
    };
    if list.len() > MAX_ARGS {
        return Err(format!("at most {MAX_ARGS} arguments"));
    }
    let mut out = Vec::new();
    for a in list {
        let Some(s) = a.as_str() else {
            return Err("args must be an array of strings".to_owned());
        };
        if s.len() > MAX_ARG_BYTES {
            return Err(format!("an argument is over {MAX_ARG_BYTES} bytes"));
        }
        if s.contains(['\0', '\n', '\r']) {
            return Err("an argument holds a NUL or a newline".to_owned());
        }
        out.push(OsString::from(s));
    }
    Ok(out)
}

fn text(is_error: bool, body: &str) -> Value {
    json!({"content": [{"type": "text", "text": body}], "isError": is_error})
}

fn result(id: &Value, r: &Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": r})
}

fn error(id: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// Reads a pipe (a descriptor this takes; negative: none) to its end on a thread, keeping the last `MAX_OUT + SLACK` bytes.
fn reader(fd: i32) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    let pipe = (fd >= 0).then(|| super::sys::own(fd));
    std::thread::spawn(move || {
        let mut buf: Vec<u8> = Vec::new();
        if let Some(mut p) = pipe {
            let mut chunk = [0u8; 8192];
            while let Ok(n) = p.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
                if buf.len() > MAX_OUT + SLACK {
                    let cut = buf.len() - (MAX_OUT + SLACK);
                    buf.drain(..cut);
                }
            }
        }
        let _ = tx.send(buf);
    });
    rx
}

/// What a call answers of one stream: redacted first (the window is wider than the answer), then the last [`MAX_OUT`] bytes.
fn shown(raw: &[u8], secrets: &[String]) -> String {
    let redacted = status::redact(&String::from_utf8_lossy(raw), secrets);
    if redacted.len() <= MAX_OUT {
        return redacted;
    }
    let mut at = redacted.len() - MAX_OUT;
    while !redacted.is_char_boundary(at) {
        at += 1;
    }
    redacted[at..].to_owned()
}

/// What `kith kernel steps serve` refuses before it starts: a run or a person in its own environment.
pub fn refusal(env: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    in_a_run(env).map(|var| {
        format!("kith kernel steps: serve is for the owner outside any run ({var} is set)")
    })
}

/// `kith kernel steps serve --agent A`: the server on this process's stdin and stdout. The exit code.
pub fn serve_stdio(ctx: &Ctx, agent: &str) -> i32 {
    let mut broker = match Broker::open(ctx, agent) {
        Ok(b) => b,
        Err(why) => {
            eprintln!("kith kernel steps serve: {why}");
            return 1;
        }
    };
    broker.serve(std::io::stdin().lock(), std::io::stdout().lock());
    0
}

/// The MCP entry the owner's launch adds for `agent`: this program started as `kernel steps serve`, with a fixed environment of
/// locations (never a secret, never a person or a run), picked from the launch's own.
pub fn mcp_entry(program: &str, agent: &str, launch_env: &dyn Fn(&str) -> Option<String>) -> Value {
    const LOCATIONS: [&str; 12] = [
        "HOME",
        "KITH_STATE",
        "KITH_HOME",
        "KITH_AGENTS",
        "KITH_AUTH",
        "KITH_SERVE_DIR",
        "KITH_GITHUB_GIT",
        "KITH_SECURITY_BIN",
        "KITH_OP_BIN",
        "HQ_STATE",
        "HQ_HOME",
        "HQ_AGENTS",
    ];
    let mut env = Map::new();
    for k in LOCATIONS {
        if let Some(v) = launch_env(k).filter(|v| !v.is_empty()) {
            env.insert(k.to_owned(), Value::String(v));
        }
    }
    json!({
        "command": program,
        "args": ["kernel", "steps", "serve", "--agent", agent],
        "env": env,
    })
}

/// Whether the launch adds the broker: the owner's own top-level run (not nested in another agent's, which is a helper's), on a
/// codex-family engine (a Claude run reaches the service through `kith-auth` itself), of a package that declares steps or calls.
pub fn wanted(owner: bool, nested: bool, claude: bool, pkg: &Path) -> bool {
    if !owner || nested || claude {
        return false;
    }
    let d = run::declared_in(pkg);
    !(d.steps.is_empty() && d.calls.is_empty())
}
