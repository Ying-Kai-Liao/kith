//! A person's scheduled run that did not work, told to them once in their own chat (`deliver`), in one plain sentence.
//!
//! What to tell comes from the CORE's final state of the turn (`hostclaim.scheduleEnded`), not from the run's waiter, so
//! a host restart between the run's end and the notice loses none. The core lists nothing the owner ended (a revoke, a
//! share switched off, a paused or removed job) and nothing of the owner's own. A turn of a share that has ended is not
//! told (`deliver`); one whose share can't be told waits. The entry's id is the turn's, so it is
//! never posted twice; a restart between the entry and its push loses that push.

use crate::LockExt;
use crate::deliver::{self, Dest, Post};
use crate::hub::Hub;
use crate::remote::push::AlertKind;
use crate::store::{EntryKind, Lane};
use crate::terminal::core_writer::CoreWriter;
use serde_json::{Value, json};
use std::sync::Mutex;

/// When this code first looked, so the failures from before it are not all brought up at once.
const SINCE: &str = "schedule_failed.since";
/// And never further back than this, so what is read stays small.
const WINDOW_MS: i64 = 7 * 24 * 3600 * 1000;
pub(super) const EVERY_MS: i64 = 30_000;

/// The oldest end of a turn still worth telling about.
pub(super) fn since(hub: &Hub, now: i64) -> i64 {
    let first = hub.store.kv_get(SINCE).and_then(|v| v.parse().ok()).unwrap_or_else(|| {
        if let Err(error) = hub.store.kv_set(SINCE, &now.to_string()) {
            tracing::warn!(%error, "routines: couldn't note when failed runs are read from");
        }
        now
    });
    first.max(now - WINDOW_MS)
}

/// Whether to read now: the first pull after a start, then at most every [`EVERY_MS`]. The read scans every turn the
/// core has kept, and the runner pulls every two seconds.
pub(super) fn due(last: &mut Option<i64>, now: i64) -> bool {
    // A clock that went back reads again rather than waiting for it to catch up.
    let due = last.is_none_or(|at| now < at || now - at >= EVERY_MS);
    if due {
        *last = Some(now);
    }
    due
}

/// Reads what ended and tells it, when [`due`]. Blocking.
pub(super) fn pull(hub: &Hub, core: &CoreWriter, last: &Mutex<Option<i64>>) {
    let now = crate::store::now_ms();
    if !due(&mut last.locked(), now) {
        return;
    }
    let asked = json!({"since": since(hub, now)});
    match core.data("hostclaim.scheduleEnded", &asked) {
        Ok(v) => tell(hub, v["turns"].as_array().map_or(&[], Vec::as_slice)),
        Err(why) => tracing::debug!(why, "routines: the core's ended runs can't be read"),
    }
}

pub(super) fn tell(hub: &Hub, turns: &[Value]) {
    for t in turns {
        let (Some(turn), Some(agent), Some(person)) = (t["turn"].as_i64(), t["agent"].as_str(), t["person"].as_str())
        else {
            continue;
        };
        // Dealt with, told or dropped: a share made again later is not told of an old run.
        let done = format!("schedule_failed.turn.{turn}");
        if hub.store.kv_get(&done).is_some() {
            continue;
        }
        let name = t["job"]
            .as_str()
            .map_or_else(|| "A scheduled task".to_owned(), |id| crate::rich_card::job_name_for(Some(person), id));
        let text = match (t["state"].as_str(), t["interrupted"] == true) {
            (_, true) => format!("{name} was interrupted and didn't finish."),
            (Some("failed"), _) => format!("{name} ran into a problem and didn't finish."),
            _ => format!("{name} didn't run this time."),
        };
        // `null` is a job with no share; no `share` at all is one the core couldn't tell, which is not the same.
        let share = match t.get("share") {
            Some(Value::Null) => None,
            Some(v) if v.is_i64() => v.as_i64(),
            _ => continue,
        };
        let dest = Dest::Person { agent: agent.to_owned(), person: person.to_owned(), share };
        let sent = deliver::deliver(hub, &dest, &format!("schedule-failed-{turn}"), |chat| {
            Ok(Some(Post {
                lane: Lane::main(&chat.id),
                kind: EntryKind::Notice,
                data: json!({"text": text, "style": "error", "coreTurn": turn}),
                alert: AlertKind::Failed,
            }))
        });
        if let Err(error) = sent.and_then(|_| hub.store.kv_set(&done, "1")) {
            tracing::warn!(turn, error = format!("{error:#}"), "routines: a failed run will be told later");
        }
    }
}
