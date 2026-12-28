//! The folder the installed background job runs the host from: what `install` (serve/host/src/service/unix.rs) wrote as
//! `KITH_SERVE_HOME` into the account's job file, for the moved-folder test of [`super::which`]. The file only, never
//! launchctl or systemctl, read by a narrow scan of what `install` writes: anything else is [`Job::Unknown`], which
//! refuses. Python twin: `kernel/lib/kith_hostlocal.py` (`_job_folder`); both answer `kernel/tests/fixtures/serve-job/`.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::paths::Env;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Job {
    /// No job file (only that: a file that cannot be read is not absent).
    Absent,
    /// A job file that does not say.
    Unknown,
    Folder(PathBuf),
}

const SPACE: [char; 4] = [' ', '\t', '\r', '\n'];

/// Where the account's job file is: launchd's on macOS, else the systemd user unit, where `install` writes it.
pub(super) fn file(account: &Path, env: Env<'_>) -> PathBuf {
    if cfg!(target_os = "macos") {
        account.join("Library/LaunchAgents/dev.kith.serve.plist")
    } else {
        env("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|d| d.is_absolute())
            .unwrap_or_else(|| account.join(".config"))
            .join("systemd/user/kith-serve.service")
    }
}

pub(super) fn read(account: &Path, env: Env<'_>) -> Job {
    let text = match std::fs::read_to_string(file(account, env)) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Job::Absent,
        Err(_) => return Job::Unknown,
    };
    let folder = if cfg!(target_os = "macos") {
        plist_folder(&text)
    } else {
        unit_folder(&text)
    };
    folder
        .map(PathBuf::from)
        .filter(|f| f.is_absolute())
        .map_or(Job::Unknown, Job::Folder)
}

/// `s` after `tag`, which only whitespace may precede.
fn after<'a>(s: &'a str, tag: &str) -> Option<&'a str> {
    s.trim_start_matches(SPACE).strip_prefix(tag)
}

/// What follows `part`, when `s` holds it exactly once.
fn only<'a>(s: &'a str, part: &str) -> Option<&'a str> {
    let mut pieces = s.split(part);
    let (_, rest) = (pieces.next()?, pieces.next()?);
    pieces.next().is_none().then_some(rest)
}

fn plist_folder(text: &str) -> Option<String> {
    // A comment could hold any of what is looked for; a file that does not end is half written.
    if text.contains("<!--") || !text.trim_end_matches(SPACE).ends_with("</plist>") {
        return None;
    }
    let vars = after(only(text, "<key>EnvironmentVariables</key>")?, "<dict>")?;
    let (vars, _) = vars.split_once("</dict>")?;
    let value = after(only(vars, "<key>KITH_SERVE_HOME</key>")?, "<string>")?;
    let (value, _) = value.split_once("</string>")?;
    if value.is_empty() || value.contains('<') {
        return None;
    }
    // `&amp;` last: `&amp;lt;` is the four characters `&lt;`.
    Some(
        value
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&"),
    )
}

fn unit_folder(text: &str) -> Option<String> {
    let mut lines = text
        .split('\n')
        .map(|l| l.trim_matches(SPACE))
        .filter(|l| l.starts_with("Environment=") && l.contains("KITH_SERVE_HOME="));
    let line = lines.next()?;
    // systemd takes the last of two: not a file `install` wrote.
    if lines.next().is_some() {
        return None;
    }
    let quoted = line
        .strip_prefix("Environment=\"KITH_SERVE_HOME=")?
        .strip_suffix('"')?;
    let (mut out, mut chars) = (String::new(), quoted.chars());
    while let Some(c) = chars.next() {
        match c {
            '"' => return None,
            '\\' => out.push(chars.next().filter(|n| matches!(n, '\\' | '"'))?),
            '%' => out.push(chars.next().filter(|n| *n == '%')?),
            c => out.push(c),
        }
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    // The fixtures Python's scan answers too (kernel/tests/kith-other-home-check).
    #[test]
    fn the_shared_job_files_scan_as_listed() {
        let dir =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../kernel/tests/fixtures/serve-job");
        let cases = std::fs::read_to_string(dir.join("cases.tsv")).unwrap();
        let mut seen = 0;
        for case in cases.lines().filter(|l| !l.starts_with('#')) {
            let (file, want) = case.split_once('\t').unwrap();
            let text = String::from_utf8(std::fs::read(dir.join(file)).unwrap());
            let got = text.ok().and_then(|t| {
                if Path::new(file).extension().is_some_and(|e| e == "plist") {
                    plist_folder(&t)
                } else {
                    unit_folder(&t)
                }
            });
            assert_eq!(got.as_deref(), (want != "-").then_some(want), "{file}");
            seen += 1;
        }
        // nothing in the folder is left out of the list
        assert_eq!(seen + 1, std::fs::read_dir(&dir).unwrap().count());
    }
}
