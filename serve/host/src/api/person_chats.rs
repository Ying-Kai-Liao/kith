//! The owner's person chats (designs/2026-11-24-app-to-design/phase4a-build §4.5): `personChats`, `personChatHistory`,
//! `personChatSend` and `personChatRead`. All of them are the owner's alone: none is on the member or bot lists, so
//! `guard` and `bot_call` never reach this file, and the `personChat` event they pair with reaches only the owner
//! (`roles::route`'s default arm). A person's own side of a chat is the cloud's, never this host's.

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
        "personChatSend" => {
            person_chat::send(hub, str_arg(&b, "contactId")?, str_arg(&b, "text")?, str_arg(&b, "msgId")?).await?
        }
        "personChatRead" => read(hub, &b)?,
        _ => return Ok(ControlFlow::Continue(b)),
    }))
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
    })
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
        out.push(json!({
            "contactId": c.contact_id, "userId": c.user_id, "personId": person, "live": c.live, "mine": c.mine,
            "epoch": c.epoch, "endedBy": c.ended_by,
            "lastMessage": last.as_ref().map(|m| message_json(m, &c.user_id)),
            "unread": hub.store.pc_unread(&c.contact_id, &c.user_id)?,
            "devicesAdded": added,
        }));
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
