//! What GitHub says about the PRs the PR topics stand for (designs/2026-12-01-work-namer): title, branch and state
//! per `topic_prs` row, written by the refresher (`topics::prs`) in one transaction, and the family a run of PRs on
//! one branch stem folds into. Nothing here reaches GitHub; the facts come in as values.

use super::topics::{bump, make, merge_in, resolve};
use super::{Store, now_ms};
use crate::LockExt;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::BTreeMap;

/// Woken when a PR row is added, so the refresher looks 30 s later instead of at its next round.
pub static NEW_PR: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// PRs per GitHub call.
pub const PER_CALL: usize = 50;
/// PRs on one stem that make a family.
const FAMILY_AT: usize = 3;

/// What GitHub knows about one PR.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrFact {
    pub pr: i64,
    pub title: String,
    pub branch: String,
    /// `OPEN`, `CLOSED` or `MERGED`.
    pub state: String,
    pub merged_at: Option<i64>,
}

/// A topic the refresher changed: the apps are told with `rev`, and `merged_from` when it is a merge into `topic`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub topic: String,
    pub rev: i64,
    pub merged_from: Option<String>,
}

impl Store {
    /// The PRs to ask about, per `owner/repo` (a PR of a project without a GitHub remote is keyed by the project id
    /// and left out): those never checked or with no state yet, and the open ones. Merged and closed ones are final.
    pub fn pr_targets(&self) -> Vec<(String, Vec<i64>)> {
        let c = self.db.locked();
        let run = || -> rusqlite::Result<Vec<(String, i64)>> {
            let mut st = c.prepare(
                "SELECT repo, pr FROM topic_prs
                 WHERE repo LIKE '%/%' AND (state IS NULL OR state = 'OPEN' OR checked_at IS NULL)
                 ORDER BY COALESCE(checked_at, 0), pr",
            )?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
        };
        let mut by_repo: BTreeMap<String, Vec<i64>> = BTreeMap::new();
        for (repo, pr) in run().unwrap_or_default() {
            let prs = by_repo.entry(repo).or_default();
            if prs.len() < PER_CALL && !prs.contains(&pr) {
                prs.push(pr);
            }
        }
        by_repo.into_iter().collect()
    }

    /// Writes what GitHub answered for `repo` in one transaction: each PR's title, branch and state, the topic's title
    /// (source `pr`) while it is still the placeholder, a rev for each change an app must see, and the families.
    /// `missing` are PRs GitHub has no record of: checked, and not asked about again.
    pub fn apply_pr_facts(&self, repo: &str, facts: &[PrFact], missing: &[i64]) -> Result<Vec<Change>> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        let now = now_ms();
        let mut changes: Vec<Change> = vec![];
        let mut note = |changes: &mut Vec<Change>, topic: &str, rev: i64| match changes
            .iter_mut()
            .find(|c| c.topic == topic && c.merged_from.is_none())
        {
            Some(c) => c.rev = rev,
            None => changes.push(Change { topic: topic.to_owned(), rev, merged_from: None }),
        };
        for f in facts {
            let rows: Vec<(String, Option<String>)> = {
                let mut st = tx.prepare("SELECT topic, state FROM topic_prs WHERE repo = ?1 AND pr = ?2")?;
                st.query_map(params![repo, f.pr], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
            };
            for (topic, old_state) in rows {
                tx.execute(
                    "UPDATE topic_prs SET title = ?3, branch = ?4, state = ?5, merged_at = ?6, checked_at = ?7
                     WHERE topic = ?1 AND pr = ?2 AND repo = ?8",
                    params![topic, f.pr, f.title, f.branch, f.state, f.merged_at, now, repo],
                )?;
                let titled = !f.title.trim().is_empty()
                    && tx.execute(
                        "UPDATE topics SET title = ?2, title_src = 'pr' WHERE id = ?1 AND kind = 'pr' AND title_src = 'fallback'",
                        params![topic, f.title.trim()],
                    )? > 0;
                if titled || old_state.as_deref() != Some(f.state.as_str()) {
                    let root = resolve(&tx, &topic);
                    let rev = bump(&tx, &topic)?;
                    note(&mut changes, &topic, rev);
                    if root != topic {
                        let rev = bump(&tx, &root)?;
                        note(&mut changes, &root, rev);
                    }
                }
            }
        }
        for pr in missing {
            tx.execute(
                "UPDATE topic_prs SET state = 'MISSING', checked_at = ?3 WHERE repo = ?1 AND pr = ?2",
                params![repo, pr, now],
            )?;
        }
        families(&tx, repo, now, &mut changes)?;
        tx.commit()?;
        Ok(changes)
    }
}

/// Words that start many unrelated branches: never a stem.
const NOT_STEMS: &[&str] = &["batch", "worktree", "dependabot", "renovate", "release", "main", "master", "hotfix"];

/// The branch's stem: prefix (`flow/`) and date and number tokens dropped, the first two words left. `None` for a
/// batch (by its name or its title) and for a branch with fewer than two words.
pub fn stem(branch: &str, title: &str) -> Option<String> {
    if title.to_lowercase().contains("flow batch") {
        return None;
    }
    let name = branch.split_once('/').map_or(branch, |(_, rest)| rest).to_lowercase();
    let words: Vec<&str> =
        name.split(['-', '_', '/']).filter(|w| !w.is_empty() && !w.chars().all(|c| c.is_ascii_digit())).collect();
    if words.len() < 2 || NOT_STEMS.contains(&words[0]) {
        return None;
    }
    Some(format!("{}-{}", words[0], words[1]))
}

/// At the third PR topic on one repo and stem a family topic (`fam:<repo>:<stem>`) is made and each folds into it;
/// later PRs of that stem fold in on their first refresh. Batches and project-keyed PRs never join.
fn families(c: &Connection, repo: &str, now: i64, changes: &mut Vec<Change>) -> Result<()> {
    let mut by_stem: BTreeMap<String, Vec<String>> = BTreeMap::new();
    {
        let mut st = c.prepare(
            "SELECT tp.topic, tp.branch, COALESCE(tp.title, '') FROM topic_prs tp JOIN topics t ON t.id = tp.topic
             WHERE tp.repo = ?1 AND tp.branch IS NOT NULL AND t.kind = 'pr' AND t.key LIKE 'pr:%'
             ORDER BY tp.pr",
        )?;
        let rows =
            st.query_map([repo], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
        for row in rows {
            let (topic, branch, title) = row?;
            if let Some(stem) = stem(&branch, &title) {
                let members = by_stem.entry(stem).or_default();
                if !members.contains(&topic) {
                    members.push(topic);
                }
            }
        }
    }
    for (stem, members) in by_stem {
        let key = format!("fam:{repo}:{stem}");
        let existing: Option<String> =
            c.query_row("SELECT id FROM topics WHERE key = ?1", [&key], |r| r.get(0)).optional()?;
        let fam = match existing {
            Some(f) => resolve(c, &f),
            None if members.len() >= FAMILY_AT => {
                let project: Option<String> = c
                    .query_row("SELECT project FROM topics WHERE id = ?1", [&members[0]], |r| r.get(0))
                    .optional()?
                    .flatten();
                let id = make(c, "pr", Some(&key), &stem.replace('-', " "), project.as_deref(), now)?;
                c.execute("UPDATE topics SET title_src = 'pr' WHERE id = ?1", [&id])?;
                id
            }
            None => continue,
        };
        for m in members {
            if resolve(c, &m) != fam
                && let Some(rev) = merge_in(c, &m, &fam)?
            {
                changes.push(Change { topic: fam.clone(), rev, merged_from: Some(m) });
            }
        }
    }
    Ok(())
}
