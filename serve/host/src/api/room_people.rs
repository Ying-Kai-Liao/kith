//! The owner's methods for the people in a group room (rooms with people, `chat/room_people.rs`). Owner only: on
//! neither the member nor the bot list, so an invited person or a bot guest can't add or take out anyone, themselves
//! included.

use super::str_arg;
use crate::chat::{room_access, room_people};
use crate::hub::Hub;
use anyhow::Result;
use serde_json::{Value, json};
use std::ops::ControlFlow;
use std::sync::Arc;

pub(super) async fn call(hub: &Arc<Hub>, method: &str, b: Value) -> Result<ControlFlow<Value, Value>> {
    Ok(ControlFlow::Break(match method {
        "addRoomPerson" => {
            let change = room_people::add_person(hub, str_arg(&b, "room")?, str_arg(&b, "person")?).await?;
            json!({"gen": change.room_gen, "changed": change.changed})
        }
        "removeRoomPerson" => {
            let change = room_people::remove_person(hub, str_arg(&b, "room")?, str_arg(&b, "person")?).await?;
            json!({"gen": change.room_gen, "changed": change.changed})
        }
        "roomPeople" => {
            let (room_gen, stays) = room_people::stays(&hub.store, str_arg(&b, "room")?);
            let people: Vec<Value> = stays
                .iter()
                .map(|s| json!({"person": s.person, "joinedGen": s.joined_gen, "leftGen": s.left_gen}))
                .collect();
            json!({"enabled": room_people::enabled(&hub.store), "gen": room_gen, "people": people})
        }
        // What the owner's turn of an agent does in a group with someone who lacks it (the core's `people.agentGroups`).
        "roomAgentGroups" => {
            let agent = str_arg(&b, "agent")?;
            json!({"agent": agent, "value": room_access::agent_group(agent, b["value"].as_str()).await?})
        }
        // The allows the owner gave in rooms (the Allow of a hold), and taking one back.
        "roomGrants" => {
            if b["remove"] == true {
                let (room, person, agent) = (str_arg(&b, "room")?, str_arg(&b, "person")?, str_arg(&b, "agent")?);
                room_access::disallow(hub, room, person, agent).await?;
                // Her turns on it end after the access went (the order of every take-away).
                hub.end_room_turns_and_cards_keeping_holds(person);
                // The allow may have been their seat, and with it the room's project: a run of theirs in it ends.
                hub.recheck_project_access(&crate::remote::core_revokes::held_under(person).await);
            }
            let room = b["room"].as_str().filter(|r| !r.is_empty());
            let grants: Vec<Value> = room_access::list(&hub.store)
                .into_iter()
                .filter(|g| room.is_none_or(|r| g["room"] == r))
                .map(|g| {
                    #[allow(clippy::cast_possible_truncation, reason = "dollars of one month fit cents in an i64")]
                    let cents = (g["budget"].as_f64().unwrap_or_default() * 100.0).round() as i64;
                    json!({"room": g["room"], "person": g["person"], "agent": g["agent"], "budgetCents": cents, "at": g["at"]})
                })
                .collect();
            json!({"grants": grants})
        }
        _ => return Ok(ControlFlow::Continue(b)),
    }))
}
