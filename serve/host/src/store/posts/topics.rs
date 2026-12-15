//! An agent's Feed topics: its `tool:<agent>:<slug>` rows (the fold slug is the topic id, `feed::fold::key`). Reading them
//! and ending one touch no rev and no event: what an app shows of a card does not change with it (the card stays in the
//! Feed as history), so only the agent sees `ended` and `life`, through `feedTopics`.

use super::{POST_COLS, Post, Store, row_post};
use crate::LockExt;
use anyhow::Result;
use rusqlite::{OptionalExtension, params};

/// How an end came out.
#[derive(Debug, PartialEq)]
pub enum Ended {
    /// No such topic of this agent.
    Unknown,
    /// It was over already (ended before, or its `until` has passed): nothing changed.
    Already(Post),
    /// It is ended now.
    Done(Post),
}

/// The key of `agent`'s topic.
pub fn topic_key(agent: &str, topic: &str) -> String {
    format!("tool:{agent}:{topic}")
}

/// The slug a key carries for `agent`, when it is a topic: a post made with no fold has a key of its own (32 hex digits),
/// which is no topic, and a room run's fold (`r<8 hex>-<fold>`, `feed::agent::room_fold`) is the room's card, which a
/// guest steered: the owner's runs neither read nor end it as their own topic.
pub fn topic_of<'a>(agent: &str, key: &'a str) -> Option<&'a str> {
    let slug = key.strip_prefix("tool:")?.strip_prefix(agent)?.strip_prefix(':')?;
    let anonymous = slug.len() == 32 && slug.bytes().all(|b| b.is_ascii_hexdigit());
    (!slug.is_empty() && !anonymous && !room_folded(slug)).then_some(slug)
}

/// Whether `slug` has the shape `feed::agent::room_fold` gives a room run's fold.
fn room_folded(slug: &str) -> bool {
    let b = slug.as_bytes();
    b.len() > 10 && b[0] == b'r' && b[9] == b'-' && b[1..9].iter().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

impl Store {
    /// Ends `agent`'s topic `topic` at `now`. A topic that is over (by an earlier end or by its `until`) or not there
    /// answers so and changes nothing; a room's card (`topic_of`) is not there.
    pub fn end_topic(&self, agent: &str, topic: &str, now: i64) -> Result<Ended> {
        let key = topic_key(agent, topic);
        if topic_of(agent, &key).is_none() {
            return Ok(Ended::Unknown);
        }
        let c = self.db.locked();
        let tx = c.unchecked_transaction()?;
        let Some(mut p) =
            tx.query_row(&format!("SELECT {POST_COLS} FROM posts WHERE fold_key = ?1"), [&key], row_post).optional()?
        else {
            return Ok(Ended::Unknown);
        };
        if p.ended_by(now).is_some() {
            return Ok(Ended::Already(p));
        }
        tx.execute("UPDATE posts SET ended_at = ?2 WHERE id = ?1", params![p.id, now])?;
        tx.commit()?;
        p.ended_at = Some(now);
        Ok(Ended::Done(p))
    }

    /// `agent`'s topics that are open at `now`, or that ended at or after `since`; newest write first. Another agent's
    /// rows are never in it: the key carries the agent.
    pub fn agent_topics(&self, agent: &str, now: i64, since: i64) -> Result<Vec<Post>> {
        let c = self.db.locked();
        let prefix = topic_key(agent, "");
        // `until` is judged below, not in SQL, so one rule (`Post::ended_by`) decides what is over.
        let mut st = c.prepare(&format!(
            "SELECT {POST_COLS} FROM posts WHERE substr(fold_key, 1, length(?1)) = ?1
                AND (ended_at IS NULL OR ended_at >= ?2) ORDER BY updated_at DESC, rev DESC"
        ))?;
        let rows = st.query_map(params![prefix, since], row_post)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .filter(|p| topic_of(agent, &p.fold_key).is_some())
            .filter(|p| p.ended_by(now).is_none_or(|at| at >= since))
            .collect())
    }
}
