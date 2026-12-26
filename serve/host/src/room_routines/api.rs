//! The owner's methods for group routines (host contract: `roomRoutines`, `roomRoutineSave`, `roomRoutine`,
//! `roomRoutineRuns`). Owner-only by being on no member or bot list (`OWNER_METHODS`): a member sees a routine's answer in
//! the room, never the routine. Every call names the room, and a routine is found only in the room it belongs to.

use super::clock::trigger_of;
use super::{holder, live_room};
use crate::routines::ScheduleDraft;
use crate::store::{BotConfig, RoomRoutineRow, now_ms};
use crate::team::roles::LEAD;
use anyhow::{Context as _, Result, anyhow, bail};
use kith_kernel::schedule::{Trigger, Zone};
use serde_json::{Value, json};

const NAME_MAX: usize = 80;
const TASK_MAX: usize = 4000;
const RUNS_DEFAULT: u64 = 20;
const RUNS_MAX: u64 = 100;

pub fn call(hub: &crate::hub::Hub, method: &str, b: &Value) -> Result<Value> {
    let store = &hub.store;
    match method {
        "roomRoutines" => {
            let room = b["room"].as_str().filter(|r| !r.is_empty());
            if let Some(room) = room {
                room_of(hub, room)?;
            }
            let rows = store.rr_list(room)?;
            Ok(json!({"routines": rows.iter().map(|r| view(hub, r)).collect::<Vec<_>>()}))
        }
        "roomRoutineSave" => save(hub, b),
        "roomRoutine" => {
            let (room, r) = routine_of(hub, b)?;
            match b["op"].as_str().unwrap_or_default() {
                "pause" => store.rr_pause(&r.id, true, None)?,
                "resume" => store.rr_pause(&r.id, false, trigger_of(&r)?.next_after(now_ms()))?,
                "run" => {
                    if r.paused {
                        bail!("it is paused: resume it to run it");
                    }
                    if store.rr_has_live(&r.id)? {
                        bail!("it is running already");
                    }
                    if holder(store, &room, &r.role).is_none() {
                        bail!("nobody holds the role {}", super::role_name(store, &room.id, &r.role));
                    }
                    store.rr_fire(&r.id, now_ms(), r.next_at, "queued", None, false, false)?;
                }
                "remove" => {
                    store.rr_remove(&r.id)?;
                    return Ok(json!({"routine": null}));
                }
                op => bail!("unknown op {op:?}"),
            }
            let r = store.rr_get(&r.id)?.context("the routine is gone")?;
            Ok(json!({"routine": view(hub, &r)}))
        }
        "roomRoutineRuns" => {
            let (_, r) = routine_of(hub, b)?;
            let limit = b["limit"].as_u64().unwrap_or(RUNS_DEFAULT).clamp(1, RUNS_MAX) as usize;
            let runs: Vec<Value> = store
                .rr_runs(&r.id, limit)?
                .into_iter()
                .map(|run| {
                    let mut v =
                        json!({"id": run.id, "state": run.state, "at": run.at, "agent": run.agent, "entry": run.entry});
                    if let Some(d) = run.detail {
                        v["detail"] = d.into();
                    }
                    v
                })
                .collect();
            Ok(json!({"runs": runs}))
        }
        _ => bail!("unknown method"),
    }
}

fn room_of(hub: &crate::hub::Hub, room: &str) -> Result<BotConfig> {
    live_room(&hub.store, room).ok_or_else(|| anyhow!("unknown room"))
}

/// The room and its routine `id`; a routine of another room is not found.
fn routine_of(hub: &crate::hub::Hub, b: &Value) -> Result<(BotConfig, RoomRoutineRow)> {
    let room = room_of(hub, b["room"].as_str().context("room is required")?)?;
    let id = b["id"].as_str().context("id is required")?;
    let r = hub.store.rr_get(id)?.filter(|r| r.room == room.id).ok_or_else(|| anyhow!("no such routine"))?;
    Ok((room, r))
}

fn text(b: &Value, key: &str, max: usize) -> Result<String> {
    let t = b[key].as_str().map(str::trim).unwrap_or_default();
    if t.is_empty() || t.chars().count() > max {
        bail!("{key} is 1 to {max} characters");
    }
    Ok(t.to_owned())
}

/// Makes or changes a routine of the room, for one of its roles that someone holds now.
fn save(hub: &crate::hub::Hub, b: &Value) -> Result<Value> {
    let store = &hub.store;
    let room = room_of(hub, b["room"].as_str().context("room is required")?)?;
    let role = b["role"].as_str().map(|r| r.trim().to_lowercase()).unwrap_or_default();
    let known =
        if role == LEAD { room.lead.is_some() } else { store.room_roles(&room.id).iter().any(|r| r.id == role) };
    if !known {
        bail!("this room has no role {role:?}");
    }
    let (name, task) = (text(b, "name", NAME_MAX)?, text(b, "task", TASK_MAX)?);
    let now = now_ms();
    let trigger = trigger_from(&b["schedule"], now)?;
    let old = match b["id"].as_str().filter(|i| !i.is_empty()) {
        Some(id) => Some(store.rr_get(id)?.filter(|r| r.room == room.id).ok_or_else(|| anyhow!("no such routine"))?),
        None => None,
    };
    let paused = old.as_ref().is_some_and(|o| o.paused);
    let next_at = if paused { None } else { trigger.next_after(now) };
    if next_at.is_none() && !paused {
        bail!("that schedule never fires again");
    }
    let r = RoomRoutineRow {
        id: old
            .as_ref()
            .map_or_else(|| format!("gr-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]), |o| o.id.clone()),
        room: room.id.clone(),
        role,
        name,
        task,
        trigger: serde_json::to_string(&trigger)?,
        timeout_s: old.as_ref().map_or(600, |o| o.timeout_s),
        paused,
        next_at,
        told_empty: false,
        created_at: old.as_ref().map_or(now, |o| o.created_at),
    };
    store.rr_put(&r)?;
    Ok(json!({"routine": view(hub, &r)}))
}

/// The core's trigger from what `kithScheduleSave` takes: `cron` (and `tz`; none is this Mac's local time, as a kith-sched
/// job), or a schedule editor's `draft` (one trigger; no webhook or event).
fn trigger_from(s: &Value, now: i64) -> Result<Trigger> {
    let trigger = match (s["cron"].as_str(), s.get("draft").filter(|d| !d.is_null())) {
        (Some(cron), None) => {
            let expr = cron.split_whitespace().collect::<Vec<_>>().join(" ");
            let tz = match s["tz"].as_str().map(str::trim).filter(|t| !t.is_empty()) {
                Some(t) => Zone::parse(t).map_err(|e| anyhow!("{e}"))?,
                None => Zone::Local,
            };
            Trigger::Cron { expr, tz }
        }
        (None, Some(draft)) => {
            if !s["tz"].is_null() {
                bail!("tz goes in the draft's zone when a draft is sent");
            }
            let draft: ScheduleDraft = serde_json::from_value(draft.clone()).map_err(|e| anyhow!("bad draft: {e}"))?;
            let triggers = draft.triggers()?;
            let [t] = triggers.as_slice() else { bail!("a routine has one trigger") };
            t.validate(now)?;
            serde_json::from_value(crate::api::kith_schedules::core_trigger(t)?)?
        }
        _ => bail!("send exactly one of cron or draft"),
    };
    trigger.validate().map_err(|e| anyhow!("{e}"))?;
    if matches!(trigger, Trigger::Webhook | Trigger::Event { .. }) {
        bail!("a group routine runs on a clock");
    }
    Ok(trigger)
}

/// A routine as the apps read it (`RoomRoutine`).
fn view(hub: &crate::hub::Hub, r: &RoomRoutineRow) -> Value {
    let store = &hub.store;
    let holder = live_room(store, &r.room).and_then(|room| holder(store, &room, &r.role)).map(|h| h.id);
    let schedule = match serde_json::from_str::<Trigger>(&r.trigger) {
        Ok(Trigger::Cron { expr, tz: Zone::Local }) => json!({"cron": expr, "trigger": null, "tz": null}),
        Ok(Trigger::Cron { expr, tz: Zone::Iana(tz) }) => json!({"cron": expr, "trigger": null, "tz": tz}),
        Ok(t) => json!({"cron": null, "trigger": t, "tz": null}),
        Err(_) => json!({"cron": null, "trigger": null, "tz": null}),
    };
    let last = store.rr_runs(&r.id, 1).ok().and_then(|runs| runs.into_iter().next()).map(|run| {
        let mut v = json!({"state": run.state, "at": run.at});
        if let Some(d) = run.detail {
            v["detail"] = d.into();
        }
        v
    });
    json!({"id": r.id, "room": r.room, "role": r.role, "holder": holder, "name": r.name, "task": r.task,
           "schedule": schedule, "paused": r.paused, "nextAt": r.next_at, "lastRun": last})
}
