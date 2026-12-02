//! Which topic a line of a group room belongs to (multi-agent people, member Work; architect verdict 2026-12-03).
//!
//! A room's work is the topics in it. The rules come from host facts only (never the text of a line) and run in the
//! store's own insert, so every writer gets them:
//! - a thread of a room is a topic, as in an agent's chat;
//! - on the main lane a line someone wrote (person or owner) CONTINUES the room's newest topic while it is going on
//!   (its conversation is still open, one of its cards still waits, or its last line is within the idle time) and no
//!   one has joined or left since that topic began; otherwise it starts a topic of its own. The cut at a join keeps a
//!   person who joins from landing in a topic that began before them, which they could never be listed;
//! - what an agent writes follows the room's open conversation (its opening line's topic), else the room's newest topic.
//!   The running turn's hint is not used: it is memory, gone at a restart, and a late reply of an older conversation
//!   would take a newer one's.
//!
//! A person's read never uses a title stored here: it is rebuilt from the lines they are shown (`api::member_work`).

use super::topics::{make, resolve, thread_topic_in};
use crate::chat::tasks::still_going;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};

/// The ids of topic `root` and everything merged into it.
const FAMILY: &str = "(SELECT id FROM topics WHERE id = ?1 OR merged_into = ?1)";

/// The topic of the line about to be written in the room `lane`, `None` when it belongs to none (a notice or a tool line
/// before any topic began).
pub(super) fn assign(c: &Connection, lane: &super::Lane, user_wrote: bool, now: i64) -> Result<Option<String>> {
    if let Some(thread) = lane.thread.as_deref() {
        return thread_topic(c, lane, thread, user_wrote, now);
    }
    let newest = newest_topic(c, &lane.chat)?;
    if !user_wrote {
        return Ok(open_conversation_topic(c, &lane.chat)?.or(newest.map(|(t, _)| t)));
    }
    if let Some((root, last)) = newest
        && !across_join(c, &lane.chat, &root)?
        && (still_going(last, now) || conversation_open_in(c, &lane.chat, &root)? || card_waits_in(c, &root)?)
    {
        return Ok(Some(root));
    }
    make(c, "thread", None, "Chat", None, now).map(Some)
}

fn thread_topic(
    c: &Connection,
    lane: &super::Lane,
    thread: &str,
    user_wrote: bool,
    now: i64,
) -> Result<Option<String>> {
    if let Some(t) = thread_topic_in(c, &lane.chat, thread) {
        return Ok(Some(t));
    }
    if !user_wrote {
        return Ok(None);
    }
    let topic = make(c, "thread", None, "Chat", None, now)?;
    c.execute(
        "INSERT OR IGNORE INTO thread_topics(bot, thread, topic) VALUES(?1, ?2, ?3)",
        params![lane.chat, thread, topic],
    )?;
    Ok(thread_topic_in(c, &lane.chat, thread))
}

/// The topic root of the room's newest message on its main lane, and when it was written.
fn newest_topic(c: &Connection, room: &str) -> Result<Option<(String, i64)>> {
    let row: Option<(String, i64)> = c
        .query_row(
            "SELECT topic_id, created_at FROM entries
             WHERE bot_id = ?1 AND thread_id IS NULL AND topic_id IS NOT NULL AND kind IN ('user', 'agent')
             ORDER BY seq DESC LIMIT 1",
            [room],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(row.map(|(t, at)| (resolve(c, &t), at)))
}

/// The topic of the room's open conversation: the one its opening line is in.
fn open_conversation_topic(c: &Connection, room: &str) -> Result<Option<String>> {
    let t: Option<String> = c
        .query_row(
            "SELECT e.topic_id FROM conversations cv JOIN entries e ON e.id = cv.opening
             WHERE cv.chat = ?1 AND cv.thread = '' AND cv.state = 'open' AND e.topic_id IS NOT NULL",
            [room],
            |r| r.get(0),
        )
        .optional()?;
    Ok(t.map(|t| resolve(c, &t)))
}

fn conversation_open_in(c: &Connection, chat: &str, root: &str) -> Result<bool> {
    Ok(open_conversation_topic(c, chat)?.is_some_and(|t| t == root))
}

/// Whether a card of the topic still waits (an open "waiting for" pointer).
fn card_waits_in(c: &Connection, root: &str) -> Result<bool> {
    Ok(c.query_row(
        &format!(
            "SELECT 1 FROM entries WHERE topic_id IN {FAMILY} AND kind = 'notice'
               AND json_extract(data, '$.notice') = 'roomCardWaiting' AND json_extract(data, '$.state') = 'waiting'
             LIMIT 1"
        ),
        [root],
        |_| Ok(()),
    )
    .optional()?
    .is_some())
}

/// Whether someone joined or left the room after the topic's first line (an unstamped line counts as gen 0).
fn across_join(c: &Connection, chat: &str, root: &str) -> Result<bool> {
    let began: i64 = c
        .query_row(
            &format!("SELECT COALESCE(origin_gen, 0) FROM entries WHERE topic_id IN {FAMILY} ORDER BY seq LIMIT 1"),
            [root],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(0);
    let gen_now: i64 = c.query_row(
        "SELECT COALESCE(MAX(MAX(joined_gen), MAX(COALESCE(left_gen, 0))), 0) FROM room_people WHERE room = ?1",
        [chat],
        |r| r.get(0),
    )?;
    Ok(gen_now > began)
}
