//! Whether a line is aside (designs/2026-12-01-clean-main-chat): not part of Kai's own talk with the agent, so the
//! owner's main chat, its unread and its roster preview leave it out. A stored mark (`entries.aside`), set in the same
//! insert as the topic and never changed after, from host facts only. Only the owner's agent chats get it: a person's
//! chat and a group room never do, so what a member is shown carries none.
//!
//! Rules, in order:
//! a. a prompt (a `user` line) from a manager, a schedule, an agent or a person is aside (the root of an ask, a brief, a
//!    helper run or a schedule session). The app and the terminal are Kai himself; a line nobody stamped is his too;
//! b. a notice that names a routine run (`routineId`, `coreTurn`) or a bot-to-bot message (`botMessage`) is aside;
//! c. any other line in a thread takes its root's mark, so everything in a room is aside, Kai's replies too; a missing
//!    root is not aside;
//! d. any other line of the main chat that is not a prompt takes the mark of the turn that is running (`turn_aside`,
//!    fixed when the turn started from its prompt); no turn, not aside;
//! e. except a routine's or a schedule's result (`routine-result-*`, `schedule-result-*`): that is the agent telling Kai.

use super::topic_assign::bot_config;
use super::{EntryKind, Lane};
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;

pub(super) fn decide(c: &Connection, id: &str, lane: &Lane, kind: EntryKind, data: &Value, turn_aside: bool) -> bool {
    let Some(cfg) = bot_config(c, &lane.chat) else { return false };
    if cfg.person.is_some() || cfg.is_group() {
        return false;
    }
    // The owner's task started from a room (`Store::room_send_origin`): the one prompt the turn mark is given for.
    if kind == EntryKind::User && turn_aside && lane.thread.is_none() && data["task"] == true {
        return true;
    }
    if kind == EntryKind::User
        && matches!(data["prompter"]["kind"].as_str(), Some("manager" | "schedule" | "agent" | "person"))
    {
        return true;
    }
    if kind == EntryKind::Notice
        && (!data["routineId"].is_null() || !data["coreTurn"].is_null() || data["botMessage"].is_object())
    {
        return true;
    }
    if let Some(root) = &lane.thread {
        return c
            .query_row("SELECT aside FROM entries WHERE id = ?1 AND bot_id = ?2", [root, &lane.chat], |r| {
                r.get::<_, i64>(0)
            })
            .optional()
            .ok()
            .flatten()
            .is_some_and(|a| a != 0);
    }
    if kind == EntryKind::User {
        return false;
    }
    let result = kind == EntryKind::Agent && (id.starts_with("routine-result-") || id.starts_with("schedule-result-"));
    turn_aside && !result
}
