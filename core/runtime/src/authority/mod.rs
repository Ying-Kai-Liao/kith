//! Authority, the read half (M2-1): who may use which agent, and with what settings, answered from core.db.
//!
//! The rules are `kith_kernel::secrets` (the Rust port of `kernel/bin/kith-auth`'s `may`, `resolve`, `resolve_bot` and
//! `cut_off`, which `kernel/tests/difftest` holds equal to the Python). This module does not carry a second copy: each
//! call reads core.db in ONE read transaction into the same shape auth.json has (`snapshot`), then asks those rules.
//! So the answers can differ from the file's only where the tables differ; `tests.rs` loads generated auth.json data
//! into core.db and checks that.
//!
//! The write half (M2-2) is `write.rs` (the verbs of `kith-auth`, over the auth.json shape), `store.rs` (one claim
//! transaction each, the difference stored row by row) and `call.rs` (the `people.*` rows the daemon routes here).
//! The person-level writes (M2-4: add, rename, remove, suspend/undo a person, the ids a removal retires) are
//! `revoke.rs`.
//!
//! Nothing is switched. `kith-auth` and the host still decide from auth.json; only the daemon's `people.*` rows call this
//! module, and no caller sends them yet (the CLI switch is M2-18, the import of auth.json M2-8).

use kith_kernel::secrets::{self, Ctx, Rules};
use rusqlite::{Connection, Row};
use serde_json::{Map, Value};

use crate::error::{Error, Result};

pub(crate) mod agent_move;
mod agent_move_files;
// The transcripts and the terminal registry are Unix only (`transcripts`), so their steps are too.
#[cfg(unix)]
mod agent_move_registry;
#[cfg(unix)]
mod agent_move_transcripts;
pub(crate) mod agents;
pub(crate) mod call;
mod card;
#[cfg(test)]
mod load;
mod own_accounts;
mod people_json;
mod requests;
pub(crate) mod revoke;
pub(crate) mod rooms;
pub(crate) mod routines;
mod secret_closing;
mod secret_writes;
pub(crate) mod store;
#[cfg(test)]
mod tests;
mod write;

/// The decision over one core.db. `ctx` says where agents live and what time it is, as it does for `kith-auth`.
pub(crate) struct Authority<'a> {
    conn: &'a Connection,
    ctx: &'a Ctx,
}

impl<'a> Authority<'a> {
    pub(crate) fn new(conn: &'a Connection, ctx: &'a Ctx) -> Self {
        Self { conn, ctx }
    }

    /// `may`: (allowed, why). Unknown person, revoked person, a bot whose owner may not, and an agent with no row are all
    /// "no", with the same words `kith-auth` gives.
    pub(crate) fn may(
        &self,
        person: &str,
        agent: &str,
        via: Option<&str>,
        once: bool,
    ) -> Result<(bool, String)> {
        let auth = snapshot(self.conn)?;
        Rules::new(self.ctx, &auth)
            .may(person, agent, via, once)
            .map_err(|d| refused(&d))
    }

    /// `resolve`: what a run of `agent` for `person` gets (a bot's too: see [`Self::resolve_bot`]).
    pub(crate) fn resolve(
        &self,
        agent: &str,
        person: &str,
        via: Option<&str>,
        once: bool,
    ) -> Result<Map<String, Value>> {
        let auth = snapshot(self.conn)?;
        Rules::new(self.ctx, &auth)
            .resolve(agent, person, via, once)
            .map_err(|d| refused(&d))
    }

    /// `resolve_bot`: `resolve`, for a bot only: `None` when `person` is not a bot. The bot rules are not a separate
    /// entry point in `kith-auth` either: `resolve` hands a bot to them after `may` allowed it, and they cap the bot by
    /// its owner's own `resolve`.
    pub(crate) fn resolve_bot(
        &self,
        agent: &str,
        bot: &str,
        via: Option<&str>,
        once: bool,
    ) -> Result<Option<Map<String, Value>>> {
        let auth = snapshot(self.conn)?;
        let id = secrets::canonical(&auth, bot);
        if secrets::parent_of(&auth, &id).is_none() {
            return Ok(None);
        }
        Rules::new(self.ctx, &auth)
            .resolve(agent, &id, via, once)
            .map(Some)
            .map_err(|d| refused(&d))
    }

    /// `cut_off`: whether the person, or the person a bot of theirs answers to, is revoked.
    pub(crate) fn cut_off(&self, person: &str) -> Result<bool> {
        let auth = snapshot(self.conn)?;
        Ok(secrets::cut_off(&auth, person))
    }
}

/// Whether a run may exist for `person` (M2-13): they are neither revoked nor the bot of someone revoked, and, once the
/// authority is switched, a known person or bot. Before the switch core.db holds only the people the import found and
/// the narrowings `kith-auth` mirrors into it, so an id it does not know (invited after the import) is let through
/// unless it is retired, which is what a removal leaves: the host's own `may_use` decided the launch. Read from core.db
/// alone (the run tokens have no `Ctx` to give).
pub(crate) fn run_allowed_in(conn: &Connection, person: &str, switched: bool) -> Result<bool> {
    let auth = snapshot(conn)?;
    let id = secrets::canonical(&auth, person);
    if secrets::cut_off(&auth, &id) {
        return Ok(false);
    }
    let known = auth
        .get("people")
        .and_then(Value::as_object)
        .is_some_and(|p| p.contains_key(&id));
    let retired = auth
        .get("retired")
        .and_then(Value::as_object)
        .is_some_and(|r| r.contains_key(&id));
    Ok(known || (!switched && !retired))
}

/// A rule that stopped with a refusal `kith-auth` would `die` with (a membership naming a preset nobody defined, which
/// `kith-auth preset X --rm` leaves behind): the rules have no answer, which the caller must read as "no". It is not a
/// damaged database, so it is never `Corrupt` (whose recovery is `kith restore`).
fn refused(d: &secrets::Die) -> Error {
    Error::Refused(format!("authority: {}", d.msg))
}

/// The keys of auth.json's top level that hold a group room's facts (`write::room_grant`, `write::agent_groups`) and the
/// agent renames (`agents.rs`), each kept as JSON in `authority_settings`.
pub(crate) const ROOM_KEYS: &[&str] = &["room_grants", "agent_groups", "agent_renames"];

fn bad(what: &str, e: impl std::fmt::Display) -> Error {
    Error::Refused(format!("core.db: authority {what}: {e}"))
}

fn text(r: &Row<'_>, i: usize) -> Result<Option<String>> {
    Ok(r.get::<_, Option<String>>(i)?)
}

fn json(r: &Row<'_>, i: usize, what: &str) -> Result<Option<Value>> {
    match text(r, i)? {
        None => Ok(None),
        Some(t) => serde_json::from_str(&t).map(Some).map_err(|e| bad(what, e)),
    }
}

fn set(o: &mut Map<String, Value>, key: &str, v: Option<Value>) {
    if let Some(v) = v {
        o.insert(key.to_owned(), v);
    }
}

fn flag(r: &Row<'_>, i: usize) -> Result<Option<Value>> {
    Ok(r.get::<_, Option<i64>>(i)?.map(|n| Value::Bool(n != 0)))
}

/// core.db's authority tables as the auth.json value the rules read, from one read transaction (a snapshot: a writer
/// that commits halfway through cannot show this call a person revoked in one table and not yet in the next).
/// A NULL column is a missing key.
pub(crate) fn snapshot(conn: &Connection) -> Result<Value> {
    snapshot_with(conn, &mut || {})
}

/// [`snapshot`] without the connector accounts' bookkeeping (revisions, incarnations, delete marks and the counter): the
/// rows the import writes and compares. The import never writes those, nor the share numbers it mints, so they are no part
/// of "the same rows as the file".
pub(crate) fn snapshot_rows(conn: &Connection) -> Result<Value> {
    let mut v = snapshot(conn)?;
    if let Some(o) = v.as_object_mut() {
        for k in [
            "grant_revs",
            "profile_incs",
            "closing_profiles",
            "closing_services",
            "retired_profiles",
            "inc_next",
        ] {
            o.remove(k);
        }
    }
    routines::without_shares(&mut v);
    Ok(v)
}

/// The tables as the rules read them, inside a transaction the caller holds and writes in (the doors decide in the
/// transaction that writes the row, so the answer and the write cannot be split by a revoke).
pub(crate) fn tables_within(tx: &Connection) -> Result<Value> {
    read_tables(tx, &mut || {})
}

/// `may` over tables already read (see [`tables_within`]): (allowed, why), a rule with no answer being an error.
pub(crate) fn may_in(ctx: &Ctx, auth: &Value, person: &str, agent: &str) -> Result<(bool, String)> {
    Rules::new(ctx, auth)
        .may(person, agent, None, false)
        .map_err(|d| refused(&d))
}

/// `resolve` over tables already read: what a run of `agent` for `person` gets (a bot's already cut to its owner's).
pub(crate) fn resolve_in(
    ctx: &Ctx,
    auth: &Value,
    agent: &str,
    person: &str,
) -> Result<Map<String, Value>> {
    Rules::new(ctx, auth)
        .resolve(agent, person, None, false)
        .map_err(|d| refused(&d))
}

/// [`snapshot`], calling `between` after each table is read: a test writes there to prove the later tables are read
/// from the same snapshot.
fn snapshot_with(conn: &Connection, between: &mut dyn FnMut()) -> Result<Value> {
    let tx = conn.unchecked_transaction()?;
    read_tables(&tx, between)
}

/// [`snapshot_with`] inside a transaction the caller holds (a write reads what it changes in its own transaction).
fn read_tables(tx: &Connection, between: &mut dyn FnMut()) -> Result<Value> {
    let mut people = Map::new();
    {
        let mut q = tx.prepare(
            "SELECT id, name, lang, tz, owner, bot_of, revoked, revoked_at, was, provider, handles, budget FROM people ORDER BY seq",
        )?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let mut p = Map::new();
            for (k, i) in [("name", 1), ("lang", 2), ("tz", 3)] {
                set(&mut p, k, text(r, i)?.map(Value::String));
            }
            if r.get::<_, i64>(4)? != 0 {
                p.insert("owner".to_owned(), true.into());
            }
            set(&mut p, "bot_of", text(r, 5)?.map(Value::String));
            if r.get::<_, i64>(6)? != 0 {
                let at = r.get::<_, Option<i64>>(7)?;
                p.insert(
                    "revoked".to_owned(),
                    at.map_or(Value::Bool(true), |at| serde_json::json!({ "at": at })),
                );
            }
            set(&mut p, "was", json(r, 8, "people.was")?);
            set(&mut p, "provider", text(r, 9)?.map(Value::String));
            set(&mut p, "handles", json(r, 10, "people.handles")?);
            set(&mut p, "budget", text(r, 11)?.map(Value::String));
            people.insert(r.get::<_, String>(0)?, Value::Object(p));
        }
    }
    between();
    let mut members: Map<String, Value> = Map::new();
    {
        let mut q = tx.prepare(
            "SELECT agent, person, preset, mode, trusted, deny, model, env, helpers, budget, access, jobs, helper_once, \
             access_by, access_since, helper_since, own_accounts, routines, share FROM memberships ORDER BY agent, person",
        )?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let mut row = Map::new();
            set(&mut row, "preset", text(r, 2)?.map(Value::String));
            set(&mut row, "mode", text(r, 3)?.map(Value::String));
            set(&mut row, "trusted", flag(r, 4)?);
            set(&mut row, "deny", json(r, 5, "memberships.deny")?);
            set(&mut row, "model", text(r, 6)?.map(Value::String));
            set(&mut row, "env", json(r, 7, "memberships.env")?);
            set(&mut row, "helpers", json(r, 8, "memberships.helpers")?);
            set(&mut row, "budget", text(r, 9)?.map(Value::String));
            set(&mut row, "access", json(r, 10, "memberships.access")?);
            set(&mut row, "jobs", json(r, 11, "memberships.jobs")?);
            set(
                &mut row,
                "helper_once",
                json(r, 12, "memberships.helper_once")?,
            );
            set(&mut row, "access_by", json(r, 13, "memberships.access_by")?);
            set(
                &mut row,
                "access_since",
                json(r, 14, "memberships.access_since")?,
            );
            set(
                &mut row,
                "helper_since",
                json(r, 15, "memberships.helper_since")?,
            );
            set(&mut row, "own_accounts", flag(r, 16)?);
            set(&mut row, "routines", flag(r, 17)?);
            set(
                &mut row,
                "share",
                r.get::<_, Option<i64>>(18)?.map(Value::from),
            );
            let agent: String = r.get(0)?;
            let rows = members
                .entry(agent)
                .or_insert_with(|| Value::Object(Map::new()));
            if let Value::Object(rows) = rows {
                rows.insert(r.get::<_, String>(1)?, Value::Object(row));
            }
        }
    }
    between();
    let mut presets = Map::new();
    {
        let mut q = tx.prepare("SELECT name, mode, trusted, deny FROM presets ORDER BY name")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let mut p = Map::new();
            set(&mut p, "mode", text(r, 1)?.map(Value::String));
            set(&mut p, "trusted", flag(r, 2)?);
            set(&mut p, "deny", json(r, 3, "presets.deny")?);
            presets.insert(r.get::<_, String>(0)?, Value::Object(p));
        }
    }
    between();
    let mut invites = Map::new();
    {
        let mut q = tx.prepare("SELECT code, person, expires FROM invites ORDER BY code")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            invites.insert(
                r.get::<_, String>(0)?,
                serde_json::json!({ "person": r.get::<_, String>(1)?, "expires": r.get::<_, f64>(2)? }),
            );
        }
    }
    let mut retired = Map::new();
    {
        let mut q = tx.prepare("SELECT id, at FROM retired ORDER BY id")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let at = r.get::<_, Option<i64>>(1)?;
            retired.insert(
                r.get::<_, String>(0)?,
                at.map_or_else(
                    || Value::Object(Map::new()),
                    |at| serde_json::json!({ "at": at }),
                ),
            );
        }
    }
    let mut agent_access = Map::new();
    {
        let mut q =
            tx.prepare("SELECT agent, domains, since, by FROM agent_access ORDER BY agent")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let mut row = Map::new();
            set(&mut row, "domains", json(r, 1, "agent_access.domains")?);
            set(&mut row, "since", json(r, 2, "agent_access.since")?);
            set(&mut row, "by", json(r, 3, "agent_access.by")?);
            agent_access.insert(r.get::<_, String>(0)?, Value::Object(row));
        }
    }
    // store.rs writes people, memberships, presets, invites, retired, agent_access, the budget, and the snapshot's
    // `grants` and `profiles` (person and `with` only, for `forget`); it does not write a profile's variables, `browser`,
    // `handles_stale` or `secrets_stale`. Lane B's tables are filled by the import.
    let mut auth = Map::new();
    // Lane B's tables, in auth.json's shape: the checks that read who owns or is lent a login or holds a grant
    // (`retired`, `person --rm --unused`), and the rollback, which writes them back whole. Left out when empty; the
    // rules read neither.
    let profiles = read_profiles(tx)?;
    if !profiles.is_empty() {
        auth.insert("profiles".to_owned(), Value::Object(profiles));
    }
    let grants = read_grants(tx)?;
    if !grants.is_empty() {
        auth.insert("grants".to_owned(), Value::Object(grants));
    }
    let env = read_env(tx)?;
    if !env.is_empty() {
        auth.insert("env".to_owned(), Value::Object(env));
    }
    // The connector accounts' bookkeeping (O2a): each is left out while empty, as the tables above are, so a database from
    // before it reads exactly as it did.
    for (key, table) in [
        ("grant_revs", read_grant_revs(tx)?),
        ("profile_incs", read_profile_incs(tx)?),
    ] {
        if !table.is_empty() {
            auth.insert(key.to_owned(), Value::Object(table));
        }
    }
    let (closing_profiles, closing_services) = read_closing(tx)?;
    if !closing_profiles.is_empty() {
        auth.insert(
            "closing_profiles".to_owned(),
            Value::Object(closing_profiles),
        );
    }
    if !closing_services.is_empty() {
        auth.insert(
            "closing_services".to_owned(),
            Value::Object(closing_services),
        );
    }
    let retired_hosts = read_retired(tx)?;
    if !retired_hosts.is_empty() {
        auth.insert("retired_profiles".to_owned(), Value::Object(retired_hosts));
    }
    let inc_next: Option<String> = tx
        .query_row(
            "SELECT value FROM authority_settings WHERE key = 'secret_inc_next'",
            [],
            |r| r.get(0),
        )
        .map(Some)
        .or_else(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => Ok(None),
            e => Err(e),
        })?;
    if let Some(n) = inc_next {
        auth.insert(
            "inc_next".to_owned(),
            serde_json::from_str(&n).map_err(|e| bad("secret_inc_next", e))?,
        );
    }
    auth.insert("agent_access".to_owned(), Value::Object(agent_access));
    auth.insert("invites".to_owned(), Value::Object(invites));
    auth.insert("retired".to_owned(), Value::Object(retired));
    auth.insert("people".to_owned(), Value::Object(people));
    auth.insert("members".to_owned(), Value::Object(members));
    auth.insert("presets".to_owned(), Value::Object(presets));
    let cap: Option<String> = tx
        .query_row(
            "SELECT value FROM authority_settings WHERE key = 'owner_bots_budget'",
            [],
            |r| r.get(0),
        )
        .map(Some)
        .or_else(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => Ok(None),
            e => Err(e),
        })?;
    // Set by m0015 on a database imported before `people.handles` existed; a re-import clears it. Only `person --rm
    // --unused` reads it (a NULL handles may then hide a person's handles).
    let stale = tx
        .query_row(
            "SELECT 1 FROM authority_settings WHERE key = 'handles_stale'",
            [],
            |_| Ok(()),
        )
        .is_ok();
    if stale {
        auth.insert("handles_stale".to_owned(), Value::Bool(true));
    }
    // Set by m0016 on a database imported before `memberships.helper_since` existed; a re-import clears it. A rollback
    // keeps the old copy's `helper_since` while it is set.
    let helper_stale = tx
        .query_row(
            "SELECT 1 FROM authority_settings WHERE key = 'helper_since_stale'",
            [],
            |_| Ok(()),
        )
        .is_ok();
    if helper_stale {
        auth.insert("helper_since_stale".to_owned(), Value::Bool(true));
    }
    // Set by m0022 on a database that had people before the import filled lane B's tables; a re-import clears it. The
    // checks that read `profiles` and `grants` refuse while it is set, and a rollback keeps the old copy's.
    let secrets_stale = tx
        .query_row("SELECT 1 FROM secret_stale", [], |_| Ok(()))
        .is_ok();
    if secrets_stale {
        auth.insert("secrets_stale".to_owned(), Value::Bool(true));
    }
    if let Some(cap) = cap {
        auth.insert(
            "owner_bots_budget".to_owned(),
            serde_json::from_str(&cap).map_err(|e| bad("owner_bots_budget", e))?,
        );
    }
    // The two facts of a group room with people (JSON in `authority_settings`, like the cap; absent when none): who may
    // use which agent in which room, and what an agent does in a group with someone who lacks it.
    for key in ROOM_KEYS {
        let kept: Option<String> = tx
            .query_row(
                "SELECT value FROM authority_settings WHERE key = ?1",
                [key],
                |r| r.get(0),
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                e => Err(e),
            })?;
        if let Some(kept) = kept {
            auth.insert(
                (*key).to_owned(),
                serde_json::from_str(&kept).map_err(|e| bad(key, e))?,
            );
        }
    }
    Ok(Value::Object(auth))
}

/// `profiles` of auth.json from `secret_profiles`: `person`, `with` (the people it is lent to), `browser`, and each
/// variable's source (`secret_vars`; a reference such as `keychain:..`, never a value).
fn read_profiles(tx: &Connection) -> Result<Map<String, Value>> {
    let mut out = Map::new();
    let mut q = tx.prepare(
        "SELECT profile, person, lent, browser, by_person FROM secret_profiles ORDER BY profile",
    )?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let mut p = Map::new();
        set(&mut p, "person", text(r, 1)?.map(Value::String));
        set(&mut p, "with", json(r, 2, "secret_profiles.lent")?);
        set(&mut p, "browser", text(r, 3)?.map(Value::String));
        set(&mut p, "by_person", flag(r, 4)?);
        out.insert(r.get::<_, String>(0)?, Value::Object(p));
    }
    let mut q = tx.prepare("SELECT profile, var, source FROM secret_vars ORDER BY profile, var")?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let (profile, var, source): (String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
        // A variable of a profile that has no row (the tables carry no foreign key) is not shown.
        if let Some(Value::Object(p)) = out.get_mut(&profile) {
            p.insert(var, Value::String(source));
        }
    }
    Ok(out)
}

/// `grants` of auth.json from `secret_grants`: agent (or `agent@person`) -> service -> profile. A list of profiles
/// keeps its order. A list of one reads back as that one profile: `kith-auth` answers both the same (`grant_list`).
fn read_grants(tx: &Connection) -> Result<Map<String, Value>> {
    let mut out = Map::new();
    let mut q = tx.prepare(
        "SELECT agent, service, profile FROM secret_grants ORDER BY agent, service, seq",
    )?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let (agent, service, profile): (String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
        let Value::Object(by_service) = out
            .entry(agent)
            .or_insert_with(|| Value::Object(Map::new()))
        else {
            continue;
        };
        match by_service.get_mut(&service) {
            None => {
                by_service.insert(service, Value::String(profile));
            }
            Some(Value::Array(list)) => list.push(Value::String(profile)),
            Some(first) => *first = Value::Array(vec![first.clone(), Value::String(profile)]),
        }
    }
    Ok(out)
}

/// `grant_revs`: agent (or `agent@person`) -> service -> revision of that grant row. Only rows that have moved are there;
/// a row with none reads as revision 0.
fn read_grant_revs(tx: &Connection) -> Result<Map<String, Value>> {
    let mut out = Map::new();
    let mut q =
        tx.prepare("SELECT agent, service, rev FROM secret_grant_revs ORDER BY agent, service")?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let (agent, service, rev): (String, String, i64) = (r.get(0)?, r.get(1)?, r.get(2)?);
        if let Value::Object(by) = out
            .entry(agent)
            .or_insert_with(|| Value::Object(Map::new()))
        {
            by.insert(service, Value::from(rev));
        }
    }
    Ok(out)
}

/// `profile_incs`: profile -> incarnation, for the profiles that have one. A profile made before incarnations is not
/// here and reads as the incarnation `0`.
fn read_profile_incs(tx: &Connection) -> Result<Map<String, Value>> {
    let mut out = Map::new();
    let mut q = tx.prepare(
        "SELECT profile, inc FROM secret_profiles WHERE inc IS NOT NULL ORDER BY profile",
    )?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        out.insert(r.get::<_, String>(0)?, Value::String(r.get(1)?));
    }
    Ok(out)
}

/// The retired host profiles (`people.secretRepoint`): profile -> the account its grants went to.
fn read_retired(tx: &Connection) -> Result<Map<String, Value>> {
    let mut out = Map::new();
    let mut q = tx.prepare("SELECT profile, to_profile FROM secret_retired ORDER BY profile")?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        out.insert(r.get::<_, String>(0)?, Value::String(r.get(1)?));
    }
    Ok(out)
}

/// The delete marks: profile -> the incarnation marked, and service -> true.
fn read_closing(tx: &Connection) -> Result<(Map<String, Value>, Map<String, Value>)> {
    let (mut profiles, mut services) = (Map::new(), Map::new());
    let mut q = tx.prepare("SELECT kind, name, inc FROM secret_closing ORDER BY kind, name")?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let (kind, name, inc): (String, String, Option<String>) = (r.get(0)?, r.get(1)?, r.get(2)?);
        if kind == "service" {
            services.insert(name, Value::Bool(true));
        } else {
            profiles.insert(name, Value::String(inc.unwrap_or_else(|| "0".to_owned())));
        }
    }
    Ok((profiles, services))
}

/// `env` of auth.json from `secret_env`: agent -> service -> VAR -> value, the variables of a service in the order the
/// file wrote them (`seq`; `mcp-config` prints them in that order). Plain settings, never a secret.
fn read_env(tx: &Connection) -> Result<Map<String, Value>> {
    let mut out = Map::new();
    let mut q = tx.prepare(
        "SELECT agent, service, var, value FROM secret_env ORDER BY agent, service, seq, var",
    )?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let (agent, service, var): (String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
        let value = json(r, 3, "secret_env.value")?.unwrap_or(Value::Null);
        let Value::Object(by_service) = out
            .entry(agent)
            .or_insert_with(|| Value::Object(Map::new()))
        else {
            continue;
        };
        if let Value::Object(vars) = by_service
            .entry(service)
            .or_insert_with(|| Value::Object(Map::new()))
        {
            vars.insert(var, value);
        }
    }
    Ok(out)
}

/// Loads `auth` (the auth.json shape) into the tables of a core, for the daemon's tests.
#[cfg(test)]
pub(crate) fn load_for_tests(conn: &Connection, auth: &Value) {
    load::load(conn, auth);
}
