//! Stops one person's scheduled work on one agent, when their right to routines there ends (`authority/routines.rs`
//! `stop_lost`), inside the authority write's own transaction. Narrower than `claims::revoke_person`: only turns with
//! source `schedule`, only this pair; their chat, the owner's and others' schedules stay.

use rusqlite::{Transaction, params};

use super::claims::{REAPED, stop_in};
use crate::accounts::failover::OUT_OF_USAGE;
use crate::error::Result;

/// `claims.end_reason` of a run stopped here. It is a kill to `kill_resend`, which sends the signal until the process is
/// gone, also after a restart.
pub(crate) const REASON: &str = "share_off";

/// The pair's scheduled turns. `?1` the agent, `?2` every id the person has had, as a JSON array.
const PAIR: &str = "SELECT t.id FROM turns t JOIN conversations v ON v.id = t.conversation
    WHERE v.agent = ?1 AND t.source = 'schedule' AND t.person IN (SELECT value FROM json_each(?2))";

/// Queued and parked turns are cancelled; a claim with no process ends (a later attach fails); one with a process goes to
/// `ending`. Turns that are over stay as they are. Safe to repeat.
pub(crate) fn stop(tx: &Transaction<'_>, agent: &str, ids: &[String], now: i64) -> Result<()> {
    // First, while the turns still say which agent names the runs had.
    crate::asks::end_scheduled_in(tx, agent, ids, now)?;
    let ids = serde_json::Value::from(ids).to_string();
    tx.execute(
        &format!(
            "UPDATE turns SET state = 'cancelled', parked_reason = NULL, parked_at = NULL, finished_at = ?3
             WHERE id IN ({PAIR}) AND state IN ('queued', 'parked')"
        ),
        params![agent, ids, now],
    )?;
    tx.execute(
        &format!(
            "UPDATE claims SET state = 'ended', ended_at = ?3, end_reason = '{REASON}'
             WHERE state = 'queued' AND turn IN ({PAIR})"
        ),
        params![agent, ids, now],
    )?;
    let live: Vec<(i64, Option<String>)> = {
        let mut st = tx.prepare(&format!(
            "SELECT claim_id, end_reason FROM claims
             WHERE state IN ('claimed', 'running', 'ending')
               AND (turn IN ({PAIR})
                    OR claim_id IN (SELECT claim_id FROM turns WHERE claim_id IS NOT NULL AND id IN ({PAIR})))"
        ))?;
        st.query_map(params![agent, ids], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<std::result::Result<_, _>>()?
    };
    for (claim, was) in live {
        stop_in(tx, claim, REASON, false, now)?;
        // Already `ending` from a report (done, exit, out of usage): that reason is no kill, so the re-send would skip
        // this process after a lost signal. A run that said `done` keeps a `done` turn.
        let n = tx.execute(
            "UPDATE claims SET end_reason = ?2 WHERE claim_id = ?1 AND state = 'ending'
               AND (end_reason IS NULL OR end_reason IN ('done', 'exit', ?3))",
            params![claim, REASON, OUT_OF_USAGE],
        )?;
        if n == 1 {
            tx.execute(
                "UPDATE turns SET state = ?2, finished_at = ?3 WHERE claim_id = ?1 AND state IN ('claimed', 'running')",
                params![
                    claim,
                    if was.as_deref() == Some("done") {
                        "done"
                    } else {
                        "cancelled"
                    },
                    now
                ],
            )?;
        }
    }
    // A turn the reaper left running under the claim it ended is not live above; a late `exit` would queue it again.
    tx.execute(
        &format!(
            "UPDATE turns SET state = 'cancelled', finished_at = ?3
             WHERE id IN ({PAIR}) AND state IN ('claimed', 'running')
               AND claim_id IN (SELECT claim_id FROM claims WHERE state = 'ended' AND kind = 'turn' AND end_reason = ?4)"
        ),
        params![agent, ids, now, REAPED],
    )?;
    Ok(())
}
