//! Team agents (designs/2026-12-08-team-agents): a lead works a goal in a room's thread, handing items to the room's other
//! agents. The host holds the rows, starts and reads the asks (plain `kith ask --bg`) and delivers each result to the lead.
//!
//! - `scope.rs`: who is a lead, and the `team` a lead turn's run token carries (T8).
//! - `asks.rs`: the way to `kith ask`, behind a trait so tests stand in for it.
//! - `lock.rs`: the goal lock every write of a goal takes (T6.4), reusable by the sweep.
//! - `verbs.rs`: the run-socket verbs (`teamGoal`, `teamHand`, `teamTrack`, ...) and Kai's Stop.
//! - `deliver.rs`: T5, the notice and its mark in one transaction, then the lead's kick.
//! - `sweep.rs`: T6, the one pass per goal (results, lost, adopt, rekick, quiet, stuck, paused) and its timer.
//! - `api.rs`: the owner's `setRoomLead` and `teamStopGoal`, and the methods of a room's roles (`roles.rs`) and group routines.
//! - `pr.rs`: T6.2, the tracked PRs (`kith team track`): one `gh pr view` per PR per 10 minutes, delivered like any result.

pub mod api;
pub mod asks;
pub mod deliver;
pub mod lock;
pub mod pr;
#[cfg(test)]
mod pr_tests;
pub mod roles;
#[cfg(test)]
mod roles_tests;
pub mod scope;
pub mod sweep;
#[cfg(test)]
mod sweep_tests;
#[cfg(test)]
mod tests;
pub mod verbs;

pub use scope::{TeamScope, is_lead, lead_stays};

use crate::hub::Hub;
use std::sync::Arc;

/// Starts the sweep (the host sees no settle hook for a `--bg` ask, so it also delivers their results).
pub fn start(hub: &Arc<Hub>) {
    sweep::start(hub);
}

pub use sweep::poke;
