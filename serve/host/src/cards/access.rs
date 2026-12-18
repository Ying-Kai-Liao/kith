//! Escape cards (F11 step 2b): the way out of a guest's sandbox is a request, not a denial
//! (designs/2026-10-24-f11-step2-build.md, "2b").
//!
//! A boxed run that hits the sandbox (an EPERM, a refused connection) calls kith-permit's `request_access(path|domain,
//! reason)` and ends its turn. The host resolves the real path, refuses what is never granted (secrets, rule W: no
//! card, whoever asks), and otherwise makes a Permission card for the approver. A yes cannot widen a process that is
//! already running, so it is applied at the **next activation** of the session:
//!
//! - **once**: the card is approved and parked with its session (C8). The session resumes through the doors of
//!   `resume.rs`; at launch the kernel calls `consumeAccess` (after it took the session's writer claim, before exec), which
//!   marks the grant used in one compare-and-set (L3) and returns it for the profile. One grant, one activation. An app
//!   chat's launch [reserves](Reservation) the grant instead: it is taken when the session started or loaded with it,
//!   and stays for the next activation when that failed.
//! - **task** ("For this task"): the yes is kept on the card for 24 hours from the answer (its deadline moves to
//!   [`TASK_MS`] after it). Every activation of that conversation is handed it again, never used up, while the person is
//!   still an invitee who may use the agent (the same live checks as once), so a revoke stops it and an undo inside the
//!   window brings it back. In a room it is handed out only when every person of the run's basis was named on the card
//!   (`input.for`) and still may use the agent. A warm session sees it end by itself: each turn's launch asks again, and
//!   a profile without it loads afresh. It is handed out only inside the stay it was given in (`input.stay`, the
//!   people record's `created_at` of each person it is for: kept by a revoke and an undo, changed by a removal and a
//!   re-add of the same id), and never while the host holds the person suspended, whatever the authority says (a revoke
//!   kith-auth refused is a host-only cut). In a room it is withdrawn for good when a member is revoked: room person ids
//!   are never suspended, so the keep-for-undo rule of a person's own cards does not reach it.
//! - **always**: a kith-auth write (`kith-auth access`, under the auth.json lock, refused for secrets, rule W and for
//!   anyone but a member). `consumeAccess` then reads it back from kith-auth every time, so a revoke ends it (A7).
//!
//! `consumeAccess` is asked once per run (a run's helpers inherit its sandbox and get no second call), only by a guest
//! token, and only while kith-auth still lets the person use the agent. Everything it returns is checked again: a path
//! that no longer resolves to itself (a link moved), or that resolves into the secrets or rule W, is dropped; the kernel
//! checks once more when it builds the profile (`kernel/lib/kith_guard.py`).

use super::{Card, CardState, resource};
use crate::LockExt;
use crate::access::Ask;
use crate::hub::Hub;
use crate::runauth::{RunIdentity, TokenScope};
use crate::store::{Store, now_ms};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

/// The tool name an escape card carries (the permission card kind the apps already draw).
pub const TOOL: &str = "request_access";

const MAX_REASON: usize = 500;

/// How long a "for this task" yes lasts, from the answer.
pub const TASK_MS: i64 = 24 * 3_600_000;

/// The option id of "For this task".
pub const TASK: &str = "task";

/// Runs that already took their grants.
static CONSUMED: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

/// The open [`Reservation`]s, by the run id of the launch they are for.
static RESERVED: LazyLock<Mutex<HashMap<String, Held>>> = LazyLock::new(Mutex::default);

#[derive(Default)]
struct Held {
    /// Once grants the session was loaded with before and keeps while it stays loaded: taken already.
    carried: Vec<String>,
    /// Once grants this launch's `consumeAccess` handed out, taken at [`Reservation::commit`].
    reserved: Vec<String>,
}

/// The once grants of an app chat's activation (`agent/bot/hq.rs`), in the order access-arch rule 4 gives: the launch's
/// `consumeAccess` reserves them instead of taking them, the session starts or loads with the profile they are in,
/// and [`Reservation::commit`] takes them before the first turn (M4). Dropped without a commit (no session started or
/// loaded, the process didn't start) the grants stay for the next activation. A reserved grant is no other launch's meanwhile.
///
/// A session that stays loaded keeps the once grants it was loaded with: `carried` are handed out again to the launch
/// of each later turn, so its profile stays the same until something else changes it.
pub struct Reservation {
    run_id: String,
}

impl Reservation {
    /// The reservation for the launch whose run grant has `run_id`; `carried` are the once grants its session holds.
    pub fn open(run_id: &str, carried: Vec<String>) -> Self {
        RESERVED.locked().insert(run_id.to_owned(), Held { carried, reserved: Vec::new() });
        Self { run_id: run_id.to_owned() }
    }

    /// The session started with what the launch was given: its reserved grants are taken. Returns the once grants the
    /// session now holds (carried and reserved), to carry into the next turn's launch.
    pub fn commit(self, store: &Store) -> Vec<String> {
        let Some(held) = RESERVED.locked().remove(&self.run_id) else { return Vec::new() };
        if let Err(error) = store.card_access_commit(&held.reserved) {
            tracing::warn!(error = format!("{error:#}"), "couldn't take the reserved once grants");
        }
        let mut holds = held.carried;
        holds.extend(held.reserved);
        holds
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        RESERVED.locked().remove(&self.run_id);
    }
}

/// The once grants `who`'s launch is handed: reserved for it when its activation holds a [`Reservation`] (with the
/// ones its session carries), else taken now. Never one another launch has reserved.
fn once_grants(hub: &Hub, who: &RunIdentity) -> anyhow::Result<Vec<Card>> {
    let now = now_ms();
    let mut open = RESERVED.locked();
    let taken: HashSet<String> = open.values().flat_map(|h| h.reserved.iter().cloned()).collect();
    let Some(held) = open.get_mut(&who.run_id) else {
        return hub.store.card_access_consume(&who.session, now, &taken);
    };
    let mut cards: Vec<Card> = held
        .carried
        .iter()
        .filter_map(|id| hub.store.card(id))
        .filter(|c| c.session == who.session && c.tool == TOOL && c.state == CardState::Used)
        .collect();
    for card in hub.store.card_access_once(&who.session, now)? {
        if !taken.contains(&card.id) {
            held.reserved.push(card.id.clone());
            cards.push(card);
        }
    }
    Ok(cards)
}

/// The people a card was asked for besides its asker: a room run's basis.
pub(super) fn people_of_card(input: &Value) -> Vec<String> {
    input["for"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// Whether a card's `input.for` names every person of `members`: a yes applies only to a turn whose people are among the
/// ones the owner was asked about (a leave narrows the basis; a join moves the session, so it never gets here).
fn covers(input: &Value, members: &[String]) -> bool {
    let named = people_of_card(input);
    !members.is_empty() && members.iter().all(|m| named.contains(m))
}

/// Whether `person` is a room person (`room-<slug>-<gen>`): the host's id for a room's turn, never a human's.
fn is_room(person: &str) -> bool {
    crate::chat::room_turn::is_room_person(person)
}

/// The stay of each person a card is for: when the host made their people record. A revoke and an undo keep it; a
/// removal and a re-add of the same id makes a new one, so an old yes does not carry over to the new stay.
fn stay_of(store: &Store, asker: &str, basis: &[String]) -> Value {
    let mut stays = serde_json::Map::new();
    for id in std::iter::once(asker).chain(basis.iter().map(String::as_str)) {
        stays.insert(id.to_owned(), store.person(id).map_or(Value::Null, |p| p.created_at.into()));
    }
    Value::Object(stays)
}

/// Whether the host holds `who`, or anyone their run is for, suspended under any id they have held (a revoke the
/// authority refused is still a cut here, so the host refuses before the authority is asked).
async fn held_suspended(hub: &Hub, who: &RunIdentity) -> bool {
    let Ok(suspended) = hub.store.suspended_people() else { return true };
    for id in std::iter::once(&who.person).chain(&who.members) {
        let held = crate::remote::core_revokes::held_under(id).await;
        if held.iter().any(|h| suspended.contains(h)) {
            return true;
        }
    }
    false
}

/// The "for this task" grants `who`'s launch is handed: every one of its conversation still inside its 24 hours, each
/// time (nothing is used up). The live checks are those of every grant (`consume` ran them: a guest token, may use the
/// agent); a room run, whose basis is several people, also needs each of them named on the card and still allowed.
async fn task_grants(hub: &Hub, who: &RunIdentity) -> anyhow::Result<Vec<Card>> {
    let cards = hub.store.card_access_task(&who.session, now_ms())?;
    let mut out = Vec::new();
    for c in cards {
        if c.agent != who.agent {
            continue;
        }
        // Only inside the stay it was given in.
        let input: Value = serde_json::from_str(&c.input).unwrap_or(Value::Null);
        if input["stay"] != stay_of(&hub.store, &c.person, &people_of_card(&input)) {
            continue;
        }
        if who.members.is_empty() {
            if c.person != who.person {
                continue;
            }
        } else {
            if !covers(&input, &who.members) {
                continue;
            }
            let mut all = true;
            for m in &who.members {
                all &= crate::api::roles::may_use_checked(m, &who.agent).await == Some(true);
            }
            if !all {
                continue;
            }
        }
        out.push(c);
    }
    Ok(out)
}

fn refused(why: impl Into<String>) -> Value {
    json!({"ok": false, "error": why.into()})
}

/// What a run asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Path { real: PathBuf, write: bool },
    Domain(String),
}

impl Target {
    /// The card's resource key: one open card per session and key (A6).
    pub fn key(&self) -> String {
        match self {
            Self::Path { real, write } => {
                format!("access:{}:{}", if *write { "write" } else { "read" }, real.display())
            }
            Self::Domain(d) => format!("access:domain:{d}"),
        }
    }

    /// The path or domain alone, as the agent named it.
    pub fn target_text(&self) -> String {
        match self {
            Self::Path { real, .. } => real.display().to_string(),
            Self::Domain(d) => d.clone(),
        }
    }

    pub fn shown(&self) -> String {
        match self {
            Self::Path { real, write: false } => format!("read {}", real.display()),
            Self::Path { real, write: true } => format!("read and write {}", real.display()),
            Self::Domain(d) => format!("connect to {d}"),
        }
    }
}

/// A host name as kith-guard accepts it: lowercase labels, at least two, no wildcard, address or port.
pub fn valid_domain(d: &str) -> bool {
    let labels: Vec<&str> = d.split('.').collect();
    d.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
        && labels.last().and_then(|l| l.bytes().next()).is_some_and(|b| b.is_ascii_lowercase())
}

/// The places rule W adds to the home folder's list that are not folders of the sandbox: the kernel and the people files.
fn kernel_extras() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(k) = crate::kernel::current_kernel() {
        out.push(std::fs::canonicalize(&k).unwrap_or(k));
    }
    out.extend(resource::roots().kith.iter().map(|r| r.join("people")));
    out
}

/// Whether a path is never granted, and why.
pub fn never(path: &Path) -> Option<&'static str> {
    let roots = resource::roots();
    if resource::is_sensitive(path, &roots)
        || resource::holds_sensitive(path, &roots)
        || resource::touches_secret_dirs(path, &roots)
        || resource::holds_secrets_folder(path, &roots)
    {
        return Some(
            "That is a secret or a login, or holds one. It can't be approved; don't try another way to reach it.",
        );
    }
    let home = dirs::home_dir().unwrap_or_default();
    let home = std::fs::canonicalize(&home).unwrap_or(home);
    if resource::is_rule_w(path, &home, &kernel_extras()) {
        return Some(
            "That is somewhere a guest run never writes or loads from (settings, hooks, shell startup files, program folders). It can't be approved.",
        );
    }
    None
}

/// Reads the request. `Err` is the reason it is refused, in words for the agent.
pub fn target_of(req: &Value) -> Result<Target, String> {
    let target = req["target"].as_str().unwrap_or_default();
    match req["kind"].as_str() {
        Some("path") => {
            let real = resource::resolve(target).ok_or("Give an absolute path (not a relative one).")?;
            if let Some(why) = never(&real) {
                return Err(why.into());
            }
            Ok(Target::Path { real, write: req["write"].as_bool() == Some(true) })
        }
        Some("domain") => {
            let d = target.trim().to_ascii_lowercase();
            if !valid_domain(&d) {
                return Err("Give a plain host name such as pypi.org (no wildcard, address, port or path).".into());
            }
            Ok(Target::Domain(d))
        }
        _ => Err("Ask for a path or a domain.".into()),
    }
}

/// `requestAccess` of the run socket: the reply line. Never blocks on the approver: the answer is applied at the next
/// activation, so the run is told to end its turn.
pub async fn request(hub: &Arc<Hub>, who: &RunIdentity, req: &Value) -> Value {
    if who.scope != TokenScope::Guest || who.person.is_empty() {
        return refused("Only a run inside the guest sandbox asks for access; yours isn't boxed.");
    }
    let reason: String =
        req["reason"].as_str().unwrap_or_default().chars().filter(|c| !c.is_control()).take(MAX_REASON).collect();
    if reason.trim().is_empty() {
        return refused("Say why you need it: a reason is needed.");
    }
    let target = match target_of(req) {
        Ok(t) => t,
        Err(why) => return refused(why),
    };
    if let Target::Path { real, .. } = &target
        && crate::api::roles::grant_roots(&who.person, &who.agent).iter().any(|r| real.starts_with(r))
    {
        return refused("That is already inside your own folders; try again from there.");
    }
    let cfg = super::settings(&hub.store);
    let now = now_ms();
    let key = target.key();
    if hub.store.card_access_waiting(&who.session, &key, now).is_some() {
        return json!({"ok": true, "carded": true, "message":
            "That is already approved. It applies the next time you run: end your turn now."});
    }
    let in_room = is_room(&who.person);
    // A no in this session stands for the rest of it: the agent is told so and no card is opened again. A join moves
    // the session (a new set of people is asked afresh).
    if in_room && hub.store.card_access_denied(&who.session, &key) {
        let owner = super::approver_name(&who.agent).await;
        return refused(format!(
            "{owner} said no to {} for this room. Don't ask again for it or try another way. Tell the room you can't use \
             it here, without naming it, and offer what you can do without it.",
            target.target_text()
        ));
    }
    let ask = crate::access::Request { person: &who.person, agent: &who.agent, owner_run: false, ask: Ask::Escape };
    let answerable_by = crate::access::approver(&hub.store, &ask).await;
    let new = crate::store::NewCard {
        session: who.session.clone(),
        source: "run",
        bot_id: None,
        run_id: Some(who.run_id.clone()),
        person: who.person.clone(),
        agent: who.agent.clone(),
        answerable_by,
        in_grants: false,
        tool: TOOL.to_owned(),
        input: {
            let mut input =
                json!({"kind": req["kind"], "target": target.shown(), "reason": reason, "write": req["write"]});
            // A room run is for its whole basis: a task yes covers exactly the people the owner was asked about.
            if !who.members.is_empty() {
                let mut people = who.members.clone();
                people.sort();
                input["for"] = people.into();
                // The room's chat, from the token: the person's id (`room-<slug>-<gen>`) is a lossy slug, so the card's
                // view names the room from this.
                if let Some(room) = &who.room {
                    input["room"] = room.as_str().into();
                }
            }
            input.to_string()
        },
        resource: key,
        shown: format!("{}\n\nWhy: {reason}", target.shown()),
        deadline: now.saturating_add(cfg.expiry_ms),
        reply_to: None,
        asked_by: None,
    };
    let card = match hub.store.card_open(&new, now) {
        Ok(crate::store::Opened::New(c) | crate::store::Opened::Joined(c) | crate::store::Opened::Granted(c)) => c,
        Err(error) => {
            tracing::error!(error = format!("{error:#}"), "couldn't store an access card");
            return refused("Approvals aren't available right now.");
        }
    };
    let extra = super::edge_extras(hub, who, &card).await;
    let label = super::approver_label(hub, &card).await;
    let waiting = (card.approver == "owner").then(|| {
        // The room sees who it waits on, not what was asked for.
        if in_room { format!("Waiting on {label}") } else { waiting_line(&label, &card.resource) }
    });
    if super::show(hub, who, &card, extra, waiting).is_none() {
        return refused("Approvals aren't available right now.");
    }
    if in_room {
        return json!({"ok": true, "carded": true, "message": format!(
            "Asked {label} to allow: {}. If {label} says yes, it applies to your next reply in this room, not this one. \
             Don't retry it or try another way around. End your turn now. In the room, say only that you asked {label} \
             and will pick this up when {label} answers; don't name the path or what's in it.",
            target.target_text()
        )});
    }
    json!({"ok": true, "carded": true, "message": format!(
        "Asked {label} to allow: {}. The answer applies the next time you run, not during this turn. Don't retry it or try \
         another way around. End your turn now and tell the user the request is waiting for approval.",
        target.shown()
    )})
}

/// What the approver sees on an escape card. `name`: whose run asked. `task`: the conversation's title, when the host has one.
pub fn entry_view(card: &Card, name: &str, task: Option<&str>) -> (String, String, Value) {
    let input: Value = serde_json::from_str(&card.input).unwrap_or(Value::Null);
    let folder = folder_name;
    let asks = match parts(&card.resource) {
        Some(("domain", d)) => format!("to reach {d}"),
        Some(("write", p)) => format!("to change your {}", folder(p)),
        Some((_, p)) => format!("for your {}", folder(p)),
        None => format!("for {}", input["target"].as_str().unwrap_or_default()),
    };
    let for_whom = match task {
        Some(t) => format!("{name}'s {t}"),
        None => name.to_owned(),
    };
    let title = format!("{} asks {asks} for {for_whom}", card.agent);
    let (verb, place) = match parts(&card.resource) {
        Some(("domain", d)) => ("reach", d.to_owned()),
        Some(("write", p)) => ("change", folder(p)),
        Some((_, p)) => ("read", folder(p)),
        None => ("use", input["target"].as_str().unwrap_or_default().to_owned()),
    };
    let detail = format!(
        "{}\n\nFor this task: {agent} can {verb} {place} for {for_whom}, up to 24 hours. Always for {name}: whenever {name} asks {agent}, until you take it away.",
        card.shown,
        agent = card.agent
    );
    let options = json!([
        {"optionId": TASK, "name": "For this task", "kind": "allow_once"},
        {"optionId": "always", "name": format!("Always for {name}"), "kind": "allow_always"},
        {"optionId": "deny", "name": "Not now", "kind": "reject_once"},
    ]);
    (title, detail, options)
}

/// The short subject of an escape card in the owner's approval bar: "Music folder for Ben" (the full title is cut off
/// before the person's name there).
pub fn bar_title(card: &Card, name: &str) -> String {
    match parts(&card.resource) {
        Some(("domain", d)) => format!("{d} for {name}"),
        Some((_, p)) => format!("{} folder for {name}", folder_name(p)),
        None => format!("Access for {name}"),
    }
}

/// The room a card was asked in: `input.room`, else (a card from before it) the chat its session names.
pub(super) fn room_of(card: &Card) -> Option<String> {
    let input: Value = serde_json::from_str(&card.input).unwrap_or(Value::Null);
    input["room"].as_str().map(str::to_owned).or_else(|| {
        let mut it = card.session.splitn(2, ":acp:");
        it.next()?;
        it.next()?.split(':').next().map(str::to_owned)
    })
}

/// A room card's room title and the names the room's people go by, from the card alone (`input.room`, `input.for`). A card
/// from before `input.room` is named by the chat its session names, else "this room": never the `room-...` id.
pub fn room_facts(hub: &Hub, card: &Card) -> (String, Vec<String>) {
    let input: Value = serde_json::from_str(&card.input).unwrap_or(Value::Null);
    let room = room_of(card);
    let title = room
        .and_then(|r| hub.store.bot(&r).ok().flatten())
        .map(|b| b.config.name)
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| "this room".to_owned());
    let names = people_of_card(&input)
        .iter()
        .map(|id| hub.store.person(id).map(|p| p.name).filter(|n| !n.is_empty()).unwrap_or_else(|| "someone".into()))
        .collect();
    (title, names)
}

/// "Lin", "Lin and Tom", "Lin, Tom and Sue", "Lin, Tom and 2 more".
pub fn names_line(names: &[String]) -> String {
    match names {
        [] => "the room's people".to_owned(),
        [one] => one.clone(),
        [a, b] => format!("{a} and {b}"),
        [a, b, c] => format!("{a}, {b} and {c}"),
        [a, b, rest @ ..] => format!("{a}, {b} and {} more", rest.len()),
    }
}

/// The agent's name as the card says it: its first letter up.
fn agent_name(agent: &str) -> String {
    let mut c = agent.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// The approval bar's subject of a room card: "Music folder in Fragenizer".
pub fn room_bar_title(card: &Card, room: &str) -> String {
    match parts(&card.resource) {
        Some(("domain", d)) => format!("{d} in {room}"),
        Some((_, p)) => format!("{} folder in {room}", folder_name(p)),
        None => format!("Access in {room}"),
    }
}

/// What the owner sees on a room's card (copy by the designer). Three answers only: this reply, this task, not now. There
/// is no "Always": a room is no person to keep a grant for.
pub fn room_view(card: &Card, room: &str, names: &[String]) -> (String, String, Value) {
    let agent = agent_name(&card.agent);
    let who = names_line(names);
    let sees = if names.len() == 1 { "sees" } else { "see" };
    let (title, risk) = match parts(&card.resource) {
        Some(("domain", d)) => (
            format!("{agent} asks to reach {d} in {room}"),
            format!("{agent} can fetch from and send to {d} while {who} are in {room}."),
        ),
        Some(("write", p)) => (
            format!("{agent} asks to change your {} folder in {room}", folder_name(p)),
            format!("{who} can steer what {agent} changes there through their messages in {room}."),
        ),
        Some((_, p)) => (
            format!("{agent} asks for your {} folder in {room}", folder_name(p)),
            format!("What {agent} sends from it is posted in {room}, where {who} {sees}."),
        ),
        None => (format!("{agent} asks for access in {room}"), String::new()),
    };
    let risk = if names.len() == 1 { risk.replace(" are in ", " is in ") } else { risk };
    let detail = format!(
        "{}\n\n{risk}\n\nJust this reply: {agent} can use it for its next reply in {room}. For this task: every reply in {room} for up to 24 hours, while the room has the same people.",
        card.shown
    );
    let options = json!([
        {"optionId": "once", "name": "Just this reply", "kind": "allow_once"},
        {"optionId": TASK, "name": "For this task", "kind": "allow_once"},
        {"optionId": "deny", "name": "Not now", "kind": "reject_once"},
    ]);
    (title, detail, options)
}

/// The last component of a path, or the path itself when it has none.
fn folder_name(p: &str) -> String {
    Path::new(p).file_name().map_or_else(|| p.to_owned(), |f| f.to_string_lossy().into_owned())
}

/// What the asking person's app shows while `owner` has not answered an escape card: "Waiting on Kai · Music folder"
/// for a path, "Waiting on Kai" for a domain.
pub fn waiting_line(owner: &str, resource: &str) -> String {
    match parts(resource) {
        Some((mode, p)) if mode != "domain" => format!("Waiting on {owner} \u{b7} {} folder", folder_name(p)),
        _ => format!("Waiting on {owner}"),
    }
}

/// The conversation's title for an escape card, when it is a thread of an app chat that has a named topic.
pub fn task_title(hub: &Hub, card: &Card) -> Option<String> {
    let mut it = card.session.splitn(3, ':');
    let (Some("acp"), Some(chat), Some(thread)) = (it.next(), it.next(), it.next()) else { return None };
    if thread.is_empty() {
        return None;
    }
    let topic = hub.store.topic(&hub.store.thread_topic(chat, thread)?)?;
    (topic.title_src != "fallback" && !topic.title.trim().is_empty()).then(|| topic.title.trim().to_owned())
}

/// Splits a card's resource key into (mode, target).
fn parts(resource: &str) -> Option<(&str, &str)> {
    resource.strip_prefix("access:")?.split_once(':')
}

/// The answer to an escape card, from the owner (`by` None) or a person. A no changes nothing. A yes is owed a resume at
/// the next activation; an "always" is first written to kith-auth (so the resume finds it), with who approved it, and
/// falls back to a once grant when kith-auth refuses. The fallback is never silent: the card then reads "Allowed once
/// only" and says why ([`kept_once`]).
pub fn answered(hub: &Arc<Hub>, card: &Card, allow: bool, option_id: Option<&str>, by: Option<&str>) {
    if !allow {
        return;
    }
    // A yes that arrived while the asking process was still up was spent as a live one; nobody is waiting for it.
    if card.state == CardState::Used && hub.store.card_undelivered(&card.id).unwrap_or(false) {
        tracing::debug!(card = card.id, "access yes returned to its session");
    }
    if option_id == Some(TASK) {
        // Recorded before the resume is offered, so the activation it wakes already finds the grant.
        let until = card.answered_at.unwrap_or_else(now_ms).saturating_add(TASK_MS);
        let mut input: Value = serde_json::from_str(&card.input).unwrap_or(Value::Null);
        input["stay"] = stay_of(&hub.store, &card.person, &people_of_card(&input));
        match hub.store.card_task(&card.id, until, &input.to_string()) {
            Ok(true) => {
                if let Some(fresh) = hub.store.card(&card.id) {
                    super::follow_up(hub, &fresh);
                }
            }
            Ok(false) => tracing::debug!(card = card.id, "a task yes arrived after its card closed"),
            Err(error) => tracing::warn!(error = format!("{error:#}"), card = card.id, "couldn't record a task grant"),
        }
        return;
    }
    // A room person's id is no human's: an "always" is a kith-auth write for a person, so never one for a room card, whatever
    // option the answer named (the card offers none). It stays the once grant the card is.
    if option_id != Some("always") || is_room(&card.person) {
        if option_id == Some("always") {
            tracing::warn!(card = card.id, "an always on a room card is kept as a once grant");
        }
        super::follow_up(hub, card);
        return;
    }
    let (hub, card, by) = (hub.clone(), card.clone(), by.map(str::to_owned));
    // Recorded first, so a launch that races this write can't take it as a once grant as well.
    if !hub.store.card_scope(&card.id, "always").unwrap_or(false) {
        kept_once(&hub, &card, "the always couldn't be recorded");
        super::follow_up(&hub, &card);
        return;
    }
    tokio::spawn(async move {
        let written = write_always(&card, by.as_deref()).await;
        match written {
            Ok(()) => {
                let _ = hub.store.card_always_written(&card.id);
            }
            Err(why) => {
                tracing::warn!(card = card.id, why, "kith-auth refused an always; it stays a once grant");
                let _ = hub.store.card_scope(&card.id, "once");
                kept_once(&hub, &card, &why);
            }
        }
        if let Some(fresh) = hub.store.card(&card.id) {
            super::follow_up(&hub, &fresh);
        }
    });
}

/// An "always" that stayed a once grant: the card says so in its outcome (`outcome`, which the apps show in place of the
/// option's own words), and `selected` is the once option, so an app that doesn't know `outcome` reads "Allowed once".
pub(super) fn kept_once(hub: &Hub, card: &Card, why: &str) {
    let Some(id) = &card.entry_id else { return };
    let Some(mut e) = hub.store.entry(id) else { return };
    let why = why.trim().trim_start_matches("kith-auth:").trim();
    let why = if why.is_empty() { "kith-auth refused it" } else { why };
    e.data["selected"] = "allow".into();
    e.data["outcome"] = format!("Allowed once only: it can't be kept for always ({why})").into();
    hub.set_entry(id, &e.data);
}

/// A door card's yes whose job kith-auth refused to turn on: a door only runs on its job, so the run is told no.
pub(super) fn not_kept(hub: &Hub, card: &Card, why: &str) {
    let Some(id) = &card.entry_id else { return };
    let Some(mut e) = hub.store.entry(id) else { return };
    let why = why.trim().trim_start_matches("kith-auth:").trim();
    let why = if why.is_empty() { "kith-auth refused it" } else { why };
    e.data["outcome"] = format!("Not turned on ({why})").into();
    hub.set_entry(id, &e.data);
}

/// `kith-auth access <agent> <person> read|write|domain <target> [--by <person>]`: kith-auth records who approved it and
/// refuses a person who isn't a member of the agent by then, in the same step as the write (M3).
async fn write_always(card: &Card, by: Option<&str>) -> Result<(), String> {
    let (mode, target) = parts(&card.resource).ok_or("not an access card")?;
    let bin = crate::remote::account::bin().await.ok_or("kith-auth can't be reached")?;
    // A write grant covers reading too, so "read" cards write the narrower entry.
    let mut args = vec!["access", &card.agent, &card.person, mode, target];
    args.extend(by.map(|p| ["--by", p]).into_iter().flatten());
    let out = crate::channels::hq::output(&bin, &args).await.ok_or("kith-auth didn't answer")?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_owned()) }
}

/// What a launch gets: once grants of the session (consumed here, atomically) and the membership's always entries (read from
/// kith-auth now). Each is checked again; nothing is returned for a run the host doesn't know, a second ask of one run,
/// or a person who no longer may use the agent (A7).
pub async fn consume(hub: &Arc<Hub>, who: &RunIdentity) -> Value {
    if who.scope != TokenScope::Guest || who.person.is_empty() {
        return refused("not authorized");
    }
    if held_suspended(hub, who).await {
        return refused("not authorized");
    }
    // A room run's person is the room's, which kith-auth has never heard of: what it may have is what every person of its
    // basis may use, and what the owner was asked about for all of them.
    let room = !who.members.is_empty();
    if room {
        if !is_room(&who.person) {
            return refused("not authorized");
        }
        for m in &who.members {
            if crate::api::roles::may_use_checked(m, &who.agent).await != Some(true) {
                return refused("not authorized");
            }
        }
    } else if crate::api::roles::may_use_checked(&who.person, &who.agent).await != Some(true) {
        return refused("not authorized");
    }
    if !CONSUMED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(who.run_id.clone()) {
        return refused("this run already took its access");
    }
    let (mut read, mut write, mut domains) = (Vec::<String>::new(), Vec::<String>::new(), Vec::<String>::new());
    let mut take = |mode: &str, target: &str| match mode {
        "domain" if valid_domain(target) => domains.push(target.to_owned()),
        "read" | "write" => {
            // By real path, again: a link that moved since the yes makes this a different place.
            let ok = resource::resolve(target).is_some_and(|r| r == Path::new(target) && never(&r).is_none());
            if ok {
                if mode == "write" { write.push(target.to_owned()) } else { read.push(target.to_owned()) }
            }
        }
        _ => {}
    };
    match once_grants(hub, who) {
        Ok(cards) => {
            for c in cards {
                // A room's once grant is for the people it was asked about: a turn of others (or of more) gets none.
                if room {
                    let input: Value = serde_json::from_str(&c.input).unwrap_or(Value::Null);
                    if c.agent != who.agent || !covers(&input, &who.members) {
                        continue;
                    }
                }
                if let Some((mode, target)) = parts(&c.resource) {
                    take(mode, target);
                }
            }
        }
        Err(error) => tracing::warn!(error = format!("{error:#}"), "couldn't take the once grants"),
    }
    match task_grants(hub, who).await {
        Ok(cards) => {
            for c in cards {
                if let Some((mode, target)) = parts(&c.resource) {
                    take(mode, target);
                }
            }
        }
        Err(error) => tracing::warn!(error = format!("{error:#}"), "couldn't read the task grants"),
    }
    // A room has no standing grants of its own: its members' standing access is already in the room's meet.
    let always = if room {
        None
    } else {
        crate::api::roles::resolve(&who.person, &who.agent).await.map(|v| v["access"].clone())
    };
    if let Some(a) = always {
        for (field, mode) in [("read", "read"), ("write", "write"), ("domains", "domain")] {
            for t in a[field].as_array().into_iter().flatten().filter_map(Value::as_str) {
                take(mode, t);
            }
        }
    }
    for list in [&mut read, &mut write, &mut domains] {
        list.sort();
        list.dedup();
    }
    json!({"ok": true, "grants": {"read": read, "write": write, "domains": domains}})
}
