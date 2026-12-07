//! The caps of design section 3. Agent-initiated follow-ups are small and near; what the owner asked for is roomier. The
//! judge is a pure function of the counts, so the numbers have one place and one test.

const MIN: i64 = 60_000;
const HOUR: i64 = 60 * MIN;
const DAY: i64 = 24 * HOUR;

/// Notifications one agent may make a day without the owner having asked (P4's gate reads this; the owner's own bypass it).
#[allow(dead_code)] // P4's buzz gate reads it
pub const NOTIFY_PER_AGENT_DAY: u32 = 4;

pub const TASK_MAX: usize = 2000;
pub const REASON_MAX: usize = 200;
/// The job's name is the reason cut to this.
pub const NAME_MAX: usize = 80;
pub const EXCERPT_MAX: usize = 1500;

/// A `setting` row older than this is a create that never finished (a crash between the row and the put): the sweep settles it.
pub const SETTING_MAX_MS: i64 = 2 * MIN;

pub struct Limits {
    pub pending: i64,
    /// Rows made per rolling day; `None`: no daily cap.
    pub per_day: Option<i64>,
    pub min_ahead: i64,
    pub horizon: i64,
}

pub fn limits(owner_requested: bool) -> Limits {
    if owner_requested {
        Limits { pending: 50, per_day: None, min_ahead: MIN, horizon: 400 * DAY }
    } else {
        Limits { pending: 10, per_day: Some(20), min_ahead: 5 * MIN, horizon: 14 * DAY }
    }
}

/// How long after its time a follow-up may still run (the Mac was asleep): past that it is not wanted any more.
pub fn grace(owner_requested: bool, urgent: bool) -> i64 {
    match (owner_requested, urgent) {
        (false, _) => 2 * HOUR,
        (true, true) => 30 * MIN,
        (true, false) => 6 * HOUR,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Ok,
    Past,
    Horizon,
    Cap(&'static str),
}

/// `pending`: rows now `setting` or `set` (not the one this call replaces); `today`: rows the agent made in the last day.
pub fn judge(owner_requested: bool, at: i64, now: i64, pending: i64, today: i64) -> Verdict {
    let l = limits(owner_requested);
    if at < now + l.min_ahead {
        return Verdict::Past;
    }
    if at > now + l.horizon {
        return Verdict::Horizon;
    }
    if pending >= l.pending {
        return Verdict::Cap("too many follow-ups are waiting; cancel one or let one run first");
    }
    if l.per_day.is_some_and(|d| today >= d) {
        return Verdict::Cap("too many follow-ups were set today; try again tomorrow");
    }
    Verdict::Ok
}
