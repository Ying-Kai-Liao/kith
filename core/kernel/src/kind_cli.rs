//! `kith kind list|show|check|path`: the work kinds of this program's kernel folder. All local and pure: nothing here
//! starts a process or runs a file of a kind (A3); a kind is read as bytes and checked.
//!
//! `kith kind list`, `kith kind show <kind> [--json]`, `kith kind check <path>`, `kith kind path <kind>`, each with
//! `--kernel DIR` (the router passes its own). Exit 0 done, 1 a kind is missing or fails its checks, 2 usage.

use std::io::Write;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::kinds::{self, Kind, Section};

const USAGE: &str = "usage: kith kind list | show <kind> [--json] | check <path> | path <kind>   work kinds: templates a project page is filled from (a kind is kith/<name>)";

pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let (mut words, mut json_out, mut kernel) = (Vec::<&str>::new(), false, None::<PathBuf>);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--json" => json_out = true,
            "--kernel" => match it.next() {
                Some(k) => kernel = Some(PathBuf::from(k)),
                None => return usage(err, "--kernel needs a folder"),
            },
            "-h" | "--help" => {
                let _ = writeln!(out, "{USAGE}");
                return 0;
            }
            f if f.starts_with("--") => return usage(err, &format!("unrecognized argument {f}")),
            w => words.push(w),
        }
    }
    let Some(kernel) = kernel else {
        return usage(err, "--kernel DIR is needed (kith passes it)");
    };
    match words[..] {
        ["list"] => list(&kernel, json_out, out),
        ["show", name] => with_kind(&kernel, name, err, |k| show(k, json_out, out)),
        ["check", path] => check(path, out, err),
        ["path", name] => with_kind(&kernel, name, err, |k| {
            let _ = writeln!(out, "{}", k.dir.display());
            0
        }),
        _ => usage(err, "a verb and its argument are needed"),
    }
}

fn usage(err: &mut dyn Write, why: &str) -> i32 {
    let _ = writeln!(err, "kith kind: {why}\n{USAGE}");
    2
}

fn with_kind(
    kernel: &std::path::Path,
    name: &str,
    err: &mut dyn Write,
    f: impl FnOnce(&Kind) -> i32,
) -> i32 {
    match kinds::load(kernel, name) {
        Ok(k) => f(&k),
        Err(e) => {
            let _ = writeln!(err, "kith kind: {name}: {e}");
            1
        }
    }
}

fn list(kernel: &std::path::Path, json_out: bool, out: &mut dyn Write) -> i32 {
    let all = kinds::list(kernel);
    if json_out {
        let rows: Vec<Value> = all
            .iter()
            .map(|(name, k)| match k {
                Ok(k) => json!({"kind": k.full_name(), "title": k.title, "sections": k.sections.len(), "hash": k.hash}),
                Err(e) => json!({"kind": format!("{}{name}", kinds::PREFIX), "error": e.to_string()}),
            })
            .collect();
        let _ = writeln!(out, "{}", Value::Array(rows));
        return 0;
    }
    for (name, k) in &all {
        let full = format!("{}{name}", kinds::PREFIX);
        match k {
            Ok(k) => {
                let n = k.sections.len();
                let _ = writeln!(
                    out,
                    "{full}\t{}\t{n} section{}",
                    k.title,
                    if n == 1 { "" } else { "s" }
                );
            }
            Err(e) => {
                let _ = writeln!(out, "{full}\t(can't be read: {e})");
            }
        }
    }
    0
}

fn show(k: &Kind, json_out: bool, out: &mut dyn Write) -> i32 {
    if json_out {
        let _ = writeln!(out, "{}", kind_json(k));
        return 0;
    }
    let _ = writeln!(out, "{}  {}", k.full_name(), k.title);
    for (label, text) in [("when", &k.when), ("about", &k.about)] {
        if let Some(t) = text {
            let _ = writeln!(out, "{label}: {t}");
        }
    }
    let _ = writeln!(out, "folder: {}", k.dir.display());
    for i in &k.inputs {
        let req = if i.required { "required" } else { "optional" };
        let _ = writeln!(
            out,
            "input {}: {} ({req}, up to {} characters)",
            i.id, i.label, i.max_chars
        );
    }
    for s in &k.sections {
        let _ = writeln!(out, "section {}: {} [{}]", s.id, s.title, s.place.as_str());
        let _ = writeln!(out, "  blocks: {} (up to {})", s.types.join(", "), s.max);
        let filler = s.script.as_deref().map_or_else(
            || "the agent writes it".to_owned(),
            |f| format!("script fill/{f}"),
        );
        let _ = writeln!(out, "  fill: @owner, {filler}");
    }
    0
}

fn section_json(s: &Section) -> Value {
    let narrow: serde_json::Map<String, Value> = s
        .narrow
        .iter()
        .map(|(k, n)| ((*k).to_owned(), json!({"max": n})))
        .collect();
    json!({
        "id": s.id, "title": s.title, "place": s.place.as_str(),
        "blocks": {"types": s.types, "max": s.max, "narrow": narrow},
        "fill": {"agent": "@owner", "script": s.script},
        "refresh": {"onOpen": s.refresh.on_open, "onChange": s.refresh.on_change, "cron": s.cron},
        "freshFor": s.fresh_for, "audience": s.audience.as_str(), "empty": s.empty,
    })
}

fn kind_json(k: &Kind) -> Value {
    let inputs: Vec<Value> = k
        .inputs
        .iter()
        .map(|i| {
            json!({"id": i.id, "label": i.label, "required": i.required, "maxChars": i.max_chars,
                "pattern": i.pattern.map(kinds::Pattern::as_str), "default": i.default})
        })
        .collect();
    json!({
        "kind": k.full_name(), "title": k.title, "when": k.when, "about": k.about, "hash": k.hash,
        "folder": k.dir.display().to_string(), "flow": k.flow,
        "inputs": inputs, "sections": k.sections.iter().map(section_json).collect::<Vec<_>>(),
    })
}

fn check(path: &str, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    match kinds::load_path(std::path::Path::new(path)) {
        Ok(k) => {
            let n = k.sections.len();
            let _ = writeln!(
                out,
                "ok: {} ({n} section{}, hash {})",
                k.full_name(),
                if n == 1 { "" } else { "s" },
                k.hash
            );
            0
        }
        Err(kinds::Error::Refused(lines)) => {
            for l in lines {
                let _ = writeln!(err, "{l}");
            }
            1
        }
        Err(e) => {
            let _ = writeln!(err, "{e}");
            1
        }
    }
}
