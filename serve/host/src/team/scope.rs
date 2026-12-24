//! Who leads, and what a lead turn's run token carries (T1, T8). The scope is set from the host's own rows when the token is
//! minted and again at the start of every turn, never from a request; `identity.team` is what every team verb needs.

use crate::store::{BotConfig, Lane, Store};

/// `identity.team`: the goal the turn works on (none on the room's main lane), the room, the thread (none on the main lane)
/// and, on the main lane, the room message the turn answers: the thread a new goal opens on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamScope {
    pub goal: Option<String>,
    pub room: String,
    pub thread: Option<String>,
    pub trigger: Option<String>,
}

/// The member bot of `room` that runs kith agent `agent`.
pub fn member_bot(store: &Store, room: &BotConfig, agent: &str) -> Option<BotConfig> {
    room.members.iter().find_map(|id| {
        let row = store.bot(id).ok().flatten().filter(|b| !b.deleted)?;
        (row.config.hq_agent.as_deref() == Some(agent)).then_some(row.config)
    })
}

/// Whether `agent` leads the room `room` for a turn of the owner's: the room has it as lead and as a member, and nobody
/// but the owner is in it (a person's open stay ends every team turn, T8).
pub fn is_lead(store: &Store, room: &str, agent: &str) -> bool {
    let Some(row) = store.bot(room).ok().flatten().filter(|r| !r.deleted && r.config.is_group()) else { return false };
    row.config.lead.as_deref() == Some(agent)
        && member_bot(store, &row.config, agent).is_some()
        && store.room_open_people(room).is_empty()
}

/// The scope of a turn of lead `agent` in `lane`, `None` when it has none: not the lead of that room, or a thread that is no
/// goal's. The main lane's scope has no goal (only `teamGoal` works there).
pub fn scope_for(store: &Store, agent: &str, lane: &Lane, trigger: Option<String>) -> Option<TeamScope> {
    if !is_lead(store, &lane.chat, agent) {
        return None;
    }
    match lane.thread.as_deref() {
        None => Some(TeamScope { goal: None, room: lane.chat.clone(), thread: None, trigger }),
        Some(thread) => {
            let goal = store.team_goal_in(&lane.chat, thread).filter(|g| g.lead == agent && g.state != "paused")?;
            Some(TeamScope {
                goal: Some(goal.id),
                room: lane.chat.clone(),
                thread: Some(thread.to_owned()),
                trigger: None,
            })
        }
    }
}

/// A lead's turn on `lane` starts: its scope, and what the goal thread holds so far is seen (T5; the sweep kicks again for
/// anything above it). Marked whether or not the turn has a run token to carry the scope.
pub fn lead_turn(store: &Store, agent: &str, lane: &Lane, trigger: Option<String>) -> Option<TeamScope> {
    let scope = scope_for(store, agent, lane, trigger);
    if let Some(goal) = scope.as_ref().and_then(|s| s.goal.as_deref()) {
        let _ = store.team_lead_seen(goal);
    }
    scope
}

/// The message a lead turn answers, fixed when the turn's prompt is built: the line that opened the turn's conversation,
/// and only when the owner wrote it (Q2: only Kai starts a goal). Not the newest line of the lane, which may be an outside
/// bot's, a person's who has left, or one Kai sent after the turn began.
pub fn owner_trigger(store: &Store, conversation: Option<&str>) -> Option<String> {
    let conv = store.conversation(conversation?)?;
    if conv.opened_by != crate::chat::room_author::OWNER {
        return None;
    }
    let opening = store.entry(conv.opening.as_deref()?)?;
    (opening.kind == "user" && opening.data["sender"].is_null() && opening.bot_id == conv.lane.chat)
        .then_some(opening.id)
}

/// A room's lead stays only while it is a member: an edit that takes it out of the room clears it (`update_bot`).
/// Refused while the room has a live goal, as changing the lead is (`setRoomLead`).
pub fn lead_stays(store: &Store, cfg: &mut BotConfig) -> anyhow::Result<()> {
    if let Some(lead) = cfg.lead.clone()
        && member_bot(store, cfg, &lead).is_none()
    {
        if store.team_goals_live()?.iter().any(|g| g.room == cfg.id) {
            anyhow::bail!(
                "{lead} leads a goal in progress in this room: stop it or finish it before taking {lead} out"
            );
        }
        cfg.lead = None;
    }
    Ok(())
}

/// A lead is stored by agent name, so deleting its agent leaves the name behind in every room it led. Clears each lead that
/// no member bot of its room runs any more. A room with a live goal keeps it (as `setRoomLead` would refuse here too; the
/// sweep ends that goal's items). Runs after the agent's bot is deleted.
pub fn clear_gone_leads(hub: &crate::hub::Hub) {
    let _members = crate::chat::group::membership_lock();
    let Ok(rows) = hub.store.bots() else { return };
    let live = hub.store.team_goals_live().unwrap_or_default();
    for row in rows.into_iter().filter(|r| !r.deleted && r.config.is_group()) {
        let mut cfg = row.config;
        let Some(lead) = cfg.lead.clone() else { continue };
        if member_bot(&hub.store, &cfg, &lead).is_some() || live.iter().any(|g| g.room == cfg.id) {
            continue;
        }
        cfg.lead = None;
        let emitting = crate::LockExt::locked(&hub.emit_lock);
        let saved = hub.store.save_bot(&cfg);
        drop(emitting);
        match saved {
            Ok(_) => hub.emit_bot(&cfg.id),
            Err(error) => tracing::warn!(room = %cfg.id, error = format!("{error:#}"), "gone lead not cleared"),
        }
    }
}

/// The line a lead's room turn is told so it knows it leads (the kernel skill `kith-team` triggers on it). Only a turn that
/// gets a team scope carries it.
pub fn prompt_line(store: &Store, scope: &TeamScope) -> String {
    let Some(goal) = scope.goal.as_deref().and_then(|g| store.team_goal(g)) else {
        return "You lead this room: when Kai gives a goal, open it with `kith team goal`.".to_owned();
    };
    format!("You lead this room. Goal {} in this thread: {}.", goal.id, goal.title)
}
