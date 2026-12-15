//! The host's routines after the core takes the schedules (M4-5b; `kith kernel cutover step schedules`).
//!
//! Until that step the host runs routines from serve.db and nothing here changes anything: [`Gate::Own`]. The step
//! imports every routine into its agent's jobs.json (job id = routine id, or `<id>-<n>` for the n-th of several
//! triggers) and the core fires them: [`Gate::Core`]. Then, and only then:
//!
//! - the host's own scheduler fires nothing; when the wall-clock minute changes it calls `schedule.tick` and the core does the firing (one tick
//!   at a time, a slow one is skipped not queued, a failed one is warned about once and retried at the next second). The cadence
//!   only sets how late a fire is: the core reads its own clock, and one fire per slot and the catch-up window keep a slot from being lost or doubled;
//! - `POST /hooks/routines/:id` (and the relay's delivery, which reaches the same `receive`) goes to `schedule.fire` for the
//!   job the import made from that routine, as the Host principal. The core checks the key and the signature with its
//!   own copy of the key; the host logs and returns no secret;
//! - the app's and the agent's "run now" goes to `schedule.runNow`;
//! - creating, editing, pausing and deleting a routine is refused: jobs.json is the store now and a host edit would
//!   silently diverge from it (change it with `kith schedule`);
//! - a routine the import refused (a host-native bot whose config `hqAgent` is unset or empty; the import has no fallback agent) has no job: its hook answers
//!   `unauthorized` (told apart from nothing else, as an unknown routine is) and it never fires;
//! - runs the host started before the step (rows in serve.db) still finish and publish; serve.db's routines stay as
//!   they were (a rollback writes them back) and are never read as live.
//!
//! **The gate.** The host asks `cutover.mayServe {module: "schedules"}` at start and on every runner tick.
//!
//! - `ok: true`: the core owns them ([`Gate::Core`]).
//! - `ok: false` with no warning: clearly not switched ([`Gate::Own`]); the host keeps its own runner.
//! - anything else (a warning, a refusal, no daemon, a connection that broke): the host cannot tell. If the switch file for
//!   schedules exists (stepping, rolling back, a marker that does not match, or a core that is down after the step) it
//!   might be the core's turn, so it fires nothing, tells nobody anything and logs ([`Gate::Held`]: an INFO line at once, a WARN once it
//!   has lasted a minute, since the core's daemon comes up beside the host and the host's first seconds ask before it answers); a delivery waiting
//!   in the cloud queue is answered "try again". If there is no switch file the module was never switched, and an
//!   unreachable core is just how a Mac without a daemon (or before it is up) looks: [`Gate::Own`].

use super::{Detached, LockExt, Value, json};
use crate::core_front::Answer;
use std::sync::atomic::Ordering;

/// The module's name in the cutover framework.
const MODULE: &str = "schedules";
const MINUTE_MS: i64 = 60_000;

/// How long the gate may stay unreadable (with a switch file) before it is a warning: the core's daemon starts beside
/// the host, and the host's first seconds ask before it answers.
const HELD_GRACE: std::time::Duration = std::time::Duration::from_secs(60);

/// What the log is told about the gate being unreadable.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Note {
    /// It just became unreadable.
    Waiting,
    /// It is still unreadable after [`HELD_GRACE`] (told once per stretch).
    StillHeld(std::time::Duration),
    /// It could be read again after this long.
    Answered(std::time::Duration),
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Gate {
    /// Not switched: the host's own runner (today's behaviour).
    #[default]
    Own,
    /// Switched: the core fires, the host forwards.
    Core,
    /// Cannot tell, and the switch file exists: nothing fires from the host and nothing is forwarded.
    Held(String),
}

/// The host's way to the core, so a test can stand in for it.
pub trait Link: Send + Sync {
    fn gate(&self) -> Gate;
    /// An owner call (`schedule.tick`, `schedule.runNow`); never sent twice.
    fn owner(&self, method: &str, params: &Value) -> Answer;
    /// A Host-principal call (`schedule.fire`); never sent twice.
    fn host(&self, method: &str, params: &Value) -> Answer;
}

/// The real thing: the daemon beside this host.
pub struct CoreLink;

impl Link for CoreLink {
    fn gate(&self) -> Gate {
        let folders = crate::core_front::process_folders();
        let said = crate::core_front::call_owner(&folders, "cutover.mayServe", &json!({"module": MODULE}), true);
        decide(&said, crate::core_front::switch_file_exists(&folders, MODULE))
    }

    fn owner(&self, method: &str, params: &Value) -> Answer {
        crate::core_front::call_owner(&crate::core_front::process_folders(), method, params, false)
    }

    fn host(&self, method: &str, params: &Value) -> Answer {
        crate::core_front::call_host(&crate::core_front::process_folders(), method, params)
    }
}

/// The rule in the module doc.
pub fn decide(said: &Answer, switch_file: bool) -> Gate {
    let unclear = |why: String| if switch_file { Gate::Held(why) } else { Gate::Own };
    match said {
        Answer::Done(v) => match (v.get("ok").and_then(Value::as_bool), v.get("warning").and_then(Value::as_str)) {
            (Some(true), _) => Gate::Core,
            (Some(false), None) => Gate::Own,
            (Some(false), Some(warning)) => unclear(warning.to_owned()),
            (None, _) => unclear("the core's gate answered in a shape the host does not know".into()),
        },
        Answer::Refused(why) => unclear(format!("the core refused the gate question: {why}")),
        Answer::Down { why, .. } => unclear(format!("the core cannot be asked: {why}")),
    }
}

impl Detached {
    pub fn gate(&self) -> Gate {
        self.gate.locked().clone()
    }

    /// Ask the core and remember the answer; a change is logged once. A gate the host cannot read is normal for the
    /// seconds after a start (the core's daemon comes up beside the host), so it is an INFO line, and a WARN only
    /// once it has lasted [`HELD_GRACE`].
    pub fn refresh_gate(&self) -> Gate {
        let link = self.link.locked().clone();
        let now = link.gate();
        let changed = {
            let mut held = self.gate.locked();
            let changed = *held != now;
            if changed {
                held.clone_from(&now);
            }
            changed
        };
        match (self.note_gate(&now, std::time::Instant::now()), &now) {
            (Some(Note::Waiting), Gate::Held(why)) => tracing::info!(
                why,
                "routines: waiting for the core to say who owns the schedules; the host fires nothing until it does"
            ),
            (Some(Note::StillHeld(waited)), Gate::Held(why)) => tracing::warn!(
                why,
                waited_s = waited.as_secs(),
                "routines: cannot tell whether the core owns the schedules; the host fires nothing"
            ),
            (Some(Note::Answered(waited)), _) => {
                tracing::info!(waited_ms = waited.as_millis(), "routines: the core answered the schedule question");
            }
            _ => {}
        }
        if changed {
            match &now {
                Gate::Own => tracing::info!("routines: the host runs its own routines"),
                Gate::Core => tracing::info!("routines: the core runs the schedules; the host forwards"),
                Gate::Held(_) => {}
            }
        }
        now
    }

    /// What an answer of the gate adds to the log, given when the unreadable stretch began.
    pub(super) fn note_gate(&self, now: &Gate, at: std::time::Instant) -> Option<Note> {
        let mut since = self.held_since.locked();
        match (now, since.as_mut()) {
            (Gate::Held(_), None) => {
                *since = Some((at, false));
                Some(Note::Waiting)
            }
            (Gate::Held(_), Some((began, warned))) => {
                let waited = at.saturating_duration_since(*began);
                if *warned || waited < HELD_GRACE {
                    return None;
                }
                *warned = true;
                Some(Note::StillHeld(waited))
            }
            (_, Some((began, _))) => {
                let waited = at.saturating_duration_since(*began);
                *since = None;
                Some(Note::Answered(waited))
            }
            (_, None) => None,
        }
    }

    /// Use another way to the core (a test's).
    #[cfg(test)]
    pub fn use_link(&self, link: std::sync::Arc<dyn Link>) {
        *self.link.locked() = link;
    }

    /// The minute to tick the core for, when a tick is due now; `Some` claims it (one at a time). Due when the wall-clock
    /// minute differs from the last minute a tick succeeded in (so also once at start), however late the previous tick
    /// ran: a fixed spacing drifted and skipped a minute about hourly. The caller must hand the minute to
    /// [`Self::forward_tick`], which releases the claim.
    pub(super) fn core_tick_due(&self, now: i64) -> Option<i64> {
        if self.core_ticking.swap(true, Ordering::AcqRel) {
            return None;
        }
        let minute = now.div_euclid(MINUTE_MS);
        // `!=` and not `<`: a clock that went back (sleep, NTP) ticks again instead of waiting for the old minute.
        if *self.last_core_tick.locked() == Some(minute) {
            self.core_ticking.store(false, Ordering::Release);
            return None;
        }
        Some(minute)
    }

    /// One `schedule.tick` for the claimed `minute`. Blocking; the runner calls it off the async threads. Only an
    /// answered tick marks its minute done; a busy or failed one is claimed again at the next second. A `Refused` is
    /// always retried: the refusals `schedule.tick` gives clear on their own (a job that changed hands mid-fire, which
    /// the next tick settles) or are for the owner to fix (a machine id file that is not one), and the retry is one
    /// cheap socket call a second, so treating one as done for the minute would only hide it. The core's own rules, not
    /// this cadence, keep a slot from being lost or fired twice: one fire per slot (its `sched_fires` row), and the
    /// catch-up window after a late tick. The cadence only changes how late a fire is.
    ///
    /// Answers whether the owner is to be told now: the first answered tick of a streak in which the agents folder is not
    /// there (see [`Self::unmounted_streak`]).
    pub(super) fn forward_tick(&self, minute: i64) -> Told {
        // Released on a panic too (inside the link, or the blocking task dying), or no tick would ever run again.
        let _claim = Claim(&self.core_ticking);
        let link = self.link.locked().clone();
        match link.owner("schedule.tick", &json!({})) {
            Answer::Done(v) => {
                tracing::debug!(fired = %v, "routines: the core ticked");
                *self.last_core_tick.locked() = Some(minute);
                if let Some((failed, since)) = self.tick_streak.locked().take() {
                    tracing::info!(
                        failed,
                        lasted_s = since.elapsed().as_secs(),
                        "routines: the core answers schedule ticks again"
                    );
                }
                return self.unmounted_streak(&v);
            }
            Answer::Refused(why) => self.tick_failed(&why, "the core refused a schedule tick; retrying"),
            Answer::Down { why, .. } => {
                self.tick_failed(&why, "could not reach the core for a schedule tick; retrying");
            }
        }
        Told::Nothing
    }

    /// The core holds its watermark while the agents folder is not there (a disk that mounts after the daemon starts) and
    /// says `held` when a job has fired before, so slots are being missed that it will catch up once the folder is back.
    /// Logged and told once per streak; the end of the streak is logged.
    fn unmounted_streak(&self, tick: &Value) -> Told {
        let held = tick.get("held").and_then(Value::as_bool) == Some(true);
        // An older core's answer has no `mounted`: it is mounted.
        let mounted = tick.get("mounted").and_then(Value::as_bool) != Some(false);
        let mut was = self.unmounted.locked();
        if held && !*was {
            *was = true;
            tracing::warn!("routines: the agents folder is not mounted; the core holds the schedules until it is");
            return Told::Unmounted;
        }
        if mounted && *was {
            *was = false;
            tracing::info!("routines: the agents folder is mounted; the core catches up the slots it held");
        }
        Told::Nothing
    }

    /// Warn on the first failure of a streak, then only debug: the retry is every second.
    fn tick_failed(&self, why: &str, what: &str) {
        let mut streak = self.tick_streak.locked();
        let (count, _) = streak.get_or_insert((0, std::time::Instant::now()));
        *count += 1;
        if *count == 1 {
            tracing::warn!(why, "routines: {what}");
        } else {
            tracing::debug!(why, failed = *count, "routines: {what}");
        }
    }
}

/// What an answered tick asks of the runner.
#[derive(Debug, PartialEq, Eq)]
pub enum Told {
    Nothing,
    /// The agents folder is not mounted and slots are being held: tell the owner, once.
    Unmounted,
}

/// Clears the core tick claim when dropped.
struct Claim<'a>(&'a std::sync::atomic::AtomicBool);

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}
