//! The two facts of a group room with people (rooms with people, the core half), kept at the top level of the auth tables
//! like the bots' cap, as JSON in `authority_settings` (`ROOM_KEYS`):
//!
//! - `room_grants`: `{agent: {room: {person: {by, since}}}}`, "person P may use agent A in room R". It lets P start a turn of A
//!   in R and seats P's reader answer in it; it gives P nothing outside that room, and no row of the agent (so no `may`).
//!   Kept under the person's FIRST id (`first_id`: their oldest `was`, else their id), so any id they go by finds it, a rename has
//!   nothing to move and cannot race a revoke or an undo, and a removal forgets it. A suspension does not touch it (it is ONE fact on the person,
//!   see `revoke.rs`): the readers refuse a revoked person before they look at it, so a revoke ends it at once and an undo
//!   gives it back as it was.
//! - `agent_groups`: `{agent: "drop"}`, what the owner's turn of the agent does in a group with someone who lacks it: absent is
//!   keep (the owner's level, shaped as a room's), `drop` narrows it to the room's reader answer. Only the owner writes either.

use kith_kernel::secrets::{self, Ctx};
use serde_json::{Map, Value, json};

use super::write::{R, die, entry, is_agent_name, is_bot, need_person, usage};

/// What the agent does in a group with someone who lacks it.
pub(crate) const KEEP: &str = "keep";
pub(crate) const DROP: &str = "drop";

/// The longest room id the host makes is far under this; a bound for a key the owner reads back.
const ROOM_MAX: usize = 128;

fn table<'a>(auth: &'a mut Value, key: &str) -> &'a mut Map<String, Value> {
    super::write::tables(auth);
    let o = auth.as_object_mut().expect("tables() made it");
    let v = o
        .entry(key.to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    if !v.is_object() {
        *v = Value::Object(Map::new());
    }
    v.as_object_mut().expect("just made")
}

/// An empty table is no table: the key is gone, as the stores read it.
fn tidy(auth: &mut Value, key: &str) {
    if let Some(o) = auth.as_object_mut()
        && o.get(key)
            .and_then(Value::as_object)
            .is_some_and(Map::is_empty)
    {
        o.remove(key);
    }
}

/// `room-grant <agent> <person> <room> [--rm]`: person may (or, removed, may no longer) use the agent in the room. Adding
/// twice and removing what is not there change nothing. The owner and a bot are no one's grant here (the owner needs none, a
/// bot has its own rules), and a `room-` id is the host's own, never a person's.
pub(crate) fn room_grant(
    auth: &mut Value,
    c: &Ctx,
    agent: &str,
    person: &str,
    room: &str,
    remove: bool,
    budget: Option<&str>,
) -> R<Vec<String>> {
    if [agent, person, room]
        .iter()
        .any(|s| s.chars().any(char::is_control))
    {
        return usage("an agent, person or room may not hold a newline or other control character");
    }
    if !is_agent_name(agent) {
        return usage("room-grant <agent> <person> <room> [--rm]");
    }
    if room.is_empty() || room.len() > ROOM_MAX {
        return usage(format!("a room id is 1 to {ROOM_MAX} characters"));
    }
    let current = secrets::canonical(auth, person);
    need_person(auth, &current)?;
    let pid = secrets::first_id(auth, &current);
    if secrets::is_owner(auth, &current) {
        return die("the owner uses every agent in every room already");
    }
    if is_bot(auth, &current) {
        return die(format!("{current} is a bot: a bot is not given a room"));
    }
    let grants = table(auth, "room_grants");
    if remove {
        let rooms = grants.get_mut(agent).and_then(Value::as_object_mut);
        if let Some(rooms) = rooms {
            if let Some(people) = rooms.get_mut(room).and_then(Value::as_object_mut) {
                people.shift_remove(&pid);
            }
            rooms.retain(|_, p| p.as_object().is_some_and(|p| !p.is_empty()));
        }
        grants.retain(|_, r| r.as_object().is_some_and(|r| !r.is_empty()));
        tidy(auth, "room_grants");
        return Ok(vec![format!("{pid} may not use {agent} in {room}")]);
    }
    let people = entry(entry(grants, agent), room);
    if !people.contains_key(&pid) {
        // a clock in milliseconds is far inside i64
        #[allow(clippy::cast_possible_truncation)]
        let at = c.now_ms as i64;
        people.insert(pid.clone(), json!({"by": null, "since": at}));
    }
    // Dollars a calendar month of her turns of the agent, as `budget=` of a membership; none means she may not spend.
    if let Some(b) = budget {
        let row = entry(people, &pid);
        if b.is_empty() {
            row.remove("budget");
        } else if b.parse::<f64>().is_ok_and(|f| f.is_finite() && f >= 0.0) {
            row.insert("budget".to_owned(), json!(b));
        } else {
            return usage("a budget is dollars a month, e.g. 5");
        }
    }
    Ok(vec![format!("{pid} may use {agent} in {room}")])
}

/// The agent's setting: `keep` (the default) or `drop`.
pub(crate) fn groups_of(auth: &Value, agent: &str) -> &'static str {
    match auth
        .get("agent_groups")
        .and_then(|g| g.get(agent))
        .and_then(Value::as_str)
    {
        Some(DROP) => DROP,
        _ => KEEP,
    }
}

/// `agent-groups <agent> [keep|drop]`: reads the setting, or sets it. Setting `keep` removes the row (the default); every
/// agent may be set, shared or not. The line it prints, and the value now.
pub(crate) fn agent_groups(
    auth: &mut Value,
    agent: &str,
    value: Option<&str>,
) -> R<(Vec<String>, &'static str)> {
    if agent.chars().any(char::is_control) || !is_agent_name(agent) {
        return usage("agent-groups <agent> [keep|drop]");
    }
    match value {
        None => {}
        Some(KEEP) => {
            table(auth, "agent_groups").shift_remove(agent);
            tidy(auth, "agent_groups");
        }
        Some(DROP) => {
            table(auth, "agent_groups").insert(agent.to_owned(), json!(DROP));
        }
        Some(_) => return usage("agent-groups <agent> [keep|drop]"),
    }
    let now = groups_of(auth, agent);
    Ok((
        vec![format!("{agent} in a group with people who lack it: {now}")],
        now,
    ))
}

/// Whether `person` (an id as the tables know it now) may use `agent` in `room`.
pub(crate) fn granted_in(auth: &Value, agent: &str, room: &str, person: &str) -> bool {
    auth.get("room_grants")
        .and_then(|g| g.get(agent))
        .and_then(|r| r.get(room))
        .and_then(|p| p.get(person))
        .is_some_and(Value::is_object)
}

/// `forget`: these ids are gone from every room.
pub(super) fn forget(auth: &mut Value, ids: &[&str]) {
    let Some(grants) = auth.get_mut("room_grants").and_then(Value::as_object_mut) else {
        return;
    };
    for rooms in grants.values_mut().filter_map(Value::as_object_mut) {
        for people in rooms.values_mut().filter_map(Value::as_object_mut) {
            people.retain(|p, _| !ids.contains(&p.as_str()));
        }
        rooms.retain(|_, p| p.as_object().is_some_and(|p| !p.is_empty()));
    }
    grants.retain(|_, r| r.as_object().is_some_and(|r| !r.is_empty()));
    tidy(auth, "room_grants");
}
