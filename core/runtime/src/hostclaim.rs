//! The `hostclaim.*` rows (M3-10f): the host's way onto the writer claims of `conversations::claims`. Host principal only (the
//! table says so; `call::check` refuses every other), unswitched: the host calls them only when it runs with
//! `KITH_HOST_CORE_CLAIMS=1`. Nothing here adds a rule: each row is one call of the claims API (one `claim_tx` each), with
//! the refusals the host must tell apart answered as data instead of an error:
//!
//! | answer | meaning |
//! |---|---|
//! | `{refused: "held", why}` | a writer holds the conversation (claimed, running or ending): the turn stays queued or parks |
//! | `{refused: "paused", why}` | a schedule turn's job is paused: the core has cancelled the turn already |
//! | `{refused: "stopped", why}` | the conversation's ask was stopped: the core has cancelled the turn already |
//! | `{refused: "revoked", why}` | the person's revoke epoch moved after the caller's may check: the caller cancels the turn |
//! | `{refused: "waiting", why}` | the claims wait for this generation's reconcile |
//! | `{refused: "notWaiting", why}` | the turn is not waiting for that person (cancelled, expired, claimed) |
//! | `{refused: "budget", why}` | the turn's per-message budget is spent (R-f): the caller drops the item with the note's line |
//! | `{refused: "session", why}` | `hostclaim.ensure` or `hostclaim.enqueue` with `bind` named a new conversation by another conversation's session |
//! | `{refused: "session", have, why}` | `hostclaim.turn` (bind protocol): the session to prompt is not the conversation's. `have` is the session the conversation is bound to (load that one, or send `rebind` for a session this process made), `null` when the session is another conversation's and the host makes its own |
//! | `{refused: "account", account, outUntil, reason, why}` | `hostclaim.turn`: the account the host's process runs as ran out of usage and the host named another it could start (`accountElse`); nothing was written, the host restarts on another account and asks again |
//! | `{refused: "other", why}` | any other refusal (an unknown conversation) |
//!
//! A conversation is the core's row, and the session it prompts is the one its `engine_sessions` row names for the
//! account. An older host names a conversation by the Claude session id it names its claim files by, so the two ids are
//! the same for it; a room's conversation (`hostclaim.ensure` with `room`) is the one of its (agent, room, join epoch) and
//! its id is the core's, whatever session it is bound to. `hostclaim.turn` carries the session to prompt (`sessionId`) and
//! `rebind`: a host that sends `rebind` (true or false) speaks the bind protocol ([`rows::bind`]); one that sends none
//! gets the older answer, the row it has kept whatever `sessionId` says, and the reply's `session` says which. The same host
//! sends `bind: true` on `hostclaim.ensure` and `hostclaim.enqueue`, and only then is a new conversation named by another
//! one's session refused ([`rows::refuse_session_name`]): an older host's rows bind sessions under other names (a pulled
//! schedule turn's), and its next turn in that session's thread names the session as the conversation, as it always has.
//!
//! `hostclaim.turn` may also carry `replaces`, the session the caller believes the conversation is bound to, only with
//! `rebind: true` (anything else is a bad-params error). It makes the rebind a compare-and-set in the claim's own transaction: a
//! row that holds the session offered is accepted and nothing is written; one that holds `replaces` is rebound; one that holds
//! another session is refused `{refused: "session", have: <current>}` and nothing is written (another lane of the room
//! rebound it first: load `have`); no row inserts. A session another conversation holds is refused in every case. Without
//! `replaces`, `rebind: true` overwrites as before (an older host).
//!
//! A turn whose stored `source` is `wake` binds nothing, whatever it sends: it writes no `engine_sessions` row, changes none, is
//! never refused for the binding and is answered with the session it offered (`fresh` false). The wake queue names its own
//! session, which is not the conversation's: a wake that took the row made the next ordinary message be refused. The rows
//! earlier wakes wrote, conversations named `acp:<chat>:<thread>`, stay in the table and hold no session against another
//! conversation ([`rows::held_elsewhere`], [`rows::session_of_another`]).

use serde_json::{Value, json};

use crate::conversations::basis::{self, Basis, Chain, Level};
use crate::conversations::claims::{self, Kind, NewClaim, NewTurn, Redeemed, Reported};
use crate::conversations::warm::{self, WarmProc};
use crate::conversations::{detached, sched_run};
use crate::db::Core;
use crate::error::{Error, Result};
use crate::transcripts::rows;

#[path = "hostclaim_ended.rs"]
mod ended;

/// `hostclaim.*` methods this module answers.
pub(crate) fn serves(method: &str) -> bool {
    method.starts_with("hostclaim.")
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0))
}

fn bad(what: &str) -> Error {
    Error::BadParams(format!("kith-core: hostclaim: {what}"))
}

fn word<'a>(p: &'a Value, key: &str) -> Option<&'a str> {
    p.get(key).and_then(Value::as_str)
}

fn need<'a>(p: &'a Value, key: &str) -> Result<&'a str> {
    word(p, key).ok_or_else(|| bad(&format!("{key} is required")))
}

/// The principal of a claim: an empty one is the owner's, as the wake queue names it.
fn person(p: &Value) -> Result<&str> {
    need(p, "person").map(|w| if w.is_empty() { "owner" } else { w })
}

/// `bind`: the host speaks the bind protocol (see the header). Absent is an older host.
fn binds(p: &Value) -> Result<bool> {
    match p.get("bind") {
        None | Some(Value::Null) => Ok(false),
        Some(v) => v.as_bool().ok_or_else(|| bad("bind is true or false")),
    }
}

fn int(p: &Value, key: &str) -> Result<i64> {
    p.get(key)
        .and_then(Value::as_i64)
        .ok_or_else(|| bad(&format!("{key} is required")))
}

/// The room fields of `hostclaim.enqueue` (R-a, R-b, R-f, R-g): `None` for a plain turn, which is an owner-level one with
/// no budget. A turn is a room turn when it names `basis`, `room` or `level`.
fn basis_of(p: &Value) -> Result<Option<Basis>> {
    let level = match word(p, "level") {
        None | Some("owner") => Level::Owner,
        Some("room") => Level::Room,
        Some(_) => return Err(bad("level is owner or room")),
    };
    let listed: Vec<&str> = match p.get("basis") {
        None | Some(Value::Null) => Vec::new(),
        Some(v) => v
            .as_array()
            .ok_or_else(|| bad("basis is a list of people"))?
            .iter()
            .map(|w| w.as_str().ok_or_else(|| bad("basis is a list of people")))
            .collect::<Result<_>>()?,
    };
    let touched = !listed.is_empty()
        || level == Level::Room
        || [
            "room",
            "joinEpoch",
            "gen",
            "author",
            "budget",
            "budgetFrom",
            "key",
        ]
        .iter()
        .any(|k| p.get(*k).is_some_and(|v| !v.is_null()));
    if !touched {
        return Ok(None);
    }
    let epochs = p.get("epochs").and_then(Value::as_object);
    let mut people = Vec::new();
    for who in listed {
        let seen = epochs
            .and_then(|e| e.get(who))
            .and_then(Value::as_i64)
            .ok_or_else(|| bad(&format!("epochs names no revoke epoch for {who}")))?;
        people.push((who.to_owned(), seen));
    }
    let chain = match (
        p.get("budget").and_then(Value::as_i64),
        p.get("budgetFrom").and_then(Value::as_i64),
    ) {
        (None, None) => Chain::None,
        (Some(n), None) => Chain::Root(n),
        (None, Some(from)) => Chain::Follow(from),
        (Some(_), Some(_)) => {
            return Err(bad(
                "budget opens a chain and budgetFrom follows one: send one of them",
            ));
        }
    };
    Ok(Some(Basis {
        people,
        room: word(p, "room").map(str::to_owned),
        room_gen: p.get("gen").and_then(Value::as_i64),
        level,
        join_epoch: p.get("joinEpoch").and_then(Value::as_i64),
        author: word(p, "author").map(str::to_owned),
        chain,
        key: word(p, "key").map(str::to_owned),
    }))
}

/// A refusal of the claims API as data (see the table above); any other error stays an error.
fn refusal(e: Error) -> Result<Value> {
    let (kind, why) = match &e {
        Error::Stopped(w) => ("stopped", w.clone()),
        Error::Refused(w) if w.contains("has a writer") => ("held", w.clone()),
        Error::Refused(w) if w.contains("is a session of conversation") => ("session", w.clone()),
        // Mac link limits: the computer's other asks hold all its places; the turn stays queued.
        Error::Refused(w) if w.contains("waits for a free place") => ("held", w.clone()),
        Error::Refused(w) if w.contains("turn budget of the chain") => ("budget", w.clone()),
        Error::Refused(w) if w.contains("was revoked") => ("revoked", w.clone()),
        Error::Refused(w) if w.contains("is paused") => ("paused", w.clone()),
        Error::Refused(w) if w.contains("wait for the reconcile") => ("waiting", w.clone()),
        Error::Refused(w) if w.contains("is not waiting for") => ("notWaiting", w.clone()),
        Error::Refused(w) => ("other", w.clone()),
        _ => return Err(e),
    };
    Ok(json!({ "refused": kind, "why": why }))
}

fn claim_json(c: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    Ok(json!({
        "claimId": c.get::<_, i64>(0)?,
        "conversation": c.get::<_, String>(1)?,
        "state": c.get::<_, String>(2)?,
        "kind": c.get::<_, String>(3)?,
        "person": c.get::<_, Option<String>>(4)?.unwrap_or_default(),
        "pid": c.get::<_, Option<i64>>(5)?,
        "started": c.get::<_, Option<String>>(6)?,
        // Which holder the claim went to: the host tells its own claims from another instance's by it, not by memory.
        "holderInstance": c.get::<_, Option<String>>(7)?,
        // The turn the claim runs (null for a terminal or external claim): the host resumes only a claim of the turn it names.
        "turn": c.get::<_, Option<i64>>(8)?,
    }))
}

const SHOW: &str = "SELECT claim_id, conversation, state, kind, person, pid, pid_started, holder_instance, turn FROM claims";

pub(crate) fn call(core: &mut Core, method: &str, params: &Value) -> Result<Value> {
    call_at(core, method, params, now_ms())
}

#[allow(clippy::too_many_lines, reason = "one arm per row")]
pub(crate) fn call_at(core: &mut Core, method: &str, p: &Value, now: i64) -> Result<Value> {
    match method {
        "hostclaim.ensure" => {
            let (agent, engine, bind) = (need(p, "agent")?, need(p, "engine")?, binds(p)?);
            if let Some(room) = word(p, "room") {
                // R-g: the conversation of one (agent, room, join epoch), whatever id the caller offers (none: the core
                // makes one); a caller that lost it asks again and is answered the same one.
                return match basis::ensure_room(
                    core,
                    word(p, "conversation"),
                    agent,
                    engine,
                    room,
                    int(p, "joinEpoch")?,
                    bind,
                    now,
                ) {
                    Ok(id) => Ok(json!({ "conversation": id })),
                    Err(e) => refusal(e),
                };
            }
            let id = need(p, "conversation")?;
            let tx = core.claim_tx()?;
            if crate::authority::agents::moving_from(&tx, agent)? {
                return Err(Error::Refused(crate::authority::agents::moving_refusal(
                    agent,
                )));
            }
            if bind && let Err(e) = rows::refuse_session_name(&tx, id) {
                return refusal(e);
            }
            // The same insert `enqueue_turn_in` makes; a row that exists keeps its agent and engine.
            tx.execute(
                "INSERT OR IGNORE INTO conversations (id, agent, engine, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)",
                rusqlite::params![id, agent, engine, now],
            )?;
            tx.commit()?;
            Ok(json!({ "conversation": id }))
        }
        "hostclaim.proc" => {
            let pid = u32::try_from(int(p, "pid")?).map_err(|_| bad("pid"))?;
            let w = WarmProc {
                pid,
                started: need(p, "started")?,
                instance: need(p, "instance")?,
                person: word(p, "person").unwrap_or_default(),
                agent: word(p, "agent").unwrap_or_default(),
                conversation: word(p, "conversation"),
                revoke_seen: p.get("revokeSeen").and_then(Value::as_i64),
            };
            match warm::register(core, &w) {
                Ok(()) => Ok(json!({ "registered": true })),
                Err(e) => refusal(e),
            }
        }
        "hostclaim.procGone" => {
            let pid = u32::try_from(int(p, "pid")?).map_err(|_| bad("pid"))?;
            Ok(
                json!({ "gone": warm::gone(core, pid, need(p, "started")?, word(p, "conversation"))? }),
            )
        }
        "hostclaim.adopt" => {
            let a = warm::adopt(core, need(p, "instance")?, now)?;
            Ok(json!({
                "ended": a.ended,
                "kill": a.kill.iter().map(|k| json!({
                    "claimId": k.claim_id, "pid": k.pid, "started": k.started,
                })).collect::<Vec<_>>(),
            }))
        }
        "hostclaim.epoch" => Ok(json!({ "epoch": claims::revoke_epoch(core, person(p)?)? })),
        "hostclaim.claim"
            if matches!(word(p, "kind"), Some("scheduleRun" | "wakeRun" | "askRun")) =>
        {
            // A cron job's turn run by `kith-sched run-turn` (`conversations::sched_run`): the claim has no process until the run
            // attaches itself (`claim.attach`).
            match sched_run::claim_run(
                core,
                need(p, "conversation")?,
                person(p)?,
                int(p, "turn")?,
                word(p, "holderInstance"),
                int(p, "revokeSeen")?,
                now,
            ) {
                Ok(c) => Ok(json!({ "claimId": c.claim_id, "generation": c.generation })),
                Err(e) => refusal(e),
            }
        }
        "hostclaim.claim" => {
            let kind = match need(p, "kind")? {
                "terminal" => Kind::Terminal,
                "external" => Kind::External,
                _ => {
                    return Err(bad(
                        "kind is terminal or external (a turn claims through hostclaim.turn)",
                    ));
                }
            };
            let pid = p
                .get("pid")
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok());
            let started = word(p, "started");
            let req = NewClaim {
                conversation: need(p, "conversation")?,
                kind,
                person: person(p)?,
                turn: None,
                holder_instance: word(p, "holderInstance"),
                account: None,
                process: pid.zip(started),
                revoke_seen: int(p, "revokeSeen")?,
            };
            match claims::claim(core, &req, now) {
                Ok(c) => Ok(json!({ "claimId": c.claim_id, "generation": c.generation })),
                Err(e) => refusal(e),
            }
        }
        "hostclaim.enqueue" => {
            let t = NewTurn {
                conversation: need(p, "conversation")?,
                agent: need(p, "agent")?,
                engine: need(p, "engine")?,
                source: need(p, "source")?,
                person: person(p)?,
                prompt: need(p, "prompt")?,
                deadline: p.get("deadline").and_then(Value::as_i64),
                revoke_seen: int(p, "revokeSeen")?,
            };
            match enqueue(core, &t, basis_of(p)?.as_ref(), binds(p)?, now) {
                Ok(id) => Ok(json!({ "turn": id })),
                Err(e) => refusal(e),
            }
        }
        "hostclaim.turn" => turn(core, p, now),
        "hostclaim.redeem" => {
            let pid = u32::try_from(int(p, "pid")?).map_err(|_| bad("pid"))?;
            Ok(
                match claims::redeem(
                    core,
                    int(p, "claimId")?,
                    pid,
                    need(p, "started")?,
                    need(p, "holderInstance")?,
                    now,
                )? {
                    Redeemed::Running { again } => json!({ "running": true, "again": again }),
                    Redeemed::Refused(state) => json!({ "refused": state }),
                },
            )
        }
        "hostclaim.report" => Ok(
            match claims::report(
                core,
                int(p, "claimId")?,
                need(p, "kind")?,
                need(p, "body")?,
                now,
            )? {
                Reported::Unknown => json!({ "unknown": true }),
                Reported::Stored { applied } => json!({ "stored": true, "applied": applied }),
            },
        ),
        "hostclaim.stop" => {
            let requeue = p.get("requeue").and_then(Value::as_bool).unwrap_or(false);
            let outcome = match (word(p, "outcome"), requeue) {
                (None, true) => claims::Outcome::Requeue,
                (None, false) => claims::Outcome::Cancel,
                (Some("done"), false) => claims::Outcome::Done,
                _ => return Err(bad("outcome is `done`, and not with requeue")),
            };
            let kill =
                claims::stop_with(core, int(p, "claimId")?, need(p, "reason")?, outcome, now)?;
            Ok(json!({ "kill": kill.map(|k| json!({
                "claimId": k.claim_id, "pid": k.pid, "started": k.started,
            })) }))
        }
        "hostclaim.settle" => {
            let ended = claims::end_gone(core, &crate::gate::System, now)?;
            warm::settle(core, &crate::gate::System)?;
            Ok(json!({ "ended": ended }))
        }
        "hostclaim.show" => {
            let one = |sql: String, arg: rusqlite::types::Value| -> Result<Value> {
                Ok(core
                    .conn()
                    .query_row(&sql, [arg], claim_json)
                    .map(Some)
                    .or_else(|e| match e {
                        rusqlite::Error::QueryReturnedNoRows => Ok(None),
                        e => Err(e),
                    })?
                    .unwrap_or(Value::Null))
            };
            let claim = if let Some(id) = p.get("claimId").and_then(Value::as_i64) {
                one(format!("{SHOW} WHERE claim_id = ?1"), id.into())?
            } else {
                one(
                    format!(
                        "{SHOW} WHERE conversation = ?1 AND state IN ('claimed', 'running', 'ending')"
                    ),
                    need(p, "conversation")?.to_owned().into(),
                )?
            };
            Ok(json!({ "claim": claim }))
        }
        "hostclaim.cancel" => {
            let turn = int(p, "turn")?;
            let reason = need(p, "reason")?;
            let tx = core.claim_tx()?;
            let done = claims::cancel_waiting_in(&tx, &[turn], reason, now)?;
            if !done.is_empty() {
                ended::mark(&tx, turn, reason)?;
            }
            tx.commit()?;
            Ok(json!({ "cancelled": !done.is_empty() }))
        }
        "hostclaim.strays" => {
            // Turns a host enqueued (they carry its key) that wait: the host cancels those it has no item for. The core's own
            // turns (a schedule's fire, a wake's) carry no key and are never listed.
            let mut st = core.conn().prepare(
                "SELECT id, conversation, enq_key FROM turns
                 WHERE enq_key IS NOT NULL AND state IN ('queued', 'parked') ORDER BY id",
            )?;
            let turns = st
                .query_map([], |r| {
                    Ok(json!({
                        "turn": r.get::<_, i64>(0)?,
                        "conversation": r.get::<_, String>(1)?,
                        "key": r.get::<_, String>(2)?,
                    }))
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            Ok(json!({ "turns": turns }))
        }
        "hostclaim.queued" => queued(core, &sources_of(p)?),
        "hostclaim.scheduleEnded" => ended::list(core, owner_id(core).as_deref(), int(p, "since")?),
        "hostclaim.park" => match claims::park(core, int(p, "turn")?, need(p, "reason")?, now) {
            Ok(parked) => Ok(json!({ "parked": parked })),
            Err(e) => refusal(e),
        },
        "hostclaim.unpark" => {
            let flag = |k: &str| p.get(k).and_then(Value::as_bool).unwrap_or(false);
            let turns = claims::unpark_ready(
                core,
                need(p, "conversation")?,
                flag("lockFree"),
                flag("terminalLive"),
                now,
            )?;
            Ok(json!({ "turns": turns }))
        }
        _ => Err(Error::NoSuchMethod(format!(
            "kith-core: no method {method}"
        ))),
    }
}

/// `hostclaim.enqueue`: the turn, and with it the conversation when it is new, which another conversation's session may not
/// name when the host sends `bind` ([`rows::refuse_session_name`], read in the transaction that inserts it).
fn enqueue(
    core: &mut Core,
    t: &NewTurn<'_>,
    basis: Option<&Basis>,
    bind: bool,
    now: i64,
) -> Result<i64> {
    let tx = core.claim_tx()?;
    if bind {
        rows::refuse_session_name(&tx, t.conversation)?;
    }
    let id = match basis {
        Some(b) => basis::enqueue_in(&tx, t, b, now)?,
        None => claims::enqueue_turn_in(&tx, t, now)?,
    };
    tx.commit()?;
    Ok(id)
}

/// The `sources` a `hostclaim.queued` asks for: default `schedule` alone, so a host that only runs cron jobs never sees a
/// wake's turn. Each must be a detached source.
fn sources_of(p: &Value) -> Result<Vec<&str>> {
    let Some(list) = p.get("sources") else {
        return Ok(vec!["schedule"]);
    };
    let list = list.as_array().ok_or_else(|| bad("sources is a list"))?;
    list.iter()
        .map(|s| {
            s.as_str()
                .filter(|s| detached::is_source(s))
                .ok_or_else(|| bad("sources are detached run sources (schedule, wake, ask)"))
        })
        .collect()
}

/// `hostclaim.queued`: the turns the core queued that no host began (a schedule's fire, a wake's take), for the host's runner (design
/// 2026-11-16-core-queued-runner, `HostRuns.tla` `MayPull`). Only unkeyed turns: a keyed one belongs to the host run that
/// enqueued it, and the strays sweep cancels it when that run is gone. `redeemedBefore` is any claim of the turn having
/// been redeemed (`running_at`): its prompt may have reached an engine, so the host cancels it instead of running it again
/// (`SkipRedeemed`). Every schedule turn in this core.db was fired on this Mac, for an agent the index lists here. Each item
/// carries its `source`; a `wake` turn also answers its `door` (`run`: the kernel resumes it; `host`: the host takes it), the
/// ids of the requests it carries (`requestIds`, in the order they came in) and the `note` it was made from (its prompt); an `ask`
/// turn (a `--bg` ask's callee) answers `ask` (the ask's id), `out` (the file its run gives the callee as stdout), `opts`, `askedBy` and
/// `askSession`.
fn queued(core: &Core, sources: &[&str]) -> Result<Value> {
    let owner = owner_id(core);
    let mut st = core.conn().prepare(&format!(
        "SELECT t.id, t.conversation, c.agent, c.engine, t.person, t.prompt, t.deadline, t.parked_reason,
                EXISTS (SELECT 1 FROM claims k WHERE k.turn = t.id AND k.running_at IS NOT NULL),
                (SELECT f.job FROM sched_fires f WHERE f.agent = c.agent AND f.turn_id = CAST(t.id AS TEXT) LIMIT 1),
                (SELECT f.settings FROM sched_fires f WHERE f.agent = c.agent AND f.turn_id = CAST(t.id AS TEXT) LIMIT 1),
                t.source,
                (SELECT s.door FROM wake_turns w JOIN wake_sessions s ON s.session = w.session WHERE w.turn_id = t.id),
                (SELECT w.run FROM wake_turns w WHERE w.turn_id = t.id),
                (SELECT a.id || char(0) || COALESCE(a.out_path, '') FROM asks a WHERE a.turn = t.id),
                (SELECT a.extra FROM asks a WHERE a.turn = t.id),
                (SELECT a.caller_agent FROM asks a WHERE a.turn = t.id),
                (SELECT a.session FROM asks a WHERE a.turn = t.id),
                (SELECT a.origin_computer FROM asks a WHERE a.turn = t.id)
         FROM turns t JOIN conversations c ON c.id = t.conversation
         WHERE t.enq_key IS NULL AND t.source IN {} AND t.state IN ('queued', 'parked')
         ORDER BY t.id",
        detached::quoted(sources)
    ))?;
    let mut ids = core
        .conn()
        .prepare("SELECT id FROM wake_items WHERE run = ?1 ORDER BY seq")?;
    let turns = st
        .query_map([], |r| {
            let person: String = r.get(4)?;
            let source: String = r.get(11)?;
            let wake = source == "wake";
            let asked: Option<String> = r.get(14)?;
            let mut item = json!({
                "turn": r.get::<_, i64>(0)?,
                "conversation": r.get::<_, String>(1)?,
                "agent": r.get::<_, String>(2)?,
                "engine": r.get::<_, String>(3)?,
                "job": r.get::<_, Option<String>>(9)?,
                // `{model, effort, harness}` fixed when the turn was fired (null for a turn fired before they were kept: the run
                // reads the job's current values).
                "settings": r
                    .get::<_, Option<String>>(10)?
                    .and_then(|s| serde_json::from_str::<Value>(&s).ok()),
                // null when the owner can't be read: the host says so instead of letting every run expire quietly.
                // A wake's turn with no person is made for the word `owner` (`wake::turns::start_in`).
                "owner": owner.as_deref().map(|o| o == person || ((wake || asked.is_some()) && person == "owner")),
                "person": person,
                "prompt": r.get::<_, String>(5)?,
                "deadline": r.get::<_, Option<i64>>(6)?,
                "parkedReason": r.get::<_, Option<String>>(7)?,
                "redeemedBefore": r.get::<_, bool>(8)?,
                "source": source,
            });
            // An ask's callee (design 2026-11-24-ask-ledger R2): its id, and the file the host's run gives the callee as stdout.
            if let Some((id, out)) = asked.as_deref().and_then(|a| a.split_once('\0')) {
                item["ask"] = json!(id);
                item["out"] = if out.is_empty() { Value::Null } else { json!(out) };
                // What the caller asked for (`-m -e -C -p`), who asked, and the callee's session once it has one (a card's resume
                // goes on it): a row from before the fields has none of them.
                let extra: Option<String> = r.get(15)?;
                item["opts"] = extra
                    .and_then(|e| serde_json::from_str::<Value>(&e).ok())
                    .and_then(|e| e.get("opts").cloned())
                    .unwrap_or(Value::Null);
                item["askedBy"] = json!(r.get::<_, Option<String>>(16)?);
                item["askSession"] = json!(r.get::<_, Option<String>>(17)?);
                // The computer that sent it (an ask from a paired computer), else null: the host starts none while the pairings are unsettled.
                item["originComputer"] = json!(r.get::<_, Option<String>>(18)?);
            }
            if wake {
                let run: Option<String> = r.get(13)?;
                let request_ids = match run {
                    Some(run) => ids
                        .query_map([run], |i| i.get::<_, String>(0))?
                        .collect::<std::result::Result<Vec<_>, _>>()?,
                    None => Vec::new(),
                };
                item["door"] = json!(r.get::<_, Option<String>>(12)?);
                item["requestIds"] = json!(request_ids);
                item["note"] = item["prompt"].clone();
            }
            Ok(item)
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(json!({ "turns": turns }))
}

/// The owner's id in the authority tables (the person a job with none runs as); `None` when they cannot be read.
#[cfg(unix)]
fn owner_id(core: &Core) -> Option<String> {
    crate::authority::tables_within(core.conn())
        .ok()
        .and_then(|auth| crate::schedules::owner_in(&auth))
}

#[cfg(not(unix))]
fn owner_id(_core: &Core) -> Option<String> {
    None
}

#[cfg(unix)]
fn turn(core: &mut Core, p: &Value, now: i64) -> Result<Value> {
    use crate::accounts::failover::{NewSession, Started, claim_next};
    use kith_kernel::accounts::{Ctx, System};

    let (folders, kernel) = core.folders_for(p)?;
    let env = p.get("env").and_then(Value::as_object);
    let lookup = |name: &str| {
        env.and_then(|e| e.get(name))
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let system = System {
        kernel: kernel.clone(),
    };
    let ctx = Ctx {
        machine: folders.machine.clone(),
        agents: folders.agents.clone(),
        kernel,
        home: folders.home.clone(),
        claude_config_dir: lookup("CLAUDE_CONFIG_DIR"),
        out: &system,
    };
    let tctx = kith_kernel::threads::Ctx {
        state: Some(folders.state.clone()),
        machine: Some(folders.machine.clone()),
        home: folders.home.clone(),
        env: &lookup,
    };
    // `replaces` is the session a rebind expects the row to hold; it means nothing without `rebind: true`.
    let replaces = match p.get("replaces") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_str()
                .ok_or_else(|| bad("replaces is a session id"))?
                .to_owned(),
        ),
    };
    if replaces.is_some() && p.get("rebind").and_then(Value::as_bool) != Some(true) {
        return Err(bad("replaces goes with rebind: true"));
    }
    // `rebind` at all is the host saying it speaks the bind protocol; none is an older host (see the header).
    let bind = match p.get("rebind") {
        None | Some(Value::Null) => rows::Bind::Keep,
        Some(v) => rows::Bind::Strict {
            rebind: v.as_bool().ok_or_else(|| bad("rebind is true or false"))?,
            replaces: replaces.as_deref(),
        },
    };
    let req = NewClaim {
        conversation: need(p, "conversation")?,
        kind: Kind::Turn,
        person: person(p)?,
        turn: Some(int(p, "turn")?),
        holder_instance: word(p, "holderInstance"),
        account: word(p, "account"),
        process: None,
        revoke_seen: int(p, "revokeSeen")?,
    };
    let account_else: Vec<String> = match p.get("accountElse") {
        None | Some(Value::Null) => Vec::new(),
        Some(v) => v
            .as_array()
            .and_then(|a| a.iter().map(|e| e.as_str().map(str::to_owned)).collect())
            .ok_or_else(|| bad("accountElse is a list of account ids"))?,
    };
    let started = claim_next(
        core,
        &ctx,
        &req,
        &NewSession {
            ctx: &tctx,
            cwd: need(p, "cwd")?,
            session_id: need(p, "sessionId")?,
            bind,
            account_else: &account_else,
        },
        now,
    );
    match started {
        Ok(Started::Claimed {
            claimed,
            account,
            fresh,
            session,
        }) => Ok(json!({
            "status": "claimed", "claimId": claimed.claim_id, "generation": claimed.generation,
            "account": account, "fresh": fresh, "session": session.session_id,
        })),
        Ok(Started::Session { have, why }) => {
            Ok(json!({ "refused": "session", "have": have, "why": why }))
        }
        Ok(Started::Account {
            account,
            out_until,
            reason,
            why,
        }) => Ok(json!({
            "refused": "account", "account": account, "outUntil": out_until, "reason": reason, "why": why,
        })),
        Ok(Started::Exhausted(text)) => Ok(json!({ "status": "exhausted", "text": text })),
        Err(e) => refusal(e),
    }
}

#[cfg(not(unix))]
fn turn(_core: &mut Core, _p: &Value, _now: i64) -> Result<Value> {
    Err(Error::NotServed(
        "kith-core: hostclaim.turn is not served on this platform".into(),
    ))
}

#[cfg(test)]
#[path = "hostclaim_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "hostclaim_bind_tests.rs"]
mod bind_tests;

#[cfg(test)]
#[cfg(unix)]
#[path = "hostclaim_ended_tests.rs"]
mod ended_tests;

#[cfg(test)]
#[path = "hostclaim_account_tests.rs"]
mod account_tests;
