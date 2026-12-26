//! `kith kernel run-once <engine> -- <task>`: one task on one engine over ACP, the answer on stdout. The kernel's
//! one-shot path (`kernel/adapters/harness.py`) calls it for an engine whose table row says `oneshot: acp`
//! (docs/plans/core-design.md section 7). The run itself is `kith_acp::run_once`.

use anyhow::{Result, anyhow, bail};
use kith_acp::{Failure, FailureKind, RunSpec, depleted, needs_sign_in};
use kith_kernel::engines::{self, Reach, RunKind};
use serde_json::{Value, json};
use std::io::Read as _;
use std::path::PathBuf;
use std::time::Duration;

/// Exit code for "this engine has no ACP one-shot here" (neither an ACP mode nor a registry
/// adapter Kith may start): the final answer, Kith runs non-Claude engines over ACP. Nothing was started. (BSD `EX_CONFIG`.)
pub const NOT_AVAILABLE: i32 = 78;

/// Exit code for a run [`cannot_hold`] refused (a Hermes run without bypass): permanent until the agent's mode changes, so a wake
/// ends its requests as failed at once and does not retry. Nothing was started. Not 78 (that is "no ACP one-shot here", and the
/// held client's "holder lost"), not 10 (a refused turn claim), not 1 (any other failure, retried).
pub const CANNOT_HOLD: i32 = 79;

pub struct Args {
    pub engine: String,
    pub model: Option<String>,
    pub cwd: Option<PathBuf>,
    pub dirs: Vec<PathBuf>,
    pub mcp_config: Option<String>,
    pub json: bool,
    pub approve: bool,
    pub timeout: u64,
    pub acp_command: Option<String>,
    pub task: Vec<String>,
}

/// A command was given (`--acp-command`, `KITH_RUN_ONCE_ACP_COMMAND`) in place of the engine's own adapter: whatever it
/// starts is not the one whose asks Kith knows how to read.
pub(crate) fn command_overridden(given: Option<&str>) -> bool {
    given.is_some_and(|c| !c.is_empty()) || std::env::var("KITH_RUN_ONCE_ACP_COMMAND").is_ok_and(|c| !c.is_empty())
}

/// Whether this path runs `engine`: the table's one-shots, less Claude, whose one-shot is its own command.
fn runs_over_acp(engine: &engines::Engine) -> bool {
    engine.id != engines::DEFAULT && engine.can(RunKind::OneShot)
}

/// The ACP command line to run `engine` with, or `None` when it has no ACP one-shot here (said on stderr; the caller
/// exits [`NOT_AVAILABLE`]). `given` overrides it (tests, `KITH_RUN_ONCE_ACP_COMMAND`); empty counts as not given.
pub(crate) async fn acp_command(engine: &engines::Engine, given: Option<String>) -> Result<Option<String>> {
    Ok(Some(match given.or_else(|| std::env::var("KITH_RUN_ONCE_ACP_COMMAND").ok()) {
        Some(c) if !c.is_empty() => c,
        _ if !runs_over_acp(engine) => {
            eprintln!(
                "kith: {} has no ACP one-shot on this computer; Kith runs non-Claude engines over ACP",
                engine.name
            );
            return Ok(None);
        }
        _ => {
            let Some((_, path)) = engines::detect(engine, &|b| crate::agent::backends::which(b)) else {
                bail!("{} is not installed ({})", engine.bins[0], engine.setup);
            };
            match engine.local {
                Some(local) => local.replace("{bin}", &crate::shell::quote(&path.to_string_lossy())),
                // No ACP mode in the CLI itself (codex): its registry adapter, as the app's chats start it.
                None => match crate::agent::backends::launch_candidates(engine.id, |_| {}).await {
                    Ok(cmds) if !cmds.is_empty() => cmds[0].acp(),
                    other => {
                        let why = other.err().map(|e| format!(" ({e:#})")).unwrap_or_default();
                        eprintln!(
                            "kith: {} has no ACP adapter to start here{why}; Kith runs non-Claude engines over ACP",
                            engine.name
                        );
                        return Ok(None);
                    }
                },
            }
        }
    }))
}

/// The session modes a run is in: what the native one-shots had, workspace-write, or full access with `approve`; asks
/// reach `handle`, which refuses them without it.
pub(crate) fn modes(engine: &engines::Engine, approve: bool) -> Vec<String> {
    engines::session_modes(engine.id, if approve { Reach::Full } else { Reach::Workspace })
        .iter()
        .map(|m| (*m).to_owned())
        .collect()
}

/// Why a run without `approve` must not start on `engine` (see [`engines::refuses_unbypassed`], the one switch):
/// refused before the engine is spawned, never started in its own mode.
pub(crate) fn cannot_hold(engine: &engines::Engine, approve: bool) -> Option<String> {
    (!approve && engines::refuses_unbypassed(engine.id)).then(|| engines::refusal(engine.id))
}

/// Runs it and returns the exit code.
pub async fn run(a: Args) -> Result<i32> {
    let engine =
        engines::find(&a.engine).ok_or_else(|| anyhow!("no engine called {} (kith engines lists them)", a.engine))?;
    if let Some(why) = cannot_hold(engine, a.approve) {
        if a.json {
            println!("{}", json!({"error": why, "kind": "error", "resets_at": null, "cost_usd": null}));
        } else {
            eprintln!("kith: {}: {why}", engine.id);
        }
        return Ok(CANNOT_HOLD);
    }
    let Some(command) = acp_command(engine, a.acp_command.clone()).await? else {
        return Ok(NOT_AVAILABLE);
    };
    let task = if a.task.is_empty() {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        s
    } else {
        a.task.join(" ")
    };
    if task.trim().is_empty() {
        bail!("no task: give it after `--`, or on stdin");
    }
    let cwd = match a.cwd {
        Some(c) => c,
        None => std::env::current_dir()?,
    };
    let mcp_servers = match a.mcp_config.as_deref() {
        None | Some("") => json!([]),
        Some(c) => {
            let text = if c.trim_start().starts_with('{') { c.to_owned() } else { std::fs::read_to_string(c)? };
            kith_acp::mcp_servers(&serde_json::from_str::<Value>(&text).map_err(|e| anyhow!("--mcp-config: {e}"))?)
        }
    };
    let spec = RunSpec {
        command,
        cwd: cwd.to_string_lossy().into_owned(),
        dirs: a.dirs.iter().map(|d| d.to_string_lossy().into_owned()).collect(),
        env: Vec::new(),
        model: a.model,
        modes: modes(engine, a.approve),
        mcp_servers,
        task,
        timeout: Duration::from_secs(a.timeout),
        approve: a.approve,
        allow_granted_mcp: engines::allows_granted_mcp_asks(engine.id) && !command_overridden(a.acp_command.as_deref()),
        ..RunSpec::default()
    };
    let (result, spent) = kith_acp::run_once_spent(spec).await;
    match result {
        Ok(out) if a.json => {
            println!("{}", out.to_json());
            Ok(0)
        }
        Ok(out) => {
            if !out.text.is_empty() {
                println!("{}", out.text.trim_end());
            }
            Ok(0)
        }
        Err(e) => {
            let (kind, resets_at) = classify(&e);
            if a.json {
                // `cost_usd`: what the engine had reported before it failed, which a delegation's cap still counts.
                println!(
                    "{}",
                    json!({"error": format!("{e:#}"), "kind": kind, "resets_at": resets_at, "cost_usd": spent})
                );
            } else {
                eprintln!("kith: {} ({kind}): {e:#}", engine.id);
            }
            Ok(1)
        }
    }
}

/// What kind of failure `e` is, for the caller: `depleted` (with when the plan resets), `needs_sign_in`, `timeout`,
/// `exited` or plain `error`.
pub(crate) fn classify(e: &anyhow::Error) -> (&'static str, Option<i64>) {
    if let Some(d) = depleted(e) {
        return ("depleted", d.resets_at);
    }
    if needs_sign_in(e) {
        return ("needs_sign_in", None);
    }
    match e.downcast_ref::<Failure>().map(|f| f.kind) {
        Some(FailureKind::Timeout) => ("timeout", None),
        Some(FailureKind::Exited) => ("exited", None),
        _ => ("error", None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_kernel::engines::Oneshot;

    #[test]
    fn the_engines_refused_a_one_shot_over_acp() {
        let refused: Vec<&str> = engines::ENGINES.iter().filter(|e| !runs_over_acp(e)).map(|e| e.id).collect();
        assert_eq!(refused, ["claude", "pi", "amp", "vibe", "antigravity"]);
    }

    fn args(engine: &str) -> Args {
        Args {
            engine: engine.into(),
            model: None,
            cwd: None,
            dirs: Vec::new(),
            mcp_config: None,
            json: true,
            approve: false,
            timeout: 5,
            // Empty: not given, and KITH_RUN_ONCE_ACP_COMMAND is not read either.
            acp_command: Some(String::new()),
            task: vec!["hello".into()],
        }
    }

    #[tokio::test]
    async fn registry_only_engines_but_codex_stay_native() {
        for engine in ["pi", "amp", "vibe", "antigravity"] {
            let e = engines::find(engine).unwrap();
            assert!(e.local.is_none() && matches!(e.oneshot, Oneshot::Acp), "{engine} changed in the table");
            assert_eq!(run(args(engine)).await.unwrap(), NOT_AVAILABLE, "{engine}");
        }
    }

    #[test]
    fn hermes_runs_over_its_own_acp_in_dont_ask_and_has_no_mode_for_a_run_without_bypass() {
        let hermes = engines::find("hermes").unwrap();
        assert!(hermes.local.is_some() && matches!(hermes.oneshot, Oneshot::Acp));
        assert_eq!(modes(hermes, false).is_empty(), engines::HERMES_REFUSES_WITHOUT_BYPASS);
        assert_eq!(modes(hermes, true), ["dont_ask"]);
    }

    #[tokio::test]
    async fn a_hermes_run_without_bypass_is_refused_before_the_engine_starts() {
        if !engines::HERMES_REFUSES_WITHOUT_BYPASS {
            return;
        }
        // A command that leaves a mark if it is ever started: the refusal must come first.
        let dir = std::env::temp_dir().join(format!("kith-hermes-refuse-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mark = dir.join("started");
        let mut a = args("hermes");
        a.acp_command = Some(format!("touch {}", crate::shell::quote(&mark.to_string_lossy())));
        assert_eq!(run(a).await.unwrap(), CANNOT_HOLD);
        assert!(!mark.exists(), "the engine was started");
        let _ = std::fs::remove_dir_all(&dir);
        let hermes = engines::find("hermes").unwrap();
        assert!(cannot_hold(hermes, false).unwrap().contains("bypass"));
        assert!(cannot_hold(hermes, true).is_none());
        assert!(cannot_hold(engines::find("codex").unwrap(), false).is_none());
    }
}
