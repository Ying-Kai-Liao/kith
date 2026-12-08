//! The caps of design section 3. Agent-initiated follow-ups are small and near; what the owner asked for is roomier. The
//! judge is a pure function of the counts, so the numbers have one place and one test.

const MIN: i64 = 60_000;
const HOUR: i64 = 60 * MIN;
const DAY: i64 = 24 * HOUR;

pub const TASK_MAX: usize = 2000;
pub const REASON_MAX: usize = 200;
/// The job's name is the reason cut to this.
pub const NAME_MAX: usize = 80;
pub const EXCERPT_MAX: usize = 1500;

/// A `setting` row older than this is a create that never finished (a crash between the row and the put): the sweep settles it.
pub const SETTING_MAX_MS: i64 = 2 * MIN;

pub struct Limits {
    pub pending: i64,
    pub min_ahead: i64,
    pub horizon: i64,
}

/// Only the lead time differs by origin: the owner's own agents get the same room whoever asked.
pub fn limits(owner_requested: bool) -> Limits {
    let min_ahead = if owner_requested { MIN } else { 5 * MIN };
    Limits { pending: 50, min_ahead, horizon: 400 * DAY }
}

/// Follow-ups one agent's follow-up runs may set per rolling day. It only stops a loop (a follow-up setting the next one
/// forever); follow-ups set from any other run have no daily count.
pub const LOOP_GUARD_PER_DAY: i64 = 20;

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

/// `pending`: rows now `setting` or `set` (not the one this call replaces); `from_followup_today`: how many the agent's
/// follow-up runs made in the last day, `None` when this call is not from a follow-up's run.
pub fn judge(owner_requested: bool, at: i64, now: i64, pending: i64, from_followup_today: Option<i64>) -> Verdict {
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
    if from_followup_today.is_some_and(|n| n >= LOOP_GUARD_PER_DAY) {
        return Verdict::Cap("too many follow-ups were set by follow-up runs today; try again tomorrow");
    }
    Verdict::Ok
}
