//! Where the owner's message goes (designs/2026-11-29-work-topics): a work item they chose, a new one they named, or
//! plain chat. The host never picks an item on its own; absent means plain chat.

use crate::hub::Hub;
use crate::store::{BotConfig, Lane};
use anyhow::{Result, anyhow, bail};
use serde_json::Value;

/// The `topic` of a `send`.
#[derive(Debug, PartialEq, Eq)]
pub enum Choice {
    Plain,
    Existing(String),
    New(String),
}

/// Reads `topic`: an item id, `{"new": title}`, or null/absent/empty for plain chat.
pub fn choice_of(b: &Value) -> Result<Choice> {
    match &b["topic"] {
        Value::Null => Ok(Choice::Plain),
        Value::String(id) if id.is_empty() => Ok(Choice::Plain),
        Value::String(id) => Ok(Choice::Existing(id.clone())),
        Value::Object(o) => match o.get("new").and_then(Value::as_str) {
            Some(title) => match crate::store::clean_work_title(title) {
                Some(title) => Ok(Choice::New(title)),
                None => bail!("a topic needs a title"),
            },
            None => bail!("topic must be an id or {{\"new\": title}}"),
        },
        _ => bail!("topic must be an id or {{\"new\": title}}"),
    }
}

/// Checks the choice before anything is saved: only the owner's own agents take one, and an item must exist.
pub fn check(hub: &Hub, cfg: &BotConfig, choice: &Choice) -> Result<()> {
    if *choice == Choice::Plain {
        return Ok(());
    }
    // Invitee chats are left out of Work entirely.
    if cfg.person.is_some() {
        bail!("a topic is only for your own agents");
    }
    if let Choice::Existing(id) = choice
        && hub.store.work_item(id).is_none()
    {
        bail!("unknown topic");
    }
    Ok(())
}

/// Makes the choice real, right before the message is saved: a new item (its project set once, now), or the existing one
/// with this chat's agent in it, reopened when the owner's word lands in a closed one. Returns the item id.
pub fn apply(hub: &Hub, cfg: &BotConfig, lane: &Lane, choice: Choice) -> Result<Option<String>> {
    match choice {
        Choice::Plain => Ok(None),
        Choice::New(title) => {
            // The lane's own project (the first it works under), else the agent's, else none.
            let project = crate::agent::project::read(&hub.store, lane)
                .and_then(|s| s.projects.into_iter().next())
                .or_else(|| cfg.project.clone());
            let item = hub.store.create_work_item(&title, project.as_deref(), &cfg.id, "owner")?;
            Ok(Some(item.id))
        }
        Choice::Existing(id) => {
            let item = hub.store.work_item(&id).ok_or_else(|| anyhow!("unknown topic"))?;
            hub.store.add_work_member(&id, &cfg.id, "owner")?;
            if item.status == "open" {
                hub.store.touch_work_item(&id)?;
            } else {
                hub.store.reopen_work_item(&id)?;
            }
            Ok(Some(id))
        }
    }
}
