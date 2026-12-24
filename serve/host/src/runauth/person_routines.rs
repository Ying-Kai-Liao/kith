//! `routineAdd`, `routines` and `routineRemove` for a guest's own chat: an invited person's agent sets, lists and removes
//! that person's routines on that agent, and nothing else.
//!
//! Who asks is the token's alone ([`Mine`], made only from a [`RunIdentity`]): an `agent`, `person` or `caller` in the request
//! is not read. Every `schedule.*` call goes through [`PersonCore::schedule`], which writes `caller: {person}` last, because
//! a call without it is the owner's. The core judges the share again (`core/runtime/src/schedules/person.rs`), and a core
//! from before `caller` refuses the unknown param, so nothing is ever done as the owner there.
//!
//! Which runs may ask: only the process of a guest's own 1:1 app chat, which [`offer_to_chat`] gave a key. The token alone
//! is not enough, as a run started by this one (a helper) inherits it, and the kernel drops the key's name from every run it
//! launches. So a room's turn, a bot guest, a scheduled run, a channel thread, a resumed run and a helper are all refused.
//!
//! The switch (`kith-auth routines`) off, or the share gone: all three are refused, the listing too. The core would still
//! list and remove with the switch off, so the host reads the switch first (`people.listPeople`).

use super::routines::{self, Call as Args, MIN_GAP_SECS, UNATTENDED_MAX as PERSON_MAX, When, refusal, slug};
use super::{Response, RunGrant, RunIdentity, TokenScope, TokenTable, digest};
use crate::LockExt as _;
use crate::core_front::{Answer, call_owner, process_folders};
use crate::followups::task_hash;
use crate::hub::Hub;
use crate::store::Store;
use kith_kernel::schedule::{Trigger, Zone};
use serde_json::{Map, Value, json};
use std::sync::{Arc, Mutex};

/// The name of the key in the run's environment. `KITH_RUN_` names are also kept out of a held terminal's environment.
pub const KEY_ENV: &str = "KITH_RUN_ROUTINES";
/// The longest id the core takes for a person's job.
const ID_MAX: usize = 40;

const NOT_ON: &str = "routines are not turned on for you on this agent; the owner can turn them on";
const NOT_HERE: &str = "routines can only be set in your own chat with this agent, not from another run of it";
const IN_A_ROOM: &str = "routines can't be set from a group room; ask in your own chat with this agent";
const NO_JOB: &str = "you have no routine with that id";
const UNAVAILABLE: &str = "routines can't be reached right now; try again later";
const OLD_CORE: &str = "routines need a newer version on this computer; the owner can update it";
const NEEDS_TZ: &str = "a cron needs tz, the time zone of the person asking: ask them where they are and pass the IANA \
                        name, such as Europe/Paris";

/// One lock around an add's count and write, so two runs racing cannot pass the cap together.
static LOCK: Mutex<()> = Mutex::new(());

/// The person and the agent a call is for: the token's, never a request's. Made only by [`parse`].
#[derive(Debug, PartialEq, Eq)]
pub struct Mine {
    agent: String,
    person: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Call {
    mine: Mine,
    args: Args,
}

/// The key for the process of a chat, when that chat is one that may set routines: `person`'s own 1:1 app chat with `agent`,
/// on an engine that holds a guest to their tools. `None` for every other (a room, a bot guest, another engine). The host
/// offers it whether or not the switch is on, so that the agent can tell the person why it can't.
pub fn offer_to_chat(
    store: &Store,
    grant: &RunGrant,
    person: &str,
    agent: &str,
    room: &str,
    other_engine: bool,
) -> Option<(String, String)> {
    let own = !other_engine
        && !crate::chat::room_turn::is_room_person(person)
        && room == crate::agent::hq::room_of(agent, Some(person), None)
        && store.person(person).is_some();
    own.then(|| grant.offer_routines()).flatten()
}

fn refuse(reason: &str, detail: &str) -> Response {
    Response::Line(refusal(reason, detail))
}

/// Checks a guest's routine request. Refusals are `{ok: false, reason, detail}`, each `detail` a sentence the agent can
/// pass on.
pub fn parse(table: &TokenTable, method: &str, req: &Value, identity: &RunIdentity) -> Result<Call, Response> {
    if identity.scope != TokenScope::Guest {
        return Err(Response::refused("not authorized"));
    }
    let own_room = crate::agent::hq::room_of(&identity.agent, Some(&identity.person), None);
    let group = !identity.members.is_empty()
        || crate::chat::room_turn::is_room_person(&identity.person)
        || identity.room.as_ref().is_some_and(|r| !r.starts_with("1:1:"));
    if group {
        return Err(refuse("room", IN_A_ROOM));
    }
    let keyed = req["key"]
        .as_str()
        .is_some_and(|key| table.routine_keys.locked().get(&identity.run_id).is_some_and(|held| *held == digest(key)));
    if !keyed || identity.room.as_deref() != Some(own_room.as_str()) {
        return Err(refuse("not-here", NOT_HERE));
    }
    let args = routines::args(method, req)?;
    Ok(Call { mine: Mine { agent: identity.agent.clone(), person: identity.person.clone() }, args })
}

/// Answers one call. Blocking work (the core) runs off the workers.
pub async fn answer(hub: &Arc<Hub>, call: Call) -> Value {
    let on = matches!(hub.routines.detached.gate(), crate::detached::switch::Gate::Core);
    let done = tokio::task::spawn_blocking(move || {
        let core = PersonCore {
            on,
            ask: |method: &str, params: &Value, repeatable: bool| {
                call_owner(&process_folders(), method, params, repeatable)
            },
        };
        run(&core, call, crate::store::now_ms())
    })
    .await;
    done.unwrap_or_else(|_| refusal("unavailable", UNAVAILABLE))
}

/// One of a guest's calls as [`answer`] makes it, over a test's own core: for the tests that run a routine end to end.
#[cfg(test)]
pub(crate) fn call_for_test(
    folders: &kith_kernel::paths::Paths,
    agent: &str,
    person: &str,
    method: &str,
    req: &Value,
) -> Value {
    let Ok(args) = routines::args(method, req) else { panic!("{method}: bad arguments {req}") };
    let mine = Mine { agent: agent.to_owned(), person: person.to_owned() };
    let core = PersonCore {
        on: true,
        ask: |method: &str, params: &Value, repeatable: bool| call_owner(folders, method, params, repeatable),
    };
    run(&core, Call { mine, args }, crate::store::now_ms())
}

/// The core, as a guest's call sees it: `ask` is the way to its owner socket (tests stand in for it).
pub struct PersonCore<A: Fn(&str, &Value, bool) -> Answer> {
    /// Whether the core owns the schedules.
    pub on: bool,
    pub ask: A,
}

impl<A: Fn(&str, &Value, bool) -> Answer> PersonCore<A> {
    /// The one way to a `schedule.*` row from here: the agent and the caller are written over whatever `params` holds.
    fn schedule(&self, mine: &Mine, method: &str, mut params: Map<String, Value>, repeatable: bool) -> Answer {
        params.insert("agent".into(), json!(mine.agent));
        params.insert("caller".into(), json!({"person": mine.person}));
        (self.ask)(method, &Value::Object(params), repeatable)
    }

    /// Whether the person's own share of the agent is there now with routines on. `None`: the core did not say.
    fn switched_on(&self, mine: &Mine) -> Option<bool> {
        let Answer::Done(said) = (self.ask)("people.listPeople", &json!({"withWas": true}), true) else {
            return None;
        };
        let rows = said["rows"].as_array()?;
        // The token holds the id from the run's start: a rename since then keeps it in `was`.
        let row = rows.iter().find(|r| r["id"] == mine.person.as_str()).or_else(|| {
            rows.iter().find(|r| r["was"].as_array().is_some_and(|w| w.iter().any(|x| *x == mine.person.as_str())))
        });
        Some(row.is_some_and(|r| {
            r["revoked"] == false
                && r["owner"] == false
                && r["bot_of"] == ""
                && r["agents"].as_array().is_some_and(|agents| {
                    agents
                        .iter()
                        .any(|a| a["agent"] == mine.agent.as_str() && a["via"] == "own" && a["routines"] == true)
                })
        }))
    }
}

/// The floor between two fires over a whole day of the clock. [`routines::trigger`] looks at the next few fires only, so a
/// long list of minutes can hide a short gap; the days of the cron are left out, which can only find more of them.
fn keeps_the_floor_all_day(expr: &str) -> bool {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    // `@hourly` and the like are an hour apart or more.
    let [minute, hour, _, _, _] = fields[..] else { return true };
    let Ok(utc) = Zone::parse("UTC") else { return false };
    let day = Trigger::Cron { expr: format!("{minute} {hour} * * *"), tz: utc };
    let floor = i64::try_from(MIN_GAP_SECS * 1000).unwrap_or(i64::MAX);
    // 2027-01-01T00:00:00Z, and a day and the next midnight from there.
    let start: i64 = 1_798_761_600_000;
    let (mut at, mut first) = (start, true);
    while at < start + 26 * 3_600_000 {
        let Some(next) = day.next_after(at) else { break };
        if !first && next - at < floor {
            return false;
        }
        (at, first) = (next, false);
    }
    true
}

/// The answer to one call, with the core as an argument.
pub fn run<A: Fn(&str, &Value, bool) -> Answer>(core: &PersonCore<A>, call: Call, now: i64) -> Value {
    let Call { mine, args } = call;
    if !core.on {
        return refusal("unavailable", "routines aren't running on this computer yet");
    }
    match core.switched_on(&mine) {
        Some(true) => {}
        Some(false) => return refusal("off", NOT_ON),
        None => return refusal("unavailable", UNAVAILABLE),
    }
    match args {
        Args::List => match listed(core, &mine) {
            Ok(jobs) => json!({"ok": true, "routines": jobs.iter().map(|j| json!({
                "id": j["id"], "name": j["name"], "task": j["task"], "schedule": j["trigger"],
                "next": j["next"], "paused": j["paused"], "last": j["last"],
            })).collect::<Vec<_>>()}),
            Err(refused) => refused,
        },
        Args::Add(add) => {
            if let When::Cron { expr, tz } = &add.when {
                // `local` is this Mac's zone, which need not be the person's.
                if tz.as_deref().is_none_or(|z| z == "local") {
                    return refusal("bad-input", NEEDS_TZ);
                }
                if !keeps_the_floor_all_day(expr) {
                    return refusal("too-often", "a routine runs at most every 5 minutes");
                }
            }
            let trigger = match routines::trigger(&add.when, now) {
                Ok(t) => t,
                Err(refused) => return refused,
            };
            let id = match &add.id {
                Some(id) if id.len() > ID_MAX || !id.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c)) => {
                    return refusal("bad-input", "id is 1 to 40 letters, digits, - or _");
                }
                Some(id) => id.clone(),
                None => add
                    .name
                    .as_deref()
                    .map(slug)
                    .filter(|s| !s.is_empty())
                    .or_else(|| Some(slug(&add.task)).filter(|s| !s.is_empty()))
                    .unwrap_or_else(|| task_hash(&add.task)[..12].to_owned()),
            };
            let _lock = LOCK.locked();
            let jobs = match listed(core, &mine) {
                Ok(jobs) => jobs,
                Err(refused) => return refused,
            };
            if jobs.iter().filter(|j| j["id"] != id.as_str()).count() >= PERSON_MAX {
                return refusal(
                    "cap",
                    "you already have as many routines as you may keep on this agent; remove one first",
                );
            }
            let mut put = Map::new();
            put.insert("id".into(), json!(id));
            put.insert("name".into(), json!(add.name.unwrap_or_else(|| add.task.chars().take(60).collect())));
            put.insert("task".into(), json!(add.task));
            match &add.when {
                When::Cron { expr, tz } => {
                    put.insert("cron".into(), json!(expr));
                    put.insert("tz".into(), json!(tz));
                }
                _ => {
                    put.insert("trigger".into(), serde_json::to_value(&trigger).unwrap_or(Value::Null));
                }
            }
            if let Some(s) = add.timeout {
                put.insert("timeout".into(), json!(s));
            }
            match core.schedule(&mine, "schedule.put", put, false) {
                Answer::Done(said) => json!({"ok": true, "id": id, "replaced": said["replaced"] == true}),
                Answer::Refused(why) => refused_put(&why),
                Answer::Down { .. } => refusal("unavailable", UNAVAILABLE),
            }
        }
        Args::Remove(id) => {
            let params = Map::from_iter([("id".to_owned(), json!(id))]);
            match core.schedule(&mine, "schedule.drop", params, false) {
                Answer::Done(_) => json!({"ok": true}),
                // The core's one answer for a job that is not theirs and for one that is not there.
                Answer::Refused(why) if why.contains("no job '") => refusal("not-found", NO_JOB),
                Answer::Refused(why) if why.contains("unknown param caller") => refusal("unavailable", OLD_CORE),
                Answer::Refused(why) if why.contains("no agent '") => refusal("off", NOT_ON),
                Answer::Refused(_) | Answer::Down { .. } => refusal("unavailable", UNAVAILABLE),
            }
        }
    }
}

/// The person's own jobs. The core's words are never passed on: they can name what a guest is not told.
fn listed<A: Fn(&str, &Value, bool) -> Answer>(core: &PersonCore<A>, mine: &Mine) -> Result<Vec<Value>, Value> {
    match core.schedule(mine, "schedule.jobs", Map::new(), true) {
        Answer::Done(said) => said["jobs"].as_array().cloned().ok_or_else(|| refusal("unavailable", UNAVAILABLE)),
        Answer::Refused(why) if why.contains("unknown param caller") => Err(refusal("unavailable", OLD_CORE)),
        // A share gone since the switch was read: the core says of the agent what it says of one that is not there.
        Answer::Refused(why) if why.contains("no agent '") => Err(refusal("off", NOT_ON)),
        Answer::Refused(_) | Answer::Down { .. } => Err(refusal("unavailable", UNAVAILABLE)),
    }
}

fn refused_put(why: &str) -> Value {
    if why.contains("not turned on") || why.contains("no agent '") {
        refusal("off", NOT_ON)
    } else if why.contains("can't save a job with the id") {
        refusal("bad-input", "that id can't be used; choose another")
    } else if why.contains("never fires") || why.contains("in the future") {
        refusal("bad-input", "that schedule never fires; pick a time ahead")
    } else {
        refusal("unavailable", "the routine wasn't saved; try again later")
    }
}

#[cfg(test)]
#[path = "person_routines_tests.rs"]
mod tests;
