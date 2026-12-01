//! Work's topics get their names (designs/2026-12-01-work-namer): [`namer`] titles a thread's topic from the thread's
//! summary and folds topics that are the same piece of work, [`prs`] fills in what GitHub says about PR topics.

pub mod namer;
pub mod prs;

#[cfg(test)]
mod tests;
