//! The owner's Work page reads (designs/2026-11-29-work-topics, v52): `workItems` and `topicEntries`. Both are the
//! owner's alone: neither is on the member or bot lists, so `guard` and `bot_call` never reach this file. Reads only;
//! a read never makes a topic. The numbers come from `store::topic_reads`.

use super::str_arg;
use crate::hub::Hub;
use crate::store::{Entry, now_ms};
use anyhow::Result;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::ops::ControlFlow;

/// Topics quiet for longer than this are not listed, unless something waits on the owner in them.
const WINDOW_MS: i64 = 90 * 24 * 3600 * 1000;
/// An ask older than this stops being the owner's turn (`staleAsk`).
pub(crate) const ASK_FRESH_MS: i64 = 3 * 24 * 3600 * 1000;
/// The most entries one `topicEntries` page answers, and how many when asked for no number.
const MAX_PAGE: i64 = 500;
const DEFAULT_PAGE: i64 = 100;

pub(super) fn call(hub: &Hub, method: &str, b: Value) -> Result<ControlFlow<Value, Value>> {
    Ok(ControlFlow::Break(match method {
        "workItems" => work_items(hub, &b, now_ms())?,
        "topicEntries" => topic_entries(hub, &b)?,
        _ => return Ok(ControlFlow::Continue(b)),
    }))
}

/// The first sentence of `text` (up to a full stop followed by a space, or the first line), for a row's subtitle.
fn first_sentence(text: &str) -> String {
    let text = text.trim();
    let line = text.lines().next().unwrap_or_default();
    let end = line
        .char_indices()
        .find(|&(i, c)| matches!(c, '.' | '!' | '?') && line[i + c.len_utf8()..].starts_with(char::is_whitespace))
        .map_or(line.len(), |(i, c)| i + c.len_utf8());
    line[..end].trim().chars().take(200).collect()
}

fn entry_text(e: &Entry) -> String {
    e.data["text"].as_str().or_else(|| e.data["title"].as_str()).unwrap_or_default().trim().to_owned()
}

fn asks_owner(e: &Entry) -> bool {
    let t = entry_text(e);
    t.ends_with('?') || t.ends_with('\u{ff1f}')
}

/// One project's topics as `(has an ask, updatedAt, topic)`.
type Section = (Option<String>, Vec<(bool, i64, Value)>);

/// The Work page as of `now`.
pub(crate) fn work_items(hub: &Hub, b: &Value, now: i64) -> Result<Value> {
    // Read before the entries: an entry newer than rev only makes the app's own rev check win.
    let rev = hub.store.current_rev();
    let read = hub.store.work_read(now - WINDOW_MS)?;
    // A chat is a bot id; the filter takes that or the agent it belongs to.
    let agent_filter: Option<Vec<String>> = b["agent"].as_str().map(|a| {
        hub.store
            .bots()
            .unwrap_or_default()
            .into_iter()
            .filter(|r| r.config.id == a || r.config.hq_agent.as_deref() == Some(a))
            .map(|r| r.config.id)
            .collect()
    });
    let project_filter = b["project"].as_str();

    // Asks per topic: the open owner cards, and a question the agent left last in a lane the owner wrote in.
    let mut asks: HashMap<&str, Vec<&Entry>> = HashMap::new();
    for t in &read.card_asks {
        asks.entry(&t.topic).or_default().push(&t.entry);
    }
    for t in read.lane_tails.iter().filter(|t| t.entry.kind == "agent" && asks_owner(&t.entry)) {
        asks.entry(&t.topic).or_default().push(&t.entry);
    }

    let (mut runs_without_you, mut small) = (0, 0);
    let mut sections: Vec<Section> = vec![];
    for t in &read.topics {
        if t.kind == "small" {
            small += 1;
            continue;
        }
        if t.kai_count == 0 {
            if t.kind == "thread" {
                runs_without_you += 1;
            }
            continue;
        }
        if project_filter.is_some_and(|p| t.project.as_deref() != Some(p)) {
            continue;
        }
        if agent_filter.as_ref().is_some_and(|ids| !t.agents.iter().any(|a| ids.contains(a))) {
            continue;
        }
        let newest = asks.get(t.id.as_str()).and_then(|v| v.iter().max_by_key(|e| e.created_at));
        let (ask, stale) = match newest {
            Some(e) if now - e.created_at <= ASK_FRESH_MS => {
                let mut ask = json!({"text": entry_text(e), "entryId": e.id, "chat": e.bot_id});
                if let Some(th) = &e.thread_id {
                    ask["thread"] = th.as_str().into();
                }
                (Some(ask), None)
            }
            Some(e) => (None, Some(entry_text(e))),
            None => (None, None),
        };
        let mut topic = json!({
            "id": t.id, "kind": t.kind, "title": t.title, "agents": t.agents,
            "kaiCount": t.kai_count, "msgCount": t.msg_count, "threadCount": t.thread_count,
            "stops": t.stops.iter().map(|(n, state)| {
                let mut s = json!({"n": n});
                if let Some(state) = state {
                    s["state"] = state.as_str().into();
                }
                s
            }).collect::<Vec<_>>(),
            "updatedAt": t.updated_at,
        });
        if let Some(p) = &t.project {
            // hq names its projects by id.
            topic["project"] = json!({"id": p, "name": p});
        }
        let has_ask = ask.is_some();
        if let Some(ask) = ask {
            topic["ask"] = ask;
        }
        if let Some(s) = stale.filter(|s| !s.is_empty()) {
            topic["staleAsk"] = s.into();
        }
        if let Some(line) =
            read.newest_agent.get(&t.id).map(|e| first_sentence(&entry_text(e))).filter(|l| !l.is_empty())
        {
            topic["lastLine"] = line.into();
        }
        let at = if let Some(i) = sections.iter().position(|(p, _)| *p == t.project) {
            i
        } else {
            sections.push((t.project.clone(), vec![]));
            sections.len() - 1
        };
        sections[at].1.push((has_ask, t.updated_at, topic));
    }
    // Projects by their newest topic first, "Not in a project" last.
    sections.sort_by_key(|(p, topics)| (p.is_none(), std::cmp::Reverse(topics.iter().map(|t| t.1).max())));
    let sections: Vec<Value> = sections
        .into_iter()
        .map(|(project, mut topics)| {
            topics.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
            let project = project.map_or(Value::Null, |p| json!({"id": p, "name": p}));
            json!({"project": project, "topics": topics.into_iter().map(|t| t.2).collect::<Vec<_>>()})
        })
        .collect();
    Ok(json!({
        "sections": sections,
        "counts": {"agentRunsWithoutYou": runs_without_you, "smallChats": small},
        "rev": rev,
    }))
}

/// A page of the topic's entries across agents and threads, newest page first like `history` (oldest first within it).
fn topic_entries(hub: &Hub, b: &Value) -> Result<Value> {
    let root = hub.store.topic_root(str_arg(b, "topicId")?);
    let before = b["before"].as_i64().unwrap_or(i64::MAX);
    let limit = b["limit"].as_i64().unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE);
    let mut entries = hub.store.topic_entries(&root, before, limit)?;
    crate::hqmem::summary::hide_forgotten(&hub.store, &mut entries);
    Ok(json!({"entries": entries}))
}

#[cfg(test)]
mod tests;
