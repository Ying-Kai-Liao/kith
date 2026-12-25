//! One way for something a run made to reach someone who is not the owner: their own chat with the agent, added once
//! under a fixed id, with one push when it is new. And one way for a group routine's failure or skip to reach the owner in
//! the room it belongs to ([`Dest::Room`]).
//!
//! It never falls back to another chat: what cannot reach its destination is dropped.
//!
//! A person's job belongs to one numbered share of the agent. What it made is delivered only while the core says that
//! share still stands, so nothing of an ended share arrives after the agent is shared again, or through a share with
//! everyone. When the core can't be asked, the item waits.

use crate::hub::Hub;
use crate::remote::push::{self, AlertKind};
use crate::store::{BotConfig, Entry, EntryKind, Lane};
use anyhow::{Context as _, Result};
use serde_json::Value;

/// Whom a delivery is for. A new destination is a new arm; nothing read from a run's file may pick one it does not name.
pub enum Dest {
    /// An invited person's own 1:1 chat with `agent`. `share` is the number of the share the job was asked under; `None`
    /// for a job with none (one the owner made for them).
    Person { agent: String, person: String, share: Option<i64> },
    /// A group room's own chat, as a line only the owner sees: added unstamped (no `origin_gen`), which no person in the
    /// room is shown, and alerted to the room's chat, which only his devices get (`remote::push`). What a group routine did
    /// not do (failed, skipped, interrupted), told to him once. Built only by `room_routines`, never from a run's file:
    /// `run_outbox` builds `Person` alone and refuses a run file that names a room. `agent` is the bot that ran, if one did.
    Room { room: String, agent: Option<String> },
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
    let (agent, person, share) = match dest {
        Dest::Person { agent, person, share } => (agent, person, share),
        Dest::Room { room, agent } => return to_room(hub, room, agent.as_deref(), id, what),
    };
    // A renamed person is one person: their chat keeps the id this host knew first, a job may name a later one.
    let ids = ids(hub, person)?;
    if !may_reach(hub, agent, person, &ids)? {
        tracing::info!(agent, id, "delivery dropped: the person may not use the agent");
        return Ok(Sent::Gone);
    }
    // Asked before the chat is looked up or made: an ended share makes none.
    if let Some(share) = *share
        && !share_stands(hub, agent, person, share)?
    {
        tracing::info!(agent, id, share, "delivery dropped: the share the job was asked under has ended");
        return Ok(Sent::Gone);
    }
    let Some(chat) = chat(hub, agent, &ids)? else {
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

/// [`Dest::Room`]: the room must still be a live room, and the post must be in its own chat. Unstamped, so the owner alone
/// reads it.
fn to_room(
    hub: &Hub,
    room: &str,
    agent: Option<&str>,
    id: &str,
    what: impl FnOnce(&BotConfig) -> Result<Option<Post>>,
) -> Result<Sent> {
    let Some(cfg) = hub.store.bot(room)?.filter(|r| !r.deleted && r.config.is_group()).map(|r| r.config) else {
        tracing::info!(room, agent, id, "delivery dropped: the room is gone");
        return Ok(Sent::Gone);
    };
    let Some(post) = what(&cfg)? else { return Ok(Sent::Nothing) };
    anyhow::ensure!(post.lane.chat == cfg.id, "a room's line goes in that room");
    let (entry, added) = hub.add_entry_once(id, &post.lane, post.kind, &post.data)?;
    if !added {
        return Ok(Sent::Already);
    }
    let body = post.data["text"].as_str().unwrap_or_default();
    push::notify(hub, &cfg, None, &cfg.name, body, post.alert);
    Ok(Sent::Added { chat: cfg.id, entry: Box::new(entry) })
}

/// Whether `share` is still the person's share of the agent, routines on or off (`schedule.shareCurrent`). `Err` when
/// that isn't known: neither a yes nor a gone share may be guessed.
fn share_stands(hub: &Hub, agent: &str, person: &str, share: i64) -> Result<bool> {
    // A test without a core: the lines of `test_share` are the shares that stand, and "?" can't be asked.
    #[cfg(test)]
    if let Some(standing) = hub.store.kv_get("test_share") {
        anyhow::ensure!(standing != "?", "couldn't ask whether the share still stands");
        return Ok(standing.lines().any(|l| l == format!("{agent} {person} {share}")));
    }
    let core = crate::agent::bot::writer_core(hub).context("no core to ask whether the share still stands")?;
    let said = core
        .data("schedule.shareCurrent", &serde_json::json!({"agent": agent, "person": person, "share": share}))
        .map_err(|why| anyhow::anyhow!("couldn't ask whether the share still stands: {why}"))?;
    said["current"].as_bool().context("the core didn't say whether the share still stands")
}

/// Every id the person `person` names is held under, the oldest first. `Err` when they can't be read: guessing would
/// make a second chat under an id the person never opens.
#[cfg_attr(not(test), allow(unused_variables, reason = "only the faked ids are read from the hub"))]
fn ids(hub: &Hub, person: &str) -> Result<Vec<String>> {
    // With access faked, the ids are too: a line of `test_ids` is one person's, oldest first, and "?" can't be read.
    #[cfg(test)]
    if hub.store.kv_get("test_access").is_some() {
        let known = hub.store.kv_get("test_ids").unwrap_or_default();
        anyhow::ensure!(known != "?", "couldn't read {person}'s ids");
        let held = known.lines().find(|l| l.split(' ').any(|id| id == person));
        return Ok(held.unwrap_or(person).split(' ').map(str::to_owned).collect());
    }
    let held = tokio::runtime::Handle::try_current()
        .context("no runtime to ask who the person is")?
        .block_on(crate::remote::core_revokes::held(person))?;
    let mut ids = vec![held.first.clone()];
    ids.extend(held.ids.into_iter().filter(|id| *id != held.first));
    Ok(ids)
}

/// Whether the share is still there. A switch that stops their routines is not asked: what a run sent before it went off
/// is still theirs.
fn may_reach(hub: &Hub, agent: &str, person: &str, ids: &[String]) -> Result<bool> {
    #[cfg(test)]
    if let Some(pairs) = hub.store.kv_get("test_access") {
        return Ok(pairs.lines().any(|l| ids.iter().any(|id| l == format!("{agent} {id}"))));
    }
    let asked = tokio::runtime::Handle::try_current()
        .context("no runtime to ask who may use the agent")?
        .block_on(crate::api::roles::may_use_checked(person, agent));
    match asked {
        Some(yes) => Ok(yes),
        // Asked about nobody this computer knows (the owner's own id, a person long removed): there is no one to retry for.
        None if ids.iter().all(|id| hub.store.person(id).is_none()) => Ok(false),
        None => anyhow::bail!("couldn't ask who may use {agent}"),
    }
}

/// Their chat with the agent: the one they have under any of their ids, else the one opening the agent in the app would
/// make, under the id this host knows them by.
fn chat(hub: &Hub, agent: &str, ids: &[String]) -> Result<Option<BotConfig>> {
    let existing = ids.iter().find_map(|person| crate::calls::chat_of(hub, agent, Some(person)));
    let id = match existing {
        Some(id) => id,
        None if crate::calls::chat_of(hub, agent, None).is_none() => return Ok(None),
        None => {
            let person = ids.iter().find(|id| hub.store.person(id).is_some()).or_else(|| ids.first());
            let shared = hub.shared().context("the host is stopping")?;
            let made = crate::api::people::chat_with_now(&shared, person.context("no id for the person")?, agent)?;
            made["id"].as_str().context("the new chat has no id")?.to_owned()
        }
    };
    Ok(hub.store.bot(&id)?.map(|row| row.config))
}
