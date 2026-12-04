//! An invited person's Work (multi-agent people, "Jasmine's Work tab"): `memberWork`, the topics they are part of and
//! nothing else of the owner's. A topic is part of their Work when it is in a room they are seated in now, or in their
//! person chat, and EVERY message of it is one they are shown (`chat::room_post::seen_by`: from their stay on, stamped).
//! A topic with one line they could not read, or one that reaches into another chat, is not listed at all, so no title,
//! line or time of it can come from a line they were not shown (architect, 2026-12-03).
//!
//! Every field is made from the lines they are shown, at the moment of the read: the title is the first sentence of the
//! first agent line they are shown (never a title stored on the topic, which an owner rename or a summary of the whole
//! thread may have written), the line the newest, the time that of the newest shown line. Nothing here carries a project,
//! a count, a cost, a path, a card or an agent step. Their seat and their person chat are asked again on every call, so
//! a room left or a revoke empties the list at the next read; there is no event of its own (an app reads again on the
//! entries and messages it is already told of).
//!
//! Only a person's own device is asked (`Principal::Member`): a bot guest is refused, and the method is off the bot lists.

use super::devices::{Caller, NotAllowed, Principal, principal};
use super::work::first_sentence;
use crate::chat::room_people::live_seat_held;
use crate::chat::room_pointer;
use crate::chat::room_post::{SEEN_KINDS, sees};
use crate::hub::Hub;
use crate::remote::core_revokes::{Held, held};
use crate::store::{Entry, PC_OK, agent_title};
use anyhow::Result;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::ops::ControlFlow;
use std::sync::Arc;

/// The most topics one read answers.
const MAX_TOPICS: usize = 100;
/// How long a title or line may be.
const MAX_LINE: usize = 200;

pub(super) async fn call(hub: &Arc<Hub>, caller: &Caller, method: &str, b: Value) -> Result<ControlFlow<Value, Value>> {
    let member = || match principal(&hub.store, caller) {
        Principal::Member(person) => Ok(person),
        _ => Err(NotAllowed("This isn't available to this account.".to_owned())),
    };
    Ok(ControlFlow::Break(match method {
        "memberWork" => member_work(hub, &member()?).await?,
        _ => return Ok(ControlFlow::Continue(b)),
    }))
}

/// One topic as the person is shown it, before it is turned to JSON.
struct Row {
    id: String,
    title: String,
    line: String,
    open: Value,
    updated_at: i64,
    last_line_id: Option<String>,
    waiting_on: Option<&'static str>,
    owner_name: Option<String>,
    agents: Vec<String>,
}

impl Row {
    fn json(self) -> Value {
        let mut v = json!({
            "id": self.id, "title": self.title, "line": self.line, "open": self.open, "updatedAt": self.updated_at,
            "agents": self.agents,
        });
        if let Some(id) = self.last_line_id {
            v["lastLineId"] = id.into();
        }
        if let Some(on) = self.waiting_on {
            v["waitingOn"] = on.into();
        }
        if let Some(name) = self.owner_name {
            v["ownerName"] = name.into();
        }
        v
    }
}

pub(super) async fn member_work(hub: &Hub, person: &str) -> Result<Value> {
    let held = held(person).await.map_err(|e| e.context("This computer couldn't check who you are; try again."))?;
    let mut rows = room_rows(hub, person, &held).await;
    rows.extend(chat_rows(hub, &held));
    rows.sort_by_key(|r| std::cmp::Reverse(r.updated_at));
    rows.truncate(MAX_TOPICS);
    Ok(json!({"topics": rows.into_iter().map(Row::json).collect::<Vec<_>>()}))
}

fn clip(s: &str) -> String {
    s.chars().take(MAX_LINE).collect()
}

/// The topics of every room they are seated in now.
async fn room_rows(hub: &Hub, person: &str, held: &Held) -> Vec<Row> {
    let mut out = vec![];
    for room in hub.store.bots().unwrap_or_default().into_iter().filter(|r| !r.deleted && r.config.is_group()) {
        let Some(seat) = live_seat_held(&hub.store, person, held, &room.config.id).await else { continue };
        // The name of each agent of the room: what `myRooms` lists, and all a person is told of one.
        let names: BTreeMap<String, String> = room
            .config
            .members
            .iter()
            .filter_map(|m| hub.store.bot(m).ok().flatten().filter(|b| !b.deleted))
            .map(|b| (b.config.id, b.config.name))
            .collect();
        let owner = hub_owner_name(hub, &room.config.members).await;
        for root in hub.store.room_topic_roots(&room.config.id).unwrap_or_default() {
            let Ok(lines) = hub.store.topic_lines(&root) else { continue };
            if let Some(row) = room_row(&root, &room.config.id, seat.joined, held, &names, owner.as_deref(), &lines) {
                out.push(row);
            }
        }
    }
    out
}

/// The owner's name, as `myRooms` finds it: asked through the Kith agents of the room until one answers.
async fn hub_owner_name(hub: &Hub, members: &[String]) -> Option<String> {
    for m in members {
        let hq = hub.store.bot(m).ok().flatten().and_then(|b| b.config.hq_agent);
        if let Some(hq) = hq
            && let Some(name) = hub.owner_name(&hq).await
        {
            return Some(name);
        }
    }
    None
}

/// The row of one room topic, `None` when it is not part of their Work: a message they are not shown (older than their
/// stay, unstamped), a line in another chat, or nothing they are shown at all.
fn room_row(
    topic: &str,
    room: &str,
    seat: i64,
    held: &Held,
    names: &BTreeMap<String, String>,
    owner_name: Option<&str>,
    lines: &[(Entry, Option<i64>)],
) -> Option<Row> {
    let mut shown: Vec<&Entry> = vec![];
    let mut waiting: Option<&'static str> = None;
    for (e, origin) in lines {
        if e.bot_id != room {
            return None;
        }
        if room_pointer::is_pointer(&e.kind, &e.data) {
            // A pointer older than their stay is not theirs to hear of; it is no reason to drop the topic.
            if sees(seat, *origin) {
                let on = e.data["waitingOn"].as_str().unwrap_or("owner");
                if held.ids.iter().any(|id| id == on) {
                    waiting = Some("you");
                } else if on == "owner" && waiting.is_none() {
                    waiting = Some("owner");
                }
            }
            continue;
        }
        if !SEEN_KINDS.contains(&e.kind.as_str()) || !sees(seat, *origin) {
            return None;
        }
        shown.push(e);
    }
    let first_agent = shown.iter().find(|e| e.kind == "agent");
    let title =
        first_agent.and_then(|e| e.data["text"].as_str().and_then(agent_title)).unwrap_or_else(|| "Chat".to_owned());
    let newest_agent = shown.iter().rev().find(|e| e.kind == "agent");
    let line = newest_agent.map(|e| first_sentence(e.data["text"].as_str().unwrap_or_default())).unwrap_or_default();
    let mut agents: Vec<String> = vec![];
    for e in shown.iter().filter(|e| e.kind == "agent") {
        if let Some(name) = e.data["author"].as_str().and_then(|a| names.get(a))
            && !agents.contains(name)
        {
            agents.push(name.clone());
        }
    }
    Some(Row {
        id: topic.to_owned(),
        title: clip(&title),
        line: clip(&line),
        open: json!({"kind": "room", "id": room}),
        updated_at: shown.iter().map(|e| e.created_at).max()?,
        // Lines come oldest first, so the last shown one is the newest: where her Work row scrolls to.
        last_line_id: shown.last().map(|e| e.id.clone()),
        waiting_on: waiting,
        owner_name: owner_name.filter(|_| waiting == Some("owner")).map(str::to_owned),
        agents,
    })
}

/// The topics of their person chat with the owner: the owner's messages an agent took up, and its replies, of the chat as
/// it stands now (a ended or paused chat, or a person set aside, lists none).
fn chat_rows(hub: &Hub, held: &Held) -> Vec<Row> {
    if held.ids.iter().any(|id| hub.store.is_suspended(id)) {
        return vec![];
    }
    let Some(user) = hub
        .store
        .memberships()
        .unwrap_or_default()
        .into_iter()
        .find(|m| held.ids.contains(&m.person_id))
        .map(|m| m.user_id)
    else {
        return vec![];
    };
    let Some(contact) = hub.store.contact_of_user(&user).filter(|c| c.live) else { return vec![] };
    let mut by_topic: BTreeMap<String, Vec<(String, Value, i64)>> = BTreeMap::new();
    for (topic, msg_id) in hub.store.pc_topic_messages(&contact.contact_id, contact.epoch).unwrap_or_default() {
        let Some(m) = hub.store.pc_message(&msg_id).ok().flatten().filter(|m| m.state == PC_OK) else { continue };
        let Ok(body) = serde_json::from_str::<Value>(&m.plaintext) else { continue };
        by_topic.entry(topic).or_default().push((msg_id, body, m.sent_at));
    }
    let mut out = vec![];
    for (topic, msgs) in by_topic {
        let replies: Vec<&(String, Value, i64)> =
            msgs.iter().filter(|(_, b, _)| b["author"]["agent"].is_string() && b["text"].is_string()).collect();
        let Some(first) = replies.first() else { continue };
        let title = agent_title(first.1["text"].as_str().unwrap_or_default()).unwrap_or_else(|| "Chat".to_owned());
        let line = replies.last().map(|r| first_sentence(r.1["text"].as_str().unwrap_or_default())).unwrap_or_default();
        let mut agents: Vec<String> = vec![];
        for (_, b, _) in &replies {
            if let Some(n) = b["author"]["name"].as_str()
                && !agents.iter().any(|a| a == n)
            {
                agents.push(n.to_owned());
            }
        }
        out.push(Row {
            id: topic,
            title: clip(&title),
            line: clip(&line),
            open: json!({"kind": "chat", "id": contact.contact_id}),
            updated_at: msgs.iter().map(|m| m.2).max().unwrap_or_default(),
            last_line_id: msgs.iter().max_by_key(|m| m.2).map(|m| m.0.clone()),
            waiting_on: None,
            owner_name: None,
            agents,
        });
    }
    out
}
