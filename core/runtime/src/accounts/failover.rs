//! Account failover in the core (M3-9b). q216: an account is never changed under a running claim. A turn whose exit
//! report says the account ran out of usage ends that claim; the report's ack transaction ([`on_exit`], called from
//! `conversations::claims::report`) records why and, once the core owns account state, marks the account out, and the
//! turn goes back in the queue with its deadline. The NEXT claim for the turn ([`claim_next`]) records the account the
//! host's process runs as (see below) or, without one, picks from the top of the chain with 9a's `pick` over core.db,
//! leaving out every account this turn already ran out on (at most once per entry); it sets `claims.account` and starts
//! a new engine session row on that account, never a copy of the old one.
//!
//! The report: an `exit` whose body carries `"out_of_usage": true` (and, when the provider said when the limit lifts,
//! `"resets_at"`, epoch seconds). The stub or the holder says it; nothing here reads words in a message.
//!
//! One writer per conversation, never per (conversation, account): the main account coming back while the backup's claim
//! is live is no reason to start another, and `claims_one_writer` refuses it.
//!
//! The account a turn runs on is the one the host's process already runs as: the process exists before the claim, so its
//! account is a fact, and `req.account` is recorded as it is. The core may veto it, never substitute another: a claim
//! whose account ran out of usage on this turn, or is really out in the core's marks, is refused (`Started::Account`,
//! everything rolled back, the turn stays queued) when the host named another account it could start instead
//! (`req.account_else`), and only then; with nothing else to try the process runs where it is. Only a claim without
//! `req.account` picks, with 9a's `pick` over core.db; while accounts are not switched nothing writes the marks that pick
//! reads, so such a claim is refused as a bad request.
//!
//! The account row is written only while `meta.accounts_core_writes` is `1` ([`super::core_writes`]); production has it
//! on. The requeue, the recorded reason and the "tried" memory (the claims of the turn that ended `out_of_usage`) are
//! core.db's own and work either way.
//!
//! "Tried" lives in claim rows (the turn's claims that ended `out_of_usage`). Cleaning up old claims, or a wake that
//! makes a new turn for the same message, starts the list over; harmless once switched, because the account marks carry
//! across turns.
//!
//! No backup left: the turn ends `failed` (not requeued again) and [`Started::Exhausted`] carries the notice the host gives
//! today (`all_out_text` of `agent/backups.rs`). Python's chain run has no such notice (it prints the last attempt's own
//! output), and no golden holds a failover, so there is nothing to replay; the text is the host's.

use kith_kernel::accounts::{self, Ctx};
#[cfg(unix)]
use kith_kernel::threads;
use rusqlite::{Connection, OptionalExtension as _, Transaction, params};

use super::CoreState;
#[cfg(unix)]
use crate::conversations::claims::{
    Claimed, NewClaim, cancel_fenced, claim_checked_in, stopped_fence,
};
use crate::db::Core;
#[cfg(unix)]
use crate::error::Error;
use crate::error::Result;
#[cfg(unix)]
use crate::transcripts::{
    self, SessionPtr,
    rows::{Bind, Bound, EngineSession},
};

/// `claims.end_reason` of a claim that ended on a usage limit.
pub(crate) const OUT_OF_USAGE: &str = "out_of_usage";

/// The reason of a mark the host leaves an account by at 95% usage; a warning, not a limit, so it never refuses a claim.
#[cfg(unix)]
const USAGE_95: &str = "usage_95";

/// The furthest a reported `resets_at` is believed: a milliseconds-for-seconds slip or a bad value from a guest's run
/// would otherwise take the owner's account out for years. Beyond it the usual `OUT_FOR` applies.
const MAX_RESET_SECS: i64 = 8 * 24 * 3600;

/// Whether an exit report says the account ran out of usage.
pub(crate) fn says_out_of_usage(body: &serde_json::Value) -> bool {
    body.get("out_of_usage")
        .and_then(serde_json::Value::as_bool)
        == Some(true)
}

/// `resets_at` of the report, epoch seconds: a float is truncated like Python's `int(until)`; none, a past value or one
/// further than [`MAX_RESET_SECS`] away is `None` (the default hour; `mark_out` also reads 0 that way).
#[allow(
    clippy::cast_possible_truncation,
    reason = "a float that fits the cap is far inside an i64; one that does not is rejected before the cast"
)]
fn resets_at(body: &serde_json::Value, now: i64) -> Option<i64> {
    let at = body.get("resets_at")?.as_f64()?;
    if !at.is_finite() || at.abs() > 1e15 {
        return None;
    }
    let secs = at.trunc() as i64;
    (secs <= now + MAX_RESET_SECS).then_some(secs)
}

/// What a usage-limit exit that ended the claim changes in the ack transaction. The caller has just moved the claim to
/// `ending` or `ended` and requeued (or left alone, if a stop already cancelled it) the turn. Records the reason on the
/// claim (it overrides a stop's or a holder change's, which already did their work on the turn, but never a revoke's or an
/// ended share's, whose reason is the kill to send again). The account's own mark is [`mark_out_of_usage`].
pub(crate) fn on_exit(tx: &Transaction<'_>, claim_id: i64) -> Result<()> {
    tx.execute(
        "UPDATE claims SET end_reason = ?2 WHERE claim_id = ?1 AND COALESCE(end_reason, '') NOT IN ('revoked', ?3)",
        params![claim_id, OUT_OF_USAGE, crate::conversations::share_off::REASON],
    )?;
    Ok(())
}

/// Marks the claim's account out for an exit report that says it ran out, when the report is the writer's own and the core
/// owns account state. Independent of what the report did to the claim, so it holds for a `done` that won the batch, an
/// exit after `end_gone`, and a repeat (extend-only). `writer_pid` is the pid the claim recorded; a report that names a
/// different process is not the writer's word, and `could_be_writer` is false for a claim without a pid that already left
/// `claimed`.
pub(crate) fn mark_out_of_usage(
    tx: &Transaction<'_>,
    claim_id: i64,
    writer_pid: Option<i64>,
    could_be_writer: bool,
    body: &str,
    now_ms: i64,
) -> Result<()> {
    let Ok(b) = serde_json::from_str::<serde_json::Value>(body) else {
        return Ok(());
    };
    if !says_out_of_usage(&b) || !could_be_writer {
        return Ok(());
    }
    let said = b.get("pid").and_then(serde_json::Value::as_i64);
    if writer_pid.is_some() && said.is_some() && said != writer_pid {
        return Ok(());
    }
    let account: Option<String> = tx
        .query_row(
            "SELECT account FROM claims WHERE claim_id = ?1",
            [claim_id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    if let Some(account) = account
        && super::core_writes(tx)?
    {
        let now = now_ms / 1000;
        super::mark_out(tx, &account, resets_at(&b, now), "rate_limit", now, true)?;
    }
    Ok(())
}

/// The accounts this turn has already run out of usage on.
pub(crate) fn tried(conn: &Connection, turn: i64) -> Result<Vec<String>> {
    let mut q = conn.prepare(
        "SELECT DISTINCT account FROM claims WHERE turn = ?1 AND end_reason = ?2 AND account IS NOT NULL ORDER BY account",
    )?;
    let rows = q
        .query_map(params![turn, OUT_OF_USAGE], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Where the next claim for a turn runs.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Next {
    Account(String),
    /// Every account is out or already tried by this turn; the notice for the user.
    Exhausted(String),
}

/// 9a's `pick` over core.db, minus what this turn already ran out on. With nothing tried it is the ordinary choice (the
/// first candidate; `pick` runs the first of the static order when everything is out, as the main account always did). Once
/// the turn has failed over, "everything out" or "nothing untried" ends the turn instead.
pub(crate) fn next_account(
    core: &Core,
    ctx: &Ctx<'_>,
    agent: &str,
    turn: Option<i64>,
    now_ms: i64,
) -> Result<Next> {
    let tried = match turn {
        Some(t) => tried(core.conn(), t)?,
        None => Vec::new(),
    };
    let p = pick_over(core.conn(), ctx, agent, now_ms);
    let first = p.candidates.iter().find(|c| !tried.contains(c));
    match first {
        Some(c) if tried.is_empty() || !p.all_out => Ok(Next::Account(c.clone())),
        _ => Ok(Next::Exhausted(notice(core.conn(), &p, &tried, now_ms))),
    }
}

#[allow(
    clippy::cast_precision_loss,
    reason = "milliseconds since 1970 fit an f64's mantissa for the next 285,000 years"
)]
fn pick_over(conn: &Connection, ctx: &Ctx<'_>, agent: &str, now_ms: i64) -> accounts::Pick {
    let settings = accounts::settings::read(ctx);
    accounts::pick_from(
        ctx,
        &settings,
        agent,
        None,
        false,
        now_ms as f64 / 1000.0,
        &CoreState(conn),
    )
}

fn notice(conn: &Connection, p: &accounts::Pick, tried: &[String], now_ms: i64) -> String {
    // Marks of a row that cannot be read count as reported: the notice then says the plain "back in".
    let since = super::read_all(conn).unwrap_or_default();
    all_out_text(p, tried, now_ms / 1000, &since)
}

/// The notice for a turn with nothing to run on: who is out and when the first is back, and the accounts this turn ran
/// out on that carry no mark (unswitched, a mark already past, one cleared meanwhile).
fn all_out_text(
    p: &accounts::Pick,
    tried: &[String],
    now: i64,
    rows: &serde_json::Map<String, serde_json::Value>,
) -> String {
    // No provider reset is stored with a mark. One whose end is exactly `OUT_FOR` past its `since` is our default guess
    // (a reported reset is almost never that), and a guess is not worth a promise of "back in".
    let is_guess = |id: &str, until: i64| {
        rows.get(id)
            .and_then(|r| r.get("since"))
            .and_then(serde_json::Value::as_i64)
            .is_some_and(|since| until - since == super::OUT_FOR)
    };
    let outs: Vec<(&str, i64)> = p
        .skipped
        .iter()
        .filter_map(|s| Some((s.id.as_str(), s.status.out_until?)))
        .collect();
    let unmarked: Vec<&str> = tried
        .iter()
        .map(String::as_str)
        .filter(|t| !outs.iter().any(|(id, _)| id == t))
        .collect();
    if outs.is_empty() && unmarked.is_empty() {
        return "No account is ready to run this agent: none of its backup accounts is signed in and available."
            .into();
    }
    let mut list: Vec<String> = outs
        .iter()
        .map(|(id, until)| {
            if is_guess(id, *until) {
                format!(
                    "{id} (hit a usage limit; checking again in {})",
                    humanize(until - now)
                )
            } else {
                format!("{id} (back in {})", humanize(until - now))
            }
        })
        .collect();
    list.extend(
        unmarked
            .iter()
            .map(|id| format!("{id} (ran out on this turn)")),
    );
    let list = list.join(", ");
    match outs.iter().min_by_key(|(_, u)| *u) {
        Some((id, first)) if is_guess(id, *first) => {
            format!("Every account for this agent is out of usage: {list}.")
        }
        Some((_, first)) => format!(
            "Every account for this agent is out of usage: {list}. The first is back in {}.",
            humanize(*first - now)
        ),
        None => format!("Every account for this agent is out of usage: {list}."),
    }
}

/// "2h 15m", "40m", "less than a minute".
fn humanize(secs: i64) -> String {
    let minutes = (secs.max(0) + 59) / 60;
    match (minutes / 60, minutes % 60) {
        (0, 0) => "less than a minute".into(),
        (0, m) => format!("{m}m"),
        (h, _) if h >= 24 => format!("{}d {}h", h / 24, h % 24),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m}m"),
    }
}

/// What [`veto`] says about the account the host's process runs as.
#[cfg(unix)]
enum Veto {
    Run,
    Refuse {
        out_until: Option<i64>,
        reason: String,
        why: String,
    },
    /// Ran out on this turn and the host has nothing else it could start.
    Exhausted(String),
}

/// Whether the core refuses `account`, the one the host's process already runs as. It refuses only an account that ran
/// out of usage on this turn or is really out in the core's marks (through the kernel's `account_status`, which also
/// catches two ids of one login; a `usage_95` mark is the host's own early leave and a reading alone is no mark, so
/// neither refuses), and only when `account_else` names another that is neither out nor tried: the host can start that
/// one instead. Entries are compared without their `@model`. With no such account the process runs where it is, as does
/// an account outside the agent's chain (a guest's process is not in it) or a host that sent no `account_else`; a turn
/// that ran out on `account` with every other entry out or tried is [`Veto::Exhausted`].
#[cfg(unix)]
#[allow(
    clippy::cast_precision_loss,
    reason = "milliseconds since 1970 fit an f64's mantissa for the next 285,000 years"
)]
fn veto(
    conn: &Connection,
    ctx: &Ctx<'_>,
    agent: &str,
    turn: Option<i64>,
    account: &str,
    account_else: &[String],
    now_ms: i64,
) -> Result<Veto> {
    let base = |e: &str| accounts::split(e).0.to_owned();
    let (me, tried) = (
        base(account),
        match turn {
            Some(t) => tried(conn, t)?.iter().map(|a| base(a)).collect(),
            None => Vec::new(),
        },
    );
    let marks = accounts::out_marks_from(&CoreState(conn), &ctx.machine, now_ms as f64 / 1000.0);
    let status = |e: &str| accounts::account_status(ctx, &base(e), agent, &marks, false, true);
    let out = |e: &str| {
        let s = status(e);
        (s.status == "out" && s.reason.as_deref() != Some(USAGE_95)).then_some(s)
    };
    let ran_out = tried.contains(&me);
    let mark = out(account);
    if !ran_out && mark.is_none() {
        return Ok(Veto::Run);
    }
    let spare = account_else
        .iter()
        .any(|e| base(e) != me && !tried.contains(&base(e)) && out(e).is_none());
    if spare {
        let (out_until, reason, why) = match mark {
            Some(s) => (
                s.out_until,
                s.reason.unwrap_or_else(|| OUT_OF_USAGE.to_owned()),
                s.why.unwrap_or_else(|| "out of usage".to_owned()),
            ),
            None => (
                None,
                OUT_OF_USAGE.to_owned(),
                "ran out of usage on this turn".to_owned(),
            ),
        };
        return Ok(Veto::Refuse {
            out_until,
            reason,
            why,
        });
    }
    if ran_out && !account_else.is_empty() {
        let p = pick_over(conn, ctx, agent, now_ms);
        let tried: Vec<String> = tried.into_iter().collect();
        return Ok(Veto::Exhausted(notice(conn, &p, &tried, now_ms)));
    }
    Ok(Veto::Run)
}

/// The turn ends `failed` (nothing is left to run it on). A stopped ask's wake is cancelled, not failed: the fence is
/// checked before the turn is marked.
#[cfg(unix)]
fn fail_turn(core: &mut Core, req: &NewClaim<'_>, now_ms: i64) -> Result<()> {
    let Some(t) = req.turn else { return Ok(()) };
    if let Some(fence) = stopped_fence(core, t)? {
        cancel_fenced(core, req, &fence, now_ms);
        return Err(fence.refusal(req));
    }
    let tx = core.claim_tx()?;
    tx.execute(
        "UPDATE turns SET state = 'failed', finished_at = ?2
         WHERE id = ?1 AND conversation = ?3 AND person = ?4 AND state IN ('queued', 'parked')",
        params![t, now_ms, req.conversation, req.person],
    )?;
    tx.commit()?;
    Ok(())
}

#[cfg(unix)]
/// How the new engine session is made on the account a failover picked.
pub(crate) struct NewSession<'a> {
    pub ctx: &'a threads::Ctx<'a>,
    pub cwd: &'a str,
    /// The session the turn prompts. Under `Bind::Keep` (an older host) it is only the id for a NEW session row, and an
    /// account that already has a row keeps its own: use `Started::Claimed.session`. Under `Bind::Strict` it is bound to the
    /// conversation, or refused (`Started::Session`).
    pub session_id: &'a str,
    pub bind: Bind<'a>,
    /// The other accounts the host could start for this turn (`accountElse`); empty for an older host, which is never refused
    /// on its account.
    pub account_else: &'a [String],
}

#[cfg(unix)]
/// What [`claim_next`] did.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Started {
    Claimed {
        claimed: Claimed,
        account: String,
        /// True when the session row is new or was rebound to another session (the engine starts `session.session_id`
        /// empty and is told the latest messages); false when the account already had one, which the engine resumes
        /// (`Bind::Keep`: whatever id was offered).
        fresh: bool,
        session: Box<EngineSession>,
    },
    /// `Bind::Strict` refused the session offered; the claim was rolled back and the turn stays as it was. `have` is the
    /// session the conversation is bound to on the account (the host loads that one), `None` when it has none and the
    /// session offered is another conversation's.
    Session { have: Option<String>, why: String },
    /// The claim's account is out (or ran out on this turn) and the host could start another: everything was rolled back
    /// and the turn stays as it was. The host starts the process on another account and asks again.
    Account {
        account: String,
        /// When the core's mark on it ends (epoch seconds); `None` when only this turn ran out on it.
        out_until: Option<i64>,
        reason: String,
        why: String,
    },
    /// The turn is `failed`: no account is left for it.
    Exhausted(String),
}

#[cfg(unix)]
/// The claim after a usage-limit exit (or any claim that should choose its account), starts the engine session on its
/// account. `req.account` is the account the host's process runs as, a fact the core records: [`veto`] may refuse it
/// (`Started::Account`, in the claim's transaction after the claim's own checks, so a revoked, stopped, held or waiting
/// claim answers as before) but never swaps it. Without it the core picks from its own marks; unswitched (`accounts_core_writes`
/// off) nothing writes those, so such a claim is refused as a bad request. The claim is the usual step 1, so a second
/// writer, a revoked person or an unreconciled generation refuse it exactly as before. When nothing is left the turn is
/// failed, once (a turn that is no longer queued or parked is left as it is).
pub(crate) fn claim_next(
    core: &mut Core,
    ctx: &Ctx<'_>,
    req: &NewClaim<'_>,
    new: &NewSession<'_>,
    now_ms: i64,
) -> Result<Started> {
    let agent: String = core
        .conn()
        .query_row(
            "SELECT agent FROM conversations WHERE id = ?1",
            [req.conversation],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(|| {
            Error::Refused(format!("kith-core: no conversation {}", req.conversation))
        })?;
    // The process exists before the claim, so its account is recorded as it is. Only a claim that names none picks, and
    // while unswitched nobody writes the marks a pick reads (architect MUST 1, P7a): the host must say.
    let host_account = match req.account {
        Some(a) => Some(a.to_owned()),
        None if super::core_writes(core.conn())? => None,
        None => {
            return Err(Error::BadParams(
                "kith-core: until accounts are switched a turn claim names the account its process runs as".into(),
            ));
        }
    };
    let from_host = host_account.is_some();
    let picked = match host_account {
        Some(a) => Next::Account(a),
        None => next_account(core, ctx, &agent, req.turn, now_ms)?,
    };
    let account = match picked {
        Next::Account(a) => a,
        Next::Exhausted(text) => {
            fail_turn(core, req, now_ms)?;
            return Ok(Started::Exhausted(text));
        }
    };
    let pointer = transcripts::config_dir(new.ctx, &account)
        .map(|dir| {
            SessionPtr {
                config_dir: dir,
                project: transcripts::slug(new.cwd),
                sid: new.session_id.to_owned(),
            }
            .text()
        })
        .unwrap_or_default();
    // The claim and the session row are one transaction: a failing session write rolls the claim back (no `claimed` claim
    // left without a session), and the generation check of `claim_tx` covers both.
    let started = (|| {
        let generation = core.generation();
        let tx = core.claim_tx()?;
        let claimed = match claim_checked_in(
            &tx,
            generation,
            &NewClaim {
                account: Some(&account),
                conversation: req.conversation,
                kind: req.kind,
                person: req.person,
                turn: req.turn,
                holder_instance: req.holder_instance,
                process: req.process,
                revoke_seen: req.revoke_seen,
            },
            now_ms,
        )? {
            Ok(claimed) => claimed,
            Err(fence) => return Ok(Err(fence)),
        };
        // After the claim's own checks (the fence: revoke epoch, R-a, a stopped ask), so those refusals still come first: a
        // refusal below rolls it all back. The account is the host's only when it named it; a pick is never vetoed.
        if from_host {
            match veto(
                &tx,
                ctx,
                &agent,
                req.turn,
                &account,
                new.account_else,
                now_ms,
            )? {
                Veto::Run => {}
                Veto::Refuse {
                    out_until,
                    reason,
                    why,
                } => {
                    return Ok(Ok(Started::Account {
                        account: account.clone(),
                        out_until,
                        reason,
                        why,
                    }));
                }
                Veto::Exhausted(text) => return Ok(Ok(Started::Exhausted(text))),
            }
        }
        // A wake turn prompts the session its own queue named and is answered with that one: it binds nothing, so it can
        // neither take a conversation's row nor be refused by it (the next ordinary message binds its own session).
        let wake = match req.turn {
            Some(t) => tx
                .query_row("SELECT source FROM turns WHERE id = ?1", [t], |r| {
                    r.get::<_, String>(0)
                })
                .optional()?
                .is_some_and(|s| s == "wake"),
            None => false,
        };
        let (fresh, session) = if wake {
            (
                false,
                EngineSession {
                    conversation: req.conversation.to_owned(),
                    account: account.clone(),
                    engine: transcripts::engine_of(&account).to_owned(),
                    session_id: new.session_id.to_owned(),
                    pointer: pointer.clone(),
                    cwd: new.cwd.to_owned(),
                    hash: None,
                    size: None,
                    last_read_at: None,
                },
            )
        } else {
            match transcripts::rows::bind(
                &tx,
                new.bind,
                req.conversation,
                &account,
                new.cwd,
                new.session_id,
                &pointer,
                now_ms / 1000,
            )? {
                Bound::Inserted(row) | Bound::Rebound(row) => (true, row),
                Bound::Same(row) => (false, row),
                Bound::Refused { have, why } => return Ok(Ok(Started::Session { have, why })),
            }
        };
        tx.commit()?;
        Ok::<_, Error>(Ok(Started::Claimed {
            claimed,
            account: account.clone(),
            fresh,
            session: Box::new(session),
        }))
    })()?;
    match started {
        Ok(started) => {
            // The claim was rolled back above; the turn is failed in its own write.
            if matches!(started, Started::Exhausted(_)) {
                fail_turn(core, req, now_ms)?;
            }
            Ok(started)
        }
        Err(fence) => {
            // Rolled back: a stopped ask's turn is cancelled in its own write. A revoked refusal is the claimer's stale
            // epoch and leaves the turn queued.
            cancel_fenced(core, req, &fence, now_ms);
            Err(fence.refusal(req))
        }
    }
}
