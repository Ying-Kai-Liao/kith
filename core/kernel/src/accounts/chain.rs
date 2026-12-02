//! `run-chain`: a non-interactive one-shot over `pick`'s candidates (`run_chain` in `kernel/lib/kith_accounts.py`). The
//! first candidate that can run runs; exit 4 (it can't run: not logged in) or a usage-limit message moves to the next, and
//! the limit also marks the account out. Each attempt is a whole child command the caller names (`kith AGENT [--account ID]
//! ARGS...`), so it claims its session and starts the harness as any run does. Output is held until the attempt ends, so
//! a failed attempt's stdout is never shown: only the last one's is.

use super::change::{self, Change};
use super::{Ctx, clock, in_family, pick_from, state};
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// A failed run whose short output says the account is out of usage (a long output that mentions limits is a task).
pub fn limited(code: i32, text: &str) -> bool {
    code != 0 && text.chars().count() < 4000 && limit_re().is_match(text)
}

fn limit_re() -> &'static regex::Regex {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(r"(?i)you've hit your .{0,30}limit|usage limit|weekly limit|rate.?limit")
            .expect("LIMIT_RE is a valid pattern")
    })
}

/// What one attempt printed and how it ended.
struct Attempt {
    code: i32,
    stdout: String,
    stderr: String,
}

/// Runs `argv` with `KITH_CHAIN_CHILD=1` added, stdin as it is, stdout and stderr held. `env`: the environment the attempt is
/// given instead of this process's (a launch whose own environment was built for the run, such as a schedule's turn).
fn attempt(argv: &[String], env: Option<&HashMap<String, String>>) -> std::io::Result<Attempt> {
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..]);
    if let Some(env) = env {
        cmd.env_clear().envs(env);
    }
    let o = cmd
        .env("KITH_CHAIN_CHILD", "1")
        .stdin(Stdio::inherit())
        .output()?;
    Ok(Attempt {
        code: exit_code(o.status),
        stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
    })
}

/// A process a signal ended reads as Python's negative return code taken as an exit status (`sys.exit(-9)` is 247).
#[cfg(unix)]
fn exit_code(s: std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt as _;
    s.code()
        .unwrap_or_else(|| (-s.signal().unwrap_or(0)) & 0xff)
}

#[cfg(not(unix))]
fn exit_code(s: std::process::ExitStatus) -> i32 {
    s.code().unwrap_or(1)
}

/// The walk. `kith` is the child program; each attempt is `kith AGENT [--account ID] ARGS...`. Returns the exit code of the
/// last attempt (4 and a line on `err` when the state can't be read or a mark can't be made).
pub fn run(
    ctx: &Ctx<'_>,
    agent: &str,
    agent_md: &Path,
    kith: &Path,
    args: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let base = [kith.to_string_lossy().into_owned()];
    run_with(ctx, agent, agent_md, &base, &[], args, None, out, err)
}

/// [`run`] with the child's own command line: each attempt is `BASE... AGENT TAIL... [--account ID] ARGS...` (a run here
/// starts its attempts as `kith kernel launch-exec AGENT --kernel DIR ...`), and optionally its own environment.
#[allow(clippy::too_many_arguments, clippy::implicit_hasher)]
pub fn run_with(
    ctx: &Ctx<'_>,
    agent: &str,
    agent_md: &Path,
    base: &[String],
    tail: &[String],
    args: &[String],
    env: Option<&HashMap<String, String>>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let state = match change::read_state(&ctx.machine) {
        Ok(s) => s,
        Err(e) => {
            let _ = writeln!(err, "kith: {e}");
            return 4;
        }
    };
    let s = super::settings::read(ctx);
    let p = pick_from(
        ctx,
        &s,
        agent,
        Some(agent_md),
        false,
        clock::now(),
        &state::Fixed(state),
    );
    let todo = &p.candidates;
    let (mut code, mut last) = (4, String::new());
    // the ids that ran into their limit: an id signed in as the same login hits the same one, so it is not tried
    let mut hit: Vec<&String> = vec![];
    for (n, entry) in todo.iter().enumerate() {
        if hit.iter().any(|h| super::limits::same_login(ctx, h, entry)) {
            continue;
        }
        // The first attempt of its own harness's family is the plain run (it picks the same account); any other is named.
        let plain = n == 0 && in_family(entry, &p.harness);
        let mut cmd = base.to_vec();
        cmd.push(agent.to_owned());
        cmd.extend(tail.iter().cloned());
        if !plain {
            cmd.extend(["--account".to_owned(), entry.clone()]);
        }
        cmd.extend(args.iter().cloned());
        let a = match attempt(&cmd, env) {
            Ok(a) => a,
            Err(e) => {
                let _ = writeln!(err, "kith: can't run {}: {e}", cmd[0]);
                return 1;
            }
        };
        let _ = err.write_all(a.stderr.as_bytes());
        let seen = format!("{}{}", a.stdout, a.stderr);
        (code, last) = (a.code, a.stdout);
        let next = todo[n + 1..]
            .iter()
            .find(|i| !hit.iter().any(|h| super::limits::same_login(ctx, h, i)));
        if code == 4
            && let Some(next) = next
        {
            // this account can't run (not logged in): the next one
            let _ = writeln!(err, "kith: {entry} can't run; trying {next}");
            continue;
        }
        if limited(code, &seen) {
            // The reset the message names (10:50am) is set exactly: it replaces an earlier guess that was longer. Without
            // one the default hour only ever lengthens a mark.
            let until = super::limits::limit_reset(&seen, change::now_secs());
            let c = Change::Out {
                id: entry.clone(),
                until,
                reason: "rate_limit".to_owned(),
                extend_only: until.is_none(),
            };
            if let Err(e) = change::make(&ctx.machine, &c, change::now_secs()) {
                let _ = writeln!(err, "kith: {e}");
                return 4;
            }
            hit.push(entry);
            if let Some(next) = todo[n + 1..]
                .iter()
                .find(|i| !hit.iter().any(|h| super::limits::same_login(ctx, h, i)))
            {
                let _ = writeln!(err, "kith: {entry} is out of usage; moving to {next}");
                continue;
            }
        }
        break;
    }
    let _ = out.write_all(last.as_bytes());
    let _ = out.flush();
    code
}

#[cfg(all(test, unix))]
mod tests {
    use super::{attempt, limited};
    use std::collections::HashMap;

    #[test]
    #[allow(clippy::expect_used)]
    fn an_attempt_gets_the_given_environment_and_the_chain_mark_and_nothing_else() {
        let env: HashMap<String, String> = [("KITH_VIA", "schedule"), ("PATH", "/usr/bin:/bin")]
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .into();
        let argv = [
            "/bin/sh",
            "-c",
            "echo via=$KITH_VIA chain=$KITH_CHAIN_CHILD home=${HOME-unset}",
        ]
        .map(str::to_owned);
        let a = attempt(&argv, Some(&env)).expect("sh runs");
        assert_eq!(a.stdout, "via=schedule chain=1 home=unset\n");
    }

    #[test]
    fn a_short_failure_naming_a_limit_is_limited() {
        assert!(limited(1, "You've hit your session limit"));
        assert!(limited(1, "Rate-limit exceeded"));
        assert!(limited(2, "usage limit reached"));
        assert!(!limited(0, "usage limit"));
        assert!(!limited(1, "boom"));
        assert!(!limited(1, &format!("usage limit {}", "x".repeat(4000))));
    }
}
