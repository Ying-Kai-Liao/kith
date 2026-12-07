//! `kith self <verb>`: the agent's side of self-edit.
//!
//! ```text
//! kith self begin [--agent NAME]                    a copy of the role's HEAD to edit (prints its folder and the commit)
//! kith self apply --why "..." [--from DIR]          applies what the copy changed (Instructions and learned at once, Code on
//!                                                   the owner's yes, Reach refused)
//! kith self undo <commit> [--why "..."]             puts back what one applied edit changed (refused if those paths changed since)
//! kith self sync [--agent NAME | --all]             keeps the role in step with its origin on other Macs (fetch, decide, push)
//! ```
//!
//! Only the owner's runs (and the owner's terminal) may: a person's run, or any run inside a guest's sandbox, is refused.
//! The agent is the run's own (`KITH_AGENT`); `--agent` names it from a terminal that is no agent's run, or, in an agent's
//! run, another agent's package when the run's agent declares `edits_agents: true` (builder): Instructions and Code apply
//! at once for it, Reach is refused as for everyone, and the commit and the Feed post name both agents.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Map, Value, json};

use super::sync::{self, Synced};
use super::{Applied, Change, Class, MARKER, Res, Role};
use crate::permit::{Env, call_host_ask};
use crate::pkg::Ctx;
use crate::pkg::cli::Out;

const USAGE: &str = "usage: kith self begin [--agent NAME]
       kith self apply --why \"what and why\" [--from DIR] [--agent NAME]
       kith self undo <commit> [--why \"...\"] [--agent NAME]
       kith self sync [--agent NAME | --all] [--commit-dirty [--message MSG]] [--no-sync] [--from REMOTE] [--resume] [--json]";

/// How long a Code card waits for the owner (kith-permit's own cards wait as long).
const CARD_WAIT: Duration = Duration::from_secs(660);
/// The host shows at most this much of a card's text.
const CARD_TEXT: usize = 5800;
const FEED_WAIT: Duration = Duration::from_secs(60);

/// `kith self ARGS...`.
pub fn run(ctx: &Ctx, env: &Env, args: &[String]) -> Out {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let (verb, rest) = match a.split_first() {
        Some((v, r)) => (*v, r),
        None => ("--help", &[][..]),
    };
    if matches!(verb, "-h" | "--help" | "help") {
        return Out {
            stdout: format!("{USAGE}\n"),
            ..Out::default()
        };
    }
    if verb == "sync" {
        return match owner_only(env) {
            Ok(()) => sync_verb(ctx, env, rest),
            Err(why) => Out {
                stderr: format!("kith self: {why}\n"),
                code: 1,
                ..Out::default()
            },
        };
    }
    let done = owner_only(env).and_then(|()| match verb {
        "begin" => begin(ctx, env, rest),
        "apply" => apply(ctx, env, rest),
        "undo" => undo(ctx, env, rest),
        _ => Err(format!("no verb {verb}\n{USAGE}")),
    });
    match done {
        Ok(text) => Out {
            stdout: text,
            ..Out::default()
        },
        Err(why) => Out {
            stderr: format!("kith self: {why}\n"),
            code: 1,
            ..Out::default()
        },
    }
}

/// The owner's runs only: no person's run, nothing inside a guest's sandbox.
fn owner_only(env: &Env) -> Res<()> {
    if env.get("KITH_PERSON").is_some() || crate::ask::guest_sandbox() {
        return Err(
            "only the owner's runs change an agent's package; ask the owner instead".to_owned(),
        );
    }
    Ok(())
}

/// `--flag VALUE` pairs, `--switch`es and the bare words.
struct Args<'a> {
    flags: Vec<(&'a str, &'a str)>,
    switches: Vec<&'a str>,
    words: Vec<&'a str>,
}

/// `known` take a value; `switches` don't.
fn parse<'a>(rest: &[&'a str], known: &[&str], switches: &[&'a str]) -> Res<Args<'a>> {
    let mut out = Args {
        flags: vec![],
        switches: vec![],
        words: vec![],
    };
    let mut it = rest.iter();
    while let Some(&a) = it.next() {
        if let Some(name) = a.strip_prefix("--") {
            let (name, value) = match name.split_once('=') {
                Some((n, v)) => (n, Some(v)),
                None => (name, None),
            };
            if value.is_none()
                && let Some(&sw) = switches.iter().find(|&&w| w == name)
            {
                out.switches.push(sw);
                continue;
            }
            if !known.contains(&name) {
                return Err(format!("unknown option --{name}\n{USAGE}"));
            }
            let value = match value {
                Some(v) => v,
                None => *it.next().ok_or_else(|| format!("--{name} needs a value"))?,
            };
            out.flags.push((name, value));
        } else {
            out.words.push(a);
        }
    }
    Ok(out)
}

impl Args<'_> {
    fn get(&self, name: &str) -> Option<&str> {
        self.flags
            .iter()
            .rev()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| *v)
    }

    fn on(&self, name: &str) -> bool {
        self.switches.contains(&name)
    }
}

/// Who the verb works on: the agent whose package changes, and, for a builder-style run, the agent that makes the change.
struct Target {
    agent: String,
    /// The calling agent when it is not the one being changed (`--agent`, only for an `edits_agents` agent).
    by: Option<String>,
}

/// The agent the verb works on: the run's own. A terminal that is no agent's run names one with `--agent`; a run naming
/// another agent is refused unless its own committed capabilities.yaml declares `edits_agents: true` (builder).
fn agent_of(ctx: &Ctx, env: &Env, a: &Args) -> Res<Target> {
    let own = env.get("KITH_AGENT");
    match (own, a.get("agent")) {
        (Some(own), Some(named)) if named != own => {
            if Role::open(ctx, own).is_ok_and(|r| r.edits_agents()) {
                Ok(Target {
                    agent: named.to_owned(),
                    by: Some(own.to_owned()),
                })
            } else {
                Err(format!(
                    "{own}'s run changes only {own}'s own package, not {named}'s (--agent is for an agent whose capabilities.yaml declares edits_agents)"
                ))
            }
        }
        (Some(own), _) => Ok(Target {
            agent: own.to_owned(),
            by: None,
        }),
        // a run with no KITH_AGENT is still a run: it names no agent of its own, so it can't name another
        (None, Some(_))
            if ["KITH_ASK_TOKEN", "KITH_ASK_ID"]
                .iter()
                .any(|k| env.get(k).is_some()) =>
        {
            Err("this run has no agent of its own, so it can't name one with --agent".to_owned())
        }
        (None, Some(named)) => Ok(Target {
            agent: named.to_owned(),
            by: None,
        }),
        (None, None) => Err("which agent? this is no agent's run: give --agent NAME".to_owned()),
    }
}

/// The run that made the edit, for the commit: the ask, the Claude session or the terminal.
fn run_id(env: &Env) -> String {
    [
        "KITH_ASK_ID",
        "CLAUDE_CODE_SESSION_ID",
        "KITH_TERMINAL_SESSION",
    ]
    .iter()
    .find_map(|k| env.get(k))
    .unwrap_or("terminal")
    .to_owned()
}

/// Where this run's copy of the role lives: under the run's own agent's files (never in a repo, and a run may edit
/// there). An agent editing another's package keeps the copy in its own folder, named for the target.
fn copy_dir(ctx: &Ctx, role: &Role, by: Option<&str>, env: &Env) -> PathBuf {
    match by {
        None => role
            .life
            .join("files")
            .join(".self-edit")
            .join(run_slug(env)),
        Some(by) => crate::pkg::life(ctx, by)
            .join("files")
            .join(".self-edit")
            .join(format!("{}-{}", role.agent, run_slug(env))),
    }
}

/// The run's id as a file name.
fn run_slug(env: &Env) -> String {
    run_id(env)
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Where a Code card's whole diff is written when the card can't hold it.
fn card_diff_file(role: &Role, env: &Env) -> PathBuf {
    role.life
        .join("files")
        .join("self-edits")
        .join(format!("card-{}.diff", run_slug(env)))
}

fn read_marker(dir: &Path) -> Res<(String, String)> {
    let text = fs::read_to_string(dir.join(MARKER)).map_err(|_| {
        format!(
            "{} is not a copy from kith self begin (no {MARKER} in it)",
            dir.display()
        )
    })?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("{MARKER}: {e}"))?;
    let field = |k: &str| {
        v[k].as_str()
            .map(str::to_owned)
            .ok_or(format!("{MARKER} has no {k}"))
    };
    Ok((field("agent")?, field("base")?))
}

/// Recovers a crashed apply, if one left its journal (every verb does this first).
fn recover_first(role: &Role) -> Res<String> {
    if !super::journal_present(&role.life) {
        return Ok(String::new());
    }
    let lock = super::lock(&role.life, super::LOCK_WAIT)?;
    Ok(match super::recover(role, &lock)? {
        super::Recovered::Forward(c) => format!(
            "finished an edit that had stopped half way ({})\n",
            short(&c)
        ),
        super::Recovered::Back(c) => format!(
            "rolled back an edit that had stopped half way ({}): a file it changed had been edited since, and that edit was kept\n",
            short(&c)
        ),
        super::Recovered::Finished(c) => format!("finished the files of edit {}\n", short(&c)),
        super::Recovered::Left(_) | super::Recovered::Nothing => String::new(),
    })
}

fn short(commit: &str) -> &str {
    &commit[..commit.len().min(10)]
}

fn begin(ctx: &Ctx, env: &Env, rest: &[&str]) -> Res<String> {
    let a = parse(rest, &["agent"], &[])?;
    let Target { agent, by } = agent_of(ctx, env, &a)?;
    let role = Role::open(ctx, &agent)?;
    let mut said = recover_first(&role)?;
    let base = role.head()?;
    let dir = copy_dir(ctx, &role, by.as_deref(), env);
    if dir.exists() {
        if !dir.join(MARKER).exists() {
            return Err(format!(
                "{} is in the way (not a kith self copy)",
                dir.display()
            ));
        }
        fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    role.checkout(&base, &dir)?;
    let marker = json!({"agent": agent, "base": base});
    fs::write(dir.join(MARKER), format!("{marker}\n")).map_err(|e| format!("{MARKER}: {e}"))?;
    said.push_str(&format!(
        "{}\nbase {base}\nEdit the files there, then: kith self apply --why \"what and why\"\n",
        dir.display()
    ));
    Ok(said)
}

fn message(
    role: &Role,
    why: &str,
    run: &str,
    class: Class,
    undoes: Option<&str>,
    by: Option<&str>,
) -> String {
    let first = why.lines().next().unwrap_or_default().trim();
    let by_line = by.map_or_else(String::new, |b| format!("Kith-Edited-By: {b}\n"));
    let who = by.map_or_else(String::new, |b| format!(" (edited by {b})"));
    let mut m = format!(
        "{}: {first}{who}\n\n{}\n\nKith-Self-Edit: {}\n{by_line}Kith-Run: {run}\nKith-Class: {}\n",
        role.agent,
        why.trim(),
        role.agent,
        class.word()
    );
    if let Some(c) = undoes {
        m.push_str(&format!("Kith-Undo: {c}\n"));
    }
    m
}

fn apply(ctx: &Ctx, env: &Env, rest: &[&str]) -> Res<String> {
    let a = parse(rest, &["why", "from", "agent"], &[])?;
    let why = a.get("why").map(str::trim).filter(|w| !w.is_empty()).ok_or(
        "say what the edit does and why: --why \"...\" (it goes in the commit and the Feed post)",
    )?;
    let Target { agent, by } = agent_of(ctx, env, &a)?;
    let role = Role::open(ctx, &agent)?;
    let mut said = recover_first(&role)?;
    let dir = a
        .get("from")
        .map_or_else(|| copy_dir(ctx, &role, by.as_deref(), env), PathBuf::from);
    let (copy_agent, base) = read_marker(&dir)?;
    if copy_agent != agent {
        return Err(format!(
            "{} is a copy of {copy_agent}'s package, not {agent}'s",
            dir.display()
        ));
    }
    let changes = super::changes_in_copy(&role, &base, &dir)?;
    if changes.is_empty() {
        return Err(format!("the copy in {} changes nothing", dir.display()));
    }
    let (class, paths) = super::class_of_edit(&role, &changes)?;
    if class == Class::Reach {
        return Err(format!(
            "changing {} changes what {agent} can reach (settings, capabilities, MCP, services, dot files, agent.md's frontmatter or a --- line the launch could read as its end, links): kith self doesn't apply that. Ask the owner, or builder.",
            paths.join(", ")
        ));
    }
    let tree = role.tree_with(&base, &changes)?;
    let diff = role.diff(&base, &tree)?;
    let run = run_id(env);
    // an agent editing another's package (builder) has always written there with no ask: Code applies at once for it
    if class == Class::Code && by.is_none() {
        let text = card_text(
            &role,
            why,
            &base,
            &tree,
            &changes,
            &card_diff_file(&role, env),
        )?;
        card(env, &text)?;
    }
    let applied = super::apply(
        ctx,
        &role,
        &changes,
        &message(&role, why, &run, class, None, by.as_deref()),
    )?;
    let _ = fs::remove_dir_all(&dir);
    said.push_str(&report(
        ctx,
        env,
        &role,
        by.as_deref(),
        why,
        class,
        &changes,
        &applied,
        &diff,
        "Applied",
    ));
    sync_after(env, &role);
    Ok(said)
}

fn undo(ctx: &Ctx, env: &Env, rest: &[&str]) -> Res<String> {
    let a = parse(rest, &["why", "agent"], &[])?;
    let [commit] = a.words[..] else {
        return Err(format!("undo takes one commit\n{USAGE}"));
    };
    let Target { agent, by } = agent_of(ctx, env, &a)?;
    let role = Role::open(ctx, &agent)?;
    let mut said = recover_first(&role)?;
    let (full, changes) = super::changes_to_undo(&role, commit)?;
    let subject = git_subject(&role, &full);
    let why = a
        .get("why")
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .map_or_else(
            || format!("undo {}: {subject}", short(&full)),
            str::to_owned,
        );
    // the content it puts back was in the package already, approved when it was applied: no card again
    let (class, paths) = super::class_of_edit(&role, &changes)?;
    if class == Class::Reach {
        return Err(format!(
            "changing {} changes what {agent} can reach: kith self doesn't apply that",
            paths.join(", ")
        ));
    }
    let run = run_id(env);
    let parent = role.head()?;
    let tree = role.tree_with(&parent, &changes).unwrap_or_default();
    let diff = if tree.is_empty() {
        String::new()
    } else {
        role.diff(&parent, &tree).unwrap_or_default()
    };
    let applied = super::apply(
        ctx,
        &role,
        &changes,
        &message(&role, &why, &run, class, Some(&full), by.as_deref()),
    )
    .map_err(|e| format!("undo of {} refused: {e}", short(&full)))?;
    said.push_str(&report(
        ctx,
        env,
        &role,
        by.as_deref(),
        &why,
        class,
        &changes,
        &applied,
        &diff,
        "Undid",
    ));
    sync_after(env, &role);
    Ok(said)
}

fn git_subject(role: &Role, commit: &str) -> String {
    super::git_at(&role.top, None, &["log", "-1", "--format=%s", commit])
        .map(|s| s.trim().to_owned())
        .unwrap_or_default()
}

/// A Code card's text: every path with its class, then the code paths' diff, then the rest of the diff, cut to fit. A cut
/// says so, and the whole diff is written to `whole` for the owner to read.
pub(super) fn card_text(
    role: &Role,
    why: &str,
    base: &str,
    tree: &str,
    changes: &[Change],
    whole: &Path,
) -> Res<String> {
    let mut code = vec![];
    let mut other = vec![];
    for c in changes {
        match super::class_of(role, c)? {
            Class::Code | Class::Reach => code.push(c.path.as_str()),
            k => other.push((c.path.as_str(), k)),
        }
    }
    let rest: Vec<&str> = other.iter().map(|(p, _)| *p).collect();
    let fit = |d: &str, n: usize| {
        let mut cut = n.min(d.len());
        while !d.is_char_boundary(cut) {
            cut -= 1;
        }
        cut
    };
    let code_diff = role.diff_of(base, tree, Some(&code))?;
    let rest_diff = role.diff_of(base, tree, Some(&rest))?;
    let why_cut = fit(why, CARD_TEXT / 8);
    let mut text = format!(
        "{} wants to change its own code: {}{}\n\nCode: {}\n",
        role.agent,
        &why[..why_cut],
        if why_cut < why.len() { "…" } else { "" },
        listed(&code, CARD_TEXT / 4)
    );
    if !other.is_empty() {
        let words: Vec<String> = other
            .iter()
            .map(|(p, k)| format!("{p} ({})", k.word()))
            .collect();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        text.push_str(&format!("Also: {}\n", listed(&words, CARD_TEXT / 8)));
    }
    text.push('\n');
    let room = CARD_TEXT.saturating_sub(text.len() + 400);
    let left = |d: &str, n: usize| d.len().saturating_sub(n);
    let cut = fit(&code_diff, room);
    text.push_str(&code_diff[..cut]);
    let note = if cut < code_diff.len() {
        format!(
            "\n… the code diff is cut here: {} more bytes of it, and {} bytes of the other files' diff, are not shown.",
            left(&code_diff, cut),
            rest_diff.len()
        )
    } else {
        let n = fit(&rest_diff, room - cut);
        text.push_str(&rest_diff[..n]);
        if n < rest_diff.len() {
            format!(
                "\n… the whole code diff is above; {} more bytes of the other files' diff are not shown.",
                left(&rest_diff, n)
            )
        } else {
            String::new()
        }
    };
    if !note.is_empty() {
        text.push_str(&note);
        let full = format!("{code_diff}{rest_diff}");
        let wrote = whole
            .parent()
            .is_some_and(|d| fs::create_dir_all(d).is_ok())
            && fs::write(whole, full).is_ok();
        if wrote {
            text.push_str(&format!(" The whole diff: {}", whole.display()));
        }
    }
    Ok(text)
}

/// `paths` joined, the ones past `cap` bytes counted instead.
fn listed(paths: &[&str], cap: usize) -> String {
    let mut out = String::new();
    for (i, p) in paths.iter().enumerate() {
        if !out.is_empty() && out.len() + p.len() > cap {
            return format!("{out}, and {} more", paths.len() - i);
        }
        if !out.is_empty() {
            out.push_str(", ");
        }
        out.push_str(p);
    }
    out
}

/// A Code edit waits for the owner's yes on a card that shows the diff; anything but a yes leaves it unapplied.
fn card(env: &Env, text: &str) -> Res<()> {
    let mut body = Map::new();
    body.insert("tool".to_owned(), json!("kith self apply"));
    body.insert("input".to_owned(), json!({"command": text}));
    let reply = call_host_ask(env, "requestPermission", &body, CARD_WAIT).ok_or(
        "this edit changes code, which needs the owner's yes, and this run can't reach the Kith app: nothing was applied (the copy is kept)",
    )?;
    let yes = reply.get("ok") == Some(&Value::Bool(true))
        && reply.get("behavior").and_then(Value::as_str) == Some("allow");
    if yes {
        return Ok(());
    }
    let said = reply
        .get("message")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("It was not approved.");
    Err(format!(
        "the owner didn't approve this code change: {said} Nothing was applied (the copy is kept)."
    ))
}

/// What the run is told, after the Feed post (sent once the lock is released; a post that fails changes nothing).
#[allow(clippy::too_many_arguments)]
fn report(
    ctx: &Ctx,
    env: &Env,
    role: &Role,
    by: Option<&str>,
    why: &str,
    class: Class,
    changes: &[Change],
    applied: &Applied,
    diff: &str,
    did: &str,
) -> String {
    let c = short(&applied.commit);
    let posted = feed_post(ctx, env, role, by, why, class, changes, applied, diff);
    let mut out = format!(
        "{did} {} ({}) in {}'s package{} as {c}: {}\nUndo: kith self undo {c}{}\n",
        if changes.len() == 1 {
            changes[0].path.clone()
        } else {
            format!("{} files", changes.len())
        },
        class.word(),
        role.agent,
        by.map_or_else(String::new, |b| format!(" (by {b})")),
        why.lines().next().unwrap_or_default(),
        by.map_or_else(String::new, |_| format!(" --agent {}", role.agent)),
    );
    if !applied.note.is_empty() {
        out.push_str(&format!("{}\n", applied.note));
    }
    if sync::open_card(&role.life).is_some() {
        out.push_str(&format!("{PAUSED}\n"));
    }
    out.push_str(&posted);
    out
}

/// An apply made while sync is paused stays on this Mac; its report and Feed post say so.
const PAUSED: &str = "on this Mac until the sync card is answered";

/// After an apply, a sync of the role in the background (best effort, its own lock: the apply is done and never waits
/// for it). Only for a role sync keeps in step; the tick catches up whatever this misses.
fn sync_after(env: &Env, role: &Role) {
    if !sync::is_shared(role) {
        return;
    }
    let Some(bin) = env
        .get("KITH_BIN")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| std::env::current_exe().ok())
    else {
        return;
    };
    let mut c = std::process::Command::new(bin);
    c.args(["kernel", "self", "sync", "--agent", &role.agent])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut c, 0);
    let _ = c.spawn();
}

/// `kith self sync`: for one agent, or every installed one (`--all`, the host's tick: a busy role is left for the next
/// tick). `--commit-dirty` first commits what the folder holds that HEAD doesn't, when it passes the checks (`kith-pkg
/// commit|push|update`); `--no-sync` stops there. `--from REMOTE` other than a marked origin only fast-forwards from it.
/// `--resume` fails while a sync card is still open.
fn sync_verb(ctx: &Ctx, env: &Env, rest: &[&str]) -> Out {
    let a = match parse(
        rest,
        &["agent", "message", "from"],
        &["all", "commit-dirty", "no-sync", "resume", "json"],
    ) {
        Ok(a) => a,
        Err(why) => {
            return Out {
                stderr: format!("kith self: {why}\n"),
                code: 1,
                ..Out::default()
            };
        }
    };
    let all = a.on("all");
    let agents: Vec<String> = match sync_agents(ctx, env, &a) {
        Ok(agents) => agents,
        Err(why) => {
            return Out {
                stderr: format!("kith self: {why}\n"),
                code: 1,
                ..Out::default()
            };
        }
    };
    let mut rows = vec![];
    let mut failed = false;
    for agent in &agents {
        let row = sync_one(ctx, &a, agent, all);
        failed |= row["error"].is_string() && !all;
        if a.on("resume") && row["card"].is_object() {
            failed = true;
        }
        rows.push(row);
    }
    let stdout = if a.on("json") {
        format!("{}\n", json!({"ok": !failed, "agents": rows}))
    } else {
        rows.iter()
            .filter_map(|r| r["text"].as_str())
            .fold(String::new(), |out, t| out + t + "\n")
    };
    Out {
        stdout,
        code: i32::from(failed),
        ..Out::default()
    }
}

/// The agents a sync names. A run (`KITH_AGENT`) syncs only its own role, as every other verb does, or, for an agent
/// whose committed capabilities.yaml declares `edits_agents` (builder, the same rule as `--agent` on apply), the one it
/// names; the host's tick and `kith-pkg` (the package tool, which runs this without `KITH_AGENT`) and a terminal name
/// any, or `--all`.
fn sync_agents(ctx: &Ctx, env: &Env, a: &Args) -> Res<Vec<String>> {
    let named = a.get("agent");
    if let Some(own) = env.get("KITH_AGENT") {
        let may_name =
            named.is_none_or(|n| n == own || Role::open(ctx, own).is_ok_and(|r| r.edits_agents()));
        if a.on("all") || !may_name {
            return Err(format!(
                "{own}'s run syncs only {own}'s own role, not {}",
                if a.on("all") {
                    "all of them"
                } else {
                    named.unwrap_or_default()
                }
            ));
        }
        return Ok(vec![named.unwrap_or(own).to_owned()]);
    }
    match (a.on("all"), named) {
        (true, _) => Ok(crate::pkg::installed(ctx).into_keys().collect()),
        (false, Some(one)) => Ok(vec![one.to_owned()]),
        (false, None) => Err(format!("which agent? give --agent NAME or --all\n{USAGE}")),
    }
}

/// One agent's row: `agent`, `outcome`, `text`, and `committed`, `head`, `card` or `error` when there are.
fn sync_one(ctx: &Ctx, a: &Args, agent: &str, tick: bool) -> Value {
    let mut row = json!({"agent": agent});
    let fail = |mut row: Value, why: String| {
        row["outcome"] = json!("error");
        row["text"] = json!(format!("{agent}: {why}"));
        row["error"] = json!(why);
        row
    };
    let role = match Role::open(ctx, agent) {
        Ok(r) => r,
        Err(why) if tick => {
            row["outcome"] = json!("notShared");
            row["text"] = json!(format!("{agent}: not synced ({why})"));
            return row;
        }
        Err(why) => return fail(row, why),
    };
    let lock = if tick {
        let Some(l) = super::try_lock(&role.life) else {
            row["outcome"] = json!("busy");
            row["text"] = json!(format!("{agent}: busy, the next tick syncs it"));
            return row;
        };
        l
    } else {
        match super::lock(&role.life, super::LOCK_WAIT) {
            Ok(l) => l,
            Err(why) => return fail(row, why),
        }
    };
    let mut said = vec![];
    if a.on("commit-dirty") {
        let message = a
            .get("message")
            .map_or_else(|| format!("{agent}: edits"), str::to_owned);
        match sync::commit_dirty_locked(ctx, &role, &lock, &message) {
            Ok(Ok(done)) => {
                row["committed"] = json!(done);
                if done {
                    said.push(format!("{agent}: committed"));
                }
            }
            Ok(Err(why)) => {
                row["committed"] = json!(false);
                row["notCommitted"] = json!(why);
                said.push(format!("{agent}: {why}"));
            }
            Err(why) => return fail(row, why),
        }
    }
    if a.on("no-sync") {
        row["outcome"] = json!("committed");
        row["text"] = json!(said.join("\n"));
        return row;
    }
    let done = match a.get("from") {
        Some(remote) if remote != "origin" || !sync::is_shared(&role) => {
            sync::pull_locked(ctx, &role, &lock, remote)
        }
        _ => sync::sync_locked(ctx, &role, &lock),
    };
    drop(lock);
    let done = match done {
        Ok(d) => d,
        Err(why) => return fail(row, why),
    };
    said.push(done.text(agent));
    row["outcome"] = json!(done.outcome());
    row["text"] = json!(said.join("\n"));
    if let Some(card) = done.card() {
        row["card"] = serde_json::to_value(card).unwrap_or(Value::Null);
    }
    if let Synced::Rejected { why, .. } | Synced::Unreachable(why) | Synced::Held(why) = &done {
        row["why"] = json!(why);
    }
    row["head"] = json!(role.head().ok());
    row
}

/// Where an edit's diff is written for its Feed post: the host copies a post's file only from the posting agent's own
/// folder, so an agent editing another's package (`by`) keeps it under its own, named for the target.
fn feed_diff_file(ctx: &Ctx, role: &Role, by: Option<&str>, commit: &str) -> PathBuf {
    let (life, name) = match by {
        None => (role.life.clone(), format!("{commit}.diff")),
        Some(by) => (
            crate::pkg::life(ctx, by),
            format!("{}-{commit}.diff", role.agent),
        ),
    };
    life.join("files").join("self-edits").join(name)
}

/// The kernel's Feed post for an applied edit: the why, the diff as its file, and the Undo.
#[allow(clippy::too_many_arguments)]
fn feed_post(
    ctx: &Ctx,
    env: &Env,
    role: &Role,
    by: Option<&str>,
    why: &str,
    class: Class,
    changes: &[Change],
    applied: &Applied,
    diff: &str,
) -> String {
    if env.get("KITH_ASK_TOKEN").is_none() {
        return String::new();
    }
    let c = short(&applied.commit);
    let file = feed_diff_file(ctx, role, by, c);
    let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
    let wrote = fs::create_dir_all(&dir)
        .and_then(|()| fs::write(&file, diff))
        .is_ok();
    let title = match (by, class) {
        (Some(by), Class::Learned) => format!("{by} added to what {} learned", role.agent),
        (Some(by), Class::Instructions) => format!("{by} changed {}'s instructions", role.agent),
        (Some(by), Class::Code | Class::Reach) => format!("{by} changed {}'s code", role.agent),
        (None, Class::Learned) => format!("{} learned something", role.agent),
        (None, Class::Instructions) => format!("{} changed its instructions", role.agent),
        (None, Class::Code | Class::Reach) => format!("{} changed its code", role.agent),
    };
    let paths: Vec<&str> = changes.iter().map(|c| c.path.as_str()).collect();
    let mut body = Map::new();
    body.insert("kind".to_owned(), json!("self-edit"));
    body.insert("title".to_owned(), json!(title));
    let paused = if sync::open_card(&role.life).is_some() {
        format!(" · {PAUSED}")
    } else {
        String::new()
    };
    body.insert(
        "line".to_owned(),
        json!(format!(
            "{} · Undo: kith self undo {c}{}{paused}",
            why.lines().next().unwrap_or_default().trim(),
            by.map_or_else(String::new, |_| format!(" --agent {}", role.agent)),
        )),
    );
    body.insert(
        "fold".to_owned(),
        json!(format!("{} · commit {c}", paths.join(", "))),
    );
    if wrote {
        body.insert("file".to_owned(), json!(file.to_string_lossy()));
    }
    match call_host_ask(env, "feedPost", &body, FEED_WAIT) {
        Some(r) if r.get("ok") == Some(&Value::Bool(true)) => String::new(),
        Some(r) => format!(
            "(no Feed post: {})\n",
            ["error", "message"]
                .iter()
                .find_map(|k| r.get(*k).and_then(Value::as_str))
                .unwrap_or("the Feed said no")
        ),
        None => "(no Feed post: the Kith app didn't answer)\n".to_owned(),
    }
}
