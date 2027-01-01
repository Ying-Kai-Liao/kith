//! What a person in a group room sees and does there (rooms with people, design 2026-11-12, rules 1, 2 and 4).
//!
//! One rule decides what they are shown, in every path (history, thread, search, live events, catch-up):
//! **they see an entry only if** their stay is open, they pass the live check ([`room_people::live_seat`] and
//! [`seat_now`] ask the authority now), and the entry's `origin_gen` is at least their stay's `joined_gen`
//! ([`sees`]). An entry never stamped (`NULL`) is hidden from every person: only a writer that names a gen makes an
//! entry visible to one, so a writer that forgot is a missing line, not a leak. The test is made at the moment of
//! the read, never remembered, so a leave, a removal or a revoke cuts the next read at once and a re-add shows only
//! what came after it.
//!
//! A person is shown messages only (the user's and the agents'), with a short list of fields, never a tool call, a
//! thought, a card or a notice, bar two: the "waiting for the owner" pointer of a card (`room_pointer`), and who
//! joined or left ([`sees_membership`], a rule of its own). The owner sees everything, and each message a current person can't see carries
//! `hiddenFrom` on the copy that is sent (never stored).
//!
//! Files: a person uploads into the room (`may_upload`; the chunks are written under their quota and marked as theirs),
//! attaches their own uploads to a post (`send`), and opens a file (`read_upload`) only when it is one of theirs or is
//! attached to a message they are shown right now, by the same rule as the message. A message's attachments are shown
//! as `{id, name, size}`, never a path.
//!
//! An agent's files (`send_file`) are the `files` of its own message, kept in the room's folder. A person opens one
//! (`read_file`) only when that message is shown to them right now and lists it; they are shown `{id, name, size, sha256}`.
//!
//! Posting is one step with the check (`Hub::commit_room_post`). A new post opens a conversation (`group::start`), which
//! runs the room-person turns of the agents it @-mentions (`room_turn`).

use super::names::{self, Stored, View};
use super::room_access;
use super::room_people::{self, Seat, live_seat, live_seat_held};
use super::room_pointer;
use super::uploads;
use crate::api::authority::Authority;
use crate::api::devices::NotAllowed;
use crate::hub::Hub;
use crate::store::{Entry, Lane, Store};
use anyhow::{Result, bail};
use serde_json::{Map, Value, json};
use std::sync::Arc;

/// The kinds of entry a person is ever shown.
pub const SEEN_KINDS: [&str; 2] = ["user", "agent"];

/// The fields of a message's `data` a person is shown, and its `attachments` cut to id, name and size
/// ([`shown_attachments`]). Everything else (thread summaries, handoff and card state, who the owner marked it hidden
/// from) stays on the computer.
const SEEN_DATA: [&str; 7] = ["text", "author", "final", "reactions", "sender", "clientNonce", "status"];

/// The longest message a person may post, in bytes.
const MAX_POST: usize = 16 * 1024;

/// The most files one post may carry.
const MAX_FILES: usize = 20;

fn not_in_room() -> anyhow::Error {
    NotAllowed("You aren't in that room.".to_owned()).into()
}

/// Whether `id` is a live group room.
pub fn is_room(store: &Store, id: &str) -> bool {
    store.bot(id).ok().flatten().is_some_and(|r| !r.deleted && r.config.is_group())
}

/// Whether a person whose stay opened at `seat` is shown an entry stamped `origin`. `NULL` is never shown.
pub fn sees(seat: i64, origin: Option<i64>) -> bool {
    origin.is_some_and(|g| seat <= g)
}

/// Whether a person whose stay opened at `seat` is shown an entry of `kind` stamped `origin`: the one rule a person's
/// read and a room turn's input (`room_turn::RoomBasis::may_read`) share, so a turn reads exactly what the people read.
pub fn seen_by(seat: i64, kind: &str, origin: Option<i64>) -> bool {
    SEEN_KINDS.contains(&kind) && sees(seat, origin)
}

/// The notices of a room's joins and leaves.
const MEMBERSHIP: [&str; 2] = ["personJoined", "personLeft"];

/// The rows of a room's `entries` that are join and leave lines ([`sees_membership`] in SQL).
pub const MEMBERSHIP_SQL: &str =
    "(kind = 'notice' AND json_extract(entries.data, '$.notice') IN ('personJoined', 'personLeft'))";

fn is_membership(kind: &str, data: &Value) -> bool {
    kind == "notice" && data["notice"].as_str().is_some_and(|n| MEMBERSHIP.contains(&n))
}

/// Whether a person whose stay opened at `seat` is shown a join or leave line at `seq`: those of the main chat after
/// their own latest join. Apart from [`seen_by`], which also decides what a room's agents read. These lines carry no
/// gen; a gen is the `seq` of such a line, so the two are compared directly.
pub fn sees_membership(seat: i64, seq: i64, thread: Option<&str>) -> bool {
    thread.is_none() && seq > seat
}

/// A join or leave line as a person is shown it: made anew, so neither the stored text nor the id leaves the computer.
fn shown_membership(store: &Store, data: &Value) -> Value {
    let ids = [data["person"]["id"].as_str().unwrap_or_default().to_owned()];
    let stored = Stored::on(data, data["person"]["name"].as_str().unwrap_or_default());
    let name = names::shown_name(store, &ids, stored, View::Room);
    let text = names::membership_line(data["notice"] == MEMBERSHIP[0], &name);
    // `id` holds their key, as a message's `sender.person` does.
    let mut person = json!({"id": store.person_key(&ids), "name": name});
    if let Some(sky) = super::sky::of(store, &ids) {
        person["sky"] = sky.into();
    }
    json!({"notice": data["notice"], "person": person, "text": text})
}

/// [`live_seat`] for the places that can't wait on the authority (a live event): `access` is the authority the stream
/// chose, so it answers the same question as [`crate::api::roles::may_use`]. `ids` are the person's ids, read once when
/// the stream began (a later rename only adds ids, so a stay under one it does not know is a miss: nothing is shown).
/// The open stay's `joined_gen`, or `None`.
pub fn seat_now(access: &dyn Authority, store: &Store, person: &str, ids: &[String], room: &str) -> Option<i64> {
    // A revoke leaves the host's people mirror as it stands (its rows wait for the undo), so a person set aside under any
    // of their ids is a no here whatever the mirror says; on the core, `granted` already says no.
    if store.is_suspended(person) || ids.iter().any(|id| store.is_suspended(id)) {
        return None;
    }
    let (_, seat) = store.room_open_stay(room, ids)?;
    let agents = room_people::room_agents(store, room).ok()?;
    // An allow counts as the last live check found it in the core, for an agent in the room now.
    let any = agents.iter().any(|agent| access.granted(person, agent)) || room_access::allowed_now(ids, room, &agents);
    room_people::seated(store, ids, any).then_some(seat)
}

/// The files of a message as a person is shown them: id, name and size of each, nothing else (no path, whatever an old
/// entry stored).
fn shown_attachments(files: &Value) -> Value {
    let kept: Vec<Value> = files
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| a["id"].is_string())
        .map(|a| json!({"id": a["id"], "name": a["name"], "size": a["size"]}))
        .collect();
    Value::Array(kept)
}

/// The files of an agent's message as a person is shown them: what the apps need to open one, never a path.
fn shown_files(files: &Value) -> Value {
    let kept: Vec<Value> = files
        .as_array()
        .into_iter()
        .flatten()
        .filter(|f| f["id"].is_string())
        .map(|f| json!({"id": f["id"], "name": f["name"], "size": f["size"], "sha256": f["sha256"]}))
        .collect();
    Value::Array(kept)
}

/// An entry's `data` cut to what a person is shown.
fn shown_data(store: &Store, kind: &str, data: &Value, viewer: &str) -> Value {
    let mut out = Map::new();
    for key in SEEN_DATA {
        // A message id the sender chose is the sender's alone to see.
        if key == "clientNonce" && data["sender"]["person"] != viewer {
            continue;
        }
        if let Some(v) = data.get(key) {
            out.insert(key.to_owned(), v.clone());
        }
    }
    // Who wrote it: the person's key in place of their id, and their name as the room has it now.
    if data["sender"]["botId"].is_null()
        && let Some(person) = data["sender"]["person"].as_str()
    {
        let ids = [person.to_owned()];
        let stored = Stored::on(data, data["sender"]["name"].as_str().unwrap_or_default());
        let name = names::shown_name(store, &ids, stored, View::Room);
        out.insert("sender".to_owned(), json!({"person": store.person_key(&ids), "name": name}));
    }
    // A bot's line says whose it is: their key too.
    if let Some(owner) = data["sender"]["owner"].as_str()
        && let Some(sender) = out.get_mut("sender")
    {
        sender["owner"] = store.person_key(&[owner.to_owned()]).into();
    }
    if let Some(files) =
        data.get("attachments").map(shown_attachments).filter(|f| f.as_array().is_some_and(|a| !a.is_empty()))
    {
        out.insert("attachments".to_owned(), files);
    }
    // A person's picture too: whoever has left the room is no longer in its members.
    if data["sender"]["botId"].is_null()
        && let Some(person) = data["sender"]["person"].as_str()
        && let Some(sender) = out.get_mut("sender")
        && let Some(sky) = super::sky::of(store, &[person.to_owned()])
    {
        sender["sky"] = sky.into();
    }
    if kind == "agent"
        && data["final"] == true
        && let Some(files) = data.get("files").map(shown_files).filter(|f| f.as_array().is_some_and(|a| !a.is_empty()))
    {
        out.insert("files".to_owned(), files);
    }
    Value::Object(out)
}

/// A pointer as `viewer` is shown it. [`room_pointer::person_copy`] compares ids with the viewer, so the person it
/// waits on is swapped for their key only after it.
fn shown_pointer(store: &Store, data: &Value, viewer: &str) -> Value {
    let mut out = room_pointer::person_copy(data, viewer);
    if let Some(on) = out["waitingOn"].as_str().filter(|on| *on != "owner") {
        out["waitingOn"] = store.person_key(&[on.to_owned()]).into();
    }
    if out["proposer"].is_string()
        && let Some(person) = names::proposer(store, data)
    {
        let stored = out["proposer"].as_str().unwrap_or_default();
        out["proposer"] = names::shown_name(store, &[person], Stored::on(data, stored), View::Room).into();
    }
    out
}

/// The entry `e` (as JSON) as a person is shown it, or `None` when they are not shown it at all: not a message, or
/// not from a gen they were in the room for (join and leave lines: [`sees_membership`]).
pub fn shown_entry(store: &Store, viewer: &str, seat: i64, e: &Value) -> Option<Value> {
    let kind = e["kind"].as_str()?;
    let origin = store.origin_gen(e["id"].as_str()?);
    // The "waiting for the owner" pointer is the one notice a person is shown (any state, so the app hears it close).
    let pointer = room_pointer::is_pointer(kind, &e["data"]) && sees(seat, origin);
    let membership = is_membership(kind, &e["data"])
        && e["seq"].as_i64().is_some_and(|seq| sees_membership(seat, seq, e["threadId"].as_str()));
    if !pointer && !membership && !seen_by(seat, kind, origin) {
        return None;
    }
    let mut out = e.clone();
    // The owner's work items are not shown to a person in the room.
    if let Some(o) = out.as_object_mut() {
        o.remove("topicId");
    }
    out["data"] = if membership {
        shown_membership(store, &e["data"])
    } else if pointer {
        shown_pointer(store, &e["data"], viewer)
    } else {
        shown_data(store, kind, &e["data"], viewer)
    };
    Some(out)
}

fn shown_entries(store: &Store, viewer: &str, entries: &[Entry]) -> Vec<Value> {
    entries
        .iter()
        .map(|e| {
            let mut v = serde_json::to_value(e).unwrap_or(Value::Null);
            if let Some(o) = v.as_object_mut() {
                o.remove("topicId");
            }
            v["data"] = if is_membership(&e.kind, &e.data) {
                shown_membership(store, &e.data)
            } else if room_pointer::is_pointer(&e.kind, &e.data) {
                shown_pointer(store, &e.data, viewer)
            } else {
                shown_data(store, &e.kind, &e.data, viewer)
            };
            v
        })
        .collect()
}

/// The people in `room` with an open stay who are not shown the message `id` of `kind` (older than their stay, or never
/// stamped), for the owner's copy of it. Empty for anything a person is never shown anyway (tool lines, cards):
/// marking those would only be noise.
pub fn hidden_from(store: &Store, room: &str, kind: &str, origin: Option<i64>) -> Vec<String> {
    if !SEEN_KINDS.contains(&kind) {
        return vec![];
    }
    store
        .room_open_people(room)
        .into_iter()
        .filter(|p| store.room_open_seat(room, p).is_some_and(|seat| !sees(seat, origin)))
        .collect()
}

/// The owner's copy of a page of a room's entries: each message some current person is not shown says so.
pub fn mark_hidden(store: &Store, room: &str, entries: &mut [Entry]) {
    if store.room_open_people(room).is_empty() {
        return;
    }
    let ids: Vec<&str> = entries.iter().map(|e| e.id.as_str()).collect();
    let gens = store.origin_gens(&ids);
    for e in entries {
        let hidden = hidden_from(store, room, &e.kind, gens.get(&e.id).copied());
        if !hidden.is_empty() {
            e.data["hiddenFrom"] = json!(hidden);
        }
    }
}

/// The owner's copy of one entry event (an entry as JSON), marked the same way.
pub fn mark_hidden_event(store: &Store, room: &str, e: &mut Value) {
    let (Some(id), Some(kind)) = (e["id"].as_str(), e["kind"].as_str()) else { return };
    let hidden = hidden_from(store, room, kind, store.origin_gen(id));
    if !hidden.is_empty() {
        e["data"]["hiddenFrom"] = json!(hidden);
    }
}

/// The seat for a read or a write of `person` in `room`, asked of the authority now.
async fn seat_of(hub: &Hub, person: &str, room: &str) -> Result<Seat> {
    live_seat(&hub.store, person, room).await.ok_or_else(not_in_room)
}

/// A page of the room's main chat as `person` is shown it, newest page first by `beforeSeq`.
pub async fn history(hub: &Hub, person: &str, b: &Value) -> Result<Value> {
    let room = b["botId"].as_str().unwrap_or_default();
    let seat = seat_of(hub, person, room).await?;
    let before = b["beforeSeq"].as_i64().unwrap_or(i64::MAX);
    let limit = b["limit"].as_i64().unwrap_or(100).clamp(1, 500);
    let entries = hub.store.history_seen(room, before, limit, seat.joined)?;
    Ok(json!({"entries": shown_entries(&hub.store, person, &entries)}))
}

/// A thread of the room as `person` is shown it.
pub async fn thread(hub: &Hub, person: &str, b: &Value) -> Result<Value> {
    let room = b["botId"].as_str().unwrap_or_default();
    let seat = seat_of(hub, person, room).await?;
    let entries = hub.store.thread_seen(room, b["rootId"].as_str().unwrap_or_default(), 500, seat.joined)?;
    Ok(json!({"entries": shown_entries(&hub.store, person, &entries)}))
}

/// `person` says something in the room: checked live, then written in one step with that check ([`Hub::commit_room_post`]).
/// Text and files of their own (`attachments`: ids of finished uploads they made in this room), a reply in a thread
/// (`threadId`: the root must be a message they are shown), and `pasted` (the pieces of the text that were pasted, kept
/// so memory never takes them as their own words). `newTask` is accepted and means nothing: a room never has tasks (the
/// owner's own send ignores it there too), so it is no way to run more than a plain post does, whatever their level.
/// Projects, folders and calls are not part of this slice. The message asks the agents it @-mentions to answer.
pub async fn send(hub: &Arc<Hub>, person: &str, b: &Value) -> Result<Value> {
    let room = b["botId"].as_str().unwrap_or_default();
    let text = b["text"].as_str().unwrap_or_default().trim();
    let files: Vec<&str> = b["attachments"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if text.is_empty() && files.is_empty() {
        bail!("empty message");
    }
    if files.len() > MAX_FILES {
        bail!("You can send up to {MAX_FILES} files at once.");
    }
    if text.len() > MAX_POST {
        bail!("That message is too long.");
    }
    let nonce = b["clientNonce"].as_str().unwrap_or_default();
    if nonce.len() > 64 {
        bail!("That message id is too long.");
    }
    let present = |k: &str| match &b[k] {
        Value::Null | Value::Bool(false) => false,
        Value::String(s) => !s.trim().is_empty(),
        Value::Array(a) => !a.is_empty(),
        _ => true,
    };
    if ["project", "folder", "clear", "via"].iter().any(|k| present(k)) {
        bail!("In a room you can send text and files only for now.");
    }
    let seat = seat_of(hub, person, room).await?;
    // The stay this message was written in (what `myRooms` said): a post a device queued in an earlier stay never lands
    // in a later one (R4), however the stays came about.
    if b["stay"].as_i64() != Some(seat.joined) {
        return Err(NotAllowed("You're not in that room as you were: open it again.".to_owned()).into());
    }
    // A reply goes under a message of the main chat they are shown now (the rule of [`seen_by`]), never under one
    // hidden from them or one of another room.
    let lane = match b["threadId"].as_str().filter(|t| !t.is_empty()) {
        None => Lane::main(room),
        Some(thread_root) => {
            let shown = hub.store.entry(thread_root).filter(|e| {
                e.bot_id == room && e.thread_id.is_none() && seen_by(seat.joined, &e.kind, hub.store.origin_gen(&e.id))
            });
            if shown.is_none() {
                return Err(NotAllowed("That message isn't in this room for you.".to_owned()).into());
            }
            Lane::in_thread(room, thread_root)
        }
    };
    // Their own finished uploads in this room, read off the disk here, never taken from the body.
    let attachments = own_uploads(hub, person, room, &files)?;
    // Written into the room, so never the owner's own name for them.
    let name = names::name_of(&hub.store, person, View::Room);
    let mut data = json!({
        "text": text, "clientNonce": nonce, "status": "sent", "sender": {"person": person, "name": name},
        "attachments": attachments,
        "prompter": crate::prompter::value(crate::prompter::Kind::Person, Some(person)),
    });
    let pasted: Vec<&str> = b["pasted"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|p| !p.is_empty() && text.contains(p))
        .collect();
    if !pasted.is_empty() {
        data["pasted"] = json!(pasted);
    }
    let (entry, new) = hub.commit_room_post_new(room, person, &seat, nonce, &lane, &data)?;
    // The post asks the agents it @-mentions to answer (rule 6), at the default budget whatever the post says: what a person
    // may spend is the owner's to give (their cap), not theirs to raise. A repeat of its nonce asks nothing more.
    if new {
        // The owner's badge: a person's post is otherwise only an `entry` event, which leaves their row as it was.
        hub.emit_bot(room);
        if let Some(root) = &lane.thread {
            hub.refresh_thread_summary(room, root);
        }
        super::room_alerts::posted(hub, &entry);
        super::group::start(hub, &lane, super::group::budget_of(None), person, &entry.id)?;
    }
    Ok(json!({"entry": shown_entries(&hub.store, person, &[entry]).remove(0)}))
}

/// Whether `entry` is a message `seat`'s person wrote (under any id of theirs). An entry with no sender (the owner's, an
/// agent's, or one written before senders were kept) is nobody's here.
fn written_by(seat: &Seat, entry: &Entry) -> bool {
    entry.kind == "user"
        && entry.data["sender"]["person"].as_str().is_some_and(|who| seat.ids.iter().any(|id| id == who))
}

/// `person` stops their own turn: only the conversations a message of theirs opened (`group::stop_own`), never the
/// owner's or another person's. Nothing running of theirs is a no-op, so a second stop, or one that arrives after the
/// turn ended, is not an error.
pub async fn stop(hub: &Hub, person: &str, b: &Value) -> Result<Value> {
    let room = b["botId"].as_str().unwrap_or_default();
    let seat = seat_of(hub, person, room).await?;
    // The stay is checked again under the membership lock the stop is made under, as a post's and a read marker's are.
    let _members = super::group::membership_lock();
    if hub.store.room_open_seat(room, &seat.under) != Some(seat.joined) {
        return Err(not_in_room());
    }
    super::group::stop_own(hub, room, &seat.ids);
    Ok(json!({}))
}

/// `person` takes back a message of their own. One that still waits for its turn, or is already taken back, goes on the
/// owner's terms (`api::bots::take_back`). A sent one (a room post is written "sent" at once) is unsent within
/// `ROOM_UNSEND_WINDOW_SECS` of being written (`api::bots::unsend_sent`: a tombstone for everyone); after that it is
/// refused. The stay is checked again under the membership lock the write is made under, as a post's and a read marker's
/// are. Another's message, one with no sender and one from before their stay are refused in the same words.
pub async fn unsend(hub: &Arc<Hub>, person: &str, b: &Value) -> Result<Value> {
    let room = b["botId"].as_str().unwrap_or_default();
    let seat = seat_of(hub, person, room).await?;
    let id = b["entryId"].as_str().unwrap_or_default();
    let mine = |e: &Entry| e.bot_id == room && written_by(&seat, e) && sees(seat.joined, hub.store.origin_gen(&e.id));
    let Some(entry) = hub.store.entry(id).filter(mine) else {
        return Err(NotAllowed("That isn't your message.".to_owned()).into());
    };
    let written = matches!(entry.data["status"].as_str(), Some("sent" | "unsent"));
    let unsent = if written {
        let _members = super::group::membership_lock();
        if hub.store.room_open_seat(room, &seat.under) != Some(seat.joined) {
            return Err(not_in_room());
        }
        crate::api::bots::unsend_sent(hub, &entry)?
    } else {
        crate::api::bots::take_back(hub, &entry).await?
    };
    Ok(json!({"entry": shown_entries(&hub.store, person, &[unsent]).remove(0)}))
}

/// `person` has read the room: their own marker moves to the newest line they are shown, and the owner's read state (the
/// bot row's) is never touched. Whatever scope they name (`threadId`, `all`) is the one marker: a room keeps one per person.
pub async fn mark_read(hub: &Hub, person: &str, b: &Value) -> Result<Value> {
    let room = b["botId"].as_str().unwrap_or_default();
    let seat = seat_of(hub, person, room).await?;
    let _members = super::group::membership_lock();
    if hub.store.room_open_seat(room, &seat.under) != Some(seat.joined) {
        return Err(not_in_room());
    }
    hub.store.mark_room_read(room, &seat.under, seat.joined)?;
    Ok(json!({}))
}

/// `person` mutes (`on`) or unmutes `room` for themselves alone: no push, unread still counts. Like [`leave`] it needs
/// only an open stay, and it writes nothing anyone else reads.
pub async fn mute(hub: &Hub, person: &str, room: &str, on: bool) -> Result<()> {
    let held = crate::remote::core_revokes::held(person)
        .await
        .map_err(|e| e.context("This computer couldn't check who you are; try again."))?;
    // Under the membership lock, so a removal can't fall between the check and the write and leave a mute behind.
    let _members = super::group::membership_lock();
    let (under, _) = hub.store.room_open_stay(room, &held.ids).ok_or_else(not_in_room)?;
    hub.store.set_room_muted(room, &under, &held.ids, on)
}

/// The upload folder of `room`.
fn room_root(hub: &Hub, room: &str) -> Result<std::path::PathBuf> {
    let row = hub.store.bot(room)?.filter(|r| !r.deleted).ok_or_else(not_in_room)?;
    Ok(uploads::root(&row.config))
}

/// The `{id, name, size}` of each upload in `ids`, when every one is a finished upload `person` began in `room` (marked as
/// theirs when it began; an unmarked one is the owner's and another person's is theirs).
fn own_uploads(hub: &Hub, person: &str, room: &str, ids: &[&str]) -> Result<Vec<Value>> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    let folder = room_root(hub, room)?;
    let mut out: Vec<Value> = vec![];
    for id in ids {
        let own = uploads::uploaded_by(&folder, id).is_some_and(|by| by == person);
        let Some((_, meta)) = uploads::resolve(&folder, id).ok().filter(|_| own) else {
            return Err(NotAllowed("You can only send files you uploaded here.".to_owned()).into());
        };
        // The same file named twice is one attachment.
        let same =
            |m: &Value| m["id"].as_str().zip(meta["id"].as_str()).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
        if !out.iter().any(same) {
            out.push(meta);
        }
    }
    Ok(out)
}

/// `person` may add a file chunk to `room` (an open stay and every check of [`seat_of`], asked now). The chunk itself is
/// written by the `upload` handler, marked as theirs and counted against their quota.
pub async fn may_upload(hub: &Hub, person: &str, b: &Value) -> Result<()> {
    seat_of(hub, person, b["botId"].as_str().unwrap_or_default()).await.map(|_| ())
}

/// A chunk of a file in `room` for `person`: one of their own uploads there, or one attached to a message they are shown now
/// (the rule of [`sees`], so what came before their stay or is hidden from them stays closed). Anything else is refused in
/// the same words, whether the file exists or not.
pub async fn read_upload(hub: &Hub, person: &str, b: &Value) -> Result<Value> {
    use base64::Engine as _;
    let room = b["botId"].as_str().unwrap_or_default();
    let seat = seat_of(hub, person, room).await?;
    let id = b["uploadId"].as_str().unwrap_or_default();
    let folder = room_root(hub, room)?;
    let allowed = uploads::uploaded_by(&folder, id).is_some_and(|by| by == person)
        || hub.store.seen_attachment(room, id, seat.joined);
    if !allowed {
        return Err(NotAllowed("You can't open that file.".to_owned()).into());
    }
    let (id, offset) = (id.to_owned(), b["offset"].as_u64().unwrap_or(0));
    let (data, size) = tokio::task::spawn_blocking(move || uploads::read(&folder, &id, offset, 384 * 1024)).await??;
    Ok(json!({"data": base64::engine::general_purpose::STANDARD.encode(data), "size": size}))
}

/// A chunk of a file an agent sent in a room, for `person`: listed by a message of its own that they are shown now
/// ([`seen_by`]). A page post's files are not listed, so they stay the owner's. Every refusal is in the words of a message
/// that isn't there.
pub async fn read_file(hub: &Hub, person: &str, b: &Value) -> Result<Value> {
    let refused = || anyhow::Error::from(NotAllowed(crate::api::roles::NOT_YOUR_CHAT.to_owned()));
    let entry = hub.store.entry(b["entryId"].as_str().unwrap_or_default()).ok_or_else(refused)?;
    let seat = live_seat(&hub.store, person, &entry.bot_id).await.ok_or_else(refused)?;
    let shown = entry.kind == "agent"
        && entry.data["final"] == true
        && seen_by(seat.joined, &entry.kind, hub.store.origin_gen(&entry.id));
    let meta = entry.data["files"].as_array().and_then(|files| files.iter().find(|f| f["id"] == b["fileId"]));
    let Some(meta) = meta.filter(|_| shown && is_room(&hub.store, &entry.bot_id)) else { return Err(refused()) };
    crate::api::files::chunk(&entry.bot_id, meta.clone(), b).await
}

/// `person` reacts to a message they are shown. The check and the reaction are one step under the membership lock,
/// so a removal can't fall between them.
pub async fn react(hub: &Hub, person: &str, b: &Value) -> Result<Value> {
    let id = b["entryId"].as_str().unwrap_or_default();
    let entry = hub.store.entry(id).ok_or_else(not_in_room)?;
    let seat = seat_of(hub, person, &entry.bot_id).await?;
    let _members = super::group::membership_lock();
    let shown = hub.store.room_open_seat(&entry.bot_id, &seat.under) == Some(seat.joined)
        && !seat.ids.iter().any(|id| hub.store.is_suspended(id))
        && SEEN_KINDS.contains(&entry.kind.as_str())
        && sees(seat.joined, hub.store.origin_gen(id));
    if !shown {
        return Err(not_in_room());
    }
    let e = hub.react_as(id, b["emoji"].as_str().unwrap_or_default(), Some((&seat.under, &seat.ids, seat.joined)))?;
    Ok(json!({"entry": shown_entries(&hub.store, person, &[e]).remove(0)}))
}

/// The rooms `person` is in right now (an open stay and at least one agent still granted), for `myRooms`. Agents come as names
/// and as `agentList` `{id, name}`; `ownerName` is the owner's display name, left out when kith-auth has none.
pub async fn my_rooms(hub: &Hub, person: &str) -> Vec<Value> {
    let mut out = vec![];
    // Their ids, read once for every room; none when they can't be read (no room is shown on a guess).
    let Ok(held) = crate::remote::core_revokes::held(person).await else { return out };
    let mut owner: Option<Option<String>> = None;
    for row in hub.store.bots().unwrap_or_default() {
        if row.deleted || !row.config.is_group() {
            continue;
        }
        let Some(seat) = live_seat_held(&hub.store, person, &held, &row.config.id).await else { continue };
        let bots: Vec<_> =
            row.config.members.iter().filter_map(|m| hub.store.bot(m).ok().flatten().filter(|b| !b.deleted)).collect();
        let agents: Vec<&str> = bots.iter().map(|b| b.config.name.as_str()).collect();
        // A reply's author is the bot id: only id and name of each agent leave here, nothing else of the bot.
        // `addedBy: "you"` marks the ones she added herself (hers to take back), never who else added one.
        let agent_list: Vec<Value> = bots
            .iter()
            .map(|b| {
                let mut a = json!({"id": b.config.id, "name": b.config.name});
                a["avatar"] = crate::api::avatar(&b.config);
                if super::room_agents::added_by(&hub.store, &row.config.id, &b.config.id)
                    .is_some_and(|who| held.ids.contains(&who))
                {
                    a["addedBy"] = "you".into();
                }
                a
            })
            .collect();
        // The owner is one person for every room and agent: asked through the Kith agents of the bots until one answers
        // (the hub keeps an answer, never a missing one).
        if owner.is_none() {
            let mut name = None;
            for agent in bots.iter().filter_map(|b| b.config.hq_agent.as_deref()) {
                name = hub.owner_name(agent).await;
                if name.is_some() {
                    break;
                }
            }
            owner = Some(name);
        }
        let stay = seat.joined;
        let (unread, unread_people) = hub.store.room_unread(&row.config.id, &seat.under, stay, &seat.ids);
        let mut room = json!({"id": row.config.id, "name": row.config.name, "agents": agents, "agentList": agent_list, "stay": stay, "unread": unread, "unreadPeople": unread_people});
        room["muted"] = hub.store.room_muted(&row.config.id, &seat.ids).into();
        if let Some(Some(name)) = &owner {
            room["ownerName"] = json!(name);
        }
        if hub.cloud.photos_work() {
            room["photos"] = true.into();
        }
        let members =
            super::room_members::listed(hub, &row.config.id, &held, owner.as_ref().and_then(Option::as_deref)).await;
        room["members"] = json!(members);
        // Welcome: each agent they can use now, at their own level (an agent taken from them drops out here).
        let agent_ids: Vec<String> =
            bots.iter().filter_map(|b| b.config.hq_agent.as_deref().map(str::to_owned)).collect();
        let owner_name = owner.as_ref().and_then(Option::as_deref);
        crate::api::welcome::attach_room(hub, person, owner_name, &agent_ids, &mut room).await;
        out.push(room);
    }
    out
}

/// `person` leaves `room` (only an open stay is needed: leaving never widens anything, and someone whose agent was taken
/// away can still get out). The stay may be under any of their ids, and the leave ends it under every one. Whether it
/// changed anything.
pub async fn leave(hub: &Arc<Hub>, person: &str, room: &str) -> Result<bool> {
    let held = crate::remote::core_revokes::held(person)
        .await
        .map_err(|e| e.context("This computer couldn't check who you are; try again."))?;
    if hub.store.room_open_stay(room, &held.ids).is_none() {
        return Err(not_in_room());
    }
    Ok(room_people::remove_held(hub, room, &held)?.changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_is_shown_from_the_stay_on_and_never_when_unstamped() {
        assert!(sees(5, Some(5)), "a post at the join gen itself");
        assert!(sees(5, Some(9)));
        assert!(!sees(5, Some(4)), "from before the join");
        assert!(!sees(5, None), "never stamped");
    }

    #[test]
    fn only_the_listed_fields_of_a_message_are_shown() {
        let data = json!({"text": "hi", "attachments": [{"path": "/x"}], "thread": {"summary": "s"}, "hiddenFrom": ["a"],
            "author": "bot1", "final": true, "status": "sent"});
        let shown = json!({"text": "hi", "author": "bot1", "final": true, "status": "sent"});
        assert_eq!(shown_data(&Store::open(std::path::Path::new(":memory:")).unwrap(), "agent", &data, "sam"), shown);
    }
}
