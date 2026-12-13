//! A bot's turn as events in the host log: `bot run started` and then `bot run ended` (or `bot run failed`, with the
//! reason), both with the same `run`, so `kith logs --run <id>` shows one turn from its start to its end (the hq
//! start's one line is in between, `start_marks`). The keys are the host log's ids: `bot`, `run`, `person`, `room`
//! (see `jsonlog`). A start that is parked and tried again is the same run.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

pub(super) struct RunMark {
    pub(super) id: String,
    began: Instant,
    ended: AtomicBool,
}

/// What a run's events say about whose it is.
pub(super) struct Whose<'a> {
    pub bot: &'a str,
    pub person: Option<&'a str>,
    pub room: Option<&'a str>,
    pub agent: Option<&'a str>,
}

impl super::Actor {
    /// Whose events a run of this bot's are; `with` gets them.
    pub(super) fn with_whose<T>(&self, with: impl FnOnce(&Whose<'_>) -> T) -> T {
        let room = self.cfg.hq_agent.is_some().then(|| self.run_room());
        with(&Whose {
            bot: &self.cfg.id,
            person: self.cfg.person.as_deref(),
            room: room.as_deref(),
            agent: self.cfg.hq_agent.as_deref(),
        })
    }
}

impl RunMark {
    /// A new run, unless `current` is one that has not ended (a start tried again).
    pub(super) fn begin(current: Option<RunMark>, whose: &Whose<'_>, source: &str) -> RunMark {
        if let Some(run) = current.filter(|r| !r.ended.load(Ordering::Acquire)) {
            return run;
        }
        let id = uuid::Uuid::new_v4().simple().to_string()[..12].to_owned();
        tracing::info!(
            bot = whose.bot,
            run = %id,
            person = whose.person,
            room = whose.room,
            agent = whose.agent,
            source,
            "bot run started"
        );
        RunMark { id, began: Instant::now(), ended: AtomicBool::new(false) }
    }

    /// The run's end, said once. `error` is why it failed.
    pub(super) fn end(&self, whose: &Whose<'_>, outcome: &str, stop_reason: &str, error: Option<&str>) {
        if self.ended.swap(true, Ordering::AcqRel) {
            return;
        }
        let ms = u64::try_from(self.began.elapsed().as_millis()).unwrap_or(u64::MAX);
        match error {
            None => tracing::info!(
                bot = whose.bot,
                run = %self.id,
                person = whose.person,
                room = whose.room,
                agent = whose.agent,
                outcome,
                stop_reason,
                ms,
                "bot run ended"
            ),
            Some(error) => tracing::warn!(
                bot = whose.bot,
                run = %self.id,
                person = whose.person,
                room = whose.room,
                agent = whose.agent,
                outcome,
                stop_reason,
                ms,
                error,
                "bot run failed"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whose() -> Whose<'static> {
        Whose { bot: "b", person: None, room: None, agent: None }
    }

    #[test]
    fn a_start_tried_again_is_the_same_run_and_a_run_after_an_end_is_a_new_one() {
        let first = RunMark::begin(None, &whose(), "user");
        let id = first.id.clone();
        let again = RunMark::begin(Some(first), &whose(), "user");
        assert_eq!(again.id, id);
        again.end(&whose(), "done", "end_turn", None);
        let next = RunMark::begin(Some(again), &whose(), "user");
        assert_ne!(next.id, id);
    }
}
