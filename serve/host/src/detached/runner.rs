//! The runner's loop: once a second it asks the core's gate, lets the group routines and the host's own routines take
//! their step, and, when the core owns the schedules, pulls the turns the core queued and forwards the minute tick
//! (`schedule.tick`).
use super::switch::Gate;
use crate::hub::Hub;
use crate::{LockExt, store::now_ms};
use anyhow::Result;
use std::{sync::Arc, time::Duration};

pub fn start(hub: &Arc<Hub>) {
    let weak = Arc::downgrade(hub);
    let task = tokio::spawn(async move {
        let mut clock = tokio::time::interval(Duration::from_secs(1));
        clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            clock.tick().await;
            let Some(hub) = weak.upgrade() else { break };
            if hub.routines.stopping() {
                break;
            }
            // The gate is a socket call to the core: off the async threads, like every other call to it.
            let work = Arc::clone(&hub);
            let core_tick = match tokio::task::spawn_blocking(move || tick(&work)).await {
                Ok(Ok(due)) => due,
                Ok(Err(error)) => {
                    tracing::error!(error = format!("{error:#}"), "routine scheduler failed");
                    None
                }
                Err(_) => None,
            };
            if let Some(minute) = core_tick {
                // Not awaited: a slow core must not hold up publishing or the gate; `core_tick_due` lets one run at a time.
                let work = Arc::clone(&hub);
                tokio::task::spawn_blocking(move || {
                    if work.routines.detached.forward_tick(minute) == super::switch::Told::Unmounted {
                        crate::cards::tell_owner(
                            &work,
                            "Schedules are waiting for the disk",
                            "The agents folder is not there, so no schedule can run. Once it is, each schedule's latest \
                             missed run (up to a day back) is run.",
                            crate::remote::push::AlertKind::Failed,
                        );
                    }
                    // What the tick fired runs now, not on the next pull.
                    work.routines.pull_due(&work, now_ms(), true);
                });
            }
        }
    });
    *hub.routines.detached.scheduler.locked() = Some(task);
}

/// One second of the runner. The minute to `forward_tick` when a `schedule.tick` is due: the core owns the schedules and the
/// wall-clock minute has changed.
fn tick(hub: &Arc<Hub>) -> Result<Option<i64>> {
    tick_at(hub, now_ms())
}

/// How many passes the runners of this test process made: a test that needs the runner to have run (and not merely not
/// failed) reads it.
#[cfg(test)]
pub(super) static PASSES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// `tick` at a given time, so tests need not race the wall clock's minute edge.
fn tick_at(hub: &Arc<Hub>, now: i64) -> Result<Option<i64>> {
    #[cfg(test)]
    PASSES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let gate = hub.routines.detached.refresh_gate();
    hub.update_keep_awake();
    // Group routines are the host's alone (serve.db judges them), whoever owns the person schedules.
    crate::room_routines::clock::tick(hub, now);
    // The host's own routines (serve.db): publish, fire when it owns the schedules, dispatch. Nothing more when it cannot tell.
    if !crate::routines::own_step(hub, &gate, now)? {
        return Ok(None);
    }
    if gate == Gate::Core {
        hub.routines.pull_due(hub, now, false);
    }
    Ok(if gate == Gate::Core { hub.routines.detached.core_tick_due(now) } else { None })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routines::{Status, new_run};
    use serde_json::{Value, json};

    fn due_routine(hub: &Hub) {
        crate::detached::switch_tests::routine(hub, Some("mel"), &json!([{"type": "interval", "seconds": 60}]));
        hub.routines
            .change(&hub.store, |s| {
                s.routines[0].next_runs = vec![Some(1)];
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn switched_the_host_fires_nothing_and_asks_the_core_for_one_tick_a_minute() {
        use crate::detached::switch_tests::{hub, switched};
        const T: i64 = 100_000;
        let hub = hub();
        due_routine(&hub);
        let fake = switched(&hub, Gate::Core);
        let minute = tick_at(&hub, T).unwrap();
        assert!(minute.is_some(), "the first second after the switch is due");
        assert!(hub.routines.state.locked().runs.is_empty(), "the host's own scheduler fires nothing");
        // A tick in flight is not queued behind: two overlapping asks make one tick.
        assert!(tick_at(&hub, T).unwrap().is_none());
        hub.routines.detached.forward_tick(minute.unwrap());
        assert_eq!(fake.calls_of("schedule.tick").len(), 1);
        // The core answered, so this minute is done: not asked again until the minute changes.
        assert!(tick_at(&hub, T).unwrap().is_none());
        assert!(hub.routines.state.locked().routines[0].next_runs[0] == Some(1), "serve.db is not read as live");
    }

    #[test]
    fn a_failed_core_tick_is_retried_at_the_next_second_and_a_good_one_waits_for_the_next_minute() {
        use crate::detached::switch_tests::{hub, switched};
        let hub = hub();
        let fake = switched(&hub, Gate::Core);
        fake.says(|_, _| crate::core_front::Answer::Down { why: "no core is running".into(), lost: false });
        let m = hub.routines.detached.core_tick_due(100_000).unwrap();
        assert!(hub.routines.detached.core_tick_due(100_000).is_none(), "two ticks never overlap");
        hub.routines.detached.forward_tick(m);
        let m =
            hub.routines.detached.core_tick_due(101_000).expect("a failed tick is claimed again at the next second");
        fake.says(|_, _| crate::core_front::Answer::Done(json!({})));
        hub.routines.detached.forward_tick(m);
        assert!(hub.routines.detached.core_tick_due(119_000).is_none(), "the minute is done");
        let m = hub.routines.detached.core_tick_due(120_000).expect("and the next minute is due on its first second");
        hub.routines.detached.forward_tick(m);
        // The clock went back (sleep, NTP): a different minute ticks, it does not wait for the old one.
        assert!(hub.routines.detached.core_tick_due(60_000).is_some());
    }

    #[test]
    fn two_simulated_hours_tick_once_a_wall_clock_minute_with_jittery_latency_and_skip_no_minute() {
        use crate::detached::switch_tests::{hub, switched};
        let hub = hub();
        let fake = switched(&hub, Gate::Core);
        let start = 1_000_000_000_i64 * 60 + 7_300; // not on a minute edge
        let mut ticked = Vec::new();
        let mut busy_until = 0;
        for step in 0..(120 * 60) {
            // The runner's second is late by a varying amount, and a tick takes 0.9 to 2.9 s (in flight across seconds).
            let now = start + step * 1000 + (step * 7919 % 400);
            if now < busy_until {
                continue;
            }
            if let Some(minute) = hub.routines.detached.core_tick_due(now) {
                ticked.push(minute);
                busy_until = now + (step * 31 % 3) * 1000 + 900;
                hub.routines.detached.forward_tick(minute);
            }
        }
        assert_eq!(fake.calls_of("schedule.tick").len(), ticked.len());
        let first = start.div_euclid(60_000);
        let want: Vec<i64> = (first..=first + 120).collect();
        assert_eq!(
            ticked, want,
            "exactly one tick per wall-clock minute of the host, none skipped (the core reads its own clock)"
        );
    }

    #[test]
    fn the_first_second_after_start_ticks_even_mid_minute() {
        use crate::detached::switch_tests::{hub, switched};
        let hub = hub();
        switched(&hub, Gate::Core);
        let m = hub.routines.detached.core_tick_due(59_999).unwrap();
        hub.routines.detached.forward_tick(m);
        assert!(hub.routines.detached.core_tick_due(60_000).is_some());
    }

    #[test]
    fn a_panic_inside_the_tick_still_frees_the_claim() {
        use crate::detached::switch_tests::{hub, switched};
        let hub = hub();
        let fake = switched(&hub, Gate::Core);
        fake.says(|_, _| panic!("the link died"));
        let m = hub.routines.detached.core_tick_due(100_000).unwrap();
        let died = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| hub.routines.detached.forward_tick(m)));
        assert!(died.is_err());
        assert!(
            hub.routines.detached.core_tick_due(101_000).is_some(),
            "the next second claims again, the minute is not done"
        );
    }

    #[test]
    fn switched_a_pending_serve_db_run_is_still_dispatched_once_and_nothing_new_is_fired() {
        use crate::detached::switch_tests::{hub, switched};
        let hub = hub();
        due_routine(&hub);
        let pending = {
            let r = hub.routines.state.locked().routines[0].clone();
            new_run(&r, Value::Null, None)
        };
        let id = pending.id.clone();
        hub.routines
            .change(&hub.store, |s| {
                s.runs.push(pending);
                Ok(())
            })
            .unwrap();
        switched(&hub, Gate::Core);
        tick(&hub).unwrap();
        let after = |hub: &Arc<Hub>| hub.routines.state.locked().runs.clone();
        let runs = after(&hub);
        assert_eq!(runs.len(), 1, "no new run is fired from serve.db's next_runs");
        assert!(runs[0].id == id && runs[0].status != Status::Pending, "the pending one was handed on");
        tick(&hub).unwrap();
        assert_eq!(after(&hub).len(), 1, "and nothing is fired or run twice on the next second");
    }

    #[test]
    fn a_gate_the_host_cannot_read_fires_nothing_and_ticks_nothing() {
        use crate::detached::switch_tests::{hub, switched};
        let hub = hub();
        due_routine(&hub);
        let fake = switched(&hub, Gate::Held("the core cannot be asked".into()));
        assert!(tick(&hub).unwrap().is_none());
        assert!(hub.routines.state.locked().runs.is_empty());
        assert!(fake.calls.lock().unwrap().is_empty());
        // The core answers again and says no: the host's own runner is back.
        *fake.gate.lock().unwrap() = Gate::Own;
        assert!(tick(&hub).unwrap().is_none());
        assert!(
            hub.routines.state.locked().routines[0].next_runs[0] != Some(1),
            "the due routine was advanced by the host's own scheduler"
        );
    }
}
