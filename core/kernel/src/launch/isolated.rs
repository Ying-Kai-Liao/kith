//! A run for anyone but the owner starts with only its own context: what the kernel puts in the prompt, the settings and the
//! folders. Claude Code is told to read no settings source (no CLAUDE.md, rules, hooks, skills or permission rules found in
//! or around a folder), to leave out its git block, and nothing in the environment brings either back. The plugin drops the
//! account's email address (`adapters/claude-code/hooks/register.tsx`). "Isolated" runs are every run that isn't the
//! owner's, and the owner's run in a room with other people (`KITH_ROOM_MEMBERS`), whose answer they read.
//!
//! A session is resumed by an isolated run only when every run of it so far was isolated, as its transcript carries what
//! each one loaded. The mark is an empty file `<machine>/isolated-sessions/<session id>`, which no guest's sandbox can write.
//! Whoever builds an isolated run's command line or session options marks it (this kernel for a run here, the host for an
//! app chat); any other resume of the session takes the mark away. No mark means a new session.

use std::path::{Path, PathBuf};

use super::session::lockable;

/// Claude Code's arguments for a run, isolated or not (`launch::args`, the same in `kernel/bin/kith`): an empty list of
/// settings sources, or nothing.
pub fn args(isolated: bool) -> Vec<String> {
    if isolated {
        vec!["--setting-sources".to_owned(), String::new()]
    } else {
        vec![]
    }
}

/// What an isolated run's process gets, over whatever the owner's shell or the host holds: no CLAUDE.md from added folders,
/// no git block (the variable outranks the setting), no auto memory, and the plugin's own hooks loaded (the owner's
/// settings, which may be what turns them on, are not read).
pub const ENV: [(&str, &str); 4] = [
    ("CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD", "0"),
    ("CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS", "1"),
    ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
    ("CLAUDE_CODE_ENABLE_FUNCTION_HOOKS", "1"),
];

/// The settings key that leaves out Claude Code's git instructions and snapshot.
pub const NO_GIT: &str = "includeGitInstructions";

fn file(machine: &Path, sid: &str) -> Option<PathBuf> {
    // A session id is a plain name; anything else (`..`, a slash) names no file.
    (lockable(sid) && sid != "." && sid != "..")
        .then(|| machine.join("isolated-sessions").join(sid))
}

/// Records that `sid` began as an isolated run. A failed write only costs that session a new one next time.
pub fn mark(machine: &Path, sid: &str) {
    if let Some(f) = file(machine, sid)
        && let Some(dir) = f.parent()
        && let Err(error) = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&f, ""))
    {
        eprintln!("kith: could not record session {sid}: {error}");
    }
}

/// A run that isn't isolated continues `sid`: no isolated run resumes it again.
pub fn unmark(machine: &Path, sid: &str) {
    if let Some(f) = file(machine, sid) {
        let _ = std::fs::remove_file(f);
    }
}

/// Whether an isolated run may resume `sid`.
pub fn marked(machine: &Path, sid: &str) -> bool {
    file(machine, sid).is_some_and(|f| f.is_file())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_session_is_marked_until_a_run_that_is_not_isolated_takes_it() {
        let dir = std::env::temp_dir().join(format!("kith-isolated-{}", std::process::id()));
        assert!(!marked(&dir, "s1"));
        mark(&dir, "s1");
        assert!(marked(&dir, "s1") && !marked(&dir, "s2"));
        unmark(&dir, "s1");
        assert!(!marked(&dir, "s1"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_an_isolated_run_names_an_empty_list_of_setting_sources() {
        assert_eq!(args(true), ["--setting-sources", ""]);
        assert_eq!(args(false), Vec::<String>::new());
    }

    #[test]
    fn an_id_that_is_not_a_plain_name_marks_nothing() {
        for sid in ["", ".", "..", "a/b", "../x"] {
            assert_eq!(file(Path::new("/m"), sid), None, "{sid:?}");
        }
    }
}
