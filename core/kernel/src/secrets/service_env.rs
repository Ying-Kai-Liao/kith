//! The non-secret env of the services an agent opted into (`env_from: [svc]` in its capabilities.yaml), exported at launch for
//! a run that cannot ask the core for it itself (a Codex sandbox refuses every Unix socket, so `kith-auth env` fails there).
//!
//! What is exported is the spec's `mcp.env` names only: their spec values, an agent's own override of one of those names
//! (kith-auth `env`), the browser profile. A name the spec does not list is never exported, whatever the table holds (the
//! `env` writer takes any name and value, so a key pasted there must not reach the engine). Left out too: every variable
//! the spec lists in `secrets`, and every value that is a reference (`keychain:`, `op:`, `env-file:`, `env:`). Nothing is resolved and nothing is created on disk: a pure read of the
//! tables and the spec files. `$VAR` expands only from a fixed set (the agent, the paths, the browser), never from the
//! launcher's environment.

use serde_json::{Map, Value};

use super::authority::Authority;
use super::session::{Env, Session, drives, expanduser, expandvars};
use super::{Ctx, R, arr, die, get, is_owner, truthy};

/// What the launch exports and what it says on stderr (a service left out, and why).
#[derive(Debug, Default)]
pub struct ServiceEnv {
    pub vars: Vec<(String, String)>,
    pub notes: Vec<String>,
}

/// A value that names where a secret lives, not a setting.
fn is_reference(v: &str) -> bool {
    let v = v.trim_start();
    ["keychain:", "op:", "env-file:", "env:"]
        .iter()
        .any(|p| v.starts_with(p))
}

/// The variables a value may name, and nothing from the launcher's environment.
fn fixed_env(s: &Session<'_>, agent: &str) -> Env {
    let mut fixed = Env::new();
    if let Some(h) = s.env.get("HOME") {
        fixed.insert("HOME".to_owned(), h.clone());
    }
    fixed.insert("KITH_AGENT".to_owned(), agent.to_owned());
    for (k, v) in s.paths.entries() {
        if k.starts_with("KITH_") {
            fixed.insert(k, v.to_string_lossy().into_owned());
        }
    }
    crate::launch::assemble::sync_env(&mut fixed);
    fixed
}

/// The non-secret env of one service, or why it has none: not granted, no spec, a browser it can't drive.
fn one(s: &Session<'_>, agent: &str, svc: &str) -> R<Vec<(String, String)>> {
    s.grant_for(agent, svc)?;
    let spec = s.service(svc, Some(agent))?;
    let mut fixed = fixed_env(s, agent);
    let can = get(&spec, "browsers");
    if truthy(can) {
        let (name, browser, folder) = s.browser_profile(agent)?;
        // a new profile starts in the service's first browser
        let browser = browser
            .or_else(|| can.get(0).and_then(Value::as_str).map(str::to_owned))
            .unwrap_or_default();
        if !drives(can, &browser) {
            return die(format!(
                "{svc} can't drive {browser}, the browser of {name}"
            ));
        }
        fixed.insert("KITH_BROWSER".to_owned(), browser);
        fixed.insert(
            "KITH_BROWSER_PROFILE".to_owned(),
            folder.to_string_lossy().into_owned(),
        );
        crate::launch::assemble::sync_env(&mut fixed);
    }
    let secrets: Vec<&str> = arr(get(&spec, "secrets"))
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let mut env = match get(get(&spec, "mcp"), "env") {
        Value::Object(o) => o.clone(),
        _ => Map::new(),
    };
    if let Value::Object(own) = get(get(get(s.auth, "env"), agent), svc) {
        for (k, v) in own {
            if env.contains_key(k) {
                env.insert(k.clone(), v.clone());
            }
        }
    }
    let mut out = Vec::new();
    for (k, v) in env {
        let Value::String(v) = v else { continue };
        if secrets.contains(&k.as_str()) || is_reference(&v) {
            continue;
        }
        let v = expandvars(&fixed, &expanduser(&fixed, &v));
        // a name that did not resolve, or that expanded into a reference, is no setting
        if v.contains('$') || is_reference(&v) {
            continue;
        }
        out.push((k, v));
    }
    out.sort();
    Ok(out)
}

/// Where a launch records the names it exported, so a run that launches another (a nested kith) can take them back out.
pub const MARK: &str = "KITH_SERVICE_ENV";

/// Puts the exported variables into a launch's environment; a name that is already set (non-empty) stays as it is. Every
/// launch calls it, owner or not and `vars` empty or not: first it removes what an enclosing launch exported (named in
/// [`MARK`]), so a nested run never keeps another agent's service settings, then it records the names it set itself.
pub fn apply(env: &mut Env, vars: Vec<(String, String)>) {
    let mark = env.remove(MARK).or_else(|| env.remove("HQ_SERVICE_ENV"));
    env.remove("HQ_SERVICE_ENV");
    for k in mark.iter().flat_map(|m| m.split(',')) {
        env.remove(k);
    }
    let mut set = Vec::new();
    for (k, v) in vars {
        if env.get(&k).is_none_or(String::is_empty) {
            env.insert(k.clone(), v);
            set.push(k);
        }
    }
    if !set.is_empty() {
        env.insert(MARK.to_owned(), set.join(","));
    }
}

/// The variables to export for `agent`'s owner launch: for each service in `env_from` that is also in `needs` and granted.
/// `env` is the launcher's environment (where the home and the paths come from; its values are never copied into a setting).
/// A core that does not answer is no export and one note, never a failed launch.
pub fn service_env(c: &Ctx, env: &Env, agent: &str) -> ServiceEnv {
    let mut made = ServiceEnv::default();
    let tables = match Authority::open(c).and_then(|a| a.tables()) {
        Ok(t) => t,
        Err(d) => {
            made.notes.push(format!(
                "kith: {agent}: no service env this run (kith-auth: {})",
                d.msg
            ));
            return made;
        }
    };
    let s = Session::new(c, &tables, env.clone());
    if !c.agent_exists(agent) || !is_owner(s.auth, &s.acting()) {
        return made;
    }
    let needs = s.needs(agent);
    for svc in s.env_from(agent).into_iter().filter(|n| needs.contains(n)) {
        match one(&s, agent, &svc) {
            Ok(vars) => made.vars.extend(vars),
            Err(d) => made
                .notes
                .push(format!("kith: {agent}: {svc} env left out: {}", d.msg)),
        }
    }
    made
}
