//! `kith kernel steps <verb>`:
//!
//! ```text
//! run <agent> [<step>] [--json]   the agent's declared steps (or the one named) now, one at a time
//! run --all [--json]              every agent's, as the host's timer does (a step that started under nine minutes ago waits)
//! status [--agent A]              JSON: the last result of every step and the steps running now
//! serve --agent A                 the broker: an MCP server on stdio for a sandboxed run (see `serve`)
//! ```
//!
//! `run` is the owner's, outside any run: it refuses when `KITH_RUN_TOKEN`, `CODEX_SANDBOX`, a person or a turn claim is in its
//! environment. Exit 0 once the pass ran (read the rows for how each step ended), 1 for a refusal, 2 for a usage error.

use std::fmt::Write as _;

use serde_json::Value;

use super::run::{self, Ctx, MIN_GAP, Opts};
use super::status::{self, Row};

/// What a verb printed and how it ended.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Out {
    pub stdout: String,
    pub stderr: String,
    pub code: i32,
}

const USAGE: &str = "usage: kith kernel steps run <agent> [<step>] [--json] | run --all [--json] | status [--agent A] | serve --agent A";

/// The variables that mean this is a run (or a person), where no step may start.
const IN_A_RUN: [&str; 4] = [
    "KITH_RUN_TOKEN",
    "CODEX_SANDBOX",
    "KITH_PERSON",
    "KITH_TURN_CLAIM",
];

fn usage(why: &str) -> Out {
    Out {
        stderr: format!("kith kernel steps: {why}\n{USAGE}\n"),
        code: 2,
        ..Out::default()
    }
}

/// The name of the variable that says this is a run, when one is set (and not empty).
pub fn in_a_run(env: &dyn Fn(&str) -> Option<String>) -> Option<&'static str> {
    IN_A_RUN
        .into_iter()
        .find(|k| env(k).is_some_and(|v| !v.is_empty()))
}

/// `kith kernel steps ARGS...`.
pub fn run(ctx: &Ctx, env: &dyn Fn(&str) -> Option<String>, args: &[String]) -> Out {
    let Some((verb, rest)) = args.split_first() else {
        return usage("no verb");
    };
    match verb.as_str() {
        "-h" | "--help" => Out {
            stdout: format!("{USAGE}\n"),
            ..Out::default()
        },
        "run" => run_verb(ctx, env, rest),
        "status" => status_verb(ctx, rest),
        "serve" => serve_verb(ctx, env, rest),
        other => usage(&format!("{other} is not a verb")),
    }
}

fn run_verb(ctx: &Ctx, env: &dyn Fn(&str) -> Option<String>, args: &[String]) -> Out {
    let (mut all, mut json_out) = (false, false);
    let mut words: Vec<&str> = Vec::new();
    for a in args {
        match a.as_str() {
            "--all" => all = true,
            "--json" => json_out = true,
            f if f.starts_with('-') => return usage(&format!("{f} is not an option of run")),
            w => words.push(w),
        }
    }
    let agent_step = match (all, words.as_slice()) {
        (true, []) => None,
        (false, [agent]) => Some((*agent, None)),
        (false, [agent, step]) => Some((*agent, Some(*step))),
        _ => return usage("run takes an agent and a step, or --all"),
    };
    if let Some(var) = in_a_run(env) {
        return Out {
            stderr: format!(
                "kith kernel steps: run is for the owner outside any run ({var} is set)\n"
            ),
            code: 1,
            ..Out::default()
        };
    }
    let rows = match agent_step {
        None => run::run_all(
            ctx,
            &Opts {
                min_gap: Some(MIN_GAP),
                ..Opts::default()
            },
        ),
        Some((agent, step)) => run::run_agent(ctx, agent, step, &Opts::default()),
    };
    Out {
        stdout: render(&rows, json_out),
        ..Out::default()
    }
}

fn render(rows: &[Row], as_json: bool) -> String {
    if as_json {
        return format!("{}\n", Value::Array(rows.iter().map(Row::json).collect()));
    }
    let mut out = String::new();
    for r in rows {
        let exit = r.exit.map_or_else(String::new, |e| format!(" exit {e}"));
        let _ = writeln!(out, "{} {} {}{exit}", r.agent, r.service, r.outcome.word());
    }
    out
}

/// `serve --agent A`: the broker on this process's stdin and stdout, until the input ends. It never prints to stdout itself
/// (that is the protocol's), so a refusal is on stderr.
fn serve_verb(ctx: &Ctx, env: &dyn Fn(&str) -> Option<String>, args: &[String]) -> Out {
    let agent = match args {
        [flag, agent] if flag == "--agent" => agent,
        _ => return usage("serve takes --agent A"),
    };
    if let Some(why) = super::serve::refusal(env) {
        return Out {
            stderr: format!("{why}\n"),
            code: 1,
            ..Out::default()
        };
    }
    Out {
        code: super::serve::serve_stdio(ctx, agent),
        ..Out::default()
    }
}

fn status_verb(ctx: &Ctx, args: &[String]) -> Out {
    let mut agent: Option<&str> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--json" => {}
            "--agent" => match it.next() {
                Some(v) => agent = Some(v),
                None => return usage("--agent needs a name"),
            },
            other => return usage(&format!("{other} is not an option of status")),
        }
    }
    let report = status::report(&ctx.pkg.state, agent, &run::running_now);
    Out {
        stdout: format!("{report}\n"),
        ..Out::default()
    }
}
