//! Which topic an entry belongs to (designs/2026-11-29-work-topics, v52), decided in the store's own insert so every
//! writer gets it, from host facts only: who prompted it (`data.prompter`), its lane, the thread's topic so far and the
//! topic of the turn that is running. It never calls out (no GitHub, no model): names and PR titles come later.
//!
//! Rules, in order, for a prompt (a `user` line):
//! 1. a schedule's prompt goes to its job's topic (`job:<agent>:<job>`, one per job);
//! 2. a machine prompt (a manager's brief, an agent's ask) that names a PR goes to that PR's topic
//!    (`pr:<repo>#<n>`), except in a thread the owner started, where a PR number never moves a message;
//! 3. otherwise it stays in its thread's topic, a new thread topic when the thread has none (a task thread is the
//!    thread boundary, `chat::tasks`);
//! 4. a main-lane prompt outside a task, from a sender other than the app, starts a topic of its own and later ones from
//!    the same sender continue it while within the task idle time. The owner's own main-lane words outside a task are in no topic.
//!
//! What the agent writes follows the turn: the running turn's topic (`hint`), else the thread's. Invitee chats, bot
//! guests' chats and rooms never get a topic.

use super::topic_names::{agent_title, name_topic, prompt_title};
use super::topics::{make, resolve, thread_topic_in};
use super::{BotConfig, EntryKind, Lane, Store};
use crate::LockExt;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

/// The topic for the entry `id` about to be written in `lane`, `None` when it belongs to none.
pub(super) fn assign(
    c: &Connection,
    id: &str,
    lane: &Lane,
    kind: EntryKind,
    data: &Value,
    hint: Option<&str>,
    now: i64,
) -> Result<Option<String>> {
    let Some(cfg) = bot_config(c, &lane.chat) else { return Ok(None) };
    if cfg.person.is_some() || cfg.is_group() {
        return Ok(None);
    }
    let topic = if kind == EntryKind::User {
        prompt_topic(c, id, lane, &cfg, data, hint, now)?
    } else {
        // The turn that is running decides, so a prompt that lands meanwhile can't pull its remaining replies.
        match hint {
            Some(h) => Some(resolve(c, h)),
            None => lane.thread.as_deref().and_then(|t| thread_topic_in(c, &lane.chat, t)),
        }
    };
    if let Some(t) = &topic {
        // A first agent line names a topic that has no better title yet.
        if kind == EntryKind::Agent
            && let Some(title) = data["text"].as_str().and_then(agent_title)
        {
            name_topic(c, t, &title, "agent", now)?;
        }
        c.execute("UPDATE topics SET updated_at = MAX(updated_at, ?2) WHERE id = ?1", params![t, now])?;
    }
    Ok(topic)
}

pub(super) fn bot_config(c: &Connection, bot: &str) -> Option<BotConfig> {
    let config: String =
        c.query_row("SELECT config FROM bots WHERE id = ?1 AND deleted = 0", [bot], |r| r.get(0)).optional().ok()??;
    serde_json::from_str(&config).ok()
}

/// The topic of a prompt, and the thread it opens or sits in made to say so: an imported terminal session has no actor
/// turn, so its replies fall back to the thread's topic, which must be whatever its prompts got.
fn prompt_topic(
    c: &Connection,
    id: &str,
    lane: &Lane,
    cfg: &BotConfig,
    data: &Value,
    hint: Option<&str>,
    now: i64,
) -> Result<Option<String>> {
    // A task the owner starts from a room (`Store::room_send_origin`) is written into that room's topic.
    let topic = match hint {
        Some(h) if lane.thread.is_none() && data["task"] == true => Some(resolve(c, h)),
        _ => decide(c, id, lane, cfg, data, now)?,
    };
    if let Some(t) = &topic {
        // A thread's id is its root's id: a main-lane prompt's own entry id when it has not got a thread yet.
        let root = lane.thread.as_deref().unwrap_or(id);
        if thread_topic_in(c, &lane.chat, root).as_deref() != Some(t.as_str()) {
            c.execute(
                "INSERT INTO thread_topics(bot, thread, topic) VALUES(?1, ?2, ?3)
                 ON CONFLICT(bot, thread) DO UPDATE SET topic = excluded.topic",
                params![lane.chat, root, t],
            )?;
        }
    }
    Ok(topic)
}

fn decide(c: &Connection, id: &str, lane: &Lane, cfg: &BotConfig, data: &Value, now: i64) -> Result<Option<String>> {
    // A line nobody stamped (an internal write) is in no topic.
    let Some(who) = data["prompter"]["kind"].as_str() else { return Ok(None) };
    let name = data["prompter"]["name"].as_str().unwrap_or_default();
    let owner = matches!(who, "app" | "terminal");
    let project =
        || crate::agent::project::guess(data["text"].as_str().unwrap_or_default()).or_else(|| cfg.project.clone());
    // The thread: a thread's own id, or a task root's own id (it has none yet).
    let thread = lane.thread.clone().or_else(|| (data["task"] == true).then(|| id.to_owned()));
    let current = thread.as_deref().and_then(|t| thread_topic_in(c, &lane.chat, t));

    if who == "schedule" && !name.is_empty() {
        let agent = cfg.hq_agent.as_deref().unwrap_or(&lane.chat);
        return make(c, "schedule", Some(&format!("job:{agent}:{name}")), name, None, now).map(Some);
    }
    if matches!(who, "manager" | "agent")
        && let Some((repo, n)) = pr_named(c, lane, cfg, data["text"].as_str().unwrap_or_default())
        && !current.as_deref().is_some_and(|t| owner_wrote_in(c, t))
    {
        let topic = make(c, "pr", Some(&format!("pr:{repo}#{n}")), &format!("PR #{n}"), project().as_deref(), now)?;
        c.execute(
            "INSERT OR IGNORE INTO topic_prs(topic, repo, pr) VALUES(?1, ?2, ?3)",
            params![topic, repo, i64::try_from(n).unwrap_or(i64::MAX)],
        )?;
        return Ok(Some(topic));
    }
    if let Some(thread) = thread {
        // The owner writing in a schedule's thread is a conversation of his own, not another run of the job.
        let reusable = current.clone().filter(|t| !(owner && kind_of(c, t).as_deref() == Some("schedule")));
        if let Some(t) = reusable {
            return Ok(Some(t));
        }
        let topic = new_chat(c, project().as_deref(), owner, data, now)?;
        if current.is_some() {
            return Ok(Some(topic));
        }
        c.execute(
            "INSERT OR IGNORE INTO thread_topics(bot, thread, topic) VALUES(?1, ?2, ?3)",
            params![lane.chat, thread, topic],
        )?;
        // The row that won (a concurrent insert for the same thread) is the thread's.
        return Ok(thread_topic_in(c, &lane.chat, &thread));
    }
    if owner {
        return Ok(None);
    }
    // A main-lane prompt from another sender: its own topic, continued by the same sender while it is going on.
    let last: Option<(String, i64)> = c
        .query_row(
            "SELECT topic_id, created_at FROM entries
             WHERE bot_id = ?1 AND thread_id IS NULL AND kind = 'user' AND topic_id IS NOT NULL
               AND json_extract(data, '$.prompter.kind') = ?2
               AND COALESCE(json_extract(data, '$.prompter.name'), '') = ?3
             ORDER BY seq DESC LIMIT 1",
            params![lane.chat, who, name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((topic, at)) = last
        && crate::chat::tasks::still_going(at, now)
    {
        return Ok(Some(resolve(c, &topic)));
    }
    new_chat(c, project().as_deref(), owner, data, now).map(Some)
}

/// A new thread topic: "Chat" until a better name comes, or the first sentence of a machine prompt that says enough.
/// The owner's own words never name it as typed.
fn new_chat(c: &Connection, project: Option<&str>, owner: bool, data: &Value, now: i64) -> Result<String> {
    let topic = make(c, "thread", None, "Chat", project, now)?;
    if !owner && let Some(title) = data["text"].as_str().and_then(prompt_title) {
        name_topic(c, &topic, &title, "prompt", now)?;
    }
    Ok(topic)
}

fn kind_of(c: &Connection, topic: &str) -> Option<String> {
    c.query_row("SELECT kind FROM topics WHERE id = ?1", [topic], |r| r.get(0)).optional().ok().flatten()
}

/// Whether the owner (app or terminal) wrote in topic `t`, or in one merged into it: a thread they started is theirs, a
/// PR number in it moves nothing.
fn owner_wrote_in(c: &Connection, t: &str) -> bool {
    c.query_row(
        "SELECT 1 FROM entries WHERE topic_id IN (SELECT id FROM topics WHERE id = ?1 OR merged_into = ?1)
           AND kind = 'user'
           AND json_extract(data, '$.prompter.kind') IN ('app', 'terminal') LIMIT 1",
        [t],
        |_| Ok(()),
    )
    .optional()
    .ok()
    .flatten()
    .is_some()
}

/// The PR a machine prompt names, as `(repo, number)`: the repo from a GitHub URL in the text, else the lane's project,
/// else the agent's, as the `owner/repo` of its remote when hq knows one (so a URL and a bare `#12` key one topic) and
/// the project id when not. No repo, no match.
fn pr_named(c: &Connection, lane: &Lane, cfg: &BotConfig, text: &str) -> Option<(String, u64)> {
    if let Some(i) = text.find("github.com/") {
        let mut parts = text[i + "github.com/".len()..].split('/');
        let (owner, repo, pull, n) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
        if pull == "pull"
            && let Some(n) = leading_number(n)
        {
            return Some((format!("{owner}/{repo}").to_lowercase(), n));
        }
    }
    let n = number_after(text, "pull/")
        .or_else(|| number_after(&text.to_lowercase(), "pr #"))
        .or_else(|| number_after(&text.to_lowercase(), "pr "))
        .or_else(|| number_after_min(text, "#", 3))?;
    let lane_project: Option<String> = c
        .query_row("SELECT v FROM kv WHERE k = ?1", [format!("thread-project:{}", lane.key())], |r| {
            r.get::<_, String>(0)
        })
        .optional()
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_str::<Value>(&v).ok())
        .and_then(|v| v["projects"][0].as_str().map(str::to_owned));
    let project = lane_project.or_else(|| cfg.project.clone())?;
    Some((crate::agent::project::repo_of(&project).unwrap_or(project), n))
}

fn leading_number(s: &str) -> Option<u64> {
    let digits: String = s.chars().take_while(char::is_ascii_digit).collect();
    (!digits.is_empty() && digits.len() <= 7).then(|| digits.parse().ok())?
}

fn number_after(text: &str, marker: &str) -> Option<u64> {
    number_after_min(text, marker, 1)
}

/// The number after `marker` with at least `min` digits: a bare `#1 priority` is not a PR.
fn number_after_min(text: &str, marker: &str, min: usize) -> Option<u64> {
    text.match_indices(marker)
        .find_map(|(i, _)| leading_number(&text[i + marker.len()..]).filter(|n| n.to_string().len() >= min))
}

impl Store {
    /// Where a message the owner sends from a room goes: the topic and aside mark of the thread (`bot`, `root`) the room
    /// shows. The topic is the host's own fact (`thread_topics`, through merges); the mark is that of the root, or of
    /// any line in the topic, so the new thread stays out of the main chat wherever the room's talk is. Refused unless
    /// the root is a thread root of an owner's agent chat that has a topic.
    pub fn room_send_origin(&self, bot: &str, root: &str) -> Result<(String, bool)> {
        let c = self.db.locked();
        let cfg = bot_config(&c, bot).ok_or_else(|| anyhow::anyhow!("unknown thread"))?;
        anyhow::ensure!(cfg.person.is_none() && !cfg.is_group() && cfg.hq_agent.is_some(), "not an agent's thread");
        let row: Option<(i64, Option<String>)> = c
            .query_row("SELECT aside, thread_id FROM entries WHERE id = ?1 AND bot_id = ?2", [root, bot], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?;
        let (aside, thread) = row.ok_or_else(|| anyhow::anyhow!("unknown thread"))?;
        anyhow::ensure!(thread.is_none(), "that is not a thread's root");
        let topic = thread_topic_in(&c, bot, root).ok_or_else(|| anyhow::anyhow!("that thread has no topic"))?;
        let any_aside = aside != 0
            || c.query_row(
                "SELECT 1 FROM entries WHERE aside = 1
                   AND topic_id IN (SELECT id FROM topics WHERE id = ?1 OR merged_into = ?1) LIMIT 1",
                [&topic],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        Ok((topic, any_aside))
    }
}
