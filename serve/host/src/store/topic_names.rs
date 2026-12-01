//! Naming thread topics from words the host already has (designs/2026-11-29-work-topics, v52): the thread summary it
//! writes, else the agent's first reply line, else a machine prompt. No model call, no network. A title is replaced
//! only by a strictly stronger source (owner > summary > agent > prompt > fallback), or by a newer summary over a
//! summary; the check is in the UPDATE itself, so two writers racing can't put the weaker one last.

use super::topics::{resolve, thread_topic_in};
use super::{Store, now_ms};
use crate::LockExt;
use anyhow::Result;
use rusqlite::{Connection, params};

const WORDS: usize = 7;
/// Shorter than this is not a name: the current title stays.
const MIN_CHARS: usize = 4;

/// Leads a summary opens with that say who or what, not the subject; stripped, longest first, until none is left.
const LEADS: [&str; 33] = [
    "this conversation is about",
    "this conversation covers",
    "this conversation",
    "this thread is about",
    "this thread covers",
    "this thread",
    "the user is asking for",
    "the user is asking about",
    "the user is asking",
    "the user asked for",
    "the user asked about",
    "the user asked whether",
    "the user asked",
    "the user wants",
    "the user wanted",
    "the user requested",
    "the user needs",
    "the user",
    "kai is asking for",
    "kai is asking about",
    "kai asked for",
    "kai asked about",
    "kai asked",
    "kai wants",
    "kai wanted",
    "kai requested",
    "kai needs",
    "kai",
    "the agent to",
    "the agent",
    "asked",
    "to",
    "about",
];

/// The sources a title from `src` may replace.
fn replaces(src: &str) -> &'static [&'static str] {
    match src {
        "summary" => &["summary", "agent", "prompt", "fallback"],
        "agent" => &["prompt", "fallback"],
        "prompt" => &["fallback"],
        _ => &[],
    }
}

fn strip_lead(s: &str) -> Option<&str> {
    LEADS.iter().find_map(|lead| {
        let head = s.get(..lead.len())?;
        let rest = s.get(lead.len()..)?;
        // A whole word: "kai" is a lead, "kaizen" is not.
        (head.eq_ignore_ascii_case(lead) && rest.chars().next().is_none_or(|c| !c.is_alphanumeric()))
            .then(|| rest.trim_start_matches([' ', ',', ':']))
    })
}

fn clip(s: &str) -> Option<String> {
    let words: Vec<&str> = s.split_whitespace().take(WORDS).collect();
    let title = words.join(" ");
    let title = title.trim_end_matches(|c: char| c.is_ascii_punctuation() || "。，！？…".contains(c)).trim();
    if title.chars().count() < MIN_CHARS {
        return None;
    }
    let mut chars = title.chars();
    let first = chars.next()?;
    Some(first.to_uppercase().chain(chars).collect())
}

/// The first sentence of `text`.
fn first_sentence(text: &str) -> &str {
    let t = text.trim();
    let end = t
        .char_indices()
        .find(|&(i, c)| {
            matches!(c, '\n' | '。' | '！' | '？')
                || (matches!(c, '.' | '!' | '?')
                    && t[i + c.len_utf8()..].chars().next().is_none_or(char::is_whitespace))
        })
        .map_or(t.len(), |(i, _)| i);
    &t[..end]
}

/// A topic title from a thread summary: its first sentence, the lead stripped, at most seven words.
pub fn summary_title(text: &str) -> Option<String> {
    let mut s = first_sentence(text);
    while let Some(rest) = strip_lead(s) {
        s = rest;
    }
    clip(s)
}

/// A title from the agent's first reply line, at most seven words.
pub fn agent_title(text: &str) -> Option<String> {
    clip(text.trim().lines().next()?.trim_start_matches(['#', '*', '-', ' ']))
}

/// A title from a machine prompt (never the owner's words): its first sentence, when 25 characters or more.
pub fn prompt_title(text: &str) -> Option<String> {
    let s = first_sentence(text);
    (s.chars().count() >= 25).then(|| clip(s)).flatten()
}

/// Gives thread topic `topic` (through any alias) the title `title` from `src`, when `src` is allowed to replace what
/// is there. A PR, schedule or owner-titled topic is never touched. Whether a title was written.
pub(super) fn name_topic(c: &Connection, topic: &str, title: &str, src: &str, now: i64) -> Result<bool> {
    let weaker = replaces(src);
    if weaker.is_empty() {
        return Ok(false);
    }
    let marks = weaker.iter().map(|s| format!("'{s}'")).collect::<Vec<_>>().join(", ");
    let n = c.execute(
        &format!(
            "UPDATE topics SET title = ?2, title_src = ?3, updated_at = MAX(updated_at, ?4)
             WHERE id = ?1 AND kind = 'thread' AND merged_into IS NULL AND title_src IN ({marks})"
        ),
        params![resolve(c, topic), title, src, now],
    )?;
    Ok(n > 0)
}

impl Store {
    /// Names the topic of thread `root` of `bot` from its freshly written summary. A `main:<bot>` summary, a thread
    /// with no topic and a summary too short to name anything leave things as they are. The topic whose title changed.
    pub fn name_thread_from_summary(&self, bot: &str, root: &str, summary: &str) -> Result<Option<String>> {
        let Some(title) = summary_title(summary).filter(|_| !root.starts_with("main:")) else { return Ok(None) };
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        let Some(topic) = thread_topic_in(&tx, bot, root) else { return Ok(None) };
        let named = name_topic(&tx, &topic, &title, "summary", now_ms())?;
        tx.commit()?;
        Ok(named.then_some(topic))
    }

    /// Test seam: gives a topic an owner title the way the app's rename will.
    #[cfg(test)]
    pub fn set_owner_title_for_test(&self, topic: &str, title: &str) {
        let c = self.db.locked();
        c.execute("UPDATE topics SET title = ?2, title_src = 'owner' WHERE id = ?1", params![topic, title]).unwrap();
    }
}
