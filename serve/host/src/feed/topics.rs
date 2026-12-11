//! `feedTopics` and `feedEnd`, an agent's way to read, and to end, its own Feed topics (design `proactive-feed.md` 2 and 3).
//! A topic is a `tool:<agent>:<slug>` row; the agent comes from the token, never from the request, so one agent can never
//! see or end another's. They are the owner run's alone: the run socket's arms (`runauth`) refuse every other token, and
//! the check is made again here. Neither takes a rev or sends an event: an app shows the card the same either way.

use crate::hub::Hub;
use crate::runauth::{RunIdentity, TokenScope};
use crate::store::{Ended, Post, now_ms, topic_of};
use serde_json::{Value, json};

/// A topic that ended is still listed this long, so an agent that comes back a few days later sees how it ended.
const ENDED_KEPT_MS: i64 = 14 * 24 * 3600 * 1000;

fn owner_only(who: &RunIdentity) -> Option<Value> {
    (who.scope != TokenScope::OwnerAsk).then(|| json!({"ok": false, "error": "not authorized"}))
}

fn topic_json(p: &Post, topic: &str, now: i64) -> Value {
    let ended_at = p.ended_by(now);
    let mut v = json!({
        "topic": topic, "title": p.title, "line": p.line, "kind": p.kind, "contentRev": p.content_rev, "life": p.life,
        "ended": ended_at.is_some(), "endedAt": ended_at, "until": p.until_at, "hidden": p.hidden_at.is_some(),
        "liked": p.liked_at.is_some(), "updatedAt": p.updated_at,
    });
    if let Some(a) = &p.attachment {
        v["attachment"] = a.clone();
    }
    v
}

/// The calling agent's open topics, and those that ended in the last 14 days: `{ok, topics: [..]}`.
pub fn topics(hub: &Hub, who: &RunIdentity) -> Value {
    if let Some(no) = owner_only(who) {
        return no;
    }
    let now = now_ms();
    match hub.store.agent_topics(&who.agent, now, now - ENDED_KEPT_MS) {
        Ok(rows) => {
            let list: Vec<Value> =
                rows.iter().filter_map(|p| Some(topic_json(p, topic_of(&who.agent, &p.fold_key)?, now))).collect();
            json!({"ok": true, "topics": list})
        }
        Err(e) => {
            let why = format!("{e:#}");
            json!({"ok": false, "error": why, "message": why})
        }
    }
}

/// Ends the calling agent's topic `topic`. A topic that is not there, or is over already, is answered plainly (`ended:
/// false`), not as an error: ending is what the agent wants, and it is so.
pub fn end(hub: &Hub, who: &RunIdentity, topic: &str) -> Value {
    if let Some(no) = owner_only(who) {
        return no;
    }
    if !super::fold::is_slug(topic) {
        let why = "topic is a slug of a-z, 0-9 and -, at most 40 characters";
        return json!({"ok": false, "error": why, "message": why});
    }
    match hub.store.end_topic(&who.agent, topic, now_ms()) {
        Ok(Ended::Done(_)) => {
            json!({"ok": true, "ended": true, "message": format!("Ended the topic {topic}. It stays in the Feed as history; a new post under it starts it again.")})
        }
        Ok(Ended::Already(_)) => {
            json!({"ok": true, "ended": false, "message": format!("The topic {topic} was already ended: nothing changed.")})
        }
        Ok(Ended::Unknown) => {
            json!({"ok": true, "ended": false, "message": format!("You have no topic {topic}: nothing to end.")})
        }
        Err(e) => {
            let why = format!("{e:#}");
            json!({"ok": false, "error": why, "message": why})
        }
    }
}

#[cfg(test)]
mod tests;
