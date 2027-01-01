//! Undoing a run: every file it wrote goes back, or none does. A run moves lines between files, so putting back only
//! some of them could leave a line in neither.

use super::{bullets, norm, target_of};
use crate::hqmem::{Layout, Target, Who, put, read, record_undo, sync};
use anyhow::{Context as _, Result, anyhow, bail};
use kith_mem::files;
use kith_mem::rusqlite::{Connection, params};
use kith_mem::store;
use kith_mem::tidy::{self, TidyUp};
use std::collections::{BTreeMap, HashSet};

/// What an undo did.
#[derive(Debug, Default)]
pub struct Report {
    pub restored: Vec<String>,
    /// Every file is back (the run is marked undone).
    pub undone: bool,
}

/// A file of the run that can go back.
struct Restore {
    label: String,
    target: Target,
    before: Option<String>,
    /// It already holds `before`: put back by hand or by an earlier undo.
    back: bool,
    /// `before` has lines the file lost.
    regains: bool,
}

/// Puts back the files a run wrote. Every file is checked first: one that no longer reads as the run left it (the agent's
/// turn, the user, a later run) or whose history is gone stops the whole undo: an error that names each such file with the
/// reason. An error, because app builds take a success for an undone run.
pub fn undo(conn: &Connection, layout: &Layout, agent: &str, id: i64) -> Result<Report> {
    // One undo at a time: a second one must not write over what was changed since the first finished.
    let lock = std::fs::File::create(layout.state.join("tidy-undo.lock")).context("open the undo lock")?;
    fs2::FileExt::lock_exclusive(&lock).context("wait for another undo")?;

    let run = tidy::get(conn, id)?.filter(|d| d.bot == agent).ok_or_else(|| anyhow!("unknown tidy"))?;
    let mut out = Report { undone: run.undone, ..Report::default() };
    if run.undone {
        return Ok(out);
    }
    let mut blocked = Vec::new();
    let mut restores = check(conn, layout, agent, &run, &mut blocked)?;
    if !blocked.is_empty() {
        let named: Vec<String> = blocked.iter().map(|(file, why)| format!("{file}: {why}")).collect();
        bail!("nothing was undone. {}", named.join(". "));
    }
    // A write can still fail partway. Files that get lines back go first, so a line is never removed from the file
    // holding its copy before it is back where it was. A second undo finishes the rest.
    restores.sort_by_key(|r| !r.regains);
    for r in restores {
        if !r.back {
            put(&r.target.path, r.before.as_deref()).with_context(|| format!("put back {}", r.label))?;
            record_undo(conn, &r.target, Who::Kai)?;
        }
        out.restored.push(r.label);
    }
    forbid_new_lines(conn, agent, id)?;
    conn.execute("UPDATE memory_dreams SET undone = 1 WHERE id = ?1", [id])?;
    touch_retagged(conn, layout, agent, id)?;
    out.undone = true;
    Ok(out)
}

/// What each file of the run goes back to; the files that can't are pushed to `blocked`.
fn check(
    conn: &Connection,
    layout: &Layout,
    agent: &str,
    run: &TidyUp,
    blocked: &mut Vec<(String, String)>,
) -> Result<Vec<Restore>> {
    let label = |name: &str, shared: bool| if shared { name.to_owned() } else { format!("{agent}/{name}") };
    let gone = "its history no longer holds this version";
    // A run can write a file twice (a note appended to, then retagged).
    let mut wrote: BTreeMap<(bool, &str), Vec<i64>> = BTreeMap::new();
    for file in &run.files {
        wrote.entry((file.shared, file.name.as_str())).or_default().push(file.version);
    }
    // `run.files` leaves out a version the history dropped, so the run's line changes say which files it wrote too.
    let mut stmt = conn.prepare("SELECT DISTINCT file, shared FROM hq_dream_changes WHERE dream = ?1")?;
    for row in stmt.query_map([run.id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?)))? {
        let (name, shared) = row?;
        if !wrote.contains_key(&(shared, name.as_str())) {
            blocked.push((label(&name, shared), gone.into()));
        }
    }

    let mut restores = Vec::new();
    for ((shared, name), ids) in wrote {
        let label = label(name, shared);
        let Some(target) = target_of(layout, agent, shared, name) else {
            blocked.push((label, "the file is no longer here".into()));
            continue;
        };
        // An edit made since the run, outside the hook, becomes a version before we compare.
        sync(conn, &target)?;
        let versions = files::versions(conn, target.bot.as_deref(), &target.name, usize::MAX)?;
        // Positions in the history, newest first.
        let at: Vec<usize> = ids.iter().filter_map(|id| versions.iter().position(|v| v.id == *id)).collect();
        let (Some(&newest), Some(&oldest), true) = (at.iter().min(), at.iter().max(), at.len() == ids.len()) else {
            blocked.push((label, gone.into()));
            continue;
        };
        let before = versions.get(oldest + 1).and_then(|v| v.content.clone());
        let now = read(&target.path);
        let back = now == before;
        // Anything written over or between the run's own versions would be lost. A file that reads as the run left it holds
        // nothing newer, whatever was written and taken back since (a later run, undone).
        let as_left = now == versions[newest].content;
        if !back && (!as_left || oldest - newest + 1 != ids.len()) {
            let last = &versions[0];
            let who = match last.author {
                files::Author::User => "you".to_owned(),
                files::Author::Bot => last.author_bot.clone().unwrap_or_else(|| "the agent".into()),
                files::Author::Tidy => "a later tidy".into(),
                files::Author::Computer => "something outside kith".into(),
            };
            blocked.push((label, format!("changed after the tidy (by {who}); restore a version by hand")));
            continue;
        }
        let lines = |text: &Option<String>| -> HashSet<String> {
            bullets(text.as_deref().unwrap_or_default()).iter().map(|b| norm(&b.text)).collect()
        };
        let regains = !lines(&before).is_subset(&lines(&now));
        restores.push(Restore { label, target, before, back, regains });
    }
    Ok(restores)
}

/// What the run added is not learned again. A line it only moved is not new, so it stays writable; runs logged before
/// moves had their own kind have it as `noted` with an `archived` row of the same text.
fn forbid_new_lines(conn: &Connection, agent: &str, id: i64) -> Result<()> {
    let rows = |kinds: &str| -> Result<Vec<(String, bool)>> {
        let mut stmt = conn.prepare(
            "SELECT text, shared FROM hq_dream_changes WHERE dream = ?1 AND instr(?2, ' ' || kind || ' ') > 0",
        )?;
        let rows = stmt.query_map(params![id, kinds], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    };
    let kept: HashSet<String> = rows(" archived moved ")?.iter().map(|(text, _)| norm(text)).collect();
    for (text, shared) in rows(" added noted ")? {
        if !kept.contains(&norm(&text)) {
            store::forbid(conn, (!shared).then_some(agent), &text, None)?;
        }
    }
    Ok(())
}

/// A retag's approval stops counting with the run, even if the note's text is as it was: touches the notes so the
/// recall index reads them again.
fn touch_retagged(conn: &Connection, layout: &Layout, agent: &str, id: i64) -> Result<()> {
    let mut stmt = conn.prepare("SELECT file FROM hq_dream_changes WHERE dream = ?1 AND kind = 'retagged'")?;
    let names: Vec<String> = stmt.query_map([id], |row| row.get(0))?.collect::<std::result::Result<_, _>>()?;
    for name in names {
        if let Some(target) = target_of(layout, agent, false, &name)
            && let Ok(f) = std::fs::OpenOptions::new().write(true).open(&target.path)
        {
            let _ = f.set_modified(std::time::SystemTime::now());
        }
    }
    Ok(())
}
