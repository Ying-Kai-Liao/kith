//! Roles in a group room (designs/2026-12-23-group-routines): the owner names a role and seats one of the room's agents in
//! it; a group routine (a later package) targets the role and the agent holding it when it fires runs it. One holder per
//! role, an agent may hold several. Owner only, by being on no member or bot list.
//!
//! The room's lead is the reserved role `lead` and stays `config.lead` (stored by agent name, as the team code reads it):
//! reading offers it with the other roles, and setting it is `setRoomLead`'s call, with its refusal while a goal is live.
//! The others are rows of `room_roles` (`store/room_roles.rs`), which `save_bot` and `delete_bot` clear when their holder leaves.

use crate::hub::Hub;
use crate::store::{BotConfig, Store};
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};

/// The reserved role of the room's lead.
pub const LEAD: &str = "lead";
const NAME_MAX: usize = 40;

fn room_config(store: &Store, room: &str) -> Result<BotConfig> {
    let row = store.bot(room)?.filter(|r| !r.deleted).ok_or_else(|| anyhow!("unknown room"))?;
    if !row.config.is_group() {
        bail!("only a room has roles");
    }
    Ok(row.config)
}

/// The room's roles as the apps read them: the lead first (when the room has one), then the others, oldest first. A role
/// is `{id, name, holder, reserved}`; `holder` is the member agent's bot id.
pub fn read(store: &Store, room: &str) -> Result<Value> {
    let cfg = room_config(store, room)?;
    let mut roles = Vec::new();
    if let Some(lead) = &cfg.lead {
        let holder = super::scope::member_bot(store, &cfg, lead).map(|c| c.id);
        roles.push(json!({"id": LEAD, "name": "Lead", "holder": holder, "reserved": true}));
    }
    for r in store.room_roles(room) {
        roles.push(json!({"id": r.id, "name": r.name, "holder": r.holder, "reserved": false}));
    }
    Ok(json!({"room": room, "roles": roles}))
}

/// The room's member that runs a Kith agent and that `want` names: its bot id, its agent name or its name.
fn seated(store: &Store, cfg: &BotConfig, want: &str) -> Result<BotConfig> {
    let live = |id: &String| store.bot(id).ok().flatten().filter(|b| !b.deleted).map(|b| b.config);
    let agents: Vec<BotConfig> = cfg.members.iter().filter_map(live).filter(|m| !m.is_group() && m.is_hq()).collect();
    agents
        .iter()
        .find(|m| m.id == want)
        .or_else(|| {
            agents
                .iter()
                .find(|m| m.hq_agent.as_deref().is_some_and(|a| a == want) || m.name.eq_ignore_ascii_case(want))
        })
        .cloned()
        .ok_or_else(|| anyhow!("{want} is not an agent member of this room"))
}

/// Seats `agent` in `role` of `room`, or (with `None`) leaves the role without a holder. Returns the room's roles.
pub fn set(hub: &Hub, room: &str, role: &str, agent: Option<&str>) -> Result<Value> {
    let name = role.trim();
    if name.is_empty() || name.chars().count() > NAME_MAX || name.chars().any(char::is_control) {
        bail!("a role's name is 1 to {NAME_MAX} characters");
    }
    let id = name.to_lowercase();
    if id == LEAD {
        // The lead is `config.lead`: same rules and same refusal while a goal is live as `setRoomLead`.
        let want = match agent {
            None => None,
            Some(a) => {
                let cfg = room_config(&hub.store, room)?;
                seated(&hub.store, &cfg, a)?.hq_agent.map(|n| n.to_string())
            }
        };
        super::api::set_lead(hub, room, want.as_deref())?;
        return read(&hub.store, room);
    }
    // Membership and the write under one lock, so a member leaving can't slip between them (`save_bot` clears the rest).
    let _members = crate::chat::group::membership_lock();
    let cfg = room_config(&hub.store, room)?;
    match agent {
        None => {
            hub.store.clear_room_role(room, &id)?;
        }
        Some(a) => {
            let holder = seated(&hub.store, &cfg, a)?;
            hub.store.put_room_role(room, &id, name, &holder.id)?;
        }
    }
    read(&hub.store, room)
}
