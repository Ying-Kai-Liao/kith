//! The owner's person chats (designs/2026-11-24-app-to-design/phase4a-build §4.5): `personChats`, `personChatHistory`,
//! `personChatSend` and `personChatRead`. All of them are the owner's alone: none is on the member or bot lists, so
//! `guard` and `bot_call` never reach this file, and the `personChat` event they pair with reaches only the owner
//! (`roles::route`'s default arm). A person's own side of a chat is the cloud's, never this host's.

use super::person_agents;
use super::str_arg;
use crate::hub::Hub;
use crate::remote::person_chat;
use crate::store::{PC_OK, PcMessage};
use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use std::ops::ControlFlow;
use std::sync::Arc;

const DEFAULT_PAGE: i64 = 30;
const MAX_PAGE: i64 = 100;

pub(super) async fn call(hub: &Arc<Hub>, method: &str, b: Value) -> Result<ControlFlow<Value, Value>> {
    Ok(ControlFlow::Break(match method {
        "personChats" => chats(hub)?,
        "personChatHistory" => history(hub, &b)?,
        "personChatSend" => send(hub, &b).await?,
        "personChatAgents" => person_agents::list(hub, str_arg(&b, "contactId")?)?,
        "personChatAgentLevel" => {
            person_agents::set_level(hub, str_arg(&b, "contactId")?, str_arg(&b, "agent")?, str_arg(&b, "level")?)?
        }
        "personChatAgentRemove" => person_agents::remove(hub, str_arg(&b, "contactId")?, str_arg(&b, "agent")?).await?,
        "personChatRead" => read(hub, &b)?,
        _ => return Ok(ControlFlow::Continue(b)),
    }))
}

/// Sends the owner's text, then starts the run of every agent of the owner's it @-mentions (`person_agents`). Only this
/// owner call starts one: a message of the other person, or one collected from the cloud, never does.
async fn send(hub: &Arc<Hub>, b: &Value) -> Result<Value> {
    let (contact_id, text, msg_id) = (str_arg(b, "contactId")?, str_arg(b, "text")?, str_arg(b, "msgId")?);
    let sent = person_chat::send(hub, contact_id, text, msg_id).await?;
    person_agents::after_send(hub, contact_id, msg_id, text);
    Ok(sent)
}

/// One message as the apps read it. `mine` is whether the owner's account wrote it (from this Mac or any of their
/// devices); a message that didn't open has no text and says so by its state.
fn message_json(m: &PcMessage, other_user: &str) -> Value {
    let body: Value =
        if m.state == PC_OK { serde_json::from_str(&m.plaintext).unwrap_or(Value::Null) } else { Value::Null };
    json!({
        "msgId": m.msg_id, "contactId": m.contact_id, "epoch": m.epoch, "senderUserId": m.sender_user_id,
        "mine": m.sender_user_id != other_user, "senderDevice": m.sender_device,
        "text": body["text"], "state": m.state, "sentAt": m.sent_at, "receivedAt": m.received_at,
        "author": claimed(&body["author"], &m.sender_user_id), "system": joined(&body["system"], &m.sender_user_id),
        "share": share_event(&body["system"], &m.sender_user_id),
    })
}

/// The `system` of a message when it is the agentJoined line, the one shape `PersonChatSystem` describes. The phone
/// decodes the whole chat list as that type, so one line of another shape (a share card) there fails every chat; those
/// lines go to `share`, and anything else is dropped.
fn joined(field: &Value, sender: &str) -> Value {
    let whole = field["event"] == "agentJoined"
        && kith_wire::rpc::SCHEMA.check("PersonChatSystem", field, kith_wire::check::Mode::Consumer).is_empty();
    if whole { claimed(field, sender) } else { Value::Null }
}

/// The `system` of a message when it is a share event the contract knows (`ShareSystemEvent`), the sender's own.
fn share_event(field: &Value, sender: &str) -> Value {
    // Consumer mode: an event leaves out the fields it doesn't use, and it does not reject an event name it doesn't know,
    // so the name is checked against the contract's ShareEvent values.
    let schema = &kith_wire::rpc::SCHEMA;
    let named = field["event"]
        .as_str()
        .is_some_and(|e| schema.enum_schema("ShareEvent").is_some_and(|en| en.values.contains(&e)));
    let known = named && schema.check("ShareSystemEvent", field, kith_wire::check::Mode::Consumer).is_empty();
    if known { claimed(field, sender) } else { Value::Null }
}

/// An `author` or `system` field of a message, kept only when it says it is of the account that sealed the message: an
/// agent's reply is the owner's, so the other person cannot write a line that reads as an agent's or as "an agent joined".
fn claimed(field: &Value, sender: &str) -> Value {
    if field["ofUser"].as_str() == Some(sender) { field.clone() } else { Value::Null }
}

/// Every contact with its last message, unread count, whether it is live, paused or ended, and the devices the other
/// account added after the chat began (shown as "Jasmine added a device", the directory-trust mitigation of §3).
fn chats(hub: &Hub) -> Result<Value> {
    let mut out = Vec::new();
    for c in hub.store.all_contacts()? {
        let last = hub.store.pc_last(&c.contact_id)?;
        let started = hub.store.pc_first_sent(&c.contact_id)?;
        let added: Vec<Value> = match (started, hub.store.contact_meta(&c.contact_id).directory) {
            (Some(started), Some(dir)) => dir
                .devices
                .iter()
                .filter(|d| d.user_id == c.user_id && d.added_at > started)
                .map(|d| json!({"key": d.key, "name": d.name, "platform": d.platform, "addedAt": d.added_at}))
                .collect(),
            _ => Vec::new(),
        };
        let person = hub.store.membership_of_user(&c.user_id).map(|m| m.person_id);
        let mut row = json!({
            "contactId": c.contact_id, "userId": c.user_id, "personId": person, "live": c.live, "mine": c.mine,
            "epoch": c.epoch, "endedBy": c.ended_by,
            "lastMessage": last.as_ref().map(|m| message_json(m, &c.user_id)),
            "unread": hub.store.pc_unread(&c.contact_id, &c.user_id)?,
            "devicesAdded": added,
        });
        // The person left (their own act, `remote::left`): the contact and chat stay, the person is gone. Read while the
        // account has no live binding, so a share that seated them again hides it (the row is kept).
        if person.is_none()
            && let Some(l) = hub.store.left_of_user(&c.user_id)
        {
            row["left"] =
                json!({"at": l.left_at, "agents": l.agents.iter().map(|a| a.name.as_str()).collect::<Vec<_>>()});
        }
        out.push(row);
    }
    Ok(json!({"contacts": out}))
}

/// A page of a chat's history, oldest first: the newest `limit` messages, or those before the message `before`.
fn history(hub: &Hub, b: &Value) -> Result<Value> {
    let contact_id = str_arg(b, "contactId")?;
    let contact =
        hub.store.contact_by_id(contact_id).ok_or_else(|| anyhow!("This computer doesn't know that chat."))?;
    let limit = b["limit"].as_i64().unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE);
    let (messages, more) = hub.store.pc_history(contact_id, b["before"].as_str(), limit)?;
    Ok(
        json!({"messages": messages.iter().map(|m| message_json(m, &contact.user_id)).collect::<Vec<_>>(), "more": more}),
    )
}

/// Marks a chat read through a send time (`sentAt` of the newest message the person saw).
fn read(hub: &Hub, b: &Value) -> Result<Value> {
    let contact_id = str_arg(b, "contactId")?;
    let through = b["through"].as_i64().ok_or_else(|| anyhow!("`through` is required"))?;
    hub.store.contact_by_id(contact_id).ok_or_else(|| anyhow!("This computer doesn't know that chat."))?;
    Ok(json!({"readThrough": hub.store.pc_mark_read(contact_id, through)?}))
}
