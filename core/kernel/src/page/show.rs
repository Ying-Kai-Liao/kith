//! `kith page show <project> [--section S] [--json | --schema]`: the core's `page.get`, as plain lines or as the JSON.

use std::io::Write;

use serde_json::{Value, json};

use super::{Opts, ask, usage};
use crate::wake::Call;

pub(super) fn run(o: &Opts, call: &Call, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let [project] = &o.words[..] else {
        return usage(err, "show takes a project");
    };
    if o.stdin || o.dry || o.schema.is_some() || o.file.is_some() || o.agent.is_some() {
        return usage(err, "show takes --section, --json and --schema");
    }
    if o.json && o.schema_only {
        return usage(err, "--json and --schema are two ways to print: give one");
    }
    if o.schema_only && o.section.is_none() {
        return usage(
            err,
            "--schema prints one section's schema: say which with --section",
        );
    }
    let page = match ask(call, "page.get", &json!({"project": project}), err) {
        Ok(v) => v,
        Err(code) => return code,
    };
    let sections = page["sections"].as_array().map_or(&[][..], Vec::as_slice);
    let chosen = o
        .section
        .as_deref()
        .map(|id| sections.iter().find(|s| s["id"] == id));
    if let Some(None) = chosen {
        let _ = writeln!(
            err,
            "kith page: {} has no section {} (it has: {})",
            page["kind"].as_str().unwrap_or("?"),
            o.section.as_deref().unwrap_or_default(),
            sections
                .iter()
                .filter_map(|s| s["id"].as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
        return 1;
    }
    let one = chosen.flatten();
    if o.schema_only {
        let _ = writeln!(
            out,
            "{}",
            one.map_or("", |s| s["schema"].as_str().unwrap_or(""))
        );
        return 0;
    }
    if o.json {
        let _ = writeln!(out, "{page}");
        return 0;
    }
    head(&page, out);
    for s in sections
        .iter()
        .filter(|s| one.is_none_or(|c| c["id"] == s["id"]))
    {
        section(s, one.is_some(), out);
    }
    0
}

fn head(page: &Value, out: &mut dyn Write) {
    let s = |k: &str| page[k].as_str().unwrap_or("");
    let bound = if page["bound"] == true {
        format!(
            "bound, rev {}{}",
            page["rev"],
            page["agent"]
                .as_str()
                .map(|a| format!(", filled by {a}"))
                .unwrap_or_default()
        )
    } else {
        "not bound (the default page)".to_owned()
    };
    let _ = writeln!(
        out,
        "{}: {} ({}), {bound}",
        s("project"),
        s("kind"),
        s("title")
    );
    let _ = writeln!(out, "kinds read from {}", s("from"));
    if let Some(inputs) = page["inputs"].as_object().filter(|m| !m.is_empty()) {
        let line: Vec<String> = inputs
            .iter()
            .map(|(k, v)| format!("{k}={}", v.as_str().unwrap_or_default()))
            .collect();
        let _ = writeln!(out, "inputs: {}", line.join(" "));
    }
    if let Some(why) = page["error"].as_str() {
        let _ = writeln!(out, "the kind can't be read: {why}");
    }
}

/// One section: its line, and with `full` (a section asked for by name) the blocks' plain text too.
fn section(s: &Value, full: bool, out: &mut dyn Write) {
    let state = s["data"].as_object().map_or_else(
        || "empty".to_owned(),
        |d| {
            format!(
                "filled by {} at {} (rev {})",
                d["filledBy"].as_str().unwrap_or("?"),
                d["at"],
                d["rev"]
            )
        },
    );
    let _ = writeln!(
        out,
        "  {} [{}] schema {} - {state}",
        s["id"].as_str().unwrap_or("?"),
        s["place"].as_str().unwrap_or("?"),
        s["schema"].as_str().unwrap_or("?"),
    );
    if full {
        for b in s["data"]["blocks"].as_array().into_iter().flatten() {
            for line in b["fallback"].as_str().unwrap_or_default().lines() {
                let _ = writeln!(out, "    {line}");
            }
        }
    }
}
