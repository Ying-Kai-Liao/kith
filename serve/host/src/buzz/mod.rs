//! The notification gate of follow-ups (designs/2026-12-08-follow-ups 3): a follow-up run always fires on time, and only its
//! buzz (the phone push of its Feed post, a call) is gated. One function, [`may`], answers for both.
//!
//! - A post or call that does not come from a follow-up row is not gated. The row is read by the run's session
//!   (`run:o:schedule:<agent>:fu-...:<engine>`), the stored origin, so a row that ended since still judges.
//! - What the owner asked for, and what a routine the owner made set, always notifies (no quiet hours, no caps, not counted).
//! - What the agent set itself waits out quiet hours (held to their end) unless it is due before 09:00; each topic notifies at
//!   most twice a day, plus anything due within three hours; each agent at most four times a day. Over a cap the post still
//!   lands, without sound.
//! - A call for a follow-up the agent set itself rings only when it is due within an hour and its Feed post went unseen for
//!   15 minutes ([`call_may`]). The host keeps no seen state for Feed posts yet, so `callPerson` passes none and answers `quiet`.
//!
//! Settings are the host kv `notify.rules` (defaults in code); counts live in kv `notify.counts` for the local day, read and
//! written under one lock so two follow-ups posting at once cannot both slip under a cap. The outcome of a row is kept in
//! `notify.row.<id>` and listed as `followUp.notify` (`followups/listing.rs`).

use crate::store::{FollowUp, Store};
use chrono::{Local, NaiveDate, TimeZone, Timelike as _};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Mutex;

#[cfg(test)]
mod tests;

const HOUR: i64 = 3_600_000;
const MIN: i64 = 60_000;
/// How long a Feed post must have gone unseen before a call for its follow-up may ring.
#[allow(dead_code)] // for `call_may`, until the host keeps seen state
pub const UNSEEN_BEFORE_RING_MS: i64 = 15 * MIN;
/// A call for a follow-up the agent set itself rings only when it is due within this long.
pub const RING_DUE_WITHIN_MS: i64 = HOUR;

const RULES_KEY: &str = "notify.rules";
const COUNTS_KEY: &str = "notify.counts";

/// The settings of the gate; any field missing from `notify.rules` keeps its default, and one it no longer has (the old
/// per-agent `agentCap`) is ignored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Rules {
    /// Local hour quiet hours start at (22:00) and end at (07:00); they may cross midnight.
    pub quiet_start: u32,
    pub quiet_end: u32,
    /// A thing due before this local hour (09:00) is worth waking quiet hours for.
    pub early_before: u32,
    pub topic_cap: u32,
    /// Anything due within this many minutes (3 h) notifies whatever the topic has had.
    pub due_soon_min: i64,
}

impl Default for Rules {
    fn default() -> Self {
        Self { quiet_start: 22, quiet_end: 7, early_before: 9, topic_cap: 2, due_soon_min: 180 }
    }
}

impl Rules {
    /// The rules in kv, or the defaults when there are none or they do not read. Hours are cut to a day.
    pub fn load(store: &Store) -> Self {
        let mut r: Self = store.kv_get(RULES_KEY).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
        r.quiet_start = r.quiet_start.min(23);
        r.quiet_end = r.quiet_end.min(23);
        r.early_before = r.early_before.min(24);
        r.due_soon_min = r.due_soon_min.max(0);
        r
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Push with sound.
    Allow,
    /// Land silently; push when quiet hours end at `until` (ms), unless the post was opened by then.
    Quiet { until: i64 },
    /// Land without sound; `count` notifications this agent made today already.
    Capped { count: u32 },
}

impl Verdict {
    /// The `notify` object of a listing row.
    pub fn outcome(self) -> Value {
        match self {
            Self::Allow => json!({"kind": "sent"}),
            Self::Quiet { until } => json!({"kind": "held", "until": until}),
            Self::Capped { count } => json!({"kind": "silent", "countToday": count}),
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Counts {
    day: String,
    agents: HashMap<String, u32>,
    topics: HashMap<String, u32>,
}

/// One writer at a time: the counts are read, judged and written back inside it.
static GATE: Mutex<()> = Mutex::new(());

/// Whether a buzz may be made now, in the host's local time. See [`may_in`].
pub fn may(
    store: &Store,
    origin: Option<&FollowUp>,
    agent: &str,
    topic: Option<&str>,
    due: Option<i64>,
    now: i64,
) -> Verdict {
    may_in(&Local, store, &Rules::load(store), origin, agent, topic, due, now)
}

/// [`may`] in time zone `tz` with `rules`. `origin` is the follow-up row the post or call comes from: `None` is not a
/// follow-up, which is not gated. An allowed buzz of an agent-set follow-up is counted before the lock is let go.
#[allow(clippy::too_many_arguments)]
pub fn may_in<Tz: TimeZone>(
    tz: &Tz,
    store: &Store,
    rules: &Rules,
    origin: Option<&FollowUp>,
    agent: &str,
    topic: Option<&str>,
    due: Option<i64>,
    now: i64,
) -> Verdict {
    let Some(row) = origin else { return Verdict::Allow };
    if row.owner_requested {
        return Verdict::Allow;
    }
    let _one = GATE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let day = day_of(tz, now);
    let mut counts: Counts = store.kv_get(COUNTS_KEY).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    if counts.day != day {
        counts = Counts { day, ..Counts::default() };
    }
    let topic = topic.map(str::trim).filter(|t| !t.is_empty());
    let topic_key = topic.map(|t| format!("{agent}\u{1f}{t}"));
    let used_agent = counts.agents.get(agent).copied().unwrap_or(0);
    let used_topic = topic_key.as_ref().and_then(|k| counts.topics.get(k)).copied().unwrap_or(0);
    let early = due.is_some_and(|d| local_hour(tz, d) < rules.early_before);
    let soon = due.is_some_and(|d| d <= now + rules.due_soon_min * MIN);
    let verdict = if let Some(until) = quiet_until(tz, rules, now).filter(|_| !early) {
        Verdict::Quiet { until }
    } else if !soon && topic_key.is_some() && used_topic >= rules.topic_cap {
        // The agent's own count is what the row says: "3 today already".
        Verdict::Capped { count: used_agent }
    } else {
        Verdict::Allow
    };
    if verdict == Verdict::Allow {
        *counts.agents.entry(agent.to_owned()).or_default() += 1;
        if let Some(k) = topic_key {
            *counts.topics.entry(k).or_default() += 1;
        }
        if let Ok(text) = serde_json::to_string(&counts)
            && let Err(error) = store.kv_set(COUNTS_KEY, &text)
        {
            tracing::warn!(%error, "couldn't save the notification counts");
        }
    }
    verdict
}

/// Whether a call for an agent-set follow-up may ring: due within the hour, and its Feed post unseen for 15 minutes.
/// `unseen_for` is how long the post has gone unseen, `None` when it is not known (the host keeps no seen state yet).
#[allow(dead_code)] // `quiet_call` rings urgent ones on due time alone until the host keeps seen state
pub fn call_may(due: Option<i64>, unseen_for: Option<i64>, now: i64) -> bool {
    due.is_some_and(|d| d <= now + RING_DUE_WITHIN_MS) && unseen_for.is_some_and(|u| u >= UNSEEN_BEFORE_RING_MS)
}

fn day_of<Tz: TimeZone>(tz: &Tz, now: i64) -> String {
    tz.timestamp_millis_opt(now).single().map_or_else(String::new, |t| t.date_naive().to_string())
}

fn local_hour<Tz: TimeZone>(tz: &Tz, ms: i64) -> u32 {
    tz.timestamp_millis_opt(ms).single().map_or(12, |t| t.hour())
}

/// When quiet hours end, if `now` is inside them (local time at decision time, so a DST change moves nothing by itself).
fn quiet_until<Tz: TimeZone>(tz: &Tz, rules: &Rules, now: i64) -> Option<i64> {
    let t = tz.timestamp_millis_opt(now).single()?;
    let (start, end, h) = (rules.quiet_start, rules.quiet_end, t.hour());
    let inside = match start.cmp(&end) {
        std::cmp::Ordering::Equal => false,
        std::cmp::Ordering::Greater => h >= start || h < end,
        std::cmp::Ordering::Less => h >= start && h < end,
    };
    if !inside {
        return None;
    }
    let mut date: NaiveDate = t.date_naive();
    if h >= end {
        date = date.succ_opt()?;
    }
    let at = date.and_hms_opt(end, 0, 0)?;
    // A wall time a DST gap skipped: the next one that exists.
    let ms =
        tz.from_local_datetime(&at).earliest().or_else(|| tz.from_local_datetime(&at).latest())?.timestamp_millis();
    Some(ms.max(now + 1))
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

/// A Feed post of a run: the verdict for its push when the run is a follow-up's, kept on the row for the listing. `None`
/// when it is not a follow-up's (not gated). `due` is when the post's subject is due, none for now.
pub fn on_post(store: &Store, agent: &str, session: &str, due: Option<i64>, now: i64) -> Option<Verdict> {
    let row = origin_of(store, agent, session)?;
    let verdict = may(store, Some(&row), agent, row.topic.as_deref(), due, now);
    if let Err(error) = store.kv_set(&format!("notify.row.{}", row.id), &verdict.outcome().to_string()) {
        tracing::warn!(%error, "couldn't keep the notification outcome");
    }
    Some(verdict)
}

/// The outcome kept for a row, for the listing.
pub fn outcome(store: &Store, row_id: &str) -> Option<Value> {
    store.kv_get(&format!("notify.row.{row_id}")).and_then(|v| serde_json::from_str(&v).ok())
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
