//! A person adds an agent to a room they sit in (multi-agent people, host half), the "+ sheet" of the room: only an agent the
//! owner gave them, and only the owner's bot of that agent. They may take back one they added, never one they did not. Who
//! added it is kept under their FIRST id (`room.agent.<room>.<bot>`), so a rename changes nothing; when they leave, the agents
//! they added stay.

use super::room_people::{live_seat, verify_adds};
use crate::api::devices::NotAllowed;
use crate::api::roles::may_use;
use crate::hub::Hub;
use crate::store::{BotKind, Store};
use anyhow::Result;
use serde_json::{Value, json};

fn refused(why: &str) -> anyhow::Error {
    NotAllowed(why.to_owned()).into()
}

fn key(room: &str, bot: &str) -> String {
    format!("room.agent.{room}.{bot}")
}

/// Who added the agent bot `bot` to `room` (their first id), if a person did.
pub fn added_by(store: &Store, room: &str, bot: &str) -> Option<String> {
    store.kv_get(&key(room, bot))
}

/// The member list of `room` went from `old` to `new` by any path (the owner's edit included): the mark of every agent that
/// left it goes, so an agent the owner puts back later is not shown as one a person added, nor theirs to take back.
pub fn forget_removed(store: &Store, room: &str, old: &[String], new: &[String]) {
    for bot in old.iter().filter(|b| !new.contains(b)) {
        let _ = store.kv_delete(&key(room, bot));
    }
}

/// The owner's own bot of `agent`: the one a room lists it by.
fn bot_of(hub: &Hub, agent: &str) -> Option<String> {
    hub.store
        .bots()
        .unwrap_or_default()
        .into_iter()
        .filter(|r| !r.deleted)
        .map(|r| r.config)
        .find(|c| c.hq_agent.as_deref() == Some(agent) && c.person.is_none() && c.kind == BotKind::Agent)
        .map(|c| c.id)
}

/// `person` adds `agent` to `room`: they must be seated in it and hold the agent now. One step with the room's member list; a
/// repeat changes nothing.
pub async fn add(hub: &Hub, person: &str, room: &str, agent: &str) -> Result<Value> {
    let seat = live_seat(&hub.store, person, room).await.ok_or_else(|| refused("You aren't in that room."))?;
    if !may_use(person, agent).await {
        return Err(refused("That agent isn't shared with you."));
    }
    let bot = bot_of(hub, agent).ok_or_else(|| refused("That agent isn't set up on this computer."))?;
    let row = hub
        .store
        .bot(room)?
        .filter(|r| !r.deleted && r.config.is_group())
        .ok_or_else(|| refused("You aren't in that room."))?;
    if row.config.members.contains(&bot) {
        return Ok(json!({"changed": false}));
    }
    let mut members = row.config.members.clone();
    members.push(bot.clone());
    let patch = json!({"id": room, "members": members});
    let verified = verify_adds(hub, &patch).await?;
    let first = seat.ids.first().cloned().unwrap_or_else(|| person.to_owned());
    // Written first so a person who leaves between this and the save finds the mark; undone when the save refuses.
    hub.store.kv_set(&key(room, &bot), &first)?;
    if let Err(e) = hub.update_bot_checked(&patch, verified.as_ref()) {
        let _ = hub.store.kv_delete(&key(room, &bot));
        return Err(e);
    }
    Ok(json!({"changed": true}))
}

/// `person` takes back an agent they added to `room`. Anyone else's agent is refused, the owner's included.
pub async fn remove(hub: &Hub, person: &str, room: &str, agent: &str) -> Result<Value> {
    let seat = live_seat(&hub.store, person, room).await.ok_or_else(|| refused("You aren't in that room."))?;
    let bot = bot_of(hub, agent).ok_or_else(|| refused("That isn't an agent you added."))?;
    match added_by(&hub.store, room, &bot) {
        Some(who) if seat.ids.contains(&who) => {}
        _ => return Err(refused("That isn't an agent you added.")),
    }
    let row = hub
        .store
        .bot(room)?
        .filter(|r| !r.deleted && r.config.is_group())
        .ok_or_else(|| refused("You aren't in that room."))?;
    let members: Vec<String> = row.config.members.iter().filter(|m| **m != bot).cloned().collect();
    hub.update_bot(&json!({"id": room, "members": members}))?;
    let _ = hub.store.kv_delete(&key(room, &bot));
    // The agent is out first; then the turns that were running with her in them end and what she could still answer is
    // withdrawn (a question of the agent's to her goes back to the owner with them).
    hub.end_room_turns_and_cards_keeping_holds(person);
    Ok(json!({"changed": true}))
}
