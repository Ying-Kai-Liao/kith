//! A bot's turn as events in the host log: `bot run started` and then `bot run ended` (or `bot run failed`, with the
//! reason), both with the same `run`, so `kith logs --run <id>` shows one turn from its start to its end (the hq
//! start's one line is in between, `start_marks`). The keys are the host log's ids: `bot`, `run`, `person`, `room`
//! (see `jsonlog`). A start that is parked and then started again is the same run; every other end of a turn (a stop, a
//! refusal, a parked start that is given up, a saved session that can't be loaded) ends the run, so the next turn is a new one.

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
    fn with_whose<T>(&self, with: impl FnOnce(&Whose<'_>) -> T) -> T {
        let room = self.cfg.hq_agent.is_some().then(|| self.run_room());
        with(&Whose {
            bot: &self.cfg.id,
            person: self.cfg.person.as_deref(),
            room: room.as_deref(),
            agent: self.cfg.hq_agent.as_deref(),
        })
    }

    /// A turn starts: a new run, unless this is a parked start that runs again (`resumed`), which goes on with its own.
    pub(super) fn run_begin(&mut self, source: &str, resumed: bool) {
        let current = self.run_mark.take().filter(|r| resumed && !r.ended.load(Ordering::Acquire));
        self.run_mark = Some(current.unwrap_or_else(|| {
            let run = self.with_whose(|whose| RunMark::new(whose, source));
            #[cfg(test)]
            record(&self.hub, &run.id, "started");
            run
        }));
    }

    /// The run's end, said once however many paths reach it. `error` is why it failed.
    pub(super) fn run_end(&self, outcome: &str, stop_reason: &str, error: Option<&str>) {
        let Some(run) = &self.run_mark else { return };
        if self.with_whose(|whose| run.end(whose, outcome, stop_reason, error)) {
            #[cfg(test)]
            record(&self.hub, &run.id, "ended");
        }
    }
}

impl RunMark {
    fn new(whose: &Whose<'_>, source: &str) -> RunMark {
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

    /// Says the run's end; false when it had already ended.
    fn end(&self, whose: &Whose<'_>, outcome: &str, stop_reason: &str, error: Option<&str>) -> bool {
        if self.ended.swap(true, Ordering::AcqRel) {
            return false;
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
        true
    }
}

/// What the tests read: every run's start and end, by the hub that made them.
#[cfg(test)]
static RECORD: std::sync::Mutex<Vec<(usize, String, &'static str)>> = std::sync::Mutex::new(Vec::new());

#[cfg(test)]
fn record(hub: &crate::hub::Hub, run: &str, what: &'static str) {
    RECORD.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push((
        std::ptr::from_ref(hub) as usize,
        run.to_owned(),
        what,
    ));
}

/// `(run, "started" | "ended")` in order, of the runs this hub's bots made.
#[cfg(test)]
pub(super) fn recorded(hub: &crate::hub::Hub) -> Vec<(String, &'static str)> {
    let key = std::ptr::from_ref(hub) as usize;
    RECORD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .filter(|(k, _, _)| *k == key)
        .map(|(_, run, what)| (run.clone(), *what))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whose() -> Whose<'static> {
        Whose { bot: "b", person: None, room: None, agent: None }
    }

    #[test]
    fn a_run_says_its_end_once() {
        let run = RunMark::new(&whose(), "message");
        assert!(run.end(&whose(), "stopped", "start_failed", None));
        assert!(!run.end(&whose(), "failed", "end_turn", Some("again")), "the second path says nothing");
    }
}
