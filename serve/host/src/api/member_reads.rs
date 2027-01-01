//! What an invited person reads of the owner's Kith beyond their own chats (multi-agent-people, "Jasmine's side"):
//! `memberFeed` (the posts of the rooms they are in, and the asks that name them), `agentCard` (an agent they meet) and
//! `myUsage` (what they spent this month on each agent they hold, against the limit the owner set). All three only read.
//! Each re-asks the authority on every call (a seat in a room, a grant to an agent), so an unshared agent or a room
//! left drops out at the next call. Their answers carry no folder, command, model, memory or config of the owner's, and
//! only rows that are theirs. The owner's `feed` and `feedAsks` are unchanged and stay the owner's alone.

use super::devices::{Caller, NotAllowed, Principal, principal};
use super::roles;
use super::str_arg;
use crate::chat::room_people::live_seat_held;
use crate::chat::room_post;
use crate::hub::Hub;
use crate::remote::core_revokes::{Held, held};
use crate::store::BotConfig;
use anyhow::Result;
use serde_json::{Value, json};
use std::ops::ControlFlow;
use std::sync::Arc;

/// The feed's page: as the owner's (`api/feed.rs`).
const MAX_PAGE: i64 = 50;
const DEFAULT_PAGE: i64 = 30;
/// The most asks one `memberFeed` answers.
const MAX_ASKS: usize = 50;

pub(super) async fn call(hub: &Arc<Hub>, caller: &Caller, method: &str, b: Value) -> Result<ControlFlow<Value, Value>> {
    // Only a person's own device is asked: the guard let it through, and nobody else has these methods.
    let member = || match principal(&hub.store, caller) {
        Principal::Member(person) => Ok(person),
        _ => Err(NotAllowed("This isn't available to this account.".to_owned())),
    };
    Ok(ControlFlow::Break(match method {
        "memberFeed" => member_feed(hub, &member()?, &b).await?,
        "agentCard" => agent_card(hub, &member()?, str_arg(&b, "agent")?).await?,
        "myUsage" => my_usage(hub, &member()?).await?,
        _ => return Ok(ControlFlow::Continue(b)),
    }))
}

/// Their ids, or a refusal that says to try again: nothing is read on a guess of who they are.
async fn ids_of(person: &str) -> Result<Held> {
    held(person).await.map_err(|e| e.context("This computer couldn't check who you are; try again."))
}

async fn member_feed(hub: &Hub, person: &str, b: &Value) -> Result<Value> {
    let limit = b["limit"].as_i64().unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE);
    let held = ids_of(person).await?;
    // No host rev: it would tell them how often the owner's Feed changes. They ask again; the cursor is their own.
    let asks = asks(hub, person, &held).await?;
    let (posts, next) = crate::feed::member::page(hub, person, &held, b["before"].as_i64(), limit).await?;
    let mut out = json!({"asks": asks, "posts": posts});
    if let Some(next) = next {
        out["next"] = next.into();
    }
    Ok(out)
}

/// The open asks that name them to answer ("Your turn"), oldest first, shaped as their event stream shapes an entry.
/// An ask in a group room is not here (a room shows its owner-only asks as a pointer in the room itself), nor is a key
/// or account card (the owner's alone), nor one they could not answer right now (the agent was taken from them).
async fn asks(hub: &Hub, person: &str, held: &Held) -> Result<Vec<Value>> {
    let mut out = vec![];
    for e in hub.store.open_person_ask_entries(&held.ids)? {
        if out.len() >= MAX_ASKS {
            break;
        }
        let live_chat = hub.store.bot(&e.bot_id).ok().flatten().is_some_and(|r| !r.deleted);
        if !live_chat || room_post::is_room(&hub.store, &e.bot_id) || roles::secret_card(&e.data) {
            continue;
        }
        let Some(card) = hub.store.card_by_entry(&e.id) else { continue };
        if !crate::access::may_answer(Some(person), &card).await {
            continue;
        }
        let mut v = json!(e);
        if !roles::names_to_answer(&hub.store, person, &v) {
            continue;
        }
        roles::hide_foreign_summary(&hub.store, person, &mut v);
        roles::mark_can_answer(&hub.store, Some(person), &mut v);
        out.push(v);
    }
    Ok(out)
}

/// The same words for an agent that does not exist and one that is not theirs to know.
fn unknown_agent() -> anyhow::Error {
    NotAllowed("That agent isn't available to you.".to_owned()).into()
}

/// An agent's picture as an invited person is told of it (`agentCard`, and a room's `agentList`): these three fields
/// and no other of the bot's.
pub(crate) fn avatar(c: &BotConfig) -> Value {
    json!({"source": c.avatar_source, "color": c.avatar_color, "shape": c.avatar_shape})
}

/// An agent they hold or meet in a room they are in: the owner's agent as a person is told of it. `agent` is its Kith id
/// (what `hello`'s `grantedAgents` lists) or the bot id a room lists it by (`myRooms` `agentList`).
async fn agent_card(hub: &Hub, person: &str, agent: &str) -> Result<Value> {
    let held = ids_of(person).await?;
    // The rooms they are in now, each with its agents and the bot behind each.
    let mut rooms: Vec<(String, String, Vec<String>)> = vec![];
    let mut bot_agents: Vec<(String, String)> = vec![];
    for row in hub.store.bots().unwrap_or_default().into_iter().filter(|r| !r.deleted && r.config.is_group()) {
        let Some(seat) = live_seat_held(&hub.store, person, &held, &row.config.id).await else { continue };
        for member in &row.config.members {
            let hq = hub.store.bot(member).ok().flatten().filter(|b| !b.deleted).and_then(|b| b.config.hq_agent);
            if let Some(hq) = hq {
                bot_agents.push((member.clone(), hq.to_string()));
            }
        }
        rooms.push((row.config.id, row.config.name, seat.agents));
    }
    let id = bot_agents.iter().find(|(bot, _)| bot == agent).map_or(agent, |(_, hq)| hq.as_str());
    let grant = roles::resolve(person, id).await.filter(|v| v["allowed"].as_bool() == Some(true));
    let met = rooms.iter().any(|(_, _, agents)| agents.iter().any(|a| a == id));
    if grant.is_none() && !met {
        return Err(unknown_agent());
    }
    // The owner's bot of that agent: its name and picture are all a person is told of it.
    let row = hub
        .store
        .bots()
        .unwrap_or_default()
        .into_iter()
        .find(|r| {
            r.is_hq_live()
                && r.config.person.is_none()
                && !r.config.is_group()
                && r.config.hq_agent.as_deref() == Some(id)
        })
        .ok_or_else(unknown_agent)?;
    let shared = match &grant {
        Some(v) if v["preset"].as_str() == Some("member") => "work",
        Some(_) => "ask",
        None => "none",
    };
    let c = &row.config;
    let mut card = json!({
        "agent": id, "name": c.name,
        "avatar": avatar(c),
        "shared": shared,
        "where": rooms.iter().filter(|(_, _, agents)| agents.iter().any(|a| a == id))
            .map(|(room, name, _)| json!({"kind": "room", "id": room, "name": name})).collect::<Vec<_>>(),
    });
    if let Some(owner) = hub.owner_name(id).await {
        card["ownerName"] = owner.into();
    }
    Ok(card)
}

/// What one person has of an agent's ledger answer (`kith cost members`): their spend this month and their limit, in
/// cents. Each is `None` when the answer doesn't say; `limit_unknown` is budgets that could not be read (not "no limit").
#[derive(Debug, PartialEq, Eq)]
struct Own {
    spent: Option<i64>,
    limit: Option<i64>,
    limit_unknown: bool,
}

/// Only the rows of `ids` (every id one person holds) are read, and never the ledger's `owner` row, so nothing of
/// anyone else leaves.
fn own_rows(answer: &Value, ids: &[String]) -> Own {
    #[allow(clippy::cast_possible_truncation, reason = "dollars of one person's month fit cents in an i64")]
    let cents = |d: f64| (d * 100.0).round() as i64;
    let ids: Vec<&String> = ids.iter().filter(|id| id.as_str() != "owner").collect();
    let spent = answer["people"]
        .as_object()
        .map(|people| ids.iter().filter_map(|id| people.get(*id).and_then(Value::as_f64)).sum::<f64>())
        .map(cents);
    let limit_unknown = answer.get("budgetsError").is_some() || !answer["budgets"].is_object();
    let limit = (!limit_unknown)
        .then(|| ids.iter().find_map(|id| answer["budgets"][id.as_str()].as_f64().filter(|b| *b > 0.0)))
        .flatten()
        .map(cents);
    Own { spent, limit, limit_unknown }
}

async fn my_usage(hub: &Hub, person: &str) -> Result<Value> {
    let held = ids_of(person).await?;
    let mut month = Value::Null;
    let mut agents = vec![];
    for granted in roles::granted_agents(hub, person).await {
        let mut row = json!({"agent": granted["agent"], "name": granted["name"]});
        if let Some(agent) = granted["agent"].as_str()
            && let Ok(answer) = crate::limits::members_of(agent).await
        {
            let own = own_rows(&answer, &held.ids);
            if let Some(spent) = own.spent {
                row["spentCents"] = spent.into();
            }
            if let Some(limit) = own.limit {
                row["limitCents"] = limit.into();
            }
            if own.limit_unknown {
                row["limitUnknown"] = true.into();
            }
            if month.is_null() {
                month = answer["month"].clone();
            }
        }
        agents.push(row);
    }
    let mut out = json!({"agents": agents});
    if let Some(month) = month.as_str() {
        out["month"] = month.into();
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(spent: Option<i64>, limit: Option<i64>, limit_unknown: bool) -> Own {
        Own { spent, limit, limit_unknown }
    }

    #[test]
    fn only_their_own_rows_of_the_ledger_leave() {
        let answer = json!({
            "agent": "house", "month": "2026-12",
            "people": {"sam": 1.5, "sam-old": 0.25, "ann": 99.0, "owner": 400.0},
            "budgets": {"sam": 20.0, "ann": 5.0},
        });
        let sam = ["sam".to_owned(), "sam-old".to_owned()];
        assert_eq!(own_rows(&answer, &sam), own(Some(175), Some(2000), false));
        // Another person's row is never read, and a person with none has spent nothing and has no limit.
        assert_eq!(own_rows(&answer, &["bob".to_owned()]), own(Some(0), None, false));
        // The ledger's `owner` row is the owner's, whatever id asks for it.
        assert_eq!(own_rows(&answer, &["owner".to_owned()]), own(Some(0), None, false));
    }

    #[test]
    fn a_ledger_that_cannot_be_read_is_not_nothing_spent_or_no_limit() {
        assert_eq!(own_rows(&json!({"month": "2026-12"}), &["sam".to_owned()]), own(None, None, true));
        let no_budgets = json!({"people": {"sam": 2.0}, "budgets": {}, "budgetsError": "can't read budgets"});
        assert_eq!(own_rows(&no_budgets, &["sam".to_owned()]), own(Some(200), None, true));
    }
}
