//! Service steps (design 2026-12-07-sandboxed-service-steps, package B): a role declares, in capabilities.yaml,
//!
//! ```text
//! steps: {notion: tools/links.py sync}
//! ```
//!
//! and `kith kernel steps run` runs that fixed program from the agent's PINNED snapshot, outside any sandbox, with only a fixed
//! environment plus the granted service's variables. The point: an agent that reads other people's posts (a codex run with the
//! network open) never has the service's secret in its sandbox, yet its role can still push and pull through the service.
//!
//! This file is the declaration (parsed by the verb and by `pkg`'s `problems()`, so a package that declares what the runner
//! would refuse never becomes a version); [`run`] is the runner (lock, process group, deadline), [`status`] what it leaves behind.

use std::path::{Component, Path};

#[cfg(unix)]
pub mod cli;
#[cfg(unix)]
pub mod run;
pub mod status;
#[cfg(unix)]
mod sys;

#[cfg(all(test, unix))]
mod tests;

/// One declared step: the service whose secret it gets, the program (a file under the package's `tools/`) and its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub service: String,
    /// Relative to the package folder, always `tools/...`.
    pub program: String,
    pub args: Vec<String>,
}

/// What `steps:` of a capabilities.yaml says: the steps that read, and one line for each that did not.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Declared {
    pub steps: Vec<Step>,
    pub errors: Vec<String>,
}

const FORM: &str =
    "capabilities.yaml: write steps as a one-line map, steps: {service: tools/program arg ...}";

/// `steps: {SERVICE: tools/PROGRAM ARG...}` of a capabilities.yaml (one entry per service, entries split on commas). The key at
/// the start of a line; a file without it declares nothing, and keys it does not know are not read.
pub fn declared(text: &str) -> Declared {
    let mut out = Declared::default();
    let Some(rest) = text.lines().find_map(|l| l.strip_prefix("steps:")) else {
        return out;
    };
    let body = rest
        .trim()
        .strip_prefix('{')
        .and_then(|r| r.split_once('}'))
        .map(|(b, _)| b);
    let Some(body) = body else {
        out.errors.push(FORM.to_owned());
        return out;
    };
    for entry in body.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        match entry_of(entry) {
            Ok(step) if out.steps.iter().any(|s| s.service == step.service) => {
                out.errors.push(format!(
                    "capabilities.yaml steps: {} is declared twice",
                    step.service
                ));
            }
            Ok(step) => out.steps.push(step),
            Err(why) => out.errors.push(format!("capabilities.yaml steps: {why}")),
        }
    }
    out
}

fn entry_of(entry: &str) -> Result<Step, String> {
    let Some((service, command)) = entry.split_once(':') else {
        return Err(format!("{entry:?} is not SERVICE: tools/PROGRAM"));
    };
    let service = service.trim();
    if !is_service(service) {
        return Err(format!("{service:?} is not a service name"));
    }
    let mut words = command.split_whitespace();
    let program = words.next().unwrap_or_default();
    if !program_ok(program) {
        return Err(format!(
            "{service}: the program {program:?} must be a file under the package's tools/"
        ));
    }
    let mut args = Vec::new();
    for a in words {
        if !arg_ok(a) {
            return Err(format!(
                "{service}: the argument {a:?} is not a literal (no ${{...}}, quotes or shell characters)"
            ));
        }
        args.push(a.to_owned());
    }
    Ok(Step {
        service: service.to_owned(),
        program: program.to_owned(),
        args,
    })
}

fn is_service(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && cs.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_'))
}

/// `tools/` and then a path of plain names: no `..`, no absolute path, nothing the shell or the secrets' `${}` expansion reads.
fn program_ok(p: &str) -> bool {
    let path = Path::new(p);
    let mut parts = path.components();
    parts.next() == Some(Component::Normal("tools".as_ref()))
        && parts.clone().next().is_some()
        && parts.all(|c| matches!(c, Component::Normal(_)))
        && p.chars().all(arg_char)
}

/// A literal argument: letters, digits and `_ . / : = @ % + -`. The secrets' own `${NAME}` would put a secret in argv, and a step has
/// no shell: anything else is not a literal.
fn arg_ok(a: &str) -> bool {
    !a.is_empty() && a.chars().all(arg_char)
}

fn arg_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/' | ':' | '=' | '@' | '%' | '+' | '-')
}

/// What `pkg`'s `problems()` says of a working copy's steps: unreadable declarations, a service that is not in `needs:`, a
/// program that is no file under `tools/` (a link out of it counts as outside).
pub fn problems(home: &Path, needs: &[String]) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(home.join("capabilities.yaml")) else {
        return vec![];
    };
    let Declared { steps, mut errors } = declared(&text);
    for s in &steps {
        if !needs.contains(&s.service) {
            errors.push(format!(
                "capabilities.yaml steps: {} is not in needs:",
                s.service
            ));
        }
        if program_in(home, &s.program).is_none() {
            errors.push(format!(
                "capabilities.yaml steps: {} is not a file under tools/",
                s.program
            ));
        }
    }
    errors
}

/// The real path of `program` when it is a file inside `<home>/tools`, links resolved.
pub fn program_in(home: &Path, program: &str) -> Option<std::path::PathBuf> {
    let tools = std::fs::canonicalize(home.join("tools")).ok()?;
    let real = std::fs::canonicalize(home.join(program)).ok()?;
    (real.starts_with(&tools) && real.is_file()).then_some(real)
}
