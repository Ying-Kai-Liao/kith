//! The writer claim and its start protocol (runtime-design section 4, "Start protocol"; the row mapping is the doc
//! comment of migration 80). One function per step, each one `Core::claim_tx` transaction, so the generation guard
//! covers every change and a core that lost the lock writes nothing.
//!
//! | step | function |
//! |---|---|
//! | 1 claim | [`claim`] |
//! | 3 redeem, busy, revoke or stop | [`redeem`], `busy` through [`report`], [`stop`] |
//! | 4 exit report and its ack | [`report`] |
//! | 5 reconcile after a generation bump (the host's live claims stay, rule K) | [`reconcile`] (`reconcile.rs`) |
//! | 6 revoke a person | [`revoke_person`] |
//! | 7 a different holder instance | [`different_holder`] (`reconcile.rs`) |
//! | `ending` -> `ended` once the pid and its process group are gone | [`end_gone`] |
//! | a running host turn claim whose process and group stayed gone past a grace -> `ended` (I3) | [`reap_gone_turns`] |
//! | an exit on a usage limit: mark out, requeue | [`report`] -> `accounts::failover` (M3-9b) |
//!
//! The rules the writer-lock model (`verification/writer-lock/Holder.tla`, switch `RedeemWrite`) checks, and the
//! function that carries each:
//! - **Redeem** is a core.db CAS `claimed -> running`, only while the claim is current (the writer slot) and not
//!   released, recording the redeemer's pid, its start time and the holder instance ([`redeem`]). A redeem of a claim
//!   that is released, ended, ending or unknown changes nothing.
//! - **Release on a new holder instance** is a CAS too: an unlisted `claimed` claim becomes `ended`, so a later redeem
//!   fails (`release_unlisted`).
//! - A `running` claim the holder does not list is never `ended` straight away: it goes to `ending` and stays the writer
//!   (the partial unique index `claims_one_writer` blocks a second claim) until its recorded pid and the process group
//!   it led are confirmed gone ([`end_gone`]) or the holder reports the exit of that same pid ([`report`]).
//! - A `done` or `exit` report ends a `running` or `ending` claim only when it names the recorded pid. One that names
//!   another pid (a respawn that lost the lock) changes nothing. One that names no pid on a claim with a recorded pid
//!   moves it to `ending` (still the writer): [`end_gone`] then ends it once that pid is gone. `busy` follows the same
//!   pid rule. Reports are keyed by `(claim_id, kind, pid)` (migration 81), so the real writer's own report is
//!   never shadowed by another process's.
//! - A `--direct` (`external`) claim has no stub and no holder entry: reconcile and a holder change leave it alone, and
//!   only its recorded pid and that pid's process group being gone end it ([`end_gone`]): a terminal claimer leads its
//!   job's group and the MCP servers it started share it, so a live group is still the writer's.
//! - The may check is the caller's, but the revoke it saw is carried in: [`revoke_epoch`] before the check, passed in
//!   [`NewClaim::revoke_seen`], refused in the transaction if [`revoke_person`] bumped it since. [`redeem`] needs no
//!   epoch: [`revoke_person`] moves live claims off `claimed`, so a later redeem fails its CAS.
//! - **Ordering rule:** the authority revoke must be visible to the may check before [`revoke_person`] commits (or in
//!   the same transaction). If the sweep ran first, a caller could read the new epoch, still pass the may check, commit
//!   its claim after the sweep, and the revoked person would keep the run.
//!
//! Process probes (`ps`, `kill -0`) happen outside the transaction ([`end_gone`] reads, probes, then CASes): the CAS
//! decides. Times are milliseconds, passed in so tests set the clock. Not here: promoting a queued take-over claim
//! (`queued -> claimed`) when the writer is gone; it comes with the terminal entrance (M3-11).

use rusqlite::{OptionalExtension as _, Transaction, params};

use crate::db::Core;
use crate::error::{Error, Result};
use crate::gate::{Liveness, same_process};

use super::basis::{self, Fixed};
use super::warm;

/// `meta` key: the core generation whose reconcile has committed. Claims are refused until it equals the core's.
pub(super) const RECONCILED: &str = "claims_reconciled_generation";

/// `meta` key prefix: how many times a person was revoked. `revoke_person` bumps it in its transaction.
pub(super) const REVOKED: &str = "revoked:";

/// What kind of writer a claim is (the SQL CHECK of `claims.kind`; it cannot grow without a table rebuild).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Terminal,
    Turn,
    External,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Terminal => "terminal",
            Self::Turn => "turn",
            Self::External => "external",
        }
    }
}

/// Step 1's input.
pub(crate) struct NewClaim<'a> {
    pub conversation: &'a str,
    pub kind: Kind,
    /// The principal [`revoke_person`] sweeps by. For a bot guest's run that is the bot's own principal, not its
    /// owner: revoking a person must also call [`revoke_person`] for each of their bots.
    pub person: &'a str,
    /// The queued or parked turn this claim runs, when it runs one.
    pub turn: Option<i64>,
    /// The holder instance the spawn goes to.
    pub holder_instance: Option<&'a str>,
    pub account: Option<&'a str>,
    /// An `external` run's own process (pid and `lock::process_start` text); required for that kind.
    pub process: Option<(u32, &'a str)>,
    /// [`revoke_epoch`] of `person`, read before the caller's may check. The claim is refused if a revoke committed since.
    pub revoke_seen: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Claimed {
    pub claim_id: i64,
    pub generation: i64,
}

/// A kill the caller must send (to the holder by claim id, or by pid and start time) and re-send until it is gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Kill {
    pub claim_id: Option<i64>,
    pub pid: Option<u32>,
    pub started: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Redeemed {
    /// The claim is `running` on this process (`again`: it already was, a retried redeem).
    Running { again: bool },
    /// Nothing changed; the state the claim is in, or `unknown`.
    Refused(String),
}

/// What [`report`] did with a report.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Reported {
    /// No claim has this id: nothing was stored.
    Unknown,
    /// Stored (or already stored). `applied` is the kind of the report that changed the claim, if one did.
    Stored { applied: Option<&'static str> },
}

/// What [`reconcile`] and [`different_holder`] decided.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Released {
    /// Claims moved to `ended` (never redeemed, or `ending` with no process to wait for).
    pub ended: Vec<i64>,
    /// Claims now `ending` (or still): kill these until gone.
    pub kill: Vec<Kill>,
    /// Holder entries the holder lists whose claim is ended or unknown (step 5).
    pub kill_listed: Vec<i64>,
    /// The part of `kill` that a holder started: a claim that is not `external`, with its `holder_instance`. A NULL
    /// instance (an imported claim file, a terminal run) was started by no holder, so no `setsid` made its pid a group
    /// leader of its own: those are left to `end_gone`, never signalled by a hello.
    pub holder_kill: Vec<(Kill, Option<String>)>,
    /// Recorded holder processes no claim row knows (step 7).
    pub kill_procs: Vec<Kill>,
}

/// What [`revoke_person`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Revoked {
    pub cancelled_turns: usize,
    pub kill: Vec<Kill>,
}

pub(super) struct Row {
    pub(super) conversation: String,
    pub(super) state: String,
    pub(super) kind: String,
    pub(super) end_reason: Option<String>,
    pub(super) pid: Option<i64>,
    pub(super) pid_started: Option<String>,
}

pub(super) fn row(tx: &Transaction<'_>, claim_id: i64) -> Result<Option<Row>> {
    Ok(tx
        .query_row(
            "SELECT conversation, state, kind, end_reason, pid, pid_started FROM claims WHERE claim_id = ?1",
            [claim_id],
            |r| {
                Ok(Row {
                    conversation: r.get(0)?,
                    state: r.get(1)?,
                    kind: r.get(2)?,
                    end_reason: r.get(3)?,
                    pid: r.get(4)?,
                    pid_started: r.get(5)?,
                })
            },
        )
        .optional()?)
}

/// The conversation's current claim is its newest one that is not a queued take-over (that one waits behind it).
fn is_newest(tx: &Transaction<'_>, claim_id: i64, conversation: &str) -> Result<bool> {
    let newest: Option<i64> = tx.query_row(
        "SELECT max(claim_id) FROM claims WHERE conversation = ?1 AND state <> 'queued'",
        [conversation],
        |r| r.get(0),
    )?;
    Ok(newest == Some(claim_id))
}

/// How many times `person` has been revoked. Read it before the may check and pass it to [`claim`]: a revoke that
/// commits between the check and the claim moves it, and the claim is refused. Only sound when [`revoke_person`] runs
/// after the authority revoke is visible to the may check (see the module doc).
pub(crate) fn revoke_epoch(core: &Core, person: &str) -> Result<i64> {
    epoch(core.conn(), person)
}

fn epoch(conn: &rusqlite::Connection, person: &str) -> Result<i64> {
    let v: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = ?1",
            [format!("{REVOKED}{person}")],
            |r| r.get(0),
        )
        .optional()?;
    Ok(v.and_then(|t| t.parse().ok()).unwrap_or(0))
}

/// The newest claim id handed out. Read it before asking the holder what it runs and pass it to [`reconcile`] and
/// [`different_holder`], which then touch only claims at or below it.
pub(crate) fn claim_high_water(core: &Core) -> Result<i64> {
    Ok(core.conn().query_row(
        "SELECT value FROM counters WHERE name = 'claim_id'",
        [],
        |r| r.get(0),
    )?)
}

/// How many claims are live, by state, for `kith core status`. An `ending` claim is one whose stop was sent and whose
/// process group still runs (or has not been probed since).
pub(crate) fn live_counts(core: &Core) -> Result<[(&'static str, i64); 3]> {
    let mut out = [("claimed", 0), ("running", 0), ("ending", 0)];
    for (state, n) in &mut out {
        *n = core.conn().query_row(
            "SELECT COUNT(*) FROM claims WHERE state = ?1",
            [*state],
            |r| r.get(0),
        )?;
    }
    Ok(out)
}

/// How many external (`--direct`) claims are held only by a live process group: the claimer is gone but the group it
/// led still runs in this boot (a background job keeping the conversation). For `kith core status`.
pub(crate) fn group_held(core: &Core, live: &dyn Liveness) -> Result<i64> {
    let mut st = core.conn().prepare(
        "SELECT pid, pid_started FROM claims
         WHERE kind = 'external' AND state IN ('claimed', 'running', 'ending')
           AND pid IS NOT NULL AND pid_started IS NOT NULL",
    )?;
    let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
    let mut n = 0;
    for r in rows {
        let (pid, started) = r?;
        if u32::try_from(pid)
            .is_ok_and(|p| live.start(p).is_none() && live.orphan_group(p, &started))
        {
            n += 1;
        }
    }
    Ok(n)
}

pub(super) fn reconciled(tx: &Transaction<'_>) -> Result<Option<i64>> {
    let text: Option<String> = tx
        .query_row("SELECT value FROM meta WHERE key = ?1", [RECONCILED], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(text.and_then(|t| t.parse().ok()))
}

/// True when this core's generation has already been marked reconciled (a holder reconnecting in one generation must not
/// reconcile again: [`reconcile`] refuses a second).
pub(crate) fn is_reconciled(core: &Core) -> Result<bool> {
    let text: Option<String> = core
        .conn()
        .query_row("SELECT value FROM meta WHERE key = ?1", [RECONCILED], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(text.and_then(|t| t.parse::<i64>().ok()) == Some(core.generation()))
}

pub(super) fn kill_of(claim_id: i64, pid: Option<i64>, started: Option<String>) -> Kill {
    Kill {
        claim_id: Some(claim_id),
        pid: pid.and_then(|p| u32::try_from(p).ok()),
        started,
    }
}

/// Puts a turn back in the queue when its claim ends before the turn finished. A turn of a paused job is cancelled instead:
/// pause wins over every put-back (an out-of-usage restart, a host change, a reconcile), or the paused job's turn would
/// be claimed again and run.
pub(super) fn requeue_turn(tx: &Transaction<'_>, claim_id: i64) -> Result<()> {
    let waiting: Option<i64> = tx
        .query_row(
            "SELECT id FROM turns WHERE claim_id = ?1 AND state IN ('claimed', 'running')",
            [claim_id],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(turn) = waiting
        && super::sched_run::paused_in(tx, turn)?
    {
        return cancel_turn(tx, claim_id, super::sched_run::now_ms());
    }
    tx.execute(
        "UPDATE turns SET state = 'queued', claim_id = NULL, requeues = requeues + 1, started_at = NULL
         WHERE claim_id = ?1 AND state IN ('claimed', 'running')",
        [claim_id],
    )?;
    Ok(())
}

/// A turn that ran ends in `state` (`done` or `failed`); only one the claim still runs.
fn finish_turn(tx: &rusqlite::Connection, claim_id: i64, state: &str, now: i64) -> Result<()> {
    tx.execute(
        "UPDATE turns SET state = ?3, finished_at = ?2
         WHERE claim_id = ?1 AND state IN ('claimed', 'running')",
        params![claim_id, now, state],
    )?;
    Ok(())
}

pub(super) fn cancel_turn(tx: &rusqlite::Connection, claim_id: i64, now: i64) -> Result<()> {
    tx.execute(
        "UPDATE turns SET state = 'cancelled', finished_at = ?2
         WHERE claim_id = ?1 AND state IN ('claimed', 'running')",
        params![claim_id, now],
    )?;
    Ok(())
}

/// Why a claim's turn can never be claimed: the refusal is permanent for that turn, so the claimer cancels it (a retry
/// would only be refused again, for ever) instead of leaving it `queued`. Busy, held, not-reconciled and "not waiting"
/// refusals are transient or the turn's own state, so those stay queued.
///
/// Only [`Fence::Stopped`] cancels. [`Fence::Revoked`] says the claimer's own epoch is stale; the turn is not touched,
/// because the epoch belongs to the turn and is checked at [`enqueue_turn_in`]: every turn that exists at a revoke is
/// cancelled by [`revoke_person`]'s sweep, and a turn queued after an undo is valid even if a stale claimer sees a
/// refusal (Claims4's `Claim` guard on `ms[t]`; the stale claimer is a refused attempt, not a `FenceCancel`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Fence {
    /// The conversation's ask was stopped or ended: it takes no ask or wake turn (the fence never lifts).
    Stopped(String),
    /// The turn is a schedule's and its job is paused (level-triggered: pause wins over a turn that was already queued).
    Paused,
    /// The turn is of a person's scheduled job and their share no longer allows it (`sched_run::share_off_in`).
    ShareOff,
    /// The turn is an ask from another computer whose pairing epoch has ended (`ask.endPeer`): nothing of it starts.
    Cut(String),
    /// The turn is an ask from another computer that already has its places running here (Mac link limits): the turn stays
    /// queued and a later claim, once a run ends, gets through.
    Busy(String),
    /// The person's revoke epoch moved after the caller's may check. The turn stays as it is for a fresh claim.
    Revoked,
}

impl Fence {
    /// The reason a cancelled turn is logged with.
    pub(crate) fn reason(&self) -> &'static str {
        match self {
            Self::Stopped(_) => "stopped",
            Self::Paused => "paused",
            Self::ShareOff => super::share_off::REASON,
            Self::Cut(_) => "cut",
            Self::Busy(_) => "busy",
            Self::Revoked => "revoked",
        }
    }

    /// Whether the turn is cancelled for this fence (a stopped ask's, a paused job's).
    fn cancels(&self) -> bool {
        matches!(
            self,
            Self::Stopped(_) | Self::Paused | Self::ShareOff | Self::Cut(_)
        )
    }

    pub(crate) fn refusal(&self, req: &NewClaim<'_>) -> Error {
        match self {
            // Its own kind: the fence never lifts. The core has already cancelled the turn (`claim`, `claim_next`), so a
            // drain must not cancel it again.
            Self::Stopped(ask) => Error::Stopped(format!(
                "kith-core: ask {ask} was stopped; conversation {} takes no ask or wake turn",
                req.conversation
            )),
            Self::Paused => Error::Refused(format!(
                "kith-core: the job of turn {:?} is paused; the turn is cancelled",
                req.turn
            )),
            Self::ShareOff => Error::Refused(format!(
                "kith-core: turn {:?} is of a routine that is stopped; the turn is cancelled",
                req.turn
            )),
            Self::Cut(computer) => Error::Refused(format!(
                "kith-core: the link to {computer} ended; the turn of its ask is cancelled"
            )),
            Self::Busy(computer) => Error::Refused(format!(
                "kith-core: {computer} has all its places running here; the turn of its ask waits for a free place"
            )),
            Self::Revoked => Error::Refused(format!(
                "kith-core: {} was revoked after the may check",
                req.person
            )),
        }
    }
}

/// The stopped-ask fence of a turn: a stopped or ended ask's conversation takes no new automated turn (the durable half
/// of the stop: a wake given back or left by a crash, a card resume). A person's turn to that thread stays allowed.
/// Mirrors kith-ask:472, :834 and :430.
pub(crate) fn stopped_in(tx: &rusqlite::Connection, turn: i64) -> Result<Option<String>> {
    Ok(tx
        .query_row(
            "SELECT a.id FROM turns t JOIN asks a ON a.conversation = t.conversation
             WHERE t.id = ?1 AND t.source IN ('ask', 'wake') AND (a.state = 'stopped' OR a.ended_ms IS NOT NULL)",
            [turn],
            |r| r.get(0),
        )
        .optional()?)
}

/// [`stopped_in`] for a caller outside a claim (the exhausted path of `claim_next`).
pub(crate) fn stopped_fence(core: &Core, turn: i64) -> Result<Option<Fence>> {
    Ok(stopped_in(core.conn(), turn)?.map(Fence::Stopped))
}

/// The two refusals of [`claim_checked_in`]. The claimer's revoke epoch is checked first, then the stopped ask.
fn fence_in(tx: &Transaction<'_>, req: &NewClaim<'_>) -> Result<Option<Fence>> {
    if epoch(tx, req.person)? != req.revoke_seen {
        return Ok(Some(Fence::Revoked));
    }
    let Some(turn) = req.turn else {
        return Ok(None);
    };
    // R-b, R-a: a basis person revoked since the turn was queued, or a room turn with no basis (conversations::basis).
    if basis::epoch_moved(tx, turn)? {
        return Ok(Some(Fence::Revoked));
    }
    basis::claim_gate(tx, turn)?;
    held_in(tx, turn)
}

/// What takes a turn out for good: a stopped ask, or (for a schedule's turn) a paused job.
fn held_in(tx: &rusqlite::Connection, turn: i64) -> Result<Option<Fence>> {
    if let Some(ask) = stopped_in(tx, turn)? {
        return Ok(Some(Fence::Stopped(ask)));
    }
    // PeerFence: an ask from a computer whose pairing ended starts nothing (read in the claim's own transaction).
    if let Some(computer) = crate::asks::cut_origin_in(tx, turn)? {
        return Ok(Some(Fence::Cut(computer)));
    }
    if let Some(computer) = crate::asks::busy_origin_in(tx, turn)? {
        return Ok(Some(Fence::Busy(computer)));
    }
    if super::sched_run::paused_in(tx, turn)? {
        return Ok(Some(Fence::Paused));
    }
    Ok(super::sched_run::share_off_in(tx, turn)?.then_some(Fence::ShareOff))
}

/// After a claim refused by `fence` (its transaction rolled back): if that fence cancels, cancels the request's turn in
/// its own write, so nothing retries it for ever. Only a `queued` or `parked` turn of this person is touched (a turn
/// already claimed, running or finished is another path's); repeating it, or two claimers racing on the same turn,
/// changes nothing the second time. Returns the fence that applied, if any. A failure of the write leaves the turn
/// queued for the next attempt and is logged with the fence's reason.
pub(crate) fn cancel_fenced(
    core: &mut Core,
    req: &NewClaim<'_>,
    fence: &Fence,
    now: i64,
) -> Option<Fence> {
    if !fence.cancels() {
        return None;
    }
    let done = (|| {
        let tx = core.claim_tx()?;
        // The fence only moves one way, but the write re-checks it: a stale view cancels nothing.
        let held = match req.turn {
            Some(turn) => held_in(&tx, turn)?.filter(Fence::cancels),
            None => None,
        };
        if let (Some(_), Some(turn)) = (&held, req.turn) {
            tx.execute(
                "UPDATE turns SET state = 'cancelled', parked_reason = NULL, parked_at = NULL, finished_at = ?4
                 WHERE id = ?1 AND conversation = ?2 AND person = ?3 AND state IN ('queued', 'parked')",
                params![turn, req.conversation, req.person, now],
            )?;
        }
        tx.commit()?;
        Ok::<_, Error>(held)
    })();
    match done {
        Ok(held) => held,
        Err(e) => {
            kith_kernel::log::note(&format!(
                "claims: could not cancel turn {:?} of {} ({}): {e}",
                req.turn,
                req.conversation,
                fence.reason()
            ));
            None
        }
    }
}

/// Step 1: re-check may (the caller's, other lanes' tables), take the claim and mark the turn claimed, in one
/// transaction. The partial index `claims_one_writer` is the last word on a second writer. Refused until this
/// generation's reconcile has committed (step 5).
pub(crate) fn claim(core: &mut Core, req: &NewClaim<'_>, now: i64) -> Result<Claimed> {
    refuse_direct_turn(req.kind, cfg!(test))?;
    let claimed = (|| {
        let generation = core.generation();
        let tx = core.claim_tx()?;
        let claimed = claim_checked_in(&tx, generation, req, now)?;
        tx.commit()?;
        Ok::<_, Error>(claimed)
    })()?;
    match claimed {
        Ok(c) => Ok(c),
        Err(fence) => {
            // The refusal rolled back; a stopped ask's turn is cancelled in its own write. Busy and held refusals take no
            // second write.
            cancel_fenced(core, req, &fence, now);
            Err(fence.refusal(req))
        }
    }
}

/// [`claim`] inside the caller's open `claim_tx` (the caller commits; `generation` is the core's own). For a caller that
/// writes more rows in the same transaction as the claim (M3-9b's session row), so a failure of the later write rolls the
/// claim back and the generation check covers both.
pub(crate) fn claim_in(
    tx: &Transaction<'_>,
    generation: i64,
    req: &NewClaim<'_>,
    now: i64,
) -> Result<Claimed> {
    refuse_direct_turn(req.kind, cfg!(test))?;
    claim_checked_in(tx, generation, req, now)?.map_err(|fence| fence.refusal(req))
}

/// A turn's claim chooses its account, so it is made by `accounts::failover::claim_next` (which calls
/// [`claim_checked_in`] itself), never by [`claim`] or [`claim_in`]. Tests build claims directly (`direct_ok`).
pub(super) fn refuse_direct_turn(kind: Kind, direct_ok: bool) -> Result<()> {
    if kind == Kind::Turn && !direct_ok {
        return Err(Error::BadParams(
            "kith-core: a turn claim is made by claim_next, which picks its account".into(),
        ));
    }
    Ok(())
}

/// [`claim_in`] that hands back the [`Fence`] it refused on (`Ok(Err(fence))`) instead of an error, so the caller cancels
/// the turn only for a fence and takes no second write for a busy or held refusal.
pub(crate) fn claim_checked_in(
    tx: &Transaction<'_>,
    generation: i64,
    req: &NewClaim<'_>,
    now: i64,
) -> Result<std::result::Result<Claimed, Fence>> {
    if req.kind == Kind::External && req.process.is_none() {
        return Err(Error::BadParams(
            "kith-core: an external claim needs its pid and start time".into(),
        ));
    }
    if reconciled(tx)? != Some(generation) {
        return Err(Error::Refused(format!(
            "kith-core: claims wait for the reconcile of generation {generation}"
        )));
    }
    let known: Option<i64> = tx
        .query_row(
            "SELECT 1 FROM conversations WHERE id = ?1",
            [req.conversation],
            |r| r.get(0),
        )
        .optional()?;
    if known.is_none() {
        return Err(Error::Refused(format!(
            "kith-core: no conversation {}",
            req.conversation
        )));
    }
    if let Some(fence) = fence_in(tx, req)? {
        return Ok(Err(fence));
    }
    let writer: Option<(i64, String)> = tx
        .query_row(
            "SELECT claim_id, state FROM claims
             WHERE conversation = ?1 AND state IN ('claimed', 'running', 'ending')",
            [req.conversation],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((id, state)) = writer {
        return Err(Error::Refused(format!(
            "kith-core: conversation {} has a writer: claim {id} is {state}",
            req.conversation
        )));
    }
    let claim_id = Core::next_claim_id(tx)?;
    let (pid, started) = req
        .process
        .map_or((None, None), |(p, s)| (Some(p), Some(s)));
    tx.execute(
        "INSERT INTO claims (claim_id, conversation, generation, kind, state, holder_instance, person, turn, pid,
                             pid_started, account, created_at, claimed_at)
         VALUES (?1, ?2, ?3, ?4, 'claimed', ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11)",
        params![
            claim_id,
            req.conversation,
            generation,
            req.kind.as_str(),
            req.holder_instance,
            req.person,
            req.turn,
            pid,
            started,
            req.account,
            now
        ],
    )?;
    if let Some(turn) = req.turn {
        let n = tx.execute(
            "UPDATE turns SET claim_id = ?1, state = 'claimed', parked_reason = NULL, parked_at = NULL
             WHERE id = ?2 AND conversation = ?3 AND state IN ('queued', 'parked') AND person = ?4
               AND (deadline IS NULL OR deadline > ?5)",
            params![claim_id, turn, req.conversation, req.person, now],
        )?;
        if n != 1 {
            // Not waiting, past its deadline (expire_parked has not swept it yet), or another person's turn: a claim
            // for one person must not run another's, or the second person's revoke would miss the run.
            return Err(Error::Refused(format!(
                "kith-core: turn {turn} is not waiting for {} in conversation {}",
                req.person, req.conversation
            )));
        }
    }
    Ok(Ok(Claimed {
        claim_id,
        generation,
    }))
}

/// Step 3, the redeem: CAS `claimed -> running`, only while the claim is still the writer slot (`claims_one_writer`
/// lets no other live claim exist, so a `claimed` row is the current one), recording the redeemer's pid, start time and
/// holder instance, and the turn `running`. Anything else changes nothing; a retried redeem by the same process is
/// answered `again`. No epoch check here: `revoke_person` already moves the person's live claims off `claimed`, so a
/// redeem after a revoke fails this CAS (and a refused epoch would only leave the claim stuck `claimed`).
pub(crate) fn redeem(
    core: &mut Core,
    claim_id: i64,
    pid: u32,
    started: &str,
    holder_instance: &str,
    now: i64,
) -> Result<Redeemed> {
    let tx = core.claim_tx()?;
    // A process a terminal's idle-kill (or a revoke) has marked is on its way out: a claim redeemed on it would run a turn
    // on an engine that is about to be killed under it. The claim stays `claimed` for the caller to stop and put back (the
    // marked process is gone before the turn claims again). A retried redeem of a claim already running there is not new.
    let marked: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM warm_procs WHERE pid = ?1 AND started = ?2 AND kill_at IS NOT NULL)",
        params![pid, started],
        |r| r.get(0),
    )?;
    if marked && row(&tx, claim_id)?.is_none_or(|r| r.state == "claimed") {
        return Ok(Redeemed::Refused("killing".into()));
    }
    // An `external` claim has its own process and no stub: a stray redeem must not overwrite the run's pid.
    let n = tx.execute(
        "UPDATE claims SET state = 'running', running_at = ?2, pid = ?3, pid_started = ?4, holder_instance = ?5
         WHERE claim_id = ?1 AND state = 'claimed' AND kind <> 'external'",
        params![claim_id, now, pid, started, holder_instance],
    )?;
    if n == 1 {
        tx.execute(
            "UPDATE turns SET state = 'running', started_at = ?2 WHERE claim_id = ?1 AND state = 'claimed'",
            params![claim_id, now],
        )?;
        tx.commit()?;
        return Ok(Redeemed::Running { again: false });
    }
    Ok(match row(&tx, claim_id)? {
        None => Redeemed::Refused("unknown".into()),
        Some(r)
            if r.state == "running"
                && r.pid == Some(i64::from(pid))
                && r.pid_started.as_deref() == Some(started) =>
        {
            Redeemed::Running { again: true }
        }
        Some(r) => Redeemed::Refused(r.state),
    })
}

/// The report kinds in precedence order (step 4): the first that applies wins, the rest are acked with it.
const PRECEDENCE: [&str; 4] = ["done", "exit", "busy", "spawned"];

/// Steps 3 (busy) and 4: keeps what the holder or stub said about a claim (`INSERT OR IGNORE`, so a retry and a late
/// `busy` change nothing already kept), then acts on the unacked reports of the claim if it is the conversation's newest.
/// `body` is JSON; `pid` (and for `spawned` `started`) say which process it is about.
pub(crate) fn report(
    core: &mut Core,
    claim_id: i64,
    kind: &str,
    body: &str,
    now: i64,
) -> Result<Reported> {
    if !PRECEDENCE.contains(&kind) {
        return Err(Error::BadParams(format!(
            "kith-core: no such report kind {kind}"
        )));
    }
    let tx = core.claim_tx()?;
    let Some(claim) = row(&tx, claim_id)? else {
        return Ok(Reported::Unknown);
    };
    // Keyed by the process it names, so another process's report of the same kind never shadows the writer's own.
    let said = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|b| b.get("pid").and_then(serde_json::Value::as_i64))
        .unwrap_or(0);
    tx.execute(
        "INSERT OR IGNORE INTO reports (claim_id, kind, pid, body, received_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![claim_id, kind, said, body, now],
    )?;
    let mut unacked: Vec<(String, String)> = Vec::new();
    {
        let mut st = tx.prepare(
            "SELECT kind, body FROM reports WHERE claim_id = ?1 AND acked_at IS NULL ORDER BY received_at, pid",
        )?;
        for r in st.query_map([claim_id], |r| Ok((r.get(0)?, r.get(1)?)))? {
            unacked.push(r?);
        }
    }
    reaped_report(&tx, claim_id, &claim, &unacked, now)?;
    let mut applied = None;
    if is_newest(&tx, claim_id, &claim.conversation)? {
        'kinds: for k in PRECEDENCE {
            for (_, b) in unacked.iter().filter(|(uk, _)| uk == k) {
                if apply(&tx, claim_id, k, b, now)? {
                    applied = Some(k);
                    break 'kinds;
                }
            }
        }
    }
    // Marking an account out is a fact about the account, not about the claim or the turn: the writer's own out-of-usage
    // exit counts whatever state the claim is in (a `done` that won the batch, a claim `end_gone` already ended, an older
    // claim). `extend_only` makes a repeat harmless.
    let could_be_writer = claim.pid.is_some() || claim.state == "claimed";
    for (_, b) in unacked.iter().filter(|(uk, _)| uk == "exit") {
        crate::accounts::failover::mark_out_of_usage(
            &tx,
            claim_id,
            claim.pid,
            could_be_writer,
            b,
            now,
        )?;
    }
    tx.execute(
        "UPDATE reports SET acked_at = ?2 WHERE claim_id = ?1 AND acked_at IS NULL",
        params![claim_id, now],
    )?;
    tx.commit()?;
    Ok(Reported::Stored { applied })
}

fn is_external(tx: &Transaction<'_>, claim_id: i64) -> Result<bool> {
    Ok(tx.query_row(
        "SELECT kind = 'external' FROM claims WHERE claim_id = ?1",
        [claim_id],
        |r| r.get(0),
    )?)
}

/// Acts on one kept report. True when it changed the claim.
fn apply(tx: &Transaction<'_>, claim_id: i64, kind: &str, body: &str, now: i64) -> Result<bool> {
    let b: serde_json::Value = serde_json::from_str(body).unwrap_or(serde_json::Value::Null);
    let said_pid = b.get("pid").and_then(serde_json::Value::as_i64);
    match kind {
        "done" | "exit" => {
            // A report that names a process other than the one the redeem recorded (or none) is about another process of
            // the same claim (a respawn that lost the lock). It says nothing about the writer, so it ends nothing.
            let Some(r) = row(tx, claim_id)? else {
                return Ok(false);
            };
            if r.pid.is_some() && said_pid.is_some() && said_pid != r.pid {
                return Ok(false);
            }
            if r.pid.is_none() && r.state != "claimed" {
                return Ok(false);
            }
            // A report that names no process cannot be matched to the writer's: the claim stays the writer (`ending`)
            // and `end_gone` ends it once the recorded process is gone.
            let nameless = r.pid.is_some() && said_pid.is_none();
            // A detached run's launcher may have died alone (R3a): its report only says so, and its group may still write.
            let detached = super::detached::holds_after_report(tx, claim_id)?;
            let n = if nameless || detached {
                tx.execute(
                    "UPDATE claims SET state = 'ending', end_reason = COALESCE(end_reason, ?2)
                     WHERE claim_id = ?1 AND state IN ('claimed', 'running')",
                    params![claim_id, kind],
                )?
            } else {
                tx.execute(
                    "UPDATE claims SET state = 'ended', ended_at = ?2, end_reason = COALESCE(end_reason, ?3)
                     WHERE claim_id = ?1 AND state IN ('claimed', 'running', 'ending')",
                    params![claim_id, now, kind],
                )?
            };
            if n == 1 && detached {
                // The turn stays `running`: `end_gone` finishes it once the group is gone.
            } else if n == 1 {
                if kind == "done" {
                    tx.execute(
                        "UPDATE turns SET state = 'done', finished_at = ?2
                         WHERE claim_id = ?1 AND state IN ('claimed', 'running')",
                        params![claim_id, now],
                    )?;
                } else if is_external(tx, claim_id)? {
                    // A scheduled run (kind `external`, attached by `claim.attach`) that exits badly is over: its prompt went
                    // out, so it is never put back.
                    tx.execute(
                        "UPDATE turns SET state = 'failed', finished_at = ?2 WHERE claim_id = ?1 AND state IN ('claimed', 'running')",
                        params![claim_id, now],
                    )?;
                } else {
                    requeue_turn(tx, claim_id)?;
                    // The account ran out (M3-9b): the same ack records why, so the turn's next claim skips the account.
                    // The account's own mark is written by `report`, which also sees the exits this branch never applies.
                    if crate::accounts::failover::says_out_of_usage(&b) {
                        crate::accounts::failover::on_exit(tx, claim_id)?;
                    }
                }
            }
            Ok(n == 1)
        }
        "busy" => {
            // A busy names the stub that found the lock taken; with a recorded stub, only that one's counts (same rule as
            // done and exit: a nameless busy is ignored).
            if let Some(r) = row(tx, claim_id)?
                && r.pid.is_some()
                && said_pid != r.pid
            {
                return Ok(false);
            }
            let n = tx.execute(
                "UPDATE claims SET state = 'ended', ended_at = ?2, end_reason = 'busy'
                 WHERE claim_id = ?1 AND state = 'claimed'",
                params![claim_id, now],
            )?;
            if n == 1 {
                tx.execute(
                    "UPDATE turns SET state = 'parked', parked_reason = 'lock_busy', parked_at = ?2, claim_id = NULL
                     WHERE claim_id = ?1 AND state IN ('claimed', 'running')",
                    params![claim_id, now],
                )?;
            }
            Ok(n == 1)
        }
        _ => {
            // spawned: the holder started the stub; record its process so a lost redeem still leaves a pid to kill.
            let (Some(pid), Some(started)) = (
                said_pid,
                b.get("started").and_then(serde_json::Value::as_str),
            ) else {
                return Ok(false);
            };
            let n = tx.execute(
                "UPDATE claims SET pid = ?2, pid_started = ?3
                 WHERE claim_id = ?1 AND state = 'claimed' AND pid IS NULL",
                params![claim_id, pid, started],
            )?;
            Ok(n == 1)
        }
    }
}

/// Step 3, revoke or stop: CAS `claimed | running -> ending` (still the writer; the kill is re-sent until the process
/// is gone) and the turn cancelled, or requeued when `requeue`. `None` when the claim is not live. An `ending` claim
/// answers its kill again.
pub(crate) fn stop(
    core: &mut Core,
    claim_id: i64,
    reason: &str,
    requeue: bool,
    now: i64,
) -> Result<Option<Kill>> {
    let tx = core.claim_tx()?;
    let kill = stop_in(&tx, claim_id, reason, requeue, now)?;
    tx.commit()?;
    Ok(kill)
}

/// [`stop`] inside a transaction the caller began (`Core::claim_tx`) and commits, for a caller that stops several claims
/// and settles its own rows in the same step (the ask tree's end).
pub(crate) fn stop_in(
    tx: &Transaction<'_>,
    claim_id: i64,
    reason: &str,
    requeue: bool,
    now: i64,
) -> Result<Option<Kill>> {
    stop_as(
        tx,
        claim_id,
        reason,
        if requeue {
            Outcome::Requeue
        } else {
            Outcome::Cancel
        },
        now,
    )
}

/// [`stop`] with the turn's fate named (`hostclaim.stop`'s `outcome`).
pub(crate) fn stop_with(
    core: &mut Core,
    claim_id: i64,
    reason: &str,
    outcome: Outcome,
    now: i64,
) -> Result<Option<Kill>> {
    let tx = core.claim_tx()?;
    let kill = stop_as(&tx, claim_id, reason, outcome, now)?;
    tx.commit()?;
    Ok(kill)
}

/// What a stop does to the claim's turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// The stop is the user's, a revoke's or a take-over's: the turn is cancelled.
    Cancel,
    /// The turn goes back in the queue.
    Requeue,
    /// The host ended a turn that finished (a room turn's end, `hostclaim.stop` with `outcome: done`): the turn is `done`, not
    /// cancelled. Only for a claim that had a process: a claim that never ran has no turn to call done.
    Done,
}

/// [`stop_in`] with the turn's fate named.
pub(crate) fn stop_as(
    tx: &Transaction<'_>,
    claim_id: i64,
    reason: &str,
    outcome: Outcome,
    now: i64,
) -> Result<Option<Kill>> {
    let settle = |tx: &Transaction<'_>| match outcome {
        Outcome::Requeue => requeue_turn(tx, claim_id),
        Outcome::Cancel => cancel_turn(tx, claim_id, now),
        Outcome::Done => finish_turn(tx, claim_id, "done", now),
    };
    // Never redeemed and no process recorded: nothing can be writing, so it ends by CAS (a late redeem then fails)
    // instead of sticking at `ending`, which has no pid for `end_gone` to wait on.
    let unspawned = tx.execute(
        "UPDATE claims SET state = 'ended', ended_at = ?2, end_reason = ?3
         WHERE claim_id = ?1 AND state = 'claimed' AND pid IS NULL",
        params![claim_id, now, reason],
    )?;
    if unspawned == 1 {
        if outcome == Outcome::Requeue {
            requeue_turn(tx, claim_id)?;
        } else {
            cancel_turn(tx, claim_id, now)?;
        }
        return Ok(None);
    }
    let n = tx.execute(
        "UPDATE claims SET state = 'ending', end_reason = ?2
         WHERE claim_id = ?1 AND state IN ('claimed', 'running')",
        params![claim_id, reason],
    )?;
    if n == 1 {
        settle(tx)?;
    } else if outcome == Outcome::Done
        && row(tx, claim_id)?.is_some_and(|r| r.state == "ended" && is_reaped(&r))
    {
        // The reaper ended the claim before this stop got through: the turn it left running is the one that finished.
        settle(tx)?;
    }
    let kill = match row(tx, claim_id)? {
        Some(r) if r.state == "ending" => Some(kill_of(claim_id, r.pid, r.pid_started)),
        _ => None,
    };
    Ok(kill)
}

/// The run an ask started, as the ask recorded it. `claim_id` is set for an ask made since the column existed and names
/// the run's claim exactly; an older row has only the `pid`, and stop matches by that.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AskRun {
    pub pid: Option<i64>,
    pub claim_id: Option<i64>,
}

/// What a conversation's automated work stops (`kith ask --end` of the ask that runs it): its queued and parked turns are
/// cancelled, and each live claim of kind `turn` goes through [`stop_in`] (the turn cancelled, the kill returned to be
/// re-sent until the process is gone; an unspawned claim ends at once), and so does an `external` claim whose pid is the
/// one the ask recorded (`ask`: the ask's own `--direct` run, by its claim id, or by its pid for an older ask). A person's writers are left alone: a queued take-over
/// and a terminal or other external claim are what someone resumed to steer the thread, and the stop is what frees the
/// writer for them. Safe to repeat: a second call finds nothing queued and answers an `ending` claim's kill again.
pub(crate) fn stop_conversation_in(
    tx: &Transaction<'_>,
    conversation: &str,
    ask: AskRun,
    reason: &str,
    now: i64,
) -> Result<Vec<Kill>> {
    tx.execute(
        "UPDATE turns SET state = 'cancelled', parked_reason = NULL, parked_at = NULL, finished_at = ?2
         WHERE conversation = ?1 AND state IN ('queued', 'parked')",
        params![conversation, now],
    )?;
    let live: Vec<i64> = {
        let mut st = tx.prepare(
            "SELECT claim_id FROM claims
             WHERE conversation = ?1 AND state IN ('claimed', 'running', 'ending')
               AND (kind = 'turn' OR (kind = 'external'
                    AND CASE WHEN ?3 IS NOT NULL THEN claim_id = ?3 ELSE pid = ?2 END))",
        )?;
        st.query_map(params![conversation, ask.pid, ask.claim_id], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?
    };
    let mut kills = Vec::new();
    for id in live {
        kills.extend(stop_in(tx, id, reason, false, now)?);
    }
    Ok(kills)
}

/// Step 6: the person's queued and parked turns are cancelled, their queued take-overs ended, and their live claims go
/// to `ending` (kills returned, to be re-sent until gone).
///
/// Call it only after the authority revoke is visible to the may check, or in the same transaction: run first, a claim
/// could read the new epoch, pass the stale may check and commit after this sweep. `person` is the principal
/// `claims.person` holds, so a person's bots (whose runs hold the bot principal) each need their own call.
pub(crate) fn revoke_person(core: &mut Core, person: &str, now: i64) -> Result<Revoked> {
    let tx = core.claim_tx()?;
    // A claim that checked may before this commit sees the bump and is refused.
    tx.execute(
        "INSERT INTO meta (key, value) VALUES (?1, '1')
         ON CONFLICT (key) DO UPDATE SET value = CAST(value AS INTEGER) + 1",
        [format!("{REVOKED}{person}")],
    )?;
    // R-c: the processes of a basis person are found while their turns' claims are still live; the kills join the claims'.
    let warm_kill = warm::revoke_in(&tx, person, now)?;
    let cancelled_turns = tx.execute(
        "UPDATE turns SET state = 'cancelled', parked_reason = NULL, parked_at = NULL, finished_at = ?2
         WHERE (person = ?1 OR id IN (SELECT turn FROM turn_people WHERE person = ?1))
           AND state IN ('queued', 'parked')",
        params![person, now],
    )?;
    // A turn the reaper left running under the claim it ended ([`reap_gone_turns`]) is not live, so the sweep below finds nothing of
    // it; it is cancelled here, or a late `exit` would put a revoked person's turn back in the queue.
    tx.execute(
        "UPDATE turns SET state = 'cancelled', finished_at = ?2
         WHERE (person = ?1 OR id IN (SELECT turn FROM turn_people WHERE person = ?1))
           AND state IN ('claimed', 'running')
           AND claim_id IN (SELECT claim_id FROM claims WHERE state = 'ended' AND kind = 'turn' AND end_reason = ?3)",
        params![person, now, REAPED],
    )?;
    tx.execute(
        "UPDATE claims SET state = 'ended', ended_at = ?2, end_reason = 'revoked'
         WHERE person = ?1 AND state = 'queued'",
        params![person, now],
    )?;
    let mut live: Vec<(i64, Option<i64>, Option<String>)> = Vec::new();
    {
        let mut st = tx.prepare(
            "SELECT claim_id, pid, pid_started FROM claims
             WHERE (person = ?1 OR turn IN (SELECT turn FROM turn_people WHERE person = ?1))
               AND state IN ('claimed', 'running', 'ending')",
        )?;
        for r in st.query_map([person], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))? {
            live.push(r?);
        }
    }
    let mut kill = Vec::new();
    for (id, pid, started) in live {
        let unspawned = tx.execute(
            "UPDATE claims SET state = 'ended', ended_at = ?2, end_reason = 'revoked'
             WHERE claim_id = ?1 AND state = 'claimed' AND pid IS NULL",
            params![id, now],
        )?;
        if unspawned == 1 {
            cancel_turn(&tx, id, now)?;
            continue;
        }
        let n = tx.execute(
            "UPDATE claims SET state = 'ending', end_reason = 'revoked'
             WHERE claim_id = ?1 AND state IN ('claimed', 'running')",
            [id],
        )?;
        if n == 1 {
            cancel_turn(&tx, id, now)?;
        } else {
            // Already `ending` from a nameless done/exit (or out of usage): that reason is not a kill, so the daemon's
            // re-send would skip this process after a lost signal. The revoke makes it one.
            tx.execute(
                "UPDATE claims SET end_reason = 'revoked' WHERE claim_id = ?1 AND state = 'ending'",
                [id],
            )?;
        }
        kill.push(kill_of(id, pid, started));
    }
    warm::merge_kills(&mut kill, warm_kill);
    tx.commit()?;
    Ok(Revoked {
        cancelled_turns,
        kill,
    })
}

/// True when the system says this recorded process and everything it started in its group are gone: the pid has another
/// start time (reused, which the system does not do while a group of that id has a process left), or there is no such
/// pid and no orphan group of it ([`Liveness::orphan_group`]: a holder spawn's stub leads its group; its engine runs in
/// it and may outlive it). A group at a gone pid whose record is not from this boot (a reboot, an empty or `lstart`
/// record) is a stranger's and holds nothing. A probe that cannot tell is not "gone".
pub(super) fn recorded_gone(live: &dyn Liveness, pid: u32, started: &str) -> bool {
    match live.start(pid) {
        Some(current) => !same_process(started, &current),
        None => live.gone(pid) && !live.orphan_group(pid, started),
    }
}

/// `ending -> ended` (and a `--direct` run's `claimed -> ended`), only once the recorded process and its group are confirmed gone. A
/// `running` host turn claim whose process is gone is the reaper's ([`reap_gone_turns`], the daemon's tick), not this. Reads, probes outside any transaction, then one
/// CAS per claim that still names the same process. Returns the claims it ended.
pub(crate) fn end_gone(core: &mut Core, live: &dyn Liveness, now: i64) -> Result<Vec<i64>> {
    let mut candidates: Vec<(i64, i64, String)> = Vec::new();
    {
        let mut st = core.conn().prepare(
            "SELECT claim_id, pid, pid_started FROM claims
             WHERE (state = 'ending' OR (kind = 'external' AND state IN ('claimed', 'running')))
               AND pid IS NOT NULL AND pid_started IS NOT NULL",
        )?;
        for r in st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))? {
            candidates.push(r?);
        }
    }
    let gone: Vec<_> = candidates
        .into_iter()
        .filter(|(_, pid, started)| {
            u32::try_from(*pid).is_ok_and(|p| recorded_gone(live, p, started))
        })
        .collect();
    if gone.is_empty() {
        return Ok(Vec::new());
    }
    let tx = core.claim_tx()?;
    let mut ended = Vec::new();
    for (id, pid, started) in gone {
        let n = tx.execute(
            "UPDATE claims SET state = 'ended', ended_at = ?2, end_reason = COALESCE(end_reason, 'gone')
             WHERE claim_id = ?1 AND pid = ?3 AND pid_started = ?4
               AND (state = 'ending' OR (kind = 'external' AND state IN ('claimed', 'running')))",
            params![id, now, pid, started],
        )?;
        if n == 1 {
            ended.push(id);
            // A detached run (an external claim with a turn) whose process and group are gone: `done` when it reported done,
            // else failed (outcome unknown: its prompt went out) and never put back. A claim that never got a process is the
            // adopt's.
            tx.execute(
                &format!(
                    "UPDATE turns SET state = {}, finished_at = ?2 WHERE claim_id = ?1 AND state IN ('claimed', 'running')
                       AND (SELECT kind FROM claims WHERE claim_id = ?1) = 'external'",
                    super::detached::END_STATE
                ),
                params![id, now],
            )?;
        }
    }
    tx.commit()?;
    Ok(ended)
}

/// The `end_reason` of a claim [`reap_gone_turns`] ended.
pub(crate) const REAPED: &str = "gone";

/// How long a running host turn claim's process and group must have been seen gone before the reaper ends the claim. The host
/// sends an end the core did not take again every 2 s (`SLOW` in the host's `agent/bot/writer_wait.rs`) and waits up to 3 s for the
/// group to go (`CoreWriter::settle_gone`), so its own end, which also settles the turn, has this long to land first.
pub(crate) const REAP_GRACE_MS: i64 = 30_000;

/// How long a turn may stay `running` under a claim the reaper ended before it is failed: the host's late `done` or `exit` (a host
/// restarted in between has none to send) settles it sooner.
pub(crate) const REAPED_TURN_MS: i64 = 10 * 60_000;

/// When each running host turn claim's process was first seen gone: claim id -> (pid, start stamp, ms). The daemon's tick keeps it
/// in memory; a core restart starts the grace over, which only delays the end.
pub(crate) type GoneSeen = std::collections::HashMap<i64, (i64, String, i64)>;

fn is_reaped(r: &Row) -> bool {
    r.kind == "turn" && r.end_reason.as_deref() == Some(REAPED)
}

/// A `running` claim of the serve host's whose recorded process (the stub) and the group it led have been gone for
/// [`REAP_GRACE_MS`] is ended (`end_reason` gone): the host's own end never came (its stop was lost and its actor let the turn go,
/// or the host was replaced), and `end_gone` ends only `ending` claims, so the row held the conversation for ever. The turn is not
/// touched here: a late `done` or `exit` still settles it ([`reaped_report`]), and one nobody settles is failed
/// [`REAPED_TURN_MS`] after the claim ended, never put back (its prompt went out). The reaper only ends: it never requeues, and a
/// revoke's cancel of the person's turns covers a turn it left running ([`revoke_person`]).
///
/// Which claims: kind `turn`, `running`, a host instance (a holder's claims are the holder's, a terminal's the terminal's), with a
/// pid and start recorded; the judgement is [`recorded_gone`] (a stub gone with its group alive is not gone, a probe that cannot tell
/// is not gone, a reused pid is). `seen` is what the tick remembers between passes. The end is a CAS on the pid and start the
/// probe read, so a claim made on the conversation after it is never the one ended. Returns what it ended and failed, for the
/// daemon's log ([`Reaped`]).
pub(crate) fn reap_gone_turns(
    core: &mut Core,
    live: &dyn Liveness,
    now: i64,
    seen: &mut GoneSeen,
) -> Result<Reaped> {
    let mut candidates: Vec<(i64, i64, String)> = Vec::new();
    {
        let mut st = core.conn().prepare(
            "SELECT claim_id, pid, pid_started, holder_instance FROM claims
             WHERE kind = 'turn' AND state = 'running' AND pid IS NOT NULL AND pid_started IS NOT NULL
               AND holder_instance IS NOT NULL",
        )?;
        for r in st.query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, String>(3)?))
        })? {
            let (id, pid, started, instance) = r?;
            if is_host_instance(&instance) {
                candidates.push((id, pid, started));
            }
        }
    }
    seen.retain(|id, _| candidates.iter().any(|(c, ..)| c == id));
    let mut due: Vec<(i64, i64, String, i64)> = Vec::new();
    for (id, pid, started) in candidates {
        let gone = u32::try_from(pid).is_ok_and(|p| recorded_gone(live, p, &started));
        if !gone {
            seen.remove(&id);
            continue;
        }
        let first = match seen.get(&id) {
            Some((p, s, since)) if *p == pid && *s == started => *since,
            _ => {
                seen.insert(id, (pid, started.clone(), now));
                now
            }
        };
        if now.saturating_sub(first) >= REAP_GRACE_MS {
            due.push((id, pid, started, now.saturating_sub(first)));
        }
    }
    let stale_before = now.saturating_sub(REAPED_TURN_MS);
    let stale: bool = core.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM turns WHERE state IN ('claimed', 'running')
           AND claim_id IN (SELECT claim_id FROM claims
                            WHERE kind = 'turn' AND state = 'ended' AND end_reason = ?2 AND ended_at <= ?1))",
        params![stale_before, REAPED],
        |r| r.get(0),
    )?;
    if due.is_empty() && !stale {
        return Ok(Reaped::default());
    }
    let tx = core.claim_tx()?;
    let mut out = Reaped::default();
    for (id, pid, started, gone_ms) in due {
        let n = tx.execute(
            "UPDATE claims SET state = 'ended', ended_at = ?2, end_reason = ?5
             WHERE claim_id = ?1 AND pid = ?3 AND pid_started = ?4 AND kind = 'turn' AND state = 'running'",
            params![id, now, pid, started, REAPED],
        )?;
        if n == 1 {
            out.ended.push(ReapedClaim::read(&tx, id, gone_ms)?);
        }
        seen.remove(&id);
    }
    // The backstop: a turn the reaper left running that nobody settled in time. Failed, never requeued: its prompt went out.
    {
        let mut st = tx.prepare(
            "SELECT t.id, t.claim_id, v.agent, t.person, k.ended_at FROM turns t
               JOIN conversations v ON v.id = t.conversation
               JOIN claims k ON k.claim_id = t.claim_id
              WHERE t.state IN ('claimed', 'running')
                AND k.kind = 'turn' AND k.state = 'ended' AND k.end_reason = ?2 AND k.ended_at <= ?1",
        )?;
        let rows = st.query_map(params![stale_before, REAPED], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })?;
        for r in rows {
            let (turn, claim, agent, person, ended_at) = r?;
            out.failed.push(FailedTurn {
                turn,
                claim,
                agent,
                room: room_of(&person),
                waited_ms: now.saturating_sub(ended_at),
            });
        }
    }
    tx.execute(
        "UPDATE turns SET state = 'failed', finished_at = ?1
         WHERE state IN ('claimed', 'running')
           AND claim_id IN (SELECT claim_id FROM claims
                            WHERE kind = 'turn' AND state = 'ended' AND end_reason = ?3 AND ended_at <= ?2)",
        params![now, stale_before, REAPED],
    )?;
    tx.commit()?;
    Ok(out)
}

/// What one pass of [`reap_gone_turns`] did, for the daemon's log: the claims it ended and the turns the backstop failed.
#[derive(Debug, Default)]
pub(crate) struct Reaped {
    pub ended: Vec<ReapedClaim>,
    pub failed: Vec<FailedTurn>,
}

/// A claim the reaper ended. Ids and names only: never the prompt or anything the turn said.
#[derive(Debug)]
pub(crate) struct ReapedClaim {
    pub claim: i64,
    pub turn: Option<i64>,
    pub agent: String,
    pub room: Option<String>,
    /// How long the process and its group had been seen gone when the claim ended.
    pub gone_ms: i64,
}

/// A turn the backstop failed: it stayed `running` under a reaped claim for [`REAPED_TURN_MS`] and no late report settled it.
#[derive(Debug)]
pub(crate) struct FailedTurn {
    pub turn: i64,
    pub claim: i64,
    pub agent: String,
    pub room: Option<String>,
    pub waited_ms: i64,
}

/// The room a turn's person names (`room-<group>-<n>`), when it is a room turn.
fn room_of(person: &str) -> Option<String> {
    person.strip_prefix("room-").map(str::to_owned)
}

impl ReapedClaim {
    fn read(tx: &Transaction<'_>, claim: i64, gone_ms: i64) -> Result<Self> {
        let (turn, agent, person): (Option<i64>, String, String) = tx.query_row(
            "SELECT c.turn, v.agent, c.person FROM claims c JOIN conversations v ON v.id = c.conversation
              WHERE c.claim_id = ?1",
            [claim],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        Ok(Self {
            claim,
            turn,
            agent,
            room: room_of(&person),
            gone_ms,
        })
    }

    /// The `core.log` line: `daemon: info: reaped claim 7 (turn 12, agent coder, room g-1): process and group gone 31 s, the host did not end it`.
    pub(crate) fn line(&self) -> String {
        let turn = self.turn.map_or(String::new(), |t| format!("turn {t}, "));
        format!(
            "daemon: info: reaped claim {} ({turn}{}): process and group gone {} s, the host did not end it",
            self.claim,
            who(&self.agent, self.room.as_deref()),
            self.gone_ms / 1000
        )
    }
}

impl FailedTurn {
    /// The `core.log` line: `daemon: warn: turn 12 failed under reaped claim 7 (agent coder, room g-1): no end was reported in 600 s`.
    pub(crate) fn line(&self) -> String {
        format!(
            "daemon: warn: turn {} failed under reaped claim {} ({}): no end was reported in {} s",
            self.turn,
            self.claim,
            who(&self.agent, self.room.as_deref()),
            self.waited_ms / 1000
        )
    }
}

fn who(agent: &str, room: Option<&str>) -> String {
    room.map_or_else(
        || format!("agent {agent}"),
        |r| format!("agent {agent}, room {r}"),
    )
}

/// A `done` or `exit` that comes after [`reap_gone_turns`] ended the claim: the host's end, late. It settles the turn the reaper left
/// running as it would have (`done` -> done; `exit` -> put back, and the account marked when it ran out of usage) whether or not
/// the claim is still the conversation's newest. A report naming another process than the recorded one is about another process
/// and settles nothing.
fn reaped_report(
    tx: &Transaction<'_>,
    claim_id: i64,
    claim: &Row,
    unacked: &[(String, String)],
    now: i64,
) -> Result<()> {
    if claim.state != "ended" || !is_reaped(claim) {
        return Ok(());
    }
    for kind in ["done", "exit"] {
        for (_, body) in unacked.iter().filter(|(k, _)| k == kind) {
            let b: serde_json::Value =
                serde_json::from_str(body).unwrap_or(serde_json::Value::Null);
            let said = b.get("pid").and_then(serde_json::Value::as_i64);
            if claim.pid.is_some() && said.is_some() && said != claim.pid {
                continue;
            }
            if kind == "done" {
                finish_turn(tx, claim_id, "done", now)?;
            } else {
                requeue_turn(tx, claim_id)?;
                if crate::accounts::failover::says_out_of_usage(&b) {
                    crate::accounts::failover::on_exit(tx, claim_id)?;
                }
            }
            return Ok(());
        }
    }
    Ok(())
}

/// The serve host's instance name on its own turn claims (`HOST_INSTANCE` in `serve/host/src/terminal/core_claims.rs`).
/// The host is not a holder: a holder's hello (step 7) never ends its claims, whatever the holder lists. This is the
/// prefix: each host start names its own instance `kith-serve-host/<pid>-<start stamp>` (B5), and the bare name is the
/// one the host used before; [`is_host_instance`] tells either from a holder's.
pub(crate) const HOST_INSTANCE: &str = "kith-serve-host";

/// Whether an instance name is a serve host's (this start's or an earlier one's), not a holder's.
pub(crate) fn is_host_instance(instance: &str) -> bool {
    instance == HOST_INSTANCE
        || instance
            .strip_prefix(HOST_INSTANCE)
            .is_some_and(|rest| rest.starts_with('/'))
}

// Steps 5 and 7 (`reconcile`, `different_holder`) are in `reconcile.rs`.
pub(crate) use super::reconcile::{different_holder, reconcile};

// ---- turns: the queue other lanes (wake, asks, accounts, transcripts) call; none of them writes these tables

/// Where a turn came from (`turns.source` is checked here, not in SQL, so a new source needs no table rebuild).
pub(crate) const SOURCES: [&str; 9] = [
    "app", "schedule", "ask", "wake", "terminal", "cli", "channel", "room", "bot",
];
/// Why a turn waits without a claim (`turns.parked_reason`, checked here).
const PARK_REASONS: [&str; 2] = ["lock_busy", "terminal_live"];

/// A turn to queue. The conversation row is created from `agent` and `engine` when it is missing.
pub(crate) struct NewTurn<'a> {
    pub conversation: &'a str,
    pub agent: &'a str,
    pub engine: &'a str,
    pub source: &'a str,
    pub person: &'a str,
    pub prompt: &'a str,
    /// A scheduled run expires at this time instead of waiting for ever (q218).
    pub deadline: Option<i64>,
    /// [`revoke_epoch`] of `person`, read before the enqueuer's may check. The turn is refused if a revoke committed since:
    /// the epoch belongs to the turn, so [`revoke_person`]'s sweep covers every turn that exists at a revoke.
    pub revoke_seen: i64,
}

/// Queues a turn (`queued`), creating the conversation when needed.
pub(crate) fn enqueue_turn(core: &mut Core, t: &NewTurn<'_>, now: i64) -> Result<i64> {
    check_turn(t)?;
    let tx = core.claim_tx()?;
    let id = enqueue_turn_in(&tx, t, now)?;
    tx.commit()?;
    Ok(id)
}

fn check_turn(t: &NewTurn<'_>) -> Result<()> {
    if !SOURCES.contains(&t.source) {
        return Err(Error::BadParams(format!(
            "kith-core: no such turn source {}",
            t.source
        )));
    }
    if t.person.is_empty() {
        return Err(Error::BadParams("kith-core: a turn needs a person".into()));
    }
    Ok(())
}

/// [`enqueue_turn`] inside a transaction the caller holds (a `Core::claim_tx`) and commits: the schedule fire writes its
/// fire row, the turn and the watermark in one.
pub(crate) fn enqueue_turn_in(tx: &Transaction<'_>, t: &NewTurn<'_>, now: i64) -> Result<i64> {
    enqueue_turn_with_in(tx, t, &Fixed::default(), now)
}

/// [`enqueue_turn_in`] with the columns a room turn fixes at its insert (`conversations::basis`).
pub(super) fn enqueue_turn_with_in(
    tx: &Transaction<'_>,
    t: &NewTurn<'_>,
    fixed: &Fixed,
    now: i64,
) -> Result<i64> {
    check_turn(t)?;
    if fixed.level.is_none() {
        basis::check_plain(tx, t)?;
    }
    // Inside the transaction that inserts the turn, so a revoke either commits first (refused here) or after (its sweep
    // cancels this turn): no turn is queued past a revoke its enqueuer did not see (Claims4's c4-epochleak).
    if epoch(tx, t.person)? != t.revoke_seen {
        return Err(Error::Refused(format!(
            "kith-core: {} was revoked after the may check",
            t.person
        )));
    }
    if crate::authority::agents::moving_from(tx, t.agent)? {
        return Err(Error::Refused(crate::authority::agents::moving_refusal(
            t.agent,
        )));
    }
    tx.execute(
        "INSERT OR IGNORE INTO conversations (id, agent, engine, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)",
        params![t.conversation, t.agent, t.engine, now],
    )?;
    let (agent, engine): (String, String) = tx.query_row(
        "SELECT agent, engine FROM conversations WHERE id = ?1",
        [t.conversation],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if agent != t.agent || engine != t.engine {
        return Err(Error::Refused(format!(
            "kith-core: conversation {} belongs to {agent} on {engine}, not {} on {}",
            t.conversation, t.agent, t.engine
        )));
    }
    tx.execute(
        "INSERT INTO turns (conversation, person, source, prompt, state, deadline, queued_at,
                            level, room, start_gen, budget_root, budget_left, author, enq_key)
         VALUES (?1, ?2, ?3, ?4, 'queued', ?5, ?6, COALESCE(?7, 'owner'), ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            t.conversation,
            t.person,
            t.source,
            t.prompt,
            t.deadline,
            now,
            fixed.level,
            fixed.room,
            fixed.start_gen,
            fixed.budget_root,
            fixed.budget_left,
            fixed.author,
            fixed.key
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

/// Parks a queued turn (no claim, no run token) as waiting for `lock_busy` or `terminal_live`. False when the turn is not
/// queued (the busy path of [`report`] parks a claimed one itself).
pub(crate) fn park(core: &mut Core, turn_id: i64, reason: &str, now: i64) -> Result<bool> {
    let tx = core.claim_tx()?;
    let parked = park_in(&tx, turn_id, reason, now)?;
    tx.commit()?;
    Ok(parked)
}

/// [`park`] inside a transaction the caller holds.
pub(crate) fn park_in(tx: &Transaction<'_>, turn_id: i64, reason: &str, now: i64) -> Result<bool> {
    if !PARK_REASONS.contains(&reason) {
        return Err(Error::BadParams(format!(
            "kith-core: no such park reason {reason}"
        )));
    }
    let n = tx.execute(
        "UPDATE turns SET state = 'parked', parked_reason = ?2, parked_at = ?3 WHERE id = ?1 AND state = 'queued'",
        params![turn_id, reason, now],
    )?;
    Ok(n == 1)
}

/// Level-triggered wake: parked turns of the conversation go back to `queued` once nothing holds it. The caller probes
/// outside the transaction (`lock_free`: the writer lock could be taken; `terminal_live`: a terminal session is open);
/// the CAS here also needs the conversation to have no live claim.
pub(crate) fn unpark_ready(
    core: &mut Core,
    conversation: &str,
    lock_free: bool,
    terminal_live: bool,
    now: i64,
) -> Result<Vec<i64>> {
    let tx = core.claim_tx()?;
    let woken = unpark_ready_in(&tx, conversation, lock_free, terminal_live, now)?;
    tx.commit()?;
    Ok(woken)
}

/// [`unpark_ready`] inside a transaction the caller holds (the wake tick unparks in the transaction that settles and takes).
pub(crate) fn unpark_ready_in(
    tx: &rusqlite::Connection,
    conversation: &str,
    lock_free: bool,
    terminal_live: bool,
    _now: i64,
) -> Result<Vec<i64>> {
    let held: i64 = tx.query_row(
        "SELECT count(*) FROM claims WHERE conversation = ?1 AND state IN ('claimed', 'running', 'ending')",
        [conversation],
        |r| r.get(0),
    )?;
    let mut woken = Vec::new();
    if held == 0 {
        let mut ids: Vec<(i64, String)> = Vec::new();
        {
            let mut st = tx.prepare(
                "SELECT id, parked_reason FROM turns WHERE conversation = ?1 AND state = 'parked' ORDER BY id",
            )?;
            for r in st.query_map([conversation], |r| Ok((r.get(0)?, r.get(1)?)))? {
                ids.push(r?);
            }
        }
        for (id, reason) in ids {
            let ready = match reason.as_str() {
                "lock_busy" => lock_free,
                "terminal_live" => !terminal_live,
                _ => false,
            };
            if ready
                && tx.execute(
                    "UPDATE turns SET state = 'queued', parked_reason = NULL, parked_at = NULL
                     WHERE id = ?1 AND state = 'parked'",
                    [id],
                )? == 1
            {
                woken.push(id);
            }
        }
    }
    Ok(woken)
}

/// q218: queued and parked turns past their `deadline` become `expired`.
pub(crate) fn expire_parked(core: &mut Core, now: i64) -> Result<Vec<i64>> {
    let tx = core.claim_tx()?;
    let ids = expire_parked_in(&tx, now)?;
    tx.commit()?;
    Ok(ids)
}

/// [`expire_parked`] inside a transaction the caller holds.
pub(crate) fn expire_parked_in(tx: &Transaction<'_>, now: i64) -> Result<Vec<i64>> {
    let mut ids: Vec<i64> = Vec::new();
    {
        let mut st = tx.prepare(
            "SELECT id FROM turns WHERE state IN ('queued', 'parked') AND deadline IS NOT NULL AND deadline <= ?1 ORDER BY id",
        )?;
        for r in st.query_map([now], |r| r.get(0))? {
            ids.push(r?);
        }
    }
    for id in &ids {
        tx.execute(
            "UPDATE turns SET state = 'expired', parked_reason = NULL, parked_at = NULL, finished_at = ?2
             WHERE id = ?1 AND state IN ('queued', 'parked')",
            params![id, now],
        )?;
    }
    Ok(ids)
}

/// [`expire_parked_in`] for these turns only (the schedule fire sweeps its own job's turns).
pub(crate) fn expire_turns_in(tx: &Transaction<'_>, ids: &[i64], now: i64) -> Result<Vec<i64>> {
    let mut out = Vec::new();
    for id in ids {
        let n = tx.execute(
            "UPDATE turns SET state = 'expired', parked_reason = NULL, parked_at = NULL, finished_at = ?2
             WHERE id = ?1 AND state IN ('queued', 'parked') AND deadline IS NOT NULL AND deadline <= ?2",
            params![id, now],
        )?;
        if n == 1 {
            out.push(*id);
        }
    }
    Ok(out)
}

/// Cancels these turns while nothing is running them: a `queued` or `parked` turn is cancelled; a `claimed` turn whose
/// claim has no process yet has its claim ended with the same check-and-set `revoke_person` uses (a later redeem then
/// fails) and is cancelled. A `running` turn (or a claim with a process) is left alone. Returns the turns cancelled.
pub(crate) fn cancel_waiting_in(
    tx: &rusqlite::Connection,
    ids: &[i64],
    reason: &str,
    now: i64,
) -> Result<Vec<i64>> {
    let mut out = Vec::new();
    for id in ids {
        let n = tx.execute(
            "UPDATE turns SET state = 'cancelled', parked_reason = NULL, parked_at = NULL, finished_at = ?2
             WHERE id = ?1 AND state IN ('queued', 'parked')",
            params![id, now],
        )?;
        if n == 1 {
            out.push(*id);
            continue;
        }
        let claim: Option<i64> = tx
            .query_row(
                "SELECT claim_id FROM turns WHERE id = ?1 AND state = 'claimed'",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        let Some(claim) = claim else { continue };
        let ended = tx.execute(
            "UPDATE claims SET state = 'ended', ended_at = ?2, end_reason = ?3
             WHERE claim_id = ?1 AND state = 'claimed' AND pid IS NULL",
            params![claim, now, reason],
        )?;
        if ended == 1 {
            cancel_turn(tx, claim, now)?;
            out.push(*id);
        }
    }
    Ok(out)
}

/// [`revoke_epoch`] inside a transaction.
pub(crate) fn revoke_epoch_in(tx: &rusqlite::Connection, person: &str) -> Result<i64> {
    epoch(tx, person)
}

/// Whether a terminal or another person's writer holds the conversation now (a live `terminal` or `external` claim): the
/// reason a wake's turn waits as `terminal_live` and is never typed into the terminal (q217). A turn's own claim is not
/// one: it is the busy path.
pub(crate) fn person_writer_live_in(tx: &rusqlite::Connection, conversation: &str) -> Result<bool> {
    let n: i64 = tx.query_row(
        "SELECT count(*) FROM claims
         WHERE conversation = ?1 AND kind IN ('terminal', 'external') AND state IN ('claimed', 'running', 'ending')",
        [conversation],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

/// Ends a waiting turn the way its requester's record ended: turn `turn_id`, while it is `queued` or `parked`, becomes
/// `done` (`delivered`) or `cancelled`. A turn that has a claim is the claim's to finish and is left alone. True when it
/// changed.
pub(crate) fn end_waiting_turn_in(
    tx: &rusqlite::Connection,
    turn_id: i64,
    delivered: bool,
    now: i64,
) -> Result<bool> {
    let state = if delivered { "done" } else { "cancelled" };
    let n = tx.execute(
        "UPDATE turns SET state = ?3, parked_reason = NULL, parked_at = NULL, finished_at = ?2
         WHERE id = ?1 AND state IN ('queued', 'parked')",
        params![turn_id, now, state],
    )?;
    Ok(n > 0)
}
