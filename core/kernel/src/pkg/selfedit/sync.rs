//! Sync across Macs (design "Across Macs"; `SelfEdit.tla` `SyncFetch`, `SyncDecide`, `Rebase`, `SyncPush`): fetch, decide, push,
//! all under the role's lock, for a role that is its own repo with an `origin`.
//!
//! - HEAD == origin: nothing. HEAD ahead: push.
//! - HEAD behind: fast-forward only when the working tree and the index hold HEAD's content on every path origin changed
//!   (else wait for the next tick), and origin's version passes `problems()`.
//! - Diverged: replay this Mac's local-only commits one by one onto origin, `problems()` on each replay. A path changed
//!   here and on origin, a merge here, a replay that fails its checks, or uncommitted changes on a path the replay
//!   changes open a card instead: local commits stay, nothing is pushed, and sync pauses for the role on this Mac.
//! - The card is about the role, not a list: answering it lets the next sync decide on every local-only commit the Mac
//!   holds then, edits applied while it was open included.
//! - Push: the decided commit onto the branch, fast-forward only, never forced. Refused (origin moved): the next sync
//!   fetches and decides again.
//!
//! A fast-forward and a replay move the role as an apply does ([`super::land`]): journal, files (each compared first),
//! branch (compare-and-swap), index; a crash is recovered by the next lock holder.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{
    Author, Change, GIT_LIMIT, Lock, REPLAYED, Res, Role, commit_tree, git_at, git_cmd, land,
    recover,
};
use crate::pkg::git::run;
use crate::pkg::{Ctx, EDITING_MAX_AGE};

const CARD: &str = ".self.sync-card";
/// The remote sync keeps in step with.
const ORIGIN: &str = "origin";
/// The git config key that marks a role this install backs up and syncs (`kith.sync=origin`).
const MARK: &str = "kith.sync";
/// How long one fetch or push may take before it is killed (an apply waits at most `LOCK_WAIT` for the lock).
const NET_LIMIT: std::time::Duration = std::time::Duration::from_secs(40);

/// A sync that could not land this Mac's commits on origin, waiting for the owner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    /// Unix seconds.
    pub opened: u64,
    /// In words, for the owner.
    pub why: String,
    /// The paths it is about.
    pub paths: Vec<String>,
    /// The local-only commits when it opened (the answer covers the ones there are then).
    pub local: Vec<String>,
    /// Origin's commit when it opened.
    pub origin: String,
}

/// What one sync did.
#[derive(Debug, PartialEq, Eq)]
pub enum Synced {
    /// Not a role with an origin of its own: nothing to sync.
    NotShared(String),
    /// A sync card is open: sync waits for its answer.
    Paused(Card),
    /// Origin couldn't be fetched (offline, refused): the next sync tries again.
    Unreachable(String),
    /// HEAD is origin.
    Same,
    /// Origin had more: the role moved to it.
    Forwarded(String),
    /// Origin had more, but not this time: why.
    Held(String),
    /// HEAD (after `replayed` commits were put on origin's) is on origin now.
    Pushed { head: String, replayed: usize },
    /// The push was refused (origin moved meanwhile): the next sync decides again.
    Rejected {
        head: String,
        replayed: usize,
        why: String,
    },
    /// Diverged and refused: a card is open now.
    Carded(Card),
}

impl Synced {
    /// One word for scripts.
    pub fn outcome(&self) -> &'static str {
        match self {
            Synced::NotShared(_) => "notShared",
            Synced::Paused(_) => "paused",
            Synced::Unreachable(_) => "unreachable",
            Synced::Same => "same",
            Synced::Forwarded(_) => "forwarded",
            Synced::Held(_) => "held",
            Synced::Pushed { .. } => "pushed",
            Synced::Rejected { .. } => "rejected",
            Synced::Carded(_) => "carded",
        }
    }

    /// The card that pauses sync, if one is open.
    pub fn card(&self) -> Option<&Card> {
        match self {
            Synced::Paused(c) | Synced::Carded(c) => Some(c),
            _ => None,
        }
    }

    /// What happened, in words.
    pub fn text(&self, agent: &str) -> String {
        let short = |c: &str| c[..c.len().min(10)].to_owned();
        match self {
            Synced::NotShared(why) => format!("{agent}: not synced ({why})"),
            Synced::Paused(c) => format!(
                "{agent}: sync paused on this Mac until the sync card is answered: {} (merge by hand so the role holds origin, then run `kith self sync --agent {agent}`)",
                c.why
            ),
            Synced::Unreachable(why) => {
                format!("{agent}: origin unreachable, next tick tries again ({why})")
            }
            Synced::Same => format!("{agent}: in step with origin"),
            Synced::Forwarded(c) => format!("{agent}: moved to origin's {}", short(c)),
            Synced::Held(why) => format!("{agent}: not moved this time: {why}"),
            Synced::Pushed { head, replayed: 0 } => format!("{agent}: pushed {}", short(head)),
            Synced::Pushed { head, replayed } => {
                format!(
                    "{agent}: put {replayed} commit(s) of this Mac on origin's and pushed {}",
                    short(head)
                )
            }
            Synced::Rejected { why, .. } => {
                format!("{agent}: push refused, next tick decides again ({why})")
            }
            Synced::Carded(c) => format!(
                "{agent}: sync card opened, sync paused on this Mac: {} (merge by hand so the role holds origin, then run `kith self sync --agent {agent}`)",
                c.why
            ),
        }
    }
}

fn card_path(role: &Role) -> std::path::PathBuf {
    role.life.join(CARD)
}

/// The open sync card of an agent's role on this Mac, if any.
pub fn open_card(life: &Path) -> Option<Card> {
    let text = fs::read_to_string(life.join(CARD)).ok()?;
    // a card that can't be read is still a card: sync stays paused until it is answered
    Some(serde_json::from_str(&text).unwrap_or_else(|_| Card {
        opened: 0,
        why: "a sync card is open".to_owned(),
        paths: vec![],
        local: vec![],
        origin: String::new(),
    }))
}

/// Closes the card (by the lock holder, once the role holds origin and passes the checks).
fn drop_card(role: &Role) -> Res<()> {
    match fs::remove_file(card_path(role)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("{}: {e}", card_path(role).display()))
        }
        _ => Ok(()),
    }
}

fn open(
    role: &Role,
    why: String,
    paths: Vec<String>,
    local: Vec<String>,
    origin: &str,
) -> Res<Card> {
    let card = Card {
        opened: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
        why,
        paths,
        local,
        origin: origin.to_owned(),
    };
    let text = serde_json::to_string(&card).map_err(|e| e.to_string())?;
    fs::write(card_path(role), text).map_err(|e| format!("{}: {e}", card_path(role).display()))?;
    Ok(card)
}

/// `git args`'s exit code and output.
fn git_code(role: &Role, args: &[&str]) -> Res<(i32, String, String)> {
    let mut c = git_cmd(&role.top, None);
    c.args(args);
    let ran = run(c, GIT_LIMIT).map_err(|e| format!("git {}: {e}", args.join(" ")))?;
    Ok((ran.code, ran.stdout, ran.stderr))
}

/// A git call that talks to a remote: never prompts (no terminal, ssh in batch mode), gives up on a dead connection, and
/// is killed at [`NET_LIMIT`], so a hung remote can't hold the role's lock.
fn git_net(role: &Role, args: &[&str]) -> Res<(i32, String, String)> {
    let mut c = git_cmd(&role.top, None);
    c.args(["-c", "http.lowSpeedLimit=1000", "-c", "http.lowSpeedTime=30"])
        .args(args)
        .env(
            "GIT_SSH_COMMAND",
            "ssh -o BatchMode=yes -o ConnectTimeout=20 -o ServerAliveInterval=15 -o ServerAliveCountMax=2",
        )
        .env("GCM_INTERACTIVE", "never")
        // git's messages are matched in English
        .env("LC_ALL", "C")
        .stdin(std::process::Stdio::null());
    let ran = run(c, NET_LIMIT).map_err(|e| format!("git {}: {e}", args.join(" ")))?;
    Ok((ran.code, ran.stdout, ran.stderr))
}

/// Whether `a` is `b` or one of its ancestors.
fn is_ancestor(role: &Role, a: &str, b: &str) -> Res<bool> {
    match git_code(role, &["merge-base", "--is-ancestor", a, b])? {
        (0, ..) => Ok(true),
        (1, ..) => Ok(false),
        (_, _, err) => Err(format!("git merge-base: {}", err.trim())),
    }
}

/// The paths that differ between two commits.
fn changed(role: &Role, a: &str, b: &str) -> Res<Vec<String>> {
    let out = git_at(
        &role.top,
        None,
        &["diff", "--name-only", "-z", "--no-renames", a, b],
    )?;
    Ok(out
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect())
}

/// The changes that take the role from `a` to `b` on `paths`.
fn changes_between(role: &Role, a: &str, b: &str, paths: &[String]) -> Res<Vec<Change>> {
    let p: Vec<&str> = paths.iter().map(String::as_str).collect();
    let from = role.states_at(a, &p)?;
    let to = role.states_at(b, &p)?;
    Ok(paths
        .iter()
        .map(|path| Change {
            path: path.clone(),
            from: from.get(path).cloned().flatten(),
            to: to.get(path).cloned().flatten(),
        })
        .collect())
}

/// The paths among `changes` where the working tree or the index holds something other than `from` (Kai is mid-edit).
fn dirty(role: &Role, changes: &[Change]) -> Res<Vec<String>> {
    let paths: Vec<&str> = changes.iter().map(|c| c.path.as_str()).collect();
    let index = role.index_states(&paths)?;
    let mut out = vec![];
    for c in changes {
        if role.work_state(&c.path)? != c.from || index.get(&c.path) != Some(&c.from) {
            out.push(c.path.clone());
        }
    }
    Ok(out)
}

fn short_branch(role: &Role) -> String {
    role.branch
        .strip_prefix("refs/heads/")
        .unwrap_or(&role.branch)
        .to_owned()
}

/// The short name of the role's branch, when the role is its own repo, has an `origin` and is marked for sync
/// (`kith.sync=origin`: this install's own backup, never a market agent's upstream).
fn shared_branch(role: &Role) -> Result<String, String> {
    if !role.prefix.is_empty() {
        return Err(format!(
            "{}'s package is inside a bigger repo: that repo is backed up as a whole",
            role.agent
        ));
    }
    let remotes = git_at(&role.top, None, &["remote"]).unwrap_or_default();
    if !remotes.lines().any(|r| r.trim() == ORIGIN) {
        return Err(format!("{}'s role has no origin", role.agent));
    }
    let mark = git_code(role, &["config", "--get", MARK]).map_or(String::new(), |(_, out, _)| out);
    if mark.trim() != ORIGIN {
        return Err(format!(
            "{}'s origin isn't marked as this install's own (git config {MARK} {ORIGIN}; `kith-pkg share` sets it)",
            role.agent
        ));
    }
    Ok(short_branch(role))
}

/// Whether sync keeps this role in step with an origin (asks no remote).
pub fn is_shared(role: &Role) -> bool {
    shared_branch(role).is_ok()
}

/// A `--from` is a remote the role already has (`git remote`): never a URL, a path or an option git would read as one.
pub fn check_remote(role: &Role, remote: &str) -> Res<()> {
    let known = git_at(&role.top, None, &["remote"]).unwrap_or_default();
    if remote.starts_with('-') || !known.lines().any(|r| r.trim() == remote) {
        return Err(format!(
            "--from takes the name of a remote of {}'s role ({}), not {remote:?}",
            role.agent,
            known.split_whitespace().collect::<Vec<_>>().join(", ")
        ));
    }
    Ok(())
}

/// Fetches the branch from `remote`: its commit, or `None` when the remote has no such branch yet. The tracking ref
/// only ever moves forward (no `+`): a remote whose history was rewritten is an error, settled by hand.
fn fetch(role: &Role, remote: &str, branch: &str) -> Res<Option<String>> {
    let tracking = format!("refs/remotes/{remote}/{branch}");
    let spec = format!("refs/heads/{branch}:{tracking}");
    let (code, _, err) = git_net(
        role,
        &[
            "fetch",
            "-q",
            "--no-tags",
            "--no-write-fetch-head",
            "--",
            remote,
            &spec,
        ],
    )?;
    if code != 0 {
        if err.contains("couldn't find remote ref") {
            return Ok(None);
        }
        return Err(err.trim().to_owned());
    }
    Ok(Some(
        git_at(&role.top, None, &["rev-parse", "--verify", "-q", &tracking])?
            .trim()
            .to_owned(),
    ))
}

/// Pushes `commit` onto origin's branch, fast-forward only (no `+`, no force of any kind).
fn push(role: &Role, branch: &str, commit: &str) -> Res<Result<(), String>> {
    let spec = format!("{commit}:refs/heads/{branch}");
    let (code, _, err) = git_net(role, &["push", "-q", "--no-verify", "--", ORIGIN, &spec])?;
    Ok(if code == 0 {
        Ok(())
    } else {
        Err(err.trim().to_owned())
    })
}

fn pushed(role: &Role, branch: &str, head: &str, replayed: usize) -> Res<Synced> {
    Ok(match push(role, branch, head)? {
        Ok(()) => Synced::Pushed {
            head: head.to_owned(),
            replayed,
        },
        Err(why) => Synced::Rejected {
            head: head.to_owned(),
            replayed,
            why,
        },
    })
}

/// One sync of `role`, by the holder of its lock.
pub fn sync_locked(ctx: &Ctx, role: &Role, lock: &Lock) -> Res<Synced> {
    let branch = match shared_branch(role) {
        Ok(b) => b,
        Err(why) => return Ok(Synced::NotShared(why)),
    };
    recover(role, lock)?;
    let fetched = fetch(role, ORIGIN, &branch);
    let head = role.head()?;
    if let Some(card) = open_card(&role.life) {
        // answered when the role holds origin and passes the checks (Kai merged by hand); never cleared blindly
        let Ok(origin) = &fetched else {
            return Ok(Synced::Paused(card));
        };
        let holds = match origin {
            Some(o) => is_ancestor(role, o, &head)?,
            None => true,
        };
        if !holds || !role.problems_with(ctx, &head, &[])?.is_empty() {
            return Ok(Synced::Paused(card));
        }
        drop_card(role)?;
    }
    let origin = match fetched {
        Ok(o) => o,
        Err(why) => return Ok(Synced::Unreachable(why)),
    };
    let Some(origin) = origin else {
        return pushed(role, &branch, &head, 0);
    };
    if head == origin {
        return Ok(Synced::Same);
    }
    if is_ancestor(role, &origin, &head)? {
        return pushed(role, &branch, &head, 0);
    }
    if is_ancestor(role, &head, &origin)? {
        return forward(ctx, role, &head, &origin);
    }
    replay(ctx, role, &branch, &head, &origin)
}

/// A by-hand update from a remote this install doesn't own (`upstream`, a market agent's author): fast-forward only,
/// with the same checks as sync's; never a push, never a replay.
pub fn pull_locked(ctx: &Ctx, role: &Role, lock: &Lock, remote: &str) -> Res<Synced> {
    check_remote(role, remote)?;
    recover(role, lock)?;
    let branch = short_branch(role);
    let theirs = match fetch(role, remote, &branch) {
        Ok(Some(o)) => o,
        Ok(None) => {
            return Ok(Synced::Unreachable(format!(
                "{remote} has no branch {branch}"
            )));
        }
        Err(why) => return Ok(Synced::Unreachable(why)),
    };
    let head = role.head()?;
    if head == theirs || is_ancestor(role, &theirs, &head)? {
        return Ok(Synced::Same);
    }
    if is_ancestor(role, &head, &theirs)? {
        return forward(ctx, role, &head, &theirs);
    }
    Ok(Synced::Held(format!(
        "this Mac's {} and {remote}'s differ: merge by hand in {}",
        role.agent,
        role.top.display()
    )))
}

/// Commits what the role's folder holds that HEAD doesn't (Kai's edits by hand, the backup's job), when the package
/// passes the checks (I6), under the lock so no apply is half way. `Ok(committed)`, or `Err(why)` when not now.
pub fn commit_dirty_locked(
    ctx: &Ctx,
    role: &Role,
    lock: &Lock,
    message: &str,
) -> Res<Result<bool, String>> {
    recover(role, lock)?;
    let editing = role.home.join(".editing");
    let fresh = fs::metadata(&editing)
        .and_then(|m| m.modified())
        .is_ok_and(|t| {
            t.elapsed()
                .is_ok_and(|age| age.as_secs_f64() < EDITING_MAX_AGE)
        });
    if fresh {
        return Ok(Err("being edited (.editing): not committed".to_owned()));
    }
    let bad = crate::pkg::problems::problems(ctx, &role.home).unwrap_or_else(|e| vec![e.msg]);
    if !bad.is_empty() {
        return Ok(Err(format!(
            "the edits fail the package checks, so they were not committed: {}",
            bad.join("; ")
        )));
    }
    Ok(Ok(crate::pkg::git::commit(ctx, &role.home, message)))
}

/// HEAD is behind origin: move to it if Kai isn't mid-edit on what it changes and it passes the checks.
fn forward(ctx: &Ctx, role: &Role, head: &str, origin: &str) -> Res<Synced> {
    let paths = changed(role, head, origin)?;
    let changes = changes_between(role, head, origin, &paths)?;
    let busy = dirty(role, &changes)?;
    if !busy.is_empty() {
        return Ok(Synced::Held(format!(
            "uncommitted changes on {}, which origin changed: the role stays where it is until they are committed",
            busy.join(", ")
        )));
    }
    let bad = role.problems_with(ctx, origin, &[])?;
    if !bad.is_empty() {
        return Ok(Synced::Held(format!(
            "origin's version fails the package checks ({}): the last good version stays",
            bad.join("; ")
        )));
    }
    match land(role, head, origin, &changes, "fast-forward to origin") {
        Ok(_) => Ok(Synced::Forwarded(origin.to_owned())),
        Err(why) => Ok(Synced::Held(why)),
    }
}

/// The commits of `range`, oldest first, each with its parents.
fn commits_of(role: &Role, range: &str) -> Res<Vec<Vec<String>>> {
    let out = git_at(
        &role.top,
        None,
        &["rev-list", "--reverse", "--topo-order", "--parents", range],
    )?;
    Ok(out
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.split_whitespace().map(str::to_owned).collect())
        .collect())
}

/// Every path any commit of `base..tip` changed (a merge counts against each parent).
fn touched(role: &Role, base: &str, tip: &str) -> Res<BTreeSet<String>> {
    let range = format!("{base}..{tip}");
    let out = git_at(
        &role.top,
        None,
        &[
            "log",
            "-m",
            "--no-renames",
            "--name-only",
            "-z",
            "--format=",
            &range,
        ],
    )?;
    Ok(out
        .split(['\0', '\n'])
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect())
}

fn author_of(role: &Role, commit: &str) -> Res<(Author, String)> {
    let out = git_at(
        &role.top,
        None,
        &[
            "log",
            "-1",
            "--date=raw",
            "--format=%an%x00%ae%x00%ad%x00%B",
            commit,
        ],
    )?;
    let mut f = out.splitn(4, '\0');
    let mut next = || f.next().unwrap_or_default().to_owned();
    let author = Author {
        name: next(),
        email: next(),
        date: next(),
    };
    Ok((author, next()))
}

/// `message` with a trailer naming the commit it was replayed from: the id the Feed post and the run told the owner to
/// undo by (a replay makes new commits; `kith self undo` finds this one by the trailer). Trailers from an earlier replay stay.
fn replayed_from(message: &str, old: &str) -> String {
    let body = message.trim_end();
    let in_trailers = body.rsplit_once("\n\n").is_some_and(|(_, last)| {
        last.lines().all(|l| {
            l.split_once(": ").is_some_and(|(k, _)| {
                !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        })
    });
    let gap = if in_trailers { "\n" } else { "\n\n" };
    format!("{body}{gap}{REPLAYED}: {old}\n")
}

/// HEAD and origin diverged: replay this Mac's commits onto origin, or open the card.
fn replay(ctx: &Ctx, role: &Role, branch: &str, head: &str, origin: &str) -> Res<Synced> {
    let base = git_at(&role.top, None, &["merge-base", head, origin])?
        .trim()
        .to_owned();
    let local = commits_of(role, &format!("{base}..{head}"))?;
    let ids: Vec<String> = local.iter().filter_map(|c| c.first().cloned()).collect();
    let card = |why: String, paths: Vec<String>| -> Res<Synced> {
        Ok(Synced::Carded(open(role, why, paths, ids.clone(), origin)?))
    };
    if let Some(m) = local.iter().find(|c| c.len() != 2) {
        return card(
            format!(
                "this Mac's history of {} has a merge ({}): settle it by hand",
                role.agent,
                &m[0][..m[0].len().min(10)]
            ),
            vec![],
        );
    }
    let theirs = touched(role, &base, origin)?;
    let mine = touched(role, &base, head)?;
    let both: Vec<String> = mine.intersection(&theirs).cloned().collect();
    if !both.is_empty() {
        return card(
            format!(
                "{} changed on this Mac and on another one: {}",
                role.agent,
                both.join(", ")
            ),
            both,
        );
    }
    // each local commit, one by one, onto origin; every one must pass the checks (I6)
    let mut prev = origin.to_owned();
    for c in &local {
        let (commit, parent) = (&c[0], &c[1]);
        let paths = changed(role, parent, commit)?;
        let p: Vec<&str> = paths.iter().map(String::as_str).collect();
        let at_prev = role.states_at(&prev, &p)?;
        let at_commit = role.states_at(commit, &p)?;
        let changes: Vec<Change> = paths
            .iter()
            .map(|path| Change {
                path: path.clone(),
                from: at_prev.get(path).cloned().flatten(),
                to: at_commit.get(path).cloned().flatten(),
            })
            .collect();
        let bad = role.problems_with(ctx, &prev, &changes)?;
        if !bad.is_empty() {
            return card(
                format!(
                    "{}'s commit {} fails the package checks on top of origin's: {}",
                    role.agent,
                    &commit[..commit.len().min(10)],
                    bad.join("; ")
                ),
                paths,
            );
        }
        let tree = role.tree_with(&prev, &changes)?;
        let (author, message) = author_of(role, commit)?;
        let message = replayed_from(&message, commit);
        prev = commit_tree(role, &tree, &prev, &message, Some(&author))?;
    }
    let paths = changed(role, head, &prev)?;
    let changes = changes_between(role, head, &prev, &paths)?;
    let busy = dirty(role, &changes)?;
    if !busy.is_empty() {
        return card(
            format!(
                "uncommitted changes on {}, which origin changed while this Mac had its own commits",
                busy.join(", ")
            ),
            busy,
        );
    }
    if let Err(why) = land(role, head, &prev, &changes, "replay onto origin") {
        return Ok(Synced::Held(why));
    }
    pushed(role, branch, &prev, local.len())
}
