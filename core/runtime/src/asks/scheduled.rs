//! What a person's scheduled runs asked of other agents, ended with them (`conversations/share_off.rs`). Not by person:
//! their app chat asks as the same person, and goes on. A scheduled run is told apart by what its asks record of the
//! caller: `KITH_VIA=schedule`, which every launch of a scheduled turn sets, with the run's agent and person.

use std::collections::BTreeSet;

use kith_kernel::secrets;
use rusqlite::{Connection, Transaction, params};

use super::{Ask, EndReq, end_tree_in, load_all};
use crate::authority;
use crate::conversations::share_off::REASON;
use crate::error::{Error, Result};
use crate::wake;

const VIA: &str = "schedule";

/// Every name the agent had when one of these people's scheduled turns ran on it: an ask keeps the name the run had,
/// and a rename moves the conversation, whose id (`schedule:<agent>:<job>:<engine>`) keeps it too.
fn agent_names(conn: &Connection, agent: &str, ids: &str) -> Result<BTreeSet<String>> {
    let mut st = conn.prepare(
        "SELECT DISTINCT v.id FROM turns t JOIN conversations v ON v.id = t.conversation
         WHERE v.agent = ?1 AND t.source = 'schedule' AND t.person IN (SELECT value FROM json_each(?2))",
    )?;
    let conversations = st
        .query_map(params![agent, ids], |r| r.get::<_, String>(0))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut names: BTreeSet<String> = conversations
        .iter()
        .filter_map(|c| c.strip_prefix("schedule:")?.split(':').next())
        .map(str::to_owned)
        .collect();
    names.insert(agent.to_owned());
    Ok(names)
}

/// The asks those runs opened, of a run that is over too, and what was asked from within them: by `parent` (which
/// [`end_tree_in`] follows) and, where a run has no ask id to hand on (a person's helper), by the session it asked from.
fn roots(asks: &[Ask], names: &BTreeSet<String>, ids: &[String]) -> Vec<String> {
    let theirs = |a: &Ask| a.caller_person.as_ref().is_some_and(|p| ids.contains(p));
    let mut hit: BTreeSet<&str> = asks
        .iter()
        .filter(|a| {
            theirs(a)
                && a.caller_via.as_deref() == Some(VIA)
                && a.caller_agent.as_ref().is_some_and(|n| names.contains(n))
        })
        .map(|a| a.id.as_str())
        .collect();
    loop {
        let sessions: BTreeSet<&str> = asks
            .iter()
            .filter(|a| hit.contains(a.id.as_str()))
            .flat_map(|a| [&a.reply_session, &a.conversation, &a.session])
            .filter_map(|s| s.as_deref())
            .filter(|s| !s.is_empty())
            .collect();
        let more: Vec<&str> = asks
            .iter()
            .filter(|a| {
                !hit.contains(a.id.as_str())
                    && (a.parent.as_deref().is_some_and(|p| hit.contains(p))
                        || (theirs(a)
                            && a.reply_session
                                .as_deref()
                                .is_some_and(|s| sessions.contains(s))))
            })
            .map(|a| a.id.as_str())
            .collect();
        if more.is_empty() {
            return hit.into_iter().map(str::to_owned).collect();
        }
        hit.extend(more);
    }
}

/// Ends them and withdraws the wakes they are owed, inside the caller's transaction. The claims go to `ending` with a
/// reason the kill re-send signals until the process is gone.
pub(crate) fn end_scheduled_in(
    tx: &Transaction<'_>,
    agent: &str,
    ids: &[String],
    now: i64,
) -> Result<()> {
    let names = agent_names(tx, agent, &serde_json::Value::from(ids).to_string())?;
    let roots = roots(&load_all(tx)?, &names, ids);
    if roots.is_empty() {
        return Ok(());
    }
    let ended = end_tree_in(
        tx,
        &EndReq {
            roots: &roots,
            ..EndReq::default()
        },
        now,
    )?;
    wake::withdraw_owed_in(tx, now, &ended.sessions, &[])?;
    Ok(())
}

/// A stopped run whose process is not gone yet asks for nothing more: what it opened now would outlive the stop.
pub(super) fn refuse_stopped_run(
    tx: &Transaction<'_>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<()> {
    if env("KITH_VIA").as_deref() != Some(VIA) {
        return Ok(());
    }
    let (Some(agent), Some(person)) = (env("KITH_AGENT"), env("KITH_PERSON")) else {
        return Ok(());
    };
    // The run keeps the ids it was started with; a rename of the person or the agent since then moves the tables, and
    // the conversation id keeps the agent's old name.
    let mut st = tx.prepare(
        "SELECT t.person, v.agent, v.id FROM claims c JOIN turns t ON t.claim_id = c.claim_id
           JOIN conversations v ON v.id = t.conversation
         WHERE c.state = 'ending' AND c.end_reason = ?1 AND t.source = 'schedule'",
    )?;
    let dying: Vec<(String, String, String)> = st
        .query_map([REASON], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<std::result::Result<_, _>>()?;
    if dying.is_empty() {
        return Ok(());
    }
    let auth = authority::tables_within(tx)?;
    let id = secrets::canonical(&auth, &person);
    let named = format!("schedule:{agent}:");
    if dying.iter().any(|(who, now, conversation)| {
        secrets::canonical(&auth, who) == id && (*now == agent || conversation.starts_with(&named))
    }) {
        return Err(Error::Refused(
            "kith-core: asks: this scheduled run was stopped; it cannot ask anyone".to_owned(),
        ));
    }
    Ok(())
}
