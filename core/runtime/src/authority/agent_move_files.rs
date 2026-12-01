//! The file steps of an agent's rename that need no core row (design 2026-12-01-agent-rename, "Disk"): the folder, the room
//! ledger, the schedule keys of the Python scheduler, the pins and `agents.json`. Each is idempotent: it looks at what is
//! there, so a repeat after a crash finds the work done (or half done) and finishes it.
//!
//! On the normal path the new name has no folder, so whatever it already has on disk (a pin, a room ledger, schedule state)
//! is a leftover of a removed agent of that name, and must not beat the renamed agent's own (P1's rule for the rows): it is
//! set aside as `<name>.leftover-<seq>` and listed in the note, then the old one moves in. On a folder moved by hand the new
//! name's are the owner's later decisions, and the ledger is merged note by note, the narrowest audience winning.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use super::agent_move::Job;

type Step = Result<Vec<String>, String>;

fn io(what: &str, e: &std::io::Error) -> String {
    format!("{what}: {e}")
}

/// `<agents>/<old>` (and the older `<state>/agents/<old>`) take the new name. Skipped for a folder moved by hand. A new folder
/// that is already there while the old one is too fails the step: a rename is atomic, so that is never what a crash leaves,
/// it is someone's new folder made after the commit, and moving the old one over it would lose one of them.
pub(super) fn folder(j: &Job<'_>) -> Step {
    if j.hand_moved {
        return Ok(Vec::new());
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
                return Err(format!(
                    "both {} and {} exist: {} was made after the rename committed; move or remove one of them, the rename then goes on",
                    src.display(),
                    dst.display(),
                    dst.display()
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
    Ok(Vec::new())
}

/// Sets `p` aside as `<name>.leftover-<seq>` (a number after it when that is taken) and returns where it went.
fn set_aside(p: &Path, seq: i64) -> Result<PathBuf, String> {
    let name = p
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let mut to = p.with_file_name(format!("{name}.leftover-{seq}"));
    let mut n = 1;
    while to.exists() {
        to = p.with_file_name(format!("{name}.leftover-{seq}-{n}"));
        n += 1;
    }
    std::fs::rename(p, &to).map_err(|e| io(&format!("{} did not move aside", p.display()), &e))?;
    Ok(to)
}

/// `<state>/room-ledger/<old>/` is the agent's narrowing ledger: without it the next note of a room is recorded wide. It moves
/// whole. A ledger the new name already has is a removed agent's leftover (set aside) on the normal path, and the owner's own
/// on a hand-moved one (merged note by note, the narrowest audience winning).
pub(super) fn ledger(j: &Job<'_>) -> Step {
    let root = j.mv.folders.state.join("room-ledger");
    let (src, dst) = (root.join(&j.old), root.join(&j.new));
    if !src.is_dir() {
        return Ok(Vec::new());
    }
    let mut notes = Vec::new();
    if dst.exists() {
        if j.hand_moved {
            merge_ledgers(&src, &dst, &mut notes)?;
            return Ok(notes);
        }
        let to = set_aside(&dst, j.mv.seq)?;
        notes.push(format!(
            "leftover room ledger of a removed {}: set aside as {}",
            j.new,
            to.display()
        ));
    }
    std::fs::rename(&src, &dst).map_err(|e| io("room ledger", &e))?;
    Ok(notes)
}

/// The people two records of one note allow: those in both (a record that is not a list of ids allows nobody).
fn narrower(a: &Value, b: &Value) -> Value {
    match (a.as_array(), b.as_array()) {
        (Some(x), Some(y)) => Value::Array(x.iter().filter(|v| y.contains(v)).cloned().collect()),
        _ => Value::Array(Vec::new()),
    }
}

/// Moves each room file of `src` into `dst`; one both have is merged per note: a note in both takes the narrower audience,
/// a note in one is kept. A file that cannot be read is left in `src` with a note.
fn merge_ledgers(src: &Path, dst: &Path, notes: &mut Vec<String>) -> Result<(), String> {
    let read = |p: &Path| -> Option<Map<String, Value>> {
        match serde_json::from_str::<Value>(&std::fs::read_to_string(p).ok()?).ok()? {
            Value::Object(m) => Some(m),
            _ => None,
        }
    };
    for e in std::fs::read_dir(src)
        .map_err(|e| io("room ledger", &e))?
        .flatten()
    {
        let name = e.file_name();
        let (from, to) = (e.path(), dst.join(&name));
        if name.to_string_lossy().ends_with(".lock") {
            let _ = std::fs::remove_file(&from);
            continue;
        }
        if !to.exists() {
            std::fs::rename(&from, &to).map_err(|e| io("room ledger", &e))?;
            continue;
        }
        // The ledger's own lock (`<file>.lock`), as the room-note hook takes it, around the read and the write.
        let mut lock_name = to.as_os_str().to_owned();
        lock_name.push(".lock");
        let lock = std::fs::OpenOptions::new()
            .write(true)
            .truncate(false)
            .create(true)
            .open(&lock_name)
            .map_err(|e| io("room ledger lock", &e))?;
        fs2::FileExt::lock_exclusive(&lock).map_err(|e| io("room ledger lock", &e))?;
        let (Some(theirs), Some(mut mine)) = (read(&from), read(&to)) else {
            notes.push(format!(
                "note: {} cannot be read as a room ledger in both places; left as it is",
                name.to_string_lossy()
            ));
            continue;
        };
        for (note, who) in theirs {
            let merged = match mine.get(&note) {
                Some(have) => narrower(have, &who),
                None => who,
            };
            mine.insert(note, merged);
        }
        let tmp = to.with_file_name(format!("{}.tmp-merge", name.to_string_lossy()));
        std::fs::write(
            &tmp,
            kith_kernel::secrets::pyjson::dumps_indent_n(&Value::Object(mine), 1),
        )
        .map_err(|e| io("room ledger", &e))?;
        std::fs::rename(&tmp, &to).map_err(|e| io("room ledger", &e))?;
        std::fs::remove_file(&from).map_err(|e| io("room ledger", &e))?;
    }
    let _ = std::fs::remove_dir(src);
    Ok(())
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
    // A lock file holds nothing: the new name's own, if any, is as good as the old one's.
    if lock_old.exists() && (!j.hand_moved || !lock_new.exists()) {
        std::fs::rename(&lock_old, &lock_new).map_err(|e| io("jobs.lock", &e))?;
    }
    let state = dir.join("state.json");
    let Ok(text) = std::fs::read_to_string(&state) else {
        return Ok(notes);
    };
    if text.contains("\"kith_tombstone\"") {
        return Ok(notes);
    }
    let Ok(mut doc) = serde_json::from_str::<Value>(&text) else {
        notes.push(format!(
            "note: {} is not readable JSON; left alone",
            state.display()
        ));
        return Ok(notes);
    };
    let prefix = format!("{}/", j.old);
    let keys: Vec<String> = doc
        .get("last")
        .and_then(Value::as_object)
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
    if let Some(last) = doc.get_mut("last").and_then(Value::as_object_mut) {
        if !j.hand_moved {
            // What the new name has is a removed agent's: dropped (and said), then the old one's move in.
            let gone: Vec<String> = last
                .keys()
                .filter(|k| k.starts_with(&format!("{}/", j.new)))
                .cloned()
                .collect();
            if !gone.is_empty() {
                notes.push(format!(
                    "leftover schedule state of a removed {}: {} dropped from sched/state.json ({})",
                    j.new,
                    gone.len(),
                    gone.join(", ")
                ));
            }
            for k in gone {
                last.shift_remove(&k);
            }
        }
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
    let mut notes = Vec::new();
    if !src.is_file() {
        return Ok(notes);
    }
    if dst.exists() {
        if j.hand_moved {
            return Ok(notes);
        }
        let to = set_aside(&dst, j.mv.seq)?;
        notes.push(format!(
            "leftover pin of a removed {}: set aside as {}",
            j.new,
            to.display()
        ));
    }
    std::fs::rename(&src, &dst).map_err(|e| io("pin", &e))?;
    Ok(notes)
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
