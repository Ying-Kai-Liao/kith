//! Group routines (designs/2026-12-23-group-routines, rev 2): a scheduled ordinary room turn. The owner gives a room a task
//! for one of its roles; when it fires, whichever agent holds the role then runs it as one turn in the room, at that turn's
//! rights, and its answer is the turn's own message.
//!
//! Two stores, one rule: the core judges a person's routines (jobs.json and the core's own store); a room's are judged
//! here, by the host, from serve.db (`store/room_routines.rs`), where the room, its agents, roles and people are. Every routine belongs to
//! exactly one room, checked at save ([`api`]) and again at fire and at start ([`clock`], [`Start::begin`]). Nothing of it is
//! ever written to an agent's jobs.json: an older reader runs a job with no person as the owner.
//!
//! A run:
//! 1. fire ([`clock`]): one write adds the slot and moves `next_at`. A slot found more than `CATCH_UP_MS` late is missed; a
//!    previous run still open, or no holder, is skipped (no holder told once).
//! 2. send ([`clock`]): composed from the room as it is now, one `GroupTurn` on the main lane with no conversation, as
//!    `group::run_held` does, to the role's holder. Its author is `*` when people are seated (`KITH_ROOM_AUTHOR=*`: every
//!    seat is someone else's, nobody's limit is charged, the owner pays) and the owner's otherwise.
//! 3. start ([`Start::begin`], on the actor): the run is registered, then `queued -> running` only while the room is live,
//!    the routine not paused, this agent seated and still the role's holder and the room's people the ones it was composed
//!    for; then the room turn's own live check asks every seated person (`agent::bot::room_turn::live_check`). A refusal
//!    leaves the row queued ([`Start::refused`]), composed again later, until its time to start is over (then skipped).
//! 4. end ([`Start::finished`]): the answer carries `routine {id, name, run}` ([`Start::stamp`]) and the row settles. One
//!    repair rule for everything else ([`clock`]): a running row with no registered run is done if its entry exists, else
//!    interrupted. Never run again.
//!
//! What cuts a run: the room deleted (its rows go in `drop_room`'s transaction, its actors with `close_group_places`), the
//! agent removed or deleted (its actor is shut down: the repair settles interrupted), a seated person revoked
//! (`end_room_turns_of` stops the turn: interrupted), the room's Stop (`group::stop`: stopped). Failures, skips and cuts are
//! told to the owner alone, in the room, through `deliver`'s `Dest::Room`.

pub mod api;
pub mod clock;
#[cfg(test)]
mod tests;

use crate::hub::Hub;
use crate::store::{BotConfig, Store};
use crate::team::roles::LEAD;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::Mutex;

/// The `KITH_ROOM_AUTHOR` of a run nobody seated asked for (the kernel's `launch::room::NOBODY`).
pub const NOBODY: &str = "*";

/// The runs a turn of this process is running now. A running row that is not here has no turn left (a cut, a stop, a
/// restart): the repair settles it.
static RUNNING: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn running() -> std::sync::MutexGuard<'static, BTreeSet<String>> {
    RUNNING.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Whether a turn of this process holds run `run`.
pub fn registered(run: &str) -> bool {
    running().contains(run)
}

/// A run's place in [`RUNNING`], for as long as the turn that runs it lives: dropped with the turn, however it ends (an
/// actor shut down drops it too).
pub struct RunGuard(String);

impl RunGuard {
    /// `None` when a turn holds the run already: a second turn sent for it must not start, nor take the first one's place
    /// away when it gives up.
    fn register(run: &str) -> Option<Self> {
        running().insert(run.to_owned()).then(|| Self(run.to_owned()))
    }
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        running().remove(&self.0);
    }
}

/// The group routine run a [`crate::chat::group::GroupTurn`] is.
pub struct Start {
    pub run: String,
    pub routine: String,
    pub name: String,
    /// When it was queued: it starts only within `clock::START_MS` of it.
    pub queued_at: i64,
    /// The room's people the turn was composed for: it starts only in that room.
    pub people: Vec<String>,
    guard: Option<RunGuard>,
}

impl Start {
    pub fn new(run: &str, routine: &str, name: &str, queued_at: i64, people: Vec<String>) -> Self {
        Self { run: run.to_owned(), routine: routine.to_owned(), name: name.to_owned(), queued_at, people, guard: None }
    }

    /// The start's compare-and-set, on the actor of `bot` before its room turn begins. Registered first, so the repair
    /// never takes a run that is starting for one that lost its turn; then, under the membership lock (no member, role or
    /// person change lands between the check and the write), `queued -> running` only while the room is live, the routine
    /// not paused, `bot` seated and the role's holder, the people the ones composed for, and queued no more than
    /// `clock::START_MS` ago (a turn that waited behind others past that does not start: the clock skips it).
    pub fn begin(&mut self, hub: &Hub, bot: &str) -> Result<(), &'static str> {
        let _members = crate::chat::group::membership_lock();
        if crate::store::now_ms() - self.queued_at > clock::START_MS {
            return Err("its time to start is over");
        }
        let guard = RunGuard::register(&self.run).ok_or("another turn is running it")?;
        let row = hub.store.rr_get(&self.routine).ok().flatten().ok_or("the routine is gone")?;
        let room = live_room(&hub.store, &row.room).ok_or("the room is gone")?;
        if holder(&hub.store, &room, &row.role).is_none_or(|h| h.id != bot) {
            return Err("this agent does not hold the role any more");
        }
        if hub.store.room_open_people(&row.room) != self.people {
            return Err("the room's people changed before the run started");
        }
        if !hub.store.rr_start(&self.run, bot).unwrap_or(false) {
            return Err("the run is not waiting to start");
        }
        self.guard = Some(guard);
        Ok(())
    }

    /// The room turn's live check refused after [`Self::begin`]: the row is queued again, to be composed again,
    /// still counted from when it was first queued.
    pub fn refused(&mut self, hub: &Hub) {
        if let Err(error) = hub.store.rr_requeue(&self.run, self.queued_at) {
            tracing::warn!(run = self.run, error = format!("{error:#}"), "couldn't put a routine run back");
        }
        self.guard = None;
    }

    /// What the turn's answer carries, so the room and the repair know it.
    pub fn stamp(&self) -> Value {
        json!({"id": self.routine, "name": self.name, "run": self.run})
    }

    /// The turn ended. Stopped (a cut, a Stop, a restart of the agent): the repair settles it from what was posted.
    /// `failed` (why): failed, and the owner is told. Otherwise done, with its answer's entry (none for a pass); the turn
    /// counts an answer it posted as done even when the agent stopped short of `end_turn`.
    pub fn finished(&self, hub: &Hub, stopped: bool, failed: Option<&str>, entry: Option<&str>) {
        if stopped || self.guard.is_none() {
            return;
        }
        let settled = if let Some(why) = failed {
            hub.store.rr_settle(&self.run, &["running"], "failed", None, Some(why), true)
        } else {
            hub.store.rr_settle(&self.run, &["running"], "done", entry, None, false)
        };
        if let Err(error) = settled {
            tracing::warn!(run = self.run, error = format!("{error:#}"), "couldn't settle a routine run");
        }
    }
}

/// `room` when it is a room that is not deleted.
pub fn live_room(store: &Store, room: &str) -> Option<BotConfig> {
    store.bot(room).ok().flatten().filter(|r| !r.deleted && r.config.is_group()).map(|r| r.config)
}

/// The agent that holds `role` of `room` now: a live member of the room that runs a Kith agent. The reserved role `lead` is
/// the room's lead (`config.lead`, by agent name); the others are `room_roles` rows.
pub fn holder(store: &Store, room: &BotConfig, role: &str) -> Option<BotConfig> {
    let id = if role == LEAD {
        crate::team::scope::member_bot(store, room, room.lead.as_deref()?)?.id
    } else {
        store.room_roles(&room.id).into_iter().find(|r| r.id == role)?.holder
    };
    if !room.members.contains(&id) {
        return None;
    }
    store.bot(&id).ok().flatten().filter(|b| !b.deleted && b.config.is_hq() && !b.config.is_group()).map(|b| b.config)
}

/// How the owner spells `role` in `room`, else its id.
pub fn role_name(store: &Store, room: &str, role: &str) -> String {
    if role == LEAD {
        return "Lead".into();
    }
    store.room_roles(room).into_iter().find(|r| r.id == role).map_or_else(|| role.to_owned(), |r| r.name)
}
