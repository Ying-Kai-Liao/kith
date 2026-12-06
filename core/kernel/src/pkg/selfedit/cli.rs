//! `kith self <verb>`: the agent's side of self-edit.
//!
//! ```text
//! kith self begin [--agent NAME]                    a copy of the role's HEAD to edit (prints its folder and the commit)
//! kith self apply --why "..." [--from DIR]          applies what the copy changed (Instructions and learned at once, Code on
//!                                                   the owner's yes, Reach refused)
//! kith self undo <commit> [--why "..."]             puts back what one applied edit changed (refused if those paths changed since)
//! ```
//!
//! Only the owner's runs (and the owner's terminal) may: a person's run, or any run inside a guest's sandbox, is refused.
//! The agent is the run's own (`KITH_AGENT`); `--agent` names it from a terminal that is no agent's run.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Map, Value, json};

use super::{Applied, Change, Class, MARKER, Res, Role};
use crate::permit::{Env, call_host_ask};
use crate::pkg::Ctx;
use crate::pkg::cli::Out;

const USAGE: &str = "usage: kith self begin [--agent NAME]
       kith self apply --why \"what and why\" [--from DIR] [--agent NAME]
       kith self undo <commit> [--why \"...\"] [--agent NAME]";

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

/// `--flag VALUE` pairs and the bare words.
struct Args<'a> {
    flags: Vec<(&'a str, &'a str)>,
    words: Vec<&'a str>,
}

fn parse<'a>(rest: &[&'a str], known: &[&str]) -> Res<Args<'a>> {
    let mut out = Args {
        flags: vec![],
        words: vec![],
    };
    let mut it = rest.iter();
    while let Some(&a) = it.next() {
        if let Some(name) = a.strip_prefix("--") {
            let (name, value) = match name.split_once('=') {
                Some((n, v)) => (n, Some(v)),
                None => (name, None),
            };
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
}

/// The agent the verb works on: the run's own. A terminal that is no agent's run names one with `--agent`; a run naming
/// another agent is refused (`edits_agents` comes later).
fn agent_of(env: &Env, a: &Args) -> Res<String> {
    let own = env.get("KITH_AGENT");
    match (own, a.get("agent")) {
        (Some(own), Some(named)) if named != own => Err(format!(
            "{own}'s run changes only {own}'s own package, not {named}'s"
        )),
        (Some(own), _) => Ok(own.to_owned()),
        // a run with no KITH_AGENT is still a run: naming any agent waits for edits_agents
        (None, Some(_))
            if ["KITH_ASK_TOKEN", "KITH_ASK_ID"]
                .iter()
                .any(|k| env.get(k).is_some()) =>
        {
            Err("this run has no agent of its own, so it can't name one with --agent".to_owned())
        }
        (None, Some(named)) => Ok(named.to_owned()),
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

/// Where this run's copy of the role lives: under the agent's own files (never in a repo, and a run may edit there).
fn copy_dir(role: &Role, env: &Env) -> PathBuf {
    role.life
        .join("files")
        .join(".self-edit")
        .join(run_slug(env))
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
    let a = parse(rest, &["agent"])?;
    let agent = agent_of(env, &a)?;
    let role = Role::open(ctx, &agent)?;
    let mut said = recover_first(&role)?;
    let base = role.head()?;
    let dir = copy_dir(&role, env);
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

fn message(role: &Role, why: &str, run: &str, class: Class, undoes: Option<&str>) -> String {
    let first = why.lines().next().unwrap_or_default().trim();
    let mut m = format!(
        "{}: {first}\n\n{}\n\nKith-Self-Edit: {}\nKith-Run: {run}\nKith-Class: {}\n",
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
    let a = parse(rest, &["why", "from", "agent"])?;
    let why = a.get("why").map(str::trim).filter(|w| !w.is_empty()).ok_or(
        "say what the edit does and why: --why \"...\" (it goes in the commit and the Feed post)",
    )?;
    let agent = agent_of(env, &a)?;
    let role = Role::open(ctx, &agent)?;
    let mut said = recover_first(&role)?;
    let dir = a
        .get("from")
        .map_or_else(|| copy_dir(&role, env), PathBuf::from);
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
    if class == Class::Code {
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
        &message(&role, why, &run, class, None),
    )?;
    let _ = fs::remove_dir_all(&dir);
    said.push_str(&report(
        env, &role, why, class, &changes, &applied, &diff, "Applied",
    ));
    Ok(said)
}

fn undo(ctx: &Ctx, env: &Env, rest: &[&str]) -> Res<String> {
    let a = parse(rest, &["why", "agent"])?;
    let [commit] = a.words[..] else {
        return Err(format!("undo takes one commit\n{USAGE}"));
    };
    let agent = agent_of(env, &a)?;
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
        &message(&role, &why, &run, class, Some(&full)),
    )
    .map_err(|e| format!("undo of {} refused: {e}", short(&full)))?;
    said.push_str(&report(
        env, &role, &why, class, &changes, &applied, &diff, "Undid",
    ));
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
    env: &Env,
    role: &Role,
    why: &str,
    class: Class,
    changes: &[Change],
    applied: &Applied,
    diff: &str,
    did: &str,
) -> String {
    let c = short(&applied.commit);
    let posted = feed_post(env, role, why, class, changes, applied, diff);
    let mut out = format!(
        "{did} {} ({}) in {}'s package as {c}: {}\nUndo: kith self undo {c}\n",
        if changes.len() == 1 {
            changes[0].path.clone()
        } else {
            format!("{} files", changes.len())
        },
        class.word(),
        role.agent,
        why.lines().next().unwrap_or_default()
    );
    if !applied.note.is_empty() {
        out.push_str(&format!("{}\n", applied.note));
    }
    out.push_str(&posted);
    out
}

/// The kernel's Feed post for an applied edit: the why, the diff as its file, and the Undo.
fn feed_post(
    env: &Env,
    role: &Role,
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
    let dir = role.life.join("files").join("self-edits");
    let file = dir.join(format!("{c}.diff"));
    let wrote = fs::create_dir_all(&dir)
        .and_then(|()| fs::write(&file, diff))
        .is_ok();
    let title = match class {
        Class::Learned => format!("{} learned something", role.agent),
        Class::Instructions => format!("{} changed its instructions", role.agent),
        Class::Code | Class::Reach => format!("{} changed its code", role.agent),
    };
    let paths: Vec<&str> = changes.iter().map(|c| c.path.as_str()).collect();
    let mut body = Map::new();
    body.insert("kind".to_owned(), json!("self-edit"));
    body.insert("title".to_owned(), json!(title));
    body.insert(
        "line".to_owned(),
        json!(format!(
            "{} · Undo: kith self undo {c}",
            why.lines().next().unwrap_or_default().trim()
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
