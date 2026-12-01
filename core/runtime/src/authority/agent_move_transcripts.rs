//! The Claude transcripts of a renamed agent (design 2026-12-01-agent-rename, "Disk"). Claude keeps a session under
//! `<config dir>/projects/<slug(cwd)>/`, and the cwd of an agent's run is its home or a folder under it (a guest's is
//! `<home>/files/people/<id>`), so a new name is a new project folder and `--resume` of an old session finds nothing
//! there. The files are COPIED (never deleted: a later agent under the old name has the same project folder) into the new
//! slug, for every account's config dir:
//!
//! - every session `engine_sessions` holds for a conversation now keyed by the new name that still points under the old
//!   home; their rows get the new cwd and pointer afterwards;
//! - every other file in the old home's own project folder (and the guests' `files/people` ones) with a modified time up to
//!   the record's `at` (the sessions of a terminal the core never saw); a file written after it is the later agent's.
//!
//! A cwd is matched by PREFIX under the agent's home, in each spelling the agent has (`<agents>/<old>`, its real path when
//! the agents folder is a link, and the older `<state>/agents/<old>`), and the rest of the path is kept. A folder that is
//! only named like the agent (`~/Workspace/<old>`) is not the agent's and is never touched. Claude's cwd is the physical
//! path, so its slug is made from the real one.
//!
//! A file already there is left as it is, so a repeat copies nothing.

use std::path::{Path, PathBuf};

use rusqlite::params;

use super::agent_move::{Job, with};
use super::agent_move_files::copy_if_absent;
use crate::transcripts::{SessionPtr, slug};

/// The spellings of the agent's home, as (old, new) pairs: the agents folder as given and as it really is, and the older
/// layout under `<state>/agents`.
pub(super) fn bases(j: &Job<'_>) -> Vec<(PathBuf, PathBuf)> {
    let f = &j.mv.folders;
    let mut roots: Vec<PathBuf> = vec![f.agents.clone(), f.agents_real.clone()];
    if let Ok(real) = std::fs::canonicalize(&f.agents) {
        roots.push(real);
    }
    roots.push(f.state.join("agents"));
    roots.push(f.state_real.join("agents"));
    let mut out: Vec<(PathBuf, PathBuf)> = Vec::new();
    for r in roots {
        let pair = (r.join(&j.old), r.join(&j.new));
        if !out.contains(&pair) {
            out.push(pair);
        }
    }
    out
}

/// `cwd` under the old home, rebased under the new one; `None` for a folder that is not under it.
pub(super) fn rebase(cwd: &str, bases: &[(PathBuf, PathBuf)]) -> Option<String> {
    let p = Path::new(cwd);
    bases.iter().find_map(|(old, new)| {
        let rest = p.strip_prefix(old).ok()?;
        // `join` of nothing would leave a trailing separator, which Claude's slug keeps as a dash
        let to = if rest.as_os_str().is_empty() {
            new.clone()
        } else {
            new.join(rest)
        };
        Some(to.to_string_lossy().into_owned())
    })
}

/// The project folders (old slug, new slug) the agent's runs can have made: the homes' own, and the folders a guest's run
/// has under `files/people` (the slug is lossy, so a folder is not guessed from its prefix beyond that).
pub(super) fn homes_slugs(bases: &[(PathBuf, PathBuf)]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = bases
        .iter()
        .map(|(o, n)| (slug(&o.to_string_lossy()), slug(&n.to_string_lossy())))
        .collect();
    out.sort();
    out.dedup();
    out
}

pub(super) fn step(j: &Job<'_>) -> Result<Vec<String>, String> {
    let mut notes = Vec::new();
    let rows = with(j.door, |c| {
        let mut st = c.conn().prepare(
            "SELECT e.conversation, e.account, e.engine, e.pointer, e.cwd FROM engine_sessions e
             JOIN conversations v ON v.id = e.conversation WHERE v.agent = ?1",
        )?;
        let rows = st
            .query_map([&j.new], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })
    .map_err(|e| e.to_string())?;

    let bases = bases(j);
    let mut slugs = homes_slugs(&bases);
    let mut dirs: Vec<PathBuf> = j.mv.config_dirs.clone();
    // (conversation, account, old cwd, new cwd, new pointer)
    let mut rewrites: Vec<(String, String, String, String, String)> = Vec::new();

    for (conversation, account, engine, old_pointer, cwd) in &rows {
        let Some(new_cwd) = rebase(cwd, &bases) else {
            continue;
        };
        let new_slug = slug(&new_cwd);
        slugs.push((slug(cwd), new_slug.clone()));
        let mut pointer = old_pointer.clone();
        if engine == "claude"
            && let Some(p) = SessionPtr::from_text(old_pointer)
        {
            if !dirs.contains(&p.config_dir) {
                dirs.push(p.config_dir.clone());
            }
            let projects = p.config_dir.join("projects");
            let to = projects.join(&new_slug);
            copy_if_absent(
                &projects.join(&p.project).join(format!("{}.jsonl", p.sid)),
                &to.join(format!("{}.jsonl", p.sid)),
            )?;
            copy_if_absent(&projects.join(&p.project).join(&p.sid), &to.join(&p.sid))?;
            let moved = SessionPtr {
                project: new_slug,
                ..p
            };
            if !moved.jsonl().is_file() {
                notes.push(format!(
                    "note: the transcript of {conversation} ({account}) is not under {old_pointer} nor {}: its row is left as it is",
                    moved.text()
                ));
                continue;
            }
            pointer = moved.text();
        }
        rewrites.push((
            conversation.clone(),
            account.clone(),
            cwd.clone(),
            new_cwd,
            pointer,
        ));
    }

    // What no row names: the sessions of the old home that were there when the rename committed.
    slugs.sort();
    slugs.dedup();
    for dir in &dirs {
        for (from, to) in &slugs {
            copy_older(&dir.join("projects"), from, to, j.at)?;
        }
    }

    with(j.door, |c| {
        let tx = c.claim_tx()?;
        for (conv, account, old_cwd, new_cwd, pointer) in &rewrites {
            tx.execute(
                "UPDATE engine_sessions SET cwd = ?4, pointer = ?5
                 WHERE conversation = ?1 AND account = ?2 AND cwd = ?3",
                params![conv, account, old_cwd, new_cwd, pointer],
            )?;
        }
        tx.commit()?;
        Ok(())
    })
    .map_err(|e| e.to_string())?;
    Ok(notes)
}

/// Copies the entries of `projects/<from>` last modified up to `at_ms` into `projects/<to>`, and the same for the guests'
/// folders `<from>-files-people-*` (to `<to>-files-people-*`).
fn copy_older(projects: &Path, from: &str, to: &str, at_ms: i64) -> Result<(), String> {
    copy_dir_older(&projects.join(from), &projects.join(to), at_ms)?;
    let guests = format!("{from}-files-people-");
    let Ok(rd) = std::fs::read_dir(projects) else {
        return Ok(());
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if let Some(rest) = name.strip_prefix(&guests) {
            copy_dir_older(
                &e.path(),
                &projects.join(format!("{to}-files-people-{rest}")),
                at_ms,
            )?;
        }
    }
    Ok(())
}

fn copy_dir_older(src: &Path, dst: &Path, at_ms: i64) -> Result<(), String> {
    let Ok(rd) = std::fs::read_dir(src) else {
        return Ok(());
    };
    for e in rd.flatten() {
        let name = e.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let at = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(i64::MAX, |d| {
                i64::try_from(d.as_millis()).unwrap_or(i64::MAX)
            });
        if at <= at_ms {
            copy_if_absent(&e.path(), &dst.join(&name))?;
        }
    }
    Ok(())
}
