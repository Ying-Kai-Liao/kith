//! A person's @ of an agent they were not given, held for the owner (multi-agent people, host half).
//!
//! In a room the owner shares with a person, an agent the person was not given does not run on her message. The message is
//! held: marked `heldFor` that agent (so the agent's prompt never shows it), and the owner gets ONE card in his own chat with
//! that agent, "<person> asks <agent> in <room>: Allow in this group / Not now" (`data.roomAllow`, the limits.rs card
//! pattern: a Permission entry with no card row, answered through `respondPermission`). The room shows a "waiting on the
//! owner" pointer beside it (`room_pointer`), which stays visible while the card is pending.
//!
//! - one hold per room, person and agent: a second @ joins it;
//! - **Allow in this group** gives her the agent in this room only (`room_access::allow`, a budget of her monthly limit
//!   for it, until the owner takes it back), then ONE turn of the agent runs on her messages as her turn;
//! - **Not now** closes the hold; the room is told the owner said not now, and the agent never sees the messages;
//! - a join or a leave between the hold and the answer closes it, "the room changed, ask again";
//! - a revoke or a removal of her drops her holds first (`drop_person`).

use super::group;
use super::room_access;
use super::room_input::unanswered_note;
use crate::hub::Hub;
use crate::remote::push::{self, AlertKind};
use crate::store::{BotConfig, Entry, EntryKind, Lane};
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};

/// Whether `e` (a person's message) is held for the agent bot `bot`: that agent's prompt never shows it.
pub fn held_for(e: &Entry, bot: &str) -> bool {
    e.data["heldFor"].as_array().is_some_and(|a| a.iter().any(|b| b == bot))
}

fn mark_messages(hub: &Hub, ids: &[String], bot: &str) {
    for id in ids {
        let Some(mut e) = hub.store.entry(id) else { continue };
        let mut held: Vec<Value> = e.data["heldFor"].as_array().cloned().unwrap_or_default();
        if !held.iter().any(|b| b == bot) {
            held.push(json!(bot));
            e.data["heldFor"] = Value::Array(held);
            hub.set_entry(id, &e.data);
        }
    }
}

fn unmark_messages(hub: &Hub, ids: &[String], bot: &str) {
    for id in ids {
        let Some(mut e) = hub.store.entry(id) else { continue };
        let kept: Vec<Value> = e.data["heldFor"].as_array().into_iter().flatten().filter(|b| *b != bot).cloned().collect();
        if kept.len() != e.data["heldFor"].as_array().map_or(0, Vec::len) {
            e.data["heldFor"] = Value::Array(kept);
            hub.set_entry(id, &e.data);
        }
    }
}

fn ids_of(hold: &Entry) -> Vec<String> {
    hold.data["roomAllow"]["entryIds"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// The pending hold of `person` for the agent bot `bot` in `room`, if there is one.
pub fn pending(hub: &Hub, room: &str, person: &str, bot: &str) -> Option<Entry> {
    hub.store.pending_room_holds().into_iter().find(|h| {
        let a = &h.data["roomAllow"];
        a["room"] == room && a["person"] == person && a["bot"] == bot
    })
}

/// The card's words and answers.
fn card(chat: &str, agent: &str, name: &str, person: &str, room: &BotConfig, bot: &str, gen: i64, ids: &[String], budget: f64) -> Value {
    let money = if budget.fract() == 0.0 { format!("${budget:.0}") } else { format!("${budget:.2}") };
    json!({
        "author": chat, "agent": agent, "approver": "owner", "person": person, "personName": name, "room": room.id,
        "title": format!("{name} asks {agent} in {}", room.name),
        "detail": format!(
            "Allow lets {name} use {agent} in this group only, up to {money} a month, until you take it back. \
             Not now leaves their message unanswered."
        ),
        "toolKind": "roomAllow", "status": "pending",
        "options": [
            {"optionId": "allow", "name": "Allow in this group", "kind": "roomAllow"},
            {"optionId": "notnow", "name": "Not now", "kind": "roomAllow"},
        ],
        "roomAllow": {"room": room.id, "person": person, "agent": agent, "bot": bot, "gen": gen, "entryIds": ids, "budget": budget},
    })
}

/// Holds `ids` (messages of `person` in `room`) for the agent bot `bot`: marks them, and opens the owner's card unless one is
/// already pending for this room, person and agent, which takes them.
pub async fn hold(hub: &Hub, room: &BotConfig, bot: &BotConfig, person: &str, ids: &[String], gen: i64) {
    let Some(agent) = bot.hq_agent.as_deref().map(str::to_owned) else { return };
    mark_messages(hub, ids, &bot.id);
    if let Some(mut open) = pending(hub, &room.id, person, &bot.id) {
        let mut all = ids_of(&open);
        all.extend(ids.iter().filter(|i| !all.contains(i)).cloned());
        open.data["roomAllow"]["entryIds"] = json!(all);
        hub.set_entry(&open.id, &open.data);
        return;
    }
    let name = hub.store.person(person).map_or_else(|| person.to_owned(), |p| p.name);
    let budget = room_access::budget_for(person, &agent).await;
    let chat = crate::cards::chat_for(hub, "", &agent);
    let data = card(&chat.id, &agent, &name, person, room, &bot.id, gen, ids, budget);
    let own = Lane::main(&chat.id);
    let Some(entry) = hub.add_entry(&own, EntryKind::Permission, hub.store.max_turn(&chat.id), &data) else {
        tracing::warn!(room = %room.id, "couldn't save the room hold card");
        return;
    };
    // The pointer in the room carries the gen of the message, so only a person seated then is shown it (rule R1).
    let owner = hub.owner_name(&agent).await;
    let pointer = super::room_pointer::data_waiting(&entry.id, &bot.name, "owner", owner.as_deref(), Value::Null);
    hub.add_entry_from(&Lane::main(&room.id), EntryKind::Notice, hub.store.max_turn(&room.id), &pointer, Some(gen));
    push::notify(hub, &chat, Some(&bot.id), &format!("{name} asks {agent}"), data["title"].as_str().unwrap_or_default(), AlertKind::NeedsInput);
}

static ANSWERING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn close(hub: &Hub, hold: &Entry, status: &str, selected: &str, outcome: Option<&str>) {
    let mut data = hold.data.clone();
    data["status"] = status.into();
    data["selected"] = selected.into();
    if let Some(o) = outcome {
        data["outcome"] = o.into();
    }
    hub.set_entry(&hold.id, &data);
}

fn say(hub: &Hub, room: &str, bot: &BotConfig, ids: &[String], text: &str) {
    let trigger: Vec<Entry> = ids.iter().filter_map(|i| hub.store.entry(i)).collect();
    unanswered_note(hub, &Lane::main(room), Some(bot), &trigger, text);
}

/// The owner's answer on a hold (`respondPermission`). Answered once however many devices send it.
pub async fn respond(hub: &Hub, hold: &Entry, option: Option<&str>, by: &str) -> Result<Value> {
    if by != "owner" {
        bail!("Only the owner answers this.");
    }
    let _one = ANSWERING.lock().await;
    let Some(hold) = hub.store.entry(&hold.id).filter(|h| h.data["status"] == "pending") else {
        return Ok(json!({"closed": true}));
    };
    let a = &hold.data["roomAllow"];
    let (room, person, agent, bot_id) = (
        a["room"].as_str().unwrap_or_default(),
        a["person"].as_str().unwrap_or_default(),
        a["agent"].as_str().unwrap_or_default(),
        a["bot"].as_str().unwrap_or_default(),
    );
    let ids = ids_of(&hold);
    let bot = hub.store.bot(bot_id)?.filter(|b| !b.deleted).map(|b| b.config).ok_or_else(|| anyhow!("the agent is gone"))?;
    let owner = hub.owner_name(agent).await.unwrap_or_else(|| "The owner".into());
    match option.unwrap_or("notnow") {
        "notnow" => {
            // The messages stay marked: the agent never shows them, now or later.
            close(hub, &hold, "answered", "notnow", None);
            say(hub, room, &bot, &ids, &format!("{owner} said not now."));
        }
        "allow" => {
            if hub.store.room_gen(room) != a["gen"].as_i64().unwrap_or(-1) {
                return changed(hub, &hold, &bot, room, &ids);
            }
            let ctx = crate::remote::core_revokes::held(person).await?;
            room_access::allow(hub, room, person, agent, a["budget"].as_f64().unwrap_or(room_access::FALLBACK_BUDGET)).await?;
            match group::run_held(hub, room, &bot.id, person, &ctx.ids, a["gen"].as_i64().unwrap_or(-1), &ids) {
                Ok(true) => {
                    unmark_messages(hub, &ids, &bot.id);
                    close(hub, &hold, "answered", "allow", None);
                }
                // Somebody came or left after the allow: the allow stays, the question is asked again.
                Ok(false) => return changed(hub, &hold, &bot, room, &ids),
                Err(e) => return Err(e),
            }
        }
        _ => bail!("That isn't one of the choices on this card."),
    }
    Ok(json!({}))
}

fn changed(hub: &Hub, hold: &Entry, bot: &BotConfig, room: &str, ids: &[String]) -> Result<Value> {
    close(hub, hold, "cancelled", "", Some("The room changed first: ask again."));
    unmark_messages(hub, ids, &bot.id);
    say(hub, room, bot, ids, "The room changed first. Ask again.");
    Ok(json!({"closed": true}))
}

/// A revoke or a removal of the person (under any of `ids`): their pending holds close and their messages stay unrun, and the
/// allows the host listed are forgotten on a removal (`forget`). Done before their turns end.
pub fn drop_person(hub: &Hub, ids: &[String], forget: bool) {
    for h in hub.store.pending_room_holds() {
        if ids.iter().any(|id| h.data["roomAllow"]["person"] == id.as_str()) {
            close(hub, &h, "cancelled", "", Some("They no longer have access."));
        }
    }
    if forget {
        room_access::forget_person(&hub.store, ids);
    }
}

/// A join or a leave changed `room` after a hold was made: its holds close ("the room changed, ask again").
pub fn room_changed(hub: &Hub, room: &str, gen: i64) {
    for h in hub.store.pending_room_holds() {
        if h.data["roomAllow"]["room"] == room && h.data["roomAllow"]["gen"].as_i64() != Some(gen) {
            let bot = h.data["roomAllow"]["bot"].as_str().and_then(|b| hub.store.bot(b).ok().flatten()).map(|b| b.config);
            if let Some(bot) = bot {
                let _ = changed(hub, &h, &bot, room, &ids_of(&h));
            }
        }
    }
}
