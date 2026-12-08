//! Which follow-up calls ring (designs/2026-12-08-follow-ups 3). A follow-up run always fires on time and its Feed post always
//! lands and pushes: the host holds no quiet hours and no per-topic or per-agent notification caps, those are guidance the
//! agent gets in the follow-up tool's description. Only a call is gated, by [`quiet_call`].
//!
//! - A call that does not come from a follow-up row is not gated. The row is read by the run's session
//!   (`run:o:schedule:<agent>:fu-...:<engine>`), the stored origin, so a row that ended since still judges.
//! - What the owner asked for, and an urgent follow-up the agent set that is due within the hour, rings.
//! - A call for another follow-up the agent set itself rings only when it is due within an hour and its Feed post went unseen
//!   for 15 minutes ([`call_may`]). The host keeps no seen state for Feed posts yet, so `callPerson` passes none and answers
//!   `quiet`.

use crate::store::{FollowUp, Store};

#[cfg(test)]
mod tests;

const HOUR: i64 = 3_600_000;
const MIN: i64 = 60_000;
/// How long a Feed post must have gone unseen before a call for its follow-up may ring.
#[allow(dead_code)] // for `call_may`, until the host keeps seen state
pub const UNSEEN_BEFORE_RING_MS: i64 = 15 * MIN;
/// A call for a follow-up the agent set itself rings only when it is due within this long.
pub const RING_DUE_WITHIN_MS: i64 = HOUR;

/// Whether a call for an agent-set follow-up may ring: due within the hour, and its Feed post unseen for 15 minutes.
/// `unseen_for` is how long the post has gone unseen, `None` when it is not known (the host keeps no seen state yet).
#[allow(dead_code)] // `quiet_call` rings urgent ones on due time alone until the host keeps seen state
pub fn call_may(due: Option<i64>, unseen_for: Option<i64>, now: i64) -> bool {
    due.is_some_and(|d| d <= now + RING_DUE_WITHIN_MS) && unseen_for.is_some_and(|u| u >= UNSEEN_BEFORE_RING_MS)
}

/// The follow-up row a run of `agent` under `session` comes from, whatever state the row is in now.
pub fn origin_of(store: &Store, agent: &str, session: &str) -> Option<FollowUp> {
    let rest = session.strip_prefix("run:o:schedule:")?;
    let mut parts = rest.split(':');
    let (job_agent, job) = (parts.next()?, parts.next()?);
    if job_agent != agent || !job.starts_with("fu-") {
        return None;
    }
    store.fu_for_job(job).filter(|r| r.agent == agent)
}

/// A call from the run of `session`: the plain reason it is not to ring, or `None` when it may. Follow-ups the owner asked for
/// and calls that do not come from a follow-up are not held.
pub fn quiet_call(store: &Store, agent: &str, session: &str, now: i64) -> Option<&'static str> {
    let row = origin_of(store, agent, session)?;
    // The host keeps no seen state for Feed posts yet, so the unseen test cannot run: until it does, an urgent follow-up due
    // within the hour rings; a non-urgent agent-set one stays quiet.
    if row.owner_requested || (row.urgent && row.at_ms <= now + RING_DUE_WITHIN_MS) {
        return None;
    }
    Some(
        "Not ringing: this follow-up was set by the agent and is not urgent and due within the hour. Post to the Feed instead.",
    )
}
