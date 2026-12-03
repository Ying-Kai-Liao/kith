//! `page.bind`: a project takes a work kind (the owner's alone in P2; a card comes with proposals). `kith/topics` is the
//! default kind, so binding it removes the row. Everything that reads a file (projects.json, the kind, the agents
//! folder) is read before the lock; the write is one claim transaction.

use std::collections::BTreeMap;

use kith_kernel::kinds::{self, Kind};
use rusqlite::params;
use serde_json::{Value, json};

use super::{DEFAULT_KIND, Where, flag, now_ms, opt_text, read_binding, text};
use crate::error::{Error, Result};
use crate::wake::CoreLock;

/// All the inputs of a bind, as one text.
const INPUTS_MAX_BYTES: usize = 4 * 1024;

/// `page.bind {project, kind, agent?, inputs?, dryRun?}`.
pub(super) fn bind(lock: &impl CoreLock, params_in: &Value, at: &Where) -> Result<Value> {
    let named = text(params_in, "project")?;
    let full = text(params_in, "kind")?;
    let agent = opt_text(params_in, "agent")?;
    let dry = flag(params_in, "dryRun")?;
    let project = resolve(at, named)?;
    let kind =
        super::load(at, full).map_err(|e| Error::Refused(format!("kith-core: {full}: {e}")))?;
    check_agent(at, &kind, agent)?;
    let inputs = check_inputs(&kind, params_in.get("inputs"))?;
    let sections: Vec<&str> = kind.sections.iter().map(|s| s.id.as_str()).collect();
    let say = |rev: i64| {
        json!({
            "ok": true, "project": project, "kind": full, "rev": rev, "sections": sections, "jobs": [],
        })
    };
    if dry {
        let rev = lock
            .with_core(|c| read_binding(c.conn(), &project))?
            .map_or(0, |b| b.rev);
        let mut said = say(if full == DEFAULT_KIND { 0 } else { rev + 1 });
        said["dryRun"] = json!(true);
        return Ok(said);
    }
    let stored_inputs = kinds::canonical(&Value::Object(inputs.into_iter().collect()));
    // What the new kind shows: the old rows of anything else are swept in the same transaction.
    let shown: Vec<(String, String)> = kind
        .sections
        .iter()
        .filter_map(|s| Some((s.id.clone(), kind.schema(&s.id, agent.unwrap_or(""))?)))
        .collect();
    let rev = lock.with_core(|c| {
        let tx = c.claim_tx()?;
        let old = read_binding(&tx, &project)?;
        if full == DEFAULT_KIND {
            tx.execute("DELETE FROM project_pages WHERE project = ?1", [&project])?;
            super::fill::sweep(&tx, &project, now_ms(), &shown)?;
            tx.commit()?;
            return Ok(0);
        }
        let rev = old.as_ref().map_or(1, |b| b.rev + 1);
        let prev = old.as_ref().map(|b| {
            json!({
                "kind": b.kind, "agent": b.agent, "kindHash": b.kind_hash,
                "inputs": super::parse_or(&b.inputs, json!({})), "rev": b.rev, "at": b.at,
            })
            .to_string()
        });
        tx.execute(
            "INSERT INTO project_pages (project, kind, agent, kind_hash, inputs, rev, prev, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT (project) DO UPDATE SET kind = excluded.kind, agent = excluded.agent,
               kind_hash = excluded.kind_hash, inputs = excluded.inputs, rev = excluded.rev,
               prev = excluded.prev, at = excluded.at",
            params![
                project,
                full,
                agent,
                kind.hash,
                stored_inputs,
                rev,
                prev,
                now_ms()
            ],
        )?;
        super::fill::sweep(&tx, &project, now_ms(), &shown)?;
        tx.commit()?;
        Ok(rev)
    })?;
    Ok(say(rev))
}

/// The id the name stands for in projects.json.
fn resolve(at: &Where, name: &str) -> Result<String> {
    match kith_kernel::project::lookup(&at.state, name) {
        Ok(Some(id)) => Ok(id),
        Ok(None) => Err(Error::Refused(format!(
            "kith-core: {name} is no project here (see `kith project`)"
        ))),
        Err(why) => Err(Error::Refused(format!("kith-core: {why}"))),
    }
}

/// `agent` is for a kind with sections an agent fills, and must be a folder under the agents root.
fn check_agent(at: &Where, kind: &Kind, agent: Option<&str>) -> Result<()> {
    let needs = !kind.sections.is_empty();
    match (needs, agent) {
        (true, None) => Err(Error::Refused(format!(
            "kith-core: {} has sections an agent fills: say which agent with --agent",
            kind.full_name()
        ))),
        (false, Some(_)) => Err(Error::Refused(format!(
            "kith-core: {} has no sections an agent fills: no agent is given",
            kind.full_name()
        ))),
        (true, Some(a)) => {
            let plain = a.len() <= 64
                && a.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
                && a.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
            if plain && at.agents.join(a).is_dir() {
                Ok(())
            } else {
                Err(Error::Refused(format!(
                    "kith-core: {a} is not an agent here (no folder in the agents folder)"
                )))
            }
        }
        (false, None) => Ok(()),
    }
}

/// The inputs as the kind takes them: required ones present, defaults filled, `maxChars` and `pattern` held, no id the
/// kind doesn't know, and 4 KiB in all.
fn check_inputs(kind: &Kind, given: Option<&Value>) -> Result<BTreeMap<String, Value>> {
    let given: BTreeMap<&str, &str> = match given {
        None | Some(Value::Null) => BTreeMap::new(),
        Some(Value::Object(m)) => m
            .iter()
            .map(|(k, v)| {
                v.as_str()
                    .map(|s| (k.as_str(), s))
                    .ok_or_else(|| Error::BadParams(format!("kith-core: input {k} is text")))
            })
            .collect::<Result<_>>()?,
        Some(_) => {
            return Err(Error::BadParams(
                "kith-core: inputs is a map of text".into(),
            ));
        }
    };
    let size: usize = given.iter().map(|(k, v)| k.len() + v.len()).sum();
    if size > INPUTS_MAX_BYTES {
        return Err(Error::Refused(format!(
            "kith-core: the inputs are over {INPUTS_MAX_BYTES} bytes"
        )));
    }
    if let Some(unknown) = given
        .keys()
        .find(|k| !kind.inputs.iter().any(|i| i.id == **k))
    {
        return Err(Error::Refused(format!(
            "kith-core: {} has no input {unknown}",
            kind.full_name()
        )));
    }
    let mut out = BTreeMap::new();
    for i in &kind.inputs {
        let value = given
            .get(i.id.as_str())
            .map(|s| (*s).to_owned())
            .filter(|s| !s.is_empty())
            .or_else(|| i.default.clone());
        let Some(value) = value else {
            if i.required {
                return Err(Error::Refused(format!(
                    "kith-core: {} needs {} ({}): --input {}=...",
                    kind.full_name(),
                    i.id,
                    i.label,
                    i.id
                )));
            }
            continue;
        };
        if value.chars().count() > i.max_chars {
            return Err(Error::Refused(format!(
                "kith-core: input {} is over {} characters",
                i.id, i.max_chars
            )));
        }
        if i.pattern.is_some_and(|p| !p.matches(&value)) {
            return Err(Error::Refused(format!(
                "kith-core: input {} is not a {} ({})",
                i.id,
                i.pattern.map_or("", kinds::Pattern::as_str),
                i.label
            )));
        }
        out.insert(i.id.clone(), Value::String(value));
    }
    Ok(out)
}
