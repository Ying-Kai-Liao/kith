//! `kith page show|bind|fill` (design p2, section 3): a thin client of the core's `page.*` rows. The core decides everything
//! (what a kind is, what a fill may hold, who may fill); this reads arguments, sends one call and prints the answer.
//!
//! Like `rename`, the crate never reaches the owner socket: the program passes a [`Call`]. A fill is the one verb that picks
//! its route from the environment (see [`fill`]).
//!
//! `kith page show <project> [--section S] [--json | --schema]`
//! `kith page bind <project> <kind> [--agent A] [--input k=v]... [--dry-run] [--json]`
//! `kith page fill <project> <section> --schema S (--json - | --file PATH) [--dry-run]`
//!
//! Exit 0 done (`filled` or `checked` for a fill), 1 the core or the host refused or did not answer, 2 usage.

use std::io::{Read, Write};

use serde_json::{Map, Value, json};

use crate::permit::Env;
use crate::wake::{Call, Fail};

mod fill;
mod show;
#[cfg(test)]
mod tests;

const USAGE: &str = "usage: kith page show <project> [--section S] [--json | --schema]   a project's page: its kind, sections, schemas and data
       kith page bind <project> <kind> [--agent A] [--input k=v]... [--dry-run] [--json]   give a project a kind (kith/topics: back to the default page)
       kith page fill <project> <section> --schema S (--json - | --file PATH) [--dry-run]   fill one section with a JSON list of blocks (at most 32 KiB)";

/// What is said when the running core has no `page.*` rows.
const TOO_OLD: &str =
    "this Mac's core has no project pages yet (update kith, then kith serve restart)";

/// `kith page ARGS...`; the exit code. `env` is the caller's environment and `input` its stdin, which only a fill reads.
pub fn run(
    args: &[String],
    env: &Env,
    call: &Call,
    input: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let Some((verb, rest)) = args.split_first() else {
        return usage(err, "a verb is needed");
    };
    let opts = match Opts::parse(verb, rest) {
        Ok(o) => o,
        Err(why) if why.is_empty() => {
            let _ = writeln!(out, "{USAGE}");
            return 0;
        }
        Err(why) => return usage(err, &why),
    };
    match verb.as_str() {
        "show" => show::run(&opts, call, out, err),
        "bind" => bind(&opts, call, out, err),
        "fill" => fill::run(&opts, env, call, input, out, err),
        "-h" | "--help" => {
            let _ = writeln!(out, "{USAGE}");
            0
        }
        v => usage(err, &format!("unknown verb {v}")),
    }
}

/// The words and flags of one verb. Which flags a verb takes is its own check.
#[derive(Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one switch per command-line flag"
)]
pub(crate) struct Opts {
    pub words: Vec<String>,
    pub json: bool,
    /// `--json` followed by `-`: the fill's blocks come from stdin.
    pub stdin: bool,
    pub schema_only: bool,
    pub dry: bool,
    pub section: Option<String>,
    pub schema: Option<String>,
    pub file: Option<String>,
    pub agent: Option<String>,
    pub inputs: Vec<(String, String)>,
}

impl Opts {
    /// `Err("")` is a request for help.
    /// `--schema` is a switch of `show` (print one section's schema) and takes a value in `fill` (what the blocks are for).
    fn parse(verb: &str, args: &[String]) -> Result<Self, String> {
        let mut o = Self::default();
        let mut it = args.iter().peekable();
        let value = |flag: &str, it: &mut std::iter::Peekable<std::slice::Iter<String>>| {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        while let Some(a) = it.next() {
            match a.as_str() {
                // `--json -` reads a fill's blocks from stdin; everywhere else `--json` is the output form.
                "--json" if it.peek().is_some_and(|n| n.as_str() == "-") => {
                    it.next();
                    o.stdin = true;
                }
                "--json" => o.json = true,
                "--schema" if verb == "fill" => o.schema = Some(value("--schema", &mut it)?),
                "--schema" => o.schema_only = true,
                "--dry-run" => o.dry = true,
                "--section" => o.section = Some(value("--section", &mut it)?),
                "--file" => o.file = Some(value("--file", &mut it)?),
                "--agent" => o.agent = Some(value("--agent", &mut it)?),
                // The router passes its own kernel folder; the core reads kinds from its own, so it is of no use here.
                "--kernel" => {
                    value("--kernel", &mut it)?;
                }
                "--input" => {
                    let kv = value("--input", &mut it)?;
                    let (k, v) = kv
                        .split_once('=')
                        .filter(|(k, _)| !k.is_empty())
                        .ok_or("--input is id=value")?;
                    o.inputs.push((k.to_owned(), v.to_owned()));
                }
                "-h" | "--help" => return Err(String::new()),
                f if f.starts_with("--") => return Err(format!("unrecognized argument {f}")),
                w => o.words.push(w.to_owned()),
            }
        }
        Ok(o)
    }
}

pub(crate) fn usage(err: &mut dyn Write, why: &str) -> i32 {
    let _ = writeln!(err, "kith page: {why}\n{USAGE}");
    2
}

/// One call of the core, or the exit code and what was said about why there is no answer.
pub(crate) fn ask(
    call: &Call,
    method: &str,
    params: &Value,
    err: &mut dyn Write,
) -> Result<Value, i32> {
    match call(method, params) {
        Ok(v) => Ok(v),
        Err(Fail::Refused(why)) => {
            let _ = writeln!(err, "kith page: {}", clean(&why));
            Err(1)
        }
        Err(Fail::NoAnswer(why)) => {
            let _ = writeln!(
                err,
                "kith page: the core did not answer ({why}); is `kith serve` running?"
            );
            Err(1)
        }
    }
}

/// A refusal as a person reads it: the core's prefixes dropped, and a core that does not know the row said plainly.
pub(crate) fn clean(why: &str) -> String {
    let lower = why.to_lowercase();
    if lower.contains("no method") || lower.contains("no such method") {
        return TOO_OLD.to_owned();
    }
    why.trim_start_matches("kith-core: ").to_owned()
}

fn bind(o: &Opts, call: &Call, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let [project, kind] = &o.words[..] else {
        return usage(err, "bind takes a project and a kind");
    };
    if o.stdin || o.schema_only || o.schema.is_some() || o.file.is_some() || o.section.is_some() {
        return usage(err, "bind takes --agent, --input, --dry-run and --json");
    }
    let mut params = json!({"project": project, "kind": kind});
    if let Some(a) = &o.agent {
        params["agent"] = json!(a);
    }
    if !o.inputs.is_empty() {
        let inputs: Map<String, Value> = o
            .inputs
            .iter()
            .map(|(k, v)| (k.clone(), json!(v)))
            .collect();
        params["inputs"] = Value::Object(inputs);
    }
    if o.dry {
        params["dryRun"] = json!(true);
    }
    let said = match ask(call, "page.bind", &params, err) {
        Ok(v) => v,
        Err(code) => return code,
    };
    if o.json {
        let _ = writeln!(out, "{said}");
        return 0;
    }
    let id = said["project"].as_str().unwrap_or(project);
    let kind = said["kind"].as_str().unwrap_or(kind);
    let sections: Vec<&str> = said["sections"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if o.dry {
        let _ = writeln!(out, "Dry run: nothing was changed.");
    }
    if kind == "kith/topics" {
        let _ = writeln!(out, "{id} shows its topics again (no kind bound).");
    } else {
        let _ = writeln!(
            out,
            "{id} is bound to {kind} (rev {}); sections: {}",
            said["rev"],
            sections.join(", ")
        );
    }
    0
}
