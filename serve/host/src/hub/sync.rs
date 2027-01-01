//! Bot snapshots shared by full, incremental and live synchronization.

use super::Hub;
use crate::chat::names::{self, View};
use crate::store::{BotRow, Lane, ReadScope, Sender};
use anyhow::Result;
use serde_json::{Value, json};

impl Hub {
    pub fn bot_json(&self, row: &BotRow) -> Value {
        let cfg = &row.config;
        let mut v = serde_json::to_value(cfg).expect("BotConfig is plain data and always serializes");
        v["managedWorkspace"] = crate::agent::workspace::is_managed(cfg).into();
        // A host-native row the host no longer runs (C5); left out for every other row.
        if cfg.is_native() {
            v["needsKithAgent"] = true.into();
        }
        // Null where there is no switch to show.
        v["harnessMemory"] =
            (!cfg.is_group() && crate::agent::own_memory::switchable(cfg)).then_some(cfg.harness_memory).into();
        if !cfg.is_group() {
            // The bot's own chat; a thread's comes with the thread (`thread`).
            v["folder"] = crate::agent::folder::describe_cached(&self.store, cfg, &Lane::main(&cfg.id));
            v["sharedMemory"] = crate::chat::memory::shared(cfg).into();
            v["memoryRev"] = self.store.memory_rev().into();
        }
        let rt = if cfg.is_group() { self.group_runtime(cfg) } else { self.bot_runtime(&cfg.id) };
        // Every place it works in at once; `workingChat`/`workingThread` name one of them.
        let lanes: Vec<Value> =
            self.working_lanes(cfg).iter().map(|l| json!({"chat": l.chat, "thread": l.thread})).collect();
        v["workingLanes"] = lanes.into();
        let last = self.store.last_message(&cfg.id);
        v["rev"] = row.rev.into();
        // A bot an agent rename folded into another is gone to the apps (their chat is the other bot's now), though the row stays.
        v["deleted"] = (!row.is_hq_live()).into();
        v["status"] = json!(rt.status);
        v["activity"] = rt.activity.into();
        v["startedAt"] = rt.started_at.into();
        v["workingChat"] = rt.lane.as_ref().map(|l| l.chat.clone()).into();
        // Fast mode is gone, but the fields are part of the contract: old apps read "unsupported" and hide the
        // switch.
        v["fastMode"] = false.into();
        v["fastModeSupport"] = "unsupported".into();
        v["fastModeIssue"] = Value::Null;
        v["workingThread"] = rt.lane.and_then(|l| l.thread).into();
        let (unread, people) = self.store.unread_counts(&cfg.id, row.read_rev, ReadScope::All);
        v["unread"] = unread.into();
        if cfg.is_group() {
            v["unreadPeople"] = people.into();
        }
        let preview = last.as_ref().map(|l| match &l.author {
            // A group names who spoke.
            Some(author) if cfg.is_group() => format!("{}: {}", self.bot_name(author), l.text),
            Some(_) => l.text.clone(),
            None => match l.sender.as_ref().filter(|_| cfg.is_group()) {
                // Apps read a bare "You:" as an unsent message; under another name it has to be said here.
                Some(from) if l.unsent => format!("{}: Message unsent", self.sender_name(from)),
                Some(from) => format!("{}: {}", self.sender_name(from), l.text),
                None => format!("You: {}", l.text),
            },
        });
        v["lastMessage"] = preview.map(|p| crate::agent::acp::truncate(&p, 280)).into();
        // The newest thread summary this bot's row may show (an app picks it over `lastMessage` when `rowShowsSummary`).
        // The same audience rule as an invited person's thread rows; a bot guest's chat shows none.
        let summary = self.store.last_thread_summary(&cfg.id).filter(|(_, audience)| {
            crate::api::roles::may_see_summary(cfg.person.as_deref(), audience)
                && cfg.person.as_deref().is_none_or(|p| self.store.bot_guest_of_person(p).is_none())
        });
        v["lastSummary"] = summary.map(|(t, _)| crate::agent::acp::truncate(&t, 280)).into();
        v["lastAt"] = last.map_or(cfg.created_at, |l| l.at).into();
        // The chat of a bot guest: the apps tag it and show it read-only. Absent for every other row.
        if let Some(g) = cfg.person.as_deref().and_then(|p| self.store.bot_guest_of_person(p)) {
            let owner_name = g.owner_person.as_deref().map(|p| names::name_of(&self.store, p, View::Owner));
            v["botGuest"] = json!({
                "botId": g.bot_id, "name": g.name, "provider": g.provider,
                "ownerPerson": g.owner_person, "ownerName": owner_name,
            });
        }
        v
    }

    /// What a group's row calls someone else who wrote there: a bot by the name on the message, a person by `names` (the
    /// row is the owner's). Never an id.
    fn sender_name(&self, from: &Sender) -> String {
        let named = |name: &str, id: &str| !name.is_empty() && name != id;
        match from {
            Sender::Bot { id, name } if named(name, id) => name.clone(),
            Sender::Bot { .. } => "Bot".into(),
            Sender::Person { id, name } => {
                let stored = names::Stored::unmarked(name);
                names::shown_name(&self.store, std::slice::from_ref(id), stored, View::Owner)
            }
        }
    }

    /// Full refreshes retain cached client state, so they need deletion records too.
    pub fn bots_json(&self, since: i64) -> Result<Vec<Value>> {
        Ok(self.store.bots()?.iter().filter(|b| b.rev > since).map(|b| self.bot_json(b)).collect())
    }
}

#[cfg(test)]
mod tests;
