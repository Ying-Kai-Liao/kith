//! The file steps of an agent's rename that need no core row (design 2026-12-01-agent-rename, "Disk"): the folder, the room
//! ledger, the schedule keys of the Python scheduler, the pins and `agents.json`. Each is idempotent: it looks at what is
//! there, so a repeat after a crash finds the work done (or half done) and finishes it.

use std::path::{Path, PathBuf};

use super::agent_move::Job;

type Step = Result<Vec<String>, String>;

fn io(what: &str, e: &std::io::Error) -> String {
    format!("{what}: {e}")
}

/// `<agents>/<old>` (and the older `<state>/agents/<old>`) take the new name. Skipped for a folder moved by hand. A new folder
/// that is already there means the move was done (a crash after it, before the step was written down), never a second move.
pub(super) fn folder(j: &Job<'_>) -> Step {
    let mut notes = Vec::new();
    if j.hand_moved {
        return Ok(notes);
    }
    let (agents, state) = (&j.mv.folders.agents, &j.mv.folders.state);
    for (src, dst) in [
        (agents.join(&j.old), agents.join(&j.new)),
        (
            state.join("agents").join(&j.old),
            state.join("agents").join(&j.new),
        ),
    ] {
        if dst.exists() {
            if src.exists() {
                notes.push(format!(
                    "note: {} and {} both exist: {} is left where it is",
                    src.display(),
                    dst.display(),
                    src.display()
                ));
            }
            continue;
        }
        if src.exists() {
            std::fs::rename(&src, &dst).map_err(|e| {
                io(
                    &format!("{} did not move to {}", src.display(), dst.display()),
                    &e,
                )
            })?;
        }
    }
    Ok(notes)
}

/// `<state>/room-ledger/<old>/` is the agent's narrowing ledger: without it the next note of a room is recorded wide. It moves
/// whole; when the new name already has a ledger (a crash left both) the files the new one lacks move in.
pub(super) fn ledger(j: &Job<'_>) -> Step {
    let root = j.mv.folders.state.join("room-ledger");
    let (src, dst) = (root.join(&j.old), root.join(&j.new));
    if !src.is_dir() {
        return Ok(Vec::new());
    }
    if !dst.exists() {
        std::fs::rename(&src, &dst).map_err(|e| io("room ledger", &e))?;
        return Ok(Vec::new());
    }
    let mut notes = Vec::new();
    for e in std::fs::read_dir(&src)
        .map_err(|e| io("room ledger", &e))?
        .flatten()
    {
        let to = dst.join(e.file_name());
        if to.exists() {
            notes.push(format!(
                "note: {} is in both ledgers; {}'s is kept",
                e.file_name().to_string_lossy(),
                j.new
            ));
        } else {
            std::fs::rename(e.path(), &to).map_err(|e| io("room ledger", &e))?;
        }
    }
    Ok(notes)
}

/// The Python scheduler's own keys (`<machine>/sched/state.json` `last["<old>/<job>"]` and `<old>.jobs.lock`), where this Mac
/// still has them: a switched Mac has a tombstone and the core's rows (re-keyed already) instead. Under `tick.lock`, as the
/// scheduler's own writes are. An entry the new name already has stays.
pub(super) fn sched(j: &Job<'_>) -> Step {
    let dir = j.mv.folders.machine.join("sched");
    let mut notes = Vec::new();
    let (lock_old, lock_new) = (
        dir.join(format!("{}.jobs.lock", j.old)),
        dir.join(format!("{}.jobs.lock", j.new)),
    );
    if lock_old.exists() && !lock_new.exists() {
        std::fs::rename(&lock_old, &lock_new).map_err(|e| io("jobs.lock", &e))?;
    }
    let state = dir.join("state.json");
    let Ok(text) = std::fs::read_to_string(&state) else {
        return Ok(notes);
    };
    if text.contains("\"kith_tombstone\"") {
        return Ok(notes);
    }
    let Ok(mut doc) = serde_json::from_str::<serde_json::Value>(&text) else {
        notes.push(format!(
            "note: {} is not readable JSON; left alone",
            state.display()
        ));
        return Ok(notes);
    };
    let prefix = format!("{}/", j.old);
    let keys: Vec<String> = doc
        .get("last")
        .and_then(serde_json::Value::as_object)
        .map(|o| {
            o.keys()
                .filter(|k| k.starts_with(&prefix))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    if keys.is_empty() {
        return Ok(notes);
    }
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("tick.lock"))
        .map_err(|e| io("tick.lock", &e))?;
    lock_within(&lock, std::time::Duration::from_secs(10))?;
    // Read again under the lock: the scheduler may have saved since.
    let text = std::fs::read_to_string(&state).map_err(|e| io("state.json", &e))?;
    doc = serde_json::from_str(&text).map_err(|e| format!("state.json: {e}"))?;
    if let Some(last) = doc
        .get_mut("last")
        .and_then(serde_json::Value::as_object_mut)
    {
        for k in keys {
            if let Some(v) = last.shift_remove(&k) {
                let to = format!("{}/{}", j.new, &k[prefix.len()..]);
                last.entry(to).or_insert(v);
            }
        }
    }
    let tmp = dir.join("state.json.tmp");
    std::fs::write(
        &tmp,
        serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?,
    )
    .map_err(|e| io("state.json", &e))?;
    std::fs::rename(&tmp, &state).map_err(|e| io("state.json", &e))?;
    Ok(notes)
}

fn lock_within(f: &std::fs::File, wait: std::time::Duration) -> Result<(), String> {
    let until = std::time::Instant::now() + wait;
    loop {
        match fs2::FileExt::try_lock_exclusive(f) {
            Err(e) if e.kind() == fs2::lock_contended_error().kind() => {
                if std::time::Instant::now() >= until {
                    return Err("sched/tick.lock is held (a tick or a cutover step)".into());
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            // Got it, or an odd filesystem that cannot lock: go on.
            Ok(()) | Err(_) => return Ok(()),
        }
    }
}

/// A pin names a version of the agent (`<store>/.pointers/<agent>.pin`): it follows the name. (The snapshot it names is
/// history under the old name; a pin with no snapshot is ignored by `kith-pkg resolve`.)
pub(super) fn pins(j: &Job<'_>) -> Step {
    let dir = j.mv.folders.store.join(".pointers");
    let (src, dst) = (
        dir.join(format!("{}.pin", j.old)),
        dir.join(format!("{}.pin", j.new)),
    );
    if src.is_file() && !dst.exists() {
        std::fs::rename(&src, &dst).map_err(|e| io("pin", &e))?;
    }
    Ok(Vec::new())
}

/// `<state>/agents.json` is regenerated by `kith-pkg save` (never edited here): the program reads the folders and the git
/// remotes. A Mac without it, or a run that fails, is a note: the file is a backup list, and the next `kith backup` writes it.
pub(super) fn agents_json(j: &Job<'_>) -> Vec<String> {
    let prog: PathBuf = j.mv.kernel.join("bin").join("kith-pkg");
    if !prog.is_file() {
        return vec![format!(
            "note: {} is not there: run `kith-pkg save` to refresh agents.json",
            prog.display()
        )];
    }
    #[cfg(unix)]
    {
        let mut cmd = std::process::Command::new(&prog);
        cmd.arg("save");
        for (name, path) in j.mv.folders.entries() {
            cmd.env(name, path);
        }
        match cmd.output() {
            Ok(o) if o.status.success() => Vec::new(),
            Ok(o) => vec![format!(
                "note: kith-pkg save failed ({}): run it by hand to refresh agents.json",
                String::from_utf8_lossy(&o.stderr).trim()
            )],
            Err(e) => vec![format!(
                "note: kith-pkg save did not run ({e}): run it by hand to refresh agents.json"
            )],
        }
    }
    #[cfg(not(unix))]
    vec!["note: run `kith-pkg save` to refresh agents.json".to_owned()]
}

/// Copies `src` (a file or a folder) to `dst` unless `dst` is there. Copied beside it first and renamed in, so a crash leaves
/// a hidden half copy (which the next run overwrites), never a half-written `dst`. Whether it copied.
pub(super) fn copy_if_absent(src: &Path, dst: &Path) -> Result<bool, String> {
    if dst.exists() || !src.exists() {
        return Ok(false);
    }
    let name = dst
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let tmp = dst.with_file_name(format!(".{name}.kith-copy"));
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| io("copy", &e))?;
    }
    if tmp.is_dir() {
        let _ = std::fs::remove_dir_all(&tmp);
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
    if src.is_dir() {
        copy_tree(src, &tmp)?;
    } else {
        std::fs::copy(src, &tmp).map_err(|e| io(&format!("copy of {}", src.display()), &e))?;
    }
    std::fs::rename(&tmp, dst).map_err(|e| io(&format!("copy to {}", dst.display()), &e))?;
    Ok(true)
}

fn copy_tree(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| io("copy", &e))?;
    for e in std::fs::read_dir(src)
        .map_err(|e| io(&format!("copy of {}", src.display()), &e))?
        .flatten()
    {
        let to = dst.join(e.file_name());
        if e.path().is_dir() {
            copy_tree(&e.path(), &to)?;
        } else {
            std::fs::copy(e.path(), &to)
                .map_err(|x| io(&format!("copy of {}", e.path().display()), &x))?;
        }
    }
    Ok(())
}
