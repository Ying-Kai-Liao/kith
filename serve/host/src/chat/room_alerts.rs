//! Who gets a phone push for a line in a group with people. The unread counts are the store's (`Store::unread`,
//! `Store::room_unread`); this is only the push, and it never delays the post or the turn that calls it.
//!
//! - A person's or the owner's post ([`posted`]) reaches every other person seated and the owner, never its writer. In a
//!   thread it reaches the owner only: invited people's apps show no thread summary.
//! - An agent's reply ([`replied`]) reaches whoever asked for it, and the owner as for any finished turn. The others get
//!   the unread count alone, and a routine, which nobody asked for, pushes no person.
//!
//! A message waits [`WAIT`] per room and recipient, then everything is asked again: the stay ([`live_seat`], so nobody
//! paused, removed, set aside or gone is told), what they are shown ([`seen_by`]), their mute and what they have read
//! (`markRead` from a chat on screen is how the host learns it was seen). One push then says the newest line. A restart
//! inside the wait loses the push and keeps the unread. A mute is for these messages only: a question that waits for the
//! person is pushed by the card that asks it (`push::notify`), which reads no mute.

use super::names::{self, View};
use super::room_people::live_seat;
use super::room_post::seen_by;
use crate::LockExt;
use crate::hub::Hub;
use crate::remote::push::{self, AlertKind};
use crate::store::{BotConfig, Entry};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(3);

/// The room, and the person told: an id of theirs, `None` for the owner.
type Key = (String, Option<String>);

/// A line waiting to be told.
struct Line {
    entry: String,
    /// The answer to the recipient's own question: in a thread it is told whatever their marker says, which is the main
    /// chat's alone.
    asked: bool,
}

static PENDING: LazyLock<Mutex<HashMap<Key, Vec<Line>>>> = LazyLock::new(Mutex::default);

/// A new post by a person or the owner, already written. Call it once per line: a repeat of a nonce writes none.
pub fn posted(hub: &Arc<Hub>, entry: &Entry) {
    let room = &entry.bot_id;
    let people = hub.store.room_open_people(room);
    // Nobody but the owner is in it, or a bot guest wrote (not counted as unread either).
    if people.is_empty() || !entry.data["sender"]["botId"].is_null() {
        return;
    }
    let by_person = !entry.data["sender"]["person"].is_null();
    if by_person {
        queue(hub, (room.clone(), None), Line { entry: entry.id.clone(), asked: false });
    }
    if entry.thread_id.is_none() {
        // The writer's own batch comes up empty: what they wrote is matched on every id of theirs when it is sent.
        for person in people {
            queue(hub, (room.clone(), Some(person)), Line { entry: entry.id.clone(), asked: false });
        }
    }
}

/// A turn of the room ended with `entry` as its newest reply, by the member `from` (`(id, name)`), for the conversation
/// `asker` opened (a person's id, or `owner`).
pub fn replied(hub: &Arc<Hub>, group: &BotConfig, (from, name): (&str, &str), text: &str, entry: &str, asker: &str) {
    push::notify(hub, group, Some(from), &format!("{name} in {}", group.name), text, AlertKind::Done);
    if asker == super::room_author::OWNER {
        return;
    }
    let (hub, room, entry, asker) = (hub.clone(), group.id.clone(), entry.to_owned(), asker.to_owned());
    tokio::spawn(async move {
        // Under the id their stay is under, so an answer and the posts around it make one push.
        let Ok(held) = crate::remote::core_revokes::held(&asker).await else { return };
        let Some((under, _)) = hub.store.room_open_stay(&room, &held.ids) else { return };
        queue(&hub, (room, Some(under)), Line { entry, asked: true });
    });
}

fn queue(hub: &Arc<Hub>, key: Key, line: Line) {
    let mut pending = PENDING.locked();
    let lines = pending.entry(key.clone()).or_default();
    lines.push(line);
    // The first line starts the wait; those after it join the same push.
    if lines.len() == 1 {
        let hub = hub.clone();
        tokio::spawn(async move {
            tokio::time::sleep(WAIT).await;
            let lines = PENDING.locked().remove(&key).unwrap_or_default();
            flush(&hub, &key, lines).await;
        });
    }
}

async fn flush(hub: &Hub, (room, person): &Key, lines: Vec<Line>) {
    let Some(row) = hub.store.bot(room).ok().flatten().filter(|r| !r.deleted && r.config.is_group()) else { return };
    let group = row.config;
    let seat = match person {
        // The group's `notify` and `hidden` are the owner's own settings: they silence nobody else.
        None if group.notify == Some(false) || group.hidden => return,
        None => None,
        Some(person) => match live_seat(&hub.store, person, room).await {
            Some(seat) if !hub.store.room_muted(room, &seat.ids) => Some(seat),
            _ => return,
        },
    };
    let kept: Vec<Entry> = lines
        .iter()
        .filter_map(|line| {
            let e = hub.store.entry(&line.entry)?;
            if matches!(e.data["status"].as_str(), Some("unsent" | "cancelled")) {
                return None;
            }
            let unread = match &seat {
                None => {
                    let read = e.thread_id.as_ref().and_then(|t| hub.store.kv_get(&format!("read.{t}")));
                    e.rev > read.and_then(|v| v.parse().ok()).unwrap_or(row.read_rev)
                }
                Some(seat) => {
                    let mine = e.data["sender"]["person"].as_str().is_some_and(|p| seat.ids.iter().any(|i| i == p));
                    !mine
                        && seen_by(seat.joined, &e.kind, hub.store.origin_gen(&e.id))
                        && ((line.asked && e.thread_id.is_some())
                            || e.seq > hub.store.room_read_through(room, &seat.under))
                }
            };
            unread.then_some(e)
        })
        .collect();
    let Some(newest) = kept.iter().max_by_key(|e| e.seq) else { return };
    let view = if seat.is_some() { View::Room } else { View::Owner };
    let author = author(hub, &group, newest, view).await;
    let written = newest.data["text"].as_str().unwrap_or_default();
    let text = if written.is_empty() { sent_words(&newest.data) } else { written.to_owned() };
    // A member bot's id when an agent spoke, never a person's.
    let from = newest.data["author"].as_str().filter(|_| newest.kind == "agent");
    let title = format!("{author} in {}", group.name);
    // The stay once more, under the lock a removal takes, so none falls between the check and the send.
    let _members = super::group::membership_lock();
    if let Some(seat) = &seat
        && hub.store.room_open_seat(room, &seat.under) != Some(seat.joined)
    {
        return;
    }
    push::message(hub, &group, from, &title, &text, &newest.id, seat.as_ref().map(|s| s.ids.as_slice()));
}

/// The banner of a message with no words: what was sent with it.
fn sent_words(data: &serde_json::Value) -> String {
    let files: Vec<&serde_json::Value> =
        ["attachments", "files"].iter().filter_map(|k| data[*k].as_array()).flatten().collect();
    // A person's upload carries no media type, so the name says what it is.
    let photo = |f: &serde_json::Value| {
        let name = f["name"].as_str().unwrap_or_default().to_ascii_lowercase();
        [".jpg", ".jpeg", ".png", ".gif", ".webp", ".heic", ".heif"].iter().any(|end| name.ends_with(end))
    };
    match files.len() {
        1 if photo(files[0]) => "Sent a photo".to_owned(),
        1 => "Sent a file".to_owned(),
        n if files.iter().all(|f| photo(f)) => format!("Sent {n} photos"),
        n => format!("Sent {n} files"),
    }
}

/// What the writer of `e` is called in `view`.
async fn author(hub: &Hub, group: &BotConfig, e: &Entry, view: View) -> String {
    if let Some(bot) = e.data["author"].as_str().filter(|_| e.kind == "agent") {
        return hub.bot_name(bot);
    }
    if !e.data["sender"]["botId"].is_null() {
        return e.data["sender"]["name"].as_str().unwrap_or(&group.name).to_owned();
    }
    if let Some(person) = e.data["sender"]["person"].as_str() {
        return names::name_of(&hub.store, person, view);
    }
    for agent in group.members.iter().filter_map(|m| hub.store.bot(m).ok().flatten()).filter_map(|b| b.config.hq_agent)
    {
        if let Some(name) = hub.owner_name(&agent).await {
            return name;
        }
    }
    "The owner".to_owned()
}

#[cfg(test)]
mod tests {
    use super::sent_words;
    use serde_json::json;

    #[test]
    fn a_message_with_no_words_says_what_was_sent() {
        let words = |names: &[&str]| {
            sent_words(&json!({"attachments": names.iter().map(|n| json!({"name": n})).collect::<Vec<_>>()}))
        };
        assert_eq!(words(&["a.HEIC"]), "Sent a photo");
        assert_eq!(words(&["a.jpg", "b.png", "c.jpeg"]), "Sent 3 photos");
        assert_eq!(words(&["menu.pdf"]), "Sent a file");
        assert_eq!(words(&["menu.pdf", "b.png"]), "Sent 2 files");
    }
}
