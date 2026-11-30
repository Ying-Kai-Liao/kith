//! The hook id and the key of a job that takes deliveries (a `webhook` or `event` trigger), and the two rows that hand
//! them out: `schedule.key` (the owner's: print, mint, rotate) and `schedule.hooks` (the host's: what the cloud must know).
//!
//! - **Hook id**: the job's `hook` field, minted by `schedule.put` (`h` plus 26 lowercase base32 characters, one path
//!   segment: the cloud's `HOOK_ID`) and kept when a job of the same id is replaced, so a URL survives an edit. A job
//!   the routine import made has no `hook`: its hook is the routine's id ([`hook_of`]), with no rewrite of jobs.json.
//!   One hook can name several jobs (a routine with N delivery triggers becomes `<id>-1..n`), always in one agent.
//! - **Key**: the secret record [`super::hooks::key_name`] of each job, 32 random bytes as hex. The cloud holds ONE key per
//!   hook, so every job that shares a hook must hold the same key ([`group_key`] writes them in one transaction;
//!   without `rotate` it repairs drift by copying the first job's key, in file order, to the others).
//! - **Never in an answer**: keys appear only in `schedule.key`'s answer and the host's `schedule.hooks` list. Not in
//!   `schedule.jobs`, a put's answer, an event, or a log line.
//! - `schedule.hooks {since?}` answers `{rev, changed, hooks?, problems}`. `rev` is a digest of the hook, whether it is on, and
//!   the sealed bytes of every member's record (never the key), so a rotation, a pause or a drift changes it without a
//!   vault read, and `since == rev` reads no key at all. Where the answer cannot be trusted (the vault is closed, the
//!   agents folder is not mounted, a jobs.json cannot be read, any other error) it refuses with a message that starts `unknown:` (`unknown`) instead of answering a shorter list:
//!   the host would unpublish every hook, and each delivery would be a 401.

use std::collections::BTreeMap;
use std::path::Path;

use kith_kernel::paths::Paths;
use kith_kernel::schedule::Trigger;
use rusqlite::{Connection, OptionalExtension as _};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use super::call::known_agent;
use super::hooks::key_name;
use super::{Index, index, not_on_this_mac, sha_hex, sync, trigger_of};
use crate::db::Core;
use crate::error::{Error, Result};
use crate::secrets::Envelope;

fn bad(what: impl std::fmt::Display) -> Error {
    Error::BadParams(format!("kith-core: schedule: {what}"))
}

/// The refusal that says the answer cannot be known now. The host keeps the hooks it published last.
fn unknown(why: impl std::fmt::Display) -> Error {
    Error::Refused(format!(
        "kith-core: schedule: unknown: {why}; nothing is answered, so the hooks published last stay"
    ))
}

/// Whether the job takes deliveries.
pub(super) fn is_delivery(def: &Value) -> bool {
    matches!(
        trigger_of(def),
        Ok(Trigger::Webhook | Trigger::Event { .. })
    )
}

/// The job's hook: its own `hook`, else the id of the routine it was imported from. `None` for a job that takes no
/// deliveries (a stray `hook` field on a cron job means nothing).
pub(crate) fn hook_of(def: &Value) -> Option<String> {
    if !is_delivery(def) {
        return None;
    }
    def.get("hook")
        .and_then(Value::as_str)
        .filter(|h| !h.is_empty())
        .or_else(|| {
            def.get("routine")
                .and_then(|r| r.get("id"))
                .and_then(Value::as_str)
                .filter(|h| !h.is_empty())
        })
        .map(str::to_owned)
}

/// A new hook id: `h` and 26 lowercase base32 characters (130 bits).
pub(super) fn mint_hook() -> Result<String> {
    const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut bytes = [0u8; 17];
    random(&mut bytes)?;
    let mut out = String::from("h");
    let (mut acc, mut bits) = (0u32, 0u32);
    for b in bytes {
        acc = (acc << 8) | u32::from(b);
        bits += 8;
        while bits >= 5 && out.len() < 27 {
            bits -= 5;
            out.push(char::from(ALPHABET[((acc >> bits) & 31) as usize]));
        }
        acc &= (1 << bits) - 1;
    }
    Ok(out)
}

/// A new key: 32 random bytes as 64 hex characters (the host's format).
fn mint_key() -> Result<String> {
    let mut bytes = [0u8; 32];
    random(&mut bytes)?;
    Ok(bytes.iter().fold(String::new(), |mut s, b| {
        use std::fmt::Write as _;
        let _ = write!(s, "{b:02x}");
        s
    }))
}

fn random(bytes: &mut [u8]) -> Result<()> {
    getrandom::fill(bytes).map_err(|_| Error::Io("kith-core: random bytes unavailable".into()))
}

/// The secrets envelope, made on first use (the daemon hands it the master key before it takes the core lock).
fn with_envelope<R>(
    core: &Core,
    f: impl FnOnce(&mut Envelope, &Connection) -> Result<R>,
) -> Result<R> {
    let mut guard = core
        .secrets
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if guard.is_none() {
        *guard = Some(Envelope::os()?);
    }
    let envelope = guard
        .as_mut()
        .ok_or_else(|| Error::Io("kith-core: the secrets envelope is unavailable".into()))?;
    f(envelope, core.conn())
}

/// Runs `f` as one transaction (the secrets envelope writes each record with one statement of its own).
pub(super) fn atomically<R>(conn: &Connection, f: impl FnOnce() -> Result<R>) -> Result<R> {
    conn.execute_batch("BEGIN IMMEDIATE")?;
    match f() {
        Ok(v) => {
            conn.execute_batch("COMMIT")?;
            Ok(v)
        }
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(e)
        }
    }
}

fn has_record(conn: &Connection, name: &str) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM secret_records WHERE name = ?1",
            [name],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
        .is_some())
}

/// Mints the job's key when it has no record. Written before the jobs.json that names the job: an orphan record is
/// harmless and the next put reuses it.
pub(super) fn ensure_key(core: &Core, agent: &str, job: &str) -> Result<()> {
    let name = key_name(agent, job);
    if has_record(core.conn(), &name)? {
        return Ok(());
    }
    let key = mint_key()?;
    with_envelope(core, |env, conn| env.put(conn, &name, key.as_bytes()))
}

/// Removes the job's key record (a job that is gone, or no longer takes deliveries). Needs no master key.
pub(super) fn drop_key(core: &Core, agent: &str, job: &str) -> Result<()> {
    Envelope::delete(core.conn(), &key_name(agent, job)).map(drop)
}

/// Whether any job's key record exists. `schedule.hooks` is polled every minute: with none it must not reach the OS key store.
pub(crate) fn any_hook_records(core: &Core) -> Result<bool> {
    Ok(core
        .conn()
        .query_row(
            "SELECT 1 FROM secret_records WHERE name LIKE 'routine-webhook/%' LIMIT 1",
            [],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
        .is_some())
}

/// Whether the delivery named by `params` finds a key record, so the daemon reads the master key only for a delivery
/// that can use it (a stranger's must not reach the OS key store). A delivery by `hook` is resolved first.
pub(crate) fn fire_key_exists(core: &Core, params: &Value) -> Result<bool> {
    let word = |k: &str| params.get(k).and_then(Value::as_str);
    if let Some(hook) = word("hook") {
        let (paths, _) = core.folders_for(params)?;
        for (agent, job) in resolve_hook(&paths, hook).unwrap_or_default() {
            if has_record(core.conn(), &key_name(&agent, &job))? {
                return Ok(true);
            }
        }
        return Ok(false);
    }
    let (Some(agent), Some(job)) = (word("agent"), word("id")) else {
        return Ok(false);
    };
    has_record(core.conn(), &key_name(agent, job))
}

/// Whether the call needs the master key read first (outside the core lock): the key and hooks rows, and a put of a job
/// that takes deliveries (it mints a key).
pub(crate) fn wants_key(method: &str, params: &Value) -> bool {
    match method {
        "schedule.key" => true,
        "schedule.put" => matches!(
            params
                .get("trigger")
                .and_then(|t| t.get("type"))
                .and_then(Value::as_str),
            Some("webhook" | "event")
        ),
        _ => false,
    }
}

/// One job that takes deliveries on this Mac.
struct Hooked {
    agent: String,
    job: String,
    paused: bool,
}

/// The jobs that take deliveries and are this Mac's, by hook, each hook's jobs in agent then file order.
fn by_hook(idx: &Index, machine: &Path) -> Result<BTreeMap<String, Vec<Hooked>>> {
    let mut out: BTreeMap<String, Vec<Hooked>> = BTreeMap::new();
    for a in &idx.agents {
        for def in &a.jobs {
            let Some(hook) = hook_of(def) else { continue };
            if not_on_this_mac(def, machine)? {
                continue;
            }
            out.entry(hook).or_default().push(Hooked {
                agent: a.agent.clone(),
                job: sync::job_id(def),
                paused: sync::is_paused(def),
            });
        }
    }
    Ok(out)
}

/// The delivery jobs a hook names, in file order, for `schedule.fire`. `None` when none does, or when the hook is found
/// in two agents (a hook is one agent's: the delivery is refused as any stranger's).
pub(super) fn resolve_hook(paths: &Paths, hook: &str) -> Option<Vec<(String, String)>> {
    let idx = index(paths, None);
    let mut found: Vec<(String, String)> = Vec::new();
    for a in &idx.agents {
        for def in &a.jobs {
            // The jobs `schedule.hooks` publishes: this Mac's only (another Mac's answer `not-here` and would stop the loop).
            if hook_of(def).as_deref() == Some(hook)
                && !not_on_this_mac(def, &paths.machine).unwrap_or(true)
            {
                found.push((a.agent.clone(), sync::job_id(def)));
            }
        }
    }
    let first = found.first()?.0.clone();
    found.iter().all(|(a, _)| *a == first).then_some(found)
}

/// The key the whole group shares, as a value that is never formatted.
type Shared = zeroize::Zeroizing<String>;

/// The one key of the jobs `names`, written to all of them in ONE transaction. With `rotate` a new key replaces
/// every record. Without it the first record that holds a key (file order) wins and is copied to the jobs that differ
/// or have none; with no key anywhere one is minted. Answers the key and whether it was rotated.
fn group_key(core: &Core, names: &[String], rotate: bool) -> Result<(Shared, bool)> {
    with_envelope(core, |env, conn| {
        let mut have: Vec<Option<Shared>> = Vec::new();
        if !rotate {
            for name in names {
                have.push(
                    env.get(conn, name)?
                        .and_then(|b| String::from_utf8(b.to_vec()).ok())
                        .filter(|k| !k.is_empty())
                        .map(zeroize::Zeroizing::new),
                );
            }
        }
        let key = match have.iter().flatten().next() {
            Some(k) => k.clone(),
            None => zeroize::Zeroizing::new(mint_key()?),
        };
        let stale: Vec<&String> = names
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                rotate
                    || have.get(*i).and_then(Option::as_ref).map(|k| k.as_str())
                        != Some(key.as_str())
            })
            .map(|(_, n)| n)
            .collect();
        if !stale.is_empty() {
            atomically(conn, || {
                stale
                    .iter()
                    .try_for_each(|n| env.put(conn, n, key.as_bytes()))
            })?;
        }
        Ok((key, rotate))
    })
}

/// The rows of this module: `schedule.key` and `schedule.hooks`.
pub(super) fn call(core: &Core, paths: &Paths, method: &str, params: &Value) -> Result<Value> {
    match method {
        "schedule.key" => key_call(core, paths, params),
        _ => hooks_call(core, paths, params),
    }
}

/// `schedule.key {agent, id, rotate?}`: the job's webhook key, minted when missing. Owner only (a guest's call carries
/// `person`, the caller's person; defence in depth, the guest sandbox is what keeps the owner socket out of reach).
fn key_call(core: &Core, paths: &Paths, params: &Value) -> Result<Value> {
    if params
        .get("person")
        .and_then(Value::as_str)
        .is_some_and(|p| !p.is_empty())
    {
        return Err(Error::Refused(
            "kith-core: schedule: a job's webhook key is the owner's; it is not given to a person's run".into(),
        ));
    }
    let word = |k: &str| {
        params
            .get(k)
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| bad(format!("{k} is required")))
    };
    let (agent, id) = (word("agent")?, word("id")?);
    let rotate = params
        .get("rotate")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    known_agent(paths, Some(agent))?;
    if !paths.agents.is_dir() {
        return Err(Error::Refused(
            "kith-core: schedule: the agents folder is not mounted".into(),
        ));
    }
    let idx = index(paths, None);
    let me = idx
        .agents
        .iter()
        .find(|a| a.agent == agent)
        .ok_or_else(|| bad(format!("no agent '{agent}'")))?;
    if let Some(why) = &me.problem {
        return Err(Error::Refused(format!(
            "kith-core: schedule: {agent}'s jobs file cannot be read ({why}); nothing was changed"
        )));
    }
    let def = me
        .jobs
        .iter()
        .find(|j| sync::job_id(j) == id)
        .ok_or_else(|| bad(format!("{agent} has no job '{id}'")))?;
    let Some(hook) = hook_of(def) else {
        return Err(bad(format!(
            "{agent}/{id} has no webhook or event trigger, so it has no key"
        )));
    };
    if not_on_this_mac(def, &paths.machine)? {
        return Err(Error::Refused(format!(
            "kith-core: schedule: {agent}/{id} belongs to another Mac; ask for its key there"
        )));
    }
    let groups = by_hook(&idx, &paths.machine)?;
    let members = groups.get(&hook).map_or(&[][..], Vec::as_slice);
    if let Some(other) = members.iter().find(|m| m.agent != agent) {
        return Err(Error::Refused(format!(
            "kith-core: schedule: the hook {hook} is also used by {}/{}; give one of the jobs a new hook (put it again) before asking for a key",
            other.agent, other.job
        )));
    }
    let names: Vec<String> = members.iter().map(|m| key_name(&m.agent, &m.job)).collect();
    let (key, rotated) = group_key(core, &names, rotate)?;
    let mut out = json!({"ok": true, "agent": agent, "id": id, "hook": hook, "key": &*key, "rotated": rotated});
    if rotated {
        out["note"] = json!(
            "rotated: deliveries the cloud queued under the old key are dropped, and every sender must use the new key"
        );
    }
    Ok(out)
}

/// `schedule.hooks {since?}`: see the module doc.
fn hooks_call(core: &Core, paths: &Paths, params: &Value) -> Result<Value> {
    let idx = index(paths, None);
    if !idx.mounted {
        return Err(unknown("the agents folder is not mounted"));
    }
    if let Some(a) = idx.agents.iter().find(|a| a.problem.is_some()) {
        return Err(unknown(format!(
            "{}'s jobs file cannot be read ({})",
            a.agent,
            a.problem.as_deref().unwrap_or_default()
        )));
    }
    let mut problems: Vec<String> = Vec::new();
    // The hooks to publish: one agent's, with a record for the first job (the one whose key is published).
    let mut publish: Vec<(String, Vec<Hooked>, bool)> = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    for (hook, members) in by_hook(&idx, &paths.machine).map_err(unknown)? {
        if members.iter().any(|m| m.agent != members[0].agent) {
            problems.push(format!(
                "hook {hook} is used by more than one agent ({}); deliveries to it are refused until one job gets a new hook",
                members
                    .iter()
                    .map(|m| format!("{}/{}", m.agent, m.job))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
            continue;
        }
        let mut digests = Vec::new();
        for m in &members {
            let d = record_digest(core.conn(), &key_name(&m.agent, &m.job)).map_err(unknown)?;
            if d.is_none() {
                problems.push(format!(
                    "{}/{} has no key; run kith schedule key {} {}",
                    m.agent, m.job, m.agent, m.job
                ));
            }
            digests.push(d);
        }
        if digests[0].is_none() {
            continue;
        }
        let enabled = members.iter().any(|m| !m.paused);
        lines.push(format!(
            "{hook}\t{enabled}\t{}",
            sha_hex(
                digests
                    .iter()
                    .map(|d| d.as_deref().unwrap_or("-"))
                    .collect::<Vec<_>>()
                    .join(",")
                    .as_bytes()
            )
        ));
        publish.push((hook, members, enabled));
    }
    let rev = sha_hex(lines.join("\n").as_bytes());
    if params.get("since").and_then(Value::as_str) == Some(rev.as_str()) {
        return Ok(json!({"rev": rev, "changed": false, "problems": problems}));
    }
    let mut hooks = Vec::new();
    if !publish.is_empty() {
        // Any refusal here is a closed vault: no list at all rather than a shorter one.
        with_envelope(core, |env, conn| {
            for (hook, members, enabled) in &publish {
                let Some(first) = read_one(env, conn, &members[0])?.filter(|k| !k.is_empty()) else {
                    continue;
                };
                for m in &members[1..] {
                    let other = read_one(env, conn, m)?;
                    if other.as_deref().is_some_and(|k| *k != *first) {
                        problems.push(format!(
                            "hook {hook}: {}/{} holds a different key than {}/{}; the first job's key is published (kith schedule key {} {} repairs it)",
                            m.agent, m.job, members[0].agent, members[0].job, members[0].agent, members[0].job
                        ));
                    }
                }
                hooks.push(json!({"id": hook, "key": &*first, "enabled": enabled}));
            }
            Ok(())
        })
        .map_err(|e| unknown(format!("the vault cannot be read ({e})")))?;
    }
    Ok(json!({"rev": rev, "changed": true, "hooks": hooks, "problems": problems}))
}

fn read_one(env: &mut Envelope, conn: &Connection, m: &Hooked) -> Result<Option<Shared>> {
    Ok(env
        .get(conn, &key_name(&m.agent, &m.job))?
        .and_then(|b| String::from_utf8(b.to_vec()).ok())
        .map(zeroize::Zeroizing::new))
}

/// A digest of the sealed bytes of a record (nonce and ciphertext): it changes whenever the record is written, and
/// reveals nothing of the key. `None` for no record.
fn record_digest(conn: &Connection, name: &str) -> Result<Option<String>> {
    let row: Option<(Vec<u8>, Vec<u8>)> = conn
        .query_row(
            "SELECT nonce, ciphertext FROM secret_records WHERE name = ?1",
            [name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(row.map(|(nonce, sealed)| {
        let mut h = Sha256::new();
        h.update(&nonce);
        h.update(&sealed);
        h.finalize().iter().fold(String::new(), |mut s, b| {
            use std::fmt::Write as _;
            let _ = write!(s, "{b:02x}");
            s
        })
    }))
}
