//! A person's @ of an agent they were not given, held for the owner (multi-agent people, host half).
//!
//! In a room the owner shares with a person, an agent the person was not given does not run on her message. The message is
//! held: marked `heldFor` that agent (so the agent's prompt never shows it), and the owner gets ONE card in the room (never in his chat with
//! the agent), "<person> asks <agent> in <room>: Allow in this group / Not now" (`data.roomAllow`, the limits.rs card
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
        let kept: Vec<Value> =
            e.data["heldFor"].as_array().into_iter().flatten().filter(|b| *b != bot).cloned().collect();
        if kept.len() != e.data["heldFor"].as_array().map_or(0, Vec::len) {
            e.data["heldFor"] = Value::Array(kept);
            hub.set_entry(id, &e.data);
        }
    }
}

fn ids_of(hold: &Entry) -> Vec<String> {
    hold.data["roomAllow"]["entryIds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// The pending hold of `person` for the agent bot `bot` in `room`, if there is one.
pub fn pending(hub: &Hub, room: &str, person: &str, bot: &str) -> Option<Entry> {
    hub.store.pending_room_holds().into_iter().find(|h| {
        let a = &h.data["roomAllow"];
        a["room"] == room && a["person"] == person && a["bot"] == bot
    })
}

/// The card's words and answers.
#[allow(clippy::too_many_arguments, reason = "the card's whole content, from one place")]
fn card(
    chat: &str,
    agent: &str,
    name: &str,
    person: &str,
    room: &BotConfig,
    bot: &str,
    room_gen: i64,
    ids: &[String],
    budget: f64,
) -> Value {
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
        "roomAllow": {"room": room.id, "person": person, "agent": agent, "bot": bot, "gen": room_gen, "entryIds": ids, "budget": budget},
    })
}

/// Holds `ids` (messages of `person` in `room`) for the agent bot `bot`: marks them, and opens the owner's card unless one is
/// already pending for this room, person and agent, which takes them.
pub async fn hold(hub: &Hub, room: &BotConfig, bot: &BotConfig, person: &str, ids: &[String], room_gen: i64) {
    let Some(agent) = bot.hq_agent.as_deref().map(str::to_owned) else { return };
    mark_messages(hub, ids, &bot.id);
    // One hold per room, person and agent, kept by the store's unique key: two @s at once cannot make two cards. The loser
    // waits for the winner's card and joins it.
    let key = key_of(&room.id, person, &bot.id);
    for _ in 0..40 {
        if let Some(mut open) = pending(hub, &room.id, person, &bot.id) {
            let mut all = ids_of(&open);
            let new: Vec<String> = ids.iter().filter(|i| !all.contains(i)).cloned().collect();
            all.extend(new);
            open.data["roomAllow"]["entryIds"] = json!(all);
            hub.set_entry(&open.id, &open.data);
            return;
        }
        if hub.store.kv_claim(&key, "opening").unwrap_or(false) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    // A key nobody opened a card under for a second is left over from a stop mid-way: it is taken over.
    let _ = hub.store.kv_set(&key, "opening");
    // The owner's card.
    let name = super::names::name_of(&hub.store, person, super::names::View::Owner);
    let budget = room_access::budget_for(person, &agent).await;
    // The card lives in the room, never in the owner's chat with the agent (that holds only him and the agent); it is also
    // in his feed's asks, like any open card.
    let data = card(&room.id, &agent, &name, person, room, &bot.id, room_gen, ids, budget);
    let own = Lane::main(&room.id);
    let Some(entry) = hub.add_entry(&own, EntryKind::Permission, hub.store.max_turn(&room.id), &data) else {
        tracing::warn!(room = %room.id, "couldn't save the room hold card");
        let _ = hub.store.kv_delete(&key);
        return;
    };
    // The pointer in the room carries the room_gen of the message, so only a person seated then is shown it (rule R1).
    let owner = hub.owner_name(&agent).await;
    let mut pointer = super::room_pointer::data_waiting(&entry.id, &bot.name, "owner", owner.as_deref(), &Value::Null);
    pointer["reason"] = "hold".into();
    hub.add_entry_from(
        &Lane::main(&room.id),
        EntryKind::Notice,
        hub.store.max_turn(&room.id),
        &pointer,
        Some(room_gen),
    );
    push::notify(
        hub,
        room,
        Some(&bot.id),
        &format!("{name} asks {agent}"),
        data["title"].as_str().unwrap_or_default(),
        AlertKind::NeedsInput,
    );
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
    // The room, person and agent may be held again.
    let a = &hold.data["roomAllow"];
    let _ = hub.store.kv_delete(&key_of(
        a["room"].as_str().unwrap_or_default(),
        a["person"].as_str().unwrap_or_default(),
        a["bot"].as_str().unwrap_or_default(),
    ));
}

fn key_of(room: &str, person: &str, bot: &str) -> String {
    format!("room.hold.{room}.{person}.{bot}")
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
    let bot =
        hub.store.bot(bot_id)?.filter(|b| !b.deleted).map(|b| b.config).ok_or_else(|| anyhow!("the agent is gone"))?;
    let owner = hub.owner_name(agent).await.unwrap_or_else(|| "The owner".into());
    match option.unwrap_or("notnow") {
        "notnow" => {
            // The messages stay marked: the agent never shows them, now or later.
            close(hub, &hold, "answered", "notnow", None);
            say(hub, room, &bot, &ids, &format!("{owner} said not now."));
        }
        "allow" => {
            if hub.store.room_gen(room) != a["gen"].as_i64().unwrap_or(-1) {
                return Ok(changed(hub, &hold, &bot, room, &ids));
            }
            let ctx = crate::remote::core_revokes::held(person).await?;
            room_access::allow(hub, room, person, agent, a["budget"].as_f64().unwrap_or(room_access::FALLBACK_BUDGET))
                .await?;
            match group::run_held(hub, room, &bot.id, person, &ctx.ids, a["gen"].as_i64().unwrap_or(-1), &ids) {
                Ok(true) => {
                    unmark_messages(hub, &ids, &bot.id);
                    close(hub, &hold, "answered", "allow", None);
                }
                // Somebody came or left after the allow: the allow stays, the question is asked again.
                Ok(false) => return Ok(changed(hub, &hold, &bot, room, &ids)),
                Err(e) => return Err(e),
            }
        }
        _ => bail!("That isn't one of the choices on this card."),
    }
    Ok(json!({}))
}

fn changed(hub: &Hub, hold: &Entry, bot: &BotConfig, room: &str, ids: &[String]) -> Value {
    close(hub, hold, "cancelled", "", Some("The room changed first: ask again."));
    unmark_messages(hub, ids, &bot.id);
    say(hub, room, bot, ids, "The room changed first. Ask again.");
    json!({"closed": true})
}

/// A revoke or a removal of the person (under any of `ids`): their pending holds close and their messages stay unrun, and the
/// allows the host listed are forgotten on a removal (`forget`). Done before their turns end.
pub fn drop_person(hub: &Hub, ids: &[String], forget: bool) {
    for h in hub.store.pending_room_holds() {
        if ids.iter().any(|id| h.data["roomAllow"]["person"] == id.as_str()) {
            close(hub, &h, "cancelled", "", Some("They no longer have access."));
        }
    }
    super::room_invite::drop_person(hub, ids);
    if forget {
        room_access::forget_person(&hub.store, ids);
    }
}

/// A join or a leave changed `room` after a hold was made: its holds close ("the room changed, ask again").
pub fn room_changed(hub: &Hub, room: &str, room_gen: i64) {
    for h in hub.store.pending_room_holds() {
        if h.data["roomAllow"]["room"] == room && h.data["roomAllow"]["gen"].as_i64() != Some(room_gen) {
            let bot =
                h.data["roomAllow"]["bot"].as_str().and_then(|b| hub.store.bot(b).ok().flatten()).map(|b| b.config);
            if let Some(bot) = bot {
                changed(hub, &h, &bot, room, &ids_of(&h));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_belongs_to_the_room_and_only_the_owner_answers() {
        let room: BotConfig =
            serde_json::from_value(json!({"id": "room-1", "name": "5 Dec demo", "backend": "group", "cwd": "/tmp"}))
                .unwrap();
        let c = card(&room.id, "coder", "Jasmine", "jas", &room, "bot-coder", 3, &["m1".into()], 10.0);
        assert_eq!(c["author"], "room-1", "never the owner's chat with the agent");
        assert_eq!(c["approver"], "owner");
        assert_eq!(c["title"], "Jasmine asks coder in 5 Dec demo");
        assert!(c["detail"].as_str().unwrap().contains("$10 a month"), "the amount is on the card");
        assert_eq!(
            ids_of(&Entry {
                id: "e".into(),
                seq: 1,
                bot_id: "room-1".into(),
                thread_id: None,
                rev: 1,
                kind: "permission".into(),
                turn: 1,
                data: c,
                created_at: 0,
                updated_at: 0,
                topic_id: None,
                aside: false,
            }),
            vec!["m1".to_owned()]
        );
    }

    #[test]
    fn a_hold_key_is_one_per_room_person_and_agent() {
        let s = crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        let k = key_of("r", "jas", "b");
        assert!(s.kv_claim(&k, "opening").unwrap());
        assert!(!s.kv_claim(&k, "opening").unwrap(), "a second @ at once cannot open a second card");
        assert!(s.kv_claim(&key_of("r", "ann", "b"), "opening").unwrap());
    }
}
