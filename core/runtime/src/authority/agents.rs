//! An agent's rename (design 2026-12-01-agent-rename, section 1 and 3): `agents.rename {old, to}` gives every row of the
//! core that is keyed by the agent's name the new name, in ONE authority transaction (as `person_rename` does for a
//! person), and records `old -> new` in `authority_settings` (`agent_renames`) for the folder mover (P2) and the host's
//! bots (P3).
//!
//! The rule for a collision, wherever the new name already holds a row for the same key: the new name's row wins and the
//! old one is dropped and listed in the answer. Never a union (a union would widen what every guest of the new name
//! reaches, and a person's grant on the old agent must not change what another person has on the new one).
//!
//! What is left keyed by the old name afterwards is history only: `secret_grant_revs` (a revision counter is never
//! deleted, so a name used again is never at a revision a stale reader saw), run tokens (memory) and profile names.
//!
//! The record's `state` is the seam to P2: `moving` (the folder, the room ledger, the transcripts and the cost rows still
//! have to follow) or `done`. A rename of a folder already moved by hand is recorded `moving` too, with `handMoved: true`:
//! the mover skips the folder and still copies what lives outside it, then marks it `done`.

use kith_kernel::secrets::Ctx;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Map, Value, json};

use super::agent_move::AgentMove;
use super::call::{Record, authority_record, life_of, need};
use super::revoke::Life;
use super::store;
use super::write::{R, die, is_agent_name, usage};
use crate::db::Core;
use crate::error::{Error, Result};

/// The key of the records in `authority_settings` (one of [`super::ROOM_KEYS`]).
const KEY: &str = "agent_renames";

/// What can follow `kith` besides an agent (`SUBCOMMANDS` in `kernel/bin/kith`, `rename` too): an agent named so could
/// never be run. `subcommands_are_the_scripts` (tests) holds this to the script.
pub(super) const SUBCOMMANDS: &[&str] = &[
    "init",
    "doctor",
    "backup",
    "account",
    "ls",
    "send-to",
    "who",
    "versions",
    "pin",
    "unpin",
    "rollback",
    "new",
    "install",
    "update",
    "push",
    "commit",
    "history",
    "restore",
    "share",
    "market",
    "search",
    "deps",
    "auth",
    "door",
    "cost",
    "ask",
    "allow",
    "remote",
    "group",
    "bot",
    "people",
    "invite",
    "keys",
    "link",
    "unlink",
    "memory",
    "recall",
    "summarise",
    "forget",
    "project",
    "schedule",
    "wake",
    "acp",
    "bug",
    "migrate",
    "serve",
    "rename",
];

/// The methods this module answers.
pub(crate) fn serves(method: &str) -> bool {
    matches!(method, "agents.rename" | "agents.renames")
}

/// One call, as the caller's view (`kernel`, `home`, `env` in the params) sees the folders. `agents.renames` is a read;
/// `agents.rename` is the write.
pub(crate) fn call(
    core: &mut Core,
    method: &str,
    params: &Value,
) -> Result<(Value, Option<AgentMove>)> {
    let c = super::call::ctx_of(core, params)?;
    let life = life_of(core, params)?;
    let mut said = call_in(core, &c, &life, method, params)?;
    let mv = take_move(&mut said, core, &life);
    Ok((said, mv))
}

/// The disk work a committed (or repeated) rename leaves, taken out of the answer. The caller queues it while it still holds
/// the core lock, so the moves run in the order the renames committed.
fn take_move(said: &mut Value, core: &Core, life: &Life) -> Option<AgentMove> {
    let seq = said.as_object_mut()?.remove("agentMove")?.as_i64()?;
    let folders = core.folders().cloned().unwrap_or_else(|| paths_of(life));
    Some(AgentMove::new(folders, life.kernel.clone(), seq))
}

/// The folders as the caller sees them, when the core has none of its own (tests).
fn paths_of(life: &Life) -> kith_kernel::paths::Paths {
    let home = life
        .state
        .parent()
        .map_or_else(|| life.state.clone(), std::path::Path::to_path_buf);
    kith_kernel::paths::Paths {
        home: home.clone(),
        state: life.state.clone(),
        agents: life.agents.clone(),
        home_real: home.clone(),
        state_real: life.state.clone(),
        agents_real: life.agents.clone(),
        machine: life.machine.clone(),
        secrets: home.join("secrets"),
        logs: home.join("logs"),
        cache: home.join("cache"),
        store: home.join("store"),
    }
}

/// [`call`] over the rules' context and folders already worked out (the tests give theirs).
pub(super) fn call_in(
    core: &mut Core,
    c: &Ctx,
    life: &Life,
    method: &str,
    params: &Value,
) -> Result<Value> {
    match method {
        "agents.renames" => {
            let after = params.get("after").and_then(Value::as_i64).unwrap_or(0);
            store::read(core, |a| renames_after(a, after))
        }
        "agents.rename" => rename(core, c, life, params),
        _ => Err(Error::NotServed(format!(
            "kith-core: {method} is not answered in the core yet"
        ))),
    }
}

/// The records above the cursor, oldest first, and the highest `seq` there is (the cursor the host keeps).
fn renames_after(auth: &Value, after: i64) -> Value {
    let all = records(auth);
    let last = all.iter().map(seq_of).max().unwrap_or(0);
    let rows: Vec<Value> = all.into_iter().filter(|r| seq_of(r) > after).collect();
    json!({ "renames": rows, "seq": last })
}

fn records(auth: &Value) -> Vec<Value> {
    auth.get(KEY)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn seq_of(r: &Value) -> i64 {
    r.get("seq").and_then(Value::as_i64).unwrap_or(0)
}

fn name_of<'a>(r: &'a Value, k: &str) -> &'a str {
    r.get(k).and_then(Value::as_str).unwrap_or_default()
}

/// Whether a rename of `agent` is under way (a `moving` record names it as the old name). A new conversation under it is
/// refused for as long: its folder is on its way to the new name, and a new session would write into the old one.
/// Read in the writer's own transaction, so the check and the insert are one step.
pub(crate) fn moving_from(conn: &Connection, agent: &str) -> Result<bool> {
    let kept: Option<String> = conn
        .query_row(
            "SELECT value FROM authority_settings WHERE key = ?1",
            [KEY],
            |r| r.get(0),
        )
        .optional()?;
    let Some(kept) = kept else {
        return Ok(false);
    };
    let recs: Vec<Value> = serde_json::from_str(&kept).unwrap_or_default();
    Ok(recs
        .iter()
        .any(|r| name_of(r, "old") == agent && name_of(r, "state") == "moving"))
}

/// The refusal a new conversation under a name that is being renamed gets.
pub(crate) fn moving_refusal(agent: &str) -> String {
    format!(
        "kith-core: {agent} is being renamed: no new conversation starts under the old name (use the new one)"
    )
}

/// What the edit of the tables decided, for the SQL half and the answer.
struct Edit {
    old: String,
    new: String,
    seq: i64,
    state: &'static str,
    hand_moved: bool,
    /// The same rename again: nothing was changed.
    repeat: bool,
    /// What the new name already held and kept: the old rows dropped.
    dropped: Vec<String>,
    /// Which tables moved a row.
    moved: Vec<String>,
}

fn rename(core: &mut Core, c: &Ctx, life: &Life, params: &Value) -> Result<Value> {
    let (old, new) = match (need(params, "old"), need(params, "to")) {
        (Ok(o), Ok(n)) => (o, n),
        (Err(d), _) | (_, Err(d)) => return Err(store::refusal(&d)),
    };
    let machine = core
        .folders()
        .map_or_else(|| life.machine.clone(), |f| f.machine.clone());
    // R4: the Python kith-auth holds the same tables in auth.json. A rename here would split the two.
    if authority_record(&machine) != Record::Switched {
        return Err(Error::Refused(
            "authority: agents.rename: the old Python kith-auth is still the authority writer here; run `kith migrate step authority` first"
                .into(),
        ));
    }
    // With the claims still files the core has no claim rows, so `busy` could not see a live terminal of the agent, and the
    // mover would move a folder under it. Refuse until the claims are the core's.
    if !claims_are_rows(core) {
        return Err(Error::Refused(
            "authority: agents.rename: the claims are still files on this Mac, so the core cannot see a live terminal of the agent; run `kith migrate step claims` first"
                .into(),
        ));
    }
    #[allow(clippy::cast_possible_truncation)]
    let now = c.now_ms as i64;
    // A dry run does all of it, the refusals and the collisions too, and drops the transaction: its answer is the real run's.
    if params.get("dryRun").and_then(Value::as_bool) == Some(true) {
        let seen = store::run_dry(core, c, |a| edit(a, c, old, new, now), follow)?;
        return Ok(answer(&seen));
    }
    let done = store::run_with(core, c, |a| edit(a, c, old, new, now), follow)?;
    let mut said = answer(&done);
    // The disk work is the record's own (its seq); the caller queues it. A record already `done` has none.
    if done.state == "moving" {
        said["agentMove"] = json!(done.seq);
    }
    Ok(said)
}

#[cfg(not(test))]
fn claims_are_rows(core: &Core) -> bool {
    crate::conversations::external::switched(core)
}

/// The tests' cores have no folders to read a switch from: they stand for a Mac with the claims switched, unless one says
/// otherwise.
#[cfg(test)]
fn claims_are_rows(_core: &Core) -> bool {
    !tests_support::CLAIMS_ARE_FILES.with(std::cell::Cell::get)
}

// --- the tables, as the auth.json-shaped value -------------------------------------------------------------------------

fn edit(auth: &mut Value, c: &Ctx, old: &str, new: &str, now: i64) -> R<Edit> {
    // R1
    for n in [old, new] {
        if !is_agent_name(n) {
            return usage(
                "rename <old> <new>: an agent name is letters, digits and . _ - (at most 64, starting with a letter or digit)",
            );
        }
    }
    if old == new {
        return usage("rename <old> <new>: the two names are the same");
    }
    for n in [old, new] {
        if SUBCOMMANDS.contains(&n) {
            return die(format!(
                "{n} is a kith command (kith {n} ...): an agent cannot have that name"
            ));
        }
        if c.is_builtin(n) {
            return die(format!(
                "{n} is one of kith's own agents: it cannot be renamed"
            ));
        }
    }
    let recs = records(auth);
    // R3: the latest record that names `old` says where it went (a rename back makes it a live name again).
    let last = recs
        .iter()
        .rev()
        .find(|r| name_of(r, "old") == old || name_of(r, "new") == old);
    if let Some(r) = last
        && name_of(r, "old") == old
        && name_of(r, "new") != new
    {
        return die(format!("{old} was renamed to {}", name_of(r, "new")));
    }
    let same_pair = recs
        .iter()
        .rev()
        .find(|r| {
            [old, new].contains(&name_of(r, "old")) || [old, new].contains(&name_of(r, "new"))
        })
        .filter(|r| name_of(r, "old") == old && name_of(r, "new") == new);
    if let Some(r) = same_pair {
        return Ok(Edit {
            old: old.to_owned(),
            new: new.to_owned(),
            seq: seq_of(r),
            state: if name_of(r, "state") == "done" {
                "done"
            } else {
                "moving"
            },
            hand_moved: r.get("handMoved").and_then(Value::as_bool).unwrap_or(false),
            repeat: true,
            dropped: Vec::new(),
            moved: Vec::new(),
        });
    }
    // R2: the folders say which path this is. Not a detection of anything: the owner's word is that it is `old`'s agent.
    let (has_old, has_new) = (c.agent_exists(old), c.agent_exists(new));
    let (state, hand_moved) = match (has_old, has_new) {
        (true, false) => ("moving", false),
        (false, true) => ("moving", true),
        (true, true) => {
            return die(format!(
                "both {old} and {new} exist: rename needs one of them (move or remove the other first)"
            ));
        }
        (false, false) => {
            return die(format!(
                "neither {old} nor {new} exists in the agents folder: nothing to rename"
            ));
        }
    };
    let mut e = Edit {
        old: old.to_owned(),
        new: new.to_owned(),
        seq: recs.iter().map(seq_of).max().unwrap_or(0) + 1,
        state,
        hand_moved,
        repeat: false,
        dropped: Vec::new(),
        moved: Vec::new(),
    };
    rekey_tables(auth, &mut e);
    let mut row = json!({
        "seq": e.seq, "old": old, "new": new, "at": now, "state": state, "steps": [],
    });
    if hand_moved {
        row["handMoved"] = Value::Bool(true);
    }
    let mut recs = recs;
    recs.push(row);
    if let Some(o) = auth.as_object_mut() {
        o.insert(KEY.to_owned(), Value::Array(recs));
    }
    Ok(e)
}

/// `table[old]` gives its place to `table[new]`: moved whole when the new name holds nothing; else merged `levels` maps
/// deep, a key the new name holds staying as it is (the old one dropped, and said).
fn rekey(
    table: &mut Map<String, Value>,
    old: &str,
    new: &str,
    levels: usize,
    label: &str,
    e: &mut Edit,
) {
    let Some(from) = table.shift_remove(old) else {
        return;
    };
    e.moved.push(label.to_owned());
    match table.get_mut(new) {
        None => {
            table.insert(new.to_owned(), from);
        }
        Some(into) => merge(
            from,
            into,
            levels,
            &format!("{label} of {new}"),
            &mut e.dropped,
        ),
    }
}

fn merge(from: Value, into: &mut Value, levels: usize, path: &str, dropped: &mut Vec<String>) {
    match (from, into) {
        (Value::Object(f), Value::Object(i)) if levels > 0 => {
            for (k, v) in f {
                match i.get_mut(&k) {
                    None => {
                        i.insert(k, v);
                    }
                    Some(held) => merge(v, held, levels - 1, &format!("{path}/{k}"), dropped),
                }
            }
        }
        // Equal rows lose nothing by being dropped; they are not said.
        (from, held) if from == *held => {}
        _ => dropped.push(path.to_owned()),
    }
}

fn top<'a>(auth: &'a mut Value, key: &str) -> Option<&'a mut Map<String, Value>> {
    auth.get_mut(key).and_then(Value::as_object_mut)
}

/// On the normal path the new folder does not exist, so whatever rows the new name already holds are leftovers of an earlier
/// agent of that name: keeping them would hand its guests the renamed agent (and keeping them beside the carried rows
/// would widen it). They are all dropped and listed. Only a hand-moved folder (the new one exists) keeps the new name's rows.
fn clear_leftovers(auth: &mut Value, new: &str, e: &mut Edit) {
    for (key, label) in [
        ("members", "memberships"),
        ("agent_access", "agent access"),
        ("env", "secret env"),
        ("room_grants", "room grants"),
        ("agent_groups", "agent groups"),
        ("grants", "secret grants"),
    ] {
        let Some(t) = top(auth, key) else { continue };
        let keys: Vec<String> = t
            .keys()
            .filter(|k| {
                *k == new
                    || (key == "grants" && k.strip_prefix(new).is_some_and(|r| r.starts_with('@')))
            })
            .cloned()
            .collect();
        for k in keys {
            let Some(v) = t.shift_remove(&k) else {
                continue;
            };
            let mut inner: Vec<String> = Vec::new();
            if let (Value::Object(o), true) = (&v, key != "agent_access") {
                for (a, b) in o {
                    match b {
                        Value::Object(o2) if key == "room_grants" => {
                            inner.extend(o2.keys().map(|p| format!("{a}/{p}")));
                        }
                        _ => inner.push(a.clone()),
                    }
                }
            }
            if inner.is_empty() {
                e.dropped.push(format!("leftover {label} of {k}"));
            }
            for i in inner {
                e.dropped.push(format!("leftover {label} of {k}/{i}"));
            }
        }
    }
}

fn rekey_tables(auth: &mut Value, e: &mut Edit) {
    let (old, new) = (e.old.clone(), e.new.clone());
    if !e.hand_moved {
        clear_leftovers(auth, &new, e);
    }
    // memberships: `{agent: {person: row}}`; who approved an always (`access_by`) names persons, not agents
    if let Some(t) = top(auth, "members") {
        rekey(t, &old, &new, 1, "memberships", e);
    }
    if let Some(t) = top(auth, "agent_access") {
        rekey(t, &old, &new, 0, "agent access", e);
    }
    // env: `{agent: {service: {var: value}}}`; a service under both keeps the new one's whole
    if let Some(t) = top(auth, "env") {
        rekey(t, &old, &new, 1, "secret env", e);
    }
    // grants are under `agent` and `agent@person`
    if let Some(t) = top(auth, "grants") {
        let keys: Vec<String> = t
            .keys()
            .filter(|k| **k == old || k.strip_prefix(&old).is_some_and(|r| r.starts_with('@')))
            .cloned()
            .collect();
        for k in keys {
            let target = format!("{new}{}", &k[old.len()..]);
            rekey(t, &k, &target, 1, "secret grants", e);
        }
    }
    // room grants `{agent: {room: {person: row}}}` and the groups' `{agent: "drop"}`
    if let Some(t) = top(auth, "room_grants") {
        rekey(t, &old, &new, 2, "room grants", e);
    }
    if let Some(t) = top(auth, "agent_groups") {
        rekey(t, &old, &new, 0, "agent groups", e);
    }
    // a merged hand-moved folder can leave own-account rows beside a share row with the switch off (G5)
    super::own_accounts::settle_merged(auth, &new);
    // an empty table is no table (rooms.rs `tidy`)
    for key in ["room_grants", "agent_groups"] {
        if auth
            .get(key)
            .and_then(Value::as_object)
            .is_some_and(Map::is_empty)
            && let Some(o) = auth.as_object_mut()
        {
            o.remove(key);
        }
    }
}

// --- the rows of the other tables, in the same transaction ------------------------------------------------------------

/// What a rename waits for (R5): every one of these would write under the old name, into a folder that is on its way.
fn busy(tx: &Connection, old: &str) -> Result<Option<String>> {
    let one = |sql: &str| -> Result<Option<i64>> {
        Ok(tx.query_row(sql, [old], |r| r.get(0)).optional()?)
    };
    if let Some(n) = one(
        "SELECT c.claim_id FROM claims c JOIN conversations v ON v.id = c.conversation
         WHERE v.agent = ?1 AND c.state IN ('queued', 'claimed', 'running', 'ending') LIMIT 1",
    )? {
        return Ok(Some(format!(
            "{old} has a live claim (claim {n}): stop its turn or terminal first"
        )));
    }
    if one("SELECT pid FROM warm_procs WHERE agent = ?1 LIMIT 1")?.is_some() {
        return Ok(Some(format!(
            "{old} has a warm process held by the app: stop it first (end the app's chat with {old})"
        )));
    }
    if one("SELECT pid FROM doors WHERE agent = ?1 AND state IN ('starting', 'live') LIMIT 1")?
        .is_some()
    {
        return Ok(Some(format!(
            "{old} has an open door (a guest's session): end it first"
        )));
    }
    let runs: Vec<(i64, Option<String>)> = tx
        .prepare(
            "SELECT pid, proc_start FROM sched_runs
             WHERE agent = ?1 AND state = 'started' AND finished_at IS NULL AND pid IS NOT NULL",
        )?
        .query_map([old], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<std::result::Result<_, _>>()?;
    if runs
        .iter()
        .any(|(pid, start)| crate::schedules::running::alive(*pid, start.as_deref()))
    {
        return Ok(Some(format!(
            "{old} has a scheduled job running: wait for it or stop it first"
        )));
    }
    Ok(None)
}

fn follow(tx: &Connection, e: &mut Edit) -> Result<()> {
    if e.repeat {
        return Ok(());
    }
    let (old, new) = (e.old.clone(), e.new.clone());
    if let Some(why) = busy(tx, &old)? {
        return Err(Error::Refused(format!("authority: {why}")));
    }
    // Normal path: the new name's schedule rows are an earlier agent's leftovers; none is kept.
    if !e.hand_moved {
        for (table, what) in [
            ("sched_index", "schedule index"),
            ("sched_jobs", "schedule jobs"),
            ("sched_fires", "schedule fires"),
            ("sched_runs", "schedule runs"),
        ] {
            let n = tx.execute(&format!("DELETE FROM {table} WHERE agent = ?1"), [&new])?;
            if n > 0 {
                e.dropped
                    .push(format!("leftover {n} {what} row(s) of {new}"));
            }
        }
    }
    // A room conversation is the one session of (agent, room, join epoch): two of them cannot be one.
    let clash: Option<(String, String)> = tx
        .query_row(
            "SELECT o.id, n.id FROM conversations o JOIN conversations n
               ON n.agent = ?2 AND n.room = o.room AND n.join_epoch = o.join_epoch
             WHERE o.agent = ?1 AND o.room IS NOT NULL LIMIT 1",
            [&old, &new],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((o, n)) = clash {
        return Err(Error::Refused(format!(
            "authority: {old}'s room conversation {o} and {new}'s {n} are the same room at the same join epoch: end one of them first"
        )));
    }
    // the fence: every old conversation is now the new name's, so a turn of old history under the old name is refused
    let n = tx.execute(
        "UPDATE conversations SET agent = ?2 WHERE agent = ?1",
        [&old, &new],
    )?;
    if n > 0 {
        e.moved.push(format!("{n} conversation(s)"));
    }
    // schedules: the new name's row wins; fires and runs keep their slots, so the current slot does not fire again
    let jobs: Vec<String> = tx
        .prepare(
            "SELECT o.job FROM sched_jobs o JOIN sched_jobs n ON n.agent = ?2 AND n.job = o.job WHERE o.agent = ?1",
        )?
        .query_map([&old, &new], |r| r.get(0))?
        .collect::<std::result::Result<_, _>>()?;
    for job in jobs {
        e.dropped.push(format!("schedule job {new}/{job}"));
    }
    for (table, key, what) in [
        ("sched_index", "", "schedule index"),
        ("sched_jobs", "job", "schedule jobs"),
        ("sched_fires", "job, slot", "schedule fires"),
        ("sched_runs", "job, mac, slot", "schedule runs"),
    ] {
        let same = key
            .split(", ")
            .filter(|k| !k.is_empty())
            .map(|k| format!("n.{k} = {table}.{k}"))
            .chain(std::iter::once("1 = 1".to_owned()))
            .collect::<Vec<_>>()
            .join(" AND ");
        let dropped = tx.execute(
            &format!(
                "DELETE FROM {table} WHERE agent = ?1
                 AND EXISTS (SELECT 1 FROM {table} n WHERE n.agent = ?2 AND {same})"
            ),
            [&old, &new],
        )?;
        if dropped > 0 && table != "sched_jobs" {
            e.dropped.push(format!("{dropped} {what} row(s) of {new}"));
        }
        let moved = tx.execute(
            &format!("UPDATE {table} SET agent = ?2 WHERE agent = ?1"),
            [&old, &new],
        )?;
        if moved > 0 {
            e.moved.push(format!("{moved} {what} row(s)"));
        }
    }
    // cards, doors, wake and asks: ids are their keys, so only the name changes
    for (table, col, what) in [
        ("cards", "agent", "card(s)"),
        ("doors", "agent", "door(s)"),
        ("wake_sessions", "agent", "wake session(s)"),
        ("waiters", "agent", "waiter(s)"),
        ("asks", "caller_agent", "ask(s) as caller"),
        ("asks", "asked", "ask(s) as callee"),
        // The pages' filler. Their schema names the old agent, so each section reads empty until the next fill.
        ("project_pages", "agent", "project page binding(s)"),
        ("section_data", "filled_by", "page section(s)"),
    ] {
        let moved = tx.execute(
            &format!("UPDATE {table} SET {col} = ?2 WHERE {col} = ?1"),
            [&old, &new],
        )?;
        if moved > 0 {
            e.moved.push(format!("{moved} {what}"));
        }
    }
    Ok(())
}

fn answer(e: &Edit) -> Value {
    let mut lines = Vec::new();
    if e.repeat {
        lines.push(format!(
            "{} -> {} is already recorded (seq {}, {}): nothing changed",
            e.old, e.new, e.seq, e.state
        ));
    } else {
        lines.push(format!(
            "{} is now {} in the core (record {}, {}{})",
            e.old,
            e.new,
            e.seq,
            e.state,
            if e.hand_moved {
                ", the folder was moved by hand"
            } else {
                ""
            }
        ));
        if !e.moved.is_empty() {
            lines.push(format!("moved: {}", e.moved.join(", ")));
        }
        for d in &e.dropped {
            lines.push(format!(
                "kept {}'s own row; the old one was dropped: {d}",
                e.new
            ));
        }
    }
    json!({
        "old": e.old, "new": e.new, "seq": e.seq, "state": e.state, "handMoved": e.hand_moved,
        "repeat": e.repeat, "moved": e.moved, "dropped": e.dropped, "lines": lines,
    })
}

#[cfg(test)]
pub(crate) mod tests_support {
    thread_local! {
        pub(crate) static CLAIMS_ARE_FILES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
}
