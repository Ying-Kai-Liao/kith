//! `kith page fill <project> <section> --schema S (--json - | --file PATH) [--dry-run]`.
//!
//! The route is chosen once, by the environment, and never falls back to another:
//! - `KITH_RUN_TOKEN` set (a guest's or a room person's run, even with an ask token too): refused here, nothing is sent;
//! - `KITH_ASK_TOKEN` and `KITH_ASK_SOCKET` set (an owner's run, or a tool it started): `pageFill` on the host's run socket,
//!   which knows the run's agent. Never owner.sock: a run's fill keeps its author;
//! - neither (the owner's shell, launchd): `page.fill` on owner.sock, as the owner.
//!
//! The blocks are read at most 32 KiB + 1 bytes and refused above 32 KiB before anything parses them; the text goes to the
//! core as it is (`blocksJson`), which checks every rule again.

use std::io::{Read, Write};
use std::time::Duration;

use serde_json::{Map, Value, json};

use super::{Opts, ask, clean, usage};
use crate::kinds::FILL_MAX_BYTES;
use crate::permit::Env;
use crate::permit::call_host_ask;
use crate::wake::Call;

/// How long a run waits for the host's answer (the core's two short transactions and a few small files).
const HOST_WAIT_S: u64 = 30;

pub(super) fn run(
    o: &Opts,
    env: &Env,
    call: &Call,
    input: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let [project, section] = &o.words[..] else {
        return usage(err, "fill takes a project and a section");
    };
    let Some(schema) = &o.schema else {
        return usage(
            err,
            "--schema is needed: the section's schema from `kith page show <project> --schema --section S`",
        );
    };
    if o.agent.is_some() || o.schema_only || o.section.is_some() || o.json || !o.inputs.is_empty() {
        return usage(
            err,
            "fill takes --schema, --json - or --file, and --dry-run",
        );
    }
    let from = match (o.stdin, &o.file) {
        (true, None) => Source::Stdin,
        (false, Some(path)) => Source::File(path),
        _ => {
            return usage(
                err,
                "give the blocks with --json - (stdin) or --file PATH, not both",
            );
        }
    };
    // Nothing is read, sent or tried when the run is a guest's.
    if env.get("KITH_RUN_TOKEN").is_some_and(|t| !t.is_empty()) {
        let _ = writeln!(err, "kith page: a guest's run can't fill a project page");
        return 1;
    }
    let text = match read(&from, input) {
        Ok(t) => t,
        Err(why) => {
            let _ = writeln!(err, "kith page: {why}");
            return 1;
        }
    };
    // An ask token is an owner's run: its fill goes through the host, and a run with the token but no socket has no route at
    // all (owner.sock would lose the fill's author).
    let ask_token = env.get("KITH_ASK_TOKEN").is_some_and(|t| !t.is_empty());
    if ask_token && env.get("KITH_ASK_SOCKET").is_none_or(str::is_empty) {
        let _ = writeln!(
            err,
            "kith page: this run has an ask token but no host socket (KITH_ASK_SOCKET): nothing was filled"
        );
        return 1;
    }
    let said = if ask_token {
        host(env, project, section, schema, &text, o.dry, err)
    } else {
        let mut params = json!({
            "project": project, "section": section, "schema": schema, "blocksJson": text,
        });
        if o.dry {
            params["dryRun"] = json!(true);
        }
        ask(call, "page.fill", &params, err)
    };
    match said {
        Ok(v) => report(&v, project, section, out, err),
        Err(code) => code,
    }
}

enum Source<'a> {
    Stdin,
    File(&'a str),
}

/// The blocks' text: at most [`FILL_MAX_BYTES`], read one byte past it so that more is known without reading it all.
fn read(from: &Source, input: &mut dyn Read) -> Result<String, String> {
    let limit = FILL_MAX_BYTES as u64 + 1;
    let mut bytes = Vec::new();
    match from {
        Source::Stdin => input.take(limit).read_to_end(&mut bytes),
        Source::File(path) => std::fs::File::open(path)
            .map_err(|e| format!("cannot read {path}: {e}"))?
            .take(limit)
            .read_to_end(&mut bytes),
    }
    .map_err(|e| format!("cannot read the blocks: {e}"))?;
    if bytes.len() > FILL_MAX_BYTES {
        return Err(format!(
            "the blocks are over {} KiB: nothing was sent (tooLarge)",
            FILL_MAX_BYTES / 1024
        ));
    }
    String::from_utf8(bytes).map_err(|_| "the blocks are not text (UTF-8 JSON)".to_owned())
}

/// `pageFill` on the owner's run socket. No answer is no answer: there is no other route for a run.
fn host(
    env: &Env,
    project: &str,
    section: &str,
    schema: &str,
    text: &str,
    dry: bool,
    err: &mut dyn Write,
) -> Result<Value, i32> {
    let mut body = Map::new();
    body.insert("project".to_owned(), json!(project));
    body.insert("section".to_owned(), json!(section));
    body.insert("schema".to_owned(), json!(schema));
    body.insert("blocksJson".to_owned(), json!(text));
    if dry {
        body.insert("dryRun".to_owned(), json!(true));
    }
    let Some(reply) = call_host_ask(env, "pageFill", &body, Duration::from_secs(HOST_WAIT_S))
    else {
        let _ = writeln!(
            err,
            "kith page: the host did not answer on this run's socket; nothing was filled (is kith serve running?)"
        );
        return Err(1);
    };
    // The host's own refusal (a bad field, a run that may not fill) has an `error` and no `code`.
    if reply.get("code").is_none() {
        let why = reply
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("the host refused the fill");
        let _ = writeln!(err, "kith page: {}", clean(why));
        return Err(1);
    }
    Ok(Value::Object(reply))
}

/// What the core said, and the exit code: 0 for `filled` and `checked`, 1 for the rest.
fn report(
    said: &Value,
    project: &str,
    section: &str,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let code = said["code"].as_str().unwrap_or("?");
    match code {
        "filled" => {
            let _ = writeln!(out, "filled {project}/{section} (rev {})", said["rev"]);
            0
        }
        "checked" => {
            let _ = writeln!(
                out,
                "checked {project}/{section}: it would be filled; nothing was written"
            );
            0
        }
        "refused" => {
            let _ = writeln!(err, "refused: the blocks break the section's rules");
            for r in said["refusals"].as_array().into_iter().flatten() {
                let at = r["index"]
                    .as_u64()
                    .map_or_else(String::new, |i| format!("block {i} "));
                let _ = writeln!(
                    err,
                    "  {at}{}: {} {}",
                    r["path"].as_str().unwrap_or_default(),
                    r["code"].as_str().unwrap_or("?"),
                    r["message"].as_str().unwrap_or_default()
                );
            }
            1
        }
        "stale" => {
            let now = said["schema"]
                .as_str()
                .map(|s| format!(" (the section's schema is now {s})"))
                .unwrap_or_default();
            let _ = writeln!(
                err,
                "stale: the page changed since the schema was read{now}; read it again with `kith page show {project} --schema --section {section}` and fill again"
            );
            1
        }
        "notBound" => {
            let _ = writeln!(
                err,
                "notBound: {project} has no kind (kith page bind {project} <kind>)"
            );
            1
        }
        "notFiller" => {
            let _ = writeln!(
                err,
                "notFiller: this run's agent is not the one the page is bound to fill {section}"
            );
            1
        }
        "tooLarge" => {
            let _ = writeln!(
                err,
                "tooLarge: the blocks are over {} KiB",
                FILL_MAX_BYTES / 1024
            );
            1
        }
        "files" => {
            let _ = writeln!(
                err,
                "files: a fill can't name files yet (an image, a thumb or a link's thumb)"
            );
            1
        }
        other => {
            let _ = writeln!(err, "{other}: {said}");
            1
        }
    }
}
