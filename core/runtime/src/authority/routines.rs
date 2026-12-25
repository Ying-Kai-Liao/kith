//! A guest's routines (design 2026-12-23-guest-routines): the share's number, the owner's switch "may have routines",
//! the one rule that says whether a person's scheduled work is allowed, and the stop of that work when it no longer is.
//!
//! `members[agent][person].share` numbers one act of sharing. A rename or a change of settings moves or keeps the row, and
//! the number with it; a row made again gets a new one. The `*` row (everyone) has neither a number nor the switch.

use kith_kernel::secrets::{self, Ctx};
use rusqlite::{Connection, Transaction, params};
use serde_json::{Map, Value, json};

use super::secret_writes::plain;
use super::write::{R, die, entry, is_bot, need_person, people, table, truthy, usage};
use crate::conversations::share_off;
use crate::error::Result;

const EVERYONE: &str = "*";

fn share_row<'a>(auth: &'a Value, agent: &str, canon: &str) -> Option<&'a Value> {
    auth.get("members")
        .and_then(|m| m.get(agent))
        .and_then(|r| r.get(canon))
        .filter(|r| r.is_object())
}

fn share_of(row: &Value) -> Option<i64> {
    row.get("share").and_then(Value::as_i64)
}

/// `person`'s own share of `agent` now: its number, and whether the switch is on. None for who may never hold a guest's
/// routines (the owner, a bot, everyone, an unknown id), for one cut off, and for one with no row of their own.
pub(crate) fn share_now(auth: &Value, agent: &str, person: &str) -> Option<(i64, bool)> {
    let id = secrets::canonical(auth, person);
    if id == EVERYONE
        || secrets::is_owner(auth, &id)
        || is_bot(auth, &id)
        || !people(auth).contains_key(&id)
        || secrets::cut_off(auth, &id)
    {
        return None;
    }
    let row = share_row(auth, agent, &id)?;
    Some((share_of(row)?, truthy(row.get("routines"))))
}

/// Whether `person`'s scheduled work on `agent`, asked for under `share`, is allowed: their own row is there with the
/// switch on and that number, and they are not cut off. For persons only: never the owner or a bot, and never by the `*`
/// row.
pub(crate) fn routines_ok(auth: &Value, agent: &str, person: &str, share: i64) -> bool {
    share_now(auth, agent, person) == Some((share, true))
}

/// The person's first id, which a rename keeps at the head of `was`: what a job stores.
pub(crate) fn first_id(auth: &Value, person: &str) -> String {
    let id = secrets::canonical(auth, person);
    people(auth)
        .get(&id)
        .and_then(|p| p.get("was"))
        .and_then(Value::as_array)
        .and_then(|w| w.first())
        .and_then(Value::as_str)
        .map_or(id.clone(), str::to_owned)
}

/// The owner's switch `members[agent][person].routines`. Off keeps the share; the write's own transaction stops their
/// scheduled work ([`stop_lost`]).
pub(super) fn routines_set(
    auth: &mut Value,
    c: &Ctx,
    agent: &str,
    person: &str,
    on: bool,
) -> R<Value> {
    super::secret_writes::owner_only(c, auth)?;
    if !plain(agent) || !plain(person) {
        return usage("a name may not be empty or hold a control character");
    }
    if person == EVERYONE {
        return die("routines are one person's, never everyone's");
    }
    let canon = secrets::canonical(auth, person);
    need_person(auth, &canon)?;
    if secrets::is_owner(auth, &canon) {
        return die(format!(
            "{canon} is the owner: their routines are their own, no switch applies"
        ));
    }
    if is_bot(auth, &canon) {
        return die(format!(
            "{canon} is a bot: a bot never has a guest's routines"
        ));
    }
    if share_row(auth, agent, &canon).is_none() {
        return die(format!("{agent} is not shared with {canon}"));
    }
    let row = entry(entry(table(auth, "members"), agent), &canon);
    if on {
        row.insert("routines".to_owned(), Value::Bool(true));
    } else {
        row.remove("routines");
    }
    Ok(json!({ "ok": true, "person": canon, "routines": on }))
}

/// Numbers every person's own row that has none yet, from the counter. Run in the transaction that made the rows.
pub(crate) fn mint_shares(conn: &Connection) -> Result<()> {
    let new: Vec<(String, String)> = {
        let mut q = conn.prepare(
            "SELECT agent, person FROM memberships WHERE share IS NULL AND person <> '*' ORDER BY agent, person",
        )?;
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<std::result::Result<_, _>>()?
    };
    for (agent, person) in new {
        let share: i64 = conn.query_row(
            "UPDATE share_counter SET next = next + 1 RETURNING next - 1",
            [],
            |r| r.get(0),
        )?;
        conn.execute(
            "UPDATE memberships SET share = ?3 WHERE agent = ?1 AND person = ?2",
            params![agent, person, share],
        )?;
    }
    Ok(())
}

/// Takes the numbers out of tables read from core.db: they are core.db's own (auth.json has none, and an import mints
/// them), so no digest and no comparison with a file counts them.
pub(crate) fn without_shares(tables: &mut Value) {
    let members = tables.get_mut("members").and_then(Value::as_object_mut);
    for rows in members.into_iter().flat_map(|m| m.values_mut()) {
        for row in rows.as_object_mut().into_iter().flat_map(Map::values_mut) {
            if let Some(row) = row.as_object_mut() {
                row.shift_remove("share");
            }
        }
    }
}

/// Every id the person has had, in either of the two tables: a turn keeps the id it was queued under.
fn ids_of(before: &Value, after: &Value, person: &str) -> Vec<String> {
    let mut ids = vec![person.to_owned()];
    for auth in [before, after] {
        let now = secrets::canonical(auth, person);
        let was = people(auth)
            .get(&now)
            .and_then(|p| p.get("was"))
            .and_then(Value::as_array);
        ids.extend(
            was.into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned),
        );
        ids.push(now);
    }
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// Whether the share `share` still allows routines in `after`, under whatever names a rename gave its row.
fn kept(after: &Value, share: i64) -> bool {
    let members = after.get("members").and_then(Value::as_object);
    members.into_iter().flatten().any(|(agent, rows)| {
        rows.as_object()
            .into_iter()
            .flatten()
            .any(|(person, _)| routines_ok(after, agent, person, share))
    })
}

/// Stops the scheduled work of every pair whose right to it this write took away: the switch off, the share gone or
/// replaced, the person suspended or removed. In the write's own transaction, so a restart cannot fall between the two.
/// Run it before anything renames `conversations.agent`: the work is found under the name `before` has.
pub(crate) fn stop_lost(
    tx: &Transaction<'_>,
    before: &Value,
    after: &Value,
    now: i64,
) -> Result<()> {
    #[cfg(unix)]
    miss_gained(tx, before, after, now)?;
    let members = before.get("members").and_then(Value::as_object);
    for (agent, rows) in members.into_iter().flatten() {
        for (person, row) in rows.as_object().into_iter().flatten() {
            let Some(share) = share_of(row) else {
                continue;
            };
            if !routines_ok(before, agent, person, share) || kept(after, share) {
                continue;
            }
            // The owner's own schedules are never stopped here, also for a person who became the owner in this write.
            if secrets::is_owner(after, &secrets::canonical(after, person)) {
                continue;
            }
            share_off::stop(tx, agent, &ids_of(before, after, person), now)?;
        }
    }
    Ok(())
}

/// The other direction: a pair that gets its right back (the switch on again, a suspension undone) does not run late the
/// one-time jobs whose time passed meanwhile. A tick decides such a slot while the right is off; this is for one no tick
/// saw (the Mac asleep, no host running).
#[cfg(unix)]
fn miss_gained(tx: &Transaction<'_>, before: &Value, after: &Value, now: i64) -> Result<()> {
    let members = after.get("members").and_then(Value::as_object);
    for (agent, rows) in members.into_iter().flatten() {
        for (person, row) in rows.as_object().into_iter().flatten() {
            let Some(share) = share_of(row) else {
                continue;
            };
            if routines_ok(after, agent, person, share) && !kept(before, share) {
                crate::schedules::miss_passed_in(tx, agent, share, now)?;
            }
        }
    }
    Ok(())
}
