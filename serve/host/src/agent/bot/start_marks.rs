//! The stage marks of one hq start (`Actor::ensure_hq_session`): each stage is a DEBUG line, and the start as a whole
//! is one INFO line with its total time and its slowest stage. A start that hangs shows no INFO line, only the DEBUG
//! stages that came before it (`RUST_LOG=kith::agent::bot::start_marks=debug` to watch one).

use std::time::{Duration, Instant};

/// The stage after which the agent's launch is known: a start that got this far did the work of starting a session.
pub(super) const LAUNCH_READ: &str = "launch read";

pub(super) struct StartMarks {
    bot: String,
    /// The turn's run (see `run_events`), so the start's line is found with the run's start and end.
    run: Option<String>,
    began: Instant,
    /// Each stage and the time since the start when it was reached.
    stages: Vec<(&'static str, Duration)>,
}

impl StartMarks {
    pub(super) fn new(bot: &str, run: Option<&str>) -> Self {
        Self { bot: bot.to_owned(), run: run.map(str::to_owned), began: Instant::now(), stages: Vec::new() }
    }

    pub(super) fn mark(&mut self, stage: &'static str) {
        let at = self.began.elapsed();
        tracing::debug!(bot = %self.bot, run = self.run.as_deref(), stage, ms = at.as_millis(), "hq start stage");
        self.stages.push((stage, at));
    }

    /// Whether the start got as far as the agent's launch (see [`LAUNCH_READ`]).
    fn launched(&self) -> bool {
        self.stages.iter().any(|(stage, _)| *stage == LAUNCH_READ)
    }

    /// The total time, and the stage that took longest (the time since the stage before it) with that time.
    fn slowest(&self, total: Duration) -> (Duration, Option<(&'static str, Duration)>) {
        let mut before = Duration::ZERO;
        let mut slowest: Option<(&'static str, Duration)> = None;
        for (stage, at) in &self.stages {
            let took = at.saturating_sub(before);
            if slowest.is_none_or(|(_, most)| took > most) {
                slowest = Some((stage, took));
            }
            before = *at;
        }
        (total, slowest)
    }

    /// The start's one INFO line; `error` is why it ended without a session. A turn that finds its session warm never
    /// gets to [`LAUNCH_READ`] and starts nothing: its line is DEBUG, so a busy chat is not a line per message.
    pub(super) fn finish(self, error: Option<&str>) {
        let (total, slowest) = self.slowest(self.began.elapsed());
        let (stage, took) = slowest.unwrap_or(("", Duration::ZERO));
        let (total_ms, slowest_ms) = (total.as_millis(), took.as_millis());
        match error {
            None if !self.launched() => {
                tracing::debug!(bot = %self.bot, run = self.run.as_deref(), total_ms, "hq start: session reused");
            }
            None => {
                tracing::info!(bot = %self.bot, run = self.run.as_deref(), total_ms, slowest = stage, slowest_ms, "hq start");
            }
            Some(error) => {
                tracing::info!(
                    bot = %self.bot,
                    run = self.run.as_deref(),
                    total_ms,
                    slowest = stage,
                    slowest_ms,
                    error,
                    "hq start failed"
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slowest_stage_is_the_one_that_took_longest_not_the_one_reached_last() {
        let mut marks = StartMarks::new("b", None);
        marks.stages = vec![
            ("begin", Duration::ZERO),
            ("chain read", Duration::from_millis(5)),
            ("launch read", Duration::from_millis(2040)),
            ("grant minted", Duration::from_millis(2045)),
        ];
        let (total, slowest) = marks.slowest(Duration::from_millis(2050));
        assert_eq!(total, Duration::from_millis(2050));
        assert_eq!(slowest, Some(("launch read", Duration::from_millis(2035))));
    }

    #[test]
    fn only_a_start_that_reached_the_launch_is_an_info_line() {
        let mut marks = StartMarks::new("b", None);
        marks.mark("begin");
        marks.mark("chain read");
        assert!(!marks.launched(), "a warm session's turn starts nothing");
        marks.mark(LAUNCH_READ);
        assert!(marks.launched());
    }

    #[test]
    fn a_start_with_no_stages_has_no_slowest() {
        assert_eq!(StartMarks::new("b", None).slowest(Duration::ZERO).1, None);
    }
}
