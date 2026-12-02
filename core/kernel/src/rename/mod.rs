//! `kith rename OLD NEW` (design 2026-12-01-agent-rename, section 2): a thin client of the core's `agents.rename` row.
//! The core does the work in one transaction (every row keyed by the name, and the record `old -> new`); this prints what
//! it said, and what the owner still has to do by hand.
//!
//! Like `wake`, the crate never reaches the socket: the program passes a [`Call`]. Not Unix-only: nothing here forks.
//!
//! `kith rename OLD NEW [--dry-run] [--json] [--kernel DIR]`. `--dry-run` asks the core to run every re-key and refusal and roll
//! it back: it prints what would change and what would be dropped, and changes nothing. Exit 0 renamed (or the same rename again), 1 the core refused or did not
//! answer, 2 usage.

use std::io::Write;
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::wake::{Call, Fail};

/// The caller's variables the core needs to find the agents folder as the caller sees it (the same list `kith-auth`
/// sends with its calls).
const ENV_NAMES: [&str; 6] = [
    "KITH_STATE",
    "HQ_STATE",
    "KITH_HOME",
    "HQ_HOME",
    "KITH_AGENTS",
    "HQ_AGENTS",
];

const USAGE: &str = "usage: kith rename <old> <new> [--dry-run] [--json]   rename an agent: its folder and everything kith keeps under its name (--dry-run: say what would change and be dropped, change nothing)";

/// The words each Mac needs: the record is per core, and the folder is per Mac.
const EACH_MAC: &str = "Run `kith rename OLD NEW` on your other Macs too: the folder is on each Mac, and the record is in each Mac's own core.";

/// `kith rename ARGS...`; the exit code. `env` is the caller's environment.
pub fn run(
    args: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    call: &Call,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let mut words: Vec<&str> = Vec::new();
    let (mut json_out, mut dry, mut kernel) = (false, false, None::<String>);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--json" => json_out = true,
            "--dry-run" => dry = true,
            "--kernel" => match it.next() {
                Some(k) => kernel = Some(k.clone()),
                None => return usage(err, "--kernel needs a folder"),
            },
            "-h" | "--help" => {
                let _ = writeln!(out, "{USAGE}\n\n{EACH_MAC}");
                return 0;
            }
            f if f.starts_with("--") => return usage(err, &format!("unrecognized argument {f}")),
            w => words.push(w),
        }
    }
    let [old, new] = words[..] else {
        return usage(err, "two agent names are needed");
    };
    let mut params = json!({"old": old, "to": new});
    if dry {
        params["dryRun"] = json!(true);
    }
    if let Some(k) = &kernel {
        params["kernel"] = json!(k);
    }
    if let Some(home) = env("HOME").filter(|h| !h.is_empty()) {
        params["home"] = json!(home);
        let vars: Map<String, Value> = ENV_NAMES
            .iter()
            .filter_map(|n| {
                env(n)
                    .filter(|v| !v.is_empty())
                    .map(|v| ((*n).to_owned(), json!(v)))
            })
            .collect();
        params["env"] = Value::Object(vars);
    }
    let said = match call("agents.rename", &params) {
        Ok(v) => v,
        Err(Fail::Refused(why)) => {
            let _ = writeln!(
                err,
                "kith rename: {}",
                why.trim_start_matches("kith-core: ")
                    .trim_start_matches("authority: ")
            );
            return 1;
        }
        Err(Fail::NoAnswer(why)) => {
            let _ = writeln!(
                err,
                "kith rename: the core did not answer ({why}); the rename may not have been made: run it again (it is safe to repeat)"
            );
            return 1;
        }
    };
    let mentions = kernel
        .as_deref()
        .map(|k| mentions_of(Path::new(k), env, old))
        .unwrap_or_default();
    if json_out {
        let mut v = said;
        v["mentions"] = json!(mentions);
        v["dryRun"] = json!(dry);
        v["eachMac"] = json!(EACH_MAC);
        let _ = writeln!(out, "{v}");
        return 0;
    }
    if dry {
        let _ = writeln!(
            out,
            "Dry run: nothing was changed. Run for real, `kith rename {old} {new}` would do this:"
        );
    }
    for l in said
        .get("lines")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        let _ = writeln!(out, "{l}");
    }
    if dry {
        if !mentions.is_empty() {
            let _ = writeln!(
                out,
                "These files say `{old}` and would not be edited: {}",
                mentions.join(", ")
            );
        }
        let _ = writeln!(out, "Nothing was changed.");
        return 0;
    }
    if said["state"] == "moving" {
        let _ = writeln!(
            out,
            "The folder of {old} has not moved yet: the rename is recorded as `moving` and the core's mover finishes it."
        );
    }
    if !mentions.is_empty() {
        let _ = writeln!(
            out,
            "These files still say `{old}` (they are not edited): {}",
            mentions.join(", ")
        );
    }
    let _ = writeln!(out, "{EACH_MAC}");
    0
}

fn usage(err: &mut dyn Write, why: &str) -> i32 {
    let _ = writeln!(err, "kith rename: {why}\n{USAGE}");
    2
}

/// The agent files (`<agents>/*/role/**.md`) that say `ask OLD`: other agents that call the renamed one. Nothing is edited.
fn mentions_of(kernel: &Path, env: &dyn Fn(&str) -> Option<String>, old: &str) -> Vec<String> {
    let Some(home) = env("HOME").filter(|h| !h.is_empty()) else {
        return Vec::new();
    };
    let agents = crate::paths::paths(Path::new(&home), kernel, env).agents;
    let needle = format!("ask {old}");
    let mut out = Vec::new();
    let Ok(dir) = std::fs::read_dir(&agents) else {
        return out;
    };
    let mut names: Vec<_> = dir.filter_map(Result::ok).collect();
    names.sort_by_key(std::fs::DirEntry::file_name);
    for e in names {
        walk(&e.path().join("role"), 0, &needle, &mut out);
    }
    out
}

fn walk(dir: &Path, depth: usize, needle: &str, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.filter_map(Result::ok) {
        let p = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() && depth < 4 && !e.file_name().to_string_lossy().starts_with('.') {
            walk(&p, depth + 1, needle, out);
        } else if ft.is_file()
            && p.extension().is_some_and(|x| x == "md")
            && std::fs::read_to_string(&p).is_ok_and(|t| says(&t, needle))
        {
            out.push(p.display().to_string());
        }
    }
}

/// `needle` followed by something that ends an agent name (`ask ask-kai` is no hit for `ask ask-kai-two`).
fn says(text: &str, needle: &str) -> bool {
    text.match_indices(needle).any(|(i, _)| {
        text[i + needle.len()..]
            .chars()
            .next()
            .is_none_or(|c| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')))
    })
}

#[cfg(test)]
mod tests;
