//! The terminal session registry of a renamed agent (design 2026-12-01-agent-rename, "Disk", P2 review). `<state>/live/terminal/
//! <sid>.json` (and, once the transcripts are the core's, its `session_records` row) keeps the session's `agent`, `cwd` and
//! `transcriptPath`; `kith <new> --resume <sid>` refuses a session that "belongs to <old>" or whose folder is gone. So the
//! entries of the sessions the mover copies, or that were recorded up to the record's `at`, take the new name, home and
//! project folder, under the session's registry lock (the core's lock first, as `transcripts/project.rs` says). A session
//! recorded after `at` under the old name is the later agent's and stays. A second run finds nothing to change.

use std::path::Path;

use serde_json::{Map, Value};

use super::agent_move::{Job, with};
use super::agent_move_transcripts::{bases, homes_slugs, rebase};
use crate::error::Result;
use crate::transcripts::{project, record, slug};

pub(super) fn step(j: &Job<'_>) -> std::result::Result<Vec<String>, String> {
    let dir = kith_kernel::threads::registry_dir(&j.mv.folders.state);
    let bases = bases(j);
    let slugs = homes_slugs(&bases);
    // The sessions the core holds for conversations now keyed by the new name (their files were copied).
    let held: Vec<String> = with(j.door, |c| {
        let mut st = c.conn().prepare(
            "SELECT e.session_id FROM engine_sessions e JOIN conversations v ON v.id = e.conversation WHERE v.agent = ?1",
        )?;
        let rows = st
            .query_map([&j.new], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })
    .map_err(|e| e.to_string())?;
    let mut sids: Vec<String> =
        with(j.door, |c| record::sids(c.conn())).map_err(|e| e.to_string())?;
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if let Some(sid) = name.strip_suffix(".json")
            && !name.starts_with('.')
        {
            sids.push(sid.to_owned());
        }
    }
    sids.sort();
    sids.dedup();
    for sid in sids {
        let path = project::file_of(&dir, &sid);
        let mine = |rec: &mut Map<String, Value>, mtime_ns: i64| -> bool {
            if rec.get("agent").and_then(Value::as_str) != Some(j.old.as_str()) {
                return false;
            }
            let at_ns = record::Key::of(rec, mtime_ns).at;
            if !held.contains(&sid) && at_ns / 1_000_000 > j.at {
                return false;
            }
            rec.insert("agent".into(), Value::from(j.new.as_str()));
            let tp = rec
                .get("transcriptPath")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let cwd = rec.get("cwd").and_then(Value::as_str).map(str::to_owned);
            match cwd {
                // The project folder is the slug of the cwd (a guest's is under `files/people`): the new path is built from the
                // new cwd, when the old one was in the folder the old cwd names.
                Some(cwd) => {
                    if let Some(new) = rebase(&cwd, &bases) {
                        if let Some(tp) = tp
                            && let Some(path) = rebuilt(&tp, &cwd, &new)
                        {
                            rec.insert("transcriptPath".into(), Value::from(path));
                        }
                        rec.insert("cwd".into(), Value::from(new));
                    }
                }
                None => {
                    if let Some(tp) = tp
                        && let Some(new) = retarget(&tp, &slugs)
                    {
                        rec.insert("transcriptPath".into(), Value::from(new));
                    }
                }
            }
            true
        };
        with(j.door, |c| -> Result<()> {
            project::with_lock(&dir, &sid, || {
                if let Some((mut rec, key)) = record::row(c.conn(), &sid)?
                    && mine(&mut rec, key.at)
                {
                    record::put_row(c.conn(), &sid, &rec, &key)?;
                }
                if let Some((mut obj, mtime)) = project::read_file(&path)
                    && mine(&mut obj, mtime)
                {
                    // A file the core writes carries its key's `recordedAt` (A6).
                    let key = record::Key::of(&obj, mtime);
                    record::stamp(&mut obj, &key);
                    project::write_atomic(&path, &Value::Object(obj))?;
                }
                Ok(())
            })
        })
        .map_err(|e| e.to_string())?;
    }
    Ok(Vec::new())
}

/// A transcript path whose project folder is the slug of `old_cwd`, moved to the slug of `new_cwd`.
fn rebuilt(path: &str, old_cwd: &str, new_cwd: &str) -> Option<String> {
    let p = Path::new(path);
    let project = p.parent()?;
    if project.file_name()?.to_string_lossy() != slug(old_cwd) {
        return None;
    }
    Some(
        project
            .with_file_name(slug(new_cwd))
            .join(p.file_name()?)
            .to_string_lossy()
            .into_owned(),
    )
}

/// A transcript path with its project folder (the parent's name) replaced when it is one of the old slugs.
fn retarget(path: &str, slugs: &[(String, String)]) -> Option<String> {
    let p = Path::new(path);
    let project = p.parent()?;
    let name = project.file_name()?.to_string_lossy().into_owned();
    let new = slugs.iter().find(|(old, _)| *old == name).map(|(_, n)| n)?;
    Some(
        project
            .with_file_name(new)
            .join(p.file_name()?)
            .to_string_lossy()
            .into_owned(),
    )
}
