//! What a thread topic is called (designs/2026-12-01-work-namer). A title has a source, and a source only ever gives
//! way to a stronger one: `owner` > `summary` > `agent` > `prompt` > `fallback`. The owner's own title is never
//! overwritten; `pr` and `job` titles belong to their kinds and the namer leaves them alone. Every change stamps the
//! topic with a new rev in the same transaction, so an app's watermark sees it.

use super::Store;
use super::topics::{bump, merge_in, resolve};
use crate::LockExt;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};

/// How strong a title source is; lower wins. `pr`, `job` and anything unknown rank last: the namer never renames them.
fn rank(src: &str) -> u8 {
    match src {
        "owner" => 0,
        "summary" => 1,
        "agent" => 2,
        "prompt" => 3,
        "fallback" => 4,
        _ => 9,
    }
}

/// A title for a thread topic from a weak source (`agent` or `prompt`), written when it is stronger than the one the
/// topic has. In the caller's transaction (the insert's); the rev it was stamped with, when it changed anything.
pub(super) fn set_weak_title(c: &Connection, topic: &str, title: &str, src: &str) -> Result<Option<i64>> {
    let topic = resolve(c, topic);
    let row: Option<(String, String)> = c
        .query_row("SELECT kind, title_src FROM topics WHERE id = ?1", [&topic], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((kind, cur)) = row else { return Ok(None) };
    if !matches!(kind.as_str(), "thread" | "small") || rank(src) >= rank(&cur) || title.is_empty() {
        return Ok(None);
    }
    c.execute("UPDATE topics SET title = ?2, title_src = ?3 WHERE id = ?1", params![topic, title, src])?;
    Ok(Some(bump(c, &topic)?))
}

/// What the namer decided for one topic.
pub struct Naming<'a> {
    pub title: &'a str,
    /// Whether the topic is a small one (no merges into or out of it from now on).
    pub small: bool,
    /// The title came from the model (not the fallback cut of the summary): the topic is marked named.
    pub llm: bool,
    /// The project to set when this is the first summary-sourced title.
    pub project: Option<&'a str>,
}

fn named_key(topic: &str) -> String {
    format!("topic.named.{topic}")
}

impl Store {
    /// Whether the topic was named by the model already.
    pub fn topic_named(&self, topic: &str) -> bool {
        self.kv_get(&named_key(&self.topic_root(topic))).is_some()
    }

    /// Names a thread topic from its summary, in one transaction: the title only when it comes from a stronger source
    /// than the topic's (a `summary` title also while the model hasn't named it yet), the project once, with the first
    /// summary-sourced title. The topic's root and the rev stamped, or `None` when nothing changed.
    pub fn name_topic(&self, topic: &str, n: &Naming) -> Result<Option<(String, i64)>> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        let root = resolve(&tx, topic);
        let row: Option<(String, String, String)> = tx
            .query_row("SELECT kind, title_src, title FROM topics WHERE id = ?1", [&root], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()?;
        let Some((kind, src, title)) = row else { return Ok(None) };
        if !matches!(kind.as_str(), "thread" | "small") {
            return Ok(None);
        }
        let named = tx.query_row("SELECT 1 FROM kv WHERE k = ?1", [named_key(&root)], |_| Ok(())).optional()?.is_some();
        let allowed = rank("summary") < rank(&src) || (src == "summary" && !named);
        if !allowed {
            return Ok(None);
        }
        let first = rank(&src) > rank("summary");
        let project = if first { n.project } else { None };
        let small = n.small && kind == "thread";
        let changed = title != n.title || first || small || project.is_some();
        if changed {
            tx.execute(
                "UPDATE topics SET title = ?2, title_src = 'summary', project = COALESCE(?3, project),
                        kind = CASE WHEN ?4 THEN 'small' ELSE kind END WHERE id = ?1",
                params![root, n.title, project, small],
            )?;
        }
        if n.llm {
            tx.execute("INSERT INTO kv(k, v) VALUES(?1, '1') ON CONFLICT(k) DO NOTHING", [named_key(&root)])?;
        }
        let rev = if changed { Some(bump(&tx, &root)?) } else { None };
        tx.commit()?;
        Ok(rev.map(|r| (root, r)))
    }

    /// Folds a thread topic into the one the model said it is the same as, when neither is small and they are still
    /// both thread topics. The surviving topic and the rev, or `None` when they don't merge.
    pub fn merge_same_as(&self, from: &str, into: &str) -> Result<Option<(String, i64)>> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        let (from, into) = (resolve(&tx, from), resolve(&tx, into));
        let threads: i64 = tx.query_row(
            "SELECT COUNT(*) FROM topics WHERE id IN (?1, ?2) AND kind = 'thread' AND merged_into IS NULL",
            params![from, into],
            |r| r.get(0),
        )?;
        if from == into || threads != 2 {
            return Ok(None);
        }
        let rev = merge_in(&tx, &from, &into)?;
        tx.execute("INSERT INTO kv(k, v) VALUES(?1, '1') ON CONFLICT(k) DO NOTHING", [named_key(&into)])?;
        tx.commit()?;
        Ok(rev.map(|r| (into, r)))
    }

    /// The thread topics a new topic may be the same as: not merged, not small, in the same project (or both with
    /// none), active in the last 14 days and already named, newest first, at most `limit`.
    pub fn name_candidates(
        &self,
        topic: &str,
        project: Option<&str>,
        since: i64,
        limit: usize,
    ) -> Vec<(String, String)> {
        let c = self.db.locked();
        let root = resolve(&c, topic);
        let run = || -> rusqlite::Result<Vec<(String, String)>> {
            let mut st = c.prepare(
                "SELECT id, title FROM topics
                 WHERE kind = 'thread' AND merged_into IS NULL AND id != ?1 AND updated_at >= ?2
                   AND title_src != 'fallback' AND project IS ?3
                 ORDER BY updated_at DESC LIMIT ?4",
            )?;
            st.query_map(params![root, since, project, i64::try_from(limit).unwrap_or(30)], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect()
        };
        run().unwrap_or_default()
    }

    /// A topic's project as stored.
    pub fn topic_project(&self, topic: &str) -> Option<String> {
        let c = self.db.locked();
        let root = resolve(&c, topic);
        c.query_row("SELECT project FROM topics WHERE id = ?1", [root], |r| r.get(0))
            .optional()
            .ok()
            .flatten()
            .flatten()
    }
}

const LEADS: &[&str] = &[
    "in this conversation, ",
    "in this thread, ",
    "this conversation ",
    "the conversation ",
    "this thread ",
    "the thread ",
    "the user ",
    "user ",
    "kai ",
    "the owner ",
];
const VERBS: &[&str] = &[
    "is asking about ",
    "is asking for ",
    "is asking to ",
    "is asking ",
    "asked about ",
    "asked for ",
    "asked to ",
    "asked ",
    "wants to ",
    "wanted to ",
    "wants ",
    "wanted ",
    "requested ",
    "is about ",
    "was about ",
    "covers ",
    "covered ",
    "discusses ",
    "discussed ",
];

/// The first words of a summary as a title: the lead ("The user asked to ...") stripped, cut at the first clause, at
/// most seven words. `None` when nothing is left.
pub fn short(summary: &str) -> Option<String> {
    let mut s = summary.trim().trim_start_matches(['#', '*', '>', '-', '"', '\'', ' ']);
    let lower = s.to_lowercase();
    // Only ASCII lead words are stripped, so the byte offsets of the lowercase copy hold for the original.
    if lower.len() == s.len() {
        for lead in LEADS {
            if lower.starts_with(lead) {
                s = &s[lead.len()..];
                break;
            }
        }
        let lower = s.to_lowercase();
        for verb in VERBS {
            if lower.starts_with(verb) {
                s = &s[verb.len()..];
                break;
            }
        }
    }
    let clause = s.split(['.', '!', '?', ',', ';', ':', '\n', '\u{2014}', '\u{3002}']).next().unwrap_or_default();
    let words: Vec<&str> = clause.split_whitespace().take(7).collect();
    let title = words.join(" ");
    let title = title.trim_matches(['"', '\'', '*', '`']).trim();
    capitalised(title)
}

/// The first sentence of a line, cleaned of markdown and links and cut near 80 characters; `None` under `min` chars.
pub fn first_sentence(text: &str, min: usize) -> Option<String> {
    let line = text.trim().lines().map(str::trim).find(|l| !l.is_empty())?;
    let line = line.trim_start_matches(['#', '*', '>', '-', ' ']);
    let mut end = line.len();
    let mut chars = line.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if matches!(c, '.' | '!' | '?') && chars.peek().is_none_or(|(_, n)| n.is_whitespace()) {
            end = i;
            break;
        }
    }
    let cleaned: Vec<&str> =
        line[..end].split_whitespace().filter(|w| !w.starts_with("http://") && !w.starts_with("https://")).collect();
    let mut out = cleaned.join(" ").replace(['`', '*'], "");
    if out.chars().count() > 80 {
        let cut: String = out.chars().take(80).collect();
        out = cut.rsplit_once(' ').map_or(cut.clone(), |(a, _)| a.to_owned());
    }
    (out.chars().count() >= min).then(|| capitalised(&out)).flatten()
}

fn capitalised(s: &str) -> Option<String> {
    let mut chars = s.chars();
    let first = chars.next()?;
    Some(first.to_uppercase().chain(chars).collect())
}
