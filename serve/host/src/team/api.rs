//! The owner's methods for team agents: `setRoomLead` (T1) and `teamStopGoal` (Kai's Stop, T2), and a room's roles
//! (`roles.rs`). Owner-only by being on no
//! member or bot list: only the owner's principal reaches `route`.

use super::asks::KernelAsks;
use crate::hub::Hub;
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::ops::ControlFlow;
use std::sync::Arc;

pub async fn call(hub: &Arc<Hub>, method: &str, b: Value) -> Result<ControlFlow<Value, Value>> {
    Ok(ControlFlow::Break(match method {
        "setRoomLead" => {
            let room = b["room"].as_str().context("room is required")?;
            let agent = b["agent"].as_str().filter(|a| !a.is_empty());
            let lead = set_lead(hub, room, agent)?;
            json!({"room": room, "lead": lead})
        }
        "setRoomRole" => {
            let room = b["room"].as_str().context("room is required")?;
            let role = b["role"].as_str().context("role is required")?;
            super::roles::set(hub, room, role, b["agent"].as_str().filter(|a| !a.is_empty()))?
        }
        "roomRoles" => super::roles::read(&hub.store, b["room"].as_str().context("room is required")?)?,
        // Group routines: R3 stores, fires and runs them. The shapes are in the host contract; until then the owner's apps get
        // this answer and hide the section.
        "roomRoutines" | "roomRoutineSave" | "roomRoutine" | "roomRoutineRuns" => {
            bail!("Group routines are not available yet")
        }
        "teamStopGoal" => {
            let goal = b["goal"].as_str().context("goal is required")?.to_owned();
            // Under the goal lock, so a pass that read the goal as open can't commit after it.
            let _held = super::lock::lock(&goal).await;
            let hub = hub.clone();
            let stopped =
                tokio::task::spawn_blocking(move || super::verbs::stop_goal(&hub, &KernelAsks, &goal)).await?;
            stopped.map_err(|e| anyhow!(e))?
        }
        _ => return Ok(ControlFlow::Continue(b)),
    }))
}

/// Sets (or, with `None`, clears) the lead of `room`: one of its member agents, by agent name or the member's own name.
pub fn set_lead(hub: &Hub, room: &str, agent: Option<&str>) -> Result<Option<String>> {
    let _members = crate::chat::group::membership_lock();
    let row = hub.store.bot(room)?.filter(|r| !r.deleted).ok_or_else(|| anyhow!("unknown room"))?;
    if !row.config.is_group() {
        bail!("only a room has a lead");
    }
    if hub.store.team_goals_live()?.iter().any(|g| g.room == room) {
        bail!("this room has a goal in progress: stop it or finish it first");
    }
    let mut cfg = row.config;
    cfg.lead = match agent {
        None => None,
        Some(want) => {
            let found = cfg.members.iter().find_map(|id| {
                let m = hub.store.bot(id).ok().flatten().filter(|b| !b.deleted)?.config;
                let name = m.hq_agent.as_deref()?;
                (name == want || m.name.eq_ignore_ascii_case(want)).then(|| name.to_owned())
            });
            Some(found.ok_or_else(|| anyhow!("{want} is not an agent member of this room"))?)
        }
    };
    let emitting = crate::LockExt::locked(&hub.emit_lock);
    hub.store.save_bot(&cfg)?;
    drop(emitting);
    hub.emit_bot(&cfg.id);
    Ok(cfg.lead)
}
