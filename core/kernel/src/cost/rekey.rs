//! An agent's rename in the ledger (design 2026-12-01-agent-rename, "Disk"): the rows the old name made before the rename
//! took its new name, so a guest's monthly `spent` (read per agent name) carries over. Rows made after `at` stay: a later
//! agent under the old name must keep its own.

use std::path::Path;

use chrono::{DateTime, Utc};
use rusqlite::{Connection, TransactionBehavior, params};

use super::ledger;

/// `req.agent` and `runs.agent` named `old` with a time up to `at_ms` (ms since the epoch) take `new`. Returns how many rows
/// of each moved. No ledger is no rows. Running it again moves nothing more.
pub fn rekey_agent(
    machine: &Path,
    old: &str,
    new: &str,
    at_ms: i64,
) -> Result<(usize, usize), String> {
    let file = machine.join("cost.db");
    if !file.is_file() {
        return Ok((0, 0));
    }
    let at: DateTime<Utc> =
        DateTime::from_timestamp_millis(at_ms).ok_or_else(|| format!("{at_ms} is not a time"))?;
    // `req.ts` is the transcript's own stamp (`...T..:..:...mmmZ`), `runs.started` is kith's (`...T..:..:..`, UTC): each is
    // compared in its own shape, so "up to `at`" holds in both.
    let req_bound = at.format("%Y-%m-%dT%H:%M:%S.%3fZ").to_string();
    let run_bound = at.format("%Y-%m-%dT%H:%M:%S").to_string();
    let mut c = Connection::open(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    c.busy_timeout(ledger::WAIT).map_err(|e| e.to_string())?;
    let err = |e: rusqlite::Error| format!("{}: {e}", file.display());
    let c = c
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let req = c
        .execute(
            "update req set agent = ?2 where agent = ?1 and ts <= ?3",
            params![old, new, req_bound],
        )
        .map_err(err)?;
    let runs = c
        .execute(
            "update runs set agent = ?2 where agent = ?1 and started <= ?3",
            params![old, new, run_bound],
        )
        .map_err(err)?;
    // A subagent call is `kith:<agent>:...` (or `hq:<agent>:...`) in `req.agent`, which the ledger's view reads the agent from.
    let mut req = req;
    for prefix in ["kith:", "hq:"] {
        req += c
            .execute(
                "update req set agent = ?2 || substr(agent, length(?1) + 1)
                 where ts <= ?3 and (agent = ?1 or substr(agent, 1, length(?1) + 1) = ?1 || ':')",
                params![
                    format!("{prefix}{old}"),
                    format!("{prefix}{new}"),
                    req_bound
                ],
            )
            .map_err(err)?;
    }
    c.commit().map_err(err)?;
    Ok((req, runs))
}
