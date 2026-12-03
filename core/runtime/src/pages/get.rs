//! `page.get` and `page.glances`: what a project's page is now. The store is read under the lock and nothing else; the
//! kind's files are read after it. Data is shown only while the schema it was filled under equals the section's current one.

use std::collections::BTreeMap;

use kith_kernel::kinds::{Kind, Section};
use serde_json::{Value, json};

use super::{
    Binding, DEFAULT_KIND, Data, Where, filler, parse_or, project_of, read_binding, read_data,
};
use crate::error::Result;
use crate::wake::CoreLock;

/// `page.get {project}`.
pub(super) fn get(lock: &impl CoreLock, params: &Value, at: &Where) -> Result<Value> {
    let project = project_of(params)?;
    let (binding, rows) = lock.with_core(|c| {
        Ok((
            read_binding(c.conn(), project)?,
            read_data(c.conn(), project)?,
        ))
    })?;
    let full = binding.as_ref().map_or(DEFAULT_KIND, |b| b.kind.as_str());
    let loaded = super::load(at, full);
    let mut out = json!({
        "project": project,
        "bound": binding.is_some(),
        "kind": full,
        "rev": binding.as_ref().map_or(0, |b| b.rev),
        "inputs": binding.as_ref().map_or_else(|| json!({}), |b| parse_or(&b.inputs, json!({}))),
        "from": at.kinds_dir(),
        "sections": [],
    });
    if let Some(b) = &binding {
        out["at"] = json!(b.at);
        if let Some(agent) = &b.agent {
            out["agent"] = json!(agent);
        }
    }
    match loaded {
        Ok(kind) => {
            out["title"] = json!(kind.title);
            out["kindHash"] = json!(kind.hash);
            if let Some(when) = &kind.when {
                out["when"] = json!(when);
            }
            out["sections"] = Value::Array(
                kind.sections
                    .iter()
                    .map(|s| section(&kind, s, binding.as_ref(), &rows))
                    .collect(),
            );
        }
        // The default page never fails for want of its kind's file; a bound kind that won't load says why.
        Err(_) if binding.is_none() => {
            out["title"] = json!("Topics");
            out["kindHash"] = json!("");
        }
        Err(e) => {
            out["title"] = json!(full);
            out["kindHash"] = json!(binding.as_ref().map_or("", |b| b.kind_hash.as_str()));
            out["error"] = json!(e.to_string());
        }
    }
    Ok(out)
}

/// One section as the page shows it, with its data when the data's schema is the current one.
fn section(kind: &Kind, s: &Section, binding: Option<&Binding>, rows: &[Data]) -> Value {
    let schema = kind.schema(&s.id, filler(binding)).unwrap_or_default();
    let mut refresh = json!({"onOpen": s.refresh.on_open, "onChange": s.refresh.on_change});
    if let Some(cron) = &s.cron {
        refresh["cron"] = json!(cron);
    }
    let mut out = json!({
        "id": s.id,
        "title": s.title,
        "place": s.place.as_str(),
        "fill": {"agent": binding.and_then(|b| b.agent.as_deref()), "script": s.script},
        "audience": s.audience.as_str(),
        "refresh": refresh,
        "freshFor": s.fresh_for,
        "schema": schema,
    });
    if let Some(empty) = &s.empty {
        out["empty"] = json!(empty);
    }
    if let Some(d) = rows
        .iter()
        .find(|d| d.section == s.id && d.schema == schema)
    {
        let mut data = json!({
            "blocks": parse_or(&d.blocks, json!([])),
            "at": d.at,
            "filledBy": d.filled_by,
            "rev": d.rev,
        });
        if let Some(run) = &d.run {
            data["run"] = json!(run);
        }
        out["data"] = data;
    }
    out
}

/// `page.glances`: every binding with its glance section's blocks, for Work.
pub(super) fn glances(lock: &impl CoreLock, at: &Where) -> Result<Value> {
    let (bindings, rows) = lock.with_core(|c| {
        let conn = c.conn();
        let mut st = conn.prepare(
            "SELECT project, kind, agent, kind_hash, inputs, rev, at FROM project_pages ORDER BY project",
        )?;
        let bindings = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    Binding {
                        kind: r.get(1)?,
                        agent: r.get(2)?,
                        kind_hash: r.get(3)?,
                        inputs: r.get(4)?,
                        rev: r.get(5)?,
                        at: r.get(6)?,
                    },
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut st = conn.prepare(
            "SELECT project, section, schema, blocks, filled_by, run, rev, at FROM section_data",
        )?;
        let rows = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    Data {
                        section: r.get(1)?,
                        schema: r.get(2)?,
                        blocks: r.get(3)?,
                        filled_by: r.get(4)?,
                        run: r.get(5)?,
                        rev: r.get(6)?,
                        at: r.get(7)?,
                    },
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok((bindings, rows))
    })?;
    // Each distinct kind once, outside the lock.
    let mut kinds: BTreeMap<String, Option<Kind>> = BTreeMap::new();
    let pages: Vec<Value> = bindings
        .iter()
        .map(|(project, b)| {
            let kind = kinds
                .entry(b.kind.clone())
                .or_insert_with(|| super::load(at, &b.kind).ok());
            let glance = kind.as_ref().and_then(|k| {
                let s = k.sections.iter().find(|s| s.place.as_str() == "glance")?;
                let schema = k.schema(&s.id, filler(Some(b)))?;
                let (_, d) = rows
                    .iter()
                    .find(|(p, d)| p == project && d.section == s.id && d.schema == schema)?;
                Some(parse_or(&d.blocks, json!([])))
            });
            json!({
                "project": project,
                "kind": b.kind,
                "title": kind.as_ref().map_or(b.kind.as_str(), |k| k.title.as_str()),
                "glance": glance,
            })
        })
        .collect();
    Ok(json!({ "pages": pages }))
}
