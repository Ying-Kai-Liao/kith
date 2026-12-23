//! One way for something a run made to reach someone who is not the owner: their own chat with the agent, added once
//! under a fixed id, with one push when it is new.
//!
//! It never falls back to another chat: what cannot reach its destination is dropped.

use crate::hub::Hub;
use crate::remote::push::{self, AlertKind};
use crate::store::{BotConfig, Entry, EntryKind, Lane};
use anyhow::{Context as _, Result};
use serde_json::Value;

/// Whom a delivery is for. A new destination is a new arm; nothing read from a run's file may pick one it does not name.
pub enum Dest {
    /// An invited person's own 1:1 chat with `agent`.
    Person { agent: String, person: String },
}

/// What is posted, once the chat it goes to is known.
pub struct Post {
    pub lane: Lane,
    pub kind: EntryKind,
    /// Its `text` is what the push says.
    pub data: Value,
    pub alert: AlertKind,
}

pub enum Sent {
    /// New: posted and pushed now.
    Added { chat: String, entry: Box<Entry> },
    /// Posted before (a retry, or a host restart): nothing was done.
    Already,
    /// `what` had nothing to post.
    Nothing,
    /// The share is gone: nothing was posted or pushed, and it never will be.
    Gone,
}

/// Posts what `what` makes under `id` in `dest`'s chat, making that chat as opening the agent in the app would.
/// `Err` is "try again": who may use the agent could not be asked, or the chat could not be made.
///
/// Blocking, from a thread of a Tokio runtime that is not running an async task.
pub fn deliver(
    hub: &Hub,
    dest: &Dest,
    id: &str,
    what: impl FnOnce(&BotConfig) -> Result<Option<Post>>,
) -> Result<Sent> {
    if hub.store.entry(id).is_some() {
        return Ok(Sent::Already);
    }
    let Dest::Person { agent, person } = dest;
    if !may_reach(hub, agent, person)? {
        tracing::info!(agent, id, "delivery dropped: the person may not use the agent");
        return Ok(Sent::Gone);
    }
    let Some(chat) = chat(hub, agent, person)? else {
        tracing::info!(agent, id, "delivery dropped: the agent is not set up on this computer");
        return Ok(Sent::Gone);
    };
    let Some(post) = what(&chat)? else { return Ok(Sent::Nothing) };
    let (entry, added) = hub.add_entry_once(id, &post.lane, post.kind, &post.data)?;
    if !added {
        return Ok(Sent::Already);
    }
    let body = post.data["text"].as_str().unwrap_or_default();
    push::notify(hub, &chat, None, &chat.name, body, post.alert);
    Ok(Sent::Added { chat: chat.id, entry: Box::new(entry) })
}

/// Whether the share is still there. A switch that stops their routines is not asked: what a run sent before it went off
/// is still theirs.
fn may_reach(hub: &Hub, agent: &str, person: &str) -> Result<bool> {
    #[cfg(test)]
    if let Some(pairs) = hub.store.kv_get("test_access") {
        return Ok(pairs.lines().any(|l| l == format!("{agent} {person}")));
    }
    let asked = tokio::runtime::Handle::try_current()
        .context("no runtime to ask who may use the agent")?
        .block_on(crate::api::roles::may_use_checked(person, agent));
    match asked {
        Some(yes) => Ok(yes),
        // Asked about nobody this computer knows (the owner's own id, a person long removed): there is no one to retry for.
        None if hub.store.person(person).is_none() => Ok(false),
        None => anyhow::bail!("couldn't ask who may use {agent}"),
    }
}

/// Their chat with the agent: the one they have, else the one opening the agent in the app would make.
fn chat(hub: &Hub, agent: &str, person: &str) -> Result<Option<BotConfig>> {
    let id = match crate::calls::chat_of(hub, agent, Some(person)) {
        Some(id) => id,
        None if crate::calls::chat_of(hub, agent, None).is_none() => return Ok(None),
        None => {
            let shared = hub.shared().context("the host is stopping")?;
            let made = crate::api::people::chat_with_now(&shared, person, agent)?;
            made["id"].as_str().context("the new chat has no id")?.to_owned()
        }
    };
    Ok(hub.store.bot(&id)?.map(|row| row.config))
}
