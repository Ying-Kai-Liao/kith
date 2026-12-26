//! C0 of rooms with people: the grant of a "room person" (`room-<id>`), the MEET of every current person's
//! `kith-auth resolve` answer for the agent. While a room has any person, the agent's turns in it run on this grant, so
//! nobody in the room can be answered with more than they could get alone (design rule R5).
//!
//! `room_grant` is a pure function of the answers. `resolve_basis` runs `kith-auth resolve` through the router (the same
//! call `assemble` makes, so it works with the authority switched or not) and feeds it. `launch_answer` is what the launch
//! of a room person (`KITH_PERSON=room-<id>`, set by the host for a turn of a group room with people) takes in place of
//! one `resolve`: the basis is `KITH_ROOM_MEMBERS`, and the run spends the cap of its author (`KITH_ROOM_AUTHOR`; `*` is nobody seated, and nobody's cap).
//!
//! The rules, field by field (a person's answer is the widest the meet may be on that field):
//! - mode: the strictest. `default` < `acceptEdits`; a free-shell mode (`bypassPermissions`, `auto`) counts as
//!   `acceptEdits` and is never the result; any other mode is not understood, so the launch is refused.
//! - deny: the union. helpers: the intersection. trusted: AND. access (read, write, domains): the intersection, where a
//!   folder survives as the narrower of two nested ones (the cover `held` in kith-auth gives: write covers read).
//! - jobs, doors: the intersection of each person's own (`resolve` already cuts a person's to the package as it is now, and a
//!   bot's to its owner's): the door a start would pass for every person (`kith-auth door --basis` asks every person), so the grant
//!   lists no door a start would refuse. A person's untick later is seen by that start, not here.
//! - model: the agent's own (empty here). env: empty (a service profile lent to every basis person waits for S-a).
//! - the owner is not a room person: an answer with `owner: true`, or an empty id (which `is_owner` counts as the
//!   owner and `resolve` answers as `acting()`), is a refusal.
//! - a non-owner answer must carry `held: false`, `mode`, `deny`, `helpers`, `access` (read, write, domains) and
//!   `trusted`, each of the right JSON type; kith-auth always prints them. A missing or mistyped one, or a non-string
//!   entry in any list (it would widen `deny`), is a refusal, never read as none.
//! - a seated person who is not on the agent (`resolve --room`, access/rules/room.rs): her own turn is refused unless the owner
//!   gave her the agent in this room (then she is the reader: default mode, nothing beyond the box). In the owner's turn she is left
//!   out of the meet while the agent's setting is keep (she stays in `KITH_ROOM_MEMBERS`, so notes and memory narrow by her; no
//!   job or door is listed then, a door start asks her too) and is the reader's row under drop. With nobody else, keep is the
//!   owner's level shaped as a room's (acceptEdits at most, trusted, no env, jobs or doors): never the owner's own answer, which
//!   would load the owner's memory and keys into a room she reads. A turn another person started narrows by her reader row.
//!   The host must call a turn the owner's only when every message it answers is the owner's own.
//! - fail closed: no basis, an answer that is not allowed, is held (out of sync) or does not parse, is a refusal.

use super::settings::Member;
use crate::secrets;
use serde_json::{Map, Value};
use std::collections::BTreeSet;

/// Why a room person can not launch. Never a partial grant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A room person's basis is its people; with none there is nothing to meet.
    NoBasis,
    /// One basis person's answer says no (revoked, suspended, not on the agent, out of sync) or could not be read.
    Person { person: String, why: String },
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::NoBasis => f.write_str("a room person needs at least one person in the room"),
            Refusal::Person { person, why } => {
                write!(f, "{person} can't use this agent here: {why}")
            }
        }
    }
}

/// What a room person's turn may have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomGrant {
    pub agent: String,
    pub mode: String,
    pub deny: Vec<String>,
    pub helpers: Vec<String>,
    pub trusted: bool,
    pub read: Vec<String>,
    pub write: Vec<String>,
    pub domains: Vec<String>,
    /// The agent's own model: left empty so the launch picks the agent's.
    pub model: String,
    /// The jobs ticked for every basis person, and those people's doors in common (see the module's rules).
    pub jobs: Vec<String>,
    pub doors: Vec<String>,
    pub env: Map<String, Value>,
}

impl RoomGrant {
    /// The shape the settings read (`Member`): a guest whose mode, deny and trust are the meet's.
    pub fn member(&self, id: &str) -> Member {
        Member {
            owner: false,
            id: id.to_owned(),
            trusted: self.trusted,
            mode: self.mode.clone(),
            deny: self.deny.clone(),
        }
    }
}

const FREE_SHELL: [&str; 2] = ["bypassPermissions", "auto"];

/// 0 for default, 1 for acceptEdits; a free shell is capped to acceptEdits. `None`: not a mode we know.
fn rank(mode: &str) -> Option<u8> {
    match mode {
        "default" => Some(0),
        "acceptEdits" => Some(1),
        m if FREE_SHELL.contains(&m) => Some(1),
        _ => None,
    }
}

fn mode_name(rank: u8) -> &'static str {
    if rank == 0 { "default" } else { "acceptEdits" }
}

/// A list of strings; anything else (missing, not a list, a non-string entry) is `None`.
fn strings(v: Option<&Value>) -> Option<Vec<String>> {
    v?.as_array()?
        .iter()
        .map(|x| x.as_str().map(str::to_owned))
        .collect()
}

fn within(path: &str, root: &str) -> bool {
    path == root || path.starts_with(&format!("{}/", root.trim_end_matches('/')))
}

/// The folders both lists cover: for each pair, the narrower when one holds the other.
fn narrow(a: &BTreeSet<String>, b: &BTreeSet<String>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for x in a {
        for y in b {
            if within(x, y) {
                out.insert(x.clone());
            } else if within(y, x) {
                out.insert(y.clone());
            }
        }
    }
    out
}

/// One person's answer, read for the meet.
struct Basis {
    rank: u8,
    deny: BTreeSet<String>,
    helpers: BTreeSet<String>,
    trusted: bool,
    read: BTreeSet<String>,
    write: BTreeSet<String>,
    domains: BTreeSet<String>,
    jobs: BTreeSet<String>,
    doors: BTreeSet<String>,
}

fn read_basis(r: &Value) -> Result<Basis, Refusal> {
    let id = r
        .get("person")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let fail = |why: &str| Refusal::Person {
        person: id.clone(),
        why: why.to_owned(),
    };
    if !r.is_object() {
        return Err(fail("its answer could not be read"));
    }
    if r.get("held").and_then(Value::as_bool) != Some(false) {
        return Err(fail("this computer is out of sync with the Kith cloud"));
    }
    if r.get("allowed").and_then(Value::as_bool) != Some(true) {
        let why = r
            .get("why")
            .and_then(Value::as_str)
            .filter(|w| !w.is_empty());
        return Err(fail(why.unwrap_or("not allowed")));
    }
    if id.is_empty() || r.get("owner").and_then(Value::as_bool) != Some(false) {
        return Err(fail("the owner is not a room person"));
    }
    let bad = |field: &str| fail(&format!("its answer has no usable {field}"));
    let mode = r
        .get("mode")
        .and_then(Value::as_str)
        .ok_or_else(|| bad("mode"))?;
    let rank = rank(mode).ok_or_else(|| fail("its permission mode is not one a room can use"))?;
    let list = |v: Option<&Value>, field: &str| {
        strings(v)
            .map(|l| l.into_iter().collect::<BTreeSet<String>>())
            .ok_or_else(|| bad(field))
    };
    let access = r.get("access").filter(|a| a.is_object());
    let access_list = |k: &str| list(access.and_then(|a| a.get(k)), &format!("access.{k}"));
    let write = access_list("write")?;
    // write covers read
    let read: BTreeSet<String> = access_list("read")?
        .into_iter()
        .chain(write.iter().cloned())
        .collect();
    Ok(Basis {
        rank,
        deny: list(r.get("deny"), "deny")?,
        helpers: list(r.get("helpers"), "helpers")?,
        trusted: r
            .get("trusted")
            .and_then(Value::as_bool)
            .ok_or_else(|| bad("trusted"))?,
        read,
        write,
        domains: access_list("domains")?,
        jobs: list(r.get("jobs"), "jobs")?,
        doors: list(r.get("doors"), "doors")?,
    })
}

fn meet(
    acc: Option<BTreeSet<String>>,
    next: &BTreeSet<String>,
    both: fn(&BTreeSet<String>, &BTreeSet<String>) -> BTreeSet<String>,
) -> BTreeSet<String> {
    match acc {
        None => next.clone(),
        Some(a) => both(&a, next),
    }
}

fn same(a: &BTreeSet<String>, b: &BTreeSet<String>) -> BTreeSet<String> {
    a.intersection(b).cloned().collect()
}

/// What one seated person is to the meet of this turn.
enum Seat {
    Row(Box<Basis>),
    /// Not on the agent, and the turn is the owner's under the agent's keep setting: they sit in the room (the run's
    /// members, so notes and memory still narrow by them) and add nothing to the grant.
    Skip,
}

/// Whose turn it is, to one seated person.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Whose {
    Owner,
    /// This seat's own: found by the basis entry the host seated them under, never by the answer's `person`, which is
    /// their current id while the host names the author by their first one (R-rename).
    Theirs,
    Another,
}

/// One seated person of a turn, from their `resolve --room` answer.
fn seat(r: &Value, whose: Whose) -> Result<Seat, Refusal> {
    let allowed = r.get("allowed").and_then(Value::as_bool) == Some(true);
    let room = r.get("room").filter(|x| x.is_object());
    let reader = room
        .and_then(|x| x.get("reader"))
        .and_then(Value::as_object);
    let (false, Some(room), Some(reader), Some(false)) = (
        allowed,
        room,
        reader,
        r.get("held").and_then(Value::as_bool),
    ) else {
        return read_basis(r).map(|b| Seat::Row(Box::new(b)));
    };
    // Her own turn needs the grant: without it she is refused, whoever else is seated.
    if whose == Whose::Theirs {
        let id = r.get("person").and_then(Value::as_str).unwrap_or_default();
        return Err(Refusal::Person {
            person: id.to_owned(),
            why: "they were not given this agent in this room".to_owned(),
        });
    }
    // The owner's turn keeps the owner's level unless the agent's setting says drop to theirs.
    if whose == Whose::Owner && room.get("drop").and_then(Value::as_bool) != Some(true) {
        return Ok(Seat::Skip);
    }
    let mut row = r.clone();
    if let Some(o) = row.as_object_mut() {
        o.extend(reader.clone());
        o.insert("allowed".to_owned(), true.into());
    }
    read_basis(&row).map(|b| Seat::Row(Box::new(b)))
}

/// The owner's level, shaped as a room's turn: what a grant over nobody else is (the owner is not a room person, so there
/// is no answer of theirs to read). A free shell is capped as for anyone, no key is lent (`env` is empty in a room's answer),
/// and no job or door, which an ask to the owner covers.
fn owner_basis() -> Basis {
    Basis {
        rank: 1,
        deny: BTreeSet::new(),
        helpers: BTreeSet::new(),
        trusted: true,
        read: BTreeSet::new(),
        write: BTreeSet::new(),
        domains: BTreeSet::new(),
        jobs: BTreeSet::new(),
        doors: BTreeSet::new(),
    }
}

/// [`room_grant`] for a turn started by the person of `basis[author]` (`None`: the owner), from the `resolve --room` answers
/// of the people seated: a seated person who is not on the agent is the reader's answer in a turn that is theirs to be
/// narrowed by (`drop`, or a person started it), is left out of the meet in the owner's turn under `keep`, and refuses their
/// own turn.
pub fn room_grant_in(
    agent: &str,
    basis: &[Value],
    author: Option<usize>,
) -> Result<RoomGrant, Refusal> {
    grant_in(agent, basis, author.map_or(Asked::Owner, Asked::Seat))
}

/// Who asked for a turn, as the launch reads `KITH_ROOM_AUTHOR`.
#[derive(Clone, Copy)]
enum Asked {
    /// Unset: the owner's own turn.
    Owner,
    /// The person of this basis entry.
    Seat(usize),
    /// `*` ([`NOBODY`]): no seated person, a scheduled run. Everyone seated is "someone else", so it is never wider than
    /// any seated person's own turn, and one who lacks the agent narrows it to the reader instead of being skipped.
    Nobody,
}

fn grant_in(agent: &str, basis: &[Value], author: Asked) -> Result<RoomGrant, Refusal> {
    if basis.is_empty() {
        return Err(Refusal::NoBasis);
    }
    if matches!(author, Asked::Seat(a) if a >= basis.len()) {
        return Err(Refusal::Person {
            person: String::new(),
            why: "they are not in the room".to_owned(),
        });
    }
    let mut rows = Vec::new();
    let mut skipped = false;
    for (i, r) in basis.iter().enumerate() {
        let whose = match author {
            Asked::Owner => Whose::Owner,
            Asked::Seat(a) if a == i => Whose::Theirs,
            Asked::Seat(_) | Asked::Nobody => Whose::Another,
        };
        match seat(r, whose)? {
            Seat::Row(b) => rows.push(*b),
            Seat::Skip => skipped = true,
        }
    }
    if rows.is_empty() {
        rows.push(owner_basis());
    }
    let mut grant = meet_of(agent, &rows);
    if skipped {
        // A door start asks every person of the room (`KITH_ROOM_MEMBERS`) and would refuse the one who lacks the agent, and
        // a job is the deploy side: neither is listed, so the grant never lists what a start would refuse.
        grant.doors.clear();
        grant.jobs.clear();
    }
    Ok(grant)
}

/// The meet of the basis people's `kith-auth resolve` answers for `agent`, or why there is none.
pub fn room_grant(agent: &str, basis: &[Value]) -> Result<RoomGrant, Refusal> {
    if basis.is_empty() {
        return Err(Refusal::NoBasis);
    }
    let rows = basis
        .iter()
        .map(read_basis)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(meet_of(agent, &rows))
}

fn meet_of(agent: &str, rows: &[Basis]) -> RoomGrant {
    let rank = rows.iter().map(|b| b.rank).min().unwrap_or(0);
    let mut deny = BTreeSet::new();
    let mut trusted = true;
    let (mut helpers, mut domains, mut read, mut write) = (None, None, None, None);
    let (mut jobs, mut doors) = (None, None);
    for b in rows {
        deny.extend(b.deny.iter().cloned());
        trusted &= b.trusted;
        helpers = Some(meet(helpers, &b.helpers, same));
        domains = Some(meet(domains, &b.domains, same));
        jobs = Some(meet(jobs, &b.jobs, same));
        doors = Some(meet(doors, &b.doors, same));
        read = Some(meet(read, &b.read, narrow));
        write = Some(meet(write, &b.write, narrow));
    }
    let list = |s: Option<BTreeSet<String>>| s.unwrap_or_default().into_iter().collect::<Vec<_>>();
    RoomGrant {
        agent: agent.to_owned(),
        mode: mode_name(rank).to_owned(),
        deny: deny.into_iter().collect(),
        helpers: list(helpers),
        trusted,
        read: list(read),
        write: list(write),
        domains: list(domains),
        model: String::new(),
        jobs: list(jobs),
        doors: list(doors),
        env: Map::new(),
    }
}

/// The `KITH_ROOM_AUTHOR` of a run nobody seated asked for (a scheduled one). Never a person's id: ids start with a letter or
/// digit, and `launch_answer` refuses it among the people anyway.
pub const NOBODY: &str = "*";

/// Whether `person` is a room person's id (the host's own, never a human's: kith-auth refuses to create one).
pub fn is_room_person(person: &str) -> bool {
    person.starts_with("room-")
}

/// The answer of `resolve` the launch reads for a room person: the grant of its basis (the people in `KITH_ROOM_MEMBERS`),
/// and the cap of the author of the message that asked (`KITH_ROOM_AUTHOR`; none is the owner, who has none; `*` is nobody seated, a scheduled run: every seat is someone else's, no cap).
///
/// Fail closed, as `room_grant`: no room or no basis, a basis person who may not use the agent, an author who is not in
/// the basis, a held or unreadable answer for any of them, is a refusal and no launch.
pub fn launch_answer(
    sctx: &secrets::Ctx,
    agent: &str,
    id: &str,
    room: &str,
    members: &str,
    author: &str,
) -> Result<Value, Refusal> {
    if room.is_empty() {
        return Err(Refusal::NoBasis);
    }
    let basis: Vec<String> = members
        .split(',')
        .map(|m| m.trim().to_lowercase())
        .filter(|m| !m.is_empty())
        .collect();
    let author = author.trim();
    let nobody = author == NOBODY;
    if basis.iter().any(|p| p == NOBODY) {
        return Err(Refusal::Person {
            person: NOBODY.to_owned(),
            why: "that is not a person".to_owned(),
        });
    }
    if !author.is_empty() && !nobody && !basis.iter().any(|p| p == author) {
        return Err(Refusal::Person {
            person: author.to_owned(),
            why: "they are not in the room".to_owned(),
        });
    }
    let grant = resolve_basis(sctx, agent, &basis, room, author)?;
    // The author's own cap: their answer says it (the budget and the agent it is for), and the launch holds the run to
    // the ledger of their runs.
    // Nobody seated asked: the owner pays, so no person's cap is read or charged.
    let (budget, budget_agent, person_budget, person_was) = if author.is_empty() || nobody {
        (Value::Null, Value::Null, Value::Null, Value::Null)
    } else {
        let mut c = sctx.clone();
        c.person = Some(author.to_owned());
        let args = [agent.to_owned(), "--room".to_owned(), room.to_owned()];
        let o = secrets::run(&c, "resolve", &args);
        let a = (o.code == 0)
            .then(|| serde_json::from_str::<Value>(&o.stdout).ok())
            .flatten()
            .ok_or_else(|| Refusal::Person {
                person: author.to_owned(),
                why: "kith-auth resolve failed".to_owned(),
            })?;
        (
            a.get("budget").cloned().unwrap_or(Value::Null),
            a.get("budget_agent").cloned().unwrap_or(Value::Null),
            a.get("person_budget").cloned().unwrap_or(Value::Null),
            a.get("person_was").cloned().unwrap_or(Value::Null),
        )
    };
    let mut answer = serde_json::json!({
        "allowed": true, "held": false, "owner": false, "why": "",
        "person": id, "name": "", "lang": "", "tz": "", "model": grant.model,
        "mode": grant.mode, "deny": grant.deny, "trusted": grant.trusted, "helpers": grant.helpers,
        "access": {"read": grant.read, "write": grant.write, "domains": grant.domains},
        "jobs": grant.jobs, "doors": grant.doors, "was": [], "rooms": [], "env": {},
    });
    // Absent when there is no cap (a present null would read as the text "None").
    for (key, value) in [
        ("budget", budget),
        ("budget_agent", budget_agent),
        ("person_budget", person_budget),
        ("person_was", person_was),
    ] {
        if !value.is_null() {
            answer[key] = value;
        }
    }
    Ok(answer)
}

/// Runs `kith-auth resolve AGENT` for each person through the router, then `room_grant_in` with the author's turn marked on
/// the basis entry that is `author` (the comparison `launch_answer`'s in-basis check makes). Any call that fails or prints
/// something that is not JSON refuses the whole launch.
pub fn resolve_basis(
    sctx: &secrets::Ctx,
    agent: &str,
    people: &[String],
    room: &str,
    author: &str,
) -> Result<RoomGrant, Refusal> {
    let mut answers = Vec::with_capacity(people.len());
    for person in people {
        // An empty id is the owner to `is_owner`, and resolve falls back to the acting person on it.
        if person.is_empty() {
            return Err(Refusal::Person {
                person: person.clone(),
                why: "the owner is not a room person".to_owned(),
            });
        }
        let mut c = sctx.clone();
        c.person = Some(person.clone());
        let args = [agent.to_owned(), "--room".to_owned(), room.to_owned()];
        let o = secrets::run(&c, "resolve", &args);
        let parsed = (o.code == 0)
            .then(|| serde_json::from_str::<Value>(&o.stdout).ok())
            .flatten();
        let Some(r) = parsed else {
            return Err(Refusal::Person {
                person: person.clone(),
                why: "kith-auth resolve failed".to_owned(),
            });
        };
        answers.push(r);
    }
    let asked = if author.is_empty() {
        Asked::Owner
    } else if author == NOBODY {
        Asked::Nobody
    } else {
        let at = people.iter().position(|p| p == author);
        Asked::Seat(at.ok_or_else(|| Refusal::Person {
            person: author.to_owned(),
            why: "they are not in the room".to_owned(),
        })?)
    };
    grant_in(agent, &answers, asked)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "room_tests.rs"]
mod tests;
