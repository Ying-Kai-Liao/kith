//! The host's Writer mode (designs/2026-11-14-m3-cutover sections 1.2 to 1.4): each warm turn runs on a core claim plus the
//! per-turn writer lock, which a resident `kith-stub` holds for the host. The host's actors call it
//! (`agent/bot/writer.rs`, P7b), and nothing in a shipped build turns it on but the switched claims module.
//!
//! **The mode** ([`Mode`]) is read from the gate at every begin and at the caller's tick, not once at host start. `Files` is
//! today's path and the default. `Shadow` is `KITH_HOST_CORE_CLAIMS=1` (`core_claims`). `Writer` only when
//! `cutover.mayServe {module: "claims"}` answers `ok: true`; no env var turns it on. An unclear gate (a warning, a refusal,
//! no core) with the switch file there is `Held`: the turn waits ([`Begin::NotWriter`]) and no `hostclaim.*` call is made.
//!
//! **One turn** ([`CoreWriter::begin`]), each step one call:
//! 1. `hostclaim.enqueue` (refused as revoked: dropped), 2. `hostclaim.turn` (`claim_next`, the only way to claim a turn; the
//!    answers are the table in [`Begin`]), 3. the warm process follows the account the core picked, 4. the stub's `take`
//!    (`busy` reports `busy` and the turn parks `lock_busy`), 5. `hostclaim.redeem` on the stub's pid. The caller then syncs the
//!    transcript under the lock and prompts, and ends with [`CoreWriter::finish`].
//!
//! **Why the lock is the stub's.** A host that held the flock itself would free it in a crash while the engine still writes
//! (`WriterLock4` "holder holds warm locks itself"). The stub outlives the host, so the lock does too, and the next host start
//! ([`CoreWriter::adopt`]) ends what the old one left.
//!
//! Rules this keeps (`verification/writer-lock/Claims4.tla`):
//! - **A refused turn is not leaked.** A revoked, exhausted or failed claim is cancelled by the caller (`c4-fencecancel`,
//!   `c4-epochcancel`); `held`, `waiting` and `busy` park or stay queued, unlike Shadow mode.
//! - **Never `take` after `release` for the same claim**, and never release a lock whose redeem is unknown: a redeem whose reply
//!   was lost is checked with `show` first, and a claim `running` on our stub's pid stands. A begin repeated for the same turn
//!   answers the same thing (the retried `take` is `locked` again and the redeem `again`).
//! - **`LockStuck`** (`c4-lockstuck-*`): a redeem the core refused whose lock cannot be given back stops the claim and kills the
//!   process group; a lock must not outlive a claim that is not running.
//! - **One host instance per start** ([`host_instance`]): the old one's claims are not "ours" (no stale writer read as ours).
//!
//! Blocking: every call is a core row or a stub line, so an async caller runs them on a blocking thread.
//!
//! **The core binds the session a turn prompts** (room-turn design 2026-12-13, step 3; `verification/rooms/RoomBind.tla`). A turn
//! names its conversation (the core's row: a room's is the epoch's own, [`CoreWriter::ensure_room`]) and the session it will prompt
//! ([`Turn::session`], else the conversation's id), and sends [`Turn::rebind`], which is what tells the core this host speaks the
//! bind protocol. The core binds the session in the claim's transaction, after its revoke, basis and stopped-ask checks: a
//! conversation with no session takes it, one that holds it accepts it, and one bound to another is refused with
//! [`Begin::Have`] (the caller loads `have`, or, for a session this process made, begins again with `rebind` set). A session
//! another conversation holds is refused whatever `rebind` says. What is prompted is the session the claim names, never the host's own guess.
//!
//! A wake on a bot lane (`acp:<bot>:<lane>`) sends no `rebind`: its conversation is keyed by the lane, not bound to a session the
//! way a room's epoch is. It prompts the lane's current session, whatever the core's row for the wake conversation holds (the core
//! keeps that row as it is), so a wake never moves the lane's chat onto another session.
//!
//! A `hostclaim.enqueue` whose reply was lost is safe to repeat: every enqueue carries [`Turn::key`] (made once at accept), so
//! the retry lands on the same turn row. A `Down` is told apart from a refusal, so nothing else is guessed.
//!
//! The caller runs at most one begin per conversation at a time, and retries a lost end report ([`Finished::ReportLost`]) with
//! [`CoreWriter::retry_end`] on its slow tick.

use super::core_claims::row_answer;
use super::registry::{pid_runs, proc_start};
use crate::core_front::Answer;
use kith_acp::{Release, Take};
use kith_kernel::paths::Paths;
use serde_json::{Value, json};
use std::time::Duration;

#[path = "core_strays.rs"]
mod strays;
#[cfg(not(test))]
pub(crate) use strays::EVERY as STRAY_SWEEP_EVERY;

/// The core module whose switch turns Writer mode on.
pub const MODULE: &str = "claims";

/// Every host instance name starts with this (`core_claims::HOST_INSTANCE`'s name; the core tells a host's by it).
const INSTANCE_PREFIX: &str = "kith-serve-host";

/// How many times a release is tried before the lock is called stuck (`give_lock_back`).
const RELEASE_TRIES: usize = 3;

/// How long a `waiting` (reconcile) answer is waited out before the next try.
pub const RECONCILE_RETRY: Duration = Duration::from_secs(1);

/// How the host's turns are claimed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    /// The claim files are the writer; no core claims.
    #[default]
    Files,
    /// The claim file is the writer and the core claim shadows it (`core_claims`).
    Shadow,
    /// The core claim and the stub's lock are the writer.
    Writer,
    /// The gate cannot be read (stepping, rolling back, a marker that does not match, a refused question, a core that is
    /// down) and the switch file exists, so the core might be the writer: nothing runs and no `hostclaim.*` call is made until
    /// the gate answers clearly. The same rule as `detached/switch.rs` `decide` (`Gate::Held`).
    Held,
}

impl Mode {
    /// The mode for what the core's gate said. `said` is the answer to `cutover.mayServe {module: "claims"}`; `switch_file` is
    /// whether the module's switch file exists (the one thing readable when the core is down); `shadow_flag` is
    /// `KITH_HOST_CORE_CLAIMS=1`. Writer only on `ok: true`. A clear no (`ok: false`, no warning) is never Writer. Anything
    /// unclear (a warning, a refusal, no answer, a shape not known) with the switch file there is `Held`: a switched Mac whose
    /// core is down or mid-step waits, it neither falls back to files nor claims. With no switch file the module was never
    /// switched and an unclear gate is just a Mac without a core: not Writer.
    pub fn decide(said: &Answer, switch_file: bool, shadow_flag: bool) -> Self {
        let (writer, held) = match said {
            Answer::Done(v) => match (v.get("ok").and_then(Value::as_bool), v.get("warning").and_then(Value::as_str)) {
                (Some(true), _) => (true, false),
                (Some(false), None) => (false, false),
                _ => (false, switch_file),
            },
            Answer::Refused(_) | Answer::Down { .. } => (false, switch_file),
        };
        match (writer, held, shadow_flag) {
            (true, _, _) => Self::Writer,
            (false, true, _) => Self::Held,
            (false, false, true) => Self::Shadow,
            (false, false, false) => Self::Files,
        }
    }

    /// The mode right now: asks the core's gate. [`CoreWriter::begin`] asks it at every begin, and the caller's slow tick
    /// asks it again ([`CoreWriter::mode`]); it is not decided once at host start.
    pub fn select(folders: &Paths) -> Self {
        // Writer mode runs turns on a warm stub (`warm_stub`, Unix only), so Windows never selects it, whatever the
        // core's gate says: turns keep their claim files. Said once, not at every begin and tick.
        if cfg!(windows) {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::warn!(
                    "Writer mode is not supported on Windows (no warm stub there): conversations keep using claim files"
                );
            });
            // A switched machine never falls back to files (see `decide`): it waits.
            return if crate::core_front::switch_file_exists(folders, MODULE) { Self::Held } else { Self::Files };
        }
        let said = row_answer(folders, "cutover.mayServe", &json!({"module": MODULE}));
        Self::decide(&said, crate::core_front::switch_file_exists(folders, MODULE), super::core_claims::flag_on())
    }
}

/// This start's holder instance: `kith-serve-host/<pid>-<start stamp>`. The core ends the claims and processes of every
/// other host instance at [`CoreWriter::adopt`].
pub fn host_instance() -> String {
    let pid = std::process::id();
    format!("{INSTANCE_PREFIX}/{pid}-{}", proc_start(pid).unwrap_or_else(|| "0".into()).replace(' ', "_"))
}

/// The warm process a turn runs on: its stub, its control channel and the account it is connected as. The wiring package
/// implements it over `kith_acp::spawn_resident`; the tests over a real stub.
pub trait WarmStub {
    /// The stub's pid (`Acp::pid`): the process group leader the lock outlives the host with.
    fn pid(&self) -> u32;
    /// The account the process is connected as, when the host knows it.
    fn account(&self) -> Option<String>;
    /// `take <key> <claim>` on the control channel. `Err`: no answer (the stub is gone or wedged).
    fn take(&self, key: &str, claim: i64) -> std::io::Result<Take>;
    /// `release <key> <claim>`.
    fn release(&self, key: &str, claim: i64) -> std::io::Result<Release>;
    /// Starts the process again (a new stub, new pid), on `account` when given. The old one is gone when this returns.
    fn restart(&mut self, account: Option<&str>) -> std::io::Result<()>;
    /// Kills the stub's process group (engine and children). The lock goes with the stub.
    fn kill_group(&self);
}

/// One turn to begin. `id` is set when the same turn begins again (a retry, an unpark): it is never enqueued twice.
#[derive(Clone, Debug)]
pub struct Turn<'a> {
    pub id: Option<i64>,
    /// The core's conversation the turn is queued on. A plain turn's is the Claude session id it prompts (also the stub's lock
    /// key), unless [`Self::session`] names another; a room turn's is the epoch's own, as `hostclaim.ensure` answered it.
    pub conversation: &'a str,
    /// The Claude session the turn prompts, when it is not the conversation's id: a room's conversation (the core's id, not a
    /// session's) or one the core queued itself (a schedule's fire, `schedule:<agent>:<job>:<engine>`, which runs on a fresh
    /// session the host made). It is the lock key and the session the core is asked to bind (`hostclaim.turn`'s `sessionId`).
    pub session: Option<&'a str>,
    /// `hostclaim.turn`'s `rebind`: true moves a conversation bound to another session onto [`Self::lock_key`], when no other
    /// conversation holds that session. True for a session this process made after the core refused another ([`Begin::Have`]),
    /// and for a pulled schedule's fire (its fresh session replaces the last fire's); false otherwise, so a conversation keeps the
    /// session it has until the host chooses to leave it. `None` (not sent) for a pulled wake: the core neither binds nor refuses
    /// its session and keeps the wake conversation's row, and the turn prompts [`Self::lock_key`] whatever that row holds.
    pub rebind: Option<bool>,
    pub agent: &'a str,
    pub engine: &'a str,
    /// One of the core's turn sources (`kith_api::TURN_SOURCES`): `app`, `bot`, `room`, `schedule`...
    pub source: &'a str,
    /// The person the turn runs as; empty is the owner.
    pub person: &'a str,
    pub cwd: &'a str,
    /// `hostclaim.epoch` of the person, read at accept (before the host's may check).
    pub revoke_seen: i64,
    pub deadline: Option<i64>,
    /// Made once at accept ([`new_turn_key`]), carried on the queued item and sent with every enqueue: an enqueue whose reply
    /// was lost and is retried lands on the same turn row and spends the budget once (`turns.enq_key`).
    pub key: &'a str,
    /// The room fields of the enqueue (`basis`, `epochs`, `room`, `gen`, `level`, `joinEpoch`, `author`, `budget`...), a JSON
    /// object merged in as it is.
    pub room: Option<&'a Value>,
}

impl Turn<'_> {
    /// The stub's lock key: the session the turn writes.
    pub fn lock_key(&self) -> &str {
        self.session.unwrap_or(self.conversation)
    }
}

/// A fresh turn key, for [`Turn::key`]: made when the item is accepted, never again for the same item.
pub fn new_turn_key() -> String {
    let key = uuid::Uuid::new_v4().to_string();
    strays::register(&key);
    key
}

/// A turn that holds its claim and the lock: the caller syncs the transcript and prompts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    pub turn: i64,
    pub claim: i64,
    /// The stub the claim was redeemed on.
    pub pid: u32,
    pub started: String,
    /// The account the core picked (`None` when this is a repeated begin and the pick is not known again).
    pub account: Option<String>,
    /// The core had redeemed it already (a repeated begin).
    pub again: bool,
    /// The turn goes on by its id after this end (a scheduled run the core queued, moved to the next account): its `exit` is not
    /// followed by a cancel.
    pub keep: bool,
}

/// Why a turn is parked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Parked {
    /// A terminal or external claim writes: the item shows "waiting for your terminal session".
    TerminalLive,
    /// The stub's lock is held by something else (a `--direct` run): the claim ended `busy`.
    LockBusy,
}

/// What [`CoreWriter::claim_run`] came to.
#[derive(Debug, PartialEq, Eq)]
pub enum RunClaim {
    /// The claim, with no process yet.
    Claimed(i64),
    /// Not now (a writer holds the conversation, the claims wait for a reconcile): the turn stays queued and is pulled again.
    Later,
    /// The turn is gone for good (the core cancelled it, it is no longer waiting, its person was revoked).
    Gone,
    /// The core did not answer: the turn stays queued and is pulled again.
    Down(String),
    /// The core refused for a reason the host cannot mend: the caller cancels the turn with it.
    Refused(String),
}

/// What the core said to a write the host must get through (a cron run's cancel or end).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    Done,
    /// The core ran its rules and said no (the claim or turn is gone): nothing to ask again.
    Refused(String),
    /// Nothing answered: ask again later.
    Down(String),
}

/// Why a turn is dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dropped {
    /// The person was revoked: "Access was revoked."
    Revoked,
    /// The turn was cancelled or expired.
    NotWaiting,
    /// The core had already cancelled it (the conversation's ask was stopped).
    Stopped,
    /// The chain's turn budget is spent.
    Budget,
    /// The core refused for another reason (`said`).
    Refused,
}

/// What [`CoreWriter::begin`] came to. The table of design 1.3 step 3:
///
/// | core answer | outcome |
/// |---|---|
/// | `claimed` | [`Self::Running`] |
/// | `held`, writer is a terminal or external claim | [`Self::Parked`] `TerminalLive` |
/// | `held`, another turn's claim | [`Self::Queued`]: retry on the next tick |
/// | `waiting` | [`Self::Retry`] after 1 s |
/// | `notWaiting` | [`Self::Dropped`] |
/// | `revoked` | turn cancelled, [`Self::Dropped`] |
/// | `stopped` | [`Self::Dropped`] (the core cancelled it) |
/// | `exhausted` | turn cancelled, [`Self::Exhausted`] |
/// | `session` (with `have`) | [`Self::Have`]: the turn stays queued, nothing was claimed or bound |
#[derive(Debug, PartialEq, Eq)]
pub enum Begin {
    Running(Running),
    /// The gate does not say Writer (read at this begin, before any `hostclaim.*` call). `Held`: wait and begin again on the
    /// tick, nothing was asked of the core. `Files` or `Shadow`: the module was switched back; run the other path.
    NotWriter {
        turn: Option<i64>,
        mode: Mode,
    },
    /// Another turn's claim holds the conversation: stay queued, begin again (same turn id) on the next tick.
    Queued {
        turn: i64,
    },
    Retry {
        turn: i64,
        after: Duration,
    },
    Parked {
        turn: i64,
        why: Parked,
    },
    Dropped {
        turn: Option<i64>,
        why: Dropped,
        said: String,
    },
    /// No account is left: post `text`, fail the item.
    Exhausted {
        text: String,
    },
    /// The core does not answer. Nothing runs; begin again (same turn id when there is one) when it does.
    CoreDown {
        turn: Option<i64>,
        why: String,
    },
    /// The turn could not start (`why`); the claim is ended and the turn put back or cancelled.
    Failed {
        turn: Option<i64>,
        why: String,
    },
    /// The lock could not be given back: the claim is stopped and the process group killed.
    LockStuck {
        why: String,
    },
    /// The core would not bind the session the turn offered (`hostclaim.turn` refused `session`): nothing was claimed, the turn
    /// stays queued, and the begin is asked again (same turn id) on another session. `have` is the session the conversation is
    /// bound to (load it, or, when it cannot be loaded, make one and set [`Turn::rebind`]); `None` when the session offered is
    /// another conversation's and this conversation has none (make one). The session offered is never prompted.
    Have {
        turn: i64,
        have: Option<String>,
        why: String,
    },
}

/// What the core said to [`CoreWriter::ensure_room`].
#[derive(Debug, PartialEq, Eq)]
pub enum Ensured {
    /// The core's conversation of the room's (agent, join epoch): the one its turns are queued on.
    Conversation(String),
    /// The core ran its rules and said no (`why`): asking again changes nothing.
    Refused(String),
    /// Nothing answered: ask again later.
    Down(String),
}

/// What the core said to a read of one claim.
#[derive(Debug)]
pub enum RowSaid {
    Row(Option<Value>),
    /// The core ran its rules and will not answer (the module was rolled back, this host is not the writer).
    Refused(String),
    /// Nothing answered: asking again is right.
    Down,
}

/// How a turn ended, for [`CoreWriter::finish`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The prompt finished (or the user stopped it through `session/cancel`): release, then `done`.
    Done,
    /// The account's usage ran out: release, then `exit {out_of_usage}`; the core requeues the turn.
    OutOfUsage,
    /// The turn leaves its claim without prompting, and the process lives on (a thread a terminal forked: the turn goes on another
    /// session): release, then a plain `exit`. Not `abandon`, whose stop makes the core kill the claim's process, and not
    /// `OutOfUsage`, which marks the account out. The caller cancels the turn `exit` put back.
    Left,
    /// A room-level turn: stop the claim, kill the process group. Room processes are never warm.
    Room,
    /// The host killed the process (the 15 s stop): `exit`.
    Killed,
    /// The prompt failed and the process is gone (the core killed it, or it crashed): `exit`, so the core puts the turn back
    /// instead of reading a finished one. The lock went with the stub: nothing is released.
    Died,
    /// The turn was given up before it ran and its process killed ([`CoreWriter::abandon`]): only the stop of the claim is sent again,
    /// never an `exit` (that would put the abandoned item back to run).
    Abandoned,
}

/// What [`CoreWriter::finish`] came to.
#[derive(Debug, PartialEq, Eq)]
pub enum Finished {
    /// The lock is released and the end reported.
    Reported,
    /// The lock is released but the core did not take the report (`why`): the claim stays `running` (a writer) until the
    /// caller's slow tick sends it again with [`CoreWriter::retry_end`].
    ReportLost(String),
    /// A room turn's claim is stopped and its process group killed; `gone` says whether the process is confirmed gone and its
    /// `warm_procs` row forgotten.
    RoomEnded { gone: bool },
    /// The lock could not be released: the claim is stopped and the process group killed.
    LockStuck(String),
}

/// What [`CoreWriter::adopt`] ended.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Adopted {
    /// Claims ended at once (never redeemed).
    pub ended: Vec<i64>,
    /// Processes the core signals until they are gone (`kill_resend`).
    pub kill: Vec<i64>,
}

/// The host's writer over the core's `hostclaim.*` rows.
pub struct CoreWriter {
    folders: Paths,
    instance: String,
}

enum Step {
    Go(Begin),
    /// The stub failed: the claim was reported `exit`, the process restarted; claim again.
    Again,
}

fn failed(why: impl std::fmt::Display) -> Begin {
    Begin::Failed { turn: None, why: why.to_string() }
}

impl CoreWriter {
    /// A writer for this host start.
    pub fn new(folders: Paths) -> Self {
        Self::with_instance(folders, host_instance())
    }

    pub fn with_instance(folders: Paths, instance: String) -> Self {
        Self { folders, instance }
    }

    #[cfg(test)]
    pub fn instance(&self) -> &str {
        &self.instance
    }

    /// The core's folders this writer asks (its machine folder holds the writer locks).
    pub fn folders(&self) -> &Paths {
        &self.folders
    }

    fn call(&self, method: &str, params: &Value) -> Answer {
        row_answer(&self.folders, method, params)
    }

    /// A row that answers data: `Err(why)` when the core did not answer (down, or it refused the call itself).
    pub(crate) fn data(&self, method: &str, params: &Value) -> Result<Value, String> {
        match self.call(method, params) {
            Answer::Done(v) => Ok(v),
            Answer::Refused(said) => Err(said),
            Answer::Down { why, .. } => Err(why),
        }
    }

    /// `hostclaim.epoch` of a person, to be read at accept, before the host's may check, and carried on the queued item.
    pub fn epoch(&self, person: &str) -> std::io::Result<i64> {
        let v = self.data("hostclaim.epoch", &json!({"person": owner_or(person)})).map_err(std::io::Error::other)?;
        v["epoch"].as_i64().ok_or_else(|| std::io::Error::other("the core gave no epoch"))
    }

    /// `hostclaim.ensure` with a room: the core's own conversation of (`agent`, `room`, `join_epoch`), made when the epoch has
    /// none. The host offers no id: the answer is the epoch's conversation whatever session an earlier host run named it by, so
    /// an actor that lost it (a restart, a load that ended on another session) is given it back and never makes a second one.
    /// `bind` makes the core refuse a conversation that would be named by another conversation's session. Asked once the host's
    /// own may check passed; the revoke, basis and stopped-ask checks stay the enqueue's and the claim's.
    pub fn ensure_room(&self, agent: &str, engine: &str, room: &str, join_epoch: i64) -> Ensured {
        let ask = json!({"agent": agent, "engine": engine, "room": room, "joinEpoch": join_epoch, "bind": true});
        match self.call("hostclaim.ensure", &ask) {
            Answer::Done(v) => match v["conversation"].as_str() {
                Some(id) => Ensured::Conversation(id.to_owned()),
                None => Ensured::Refused(v["why"].as_str().unwrap_or("the core gave no conversation").to_owned()),
            },
            Answer::Refused(said) => Ensured::Refused(said),
            Answer::Down { why, .. } => Ensured::Down(why),
        }
    }

    /// The live claim on a conversation (`None`: none), or the reason the core could not say.
    fn live(&self, conversation: &str) -> Result<Option<Value>, String> {
        Ok(Some(self.data("hostclaim.show", &json!({"conversation": conversation}))?["claim"].clone())
            .filter(Value::is_object))
    }

    /// Whether the core answered the cancel (a turn that could not be cancelled, because it already ended, is an answer too).
    fn cancel(&self, turn: i64, why: &str) -> bool {
        let done = matches!(self.call("hostclaim.cancel", &json!({"turn": turn, "reason": why})), Answer::Done(_));
        if done {
            strays::forget_turn(turn);
        }
        done
    }

    /// [`Self::cancel_turn`] that tells a refusal from silence: a refused cancel has nothing left to cancel (the core ran its
    /// rules), only [`Told::Down`] is worth asking again.
    pub fn cancel_told(&self, turn: i64, why: &str) -> Told {
        match self.call("hostclaim.cancel", &json!({"turn": turn, "reason": why})) {
            Answer::Done(_) => {
                strays::forget_turn(turn);
                Told::Done
            }
            Answer::Refused(said) => Told::Refused(said),
            Answer::Down { why, .. } => Told::Down(why),
        }
    }

    /// `hostclaim.queued`: the turns the core queued that no host began (a schedule's fire), for the host's runner
    /// (`detached/core_runs.rs`). `Err(why)`: the core did not answer.
    pub fn queued(&self) -> Result<Vec<Value>, String> {
        self.queued_from(&["schedule"])
    }

    /// [`Self::queued`] for the detached sources it names (`schedule`, `wake`, `ask`): the wake clock lists the wake turns.
    pub fn queued_from(&self, sources: &[&str]) -> Result<Vec<Value>, String> {
        let params = if sources == ["schedule"] { json!({}) } else { json!({"sources": sources}) };
        let v = self.data("hostclaim.queued", &params)?;
        Ok(v["turns"].as_array().cloned().unwrap_or_default())
    }

    /// Cancels a turn the host gave up before it ran (the item was stopped while it waited): a turn row left queued would be
    /// the core's to expire, never the host's to run. `false`: the core did not answer, the caller may try again.
    pub fn cancel_turn(&self, turn: i64, why: &str) -> bool {
        self.cancel(turn, why)
    }

    /// Claims a pulled detached turn for a run that has no process yet (`hostclaim.claim`, kind `scheduleRun`, `wakeRun` or
    /// `askRun`): the run's own process attaches itself with `claim.attach` before it starts the engine. The revoke epoch is read
    /// first, before the host's may check of the turn's person.
    pub fn claim_run_as(&self, kind: &str, conversation: &str, person: &str, turn: i64) -> RunClaim {
        let epoch = match self.epoch(person) {
            Ok(e) => e,
            Err(e) => return RunClaim::Down(e.to_string()),
        };
        let ask = json!({"conversation": conversation, "kind": kind, "person": person, "turn": turn,
                         "revokeSeen": epoch, "holderInstance": self.instance});
        match self.call("hostclaim.claim", &ask) {
            Answer::Down { why, .. } | Answer::Refused(why) => RunClaim::Down(why),
            Answer::Done(v) => match (v["claimId"].as_i64(), v["refused"].as_str()) {
                (Some(id), _) => RunClaim::Claimed(id),
                // A writer holds the conversation, or the claims wait for the reconcile: the turn stays queued, pulled again.
                (None, Some("held" | "waiting")) => RunClaim::Later,
                // Cancelled by the core (a paused job, a stopped ask), gone, or the person was revoked meanwhile.
                (None, Some("paused" | "stopped" | "notWaiting" | "revoked")) => RunClaim::Gone,
                _ => RunClaim::Refused(v["why"].as_str().unwrap_or("the core refused the claim").to_owned()),
            },
        }
    }

    /// The end of a cron run's process, as its starter saw it: `done` for a clean exit, `exit` otherwise (the turn is `failed`,
    /// never put back: its prompt may have gone out). The caller cancels the turn first for a run that never attached
    /// ([`Self::cancel_told`]: a no-op for one that did) and asks again while this says [`Told::Down`]: a claim of kind `turn`
    /// with no process is ended by nothing else while the host lives.
    pub fn run_over(&self, claim: i64, pid: u32, clean: bool, why: &str) -> Told {
        match self.call(
            "hostclaim.report",
            &json!({"claimId": claim, "kind": if clean { "done" } else { "exit" },
                    "body": json!({"out_of_usage": false, "pid": pid, "why": why}).to_string()}),
        ) {
            Answer::Done(_) => Told::Done,
            Answer::Refused(said) => Told::Refused(said),
            Answer::Down { why, .. } => Told::Down(why),
        }
    }

    /// The claim `claim` in whatever state it is (`hostclaim.show` by id): `{state, pid, ...}`, `None` when the core has none of
    /// that id. `Err(why)`: the core did not answer. A run the host started reads it to know whether its launch attached.
    #[cfg(all(test, unix))]
    pub fn claim_row(&self, claim: i64) -> Result<Option<Value>, String> {
        let said = self.data("hostclaim.show", &json!({"claimId": claim}))?;
        Ok(Some(said["claim"].clone()).filter(Value::is_object))
    }

    /// [`Self::claim_row`] that tells a core that is down (ask again) from one that refused (it will not say: stop asking).
    pub fn claim_row_said(&self, claim: i64) -> RowSaid {
        match self.call("hostclaim.show", &json!({"claimId": claim})) {
            Answer::Done(v) => RowSaid::Row(Some(v["claim"].clone()).filter(Value::is_object)),
            Answer::Refused(why) => RowSaid::Refused(why),
            Answer::Down { .. } => RowSaid::Down,
        }
    }

    /// Gives a claim whose run never attached back and queues its turn again (`hostclaim.stop` with `requeue`): the turn is
    /// pulled again, not a failed try. Asked again by the caller while this says [`Told::Down`].
    pub fn stop_requeue(&self, claim: i64, why: &str) -> Told {
        match self.call("hostclaim.stop", &json!({"claimId": claim, "reason": why, "requeue": true})) {
            Answer::Done(_) => Told::Done,
            Answer::Refused(said) => Told::Refused(said),
            Answer::Down { why, .. } => Told::Down(why),
        }
    }

    /// Whether the core still holds the claim of a detached run as the run's own (`claimed` or `running`): `Some(false)` once it
    /// ended or is `ending`, which only a stop (`ask.end`, a Stop, a revoke) puts it in before the run's own report, `None` when the core did not answer (the run goes on: silence is not an end).
    pub fn claim_alive(&self, claim: i64) -> Option<bool> {
        let v = self.data("hostclaim.show", &json!({"claimId": claim})).ok()?;
        Some(matches!(v["claim"]["state"].as_str(), Some("claimed" | "running")))
    }

    /// `ask.finish` for the run of a `--bg` ask (design 2026-11-24-ask-ledger R3): `out` is what the run's out file held, `turn` the
    /// turn whose run ended (a settle goes by the ask's current turn). A refusal is an answer (no such ask, or a stopped one: the
    /// core left it alone); only [`Told::Down`] is asked again. The core settles each ask once, so asking twice is safe.
    pub fn ask_finish(&self, id: &str, turn: i64, out: &str) -> Told {
        match self.call("ask.finish", &json!({"id": id, "turn": turn, "out": out})) {
            Answer::Done(_) => Told::Done,
            Answer::Refused(said) => Told::Refused(said),
            Answer::Down { why, .. } => Told::Down(why),
        }
    }

    /// `pid: None` sends a report that names no process: the core keeps the claim `ending` and `end_gone` ends it once the
    /// recorded process and its group are gone.
    fn report(&self, claim: i64, kind: &str, pid: Option<u32>, extra: &Value) -> Result<(), String> {
        let mut body = json!({"out_of_usage": false});
        if let (Some(b), Some(pid)) = (body.as_object_mut(), pid) {
            b.insert("pid".into(), pid.into());
        }
        if let (Some(b), Some(e)) = (body.as_object_mut(), extra.as_object()) {
            b.extend(e.clone());
        }
        self.data("hostclaim.report", &json!({"claimId": claim, "kind": kind, "body": body.to_string()})).map(drop)
    }

    /// The mode right now (the gate read again). The caller's slow tick asks it too, so a module that is half-stepped or rolled
    /// back is noticed while turns wait.
    pub fn mode(&self) -> Mode {
        Mode::select(&self.folders)
    }

    /// Begins `t` on the warm process `stub`: steps 2 to 6 of design 1.3. Call it again with the same turn id after
    /// [`Begin::Queued`], [`Begin::Retry`], [`Begin::CoreDown`], [`Begin::NotWriter`] or an unpark. The caller runs at most one
    /// begin per conversation at a time.
    ///
    /// The gate is read first, at every begin: only `ok: true` is Writer, and in `Held` the core is asked nothing else.
    pub fn begin(&self, t: &Turn<'_>, stub: &mut dyn WarmStub) -> Begin {
        let mode = self.mode();
        if mode != Mode::Writer {
            return Begin::NotWriter { turn: t.id, mode };
        }
        let mut turn = t.id;
        let mut claim = None;
        // A claim of this very turn that a repeated begin resumes (the reply was lost, or the redeem did not finish). Any
        // other live claim is a writer like any other: the core answers `held` and the turn stays queued. Begin never ends a
        // claim it was not asked to: a lost end report is retried with [`CoreWriter::retry_end`], an abandoned begin with
        // [`CoreWriter::abandon`], an old host's claim is ended by [`CoreWriter::adopt`].
        match self.live(t.conversation) {
            Err(why) => return Begin::CoreDown { turn, why },
            // A stopped turn claim whose process is gone (an abandon whose settle was lost, or an older host's) holds the
            // conversation until someone settles it: the core ends it, and this begin goes on to claim.
            Ok(Some(c)) if c["kind"] == "turn" && c["state"] == "ending" && stub_gone(&c) => {
                let _ = self.call("hostclaim.settle", &json!({}));
                if let (Some(pid), Some(started)) =
                    (c["pid"].as_u64().and_then(|p| u32::try_from(p).ok()), c["started"].as_str())
                {
                    let _ = self.proc_gone(pid, started);
                }
            }
            Ok(Some(c)) if c["holderInstance"] == self.instance.as_str() && c["kind"] == "turn" => {
                // The same stub, or a claim not redeemed yet (no pid).
                let same = c["pid"].is_null() || c["pid"].as_u64() == Some(u64::from(stub.pid()));
                let theirs = t.id.is_some() && c["turn"].as_i64() == t.id;
                match (theirs, same, c["claimId"].as_i64(), c["state"].as_str()) {
                    (true, true, Some(id), Some("claimed" | "running")) => claim = Some(id),
                    // Our own turn's claim on a stub that is gone (the stub restarted, so this is another pid): nothing is
                    // writing and nothing will redeem it, and left alone it reads as `held` until the next host start. It is
                    // stopped with the turn put back, the core ends it once it sees the pid gone, and the turn claims again.
                    (true, false, Some(id), Some("claimed" | "running")) if stub_gone(&c) => {
                        if let Err(why) = self.end_orphan(id) {
                            return Begin::CoreDown { turn, why };
                        }
                    }
                    _ => {}
                }
            }
            Ok(_) => {}
        }
        for attempt in 0..2 {
            let step = self.attempt(t, stub, &mut turn, &mut claim, attempt == 0);
            match step {
                Step::Go(b) => return b,
                Step::Again => claim = None,
            }
        }
        Begin::Failed { turn, why: "the stub failed twice".into() }
    }

    /// Stops our own claim on a gone stub with the turn requeued, then lets the core end it (it sees the pid gone).
    fn end_orphan(&self, claim: i64) -> Result<(), String> {
        self.data("hostclaim.stop", &json!({"claimId": claim, "reason": "stub gone", "requeue": true}))?;
        self.data("hostclaim.settle", &json!({})).map(drop)
    }

    fn attempt(
        &self,
        t: &Turn<'_>,
        stub: &mut dyn WarmStub,
        turn: &mut Option<i64>,
        claim: &mut Option<i64>,
        retry: bool,
    ) -> Step {
        let person = owner_or(t.person);
        if turn.is_none() {
            let mut ask = json!({"conversation": t.conversation, "agent": t.agent, "engine": t.engine, "source": t.source,
                                 "person": person, "prompt": "", "revokeSeen": t.revoke_seen, "key": t.key});
            if let Some(d) = t.deadline {
                ask["deadline"] = json!(d);
            }
            if let (Some(a), Some(Value::Object(room))) = (ask.as_object_mut(), t.room) {
                a.extend(room.clone());
            }
            strays::register(t.key);
            match self.call("hostclaim.enqueue", &ask) {
                Answer::Done(v) => match v["turn"].as_i64() {
                    Some(id) => {
                        strays::bind(t.key, id);
                        *turn = Some(id);
                    }
                    None => return Step::Go(refusal(None, &v)),
                },
                Answer::Refused(said) => return Step::Go(failed(said)),
                Answer::Down { why, .. } => return Step::Go(Begin::CoreDown { turn: None, why }),
            }
        }
        let Some(turn_id) = *turn else { return Step::Go(failed("no turn")) };
        let (claim_id, account) = match *claim {
            Some(id) => (id, None),
            None => match self.claim_turn(t, turn_id, person, stub.account().as_deref()) {
                Ok(got) => got,
                Err(b) => return Step::Go(b),
            },
        };
        // 4. The core picks the account and the host follows (a claim not redeemed has no pid: a stop ends it by CAS).
        if let Some(want) = &account
            && stub.account().as_ref() != Some(want)
            && let Err(e) = stub.restart(Some(want))
        {
            let _ = self.call(
                "hostclaim.stop",
                &json!({"claimId": claim_id, "reason": "account switch failed", "requeue": true}),
            );
            return Step::Go(Begin::Failed { turn: Some(turn_id), why: format!("restarting on {want}: {e}") });
        }
        // 5. The lock.
        let pid = stub.pid();
        match stub.take(t.lock_key(), claim_id) {
            Ok(Take::Locked) => {}
            Ok(Take::Busy) => {
                return Step::Go(match self.busy(claim_id, pid) {
                    Ok(()) => Begin::Parked { turn: turn_id, why: Parked::LockBusy },
                    Err(why) => Begin::CoreDown { turn: Some(turn_id), why },
                });
            }
            Ok(Take::Error(why)) => return self.stub_failed(stub, claim_id, pid, retry, turn_id, &why),
            Err(e) => return self.stub_failed(stub, claim_id, pid, retry, turn_id, &e.to_string()),
        }
        // 6. The redeem.
        Step::Go(self.redeem(t, stub, turn_id, claim_id, account.as_ref()))
    }

    /// Step 3: `hostclaim.turn`. `Ok` is the claim and the account it runs on; `Err` is what the answer comes to. `account`
    /// is the one the warm process runs as: until accounts are switched the core uses it as sent and records it (it does
    /// not pick), and once switched the core's pick stands and the host follows it (step 4).
    fn claim_turn(
        &self,
        t: &Turn<'_>,
        turn_id: i64,
        person: &str,
        account: Option<&str>,
    ) -> Result<(i64, Option<String>), Begin> {
        let mut ask = json!({"conversation": t.conversation, "turn": turn_id, "person": person,
                             "revokeSeen": t.revoke_seen, "cwd": t.cwd, "sessionId": t.lock_key(),
                             "holderInstance": self.instance});
        if let Some(rebind) = t.rebind {
            ask["rebind"] = json!(rebind);
        }
        if let Some(a) = account {
            ask["account"] = json!(a);
        }
        for (k, v) in crate::core_front::caller_env() {
            ask["env"][k] = v;
        }
        match self.call("hostclaim.turn", &ask) {
            Answer::Down { why, .. } => Err(Begin::CoreDown { turn: Some(turn_id), why }),
            Answer::Refused(said) => Err(Begin::Failed { turn: Some(turn_id), why: said }),
            Answer::Done(v) => match (v["status"].as_str(), v["claimId"].as_i64()) {
                (Some("claimed"), Some(id)) => self.bound(t, turn_id, id, &v),
                (Some("exhausted"), _) => {
                    self.cancel(turn_id, "no account left");
                    let text = v["text"].as_str().unwrap_or("no account left").to_owned();
                    Err(Begin::Exhausted { text })
                }
                _ => Err(self.not_claimed(t, turn_id, &v)),
            },
        }
    }

    /// The claim the core gave (`v` is its answer). The session it names is the one the turn prompts: a core that binds another
    /// than the one offered (`session` in the answer, an older core sends none and keeps its row) has the claim put back, so a
    /// session the claim does not name is never prompted. A turn that sent no `rebind` (a pulled wake) asked for no bind: the
    /// session in the answer is the row the core kept, and the turn prompts its own.
    fn bound(&self, t: &Turn<'_>, turn: i64, claim: i64, v: &Value) -> Result<(i64, Option<String>), Begin> {
        let asked = v["session"].as_str().filter(|_| t.rebind.is_some());
        if let Some(bound) = asked.filter(|s| *s != t.lock_key()) {
            let why = format!("the core bound session {bound}, not {}", t.lock_key());
            let _ = self
                .call("hostclaim.stop", &json!({"claimId": claim, "reason": "bound another session", "requeue": true}));
            return Err(Begin::Failed { turn: Some(turn), why });
        }
        Ok((claim, v["account"].as_str().map(str::to_owned)))
    }

    /// A claim the core would not give (`v` is its refusal as data).
    fn not_claimed(&self, t: &Turn<'_>, turn: i64, v: &Value) -> Begin {
        let said = v["why"].as_str().unwrap_or_default().to_owned();
        let drop = |why| Begin::Dropped { turn: Some(turn), why, said: said.clone() };
        match v["refused"].as_str() {
            Some("held") => match self.live(t.conversation) {
                Err(why) => Begin::CoreDown { turn: Some(turn), why },
                Ok(Some(c)) if matches!(c["kind"].as_str(), Some("terminal" | "external")) => {
                    match self.data("hostclaim.park", &json!({"turn": turn, "reason": "terminal_live"})) {
                        Ok(p) if p["parked"] == true => Begin::Parked { turn, why: Parked::TerminalLive },
                        // Not queued any more (cancelled meanwhile): the next begin finds out.
                        _ => Begin::Queued { turn },
                    }
                }
                Ok(_) => Begin::Queued { turn },
            },
            Some("waiting") => Begin::Retry { turn, after: RECONCILE_RETRY },
            // The bind came after the revoke, basis and stopped-ask checks and rolled the claim back: the turn waits as it was.
            Some("session") => Begin::Have { turn, have: v["have"].as_str().map(str::to_owned), why: said.clone() },
            Some("notWaiting") => drop(Dropped::NotWaiting),
            // A paused job's turn is cancelled by the core already, as a stopped ask's is.
            Some("stopped" | "paused") => drop(Dropped::Stopped),
            Some("revoked") => {
                self.cancel(turn, "revoked");
                drop(Dropped::Revoked)
            }
            Some("budget") => {
                self.cancel(turn, "budget");
                drop(Dropped::Budget)
            }
            _ => {
                self.cancel(turn, "refused");
                Begin::Failed { turn: Some(turn), why: format!("the core refused the claim: {v}") }
            }
        }
    }

    /// `take` got an error or no answer: the claim is reported `exit` (the core puts the turn back), the process restarted
    /// and the claim made again, once.
    fn stub_failed(&self, stub: &mut dyn WarmStub, claim: i64, pid: u32, retry: bool, turn: i64, why: &str) -> Step {
        let _ = self.report(claim, "exit", Some(pid), &json!({"why": why}));
        if !retry {
            return Step::Go(Begin::Failed { turn: Some(turn), why: format!("the stub failed again: {why}") });
        }
        match stub.restart(None) {
            Ok(()) => Step::Again,
            Err(e) => Step::Go(Begin::Failed { turn: Some(turn), why: format!("restarting the process: {e}") }),
        }
    }

    fn redeem(&self, t: &Turn<'_>, stub: &mut dyn WarmStub, turn: i64, claim: i64, account: Option<&String>) -> Begin {
        let pid = stub.pid();
        let Some(started) = proc_start(pid) else {
            return if give_lock_back(stub, t.lock_key(), claim) {
                // Put back, so `Failed` means ended: a claim left `claimed` would hold the conversation with nobody running.
                let _ =
                    self.call("hostclaim.stop", &json!({"claimId": claim, "reason": "no start time", "requeue": true}));
                Begin::Failed { turn: Some(turn), why: "the stub's start time can't be read".into() }
            } else {
                self.lock_stuck(stub, claim, "no start time")
            };
        };
        let ask = json!({"claimId": claim, "pid": pid, "started": started, "holderInstance": self.instance});
        let running = |again| {
            Begin::Running(Running {
                turn,
                claim,
                pid,
                started: started.clone(),
                account: account.cloned(),
                again,
                keep: false,
            })
        };
        for _ in 0..2 {
            match self.call("hostclaim.redeem", &ask) {
                Answer::Done(v) if v["running"] == true => return running(v["again"] == true),
                // The process is marked for a kill (a terminal's idle-kill or a revoke, `warm_procs.kill_at`): a turn run on it
                // would be killed under its prompt. The lock goes back and the turn is put back; the next begin finds the stub
                // gone (or the mark lifted) and starts on a process that stays.
                Answer::Done(v) if v["refused"] == "killing" => {
                    if !give_lock_back(stub, t.lock_key(), claim) {
                        return self.lock_stuck(stub, claim, "redeem refused (killing)");
                    }
                    let ask = json!({"claimId": claim, "reason": "process is being stopped", "requeue": true});
                    let _ = self.call("hostclaim.stop", &ask);
                    return Begin::Retry { turn, after: RECONCILE_RETRY };
                }
                Answer::Done(v) if v["refused"].is_string() => {
                    // Revoked, stopped or ended between the claim and the redeem: the lock goes back, the claim is not running.
                    let state = v["refused"].as_str().unwrap_or_default().to_owned();
                    if !give_lock_back(stub, t.lock_key(), claim) {
                        return self.lock_stuck(stub, claim, &format!("redeem refused ({state})"));
                    }
                    self.cancel(turn, "not redeemed");
                    return Begin::Dropped {
                        turn: Some(turn),
                        why: Dropped::Stopped,
                        said: format!("redeem refused ({state})"),
                    };
                }
                // The reply may have been lost after the core redeemed: a claim running on our pid stands.
                _ => match self.data("hostclaim.show", &json!({"claimId": claim})) {
                    Ok(s) if s["claim"]["state"] == "running" && s["claim"]["pid"].as_u64() == Some(u64::from(pid)) => {
                        return running(true);
                    }
                    Ok(s) if s["claim"]["state"] == "claimed" => {}
                    Ok(s) => {
                        // Ended meanwhile (a stop, a revoke): nothing is running, so the lock goes back.
                        if !give_lock_back(stub, t.lock_key(), claim) {
                            return self.lock_stuck(stub, claim, "claim ended during the redeem");
                        }
                        self.cancel(turn, "not redeemed");
                        return Begin::Dropped {
                            turn: Some(turn),
                            why: Dropped::Stopped,
                            said: s["claim"].to_string(),
                        };
                    }
                    Err(why) => return Begin::CoreDown { turn: Some(turn), why },
                },
            }
        }
        // The lock stays: a repeated begin takes it again (`locked`) and redeems, or finds the claim running.
        Begin::CoreDown { turn: Some(turn), why: "the redeem got no answer".into() }
    }

    /// The stub found the lock taken: the claim ends `busy` and the turn parks `lock_busy`.
    pub fn busy(&self, claim: i64, pid: u32) -> Result<(), String> {
        self.report(claim, "busy", Some(pid), &json!({}))
    }

    /// A lock that cannot be given back must not outlive a claim that is not running.
    fn lock_stuck(&self, stub: &dyn WarmStub, claim: i64, why: &str) -> Begin {
        tracing::error!(
            claim,
            why,
            "core writer: the lock could not be released; stopping the claim and killing the process"
        );
        let _ = self.call("hostclaim.stop", &json!({"claimId": claim, "reason": "lock stuck"}));
        stub.kill_group();
        Begin::LockStuck { why: why.to_owned() }
    }

    /// Ends the turn `run` began (design 1.3, "At end").
    pub fn finish(&self, run: &Running, conversation: &str, stub: &mut dyn WarmStub, end: End) -> Finished {
        match end {
            End::Room => {
                // The group is killed whether or not the core took the stop; a stop it did not take is sent again (with the settle) by
                // `send_end`, on the caller's slow tick.
                let stopped = self.stop_room_turn(run);
                stub.kill_group();
                // Forgotten once confirmed gone: `end_gone` then ends the claim; until then the core keeps the row to kill.
                let gone = self.settle_gone(run.pid, &run.started);
                match stopped {
                    Ok(()) => Finished::RoomEnded { gone },
                    Err(why) => Finished::ReportLost(why),
                }
            }
            End::Killed | End::Died | End::Abandoned => self.retry_end(run, end),
            End::Done | End::OutOfUsage | End::Left => {
                if !give_lock_back(stub, conversation, run.claim) {
                    let Begin::LockStuck { why } = self.lock_stuck(stub, run.claim, "release failed") else {
                        unreachable!()
                    };
                    strays::forget_turn(run.turn);
                    return Finished::LockStuck(why);
                }
                self.retry_end(run, end)
            }
        }
    }

    /// After a stopped claim's process group was killed: waits briefly for the process to exit, then lets the core end the
    /// claim (`settle`) and forgets the process. A process still there is left to the core, which keeps the claim `ending`
    /// and has it killed again; settling twice is harmless.
    pub fn settle_gone(&self, pid: u32, started: &str) -> bool {
        let until = std::time::Instant::now() + Duration::from_secs(3);
        while pid_runs(pid) && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(25));
        }
        let gone = !pid_runs(pid);
        if gone {
            let _ = self.call("hostclaim.settle", &json!({}));
            let _ = self.proc_gone(pid, started);
        }
        gone
    }

    /// Sends the end report of `run` again, after [`Finished::ReportLost`]: the lock is already released, so only the report
    /// goes (a report on a claim the core has ended is stored and changes nothing). The caller retries on its slow tick until
    /// it gets [`Finished::Reported`]; a begin of the conversation never ends the claim for it. A room end is the stop, then the settle.
    ///
    /// A stub that is gone while its group is not (on macOS nothing kills the engine with its stub) has that group killed first
    /// ([`reap_orphan`]): the claim may end only once the group is gone, else a second writer could claim while the engine
    /// still writes. A group still there after the kill makes the report name no process, so the core keeps the claim.
    pub fn retry_end(&self, run: &Running, end: End) -> Finished {
        // An abandon kills and waits for the group itself.
        let reaped = end == End::Abandoned || reap_orphan(run.pid, &run.started);
        self.send_end(run, end, reaped)
    }

    /// [`Self::retry_end`] once the stub's group is known gone (`reaped`) or not.
    fn send_end(&self, run: &Running, end: End, reaped: bool) -> Finished {
        let pid = reaped.then_some(run.pid);
        let sent = match end {
            End::Done => self.report(run.claim, "done", pid, &json!({})),
            End::OutOfUsage => self.report(run.claim, "exit", pid, &json!({"out_of_usage": true})),
            End::Killed | End::Died | End::Left => self.report(run.claim, "exit", pid, &json!({})),
            // A room turn's end is the stop, as in `finish`, also when the process is already gone (a stub that died, an end sent
            // again): a claim only reported on stays `running` with a dead pid and holds the conversation. A stop is answered for a
            // claim that has ended too, so a repeat is harmless.
            End::Room => {
                return match self.stop_room_turn(run) {
                    Ok(()) => Finished::RoomEnded { gone: reaped && self.settle_gone(run.pid, &run.started) },
                    Err(why) => Finished::ReportLost(why),
                };
            }
            End::Abandoned => {
                return match self.stop_abandoned(run.claim) {
                    Ok(()) => {
                        // The process is gone already (the kill went first): the claim, now `ending`, is settled.
                        self.settle_gone(run.pid, &run.started);
                        Finished::Reported
                    }
                    Err(why) => Finished::ReportLost(why),
                };
            }
        };
        match sent {
            Ok(()) => {
                strays::forget_turn(run.turn);
                Finished::Reported
            }
            Err(why) => Finished::ReportLost(why),
        }
    }

    /// Gives a begun turn up before it ran (the item was cancelled between `begin` and the prompt, or a begin was left
    /// unresolved): the claim is stopped (which cancels the turn), the process group killed and waited for, and the claim settled.
    /// The lock goes with the process and is never handed back while it lives: a lock given back before the claim ended would let an
    /// owner run on the lock alone write next to the engine. The kill does not wait for the core, so with the core down the process
    /// is gone and the claim still `running`: [`Finished::ReportLost`], and the caller's slow tick sends [`End::Abandoned`] again.
    /// A process that outlives the wait still holds the lock, and the stopped claim leaves the kill to the core.
    pub fn abandon(&self, run: &Running, stub: &dyn WarmStub) -> Finished {
        #[cfg(test)]
        gglog(&format!("abandon leader {}", run.pid));
        // Stop first, as a room end does: `end_gone` settles only an `ending` claim (the stop also cancels the turn, not requeued).
        let stopped = self.stop_abandoned(run.claim);
        stub.kill_group();
        self.settle_gone(run.pid, &run.started);
        match stopped {
            Ok(()) => Finished::Reported,
            Err(why) => Finished::ReportLost(why),
        }
    }

    /// A process that outlived the kill its session was replaced with (`Rel::Replaced { stop: true }`): the claim is stopped,
    /// which cancels the turn, and the kill is left to the core. No release, and no report naming the process: the lock stays
    /// with it until it is gone.
    pub fn leave_to_core(&self, run: &Running) -> Finished {
        #[cfg(test)]
        gglog(&format!("leave_to_core leader {}", run.pid));
        strays::forget_turn(run.turn);
        match self.stop_abandoned(run.claim) {
            Ok(()) => Finished::Reported,
            Err(why) => Finished::ReportLost(why),
        }
    }

    /// The stop that ends a room turn at the core (its turn recorded `done`, not cancelled and not requeued: the turn finished; the
    /// process killed by the caller).
    fn stop_room_turn(&self, run: &Running) -> Result<(), String> {
        strays::forget_turn(run.turn);
        self.data("hostclaim.stop", &json!({"claimId": run.claim, "reason": "room-turn-end", "outcome": "done"}))
            .map(drop)
    }

    fn stop_abandoned(&self, claim: i64) -> Result<(), String> {
        self.data("hostclaim.stop", &json!({"claimId": claim, "reason": "abandoned"})).map(drop)
    }

    /// Whether a claim on `conversation` other than `except` has an id above `after`: someone else (a `--direct` run, a terminal, a
    /// take-over) held it since a warm process last ran a turn under claim `after`, so what that process loaded may be stale (step 7:
    /// the next turn reloads on any lane, a lock-only run leaves no transcript line for the thread's sync to see). The core's own
    /// `claim.list`, asked for this conversation's claims above `after`. Doubt reads `true`, for a reload is cheap: the core cannot
    /// be asked. Not seen: a run with no claim in the core (on the lock alone: an owner terminal after `OwnerNoAnswer`, a `--direct`
    /// run while the core was unreachable) and one with no lock at all (a raw `claude --resume`).
    pub fn claim_since(&self, conversation: &str, after: i64, except: i64) -> bool {
        let Ok(v) = self.data("claim.list", &json!({"conversation": conversation, "after": after})) else {
            return true;
        };
        ["live", "recent"].iter().flat_map(|k| v[k].as_array().into_iter().flatten()).any(|c| {
            c["conversation"] == conversation && c["claimId"].as_i64().is_some_and(|id| id > after && id != except)
        })
    }

    /// The slow tick, or the kick when the core reports an external claim ended: parked turns of the conversation go back to
    /// queued once nothing holds it. No lock probe (the retried `take` is the probe), so `lockFree` is always true. The turns
    /// woken; a second call finds none.
    pub fn unpark(&self, conversation: &str, terminal_live: bool) -> Result<Vec<i64>, String> {
        let v = self.data(
            "hostclaim.unpark",
            &json!({"conversation": conversation, "lockFree": true, "terminalLive": terminal_live}),
        )?;
        Ok(v["turns"].as_array().into_iter().flatten().filter_map(Value::as_i64).collect())
    }

    /// First thing at host start: ends every claim and marks every process of another host instance (design 1.3, "Host
    /// restart"). A claim never redeemed ends at once; one with a process stays the writer until the process is gone.
    pub fn adopt(&self) -> Result<Adopted, String> {
        let v = self.data("hostclaim.adopt", &json!({"instance": self.instance}))?;
        let ids = |k: &str, field: &str| -> Vec<i64> {
            v[k].as_array()
                .into_iter()
                .flatten()
                .filter_map(|e| if field.is_empty() { e.as_i64() } else { e[field].as_i64() })
                .collect()
        };
        Ok(Adopted { ended: ids("ended", ""), kill: ids("kill", "claimId") })
    }

    /// Registers a warm process, or one more session it has loaded, before `session/load` (`warm_procs`: one row per process
    /// and session; call it for the main session and again for each thread or fork the process loads). `revoke_seen` is read
    /// before the process starts.
    pub fn register_proc(
        &self,
        pid: u32,
        started: &str,
        person: &str,
        agent: &str,
        conversation: Option<&str>,
        revoke_seen: Option<i64>,
    ) -> Result<(), String> {
        let mut ask =
            json!({"pid": pid, "started": started, "instance": self.instance, "person": person, "agent": agent});
        if let Some(c) = conversation {
            ask["conversation"] = json!(c);
        }
        if let Some(e) = revoke_seen {
            ask["revokeSeen"] = json!(e);
        }
        let v = self.data("hostclaim.proc", &ask)?;
        match v["refused"].as_str() {
            Some(kind) => Err(format!("{kind}: {}", v["why"].as_str().unwrap_or_default())),
            None => Ok(()),
        }
    }

    /// Forgets a warm process once it is gone (every session it had loaded).
    pub fn proc_gone(&self, pid: u32, started: &str) -> Result<bool, String> {
        Ok(self.data("hostclaim.procGone", &json!({"pid": pid, "started": started}))?["gone"] == true)
    }

    /// Forgets one session of a live warm process (`session/forget`, or a fork's old id): the process stays known with the
    /// others. [`CoreWriter::register_proc`] adds one.
    pub fn proc_forget(&self, pid: u32, started: &str, conversation: &str) -> Result<bool, String> {
        let ask = json!({"pid": pid, "started": started, "conversation": conversation});
        Ok(self.data("hostclaim.procGone", &ask)?["gone"] == true)
    }
}

/// Whether the process a claim names is gone: not there, or another process under the same pid.
fn stub_gone(claim: &Value) -> bool {
    let Some(pid) = claim["pid"].as_u64().and_then(|p| u32::try_from(p).ok()) else { return false };
    !pid_runs(pid) || claim["started"].as_str().is_some_and(|s| proc_start(pid).is_some_and(|now| now != s))
}

/// A refusal of `hostclaim.enqueue` (no turn exists yet).
fn refusal(turn: Option<i64>, v: &Value) -> Begin {
    let said = v["why"].as_str().unwrap_or_default().to_owned();
    let why = match v["refused"].as_str() {
        Some("revoked") => Dropped::Revoked,
        Some("budget") => Dropped::Budget,
        Some("stopped") => Dropped::Stopped,
        Some("notWaiting") => Dropped::NotWaiting,
        _ => Dropped::Refused,
    };
    Begin::Dropped { turn, why, said }
}

/// TEMPORARY diagnostics.
#[cfg(test)]
pub(crate) fn gglog(line: &str) {
    use std::io::Write;
    let name = std::thread::current().name().unwrap_or_default().to_owned();
    let line = format!("GGDIAG [{} {name}] {line}\n", std::process::id());
    eprint!("{line}");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open("/tmp/gg.log") {
        let _ = f.write_all(line.as_bytes());
    }
}

/// How long [`reap_orphan`] waits after each signal for the group to go.
const ORPHAN_GRACE: Duration = Duration::from_secs(2);

/// The group of a stub that died alone (its engine runs on in it: macOS has no parent-death signal), killed: SIGTERM, then
/// SIGKILL after [`ORPHAN_GRACE`]. Each signal goes only while `orphan_group` still names the group (the stub gone, its
/// start from this boot, the group id held), never to a bare pid that may have been reused. True when nothing of the group
/// is left (or there was none: a live stub, or a group already empty); false when it outlived both signals.
pub(crate) fn reap_orphan(pid: u32, started: &str) -> bool {
    use kith_kernel::procstart::{Sig, orphan_group, signal_group};
    for sig in [Sig::Term, Sig::Kill] {
        let Some(group) = orphan_group(pid, started) else { return true };
        tracing::warn!(pid, ?sig, "core writer: the stub is gone and its process group is not; signalling it");
        signal_group(group, sig);
        let until = std::time::Instant::now() + ORPHAN_GRACE;
        while orphan_group(pid, started).is_some() && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    orphan_group(pid, started).is_none()
}

/// Up to three releases (a repeated one is `not-held`, which is fine). False: the lock is still ours.
fn give_lock_back(stub: &dyn WarmStub, key: &str, claim: i64) -> bool {
    (0..RELEASE_TRIES).any(|_| matches!(stub.release(key, claim), Ok(Release::Released | Release::NotHeld)))
}

fn owner_or(person: &str) -> &str {
    if person.is_empty() { "owner" } else { person }
}

// Unix-only until W22b/W23: the fixture is a scripted core on a Unix socket (std::os::unix, libc); Windows core pipes are W5b, guests W23.
#[cfg(test)]
#[cfg(unix)]
#[path = "core_writer_tests.rs"]
pub(crate) mod tests;
