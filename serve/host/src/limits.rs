//! What the agents cost at API prices, and their monthly limits: the apps' Usage screens read the kernel's ledger
//! (`kith cost usage|agent|members --json`) and set limits through it (`kith AGENT set limit N`). The kernel holds the
//! numbers; this module only asks it.
//!
//! An owner's message to an agent over its limit is never refused: with the agent's "at the limit" set to ask (the
//! default) or hold, the message parks under a limit card (Allow this run / Raise / Stop; hold has no Allow) and runs
//! once answered; with tell, a line says so once a month and the run goes on. A guest's run stops at their own budget
//! as before (the kernel refuses it); the owner then gets a card in that chat to add to it.

use crate::LockExt;
use crate::agent::bot::Cmd;
use crate::agent::hq;
use crate::hub::Hub;
use crate::remote::push::{self, AlertKind};
use crate::store::{BotConfig, Entry, EntryKind, Lane};
use anyhow::{Result, anyhow, bail};
use chrono::{Datelike, Months, NaiveDate};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

/// A ledger read can sync first: a busy month takes a few seconds.
const READ: Duration = Duration::from_secs(60);
/// The check before an owner's turn: a slow ledger lets the run go (a limit never stops the owner by failing).
const CHECK: Duration = Duration::from_secs(20);

/// The month each agent's "tell me" line was last written, so it shows once a month, not on every turn.
static TOLD: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

/// An agent name the kernel could have made; nothing else reaches its command line.
pub fn valid_agent(agent: &str) -> bool {
    agent.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && agent.len() <= 64
        && agent.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn period_of(b: &Value) -> Result<&str> {
    match b["period"].as_str().unwrap_or("month") {
        p @ ("today" | "week" | "month") => Ok(p),
        other => bail!("`period` is today, week or month, not {other}"),
    }
}

fn agent_of(b: &Value) -> Result<&str> {
    let agent = b["agent"].as_str().ok_or_else(|| anyhow!("`agent` is required"))?;
    if !valid_agent(agent) {
        bail!("`{agent}` isn't an agent name");
    }
    Ok(agent)
}

async fn kernel() -> Result<std::path::PathBuf> {
    tokio::task::spawn_blocking(hq::bin).await?.ok_or_else(|| anyhow!("{}", hq::missing()))
}

/// `kith args…`, its stdout as JSON.
async fn kith_json(args: &[&str], budget: Duration) -> Result<Value> {
    let out = hq::run(&kernel().await?, args, None, budget).await?;
    serde_json::from_str(out.trim()).map_err(|e| anyhow!("kith {} gave something that isn't JSON: {e}", args.join(" ")))
}

/// `usageReport`'s answers, by period.
static REPORTS: std::sync::LazyLock<crate::swr::Swr> =
    std::sync::LazyLock::new(|| crate::swr::Swr::new(Duration::from_secs(30), Duration::from_secs(300)));

/// Reads this month's report once the host is up, so the first You page doesn't wait for the ledger. Failures are ignored.
pub async fn warm() {
    let _ = REPORTS.get("month", true, || async { kith_json(&["cost", "usage", "month", "--json"], READ).await }).await;
}

/// How long an agent's per-person answer is kept for `myUsage`: each read starts the ledger and `kith-auth`, and an
/// invited person can ask as often as they like.
const MEMBERS_KEPT: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 60 });
type Members = HashMap<String, (std::time::Instant, Value)>;
/// Held across the read: one fetch at a time, and the ones waiting find its answer kept.
static MEMBERS: tokio::sync::Mutex<Option<Members>> = tokio::sync::Mutex::const_new(None);

/// What each person spent on `agent` this month and their budgets on it (`kith cost members`, the answer of
/// `agentPeople`), for `myUsage`, which keeps only the caller's own rows.
pub async fn members_of(agent: &str) -> Result<Value> {
    if !valid_agent(agent) {
        bail!("`{agent}` isn't an agent name");
    }
    let mut guard = MEMBERS.lock().await;
    let kept = guard.get_or_insert_with(HashMap::new);
    if let Some((at, answer)) = kept.get(agent)
        && at.elapsed() < MEMBERS_KEPT
    {
        return Ok(answer.clone());
    }
    let answer = kith_json(&["cost", "members", agent, "--json"], READ).await?;
    kept.insert(agent.to_owned(), (std::time::Instant::now(), answer.clone()));
    Ok(answer)
}

/// The owner's API (owner-only: none of these are in `roles::MEMBER_METHODS`).
pub async fn call(method: &str, b: &Value) -> Result<Option<Value>> {
    Ok(Some(match method {
        // Profile > Usage: the period's total at API prices, agents vs your own sessions, a row per agent.
        // The ledger scan takes seconds and the You page asks on every visit: one read serves the askers of the next
        // half minute (an older answer goes out at once and is read again behind it); `refresh: true` reads now.
        "usageReport" => {
            let period = period_of(b)?.to_owned();
            let key = period.clone();
            REPORTS
                .get(&key, b["refresh"].as_bool().unwrap_or(false), move || {
                    let period = period.clone();
                    async move { kith_json(&["cost", "usage", &period, "--json"], READ).await }
                })
                .await?
        }
        // One agent: its total, days, forecast, models and costliest runs.
        "agentUsage" => kith_json(&["cost", "agent", agent_of(b)?, period_of(b)?, "--json"], READ).await?,
        // The limit sheet: `limit` dollars a month (null forgets it), `at` ask | tell | hold; answers the agent view.
        "setAgentLimit" => {
            let agent = agent_of(b)?;
            let bin = kernel().await?;
            if let Some(limit) = b.get("limit") {
                let value = match limit {
                    Value::Null => "none".to_owned(),
                    Value::Number(n) if n.as_f64().is_some_and(|v| v > 0.0 && v < 1e7) => n.to_string(),
                    _ => bail!("`limit` is dollars a month, or null for no limit"),
                };
                hq::run(&bin, &[agent, "set", "limit", &value], None, READ).await?;
            }
            if let Some(at) = b["at"].as_str() {
                if !matches!(at, "ask" | "tell" | "hold") {
                    bail!("`at` is ask, tell or hold");
                }
                hq::run(&bin, &[agent, "set", "at-limit", at], None, READ).await?;
            }
            let period = b["period"].as_str().map_or(Ok("month"), |_| period_of(b))?;
            kith_json(&["cost", "agent", agent, period, "--json"], READ).await?
        }
        // Access > People: what each person spent on the agent this month, and their budget on it.
        "agentPeople" => kith_json(&["cost", "members", agent_of(b)?, "--json"], READ).await?,
        // A person's budget on an agent (`budget` dollars a month, null for none), as `kith-auth member A P budget=`;
        // answers agentPeople.
        "setPersonBudget" => {
            let agent = agent_of(b)?;
            let person =
                b["person"].as_str().filter(|p| valid_agent(p)).ok_or_else(|| anyhow!("`person` is a person id"))?;
            let budget = match &b["budget"] {
                Value::Null => String::new(),
                Value::Number(n) if n.as_f64().is_some_and(|v| v > 0.0 && v < 1e7) => n.to_string(),
                _ => bail!("`budget` is dollars a month, or null for none"),
            };
            let bin = crate::remote::account::bin().await.ok_or_else(|| anyhow!("kith-auth wasn't found"))?;
            {
                let _w = crate::api::people::AUTH_WRITES.lock().await;
                crate::api::authority::run_auth(&bin, &["member", agent, person, &format!("budget={budget}")]).await?;
            }
            kith_json(&["cost", "members", agent, "--json"], READ).await?
        }
        // The owner's bots: their monthly cap together on every agent (null when off) and this month's spend.
        "botsCap" => kith_json(&["cost", "bots", "--json"], READ).await?,
        // That cap (`cap` dollars a month, null for none), as `kith-auth bots-cap`; answers botsCap.
        "setBotsCap" => {
            set_bots_cap(&match &b["cap"] {
                Value::Null => "off".to_owned(),
                Value::Number(n) if n.as_f64().is_some_and(|v| v > 0.0 && v < 1e7) => n.to_string(),
                _ => bail!("`cap` is dollars a month, or null for none"),
            })
            .await?;
            kith_json(&["cost", "bots", "--json"], READ).await?
        }
        // One person's monthly limit over all their agents (their bots' too): the limit in dollars (null: none),
        // what they have spent this month at API prices, and the month. As `kith-auth person-cap`.
        "personLimit" => person_limit(person_id(b)?).await?,
        // `budget` dollars a month, null for no limit (the owner's own choice: it is never filled in again); answers
        // personLimit. Not a field of setPersonAccess: that changes grants and sends the share cards.
        "setPersonLimit" => {
            let person = person_id(b)?;
            let amount = match &b["budget"] {
                Value::Null => "off".to_owned(),
                Value::Number(n) if n.as_f64().is_some_and(|v| v > 0.0 && v < 1e7) => n.to_string(),
                _ => bail!("`budget` is dollars a month, or null for no limit"),
            };
            set_person_cap(person, &amount).await?;
            person_limit(person).await?
        }
        _ => return Ok(None),
    }))
}

fn person_id(b: &Value) -> Result<&str> {
    b["personId"].as_str().filter(|p| valid_agent(p)).ok_or_else(|| anyhow!("`personId` is a person id"))
}

/// {budget, spent, month}: `kith cost person`, whose `cap` is null for a person with no cap and for one the owner set
/// to no limit alike.
async fn person_limit(person: &str) -> Result<Value> {
    let state = kith_json(&["cost", "person", person, "--json"], READ).await?;
    Ok(json!({"budget": state["cap"], "spent": state["spent"], "month": state["month"]}))
}

async fn set_person_cap(person: &str, value: &str) -> Result<()> {
    let bin = crate::remote::account::bin().await.ok_or_else(|| anyhow!("kith-auth wasn't found"))?;
    let _w = crate::api::people::AUTH_WRITES.lock().await;
    crate::api::authority::run_auth(&bin, &["person-cap", person, value]).await.map(drop)
}

/// Dollars a month all of a new person's agents may cost together, until the owner changes it.
pub const DEFAULT_PERSON_CAP: &str = "20";

/// Gives a person the default cap unless they already have one, or the owner chose no limit for them. Every path that
/// makes a person calls it, so no person a share or an invite makes is ever without a finite cap. The caller holds
/// `AUTH_WRITES` (or goes through `members::locked_run`): the lock is not re-entrant.
pub async fn default_person_cap(bin: &std::path::Path, person: &str) -> Result<()> {
    crate::api::authority::run_auth(bin, &["person-cap", person, DEFAULT_PERSON_CAP, "--if-unset"]).await.map(drop)
}

async fn set_bots_cap(value: &str) -> Result<()> {
    let bin = crate::remote::account::bin().await.ok_or_else(|| anyhow!("kith-auth wasn't found"))?;
    let _w = crate::api::people::AUTH_WRITES.lock().await;
    crate::api::authority::run_auth(&bin, &["bots-cap", value]).await.map(drop)
}

/// Where an agent stands against its limit when an owner's turn would start; None when it has none, is under it,
/// or the ledger can't say (the run goes on).
pub async fn over(agent: &str) -> Option<Value> {
    if !valid_agent(agent) {
        return None;
    }
    let state = kith_json(&["cost", "limit", agent, "--json"], CHECK)
        .await
        .inspect_err(|e| tracing::warn!(agent, error = format!("{e:#}"), "couldn't read the agent's limit; running"))
        .ok()?;
    (state["over"] == true).then_some(state)
}

/// Why a person's own background run (a room catch-up) may not start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spend {
    /// Their budget on the agent, or their limit over all their agents, is used up this month.
    Over,
    /// A limit or what they spent could not be read: not "no limit", so the run does not start.
    Unreadable,
}

/// Dollars as the kernel prints them: a number, or text of one; `None` for no limit (null or empty). Anything else, a
/// negative or a value that is not finite, can not be read (`Err`).
fn amount(v: &Value) -> Result<Option<f64>, ()> {
    let n = match v {
        Value::Null => return Ok(None),
        Value::String(s) if s.trim().is_empty() => return Ok(None),
        Value::String(s) => s.trim().parse::<f64>().map_err(drop)?,
        Value::Number(n) => n.as_f64().ok_or(())?,
        _ => return Err(()),
    };
    if n.is_finite() && n >= 0.0 { Ok(Some(n)) } else { Err(()) }
}

/// What `person` (under any of `ids`) is answered for `agent` in `room`: the core's `people.resolve` with the room,
/// where a person who only has a place in the room carries the budget the owner gave with it (`cost members` leaves
/// room grants out, so they would look unlimited); the file's answer when the core is not the authority.
async fn budget_bundle(person: &str, agent: &str, room: &str) -> Option<Value> {
    if !crate::api::authority::switched_now() {
        return crate::api::roles::resolve(person, agent).await;
    }
    let params = json!({"person": person, "agent": agent, "room": room, "dies": true, "viaSwitch": true});
    let said = crate::api::authority::owner_call("people.resolve", params, true).await.ok()?;
    said["allowed"].is_boolean().then_some(said)
}

/// Whether `person` may start a run of `agent` for themselves in `room` under the limits a turn of theirs would meet
/// (`launch/plan.rs`): their budget on the agent and their limit over all their agents (`launch/person_cap.rs`), both
/// against this month's spend over every id they have had. Asked before the run, and anything that can't be read
/// refuses it. The owner is never asked: no limit stops them.
pub async fn member_may_spend(person: &str, ids: &[String], agent: &str, room: &str) -> Result<(), Spend> {
    if !valid_agent(agent) || !valid_agent(person) {
        return Err(Spend::Unreadable);
    }
    let bundle = budget_bundle(person, agent, room).await.filter(|b| b["allowed"] == true).ok_or(Spend::Unreadable)?;
    let mut who: Vec<&str> = std::iter::once(person).chain(ids.iter().map(String::as_str)).collect();
    who.extend(bundle["was"].as_array().into_iter().flatten().filter_map(Value::as_str));
    if let Some(budget) = amount(&bundle["budget"]).map_err(|()| Spend::Unreadable)? {
        let on = bundle["budget_agent"].as_str().filter(|a| !a.is_empty()).unwrap_or(agent);
        if !valid_agent(on) {
            return Err(Spend::Unreadable);
        }
        let people = kith_json(&["cost", "members", on, "--json"], CHECK).await.map_err(|_| Spend::Unreadable)?;
        let people = people["people"].as_object().ok_or(Spend::Unreadable)?;
        let spent: f64 = who.iter().filter_map(|id| people.get(*id)).filter_map(Value::as_f64).sum();
        if spent >= budget {
            return Err(Spend::Over);
        }
    }
    let state = kith_json(&["cost", "person", person, "--json"], CHECK).await.map_err(|_| Spend::Unreadable)?;
    if let Some(cap) = amount(&state["cap"]).map_err(|()| Spend::Unreadable)? {
        let spent = state["spent"].as_f64().ok_or(Spend::Unreadable)?;
        if spent >= cap {
            return Err(Spend::Over);
        }
    }
    Ok(())
}

/// Whether the "tell me" line for `agent` is due (once a month); marks it told.
pub fn tell_due(agent: &str, month: &str) -> bool {
    let mut told = TOLD.locked();
    let told = told.get_or_insert_with(HashMap::new);
    if told.get(agent).is_some_and(|m| m == month) {
        return false;
    }
    told.insert(agent.to_owned(), month.to_owned());
    true
}

fn money(x: f64) -> String {
    if x >= 10.0 && x.fract() == 0.0 { format!("${x:.0}") } else { format!("${x:.2}") }
}

fn dollars(v: &Value) -> f64 {
    v.as_f64().unwrap_or_default()
}

/// The open limit card in `lane`, if any (a second message joins it rather than making another).
fn open_card(hub: &Hub, lane: &Lane, kind: &str) -> Option<Entry> {
    hub.store.pending_limit_card(&lane.chat, lane.thread.as_deref(), kind)
}

fn add_ids(data: &mut Value, ids: &[String]) {
    let mut all = data["limit"]["entryIds"].as_array().cloned().unwrap_or_default();
    for id in ids {
        if !all.iter().any(|v| v == id.as_str()) {
            all.push(json!(id));
        }
    }
    data["limit"]["entryIds"] = Value::Array(all);
}

/// The card's words and answers for an agent at its limit (`state`, from `kith cost limit --json`).
pub fn agent_card(bot: &str, state: &Value, ids: &[String]) -> Value {
    let agent = state["agent"].as_str().unwrap_or_default();
    let (limit, month) = (dollars(&state["limit"]), state["month"].as_str().unwrap_or("this month"));
    let hold = state["at"] == "hold";
    let raise = dollars(&state["raiseTo"]);
    let title = if hold {
        format!(
            "{agent} has used its {} for {month}. Its runs wait until next month or until you raise it.",
            money(limit)
        )
    } else {
        format!("This run is waiting: {agent} has used its {} for {month}.", money(limit))
    };
    let mut options = Vec::new();
    if !hold {
        options.push(json!({"optionId": "allow", "name": "Allow this run", "kind": "limit"}));
    }
    options.push(json!({"optionId": "raise", "name": format!("Raise to {}", money(raise)), "kind": "limit"}));
    options.push(json!({"optionId": "stop", "name": "Stop", "kind": "limit"}));
    json!({
        "author": bot, "agent": agent, "title": title, "toolKind": "limit", "status": "pending", "options": options,
        "limit": {
            "kind": "agent", "agent": agent, "spent": state["spent"], "limit": state["limit"], "at": state["at"],
            "perRun": state["perRun"], "runs": state["runs"], "month": month, "raiseTo": state["raiseTo"],
            "resets": state["resets"], "prices": "api", "entryIds": ids,
        },
    })
}

/// Parks an owner's messages (`ids`, in `lane` of `bot`) under a limit card; a card already open there takes them.
pub fn park(hub: &Hub, bot: &BotConfig, lane: &Lane, ids: &[String], state: &Value) {
    for id in ids {
        if let Some(mut e) = hub.store.entry(id) {
            e.data["status"] = "held".into();
            hub.set_entry(id, &e.data);
        }
    }
    if let Some(mut card) = open_card(hub, lane, "agent") {
        add_ids(&mut card.data, ids);
        hub.set_entry(&card.id, &card.data);
        return;
    }
    let data = agent_card(&bot.id, state, ids);
    if hub.add_entry(lane, EntryKind::Permission, hub.store.max_turn(&lane.chat), &data).is_none() {
        tracing::warn!(bot = %bot.id, "couldn't save the limit card");
        return;
    }
    hub.set_task_status(lane, crate::chat::tasks::TaskState::NeedsYou);
    let target = hub.store.bot(&lane.chat).ok().flatten().map_or_else(|| bot.clone(), |r| r.config);
    let body = data["title"].as_str().unwrap_or_default();
    push::notify(hub, &target, Some(&bot.id), &format!("{} needs you", bot.name), body, AlertKind::NeedsInput);
}

/// A guest's run the kernel refused at their budget (`refused`, its text): the owner gets a card in that chat to add
/// to the budget, which runs the message again. Reads the month's numbers first, so it runs on its own task.
pub fn guest_refused(hub: std::sync::Arc<Hub>, bot: BotConfig, lane: Lane, ids: Vec<String>, refused: &str) {
    let (Some(person), Some(agent)) = (bot.person.clone(), bot.hq_agent.clone().map(String::from)) else { return };
    let Some(kind) = refused_at(refused).filter(|_| valid_agent(&agent)) else { return };
    if kind == "bots" {
        return bots_refused(hub, bot, lane, ids, agent);
    }
    if kind == "personAll" {
        return person_all_refused(hub, bot, lane, ids, agent);
    }
    tokio::spawn(async move {
        let people = match kith_json(&["cost", "members", &agent, "--json"], READ).await {
            Ok(v) => v,
            Err(e) => return tracing::warn!(agent, error = format!("{e:#}"), "couldn't read the budgets for the card"),
        };
        let budget = dollars(&people["budgets"][&person]);
        if budget <= 0.0 {
            return;
        }
        let spent = dollars(&people["people"][&person]);
        let name = crate::chat::names::name_of(&hub.store, &person, crate::chat::names::View::Owner);
        let month = people["month"].as_str();
        let mut card = guest_card(&bot.id, &agent, &person, &name, spent, budget, month, &ids);
        let theirs = crate::cards::person_copy::name(&hub.store, &person);
        keep_theirs(&mut card, &guest_card(&bot.id, &agent, &person, &theirs, spent, budget, month, &ids));
        // Asked before the look for an open card: nothing may wait between that look and the add.
        add_reset_and_owner(&mut card, hub.owner_name(&agent).await, chrono::Local::now().date_naive());
        if let Some(mut open) = open_card(&hub, &lane, "person") {
            add_ids(&mut open.data, &ids);
            hub.set_entry(&open.id, &open.data);
            return;
        }
        if hub.add_entry(&lane, EntryKind::Permission, hub.store.max_turn(&lane.chat), &card).is_none() {
            return;
        }
        let mut owner = bot.clone();
        owner.person = None;
        let body = card["title"].as_str().unwrap_or_default();
        push::notify(&hub, &owner, Some(&bot.id), &format!("{name} reached their limit"), body, AlertKind::NeedsInput);
    });
}

/// Which cap the kernel's refusal names: "bots" for the owner's bots together, "personAll" for one person's limit over
/// all their agents, "person" for one person's budget on an agent, None for any other refusal.
fn refused_at(refused: &str) -> Option<&'static str> {
    if refused.contains("your bots have used $") {
        Some("bots")
    } else if refused.contains(" has used $") && refused.contains(" this month across their agents") {
        Some("personAll")
    } else if refused.contains(" has used $") {
        Some("person")
    } else {
        None
    }
}

/// The 1st of the month after `today`: when the monthly limits start again.
fn next_month(today: NaiveDate) -> NaiveDate {
    today.with_day(1).and_then(|first| first.checked_add_months(Months::new(1))).unwrap_or(today)
}

/// What a guest's limit card tells the apps beyond its numbers: the day the limit resets (the host's local month, a
/// plain date) and the owner's name, left out when kith-auth has none.
fn add_reset_and_owner(card: &mut Value, owner_name: Option<String>, today: NaiveDate) {
    card["limit"]["resets"] = next_month(today).format("%Y-%m-%d").to_string().into();
    if let Some(name) = owner_name {
        card["ownerName"] = name.into();
    }
}

/// What the chat says about a run the kernel refused (`refused`, its text). At a limit the guest reads plain words,
/// with no person id or command; any other refusal is the kernel's own. It doesn't say the owner was asked: the card is
/// made later, on its own task, and may not be made at all.
pub fn refusal_notice(store: &crate::store::Store, bot: &BotConfig, refused: &str) -> String {
    let bot_chat = bot.person.as_deref().is_some_and(|p| store.bot_guest_of_person(p).is_some());
    notice_text(refused, bot_chat, chrono::Local::now().date_naive())
}

/// [`refusal_notice`] for a given day; `bot_chat` when the chat is a bot guest's, whose limit is not "yours".
fn notice_text(refused: &str, bot_chat: bool, today: NaiveDate) -> String {
    let limit = refused
        .split_once("of their $")
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .and_then(|amount| amount.parse::<f64>().ok());
    let (Some(kind), Some(limit)) = (refused_at(refused), limit) else {
        return format!("Couldn't run this agent for you: {refused}");
    };
    let (limit, month) = (money(limit), today.format("%B"));
    let used = match kind {
        "personAll" if !bot_chat => format!("You've used your {limit} for {month}."),
        "person" if !bot_chat => format!("You've used your {limit} for {month} with this agent."),
        _ => format!("The {limit} limit for {month} is used up."),
    };
    format!("{used} It resets on {}. The owner can raise it.", next_month(today).format("%-d %B"))
}

/// A guest stopped at their limit over all their agents: the same card as a per-agent one, raising that limit.
///
/// A member's bot guest spends against its parent's cap, so the card names the parent and raises the parent's cap
/// (`cap_holder`); a bot with no live parent gets no card.
fn person_all_refused(hub: std::sync::Arc<Hub>, bot: BotConfig, lane: Lane, ids: Vec<String>, agent: String) {
    let Some(asking) = bot.person.clone() else { return };
    let Some(holder) = cap_holder(&hub.store, &asking) else { return };
    tokio::spawn(async move {
        let person = holder.person.clone();
        let state = match kith_json(&["cost", "person", &person, "--json"], READ).await {
            Ok(v) => v,
            Err(e) => return tracing::warn!(person, error = format!("{e:#}"), "couldn't read the limit for the card"),
        };
        let cap = dollars(&state["cap"]);
        if cap <= 0.0 {
            return;
        }
        // Asked before the look for an open card: nothing may wait between that look and the add.
        let owner_name = hub.owner_name(&agent).await;
        if let Some(mut open) = open_card(&hub, &lane, "personAll") {
            add_ids(&mut open.data, &ids);
            hub.set_entry(&open.id, &open.data);
            return;
        }
        let name = crate::chat::names::name_of(&hub.store, &person, crate::chat::names::View::Owner);
        let (spent, month) = (dollars(&state["spent"]), state["month"].as_str());
        let written = |name: &str| {
            let mut card = person_all_card(&bot.id, &agent, &person, name, spent, cap, month, &ids);
            if let Some(bot_name) = &holder.bot {
                bot_card_words(&mut card, bot_name, name, cap, month);
            }
            card
        };
        let mut card = written(&name);
        keep_theirs(&mut card, &written(&crate::cards::person_copy::name(&hub.store, &person)));
        add_reset_and_owner(&mut card, owner_name, chrono::Local::now().date_naive());
        if hub.add_entry(&lane, EntryKind::Permission, hub.store.max_turn(&lane.chat), &card).is_none() {
            return;
        }
        let mut owner = bot.clone();
        owner.person = None;
        let body = card["title"].as_str().unwrap_or_default();
        push::notify(&hub, &owner, Some(&bot.id), &format!("{name} reached their limit"), body, AlertKind::NeedsInput);
    });
}

/// Whose person cap a refused guest spends against: the person themself, or for a member's bot guest its parent
/// (`bot` is the bot's name then). None for a bot that is ended, the owner's own (the "bots" cap covers those), or whose
/// parent is gone: there is no cap to raise.
struct CapHolder {
    person: String,
    bot: Option<String>,
}

fn cap_holder(store: &crate::store::Store, person: &str) -> Option<CapHolder> {
    let Some(g) = store.bot_guest_of_person(person) else {
        return Some(CapHolder { person: person.to_owned(), bot: None });
    };
    let parent = g.owner_person.filter(|_| g.state.live())?;
    store.person(&parent)?;
    Some(CapHolder { person: parent, bot: Some(g.name) })
}

/// Keeps on `card` the words of `theirs`, the same card written for the person (`cards::person_copy`).
fn keep_theirs(card: &mut Value, theirs: &Value) {
    card[crate::cards::person_copy::FIELD] = crate::cards::person_copy::words(theirs);
}

/// A person's card, reworded for the bot that was refused (the card itself raises the parent's cap).
fn bot_card_words(card: &mut Value, bot: &str, name: &str, cap: f64, month: Option<&str>) {
    let month = month.unwrap_or("this month");
    card["title"] = format!(
        "{name}'s bot {bot} reached {name}'s {} for {month} across all of {name}'s agents. The bot's last message wasn't run.",
        money(cap)
    )
    .into();
    card["botName"] = bot.into();
}

/// One of the owner's bots stopped at the bots' cap: the same card as a guest's, raising the cap for all of them.
fn bots_refused(hub: std::sync::Arc<Hub>, bot: BotConfig, lane: Lane, ids: Vec<String>, agent: String) {
    let Some(person) = bot.person.clone() else { return };
    tokio::spawn(async move {
        let state = match kith_json(&["cost", "bots", "--json"], READ).await {
            Ok(v) => v,
            Err(e) => return tracing::warn!(error = format!("{e:#}"), "couldn't read the bots' cap for the card"),
        };
        let cap = dollars(&state["cap"]);
        if cap <= 0.0 {
            return;
        }
        // Asked before the look for an open card: nothing may wait between that look and the add.
        let owner_name = hub.owner_name(&agent).await;
        if let Some(mut open) = open_card(&hub, &lane, "bots") {
            add_ids(&mut open.data, &ids);
            hub.set_entry(&open.id, &open.data);
            return;
        }
        let name = crate::chat::names::name_of(&hub.store, &person, crate::chat::names::View::Owner);
        let (spent, month) = (dollars(&state["spent"]), state["month"].as_str());
        let mut card = bots_card(&bot.id, &agent, &person, &name, spent, cap, month, &ids);
        let theirs = crate::cards::person_copy::name(&hub.store, &person);
        keep_theirs(&mut card, &bots_card(&bot.id, &agent, &person, &theirs, spent, cap, month, &ids));
        add_reset_and_owner(&mut card, owner_name, chrono::Local::now().date_naive());
        if hub.add_entry(&lane, EntryKind::Permission, hub.store.max_turn(&lane.chat), &card).is_none() {
            return;
        }
        let mut owner = bot.clone();
        owner.person = None;
        let body = card["title"].as_str().unwrap_or_default();
        push::notify(&hub, &owner, Some(&bot.id), "Your bots reached their cap", body, AlertKind::NeedsInput);
    });
}

#[allow(clippy::too_many_arguments)]
pub fn bots_card(
    bot: &str,
    agent: &str,
    person: &str,
    name: &str,
    spent: f64,
    cap: f64,
    month: Option<&str>,
    ids: &[String],
) -> Value {
    let mut card = guest_card(bot, agent, person, name, spent, cap, month, ids);
    let month = month.unwrap_or("this month");
    card["title"] =
        format!("Your bots reached their {} for {month}. {name}'s last message wasn't run.", money(cap)).into();
    card["limit"]["kind"] = "bots".into();
    card
}

#[allow(clippy::too_many_arguments)]
pub fn person_all_card(
    bot: &str,
    agent: &str,
    person: &str,
    name: &str,
    spent: f64,
    cap: f64,
    month: Option<&str>,
    ids: &[String],
) -> Value {
    let mut card = guest_card(bot, agent, person, name, spent, cap, month, ids);
    let month = month.unwrap_or("this month");
    card["title"] = format!(
        "{name} reached their {} for {month} across all their agents. Their last message wasn't run.",
        money(cap)
    )
    .into();
    card["limit"]["kind"] = "personAll".into();
    card
}

#[allow(clippy::too_many_arguments)]
pub fn guest_card(
    bot: &str,
    agent: &str,
    person: &str,
    name: &str,
    spent: f64,
    budget: f64,
    month: Option<&str>,
    ids: &[String],
) -> Value {
    let month = month.unwrap_or("this month");
    let (add, raise) = (budget + 10.0, budget * 2.0);
    json!({
        "author": bot, "agent": agent, "approver": "owner", "person": person, "personName": name,
        "title": format!("{name} reached their {} for {month}. Their last message wasn't run.", money(budget)),
        "toolKind": "limit", "status": "pending",
        "options": [
            {"optionId": "add", "name": format!("Add {}", money(10.0)), "kind": "limit"},
            {"optionId": "raise", "name": format!("Raise to {}", money(raise)), "kind": "limit"},
            {"optionId": "leave", "name": "Leave it", "kind": "limit"},
        ],
        "limit": {
            "kind": "person", "agent": agent, "person": person, "spent": spent, "limit": budget, "month": month,
            "addTo": add, "raiseTo": raise, "prices": "api", "entryIds": ids,
        },
    })
}

/// The owner's answer on a limit card (`respondPermission`): allow runs the held messages, raise sets the limit (or
/// the person's budget) and runs them, stop or leave keeps them unrun. Only the owner answers one.
pub async fn respond(hub: &Hub, entry: &Entry, option: Option<&str>, by: &str) -> Result<Value> {
    if by != "owner" {
        bail!("Only the owner answers a limit card.");
    }
    if entry.data["status"] != "pending" {
        return Ok(json!({"closed": true}));
    }
    let l = &entry.data["limit"];
    let agent = l["agent"].as_str().filter(|a| valid_agent(a)).ok_or_else(|| anyhow!("the card has no agent"))?;
    let bot = entry.data["author"].as_str().unwrap_or(&entry.bot_id).to_owned();
    let ids: Vec<String> =
        l["entryIds"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
    let option = option.unwrap_or("stop");
    let run = match (l["kind"].as_str(), option) {
        (Some("agent"), "allow") if l["at"] != "hold" => {
            for id in &ids {
                if let Some(mut e) = hub.store.entry(id) {
                    e.data["limitAllowed"] = true.into();
                    hub.set_entry(id, &e.data);
                }
            }
            true
        }
        (Some("agent"), "raise") => {
            let to = dollars(&l["raiseTo"]);
            if to <= 0.0 {
                bail!("the card has no amount to raise to");
            }
            hq::run(&kernel().await?, &[agent, "set", "limit", &to.to_string()], None, READ).await?;
            true
        }
        (Some("person"), "add" | "raise") => {
            let person = l["person"].as_str().ok_or_else(|| anyhow!("the card has no person"))?;
            let to = dollars(if option == "add" { &l["addTo"] } else { &l["raiseTo"] });
            let bin = crate::remote::account::bin().await.ok_or_else(|| anyhow!("kith-auth wasn't found"))?;
            let budget = format!("budget={to}");
            let _w = crate::api::people::AUTH_WRITES.lock().await;
            crate::api::authority::run_auth(&bin, &["member", agent, person, &budget]).await?;
            true
        }
        (Some("personAll"), "add" | "raise") => {
            let person = l["person"].as_str().ok_or_else(|| anyhow!("the card has no person"))?;
            let to = dollars(if option == "add" { &l["addTo"] } else { &l["raiseTo"] });
            if to <= 0.0 {
                bail!("the card has no amount to raise to");
            }
            // A bot's card was made for a live parent; the parent may have been removed since.
            if entry.data["botName"].is_string() && hub.store.person(person).is_none() {
                bail!("That person is no longer here.");
            }
            set_person_cap(person, &to.to_string()).await?;
            true
        }
        (Some("bots"), "add" | "raise") => {
            let to = dollars(if option == "add" { &l["addTo"] } else { &l["raiseTo"] });
            if to <= 0.0 {
                bail!("the card has no amount to raise to");
            }
            set_bots_cap(&to.to_string()).await?;
            true
        }
        (_, "stop" | "leave") => false,
        _ => bail!("That isn't one of the choices on this card."),
    };
    let mut data = entry.data.clone();
    data["status"] = "answered".into();
    data["selected"] = option.into();
    hub.set_entry(&entry.id, &data);
    for id in &ids {
        let Some(mut e) = hub.store.entry(id) else { continue };
        if !run {
            e.data["status"] = "cancelled".into();
            hub.set_entry(id, &e.data);
            continue;
        }
        resend(hub, &bot, e)?;
    }
    Ok(json!({}))
}

/// Sends a held message to its bot again (as the sign-in card does).
fn resend(hub: &Hub, bot: &str, mut entry: Entry) -> Result<()> {
    let config = hub.store.bot(bot)?.filter(|b| !b.deleted).ok_or_else(|| anyhow!("the agent is gone"))?.config;
    let attachments = entry.data["attachments"].as_array().cloned().unwrap_or_default();
    let text = entry.data["text"].as_str().unwrap_or_default();
    let call = entry.data["via"] == "call";
    let prompt = crate::chat::prompt::of_message(&hub.store, &config, text, &attachments, call);
    entry.data["status"] = "queued".into();
    hub.set_entry(&entry.id, &entry.data);
    let lane = Lane { chat: entry.bot_id.clone(), thread: entry.thread_id.clone() };
    hub.send_cmd(bot, Cmd::Send { lane, entry_id: entry.id, text: prompt, route: false })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    #[test]
    fn a_limit_card_keeps_words_for_the_person_without_the_owners_name_for_them() {
        let written = |name: &str| guest_card("b", "house", "guest-1", name, 21.0, 20.0, Some("May"), &[]);
        let mut card = written("Slow payer");
        keep_theirs(&mut card, &written("Robin"));
        let theirs = &card[crate::cards::person_copy::FIELD];
        assert_eq!(theirs["personName"], "Robin");
        assert!(!theirs.to_string().contains("Slow payer"), "{theirs}");
        assert!(card["title"].as_str().unwrap().starts_with("Slow payer reached"), "the owner's words stay");
    }

    #[test]
    fn agent_names_reach_the_kernel_only_when_plain() {
        assert!(valid_agent("architect"));
        assert!(valid_agent("lab-2"));
        assert!(!valid_agent("-x"));
        assert!(!valid_agent("a b"));
        assert!(!valid_agent("../etc"));
        assert!(!valid_agent(""));
    }

    #[test]
    fn the_card_offers_allow_raise_stop_and_hold_drops_allow() {
        let state = json!({"agent": "architect", "limit": 300, "at": "ask", "spent": 300.4, "perRun": 2.92,
            "runs": 99, "month": "October", "raiseTo": 400, "resets": "2026-11-01"});
        let card = agent_card("bot1", &state, &["e1".into()]);
        assert_eq!(card["title"], "This run is waiting: architect has used its $300 for October.");
        let names: Vec<&str> = card["options"].as_array().unwrap().iter().filter_map(|o| o["name"].as_str()).collect();
        assert_eq!(names, ["Allow this run", "Raise to $400", "Stop"]);
        assert_eq!(card["limit"]["entryIds"], json!(["e1"]));
        let mut held = state.clone();
        held["at"] = "hold".into();
        let card = agent_card("bot1", &held, &[]);
        let ids: Vec<&str> =
            card["options"].as_array().unwrap().iter().filter_map(|o| o["optionId"].as_str()).collect();
        assert_eq!(ids, ["raise", "stop"]);
    }

    #[test]
    fn a_guest_card_waits_for_the_owner() {
        let card = guest_card("g1", "video", "mia", "Mia", 20.1, 20.0, Some("October"), &["e1".into()]);
        assert_eq!(card["approver"], "owner");
        assert_eq!(card["title"], "Mia reached their $20 for October. Their last message wasn't run.");
        let names: Vec<&str> = card["options"].as_array().unwrap().iter().filter_map(|o| o["name"].as_str()).collect();
        assert_eq!(names, ["Add $10", "Raise to $40", "Leave it"]);
    }

    #[test]
    fn a_bots_card_raises_the_cap_for_all_the_owners_bots() {
        let card = bots_card("b1", "house", "bot-k", "Rex", 50.2, 50.0, Some("October"), &["e1".into()]);
        assert_eq!(card["title"], "Your bots reached their $50 for October. Rex's last message wasn't run.");
        assert_eq!(card["limit"]["kind"], "bots");
        assert_eq!((card["limit"]["addTo"].as_f64(), card["limit"]["raiseTo"].as_f64()), (Some(60.0), Some(100.0)));
        let names: Vec<&str> = card["options"].as_array().unwrap().iter().filter_map(|o| o["name"].as_str()).collect();
        assert_eq!(names, ["Add $10", "Raise to $100", "Leave it"]);
    }

    /// The kernel's refusal line whose printf format starts with `start`, rendered with `args` as the kernel does.
    fn kernel_refusal(start: &str, args: &[&str]) -> String {
        let kith = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../kernel/bin/kith");
        let src = std::fs::read_to_string(kith).unwrap();
        let line = src.lines().find(|l| l.trim_start().starts_with(&format!("printf '{start}"))).unwrap();
        let format = line.trim_start().strip_prefix("printf '").unwrap().split('\'').next().unwrap();
        let out = std::process::Command::new("printf").arg(format).args(args).output().unwrap();
        String::from_utf8(out.stdout).unwrap()
    }

    #[test]
    fn the_kernels_refusal_lines_name_their_cap() {
        let bots = kernel_refusal("kith: your bots", &["50.2", "50", "bot-k"]);
        assert!(bots.starts_with("kith: your bots have used $50.20 of their $50"), "{bots}");
        assert_eq!(refused_at(&bots), Some("bots"));
        let person = kernel_refusal("kith: %s has used", &["mia", "20.1", "20", "video", "video", "mia"]);
        assert!(person.starts_with("kith: mia has used $20.10 of their $20"), "{person}");
        assert_eq!(refused_at(&person), Some("person"));
        assert_eq!(refused_at("kith: not allowed (kith-auth member video mia)"), None);
    }

    #[test]
    fn the_person_cap_refusal_is_its_own_kind() {
        // The kernel's own words for a person at their one cap over all their agents.
        let all = kith_kernel::launch::person_cap::over_text("mia", 20.1, "20");
        assert!(all.starts_with("kith: mia has used $20.10 of their $20 this month across their agents"), "{all}");
        assert_eq!(refused_at(&all), Some("personAll"));
        // The per-agent and the bots' lines keep their kinds, and an unrelated refusal is none.
        let one = "kith: mia has used $20.10 of their $20 this month on video; the owner can raise it";
        assert_eq!(refused_at(one), Some("person"));
        assert_eq!(refused_at("kith: your bots have used $50.20 of their $50 this month together"), Some("bots"));
        assert_eq!(refused_at("kith: mia's spending limit across their agents can't be read; ask the owner"), None);
    }

    #[test]
    fn a_person_cap_card_raises_the_persons_one_limit() {
        let card = person_all_card("g1", "video", "mia", "Mia", 20.1, 20.0, Some("October"), &["e1".into()]);
        assert_eq!(card["approver"], "owner");
        assert_eq!(
            card["title"],
            "Mia reached their $20 for October across all their agents. Their last message wasn't run."
        );
        assert_eq!(card["limit"]["kind"], "personAll");
        assert_eq!((card["limit"]["addTo"].as_f64(), card["limit"]["raiseTo"].as_f64()), (Some(30.0), Some(40.0)));
        let names: Vec<&str> = card["options"].as_array().unwrap().iter().filter_map(|o| o["name"].as_str()).collect();
        assert_eq!(names, ["Add $10", "Raise to $40", "Leave it"]);
    }

    #[test]
    fn a_members_bot_spends_against_its_parents_cap_and_a_gone_parent_has_none() {
        use crate::store::{BotGuest, BotState, Store};
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        store.put_person("sam", "Sam").unwrap();
        let guest = |id: &str, owner: Option<&str>, state| BotGuest {
            bot_id: id.into(),
            person_id: format!("bot-{id}"),
            owner_person: owner.map(str::to_owned),
            name: "Rex".into(),
            provider: "grok".into(),
            agents: vec![],
            state,
            device_key: None,
            cloud_device: None,
            rate_per_hour: 60,
            concurrent: 2,
            turn_timeout_s: 300,
            wake_profile: None,
            created_at: 1,
            joined_at: Some(1),
            decided_at: Some(1),
            decided_by: None,
            last_seen_at: None,
            revoked_at: None,
            revoked_why: None,
        };
        store.put_bot_guest(&guest("a", Some("sam"), BotState::Active)).unwrap();
        store.put_bot_guest(&guest("b", Some("sam"), BotState::Revoked)).unwrap();
        store.put_bot_guest(&guest("c", Some("gone"), BotState::Active)).unwrap();
        store.put_bot_guest(&guest("d", None, BotState::Active)).unwrap();
        let h = cap_holder(&store, "bot-a").unwrap();
        assert_eq!((h.person.as_str(), h.bot.as_deref()), ("sam", Some("Rex")));
        let plain = cap_holder(&store, "sam").unwrap();
        assert_eq!((plain.person.as_str(), plain.bot), ("sam", None));
        assert!(cap_holder(&store, "bot-b").is_none(), "a revoked bot has no card");
        assert!(cap_holder(&store, "bot-c").is_none(), "a removed parent has no card");
        assert!(cap_holder(&store, "bot-d").is_none(), "the owner's own bots are the bots cap");

        // The card names the parent and the bot, and its raise targets the parent.
        let mut card = person_all_card("chat", "scout", &h.person, "Sam", 20.0, 20.0, Some("2026-12"), &[]);
        bot_card_words(&mut card, "Rex", "Sam", 20.0, Some("2026-12"));
        assert_eq!(card["limit"]["person"], "sam");
        assert_eq!(card["limit"]["kind"], "personAll");
        assert_eq!(card["limit"]["raiseTo"], 40.0);
        assert_eq!(card["botName"], "Rex");
        assert!(card["title"].as_str().unwrap().starts_with("Sam's bot Rex reached Sam's $20"));
    }

    #[test]
    fn person_limits_are_dollars_or_none_and_a_default_is_twenty() {
        assert_eq!(person_id(&json!({"personId": "mia"})).unwrap(), "mia");
        assert!(person_id(&json!({"personId": "../x"})).is_err());
        assert!(person_id(&json!({})).is_err());
        assert_eq!(DEFAULT_PERSON_CAP, "20");
    }

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn a_guests_card_says_when_the_limit_resets_and_whose_it_is() {
        let cards = [
            guest_card("g1", "video", "mia", "Mia", 20.1, 20.0, Some("December"), &[]),
            person_all_card("g1", "video", "mia", "Mia", 20.1, 20.0, Some("December"), &[]),
            bots_card("b1", "house", "bot-k", "Rex", 50.2, 50.0, Some("December"), &[]),
        ];
        for mut card in cards {
            add_reset_and_owner(&mut card, Some("Sam".into()), day(2026, 12, 23));
            assert_eq!(card["limit"]["resets"], "2027-01-01");
            assert_eq!(card["ownerName"], "Sam");
        }
        let mut card = guest_card("g1", "video", "mia", "Mia", 20.1, 20.0, Some("October"), &[]);
        add_reset_and_owner(&mut card, None, day(2026, 10, 31));
        assert_eq!(card["limit"]["resets"], "2026-11-01");
        assert!(card.get("ownerName").is_none(), "no name, no field");
    }

    #[test]
    fn a_guest_is_told_about_their_limit_in_their_own_words() {
        let today = day(2026, 12, 23);
        let all = kith_kernel::launch::person_cap::over_text("mia", 20.1, "20");
        assert_eq!(
            notice_text(&all, false, today),
            "You've used your $20 for December. It resets on 1 January. The owner can raise it."
        );
        let one = kernel_refusal("kith: %s has used", &["mia", "20.1", "20", "video", "video", "mia"]);
        assert_eq!(
            notice_text(&one, false, today),
            "You've used your $20 for December with this agent. It resets on 1 January. The owner can raise it."
        );
        let used_up = "The $50 limit for December is used up. It resets on 1 January. The owner can raise it.";
        let bots = kernel_refusal("kith: your bots", &["50.2", "50", "bot-k"]);
        assert_eq!(notice_text(&bots, false, today), used_up);
        // A bot guest's chat is not told "your": the limit is its parent's.
        let parent = kith_kernel::launch::person_cap::over_text("sam", 50.2, "50");
        assert_eq!(notice_text(&parent, true, today), used_up);
    }

    #[test]
    fn any_other_refusal_keeps_the_kernels_words() {
        for refused in [
            "kith: not allowed (kith-auth member video mia)",
            "kith: mia's spending limit across their agents can't be read; ask the owner",
            "kith: mia has used $20.10 of their budget",
        ] {
            assert_eq!(
                notice_text(refused, false, day(2026, 12, 23)),
                format!("Couldn't run this agent for you: {refused}")
            );
        }
    }

    #[test]
    fn tell_is_once_a_month() {
        assert!(tell_due("tell-test", "October"));
        assert!(!tell_due("tell-test", "October"));
        assert!(tell_due("tell-test", "November"));
    }
}
