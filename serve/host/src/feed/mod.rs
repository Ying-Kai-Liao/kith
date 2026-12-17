//! The owner's Feed (designs/2026-11-24-app-to-design/phase2-feed): cards about what the agents did. `put_post` is the
//! one door every writer goes through; the rules that fold a new fact into an old card are in `fold`, and the row
//! itself is written by `Store::put_post`, in one transaction that also takes the shared rev. No post names an
//! invitee's chat and no post event reaches a member or a bot (`api::roles`); a member reads the posts of her rooms
//! through `member::page` (`memberFeed`), cut to a card's face.

mod agent;
pub mod fold;
pub mod host;
pub mod like;
pub mod member;
pub mod route;
pub mod shot;
pub mod topics;

pub use agent::agent_post;

use crate::LockExt;
use crate::hub::Hub;
use crate::store::{Lane, Post};
use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Mutex;

/// Who wrote the post: an agent through its tool, or the host from a fact it already knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Agent,
    #[allow(dead_code, reason = "the host writers (F3) are the callers")]
    Host,
}

impl By {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Host => "host",
        }
    }
}

/// How a fact folds into what is already shown (section 3 of the design). The key of the row comes from this and the
/// agent, never from a caller, so an agent can't fold into another agent's card.
#[derive(Clone, Debug)]
pub enum Fold {
    /// A merged PR (`repo#n`), set into the day's card of the merging agent.
    Merges { pr: String, title: String },
    /// A run of a routine: `key` is its id, or `job:<job>`. `ok` is whether the run worked.
    #[allow(dead_code, reason = "the host writers (F3) are the callers")]
    Routine { key: String, ok: bool },
    /// A page an agent shared: `name` is the file name, `version` the sha256 of the html.
    Page { name: String, version: String },
    /// An agent's own post. With `fold` it replaces its earlier post of that name; without, it is a new card.
    Tool { fold: Option<String> },
}

/// The chat a post points back at: "open in chat" and the reply box go there.
#[derive(Clone, Debug)]
pub struct PostSource {
    pub chat: String,
    pub thread: Option<String>,
    pub entry: Option<String>,
}

/// One fact to show. `title` and `line` of a merges post are worked out by the fold from the PRs.
#[derive(Clone, Debug)]
pub struct PostWrite {
    pub fold: Fold,
    pub agent: String,
    pub kind: String,
    pub title: String,
    pub line: String,
    pub attachment: Option<Value>,
    pub source: PostSource,
    pub by: By,
    /// When the fact happened (merge time, run end, file time): the fold's order, never "now".
    pub fact_at: i64,
    /// The fact's own id (run id, `repo#n`, file sha): the tie-break and what makes a repeat a no-op.
    pub fact_id: String,
    /// A tool write's topic revision the agent read (`feedTopics`' `contentRev`): older than the row's, the write is refused.
    pub basis: Option<i64>,
    /// When the topic ends by itself (ms): a tool write's, replacing the row's.
    pub until: Option<i64>,
}

/// The event a changed post goes out as: live to every stream, of which only the owner's gets it (`api::roles`).
pub fn event(p: &Post) -> Value {
    json!({"type": "post", "rev": p.rev, "post": p.json()})
}

/// Folds one fact into the Feed and tells the owner's apps when a card changed. `None` is a repeat or a late fact the
/// rules keep out: no rev, no event. Under `emit_lock`, so events leave in rev order.
pub fn put_post(hub: &Hub, w: &PostWrite) -> Result<Option<Post>> {
    let _g = hub.emit_lock.locked();
    let post = hub.store.put_post(w)?;
    if let Some(p) = &post {
        let _ = hub.events.send(event(p));
        shot::enqueue(hub, p);
    }
    Ok(post)
}

/// Post ids waiting for a message, each with when it was made.
type Waiting = Vec<(String, i64)>;

/// Posts an owner run made before its turn's reply existed, by the lane of the run (chat, thread): the turn's end
/// points them at the reply (`point_at_reply`). Each remembers when it was made, so a post of a run that no turn of
/// this lane ends (it is dropped at the next turn's end) never points at an unrelated reply.
#[derive(Default)]
pub struct Fills {
    lanes: Mutex<HashMap<Lane, Waiting>>,
    /// Posts of runs that are no turn of a chat (a scheduled job or run-now job the core fires and the host starts
    /// detached): by chat and agent. Their message comes through the run outbox (`point_detached`).
    detached: Mutex<HashMap<(String, String), Waiting>>,
}

fn lane(chat: &str, thread: Option<&str>) -> Lane {
    Lane { chat: chat.to_owned(), thread: thread.map(str::to_owned) }
}

impl Fills {
    pub fn add(&self, chat: &str, thread: Option<&str>, post: &str, at: i64) {
        self.lanes.locked().entry(lane(chat, thread)).or_default().push((post.to_owned(), at));
    }

    pub fn add_detached(&self, chat: &str, agent: &str, post: &str, at: i64) {
        let key = (chat.to_owned(), agent.to_owned());
        self.detached.locked().entry(key).or_default().push((post.to_owned(), at));
    }

    /// What `agent` posted in `chat` at or after `since`; everything older is forgotten with it.
    fn take_detached(&self, chat: &str, agent: &str, since: i64) -> Vec<String> {
        let all = self.detached.locked().remove(&(chat.to_owned(), agent.to_owned())).unwrap_or_default();
        all.into_iter().filter(|(_, at)| *at >= since).map(|(id, _)| id).collect()
    }

    /// Everything waiting on the lane is dropped; only what was made at or after `since` (the turn's start) is returned.
    fn take(&self, chat: &str, thread: Option<&str>, since: i64) -> Vec<String> {
        let all = self.lanes.locked().remove(&lane(chat, thread)).unwrap_or_default();
        all.into_iter().filter(|(_, at)| *at >= since).map(|(id, _)| id).collect()
    }
}

/// A turn of `chat`/`thread` that began at `since` has ended: the posts its run made point at `entry` (its reply, or the
/// message that started it when it made none; `None` leaves them as they are). Each change is a new rev and a `post`
/// event, so a phone that has the card gets the message to land on.
pub fn point_at_reply(hub: &Hub, chat: &str, thread: Option<&str>, since: i64, entry: Option<&str>) {
    let ids = hub.post_fills.take(chat, thread, since);
    point(hub, chat, thread, ids, entry);
}

/// A scheduled run's message landed in `chat` (the run outbox, `entry`, made at `at`): what `agent` posted from a
/// detached run in the half hour before points at it. A run that posts after its message stays as it is.
#[cfg(test)]
pub fn point_detached(hub: &Hub, chat: &str, agent: &str, at: i64, entry: &str) {
    point_detached_in(hub, chat, None, agent, at, entry);
}

/// [`point_detached`] for a reply that landed in a thread of the chat (a fired follow-up's).
pub fn point_detached_in(hub: &Hub, chat: &str, thread: Option<&str>, agent: &str, at: i64, entry: &str) {
    let ids = hub.post_fills.take_detached(chat, agent, at - DETACHED_WINDOW_MS);
    point(hub, chat, thread, ids, Some(entry));
}

const DETACHED_WINDOW_MS: i64 = 30 * 60 * 1000;

fn point(hub: &Hub, chat: &str, thread: Option<&str>, ids: Vec<String>, entry: Option<&str>) {
    let Some(entry) = entry else { return };
    for id in ids {
        let _g = hub.emit_lock.locked();
        match hub.store.set_post_entry(&id, chat, thread, entry) {
            Ok(Some(p)) => {
                let _ = hub.events.send(event(&p));
            }
            Ok(None) => {}
            Err(e) => tracing::warn!(post = %id, "the post could not be pointed at the reply: {e:#}"),
        }
    }
}

/// Hides a post, or brings it back. Quiet when it already is as asked.
pub fn hide_post(hub: &Hub, id: &str, hidden: bool) -> Result<Post> {
    let _g = hub.emit_lock.locked();
    let (post, changed) = hub.store.set_post_hidden(id, hidden)?.ok_or_else(|| anyhow!("unknown post"))?;
    if changed {
        let _ = hub.events.send(event(&post));
    }
    Ok(post)
}

/// A page's picture, for the version it was taken of. Dropped when the page has moved on (I5).
pub fn put_shot(hub: &Hub, id: &str, version: &str, shot: Option<Value>) -> Result<Option<Post>> {
    let _g = hub.emit_lock.locked();
    let post = hub.store.put_post_shot(id, version, shot)?;
    if let Some(p) = &post {
        let _ = hub.events.send(event(p));
    }
    Ok(post)
}

#[cfg(test)]
mod tests;
