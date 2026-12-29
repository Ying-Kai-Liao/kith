//! The group routines' step, once a second on the host's runner (`detached::runner`), whoever owns the person schedules:
//! fire what is due, send what is queued, give up what could not start in time, repair what lost its turn, and tell the
//! owner what did not go well. Each move of a run is one of the store's compare-and-sets (`store/room_routines.rs`), so this
//! step racing an actor, a Stop or itself after a restart never moves a run twice.

use super::{NOBODY, Start, holder, live_room, registered, role_name};
use crate::agent::bot::Cmd;
use crate::chat::group::{self, GroupTurn, OwnTurns, membership_lock};
use crate::chat::room_author::OWNER;
use crate::chat::room_turn::{Level, RoomBasis};
use crate::deliver::{self, Dest, Post};
use crate::hub::Hub;
use crate::remote::push::AlertKind;
use crate::store::{BotConfig, EntryKind, Lane, RoomRoutineRow, RoomRunRow};
use anyhow::{Context as _, Result};
use kith_kernel::schedule::{CATCH_UP_MS, Trigger};
use serde_json::json;
use std::collections::BTreeSet;
use std::sync::Mutex;
use std::time::Duration;

/// How long after it was queued a run may still start; then it is skipped. Not counted from its slot, which may be up to
/// `CATCH_UP_MS` older (the computer was off).
pub const START_MS: i64 = 10 * 60 * 1000;
/// The least time between two sends of one run (a refused start is composed again after it).
const RETRY_MS: u64 = 15_000;

/// The runs sent to an actor whose turn has not answered yet (or did within [`RETRY_MS`]): not sent again meanwhile.
static SENT: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn sent() -> std::sync::MutexGuard<'static, BTreeSet<String>> {
    SENT.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// One second of group routines. Blocking (it may post through `deliver`), from the runner's blocking thread.
pub fn tick(hub: &Hub, now: i64) {
    if let Err(error) = step(hub, now) {
        tracing::warn!(error = format!("{error:#}"), "group routines will retry");
    }
}

/// Each routine and run on its own: one that fails is retried next second and holds up none of the others.
fn step(hub: &Hub, now: i64) -> Result<()> {
    let each = |what: &str, id: &str, done: Result<()>| {
        if let Err(error) = done {
            tracing::warn!(what, id, error = format!("{error:#}"), "a group routine step will retry");
        }
    };
    for r in hub.store.rr_list(None)? {
        if !r.paused && r.next_at.is_some_and(|at| at <= now) {
            each("fire", &r.id, fire(hub, &r, now));
        }
    }
    for run in hub.store.rr_in_state("queued")? {
        each("send", &run.id, send(hub, &run, now));
    }
    for run in hub.store.rr_in_state("running")? {
        each("repair", &run.id, repair(hub, &run, now));
    }
    tell(hub)
}

/// The routine's trigger, as stored.
pub fn trigger_of(r: &RoomRoutineRow) -> Result<Trigger> {
    serde_json::from_str(&r.trigger).context("the routine's schedule can't be read")
}

/// Its slot is due: one run (queued, or skipped at once) and the next fire, in one write. A routine whose room is gone (an
/// older host deleted it without knowing these rows) goes: one owner per routine, checked at fire.
pub(super) fn fire(hub: &Hub, r: &RoomRoutineRow, now: i64) -> Result<()> {
    let Some(room) = live_room(&hub.store, &r.room) else {
        hub.store.rr_remove(&r.id)?;
        return Ok(());
    };
    let Some(slot) = r.next_at else { return Ok(()) };
    let next = trigger_of(r).ok().and_then(|t| t.next_after(now));
    let (state, detail, owed, told_empty) = if now - slot > CATCH_UP_MS {
        ("skipped", Some("The computer was off when it was due.".to_owned()), false, r.told_empty)
    } else if hub.store.rr_has_live(&r.id)? {
        ("skipped", Some("The last run had not finished.".to_owned()), true, r.told_empty)
    } else if holder(&hub.store, &room, &r.role).is_none() {
        // Told once until a slot finds a holder again.
        let why = format!("Nobody holds the role {}.", role_name(&hub.store, &r.room, &r.role));
        ("skipped", Some(why), !r.told_empty, true)
    } else {
        ("queued", None, false, false)
    };
    hub.store.rr_fire(&r.id, slot, next, state, detail.as_deref(), owed, told_empty)?;
    Ok(())
}

/// A queued run: skipped once its time to start is over or its role has no holder; else composed for the holder now and
/// sent, unless a send of it is still out.
pub(super) fn send(hub: &Hub, run: &RoomRunRow, now: i64) -> Result<()> {
    if sent().contains(&run.id) {
        return Ok(());
    }
    let Some(r) = hub.store.rr_get(&run.routine)? else { return Ok(()) };
    let Some(room) = live_room(&hub.store, &r.room) else {
        // Its room is gone (an older host deleted it without knowing these rows): the routine goes with it.
        hub.store.rr_remove(&r.id)?;
        return Ok(());
    };
    if now - run.at > START_MS {
        let why = "It could not start in time: the room or the agent was not ready.";
        hub.store.rr_settle(&run.id, &["queued"], "skipped", None, Some(why), true)?;
        return Ok(());
    }
    let Some(agent) = holder(&hub.store, &room, &r.role) else {
        let why = format!("Nobody holds the role {}.", role_name(&hub.store, &r.room, &r.role));
        hub.store.rr_settle(&run.id, &["queued"], "skipped", None, Some(&why), true)?;
        return Ok(());
    };
    let Ok(rt) = tokio::runtime::Handle::try_current() else { return Ok(()) };
    let (turn, answer) = compose(hub, &room, &agent, &r, run)?;
    sent().insert(run.id.clone());
    if let Err(error) = hub.send_cmd(&agent.id, Cmd::Group(turn)) {
        sent().remove(&run.id);
        return Err(error);
    }
    // The turn is skipped once nobody holds its reply, so this does until it answers or its time to start is over.
    let id = run.id.clone();
    rt.spawn(async move {
        let hold = Duration::from_millis(u64::try_from(START_MS).unwrap_or(0));
        let (_, ()) =
            tokio::join!(tokio::time::timeout(hold, answer), tokio::time::sleep(Duration::from_millis(RETRY_MS)));
        sent().remove(&id);
    });
    Ok(())
}

/// The turn of `run` for `agent`, from the room as it is now (under the membership lock, as `run_held` composes): the room's
/// main lane, no conversation, the basis it was written for. The author is `*` with people seated, else the owner.
pub(super) fn compose(
    hub: &Hub,
    room: &BotConfig,
    agent: &BotConfig,
    r: &RoomRoutineRow,
    run: &RoomRunRow,
) -> Result<(GroupTurn, tokio::sync::oneshot::Receiver<Result<Option<group::GroupReply>>>)> {
    let _members = membership_lock();
    let (basis, stays) = (RoomBasis::read_held(&hub.store, &room.id), hub.store.room_stays(&room.id));
    let members = group::members(hub, room);
    let me = members.iter().find(|m| m.id == agent.id).context("the agent isn't in this room any more")?;
    let lane = Lane::main(&room.id);
    let base = group::member_prompt(hub, room, &members, me, &lane, &basis, &stays)?;
    let prompt = format!(
        "{base}\n\nThis turn is the room's scheduled routine \"{}\", yours as its {}. The task:\n{}\n\nDo it now. Your \
         final reply is the one message the room sees. Reply exactly \"(pass)\" only when the task leaves nothing to say.",
        r.name,
        role_name(&hub.store, &room.id, &r.role),
        r.task
    );
    let author = if basis.level() == Level::Room { NOBODY } else { OWNER };
    let (reply, answer) = tokio::sync::oneshot::channel();
    let epoch = hub.store.lane_epoch(&lane);
    let start = Start::new(&run.id, &r.id, &r.name, run.at, basis.people.clone());
    let turn = GroupTurn {
        lane,
        prompt,
        epoch,
        conversation: None,
        basis: Some(basis),
        author: author.to_owned(),
        reply,
        routine: Some(Box::new(start)),
    };
    Ok((turn, answer))
}

/// A running run. Held by a turn of this process: stopped once it runs past its time limit (failed; only this run's turn is
/// cancelled, never another turn of the room queued behind it). Not held (a cut, a stop,
/// a restart): done when its answer was posted, else interrupted. Never run again.
pub(super) fn repair(hub: &Hub, run: &RoomRunRow, now: i64) -> Result<()> {
    let Some(r) = hub.store.rr_get(&run.routine)? else { return Ok(()) };
    if registered(&run.id) {
        if now - run.at > r.timeout_s.saturating_mul(1000) {
            let why = "It ran past its time limit and was stopped.";
            if hub.store.rr_settle(&run.id, &["running"], "failed", None, Some(why), true)?
                && let Some(agent) = &run.agent
            {
                let _ =
                    hub.send_cmd(agent, Cmd::CancelGroup { chat: r.room.clone(), only: Some(OwnTurns::run(&run.id)) });
            }
        }
        return Ok(());
    }
    // Asked again after the read: a turn that settled and let go meanwhile has already moved the row.
    if let Some(entry) = hub.store.rr_entry_of(&r.room, &run.id) {
        hub.store.rr_settle(&run.id, &["running"], "done", Some(&entry), None, false)?;
    } else {
        let why = "It was cut off before it finished.";
        hub.store.rr_settle(&run.id, &["running"], "interrupted", None, Some(why), true)?;
    }
    Ok(())
}

/// Tells the owner, once each, of the runs that failed, were skipped or were cut off: a line in the room only he sees.
pub(super) fn tell(hub: &Hub) -> Result<()> {
    for run in hub.store.rr_owed()? {
        let Some(r) = hub.store.rr_get(&run.routine)? else {
            hub.store.rr_told(&run.id)?;
            continue;
        };
        let what = match run.state.as_str() {
            "failed" => "failed",
            "interrupted" => "was cut off",
            _ => "did not run",
        };
        let detail = run.detail.as_deref().unwrap_or_default();
        let text = format!("Routine \"{}\" {what}. {detail}", r.name).trim_end().to_owned();
        let dest = Dest::Room { room: r.room.clone(), agent: run.agent.clone() };
        let id = format!("room-routine-{}", run.id);
        let posted = deliver::deliver(hub, &dest, &id, |chat| {
            Ok(Some(Post {
                lane: Lane::main(&chat.id),
                kind: EntryKind::Notice,
                data: json!({"text": text, "style": "error",
                             "routineRun": {"id": r.id, "name": r.name, "run": run.id, "state": run.state}}),
                alert: AlertKind::Failed,
            }))
        });
        match posted {
            Ok(_) => hub.store.rr_told(&run.id)?,
            Err(error) => tracing::warn!(run = run.id, error = format!("{error:#}"), "a routine's line will retry"),
        }
    }
    Ok(())
}
