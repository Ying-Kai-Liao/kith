//! What a person has of an agent in one group room (multi-agent people, host half): the agent given to them (`Given`), the
//! agent the owner let them use in this room only (`Allowed`, the core's `people.roomGrant`), or nothing but the room's
//! reader answer (`Reader`: seated, may not start a turn of it). The core is the truth for all three; the host keeps a
//! plain list of the allows it made (`kv` key [`KEY`]) only so the owner can list them and take one back: it never seats
//! anyone. A seat by an allow is the core's `Allowed` for an agent in the room now (`room_people::live_seat`), and the
//! synchronous check ([`allowed_now`]) reads what the last live check found, kept in memory only.
//!
//! A revoke or a removal needs nothing from here: the core refuses a revoked person before it looks at a grant, and the
//! host drops her holds and allows first (`room_hold::drop_person`).

use crate::api::roles;
use crate::hub::Hub;
use crate::store::Store;
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;

/// The kv key of the list of room allows the host made.
pub const KEY: &str = "room.allows";

/// What a person may do with an agent in a room, from the best to the least.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Given,
    Allowed,
    Reader,
}

impl Standing {
    /// Whether her own turn of the agent may start.
    pub fn may_run(self) -> bool {
        self != Self::Reader
    }
}

/// The monthly dollars an allow carries when the owner has set none for her on the agent: small and fixed, never unlimited.
pub const FALLBACK_BUDGET: f64 = 10.0;

/// `person`'s standing for `agent` in `room`; `None` when they are refused (revoked, held, a bot, not asked in time) or
/// the core is not the authority (kith-auth's file has no room rows, so only a given agent counts there).
pub async fn standing(person: &str, agent: &str, room: &str) -> Option<Standing> {
    if roles::may_use(person, agent).await {
        return Some(Standing::Given);
    }
    if !crate::api::authority::switched_now() {
        return None;
    }
    let params = json!({"person": person, "agent": agent, "room": room, "dies": true, "viaSwitch": true});
    let said = crate::api::authority::owner_call("people.resolve", params, true).await.ok()?;
    if said["allowed"] == true {
        return Some(Standing::Allowed);
    }
    let held = said["held"].as_bool() != Some(false);
    (said["room"]["reader"].is_object() && !held).then_some(Standing::Reader)
}

static LIST: Mutex<()> = Mutex::new(());

fn read_list(store: &Store) -> Vec<Value> {
    store.kv_get(KEY).and_then(|s| serde_json::from_str::<Vec<Value>>(&s).ok()).unwrap_or_default()
}

/// The allows the host made, oldest first.
pub fn list(store: &Store) -> Vec<Value> {
    let _l = LIST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    read_list(store)
}

fn edit(store: &Store, change: impl FnOnce(&mut Vec<Value>)) -> Result<()> {
    let _l = LIST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut all = read_list(store);
    change(&mut all);
    store.kv_set(KEY, &serde_json::to_string(&all)?)
}

/// What the last live check (or allow) found per (room, person id): the agents the core said `Allowed` for. In memory
/// only, so a host start knows none and the synchronous check fails closed until a live check has run.
static SEEN: Mutex<Option<Seen>> = Mutex::new(None);

#[derive(Default)]
struct Seen {
    /// (room, person id) -> the agents found `Allowed`.
    allowed: HashMap<(String, String), BTreeSet<String>>,
    /// Moved by every take-back in the room ([`disallow`]).
    rooms: HashMap<String, u64>,
    /// Moved by every [`forget_person`] (it knows the person's ids, not their rooms).
    people: u64,
}

fn seen<T>(f: impl FnOnce(&mut Seen) -> T) -> T {
    let mut g = SEEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    f(g.get_or_insert_with(Seen::default))
}

/// The record's epoch for `room`, taken by a live check before its first core call. Both counters only grow, so the sum
/// is unchanged exactly when neither moved.
pub fn epoch(room: &str) -> u64 {
    seen(|m| m.rooms.get(room).copied().unwrap_or(0) + m.people)
}

/// Records what a live check of every agent of `room` found: `allowed` replaces what was known for each of `ids`. Only
/// when the room's [`epoch`] is still `taken`: a take-back or a removal since the check read the core makes what it read
/// stale, and writing it would seat her on an allow the owner took back (verification/rooms RoomSeat.tla, seat-noepoch).
/// A dropped write leaves the record as the take-back left it: fails closed until her next live check.
pub fn note_allowed(room: &str, ids: &[String], allowed: &BTreeSet<String>, taken: u64) {
    seen(|m| {
        if m.rooms.get(room).copied().unwrap_or(0) + m.people != taken {
            return;
        }
        for id in ids {
            m.allowed.insert((room.to_owned(), id.clone()), allowed.clone());
        }
    });
}

/// Adds `agent` to what is known `Allowed` for `person` in `room` after an [`allow`], under the same rule as
/// [`note_allowed`]: only when the room's [`epoch`] is still `taken` (read before the core call), so an allow whose answer
/// comes back after a take-back of the same agent can't seat her again (RoomSeat.tla, seat-allownoepoch).
fn note_allow(room: &str, person: &str, agent: &str, taken: u64) {
    seen(|m| {
        if m.rooms.get(room).copied().unwrap_or(0) + m.people != taken {
            return;
        }
        m.allowed.entry((room.to_owned(), person.to_owned())).or_default().insert(agent.to_owned());
    });
}

/// A take-back of `agent` in `room`: under every id of anyone in the room, fail closed until the next live check reads
/// the core again. The epoch moves in the same step, so a check or an allow that read the core before the --rm can't
/// write the allow back.
fn note_taken_back(room: &str, agent: &str) {
    seen(|m| {
        *m.rooms.entry(room.to_owned()).or_default() += 1;
        for ((r, _), allowed) in &mut m.allowed {
            if r == room {
                allowed.remove(agent);
            }
        }
    });
}

/// Whether the last live check found the core `Allowed` a person (under any of `ids`) for one of `agents` (the room's
/// agents now) in `room`. An agent that left the room no longer counts, whatever the core keeps.
pub fn allowed_now(ids: &[String], room: &str, agents: &[String]) -> bool {
    seen(|m| {
        ids.iter()
            .filter_map(|id| m.allowed.get(&(room.to_owned(), id.clone())))
            .any(|allowed| agents.iter().any(|a| allowed.contains(a)))
    })
}

/// What the owner set `person` as a monthly limit on `agent`, in dollars: theirs on the agent, else the fixed fallback.
pub async fn budget_for(person: &str, agent: &str) -> f64 {
    match crate::limits::members_of(agent).await {
        Ok(answer) => answer["budgets"][person].as_f64().filter(|b| *b > 0.0).unwrap_or(FALLBACK_BUDGET),
        Err(_) => FALLBACK_BUDGET,
    }
}

fn valid(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control)
}

/// Lets `person` use `agent` in `room` (the core's `people.roomGrant`, owner only) with `budget` dollars a month. Needs the
/// core as the authority: nothing else keeps a room grant.
pub async fn allow(hub: &Hub, room: &str, person: &str, agent: &str, budget: f64) -> Result<()> {
    if ![room, person, agent].iter().all(|s| valid(s)) {
        bail!("That isn't a room, a person and an agent.");
    }
    if !crate::api::authority::switched_now() {
        bail!(
            "Letting someone use an agent in one room needs the Kith core as the authority; it isn't on this computer yet."
        );
    }
    let params =
        json!({"agent": agent, "person": person, "room": room, "budget": budget.to_string(), "viaSwitch": true});
    let taken = epoch(room);
    crate::api::authority::owner_call("people.roomGrant", params, false).await?;
    note_allow(room, person, agent, taken);
    edit(&hub.store, |all| {
        all.retain(|g| !(g["room"] == room && g["person"] == person && g["agent"] == agent));
        all.push(
            json!({"room": room, "person": person, "agent": agent, "budget": budget, "at": crate::store::now_ms()}),
        );
    })
}

/// Takes the allow back in the core, then forgets it here. A missing one changes nothing.
pub async fn disallow(hub: &Hub, room: &str, person: &str, agent: &str) -> Result<bool> {
    if !crate::api::authority::switched_now() {
        bail!("Room allows live in the Kith core, which isn't the authority on this computer yet.");
    }
    let params = json!({"agent": agent, "person": person, "room": room, "remove": true, "viaSwitch": true});
    crate::api::authority::owner_call("people.roomGrant", params, false).await?;
    note_taken_back(room, agent);
    let mut had = false;
    edit(&hub.store, |all| {
        let before = all.len();
        all.retain(|g| !(g["room"] == room && g["person"] == person && g["agent"] == agent));
        had = all.len() != before;
    })?;
    Ok(had)
}

/// The allows of `person` (under any of `ids`) are forgotten here; the core forgets them on a removal itself and keeps them
/// across a revoke.
pub fn forget_person(store: &Store, ids: &[String]) {
    seen(|m| {
        m.people += 1;
        m.allowed.retain(|(_, id), _| !ids.contains(id));
    });
    let _ = edit(store, |all| all.retain(|g| !ids.iter().any(|id| g["person"] == id.as_str())));
}

/// `keep` or `drop` for `agent`, or the new value when `value` is given (the core's `people.agentGroups`, owner only).
pub async fn agent_group(agent: &str, value: Option<&str>) -> Result<String> {
    if !valid(agent) || value.is_some_and(|v| !matches!(v, "keep" | "drop")) {
        bail!("An agent's group setting is keep or drop.");
    }
    if !crate::api::authority::switched_now() {
        bail!("The group setting lives in the Kith core, which isn't the authority on this computer yet.");
    }
    let mut params = json!({"agent": agent, "viaSwitch": true});
    if let Some(v) = value {
        params["value"] = v.into();
    }
    let said = crate::api::authority::owner_call("people.agentGroups", params, value.is_none()).await?;
    Ok(said["value"].as_str().unwrap_or("keep").to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_reader_may_not_run() {
        assert!(Standing::Given.may_run() && Standing::Allowed.may_run() && !Standing::Reader.may_run());
    }

    #[test]
    fn an_allow_answered_after_a_take_back_does_not_seat_her() {
        let (room, agents) = ("allow-race-room", ["coder".to_owned()]);
        let ids = ["allow-race-jas".to_owned()];
        let taken = epoch(room);
        note_taken_back(room, "coder");
        note_allow(room, &ids[0], "coder", taken);
        assert!(!allowed_now(&ids, room, &agents));
        note_allow(room, &ids[0], "coder", epoch(room));
        assert!(allowed_now(&ids, room, &agents));
    }

    #[test]
    fn the_list_edits_and_forgets_a_person_under_any_id() {
        let s = Store::open(std::path::Path::new(":memory:")).unwrap();
        edit(&s, |a| a.push(json!({"room": "r", "person": "jas", "agent": "coder"}))).unwrap();
        edit(&s, |a| a.push(json!({"room": "r", "person": "ann", "agent": "coder"}))).unwrap();
        assert_eq!(list(&s).len(), 2);
        forget_person(&s, &["was-jas".to_owned(), "jas".to_owned()]);
        assert_eq!(list(&s), vec![json!({"room": "r", "person": "ann", "agent": "coder"})]);
    }
}
