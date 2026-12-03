//! `page.fill`: one section's blocks, written under the schema they were checked against (design p2, section 2).
//!
//! Two short claim transactions with the kind's files read between them: lock 1 reads the binding, the kind is loaded
//! and the blocks checked outside the lock, lock 2 re-reads the binding (a rebind in between makes the fill `stale`) and
//! writes. Every refusal of a fill is an answer `{ok: false, code, ...}`; only a real fault is an error.

use kith_api::Principal;
use kith_kernel::kinds::{self, FILL_MAX_BYTES};
use rusqlite::params;
use serde_json::{Value, json};

use super::{Where, filler, flag, now_ms, opt_text, project_of, read_binding, said, text};
use crate::error::{Error, Result};
use crate::wake::CoreLock;

/// Rows no fill has touched for this long, and that the loaded kind no longer shows, are dropped.
const KEEP_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// `page.fill`. `between` runs after lock 1 and before lock 2 (a test makes a rebind there).
pub(super) fn fill(
    lock: &impl CoreLock,
    who: Principal,
    params_in: &Value,
    at: &Where,
    between: &dyn Fn(),
) -> Result<Value> {
    let project = project_of(params_in)?;
    let section = text(params_in, "section")?;
    let schema = text(params_in, "schema")?;
    let blocks_json = params_in
        .get("blocksJson")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            Error::BadParams("kith-core: blocksJson is the JSON text of a list".into())
        })?;
    let dry = flag(params_in, "dryRun")?;
    // The Host carries the run's agent and id; the Owner is nobody's run and may carry neither.
    let (agent, run) = (opt_text(params_in, "agent")?, opt_text(params_in, "run")?);
    let filled_by = match (who, agent, run) {
        (Principal::Host, Some(agent), Some(run)) => (agent.to_owned(), Some(run.to_owned())),
        (Principal::Host, _, _) => {
            return Err(Error::BadParams(
                "kith-core: page.fill from the host needs the run's agent and run".into(),
            ));
        }
        (_, None, None) => ("owner".to_owned(), None),
        _ => {
            return Err(Error::BadParams(
                "kith-core: page.fill from the owner takes no agent or run".into(),
            ));
        }
    };
    // Before anything parses it.
    if blocks_json.len() > FILL_MAX_BYTES {
        return Ok(said(
            "tooLarge",
            json!({"max": FILL_MAX_BYTES, "bytes": blocks_json.len()}),
        ));
    }
    let raw: Value = match serde_json::from_str(blocks_json) {
        Ok(v) => v,
        Err(e) => {
            return Ok(refused(&[json!({
                "index": null, "path": "", "code": "BadJson", "message": format!("not JSON: {e}"),
            })]));
        }
    };
    // Lock 1: the binding, read only.
    let Some(seen) = lock.with_core(|c| read_binding(c.conn(), project))? else {
        return Ok(said("notBound", json!({})));
    };
    between();
    // Outside the lock: the kind, the section's current schema, who may fill, and the blocks.
    let kind = match super::load(at, &seen.kind) {
        Ok(k) => k,
        Err(e) => return Ok(said("stale", json!({"error": e.to_string()}))),
    };
    let Some(sec) = kind.section(section) else {
        return Ok(said(
            "stale",
            json!({"error": "no such section in the kind"}),
        ));
    };
    let current = kind
        .schema(section, filler(Some(&seen)))
        .unwrap_or_default();
    if current != schema {
        return Ok(said("stale", json!({"schema": current})));
    }
    if matches!(who, Principal::Host) && seen.agent.as_deref() != agent {
        return Ok(said("notFiller", json!({})));
    }
    let blocks = match sec.validate(&raw) {
        Ok(b) => b,
        Err(refusals) => {
            let lines: Vec<Value> = refusals
                .iter()
                .map(|r| {
                    json!({
                        "index": r.index, "path": r.path, "code": r.code.as_str(), "message": r.message,
                    })
                })
                .collect();
            return Ok(refused(&lines));
        }
    };
    let files = kith_blocks::files(&blocks);
    if !files.is_empty() {
        return Ok(said("files", json!({"files": files})));
    }
    let twin = kith_blocks::twin_all(&blocks);
    if dry {
        return Ok(json!({"ok": true, "code": "checked", "twin": twin}));
    }
    let stored = kinds::canonical(&Value::Array(
        blocks.iter().map(kith_blocks::Block::to_value).collect(),
    ));
    let shown: Vec<(String, String)> = kind
        .sections
        .iter()
        .filter_map(|s| Some((s.id.clone(), kind.schema(&s.id, filler(Some(&seen)))?)))
        .collect();
    // Lock 2: the binding must be the one lock 1 saw, then the write and the sweep of what no page shows.
    let done = lock.with_core(|c| {
        let tx = c.claim_tx()?;
        if read_binding(&tx, project)?.as_ref() != Some(&seen) {
            return Ok(None);
        }
        let now = now_ms();
        tx.execute(
            "INSERT INTO section_data (project, section, schema, blocks, filled_by, run, rev, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7)
             ON CONFLICT (project, section) DO UPDATE SET schema = excluded.schema, blocks = excluded.blocks,
               filled_by = excluded.filled_by, run = excluded.run, rev = section_data.rev + 1, at = excluded.at",
            params![project, section, schema, stored, filled_by.0, filled_by.1, now],
        )?;
        let rev: i64 = tx.query_row(
            "SELECT rev FROM section_data WHERE project = ?1 AND section = ?2",
            params![project, section],
            |r| r.get(0),
        )?;
        sweep(&tx, project, now, &shown)?;
        tx.commit()?;
        Ok(Some((rev, now)))
    })?;
    let Some((rev, now)) = done else {
        return Ok(said("stale", json!({"error": "the page was bound again"})));
    };
    Ok(json!({"ok": true, "code": "filled", "rev": rev, "at": now, "twin": twin}))
}

fn refused(lines: &[Value]) -> Value {
    said("refused", json!({"refusals": lines}))
}

/// Drops this project's rows older than 30 days that the loaded kind does not show (another section, or another schema).
pub(super) fn sweep(
    tx: &rusqlite::Connection,
    project: &str,
    now: i64,
    shown: &[(String, String)],
) -> Result<()> {
    let mut st =
        tx.prepare("SELECT section, schema FROM section_data WHERE project = ?1 AND at < ?2")?;
    let old = st
        .query_map(params![project, now - KEEP_MS], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    for row in old.iter().filter(|row| !shown.contains(row)) {
        tx.execute(
            "DELETE FROM section_data WHERE project = ?1 AND section = ?2",
            params![project, row.0],
        )?;
    }
    Ok(())
}
