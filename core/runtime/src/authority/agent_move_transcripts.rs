//! The Claude transcripts of a renamed agent (design 2026-12-01-agent-rename, "Disk"). Claude keeps a session under
//! `<config dir>/projects/<slug(cwd)>/`, and the cwd of an agent's run is its home, so a new name is a new project folder and
//! `--resume` of an old session finds nothing there. The files are COPIED (never deleted: a later agent under the old name
//! has the same project folder) into the new slug, for every account's config dir:
//!
//! - every session `engine_sessions` holds for a conversation now keyed by the new name that still points at the old home;
//!   their rows get the new cwd and pointer afterwards;
//! - every other file there with a modified time up to the record's `at` (the sessions of a terminal the core never saw);
//!   a file written after it is the later agent's.
//!
//! A file already there is left as it is, so a repeat copies nothing.

use std::path::{Path, PathBuf};

use rusqlite::params;

use super::agent_move::{Job, with};
use super::agent_move_files::copy_if_absent;
use crate::transcripts::{SessionPtr, slug};

struct Row {
    conversation: String,
    account: String,
    engine: String,
    pointer: String,
    cwd: String,
}

/// `cwd` with the last part named `old` renamed `new`; `None` for a cwd that is not the old home.
fn rebase(cwd: &str, old: &str, new: &str) -> Option<String> {
    let p = Path::new(cwd);
    (p.file_name()? == old).then(|| p.with_file_name(new).to_string_lossy().into_owned())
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
                Ok(Row {
                    conversation: r.get(0)?,
                    account: r.get(1)?,
                    engine: r.get(2)?,
                    pointer: r.get(3)?,
                    cwd: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })
    .map_err(|e| e.to_string())?;

    let agents = &j.mv.folders.agents;
    let mut slugs = vec![(
        slug(&agents.join(&j.old).to_string_lossy()),
        slug(&agents.join(&j.new).to_string_lossy()),
    )];
    let mut dirs: Vec<PathBuf> = j.mv.config_dirs.clone();
    // (conversation, account, old cwd, new cwd, new pointer)
    let mut rewrites: Vec<(String, String, String, String, String)> = Vec::new();

    for r in &rows {
        let Some(new_cwd) = rebase(&r.cwd, &j.old, &j.new) else {
            continue;
        };
        let new_slug = slug(&new_cwd);
        slugs.push((slug(&r.cwd), new_slug.clone()));
        let mut pointer = r.pointer.clone();
        if r.engine == "claude"
            && let Some(p) = SessionPtr::from_text(&r.pointer)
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
                    "note: the transcript of {} ({}) is not under {} nor {}: its row is left as it is",
                    r.conversation, r.account, r.pointer, moved.text()
                ));
                continue;
            }
            pointer = moved.text();
        }
        rewrites.push((
            r.conversation.clone(),
            r.account.clone(),
            r.cwd.clone(),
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

/// Copies the entries of `projects/<from>` last modified up to `at_ms` into `projects/<to>`.
fn copy_older(projects: &Path, from: &str, to: &str, at_ms: i64) -> Result<(), String> {
    let src = projects.join(from);
    let Ok(rd) = std::fs::read_dir(&src) else {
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
            copy_if_absent(&e.path(), &projects.join(to).join(&name))?;
        }
    }
    Ok(())
}
