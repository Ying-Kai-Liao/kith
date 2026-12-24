//! The host follows an agent rename (design 2026-12-01-agent-rename, section 4). The core records `old -> new` and re-keys
//! its own rows; this moves the host's: the bots of `old` become bots of `new` (the ids stay), a fresh bot already on
//! `new` is folded into the old bot of the SAME principal, and the host tables that name the agent follow.
//!
//! One serve.db transaction that ends with kv [`SEQ_KEY`] = the record's seq, so a rerun after a crash repeats nothing.
//! Nothing here widens what anyone reaches: a bot's `person` never changes (owner chats stay the owner's), a bot of
//! another principal is never touched, and a row that `new` already held is a leftover of an earlier agent of that name
//! and is dropped on the normal path (the record's `handMoved` false), exactly as the core drops its own. Only a
//! hand-moved folder (`handMoved` true) lets `new`'s rows win, as they are the owner's later decisions.
//!
//! The host may apply a record late (a busy bot, a host that was down), so a row on `new` made at or after the record's
//! `at` is the renamed agent's own and stays: only rows made before it are leftovers. Rows with their own time (open
//! cards, session grants, room secrets, `pc_agents`) are judged by it; an `agents` entry has none, so its row's time
//! stands in (an invite, person or bot guest made after the rename keeps its entry; an older row still loses one).

use super::bots::bots_in;
use super::model::{AgentName, BotRow};
use super::{Store, next_rev, now_ms};
use crate::LockExt;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Kv key: the highest record of the core's `agent_renames` this host has applied.
pub const SEQ_KEY: &str = "hq.renames.seq";

/// One record of `agents.renames` the host acts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameRec {
    pub seq: i64,
    pub old: String,
    pub new: String,
    /// When the core recorded the rename (ms). A record without one (or a dry run) is `i64::MAX`: every row is older.
    pub at: i64,
    /// The owner moved the folder by hand: `new`'s rows win a collision. Otherwise they are leftovers and are dropped.
    pub hand_moved: bool,
}

impl RenameRec {
    /// A record the core says is `done`; a `moving` one (or a malformed one) is None: it waits.
    pub fn done_from(v: &Value) -> Option<Self> {
        let name = |k: &str| v[k].as_str().map(str::to_owned).filter(|s| !s.is_empty());
        (v["state"] == "done").then_some(())?;
        Some(Self {
            seq: v["seq"].as_i64()?,
            old: name("old")?,
            new: name("new")?,
            at: v["at"].as_i64().unwrap_or(i64::MAX),
            hand_moved: v["handMoved"].as_bool().unwrap_or(false),
        })
    }
}

/// The agent's folder before and after, to carry a bot's `cwd` across.
#[derive(Clone, Debug)]
pub struct Homes {
    pub old: PathBuf,
    pub new: PathBuf,
}

impl Homes {
    fn carry(&self, cwd: &str) -> Option<String> {
        let rest = Path::new(cwd).strip_prefix(&self.old).ok()?;
        // `join("")` would add a trailing separator to the folder itself.
        let to = if rest.as_os_str().is_empty() { self.new.clone() } else { self.new.join(rest) };
        Some(to.to_string_lossy().into_owned())
    }
}

/// What one apply changed (and, for a dry run, would change).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Applied {
    /// Bots that took the new name, `(id, person)`.
    pub moved: Vec<(String, Option<String>)>,
    /// `(fresh bot, the old bot it was folded into)`, with how many entries moved.
    pub merged: Vec<(String, String, usize)>,
    /// Bots a rename gave back to the roster (they were hidden for a missing folder).
    pub unhidden: Vec<String>,
    /// Host tables re-keyed, with the rows.
    pub rekeyed: Vec<(String, usize)>,
    /// What `new` held that was dropped or lost a collision, one line each.
    pub dropped: Vec<String>,
    /// Open cards of an earlier agent of the new name that this apply withdrew (the hub closes their entries).
    pub withdrawn_cards: Vec<String>,
}

impl Applied {
    /// The words of a dry run and of the log.
    pub fn lines(&self, old: &str, new: &str) -> Vec<String> {
        let mut out = Vec::new();
        for (id, person) in &self.moved {
            let whose = person.as_deref().map_or_else(|| "the owner's".to_owned(), |p| format!("person {p}'s"));
            out.push(format!("host: bot {id} ({whose} chat) goes from {old} to {new}"));
        }
        for (fresh, into, entries) in &self.merged {
            out.push(format!(
                "host: bot {fresh} (already on {new}) folds into {into}: {entries} entries move, {fresh} is hidden"
            ));
        }
        for (table, n) in &self.rekeyed {
            out.push(format!("host: {table}: {n} row(s) renamed to {new}"));
        }
        for d in &self.dropped {
            out.push(format!("host: dropped {d}"));
        }
        out
    }
}

/// What an attempt did.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Applied(Applied),
    /// The record was applied before (its seq is not above the cursor).
    Already,
    /// A fresh bot has a turn in flight: nothing was applied, the next pass tries again.
    Busy(Vec<String>),
    /// A leftover open secret card of `new` that this apply would withdraw has a key being written
    /// (`cards::secret::claimed`): nothing was applied, the next pass tries again. Withdrawing it under the writer would let
    /// the key land on a closed card (Secrets.tla `Withdraw`).
    Claimed(Vec<String>),
}

impl Store {
    /// The highest rename record applied so far.
    pub fn renames_seen(&self) -> i64 {
        self.kv_get(SEQ_KEY).and_then(|v| v.parse().ok()).unwrap_or(0)
    }

    /// Applies one `done` record, in one transaction. `homes` carries the bots' folder when the new one is known (the
    /// next sync sets a `cwd` that still differs). `busy` says whether a bot has a turn in flight.
    pub fn apply_agent_rename(
        &self,
        rec: &RenameRec,
        homes: Option<&Homes>,
        busy: &dyn Fn(&str) -> bool,
    ) -> Result<Outcome> {
        let c = self.db.locked();
        let tx = c.unchecked_transaction()?;
        let seen: i64 = tx
            .query_row("SELECT v FROM kv WHERE k = ?1", [SEQ_KEY], |r| r.get::<_, String>(0))
            .optional()?
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        if rec.seq <= seen {
            return Ok(Outcome::Already);
        }
        let mut rows: BTreeMap<String, BotRow> = bots_in(&tx)?.into_iter().map(|r| (r.config.id.clone(), r)).collect();
        let moving: Vec<String> = rows
            .values()
            .filter(|r| r.config.hq_agent.as_deref() == Some(rec.old.as_str()))
            .map(|r| r.config.id.clone())
            .collect();
        let merges = merges_of(rec, &rows, &moving);
        let busy_now: Vec<String> = merges.iter().map(|(fresh, _)| fresh.clone()).filter(|f| busy(f)).collect();
        if !busy_now.is_empty() {
            return Ok(Outcome::Busy(busy_now));
        }
        if !rec.hand_moved {
            let claimed: Vec<String> = open_cards_of(&tx, &rec.new, rec.at)?
                .into_iter()
                .filter(|id| crate::cards::secret::claimed(id))
                .collect();
            if !claimed.is_empty() {
                return Ok(Outcome::Claimed(claimed));
            }
        }

        let mut done = Applied::default();
        let mut dirty: BTreeSet<String> = BTreeSet::new();
        // 1. Every bot of the old name takes the new one (the ids stay).
        for id in &moving {
            let row = rows.get_mut(id).expect("listed above");
            let cfg = &mut row.config;
            cfg.hq_agent = Some(AgentName::new(rec.new.as_str())?);
            if let Some(cwd) = homes.and_then(|h| h.carry(&cfg.cwd)) {
                cfg.cwd = cwd;
            }
            if cfg.name == rec.old {
                cfg.name.clone_from(&rec.new);
            }
            done.moved.push((id.clone(), cfg.person.clone()));
            dirty.insert(id.clone());
        }
        // A room's lead is stored by agent name: the rooms of `old` now have `new` as their lead.
        for (id, row) in &mut rows {
            if row.config.is_group() && row.config.lead.as_deref() == Some(rec.old.as_str()) {
                row.config.lead = Some(rec.new.clone());
                dirty.insert(id.clone());
            }
        }
        // 2. Per principal, the fresh bot of the new name is folded into the moved one.
        for (fresh, into) in &merges {
            let n = fold(&tx, fresh, into)?;
            done.merged.push((fresh.clone(), into.clone(), n));
            let row = rows.get_mut(fresh).expect("a merge names a row");
            row.config.hidden = true;
            row.config.merged_into = Some(into.clone());
            dirty.insert(fresh.clone());
        }
        // 3. The host's tables.
        rekey_tables(&tx, rec, &mut done)?;
        // 4. A bot hidden because its folder was gone is back; the user's own hide stays.
        for id in &moving {
            let row = rows.get_mut(id).expect("listed above");
            let hid = tx.execute("DELETE FROM kv WHERE k = ?1", [crate::hub::hq::gone_key(id)])?;
            if hid > 0 && row.config.hidden && row.config.merged_into.is_none() {
                row.config.hidden = false;
                done.unhidden.push(id.clone());
                dirty.insert(id.clone());
            }
        }
        for (fresh, _) in &merges {
            tx.execute("DELETE FROM kv WHERE k = ?1", [crate::hub::hq::gone_key(fresh)])?;
        }
        for id in &dirty {
            let rev = next_rev(&tx)?;
            tx.execute(
                "UPDATE bots SET config = ?2, rev = ?3 WHERE id = ?1",
                params![id, serde_json::to_string(&rows[id].config)?, rev],
            )?;
        }
        tx.execute(
            "INSERT INTO kv(k, v) VALUES(?1, ?2) ON CONFLICT(k) DO UPDATE SET v = ?2",
            params![SEQ_KEY, rec.seq.to_string()],
        )?;
        tx.commit()?;
        Ok(Outcome::Applied(done))
    }
}

impl Store {
    /// [`Self::preview_agent_rename_at`] for an open store (the tests').
    #[cfg(test)]
    pub fn preview_agent_rename(&self, rec: &RenameRec, homes: Option<&Homes>, dir: &Path) -> Result<Outcome> {
        let c = self.db.locked();
        preview(&c, rec, homes, dir)
    }

    /// What [`Self::apply_agent_rename`] would do, run on a copy of the database file at `db` (made in `dir`, removed again):
    /// the real code on the real rows, read-only, so nothing is written. Used for `kith rename --dry-run`, which runs
    /// beside a host that may be writing to it.
    pub fn preview_agent_rename_at(db: &Path, rec: &RenameRec, homes: Option<&Homes>, dir: &Path) -> Result<Outcome> {
        let c = Connection::open_with_flags(
            db,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        preview(&c, rec, homes, dir)
    }
}

/// The preview's copy of serve.db. It holds token hashes and device keys, so it lives in a folder only the user can open,
/// is made readable by the user alone, and goes when this drops. A copy a killed run left is removed by the next one.
struct Copy(PathBuf);

impl Copy {
    const STEM: &'static str = "preview-";

    fn make(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        }
        for stale in std::fs::read_dir(dir)?.flatten() {
            if stale.file_name().to_string_lossy().starts_with(Self::STEM) {
                drop(std::fs::remove_file(stale.path()));
            }
        }
        Ok(Self(dir.join(format!("{}{}.db", Self::STEM, uuid::Uuid::new_v4()))))
    }

    fn lock_down(&self) -> Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o600))?;
        }
        // (Windows: the folder is the user's own profile area; there is no mode to set.)
        #[cfg(not(unix))]
        debug_assert!(self.0.is_absolute() || !self.0.as_os_str().is_empty());
        Ok(())
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        for suffix in ["", "-wal", "-shm"] {
            drop(std::fs::remove_file(format!("{}{suffix}", self.0.display())));
        }
    }
}

fn preview(c: &Connection, rec: &RenameRec, homes: Option<&Homes>, dir: &Path) -> Result<Outcome> {
    let copy = Copy::make(dir)?;
    c.execute("VACUUM INTO ?1", [copy.0.to_string_lossy().as_ref()])?;
    copy.lock_down()?;
    Store::open(&copy.0)?.apply_agent_rename(rec, homes, &|_| false)
}

/// `(fresh, into)`: per principal, the live bots already on the new name and the old bot each folds into.
fn merges_of(rec: &RenameRec, rows: &BTreeMap<String, BotRow>, moving: &[String]) -> Vec<(String, String)> {
    // The old bot a principal keeps: the oldest live one.
    let mut target: BTreeMap<Option<String>, &BotRow> = BTreeMap::new();
    for id in moving {
        let row = &rows[id];
        if !row.is_hq_live() {
            continue;
        }
        let best = target.entry(row.config.person.clone()).or_insert(row);
        if (row.config.created_at, &row.config.id) < (best.config.created_at, &best.config.id) {
            *best = row;
        }
    }
    let mut out = Vec::new();
    for row in rows.values() {
        let on_new = row.config.hq_agent.as_deref() == Some(rec.new.as_str());
        if on_new
            && row.is_hq_live()
            && !moving.contains(&row.config.id)
            && let Some(into) = target.get(&row.config.person)
        {
            out.push((row.config.id.clone(), into.config.id.clone()));
        }
    }
    out
}

/// Moves a fresh bot's chat onto the old bot. Its entries keep every column but the bot (`aside` is never recomputed);
/// its threads' lane state, engines and topics follow. Its main chat's session stays on it: two main sessions can't be
/// joined, so the old one wins. Returns how many entries moved.
fn fold(tx: &Connection, fresh: &str, into: &str) -> Result<usize> {
    // Each moved entry gets a new rev: an app catches up on `rev > cursor`, so a kept rev would drop them from the folded
    // bot's chat and never show them under the old one until a full reload. Unread counts `rev > read_rev` (a thread:
    // `rev > kv read.<root>`), so the lines the fresh bot had read get their new revs first, and the read marks are raised
    // to the last of them: lines read before the rename stay read, the unread ones (new revs after) stay unread.
    let fresh_read: i64 = tx.query_row("SELECT read_rev FROM bots WHERE id = ?1", [fresh], |r| r.get(0))?;
    let mut moved: Vec<(String, Option<String>, i64, bool)> = Vec::new();
    {
        let mut st = tx.prepare(
            "SELECT e.id, e.thread_id, e.rev,
                    e.rev <= COALESCE((SELECT CAST(v AS INTEGER) FROM kv WHERE k = 'read.' || e.thread_id), ?2)
               FROM entries e WHERE e.bot_id = ?1 ORDER BY e.rev",
        )?;
        let rows = st.query_map(params![fresh, fresh_read], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, i64>(2)?, r.get::<_, bool>(3)?))
        })?;
        for row in rows {
            moved.push(row?);
        }
    }
    // A main-chat line is read by the bot's own mark; a thread line by its thread's key, else by the bot's mark.
    let main_read =
        |rev: i64, thread: &Option<String>, by_key: bool| if thread.is_none() { rev <= fresh_read } else { by_key };
    let (read, unread): (Vec<_>, Vec<_>) =
        moved.into_iter().partition(|(_, t, rev, by_key)| main_read(*rev, t, *by_key));
    let n = read.len() + unread.len();
    let mut last_read = 0;
    let mut thread_read: BTreeMap<String, i64> = BTreeMap::new();
    for (i, (id, thread, _, _)) in read.iter().chain(unread.iter()).enumerate() {
        let rev = next_rev(tx)?;
        tx.execute("UPDATE entries SET bot_id = ?1, rev = ?2 WHERE id = ?3", params![into, rev, id])?;
        if i < read.len() {
            last_read = rev;
            if let Some(t) = thread {
                thread_read.insert(t.clone(), rev);
            }
        }
    }
    // The old bot's own mark only goes up (its own newer lines between the old mark and the moved ones count as read: the
    // price of one mark per chat).
    if last_read > 0 {
        tx.execute("UPDATE bots SET read_rev = MAX(read_rev, ?2) WHERE id = ?1", params![into, last_read])?;
    }
    // A thread with its own key: the key follows the last of its lines that had been read.
    for (thread, rev) in &thread_read {
        tx.execute("UPDATE kv SET v = ?2 WHERE k = ?1", params![format!("read.{thread}"), rev.to_string()])?;
    }
    tx.execute("UPDATE OR REPLACE thread_topics SET bot = ?1 WHERE bot = ?2", params![into, fresh])?;
    let kv: Vec<String> = tx
        .prepare("SELECT k FROM kv WHERE substr(k, 1, 5) = 'lane.' OR substr(k, 1, 14) = 'thread-engine:'")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for k in kv {
        let Some(to) = lane_key_moved(&k, fresh, into) else { continue };
        tx.execute("UPDATE OR REPLACE kv SET k = ?2 WHERE k = ?1", params![k, to])?;
    }
    Ok(n)
}

/// A kv key of a thread lane (`lane.<what>.<bot>@<bot>/<root>`) or a thread's engine (`thread-engine:<bot>:<root>`) of
/// `fresh`, as it reads for `into`. A main lane (`lane.<what>.<bot>@<bot>`) and a lane in a room are None: they stay.
fn lane_key_moved(k: &str, fresh: &str, into: &str) -> Option<String> {
    if let Some(root) = k.strip_prefix(&format!("thread-engine:{fresh}:")) {
        return Some(format!("thread-engine:{into}:{root}"));
    }
    let (what, tail) = k.strip_prefix("lane.")?.split_once('.')?;
    let root = tail.strip_prefix(&format!("{fresh}@{fresh}/"))?;
    Some(format!("lane.{what}.{into}@{into}/{root}"))
}

fn rekey_tables(tx: &Connection, rec: &RenameRec, done: &mut Applied) -> Result<()> {
    for (table, id_col) in [
        ("people", "person_id"),
        ("invites", "invite_id"),
        ("suspended_invites", "invite_id"),
        ("invite_made", "invite_id"),
    ] {
        rekey_map(tx, table, id_col, rec, done)?;
    }
    rekey_list(tx, rec, done)?;
    rekey_pc_agents(tx, rec, done)?;
    rekey_open_rows(tx, rec, done)?;
    rekey_topics(tx, rec, done)?;
    let n = tx.execute("UPDATE bot_conversations SET agent = ?2 WHERE agent = ?1", [&rec.old, &rec.new])?;
    note(done, "bot_conversations", n);
    Ok(())
}

fn note(done: &mut Applied, table: &str, n: usize) {
    if n > 0 {
        done.rekeyed.push((table.to_owned(), n));
    }
}

/// `people`, `invites`, `suspended_invites`, `invite_made`: `agents` is `{agent: role}`. A row made after the rename holds no leftover.
fn rekey_map(tx: &Connection, table: &str, id_col: &str, rec: &RenameRec, done: &mut Applied) -> Result<()> {
    let rows: Vec<(String, String, i64)> = tx
        .prepare(&format!("SELECT {id_col}, agents, created_at FROM {table}"))?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut changed = 0;
    for (id, agents, created_at) in rows {
        let Ok(mut map) = serde_json::from_str::<Map<String, Value>>(&agents) else { continue };
        let before = map.clone();
        let old = map.remove(&rec.old);
        let leftover = map.contains_key(&rec.new);
        if rec.hand_moved || created_at >= rec.at {
            // The owner's later decisions on `new` win (a hand-moved folder, or a row made after the rename); the old
            // entry is dropped.
            if let Some(old) = old {
                if leftover {
                    done.dropped.push(format!("{table} {id}: {} (the entry on {} stays)", rec.old, rec.new));
                } else {
                    map.insert(rec.new.clone(), old);
                }
            }
        } else {
            // Whatever `new` held is a leftover of an earlier agent of that name.
            if leftover {
                map.remove(&rec.new);
                done.dropped.push(format!("{table} {id}: leftover entry on {}", rec.new));
            }
            if let Some(old) = old {
                map.insert(rec.new.clone(), old);
            }
        }
        if map != before {
            tx.execute(
                &format!("UPDATE {table} SET agents = ?2 WHERE {id_col} = ?1"),
                params![id, serde_json::to_string(&map)?],
            )?;
            changed += 1;
        }
    }
    note(done, table, changed);
    Ok(())
}

/// `bot_guests.agents` is a list of names. A bot guest made after the rename holds no leftover.
fn rekey_list(tx: &Connection, rec: &RenameRec, done: &mut Applied) -> Result<()> {
    let rows: Vec<(String, String, i64)> = tx
        .prepare("SELECT bot_id, agents, created_at FROM bot_guests")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut changed = 0;
    for (id, agents, created_at) in rows {
        let Ok(list) = serde_json::from_str::<Vec<String>>(&agents) else { continue };
        let (has_old, has_new) = (list.contains(&rec.old), list.contains(&rec.new));
        let keeps_new = rec.hand_moved || created_at >= rec.at;
        // A leftover entry of `new` (normal path) goes; the old one, if any, takes its place.
        let mut out: Vec<String> = list.iter().filter(|a| **a != rec.old && **a != rec.new).cloned().collect();
        if has_old || (has_new && keeps_new) {
            out.push(rec.new.clone());
        }
        if has_new && !has_old && !keeps_new {
            done.dropped.push(format!("bot_guests {id}: leftover entry on {}", rec.new));
        }
        if out != list {
            tx.execute(
                "UPDATE bot_guests SET agents = ?2 WHERE bot_id = ?1",
                params![id, serde_json::to_string(&out)?],
            )?;
            changed += 1;
        }
    }
    note(done, "bot_guests", changed);
    Ok(())
}

fn rekey_pc_agents(tx: &Connection, rec: &RenameRec, done: &mut Applied) -> Result<()> {
    let (old, new) = (&rec.old, &rec.new);
    if !rec.hand_moved {
        let n = tx.execute("DELETE FROM pc_agents WHERE agent = ?1 AND joined_at < ?2", params![new, rec.at])?;
        if n > 0 {
            done.dropped.push(format!("{n} pc_agents row(s) left on {new}"));
        }
    }
    let n = tx.execute("UPDATE OR IGNORE pc_agents SET agent = ?2 WHERE agent = ?1", [old, new])?;
    note(done, "pc_agents", n);
    // A collision (hand-moved path, or `new` joined after the rename): `new`'s row stayed, so the old one is dropped.
    let n = tx.execute("DELETE FROM pc_agents WHERE agent = ?1", [old])?;
    if n > 0 {
        done.dropped.push(format!("{n} pc_agents row(s) of {old} (the contact already had {new})"));
    }
    Ok(())
}

/// The open cards of `agent` made before the rename (`at`): a late follow keeps what the renamed agent made since.
fn open_cards_of(tx: &Connection, agent: &str, at: i64) -> Result<Vec<String>> {
    Ok(tx
        .prepare(
            "SELECT id FROM cards WHERE agent = ?1 AND created_at < ?2 AND state IN ('pending','live','parked','approved')
                AND id NOT IN (SELECT card_id FROM card_connect WHERE granting = 1)",
        )?
        .query_map(params![agent, at], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Open cards, live "this session" grants and open room secrets name an agent; they are the only ones that still act.
fn rekey_open_rows(tx: &Connection, rec: &RenameRec, done: &mut Applied) -> Result<()> {
    let (old, new) = (&rec.old, &rec.new);
    let now = now_ms();
    if !rec.hand_moved {
        // Leftovers of an earlier agent of the name (made before the rename): nothing of theirs may act for the renamed
        // one. What was made on `new` since is the renamed agent's own and stays.
        // The state changes here, in the transaction; the permission entries and any waiting call are closed by the hub
        // after the commit (`cards::withdrawn`), from these ids.
        // None of them is under a secret write: the apply waited for those (`Outcome::Claimed`), in this transaction.
        let open = open_cards_of(tx, new, rec.at)?;
        for id in &open {
            tx.execute("UPDATE cards SET state = 'withdrawn' WHERE id = ?1", [id])?;
        }
        if !open.is_empty() {
            done.dropped.push(format!("{} open card(s) of an earlier {new}", open.len()));
        }
        done.withdrawn_cards = open;
        let n = tx.execute(
            "UPDATE session_grants SET state = 'ended', end_reason = 'renamed', ended_at = ?2
               WHERE agent = ?1 AND state = 'live' AND created_at < ?3",
            params![new, now, rec.at],
        )?;
        if n > 0 {
            done.dropped.push(format!("{n} live session grant(s) of an earlier {new}"));
        }
        let n = tx.execute(
            "UPDATE room_secrets SET state = 'dropped', done_at = ?2 WHERE state IN ('pending','taking') AND created_at < ?3
               AND (agent = ?1 OR (sender_kind = 'agent' AND sender = ?1) OR (recipient_kind = 'agent' AND recipient = ?1))",
            params![new, now, rec.at],
        )?;
        if n > 0 {
            done.dropped.push(format!("{n} open room secret(s) of an earlier {new}"));
        }
    }
    let n = tx.execute(
        "UPDATE cards SET agent = ?2 WHERE agent = ?1 AND state IN ('pending','live','parked','approved')",
        [old, new],
    )?;
    note(done, "cards", n);
    let n = tx.execute("UPDATE session_grants SET agent = ?2 WHERE agent = ?1 AND state = 'live'", [old, new])?;
    note(done, "session_grants", n);
    let open = "state IN ('pending','taking')";
    let mut n = tx.execute(&format!("UPDATE room_secrets SET agent = ?2 WHERE agent = ?1 AND {open}"), [old, new])?;
    n += tx.execute(
        &format!("UPDATE room_secrets SET sender = ?2 WHERE sender_kind = 'agent' AND sender = ?1 AND {open}"),
        [old, new],
    )?;
    n += tx.execute(
        &format!("UPDATE room_secrets SET recipient = ?2 WHERE recipient_kind = 'agent' AND recipient = ?1 AND {open}"),
        [old, new],
    )?;
    note(done, "room_secrets", n);
    Ok(())
}

/// A routine's topic `job:<agent>:<job>`. A name that is taken already stays with the topic that has it, and the
/// old topic becomes its alias (a topic row holds a title and a history, no access).
fn rekey_topics(tx: &Connection, rec: &RenameRec, done: &mut Applied) -> Result<()> {
    let prefix = format!("job:{}:", rec.old);
    let rows: Vec<(String, String)> = tx
        .prepare("SELECT id, key FROM topics WHERE key IS NOT NULL AND substr(key, 1, length(?1)) = ?1")?
        .query_map([&prefix], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut n = 0;
    for (id, key) in rows {
        let to = format!("job:{}:{}", rec.new, &key[prefix.len()..]);
        let taken: Option<String> =
            tx.query_row("SELECT id FROM topics WHERE key = ?1", [&to], |r| r.get(0)).optional()?;
        match taken {
            Some(existing) => {
                tx.execute("UPDATE topics SET merged_into = ?2, key = NULL WHERE id = ?1", [&id, &existing])?;
            }
            None => {
                tx.execute("UPDATE topics SET key = ?2 WHERE id = ?1", [&id, &to])?;
            }
        }
        n += 1;
    }
    note(done, "topics", n);
    Ok(())
}

#[cfg(test)]
mod tests;
