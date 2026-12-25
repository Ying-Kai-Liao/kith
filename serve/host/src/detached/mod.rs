//! The core's schedule runner and the detached-run door: the live machinery that fires every Kith schedule (`kith-sched`,
//! through the Rust core), and starts a run outside any bot's actor.
//!
//! - `switch`: the schedules gate (`Own` / `Core` / `Held`, asked of the core every second), the minute tick
//!   (`core_tick_due`, `forward_tick`) and the link to the core.
//! - `runner`: the 1 s loop (`start`, spawned once by `Hub::start`), the Core path of it: pull the turns the core queued and
//!   forward the tick.
//! - `core_runs`: pulls the turns the core queued (`pulled`) and places each; `core_cron` runs a `kith-sched` job's turn,
//!   `core_ask` a `--bg` ask's callee, `sched_launch` builds their command.
//! - `run_door`: starts a run detached from the host, claims and ends its turn at the core. Card wakes use it too
//!   (`cards/resume/{wake_clock,channel_wake}.rs`).
//!
//! These moved out of `routines/` without a change in behaviour (the host's own routines are going; there is to be one
//! kind of routine, the Kith schedule).
//!
//! **The seam to `routines/`** (what P4b cuts when the host's own routines are deleted). Nothing here reads a host routine
//! except through these:
//! - `core_runs.rs`'s `impl Routines` (`pull`, `take`, `begin`, `mark_started`, `complete`) uses the bookkeeping `Routines` shares
//!   with the bot actors: `active`, `release`, `stopping`, and `routine_of`/`place`, which read serve.db's routines to show an
//!   imported routine's run in its bot;
//! - `runner.rs` calls `routines::own_step` once a second for the `Own`-mode routines (publish, fire when due, dispatch);
//! - `Detached` itself lives inside `Routines` (`routines.detached`) so callers keep their `hub.routines` path.
//!
//! The host's routine code that stays in `routines/` for P4b: Own-mode firing, the editor, hooks, schedule, list/save and
//! `via_core.rs` (a webhook or a run-now forwarded to the core).
mod core_ask;
#[cfg(all(test, unix))]
mod core_ask_launch_tests;
pub(crate) mod core_cron;
mod core_runs;
#[cfg(test)]
mod core_runs_tests;
#[cfg(all(test, unix))]
mod launch_turn_e2e_tests;
#[cfg(all(test, unix))]
mod live_core_isolation_tests;
mod person_failures;
#[cfg(all(test, unix))]
mod person_failures_tests;
pub(crate) mod run_door;
mod runner;
mod sched_launch;
#[cfg(test)]
#[cfg(unix)]
mod sched_turn_e2e_tests;
pub mod switch;
#[cfg(test)]
mod switch_tests;
#[cfg(all(test, unix))]
mod wake_launch_tests;
pub use runner::start;

use crate::routines::{Prepared, Routines, Status, default_timeout};
use crate::{
    LockExt,
    hub::Hub,
    store::{EntryKind, Lane},
};
use anyhow::Result;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// The state of the core's schedule runner: who runs the schedules, the minute tick, and the turns pulled from the core.
pub struct Detached {
    /// Who runs the schedules (see [`switch`]); `Own` until the core's gate says otherwise.
    gate: Mutex<switch::Gate>,
    pub(crate) link: Mutex<Arc<dyn switch::Link>>,
    /// Since when the gate has been unreadable, and whether that was warned about (see [`switch::Note`]).
    held_since: Mutex<Option<(std::time::Instant, bool)>>,
    /// The wall-clock minute (ms / 60000) of the last core tick that was answered.
    last_core_tick: Mutex<Option<i64>>,
    /// Failed core ticks in the current streak and when it began, so a core that is down warns once, not every second.
    tick_streak: Mutex<Option<(u32, std::time::Instant)>>,
    /// True from the tick that said slots are going by unseen (the agents folder is not mounted) until one that sees it.
    unmounted: Mutex<bool>,
    core_ticking: std::sync::atomic::AtomicBool,
    /// The turns the core queued that this host run pulled (`core_runs.rs`), by item id. In memory only.
    pulled: Mutex<std::collections::HashMap<String, core_runs::Item>>,
    last_pull: Mutex<i64>,
    /// When a person's ended runs were last read (`person_failures.rs`).
    last_ended: Mutex<Option<i64>>,
    pulling: std::sync::atomic::AtomicBool,
    /// The runner loop's task (`runner::start`), aborted by `Routines::stop`.
    pub(crate) scheduler: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl Default for Detached {
    fn default() -> Self {
        Self {
            gate: Mutex::default(),
            link: Mutex::new(Arc::new(switch::CoreLink)),
            held_since: Mutex::default(),
            last_core_tick: Mutex::default(),
            tick_streak: Mutex::default(),
            unmounted: Mutex::default(),
            core_ticking: std::sync::atomic::AtomicBool::default(),
            pulled: Mutex::default(),
            last_pull: Mutex::default(),
            last_ended: Mutex::default(),
            pulling: std::sync::atomic::AtomicBool::default(),
            scheduler: Mutex::default(),
        }
    }
}
