//! Group chats (Grok Bot's design): several bots and the user in one conversation.
//!
//! A group is a roster row (`BotKind::Group`) with a member list and its own
//! transcript, but no agent. When a person writes, the group opens a stored
//! *conversation* (store/conversations.rs) with a turn budget and runs a *room turn*: the
//! members answer one at a time, each in its **own** session (a member's history is unified
//! across its chats), told what was said since it last spoke. Everyone answers unless the
//! new messages @-mention someone; a member with nothing to add says `(pass)`. Members the
//! person @-mentions are queued first, agents a reply @-mentions are appended (FIFO). The
//! room turn runs until the budget is spent (every member turn is charged when it is sent,
//! a pass included: C2), a round where everyone passes, a person's Stop, or 24 hours idle.
//! The queue and what is left are stored with each step, so a host restart resumes the turn
//! (the interrupted speaker first, not charged again).
//!
//! A newer message in the same lane (or Stop) moves the lane's epoch (kept in the store, so
//! it only grows), which ends a running room turn before its next speaker. A member whose
//! turn was already running finishes; its reply is stored marked `late` and wakes nobody (C3).
//!
//! Threads work the same way inside a group: the room turn runs in the thread's lane and
//! only sees the thread.

use super::room_access;
use super::room_alerts;
use super::room_author::{self, OWNER};
use super::room_hold;
use super::room_input::{readable, readable_for, unanswered_note, unreadable};
use super::room_labels::{self, Labels};
use super::room_turn::{Level, RoomBasis};
use crate::agent::bot::Cmd;
use crate::hub::Hub;
use crate::store::RoomPoint;
use crate::store::{
    BotConfig, BotGuest, BotKind, BotState, Charge, ConvState, Conversation, EndedWhy, Entry, EntryKind, Lane, Stay,
    Store, is_person_message, now_ms,
};
mod responders;

pub(crate) use responders::{responders, responders_in};

use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::oneshot;

/// How long a room member's turn may take before the room moves on without it.
pub const ASK_TIMEOUT: Duration = Duration::from_secs(600);
/// Agent turns one person message may cause, rounds included, unless the person sets another (`send` `budget`).
pub const DEFAULT_BUDGET: i64 = 10;
/// The most a person can grant in one message.
const MAX_BUDGET: i64 = 100;
/// A conversation nobody has moved for this long ends (checked at each step and when the host resumes it).
const IDLE_MS: i64 = 24 * 60 * 60 * 1000;
/// Room lines a member is shown per turn.
const HISTORY_LINES: i64 = 24;
/// A bot's line in another member's prompt is clipped (the user's never is).
const LINE_CHARS: usize = 2000;
const PASS: &str = "(pass)";

/// One member's turn in a room, queued on its actor like any other turn.
pub struct GroupTurn {
    pub lane: Lane,
    pub prompt: String,
    /// The room turn that asked; a member skips it once a newer one started (see [`current`]).
    pub epoch: u64,
    /// The conversation this turn belongs to, named on the reply it stores (`data.conversation`).
    pub conversation: Option<String>,
    /// The room as this turn's prompt was composed for it (rooms with people): who is in, the gen, the level. The actor
    /// checks it again when the turn starts and runs the turn under it (`agent::bot::room_turn`). `None` for a turn
    /// no conversation composed (an outside bot's ask): owner level, and refused if a person is in the room by then.
    pub basis: Option<RoomBasis>,
    /// Who wrote the message that opened the conversation: a person's id, or `owner`. A room turn spends that person's
    /// cap (the owner's is none).
    pub author: String,
    /// The reply the room sees, or `None` for a pass.
    pub reply: oneshot::Sender<Result<Option<GroupReply>>>,
    /// The group routine run this turn is (`room_routines`): the actor starts it only through that run's compare-and-set,
    /// stamps its answer with it and settles the run at the end. `None` for every other turn.
    pub routine: Option<Box<crate::room_routines::Start>>,
}

/// What a member's turn answered with.
pub struct GroupReply {
    pub text: String,
    /// The turn wrote no reply and `text` names the files it sent: it spoke, but nothing in it @-mentions anyone.
    pub files_only: bool,
    /// The line the room got: the reply, or the last file message.
    pub entry: String,
}

/// The budget a `send` asks for: its `budget`, else [`DEFAULT_BUDGET`], at least 1 and at most [`MAX_BUDGET`].
pub fn budget_of(requested: Option<i64>) -> i64 {
    requested.unwrap_or(DEFAULT_BUDGET).clamp(1, MAX_BUDGET)
}

/// Whether `epoch` is still the lane's newest (a member's reply to an older one is late and wakes nobody).
pub fn current(store: &Store, lane: &Lane, epoch: u64) -> bool {
    store.lane_epoch(lane) == epoch
}

/// Stop: ends every conversation in `group` (main chat and threads), moving their epochs, and cancels the member
/// turns in it. A group routine's queued and running runs in it are stopped first, so the cancelled one is not taken
/// for interrupted (`room_routines`).
pub fn stop(hub: &Hub, group: &str) {
    if let Err(error) = hub.store.rr_stop_room(group) {
        tracing::warn!(group, error = format!("{error:#}"), "couldn't stop the room's routine runs");
    }
    let open: Vec<String> = hub
        .store
        .open_conversations()
        .unwrap_or_default()
        .into_iter()
        .filter(|c| c.lane.chat == group)
        .map(|c| c.id)
        .collect();
    crate::cards::resume::stopped_chat(hub, group);
    if let Err(error) = hub.store.stop_conversations(group) {
        tracing::warn!(group, error = format!("{error:#}"), "couldn't stop the room's conversations");
    }
    for id in &open {
        emit_conversation(hub, id);
    }
    // An outside bot has no actor to cancel: its waiting turn ends as a pass.
    cancel_bot_turns(|t| t.lane.chat == group);
    let Ok(Some(row)) = hub.store.bot(group) else { return };
    for member in &row.config.members {
        let _ = hub.send_cmd(member, Cmd::CancelGroup { chat: group.to_owned(), only: None });
    }
}

/// The turns a person's stop may cancel: those of the conversations their message opened (by conversation, never by
/// `author`: an owner's conversation can carry a person as the author of its turns, `room_author::author_of`), and a
/// turn held for them (`run_held`: no conversation, authored by them). A group routine's run is covered only by its own
/// id (`routines`): a person's stop never takes it, and its time limit takes nothing else (`room_routines::clock`).
#[derive(Clone, Debug, Default)]
pub struct OwnTurns {
    pub conversations: Vec<String>,
    pub held_by: Vec<String>,
    pub routines: Vec<String>,
}

impl OwnTurns {
    /// Only the turn of group routine run `run`.
    pub fn run(run: &str) -> Self {
        Self { routines: vec![run.to_owned()], ..Self::default() }
    }

    pub fn covers(&self, turn: &GroupTurn) -> bool {
        if let Some(start) = &turn.routine {
            return self.routines.contains(&start.run);
        }
        match &turn.conversation {
            Some(c) => self.conversations.contains(c),
            None => self.held_by.contains(&turn.author),
        }
    }
}

/// Stop for a person in the room: ends only the open conversations a message of theirs (under any of their `ids`) opened
/// and cancels only their turns ([`OwnTurns`]). The owner's and other people's go on (the whole-room [`stop`] is the
/// owner's), and so does everything on the lane that is not theirs: the owner's waiting messages and approved cards are
/// never withdrawn here (the lane-wide `cards::resume::stopped_lane` would). Known gap: a yes already given to one of
/// the person's own stopped turns is not withdrawn (R8 holds for the owner's stop only). Nothing of theirs running is a
/// no-op, so a repeat is fine.
pub fn stop_own(hub: &Hub, group: &str, ids: &[String]) {
    let stopped = match hub.store.stop_conversations_opened_by(group, ids) {
        Ok(stopped) => stopped,
        Err(error) => {
            tracing::warn!(group, error = format!("{error:#}"), "couldn't stop the person's conversations");
            return;
        }
    };
    for conv in &stopped {
        emit_conversation(hub, &conv.id);
    }
    cancel_bot_turns(|t| stopped.iter().any(|c| c.id == t.conversation));
    let Ok(Some(row)) = hub.store.bot(group) else { return };
    let own = OwnTurns {
        conversations: stopped.iter().map(|c| c.id.clone()).collect(),
        held_by: ids.to_vec(),
        routines: vec![],
    };
    for member in &row.config.members {
        let cmd = Cmd::CancelGroup { chat: group.to_owned(), only: Some(own.clone()) };
        let _ = hub.send_cmd(member, cmd);
    }
}

/// An outside bot's turn the room is waiting on, found by the key the bot posts under.
pub struct BotTurn {
    pub bot_id: String,
    pub lane: Lane,
    conversation: String,
    epoch: u64,
    /// The bot's membership generation in the room when the turn was sent (see [`membership_gen`]).
    generation: i64,
    reply: oneshot::Sender<(String, String)>,
}

static BOT_TURNS: Mutex<BTreeMap<String, BotTurn>> = Mutex::new(BTreeMap::new());
/// Members an unprompted post of an outside bot @-mentioned, per conversation, for its room turn to queue.
static MENTIONS: Mutex<BTreeMap<String, Vec<String>>> = Mutex::new(BTreeMap::new());
/// Members taken out of a room, per open conversation, for its room turn to drop from its queue.
static DROPPED: Mutex<BTreeMap<String, Vec<String>>> = Mutex::new(BTreeMap::new());
/// Held while a room's members change, and by a bot's post or room ask from its membership check to its last effect, so
/// a post is checked and lands entirely before an edit or entirely after it.
static MEMBERSHIP: Mutex<()> = Mutex::new(());

/// The lock a membership check and what it allows run under (never across an await).
pub fn membership_lock() -> std::sync::MutexGuard<'static, ()> {
    MEMBERSHIP.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Bot guest `bot_id`'s membership generation in `room`, `None` when it is no member: the `seq` of its join line, so
/// each time it is put back in the room the generation is higher. A wake, a turn and a read name it; a post or room ask
/// under any other generation is refused (N3: nothing the bot wrote before a removal lands after a re-add).
pub fn membership_gen(store: &Store, room: &str, bot_id: &str) -> Option<i64> {
    is_room_member(store, room, bot_id).then(|| store.room_bot_point(room, bot_id)).flatten().map(|p| p.seq)
}

/// The generation a bot's turn runs under: its current one, and only when the turn was queued in that same one. A turn
/// with no generation recorded (a row from before they were, or the bot was no member when it was queued) never runs.
fn turn_generation(now: Option<i64>, queued: Option<i64>) -> Option<i64> {
    now.filter(|g| queued == Some(*g))
}

fn turns() -> std::sync::MutexGuard<'static, BTreeMap<String, BotTurn>> {
    BOT_TURNS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Ends the waiting turns of outside bots that `which` picks (their wait returns as a pass).
pub fn cancel_bot_turns(which: impl Fn(&BotTurn) -> bool) {
    turns().retain(|_, t| !which(t));
}

/// Whether `t` is this bot's turn in this conversation, epoch and membership generation.
fn is_turn_of(t: &BotTurn, bot_id: &str, conversation: &str, epoch: u64, generation: i64) -> bool {
    t.bot_id == bot_id && t.conversation == conversation && t.epoch == epoch && t.generation == generation
}

/// The bot's reply (`(entry, text)`) to the turn waiting under `key`, handed to the room turn; false when no such turn waits for this
/// bot, in this conversation, epoch and generation (the reply is late, or not this bot's).
pub fn complete_bot_turn(
    key: &str,
    bot_id: &str,
    conversation: &str,
    epoch: u64,
    generation: i64,
    said: (&str, &str),
) -> bool {
    let mut all = turns();
    if !all.get(key).is_some_and(|t| is_turn_of(t, bot_id, conversation, epoch, generation)) {
        return false;
    }
    all.remove(key).is_some_and(|t| t.reply.send((said.0.to_owned(), said.1.to_owned())).is_ok())
}

/// Whether the room is waiting on this bot under `key` (checked before a reply is stored, so it is stored plain).
pub fn bot_turn_waits(key: &str, bot_id: &str, conversation: &str, epoch: u64, generation: i64) -> bool {
    turns().get(key).is_some_and(|t| is_turn_of(t, bot_id, conversation, epoch, generation))
}

/// An unprompted post of an outside bot woke these members: the room turn queues them after everyone waiting.
pub fn queue_mentions(conversation: &str, members: Vec<String>) {
    if !members.is_empty() {
        MENTIONS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(conversation.to_owned())
            .or_default()
            .extend(members);
    }
}

/// The agent members of `group` that `text` @-mentions, in the order they are members.
pub fn mentioned_agents(hub: &Hub, group: &BotConfig, text: &str) -> Vec<BotConfig> {
    members(hub, group)
        .into_iter()
        .filter(|m| guest_member(hub, &m.id).is_none())
        .filter(|m| handles(&m.name).iter().any(|h| mentions(text, h)))
        .collect()
}

/// The ids of every member of `group` that `text` @-mentions (agents and outside bots).
pub fn mentioned_members(hub: &Hub, group: &BotConfig, text: &str) -> Vec<String> {
    members(hub, group)
        .into_iter()
        .filter(|m| handles(&m.name).iter().any(|h| mentions(text, h)))
        .map(|m| m.id)
        .collect()
}

/// An owner's own bot guest that is let in: the only outside agent a room takes (C7: it counts as its owner).
fn is_owners_active_bot(g: &BotGuest) -> bool {
    g.state == BotState::Active && g.owner_person.is_none()
}

/// The outside bot behind member `id`, while it is still the owner's own and let in.
pub fn guest_member(hub: &Hub, id: &str) -> Option<BotGuest> {
    hub.store.bot_guest(id).filter(is_owners_active_bot)
}

/// Whether bot guest `bot_id` is a member of room `room` right now (checked on every read, post and event).
pub fn is_room_member(store: &Store, room: &str, bot_id: &str) -> bool {
    let in_room = store
        .bot(room)
        .ok()
        .flatten()
        .is_some_and(|r| !r.deleted && r.config.is_group() && r.config.members.iter().any(|m| m == bot_id));
    in_room && store.bot_guest(bot_id).is_some_and(|g| is_owners_active_bot(&g))
}

/// Existing, distinct agent bots (not groups, not the group itself), and the owner's own bot guests that are let in
/// (C7). Another person's bot, or one that is revoked, denied or still waiting, is refused: a room never silently
/// takes an outside agent it can't talk to.
pub fn valid_members(store: &Store, group_id: &str, ids: &[String]) -> Result<Vec<String>> {
    let mut out: Vec<String> = vec![];
    let before = store.bot(group_id)?.map(|r| r.config.members).unwrap_or_default();
    for id in ids.iter().map(|i| i.trim()) {
        if id.is_empty() || id == group_id || out.iter().any(|o| o == id) {
            continue;
        }
        if let Some(guest) = store.bot_guest(id) {
            if is_owners_active_bot(&guest) {
                out.push(id.to_owned());
            } else if before.iter().any(|m| m == id) {
                // A member that has since been revoked drops out of the room on the next edit.
            } else if guest.owner_person.is_some() {
                bail!("{} belongs to someone else. A room takes only your own bots.", guest.name);
            } else {
                bail!("{} isn't let in (it is {}), so it can't join a room.", guest.name, guest.state.as_str());
            }
            continue;
        }
        if id.starts_with("bg_") && before.iter().all(|m| m != id) {
            bail!("{id} isn't one of your bots.");
        }
        match store.bot(id)? {
            Some(row) if !row.deleted && row.config.kind == BotKind::Agent => out.push(id.to_owned()),
            Some(row) if row.config.is_group() => bail!("a group can't be a member of another group"),
            _ => {}
        }
    }
    if out.is_empty() {
        bail!("a group needs at least one bot");
    }
    Ok(out)
}

/// A group whose members are exactly `members`.
pub fn with_members(store: &Store, members: &[String]) -> Result<Option<String>> {
    let mut wanted = members.to_vec();
    wanted.sort();
    Ok(store.bots()?.into_iter().find_map(|row| {
        let mut have = row.config.members.clone();
        have.sort();
        (!row.deleted && row.config.is_group() && have == wanted).then_some(row.config.id)
    }))
}

/// A person wrote in a group lane: open a conversation there (ending the one still open) and run its room turn.
pub fn start(hub: &Arc<Hub>, lane: &Lane, budget: i64, opened_by: &str, opening: &str) -> Result<()> {
    let older = hub.store.open_conversation_of(lane).map(|c| c.id);
    let conv = hub.store.open_conversation(lane, budget, opened_by)?;
    hub.store.set_opening(&conv.id, opening)?;
    // The older conversation's outside bot (if the room was waiting on one) is not waited for any more.
    cancel_bot_turns(|t| t.lane == *lane);
    if let Some(older) = older {
        emit_conversation(hub, &older);
    }
    emit_conversation(hub, &conv.id);
    spawn(hub, conv);
    Ok(())
}

/// The conversation as an app draws its live line (`conversation` of a chat's history, and the body of the
/// `conversation` event): the budget and what is left, who speaks now and until when an outside bot is waited for, and
/// how it ended.
pub fn conversation_view(hub: &Hub, c: &Conversation) -> Value {
    let open = c.state == ConvState::Open;
    let current = c.queue.current.as_deref().filter(|_| open).map(|id| {
        let guest = hub.store.bot_guest(id);
        let name = guest.as_ref().map_or_else(|| hub.bot_name(id), |g| g.name.clone());
        json!({"id": id, "kind": if guest.is_some() { "bot" } else { "agent" }, "name": name})
    });
    let wait_until = c.queue.wait_until.filter(|_| open && current.as_ref().is_some_and(|c| c["kind"] == "bot"));
    json!({
        "conversation": c.id, "chat": c.lane.chat, "lane": c.lane.thread, "budget": c.budget, "left": c.left,
        "state": c.state.as_str(), "endedWhy": c.ended_why, "current": current, "waitUntil": wait_until,
        "opening": c.opening,
    })
}

/// Tells the owner's apps where conversation `id` stands now (read fresh from the store): on open, each charge, each
/// change of speaker and its end.
pub fn emit_conversation(hub: &Hub, id: &str) {
    if let Some(c) = hub.store.conversation(id) {
        let mut v = conversation_view(hub, &c);
        v["type"] = "conversation".into();
        let _ = hub.events.send(v);
    }
}

/// Ends conversation `id` for `why` and tells the apps.
fn end(hub: &Hub, id: &str, state: ConvState, why: EndedWhy) -> Result<()> {
    hub.store.end_conversation(id, state, why)?;
    emit_conversation(hub, id);
    Ok(())
}

/// The room is told a member's turn was cut off by a restart and its prompt may have reached the agent, so it is not run
/// again by itself. The person's message stays in the room, and the agent's next turn is given every line since it last
/// spoke (`new_lines`: only a finished reply moves that point), so a short mention is enough.
fn cut_off_notice(hub: &Hub, lane: &Lane, conversation: &str, name: &str) {
    let said = format!(
        "{name} was cut off by a restart and may not have finished. Mention {name} to have it carry on; your message is still here."
    );
    let data = json!({"notice": "interruptedTurn", "style": "info", "text": said, "conversation": conversation});
    hub.add_entry(lane, EntryKind::Notice, hub.store.max_turn(&lane.chat), &data);
}

/// After a host restart: every conversation still open goes on where it stopped.
pub fn resume(hub: &Arc<Hub>) -> Result<()> {
    for conv in hub.store.open_conversations()? {
        let gone = hub.store.bot(&conv.lane.chat)?.is_none_or(|r| r.deleted);
        if gone || now_ms() - conv.last_at > IDLE_MS {
            // A speaker the restart cut off is not lost in silence because the conversation went idle meanwhile.
            if let Some(id) = conv.queue.current.as_deref().filter(|_| !gone) {
                let step = crate::agent::bot::room_turn_state(&hub.store, &conv.id, id);
                crate::agent::bot::room_turn_done(&hub.store, &conv.id, id);
                if !crate::agent::bot::room_may_rerun(step) {
                    cut_off_notice(hub, &conv.lane, &conv.id, &hub.bot_name(id));
                }
            }
            if gone {
                end(hub, &conv.id, ConvState::Stopped, EndedWhy::Stopped)?;
            } else {
                end(hub, &conv.id, ConvState::Ended, EndedWhy::Idle)?;
            }
            continue;
        }
        spawn(hub, conv);
    }
    Ok(())
}

fn spawn(hub: &Arc<Hub>, conv: Conversation) {
    let hub = hub.clone();
    tokio::spawn(async move {
        let group = conv.lane.chat.clone();
        if let Err(error) = run(&hub, conv).await {
            tracing::warn!(group, error = format!("{error:#}"), "room turn failed");
        }
    });
}

async fn run(hub: &Arc<Hub>, mut conv: Conversation) -> Result<()> {
    let result = run_steps(hub, &mut conv).await;
    MENTIONS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&conv.id);
    DROPPED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&conv.id);
    result
}

async fn run_steps(hub: &Arc<Hub>, conv: &mut Conversation) -> Result<()> {
    let lane = conv.lane.clone();
    let group_id = lane.chat.clone();
    // The newest reply, to alert about however this ends: a newer post that closed this conversation takes nothing back.
    let mut last_reply: Option<(String, String, String, String)> = None;
    loop {
        // A newer message or Stop moved the lane's epoch (and closed this conversation).
        if !current(&hub.store, &lane, conv.epoch) {
            break;
        }
        if now_ms() - conv.last_at > IDLE_MS {
            end(hub, &conv.id, ConvState::Ended, EndedWhy::Idle)?;
            break;
        }
        let Some(group) = hub.store.bot(&group_id)?.filter(|r| !r.deleted).map(|r| r.config) else {
            end(hub, &conv.id, ConvState::Stopped, EndedWhy::Stopped)?;
            bail!("group deleted");
        };
        let members = members(hub, &group);
        // The room as this step finds it: its people decide who may answer, what they read and how they run.
        let basis = RoomBasis::read(&hub.store, &group_id);
        let stays = hub.store.room_stays(&group_id);
        if basis.level() == Level::Room || !stays.is_empty() {
            let trigger = since_last_user_message(hub, conv)?;
            if let Some(why) = unreadable(hub, &basis, &stays, &trigger, &conv.opened_by) {
                if let Some(text) = why {
                    let mut next = conv.queue.current.iter().chain(conv.queue.waiting.first());
                    let speaker = next
                        .find_map(|id| members.iter().find(|m| m.id == *id))
                        .or_else(|| responders(&members, &trigger, true).into_iter().next());
                    unanswered_note(hub, &lane, speaker, &trigger, &text);
                }
                end(hub, &conv.id, ConvState::Ended, EndedWhy::Quiet)?;
                break;
            }
        }
        // Members an outside bot's unprompted post woke join the end of the queue.
        let woken = MENTIONS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&conv.id);
        for id in woken.into_iter().flatten() {
            if conv.queue.current.as_deref() != Some(&id) && !conv.queue.waiting.contains(&id) {
                conv.queue.waiting.push(id);
            }
        }
        // Members taken out since the last step lose their place, even when they have been put back since.
        let dropped = DROPPED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&conv.id);
        if let Some(dropped) = dropped {
            conv.queue.waiting.retain(|id| !dropped.contains(id));
        }
        // An outside bot is woken only by something said after it joined (a bot taken out and put back may still be
        // queued from before).
        let latest = latest_message_seq(hub, &lane);
        conv.queue.waiting.retain(|id| sees(hub, &group_id, id, latest));
        // A wake chained from an agent's reply that a person may not start (an agent she was not given) is dropped quietly.
        let waiting = std::mem::take(&mut conv.queue.waiting);
        conv.queue.waiting = runnable(hub, conv, &group, &members, &basis, &stays, waiting, &[], false).await;
        // The speaker a restart interrupted goes first, already charged. Otherwise the next in the queue, charged now:
        // a turn that is sent costs one even if the member passes, times out or fails.
        let mut cut_off = false;
        let member_id = if let Some(id) = conv.queue.current.clone() {
            // Written before the turn is sent: a restart from here on resumes this speaker without charging again.
            if !hub.store.save_queue(&conv.id, &conv.queue)? {
                break;
            }
            cut_off = true;
            id
        } else {
            if conv.queue.waiting.is_empty() {
                if conv.queue.round > 0 && conv.queue.spoke == 0 {
                    end(hub, &conv.id, ConvState::Ended, EndedWhy::Quiet)?;
                    break;
                }
                let since_user = since_last_user_message(hub, conv)?;
                // In a goal's thread a line that names nobody is the lead's (team agents T2).
                let goal_lead = lane
                    .thread
                    .as_deref()
                    .and_then(|t| hub.store.team_goal_in(&group_id, t))
                    .filter(|g| matches!(g.state.as_str(), "open" | "stuck"))
                    .map(|g| g.lead);
                let mut speakers: Vec<String> =
                    responders_in(&members, &since_user, basis.level() == Level::Room, goal_lead.as_deref())
                        .into_iter()
                        .map(|m| m.id.clone())
                        .collect();
                // The person message this round answers: an outside bot that joined after it never saw it.
                let trigger = since_user.first().map_or(0, |e| e.seq);
                speakers.retain(|id| sees(hub, &group_id, id, trigger));
                // An outside bot whose own post is the room's latest line has nothing new to read: waking it
                // again would only spend its owner's Grok runs.
                speakers.retain(|id| !spoke_last(hub, &lane, id));
                // C5: a host-native member is left out of the queue, so no turn is charged for it.
                speakers.retain(|id| {
                    let native = members
                        .iter()
                        .find(|m| m.id == *id)
                        .filter(|m| m.is_native() && guest_member(hub, &m.id).is_none());
                    native.inspect(|m| skip_native(hub, &lane, &conv.id, m)).is_none()
                });
                // An agent a person @-mentioned and may not start is held for the owner instead (`room_hold`).
                speakers = runnable(hub, conv, &group, &members, &basis, &stays, speakers, &since_user, true).await;
                // Each round starts one member later, so the same bot doesn't always speak first.
                if !speakers.is_empty() {
                    let offset = conv.queue.round as usize % speakers.len();
                    speakers.rotate_left(offset);
                }
                conv.queue.waiting = speakers;
                conv.queue.round += 1;
                conv.queue.spoke = 0;
                if conv.queue.waiting.is_empty() {
                    end(hub, &conv.id, ConvState::Ended, EndedWhy::Quiet)?;
                    break;
                }
            }
            let mut next = conv.queue.clone();
            let id = next.waiting.remove(0);
            next.current = Some(id.clone());
            // An outside bot posts under a key of this turn; its wake goes out once.
            next.turn_key = guest_member(hub, &id).map(|_| uuid::Uuid::new_v4().to_string());
            // ... and only in the membership generation it was queued in.
            next.turn_gen = next.turn_key.as_ref().and_then(|_| membership_gen(&hub.store, &group_id, &id));
            next.woke = false;
            // The turn and the queue are written together, before the turn is sent.
            match hub.store.charge_turn(&conv.id, &next)? {
                Charge::Charged(left) => {
                    conv.left = left;
                    conv.queue = next;
                    emit_conversation(hub, &conv.id);
                }
                Charge::Spent => {
                    end(hub, &conv.id, ConvState::Ended, EndedWhy::Spent)?;
                    break;
                }
                Charge::Closed => break,
            }
            id
        };
        let Some(member) = members.iter().find(|m| m.id == member_id) else {
            // Left the group since it was queued.
            conv.queue.current = None;
            continue;
        };
        // The speaker a restart cut off runs again only when its send record says the prompt was never written (or there is
        // none: the turn was not begun yet). Otherwise the engine may have it, and a second prompt would be said twice: the
        // turn counts as passed and the room is told.
        let written = cut_off && {
            let step = crate::agent::bot::room_turn_state(&hub.store, &conv.id, &member.id);
            crate::agent::bot::room_turn_done(&hub.store, &conv.id, &member.id);
            !crate::agent::bot::room_may_rerun(step)
        };
        let said = if written {
            cut_off_notice(hub, &lane, &conv.id, &member.name);
            None
        } else if let Some(guest) = guest_member(hub, &member.id) {
            bot_turn(hub, conv, &group, &guest).await?.map(|(entry, text)| GroupReply {
                text,
                files_only: false,
                entry,
            })
        } else if member.is_native() {
            // C5: the host no longer runs a host-native bot. It passes, and the room is told why; the rest of the
            // turn goes on.
            skip_native(hub, &lane, &conv.id, member);
            None
        } else {
            let prompt = member_prompt(hub, &group, &members, member, &lane, &basis, &stays)?;
            let (reply, answer) = oneshot::channel();
            let author = turn_author(hub, conv, member, &basis, &stays);
            if author != OWNER {
                // The agent's session now carries her line: every later turn on it is hers too.
                room_author::mark(
                    &hub.store,
                    &member.id,
                    &super::room_turn::room_person_id(&group_id, basis.join_gen),
                    &author,
                );
            }
            let turn = GroupTurn {
                lane: lane.clone(),
                prompt,
                epoch: conv.epoch,
                conversation: Some(conv.id.clone()),
                basis: Some(basis.clone()),
                author,
                reply,
                routine: None,
            };
            if hub.send_cmd(&member.id, Cmd::Group(turn)).is_err() {
                None
            } else {
                // A failed, cancelled or overdue member turn counts as a pass; its error shows in the room.
                match tokio::time::timeout(ASK_TIMEOUT, answer).await {
                    Ok(Ok(Ok(Some(reply)))) => Some(reply),
                    _ => None,
                }
            }
        };
        conv.queue.current = None;
        conv.queue.turn_key = None;
        conv.queue.turn_gen = None;
        conv.queue.woke = false;
        conv.queue.wait_until = None;
        // Moved while the member worked: its reply is stored late and wakes nobody, but is still alerted.
        if !current(&hub.store, &lane, conv.epoch) {
            if let Some(GroupReply { text, entry, .. }) = said {
                last_reply = Some((member.id.clone(), member.name.clone(), text, entry));
            }
            break;
        }
        if let Some(GroupReply { text, files_only, entry }) = said {
            conv.queue.spoke += 1;
            // Agents the reply @-mentions are woken after everyone already queued.
            let latest = latest_message_seq(hub, &lane);
            // Not from the lead's reply in a goal's thread: team turns don't chain, handing work is `kith team hand`.
            let leads_here = lane
                .thread
                .as_deref()
                .and_then(|t| hub.store.team_goal_in(&group_id, t))
                .is_some_and(|g| member.hq_agent.as_deref() == Some(g.lead.as_str()));
            let woken: Vec<String> = members
                .iter()
                // A file's name is not a mention (`@bob.pdf`).
                .filter(|_| !leads_here && !files_only)
                .filter(|m| m.id != member.id && !conv.queue.waiting.contains(&m.id))
                .filter(|m| handles(&m.name).iter().any(|h| mentions(&text, h)))
                .filter(|m| sees(hub, &group_id, &m.id, latest))
                .map(|m| m.id.clone())
                .collect();
            conv.queue.waiting.extend(woken);
            last_reply = Some((member.id.clone(), member.name.clone(), text, entry));
        }
        if !hub.store.save_queue(&conv.id, &conv.queue)? {
            break;
        }
        emit_conversation(hub, &conv.id);
        conv.last_at = now_ms();
    }
    if let Some((from, name, text, entry)) = last_reply
        && let Some(group) = hub.store.bot(&group_id)?.map(|r| r.config)
    {
        room_alerts::replied(hub, &group, (&from, &name), &text, &entry, &conv.opened_by);
    }
    Ok(())
}

/// An outside bot's question to one agent of the room (`botAsk` with `room`, C5): one turn of that agent in the room's
/// main lane, with no conversation opened. Its reply is stored in the room like any member's and wakes nobody (it is
/// not part of a room turn). A person's newer message in the room takes priority over it.
pub fn ask_agent(hub: &Arc<Hub>, room: &str, agent_id: &str) -> Result<()> {
    let Some(group) = hub.store.bot(room)?.filter(|r| !r.deleted).map(|r| r.config) else {
        bail!("no such room");
    };
    let members = members(hub, &group);
    let Some(agent) = members.iter().find(|m| m.id == agent_id) else { bail!("{agent_id} isn't in this room") };
    // An outside bot is a member with no hq agent of its own; it is not a native row.
    if guest_member(hub, &agent.id).is_none() {
        agent.refuse_native()?;
    }
    let lane = Lane::main(room);
    // Called by `botAsk` with the membership lock held.
    let (basis, stays) = (RoomBasis::read_held(&hub.store, room), hub.store.room_stays(room));
    let prompt = member_prompt(hub, &group, &members, agent, &lane, &basis, &stays)?;
    let (reply, answer) = oneshot::channel();
    let epoch = hub.store.lane_epoch(&lane);
    let conversation = hub.store.newest_conversation(&lane).map(|c| c.id);
    // An outside bot's ask names no basis: it runs at owner level, and starts only while nobody is in the room.
    let turn =
        GroupTurn { lane, prompt, epoch, conversation, basis: None, author: "owner".into(), reply, routine: None };
    hub.send_cmd(agent_id, Cmd::Group(turn))?;
    // The turn is skipped once nobody holds its reply, so something has to.
    tokio::spawn(async move {
        let _ = tokio::time::timeout(ASK_TIMEOUT, answer).await;
    });
    Ok(())
}

/// Whether `id` is an outside bot and the room's latest line is its own post.
fn spoke_last(hub: &Hub, lane: &Lane, id: &str) -> bool {
    guest_member(hub, id).is_some()
        && hub
            .store
            .messages_after(lane, 0, 1)
            .ok()
            .and_then(|last| last.last().map(|e| e.data["sender"]["botId"] == id))
            .unwrap_or(false)
}

/// How long the host lets one wake command run (it retries a 429 itself, for up to two minutes of waiting).
const WAKE_LIMIT: Duration = Duration::from_secs(180);

/// Takes its key out of `turns()` when the room turn ends, however it ends.
struct Forget(String);
impl Drop for Forget {
    fn drop(&mut self) {
        turns().remove(&self.0);
    }
}

/// An outside bot's turn: tells it (a `turn` event, and a wake through its webhook when it has a wake profile), then
/// waits for its post under this turn's key for the bot's own timeout. No post by then, no wake profile reachable or a
/// wake the webhook refused is a pass; the turn was charged when it was sent.
async fn bot_turn(
    hub: &Arc<Hub>,
    conv: &mut Conversation,
    group: &BotConfig,
    guest: &BotGuest,
) -> Result<Option<(String, String)>> {
    let Some(key) = conv.queue.turn_key.clone() else {
        return Ok(None);
    };
    let (reply, answer) = oneshot::channel();
    let generation = {
        // Checked and registered in one step against a room edit: a bot taken out (and maybe put back) since its turn
        // was queued passes, and one taken out from here on has its turn cancelled by the edit.
        let _members = membership_lock();
        let now = membership_gen(&hub.store, &conv.lane.chat, &guest.bot_id);
        let Some(generation) = turn_generation(now, conv.queue.turn_gen) else {
            return Ok(None);
        };
        turns().insert(
            key.clone(),
            BotTurn {
                bot_id: guest.bot_id.clone(),
                lane: conv.lane.clone(),
                conversation: conv.id.clone(),
                epoch: conv.epoch,
                generation,
                reply,
            },
        );
        generation
    };
    // However this ends, nothing waits under the key afterwards.
    let _forget = Forget(key.clone());
    let _ = hub.events.send(json!({
        "type": "turn", "botId": guest.bot_id, "room": conv.lane.chat, "thread": conv.lane.thread,
        "conversation": conv.id, "epoch": conv.epoch, "turnKey": key, "gen": generation,
    }));
    let wait = Duration::from_secs(u64::try_from(guest.turn_timeout_s).unwrap_or(300));
    if !conv.queue.woke {
        // Written before the wake goes out: a restart waits again but never wakes the bot twice.
        conv.queue.woke = true;
        conv.queue.wait_until = Some(now_ms() + i64::try_from(wait.as_millis()).unwrap_or(i64::MAX / 2));
        if !hub.store.save_queue(&conv.id, &conv.queue)? {
            return Ok(None);
        }
        emit_conversation(hub, &conv.id);
        if let Some(profile) = guest.wake_profile.as_deref() {
            // Never from before the bot joined, whatever it wrote last.
            let floor = hub.store.room_bot_point(&conv.lane.chat, &guest.bot_id).map_or(0, |p| p.rev);
            let since = hub.store.last_rev_of_bot_guest(&conv.lane.chat, &guest.bot_id).max(floor);
            let body = wake_body(group, conv, &key, generation, since);
            if !wake(profile, &body).await {
                bot_notice(hub, &conv.lane, guest, "botTimedOut", Some(&conv.id), "didn't answer");
                return Ok(None);
            }
        }
    }
    let (notice, text) = match tokio::time::timeout(wait, answer).await {
        Ok(Ok((_, text))) if is_pass(&text) => (Some(("botPassed", "passed")), None),
        Ok(Ok(said)) => (None, Some(said)),
        // The room moved on (a newer message, Stop, the bot left): nothing to say about the bot.
        Ok(Err(_)) => (None, None),
        Err(_) => (Some(("botTimedOut", "didn't answer")), None),
    };
    if let Some((notice, what)) = notice
        && current(&hub.store, &conv.lane, conv.epoch)
    {
        bot_notice(hub, &conv.lane, guest, notice, Some(&conv.id), what);
    }
    Ok(text)
}

/// A quiet line in the room: this member is a host-native bot, which the host no longer runs.
/// It is said once per conversation for each such member, not once per round.
fn skip_native(hub: &Hub, lane: &Lane, conversation: &str, member: &BotConfig) {
    static TOLD: Mutex<BTreeSet<(String, String)>> = Mutex::new(BTreeSet::new());
    let first = TOLD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert((conversation.to_owned(), member.id.clone()));
    if !first {
        return;
    }
    let data = json!({"notice": "nativeSkipped", "style": "info", "text": crate::store::native_refusal(&member.name)});
    hub.add_entry(lane, EntryKind::Notice, hub.store.max_turn(&lane.chat), &data);
}

/// The bot as a notice names it.
fn bot_ref(g: &BotGuest) -> Value {
    json!({"botId": g.bot_id, "name": g.name, "provider": g.provider})
}

/// A quiet line in the room about an outside bot's pass or silence (`botPassed`, `botTimedOut`). It is a notice: it
/// wakes nobody, opens or tops up nothing, and is not a person's message.
fn bot_notice(hub: &Hub, lane: &Lane, g: &BotGuest, notice: &str, conversation: Option<&str>, what: &str) {
    let data = json!({
        "notice": notice, "bot": bot_ref(g), "conversation": conversation, "style": "info",
        "text": format!("{} {what}", g.name),
    });
    hub.add_entry(lane, EntryKind::Notice, hub.store.max_turn(&lane.chat), &data);
}

/// A quiet line in a room's main lane when an outside bot joins or leaves it (`botJoined`, `botLeft`). Returns the
/// entry, whose place is the bot's point when it joined.
fn membership_notice(hub: &Hub, room: &str, g: &BotGuest, notice: &str, why: Option<&str>) -> Option<Entry> {
    let text = if notice == "botJoined" {
        format!("{} joined · sees this room from now on", g.name)
    } else {
        format!("{} left", g.name)
    };
    let mut data = json!({"notice": notice, "bot": bot_ref(g), "style": "info", "text": text});
    if let Some(why) = why {
        data["why"] = why.into();
    }
    hub.add_entry(&Lane::main(room), EntryKind::Notice, hub.store.max_turn(room), &data)
}

/// The room `room` went from members `before` to `after` (a group made or edited): each outside bot that came in gets
/// its point, just at its join line (a new membership generation), and each one that went out loses it, its waiting
/// turn and its place in the queue of each open conversation. Members that stay change nothing, so a repeated edit
/// writes no second line. All under [`membership_lock`], so a bot's post never lands halfway through.
pub fn members_changed(hub: &Hub, room: &str, before: &[String], after: &[String]) {
    let _members = membership_lock();
    let gone: Vec<String> = before.iter().filter(|m| !after.contains(m)).cloned().collect();
    if !gone.is_empty() {
        // An outside bot taken out of the room is no longer waited for.
        cancel_bot_turns(|t| t.lane.chat == room && gone.contains(&t.bot_id));
        let open = hub.store.open_conversations().unwrap_or_default();
        let mut dropped = DROPPED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for conv in open.iter().filter(|c| c.lane.chat == room) {
            dropped.entry(conv.id.clone()).or_default().extend(gone.iter().cloned());
        }
    }
    for id in after.iter().filter(|m| !before.contains(m)) {
        let Some(guest) = guest_member(hub, id) else { continue };
        // Until the point is stored the bot reads nothing of the room (`room_bot_floor`).
        let at = membership_notice(hub, room, &guest, "botJoined", None)
            .map_or_else(|| hub.store.newest_point(), |e| RoomPoint { seq: e.seq, rev: e.rev });
        if let Err(error) = hub.store.put_room_bot(room, id, at) {
            tracing::warn!(error = format!("{error:#}"), room, bot = id.as_str(), "couldn't store a bot's point");
        }
    }
    for id in before.iter().filter(|m| !after.contains(m)) {
        // A secret handed to or by a member who is out of the room ends with it, no undo.
        crate::cards::room_secret::end(hub, Some(room), Some(id.as_str()));
        // A bot revoked meanwhile said so when it went (`left_rooms`).
        let was_there = hub.store.drop_room_bot(room, id).unwrap_or(false);
        if let Some(guest) = hub.store.bot_guest(id).filter(|g| was_there && is_owners_active_bot(g)) {
            membership_notice(hub, room, &guest, "botLeft", Some("removed"));
        }
    }
}

/// An outside bot ended or left: one `botLeft` line in each room it was a member of, and its points go.
pub fn left_rooms(hub: &Hub, guest: &BotGuest, why: &str) {
    // Its secrets, in every room: gone with it. A fetch already in flight finds its row ended and answers nothing.
    crate::cards::room_secret::end(hub, None, Some(guest.bot_id.as_str()));
    for room in hub.store.rooms_of_bot(&guest.bot_id) {
        if hub.store.drop_room_bot(&room, &guest.bot_id).unwrap_or(false) {
            membership_notice(hub, &room, guest, "botLeft", Some(why));
        }
    }
}

/// The `seq` of the room's latest chat-visible line in `lane` (0 for none).
fn latest_message_seq(hub: &Hub, lane: &Lane) -> i64 {
    hub.store.messages_after(lane, 0, 1).ok().and_then(|m| m.last().map(|e| e.seq)).unwrap_or(0)
}

/// Whether `id` may be woken by the line at `trigger_seq` in room `room`: an agent always, an outside bot only when the
/// line came after it joined.
fn sees(hub: &Hub, room: &str, id: &str, trigger_seq: i64) -> bool {
    hub.store.bot_guest(id).is_none() || hub.store.room_bot_floor(room, id) < trigger_seq
}

/// What the wake carries: where to post and a cursor to read from, in words a bot with a shell can act on. Never a key,
/// and no text of the room itself: the bot reads that with `kith room read`.
fn wake_body(group: &BotConfig, conv: &Conversation, key: &str, generation: i64, since: i64) -> Value {
    let (room, id, epoch) = (&conv.lane.chat, &conv.id, conv.epoch);
    json!({
        "room": room, "conversation": id, "epoch": epoch, "turnKey": key, "gen": generation, "since": since,
        "text": format!(
            "It is your turn in the Kith room \"{}\". Read what you missed: kith room read {room} --since {since}\n\
             Then reply once: kith room post {room} --conversation {id} --epoch {epoch} --turn-key {key} \"your reply\"\n\
             If you have nothing to add, post (pass). Run `kith room read` and `kith room post` only; this wake is for this turn alone.",
            group.name
        ),
    })
}

/// The wake command (`kith-send-to`, beside kith-auth), tests point at a stub.
#[cfg(test)]
pub(crate) static TEST_SEND_TO: Mutex<Option<PathBuf>> = Mutex::new(None);

async fn send_to_bin() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(b) = TEST_SEND_TO.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
        return Some(b);
    }
    let auth = crate::remote::account::bin().await?;
    Some(auth.with_file_name("kith-send-to")).filter(|p| p.is_file())
}

/// Pushes `body` through `kith send-to grok --profile <profile>`: the command holds the webhook URL and key (kith-auth
/// hands them to curl, never to an argument or a log), and the body goes in on stdin. True when it says the run started.
async fn wake(profile: &str, body: &Value) -> bool {
    use tokio::io::AsyncWriteExt;
    let Some(bin) = send_to_bin().await else {
        tracing::warn!("no kith-send-to beside kith-auth; the outside bot isn't woken");
        return false;
    };
    let spawned = tokio::process::Command::new(&bin)
        // The host has no KITH_AGENT; `serve` is its named kith-auth grant, which must list the wake profile.
        .args(["grok", "--for", "serve", "--body", "-", "--profile", profile, "--json"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn();
    let Ok(mut child) = spawned else { return false };
    if let Some(mut stdin) = child.stdin.take() {
        if stdin.write_all(body.to_string().as_bytes()).await.is_err() {
            return false;
        }
        // Closing it is what lets the command read the body to its end.
        drop(stdin);
    }
    let Ok(Ok(out)) = tokio::time::timeout(WAKE_LIMIT, child.wait_with_output()).await else { return false };
    let said = String::from_utf8_lossy(&out.stdout);
    let ok = out.status.success()
        && said.lines().rev().find_map(|l| serde_json::from_str::<Value>(l).ok()).is_some_and(|v| v["ok"] == true);
    if !ok {
        tracing::info!(status = ?out.status.code(), "the wake wasn't taken; the outside bot's turn passes");
    }
    ok
}

pub(crate) fn members(hub: &Hub, group: &BotConfig) -> Vec<BotConfig> {
    group
        .members
        .iter()
        .filter_map(|id| {
            // An outside bot is a member while it is the owner's and let in; it has a name and nothing else of a bot.
            if let Some(guest) = hub.store.bot_guest(id) {
                return is_owners_active_bot(&guest).then(|| outside_member(&guest));
            }
            hub.store.bot(id).ok().flatten().filter(|r| !r.deleted).map(|r| r.config)
        })
        .collect()
}

/// A bot guest as a room member: its name and a line saying it is outside, shown to the other members.
fn outside_member(guest: &BotGuest) -> BotConfig {
    let mut cfg: BotConfig = serde_json::from_value(json!({
        "id": guest.bot_id, "name": guest.name, "backend": "claude", "cwd": "/tmp",
        "description": "an outside agent (reads and posts through its own link)",
    }))
    .expect("a bare bot config");
    cfg.hidden = true;
    cfg
}

/// The lane's messages since a person last wrote there, that message included, that pick who answers in `conv`: person
/// messages, and lines tagged with `conv` and its epoch that aren't late. A reply to an older conversation (late, or
/// stored between the next message and its conversation opening) and an untagged line wake nobody (C3).
fn since_last_user_message(hub: &Hub, conv: &Conversation) -> Result<Vec<Entry>> {
    let mut recent = hub.store.messages_after(&conv.lane, 0, HISTORY_LINES)?;
    recent.retain(|e| {
        is_person_message(e)
            || (e.data["conversation"] == conv.id.as_str() && e.data["epoch"] == conv.epoch && e.data["late"] != true)
    });
    let start = recent.iter().rposition(is_person_message).unwrap_or(0);
    Ok(recent[start..].to_vec())
}

/// Ways to @-mention a bot: its full name, without spaces, or its first word (lowercased).
fn handles(name: &str) -> Vec<String> {
    let lower = name.trim().to_lowercase();
    let mut out = vec![lower.clone(), lower.split_whitespace().collect::<String>()];
    if let Some(first) = lower.split_whitespace().next() {
        out.push(first.to_owned());
    }
    out.retain(|h| !h.is_empty());
    out.dedup();
    out
}

/// `@handle` in `text`, not followed by more of a Latin word (`@al` isn't `@alice`).
/// CJK names are often followed straight by the message, so only ASCII letters end a match early.
fn mentions(text: &str, handle: &str) -> bool {
    let lower = text.to_lowercase();
    let needle = format!("@{handle}");
    lower
        .match_indices(&needle)
        .any(|(i, _)| lower[i + needle.len()..].chars().next().is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_')))
}

/// The room lines `me` is shown as new in its next turn: since it last spoke, what this turn may read, and never a message
/// held for it (`room_hold`: the owner has not said yes to it yet).
fn new_lines(hub: &Hub, lane: &Lane, me: &BotConfig, basis: &RoomBasis, stays: &[Stay]) -> Result<Vec<Entry>> {
    let seen = hub.store.last_spoke(lane, &me.id);
    Ok(readable_for(hub, basis, stays, &me.id, hub.store.messages_after(lane, seen, HISTORY_LINES)?))
}

/// Whose turn the next turn of `me` is (`room_author`): the owner's at owner level, else from what it will be shown.
fn turn_author(hub: &Hub, conv: &Conversation, me: &BotConfig, basis: &RoomBasis, stays: &[Stay]) -> String {
    if basis.level() != Level::Room {
        return OWNER.to_owned();
    }
    let lines = new_lines(hub, &conv.lane, me, basis, stays).unwrap_or_default();
    let room_person = super::room_turn::room_person_id(&conv.lane.chat, basis.join_gen);
    let marked = room_author::marked(&hub.store, &me.id, &room_person);
    room_author::author_of(&lines, &conv.opened_by, marked.as_deref())
}

/// Of the members `ids` queued to answer, those whose turn may start. A turn that is a person's needs her to hold the agent
/// (given, or allowed in this room); one she may not start is held for the owner when `hold` (and her message is in
/// `trigger`), and dropped otherwise. The owner's own turns and outside bots always pass.
#[allow(clippy::too_many_arguments, reason = "the step's whole view of the room")]
async fn runnable(
    hub: &Hub,
    conv: &Conversation,
    group: &BotConfig,
    members: &[BotConfig],
    basis: &RoomBasis,
    stays: &[Stay],
    ids: Vec<String>,
    trigger: &[Entry],
    hold: bool,
) -> Vec<String> {
    if basis.level() != Level::Room {
        return ids;
    }
    let mut out = Vec::new();
    for id in ids {
        let Some(m) = members.iter().find(|m| m.id == id).filter(|m| guest_member(hub, &m.id).is_none()) else {
            out.push(id);
            continue;
        };
        let author = turn_author(hub, conv, m, basis, stays);
        let (Some(agent), true) = (m.hq_agent.as_deref(), author != OWNER) else {
            out.push(id);
            continue;
        };
        if room_access::standing(&author, agent, &group.id).await.is_some_and(room_access::Standing::may_run) {
            out.push(id);
        } else if hold {
            let mine: Vec<String> = trigger
                .iter()
                .filter(|e| room_author::person_of(e) == Some(author.as_str()))
                .map(|e| e.id.clone())
                .collect();
            if !mine.is_empty() {
                room_hold::hold(hub, group, m, &author, &mine, basis.room_gen).await;
            }
        }
    }
    out
}

/// The owner said yes to a hold: ONE turn of the agent bot `bot_id` on the messages held for it, as `author`'s turn. Under the
/// membership lock it checks the room is as it was (`room_gen`) and the person still has their stay (under any of `ids`);
/// `false` when not. It never opens a conversation: that would end the one the owner may be in.
pub fn run_held(
    hub: &Hub,
    room: &str,
    bot_id: &str,
    author: &str,
    ids: &[String],
    room_gen: i64,
    held: &[String],
) -> Result<bool> {
    let _members = membership_lock();
    if hub.store.room_gen(room) != room_gen || hub.store.room_open_stay(room, ids).is_none() {
        return Ok(false);
    }
    let Some(group) = hub.store.bot(room)?.filter(|r| !r.deleted).map(|r| r.config) else { bail!("no such room") };
    let members = members(hub, &group);
    let Some(agent) = members.iter().find(|m| m.id == bot_id) else { bail!("that agent isn't in this room any more") };
    let (basis, stays) = (RoomBasis::read_held(&hub.store, room), hub.store.room_stays(room));
    let lane = Lane::main(room);
    // Her messages are shown to it now.
    for id in held {
        if let Some(mut e) = hub.store.entry(id) {
            let kept: Vec<Value> =
                e.data["heldFor"].as_array().into_iter().flatten().filter(|b| *b != bot_id).cloned().collect();
            e.data["heldFor"] = Value::Array(kept);
            hub.set_entry(id, &e.data);
        }
    }
    let prompt = member_prompt(hub, &group, &members, agent, &lane, &basis, &stays)?;
    room_author::mark(&hub.store, bot_id, &super::room_turn::room_person_id(room, basis.join_gen), author);
    let (reply, answer) = oneshot::channel();
    let epoch = hub.store.lane_epoch(&lane);
    let turn = GroupTurn {
        lane,
        prompt,
        epoch,
        conversation: None,
        basis: Some(basis),
        author: author.to_owned(),
        reply,
        routine: None,
    };
    hub.send_cmd(bot_id, Cmd::Group(turn))?;
    // The turn is skipped once nobody holds its reply, so something has to.
    tokio::spawn(async move {
        let _ = tokio::time::timeout(ASK_TIMEOUT, answer).await;
    });
    Ok(true)
}

pub(crate) fn member_prompt(
    hub: &Hub,
    group: &BotConfig,
    members: &[BotConfig],
    me: &BotConfig,
    lane: &Lane,
    basis: &RoomBasis,
    stays: &[Stay],
) -> Result<String> {
    let peers: Vec<&BotConfig> = members.iter().filter(|m| m.id != me.id).collect();
    let peer_names = if peers.is_empty() {
        "just the user".to_owned()
    } else {
        peers.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")
    };
    let about = group.description.trim();
    let room = if about.is_empty() { format!("\"{}\"", group.name) } else { format!("\"{}\" — {about}", group.name) };
    // With people in the room every line says who wrote it (`room_labels`); with none the prompt is the owner's own.
    let labels = Labels::of(hub, basis, stays);
    let with = match &labels {
        None => format!("the user and {peer_names}"),
        Some(_) if peers.is_empty() => "the owner and the people they invited".to_owned(),
        Some(_) => format!("the owner, the people they invited and {peer_names}"),
    };
    let mut out = vec![format!("You are {}, one participant in a group chat ({room}) with {with}.", me.name)];
    if !peers.is_empty() {
        out.push("Other participants in the room:".into());
        for p in &peers {
            let about =
                if p.description.trim().is_empty() { String::new() } else { format!(" ({})", p.description.trim()) };
            out.push(format!("- {}{about}", p.name));
        }
    }
    out.push(format!(
        "You have your full toolkit here. Do the work first, then answer: your final reply of this turn is \
         the one written message the room sees, and a file you send with send_file shows there too. Keep it short and conversational. @-mention another participant only \
         when you need them to act. If you have nothing new worth adding, reply exactly \"{PASS}\". Never \
         reveal private one-on-one context."
    ));
    if labels.is_some() {
        out.push(room_labels::NOTE.to_owned());
    }
    out.push(String::new());

    let seen = hub.store.last_spoke(lane, &me.id);
    // The folders the launch leaves out for being too old (`hq::split_room_files`); none at owner level.
    let too_old: HashSet<PathBuf> =
        crate::agent::hq::split_room_files(&hub.store, Some(basis), &me.id).too_old.into_iter().collect();
    let mut lines: Vec<String> = vec![];
    let mut header = format!("[Group chat: \"{}\" - with {peer_names}]", group.name);
    if let Some(root) = lane.thread.as_deref().and_then(|r| hub.store.entry(r)) {
        header = format!("[Group chat: \"{}\", in a thread - with {peer_names}]", group.name);
        if seen == 0 && !readable(hub, basis, stays, vec![root.clone()]).is_empty() {
            lines.push(format!("(thread started on) {}", line(hub, group, &root, me, &too_old, labels.as_ref())));
        }
    }
    // Only what this turn may read: with people in the room, what every one of them can see; at owner level, nothing
    // written while any person was there (rule 3).
    for e in new_lines(hub, lane, me, basis, stays)? {
        lines.push(line(hub, group, &e, me, &too_old, labels.as_ref()));
    }
    out.push(header);
    // A secret handed to this agent here: its id and how to use it, never the value.
    out.extend(crate::cards::room_secret::prompt_lines(hub, &group.id, &me.id));
    if lines.is_empty() {
        out.push("No new messages in the room since your last turn.".into());
    } else {
        out.push("New messages in the room (oldest first):".into());
        out.extend(lines);
    }
    if !too_old.is_empty() {
        out.push(too_old_note().to_owned());
    }
    out.push(String::new());
    out.push(format!(
        "It's your turn, {}. Reply to the room if you have something worth adding, or reply exactly \"{PASS}\" if you don't.",
        me.name
    ));
    Ok(out.join("\n"))
}

/// What a run is told when some of the chat's files were left out of what it may open, so it can say why.
pub(crate) fn too_old_note() -> &'static str {
    "Only the newest files of this chat can be opened here; older ones can't. If you are asked for one of those, say \
     \"that file is too old to open here\"."
}

/// One entry as a member reads it. A file in a `too_old` folder is named without its path, and so is an agent's file that
/// no run is given to read. The paths go after the [`LINE_CHARS`] cut. `labels` is set for a room with people: the line
/// then starts with who wrote it, and its further lines are indented (`room_labels`).
pub(crate) fn line(
    hub: &Hub,
    group: &BotConfig,
    e: &Entry,
    me: &BotConfig,
    too_old: &HashSet<PathBuf>,
    labels: Option<&Labels>,
) -> String {
    let text = e.data["text"].as_str().unwrap_or_default();
    // An unsent message (its content is gone from the row) is told as such: a turn that has not read it yet never will.
    if e.data["status"] == "unsent" {
        return "(a message was unsent)".to_owned();
    }
    if let Some(bot) = e.data["sender"]["botId"].as_str().filter(|_| e.kind == EntryKind::User.as_str()) {
        // A bot guest's ask is its own voice in the room, not the user's.
        let name = e.data["sender"]["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(bot);
        return match labels {
            None => format!("{name} (bot guest): {text}"),
            Some(_) => room_labels::bot_guest(name, text),
        };
    }
    if e.kind == EntryKind::User.as_str() {
        let root = crate::chat::uploads::root(group);
        let files: Vec<_> = e.data["attachments"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| crate::chat::uploads::path_of(&root, a))
            .map(|path| match (path.parent(), path.file_name()) {
                (Some(dir), Some(name)) if too_old.contains(dir) => {
                    PathBuf::from(format!("{}: too old to open here", name.to_string_lossy()))
                }
                _ => path,
            })
            .collect();
        let files = if files.is_empty() { String::new() } else { crate::chat::uploads::prompt_suffix(&files) };
        return match labels {
            None => format!("User: {text}{files}"),
            Some(l) => l.said(&hub.store, &e.data, &format!("{text}{files}")),
        };
    }
    let author = e.data["author"].as_str().unwrap_or_default();
    let text = crate::agent::acp::truncate(text, LINE_CHARS);
    let files = sent_files(group, e, too_old);
    let you = author == me.id;
    let name = if you { me.name.clone() } else { hub.bot_name(author) };
    if labels.is_some() {
        room_labels::agent(&name, you, &format!("{text}{files}"))
    } else if you {
        format!("{name} (you): {text}{files}")
    } else {
        format!("{name}: {text}{files}")
    }
}

/// The files of a finished agent message (`send_file`), its own agent's too, as [`line`] names them.
fn sent_files(group: &BotConfig, e: &Entry, too_old: &HashSet<PathBuf>) -> String {
    use crate::chat::files;
    if e.kind != EntryKind::Agent.as_str() || e.data["final"] != true {
        return String::new();
    }
    let root = files::root(&group.id);
    let named: Vec<PathBuf> = e.data["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|meta| serde_json::from_value::<files::SharedFile>(meta.clone()).ok())
        .map(|meta| {
            let note = |why: &str| PathBuf::from(format!("{}: {why}", files::stored_name(&meta.name)));
            if files::path(&root, &meta.id).is_ok_and(|dir| too_old.contains(&dir)) {
                note("too old to open here")
            } else {
                files::folder_file(&root, &meta).unwrap_or_else(|| note("can't be opened here"))
            }
        })
        .collect();
    if named.is_empty() { String::new() } else { crate::chat::uploads::prompt_suffix(&named) }
}

/// A member's final text is a pass (the room doesn't see it).
pub fn is_pass(text: &str) -> bool {
    let t = text.trim().trim_matches(|c: char| c == '"' || c == '.' || c == '*').to_lowercase();
    t.is_empty() || t == PASS || t == "pass"
}

// Fake `kith` shell scripts and chmod: Unix-only until retire-python P1-12 (no Windows kernel launcher before it).
#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;
    use serde_json::json;

    fn bot(id: &str, name: &str) -> BotConfig {
        serde_json::from_value(json!({"id": id, "name": name, "backend": "claude", "cwd": "/tmp"})).expect("valid bot")
    }

    fn said(text: &str) -> Entry {
        Entry {
            id: "e".into(),
            seq: 1,
            bot_id: "g".into(),
            thread_id: None,
            rev: 1,
            kind: "user".into(),
            turn: 1,
            data: json!({"text": text}),
            created_at: 0,
            updated_at: 0,
            topic_id: None,
            aside: false,
        }
    }

    #[tokio::test]
    async fn a_bot_guests_entry_does_not_reset_since_the_last_user_message() {
        let room = Room::new();
        let main = Lane::main(&room.group);
        let hub = &room.hub;
        let user = hub.add_entry(&main, EntryKind::User, 1, &json!({"text": "hello"})).unwrap();
        hub.add_entry(&main, EntryKind::Agent, 2, &json!({"text": "hi", "author": "a"})).unwrap();
        let guest = json!({"text": "psst", "sender": {"botId": room.bg.as_str(), "name": "Grok"}});
        let ask = hub.add_entry(&main, EntryKind::User, 3, &guest).unwrap();
        let conv = hub.store.open_conversation(&main, 3, "owner").unwrap();
        let since = since_last_user_message(hub, &conv).unwrap();
        assert_eq!(since.first().map(|e| e.id.clone()), Some(user.id), "the guest's ask is not the user's message");
        assert_eq!(
            line(
                hub,
                &hub.store.bot(&room.group).unwrap().unwrap().config,
                &ask,
                &bot("a", "Alice"),
                &HashSet::new(),
                None
            ),
            "Grok (bot guest): psst"
        );
        room.shutdown().await;
    }

    #[tokio::test]
    async fn only_person_messages_and_this_conversations_lines_pick_who_answers() {
        let room = Room::new();
        let main = Lane::main(&room.group);
        let hub = &room.hub;
        let older = hub.store.open_conversation(&main, 3, "owner").unwrap();
        hub.add_entry(&main, EntryKind::User, 1, &json!({"text": "@a start"})).unwrap();
        // The next person message is stored; a reply to the older conversation lands before the newer one opens (send
        // stores the message, then start opens the conversation), so nothing marked it late.
        hub.add_entry(&main, EntryKind::User, 2, &json!({"text": "@a go on"})).unwrap();
        let stray =
            json!({"text": "@b look", "author": "a", "final": true, "conversation": older.id, "epoch": older.epoch});
        hub.add_entry(&main, EntryKind::Agent, 2, &stray).unwrap();
        let conv = hub.store.open_conversation(&main, 3, "owner").unwrap();
        // An outside bot's post naming this conversation but another epoch is not this conversation's line either.
        let guest = json!({"text": "@b me too", "sender": {"botId": room.bg.as_str()}, "conversation": conv.id,
            "epoch": conv.epoch + 1});
        hub.add_entry(&main, EntryKind::User, 3, &guest).unwrap();
        let members = [bot("a", "a"), bot("b", "b")];
        let who = |since: &[Entry]| -> Vec<String> {
            responders(&members, since, false).into_iter().map(|m| m.id.clone()).collect()
        };
        assert_eq!(who(&since_last_user_message(hub, &conv).unwrap()), ["a"], "the stray @b wakes nobody");
        // A reply of this conversation does pick who answers next.
        let own =
            json!({"text": "@b your turn", "author": "a", "final": true, "conversation": conv.id, "epoch": conv.epoch});
        hub.add_entry(&main, EntryKind::Agent, 3, &own).unwrap();
        assert_eq!(who(&since_last_user_message(hub, &conv).unwrap()), ["a", "b"]);
        room.shutdown().await;
    }

    /// An upload folder of `group` holding `name`: its id.
    fn attach(group: &BotConfig, name: &str) -> String {
        use crate::chat::uploads;
        let id = uuid::Uuid::new_v4().to_string();
        uploads::append(&uploads::root(group), &id, name, 0, b"x", true, uploads::Uploader::Owner).unwrap();
        id
    }

    /// The prompt of a turn with a person, whose newest join is 10, in a room where an owner message stamped `old_at`
    /// carries `old.txt` and a later one carries `newer` more files; with it, `old.txt`'s path.
    fn prompt_with_files(room: &Room, old_at: i64, newer: usize) -> (String, String) {
        let hub = &room.hub;
        let group = hub.store.bot(&room.group).unwrap().unwrap().config;
        let lane = Lane::main(&room.group);
        let say = |files: &[(String, &str)], origin: i64| {
            let files: Vec<_> = files.iter().map(|(id, name)| json!({"id": id, "name": name, "size": 1})).collect();
            let data = json!({"text": "t", "attachments": files});
            hub.store.insert_entry_from_gen(&lane, EntryKind::User, 1, &data, 1, origin).unwrap();
        };
        let old = attach(&group, "old.txt");
        say(&[(old.clone(), "old.txt")], old_at);
        let files: Vec<_> = (0..newer).map(|_| (attach(&group, "new.txt"), "new.txt")).collect();
        say(&files, 10);
        let basis =
            RoomBasis { room: room.group.clone(), people: vec!["sam".into()], room_gen: 10, join_gen: 10, floor: 10 };
        let members = members(hub, &group);
        let prompt = member_prompt(hub, &group, &members, &members[0], &lane, &basis, &[]).unwrap();
        let path = crate::chat::uploads::root(&group).join(old).join("old.txt");
        (prompt, path.display().to_string())
    }

    #[tokio::test]
    async fn files_within_the_limit_are_all_named_by_path_with_no_note() {
        let room = Room::new();
        let (prompt, old) = prompt_with_files(&room, 10, crate::agent::hq::ROOM_FILES_MAX - 1);
        assert!(prompt.contains(&old), "{prompt}");
        assert!(!prompt.contains("too old"), "{prompt}");
        room.shutdown().await;
    }

    #[tokio::test]
    async fn a_file_past_the_limit_is_named_as_too_old_and_the_agent_is_told_what_to_say() {
        let room = Room::new();
        let (prompt, old) = prompt_with_files(&room, 10, crate::agent::hq::ROOM_FILES_MAX);
        assert!(!prompt.contains(&old), "{prompt}");
        assert!(prompt.contains("- old.txt: too old to open here"), "{prompt}");
        assert!(prompt.contains("say \"that file is too old to open here\""), "{prompt}");
        room.shutdown().await;
    }

    #[tokio::test]
    async fn a_file_the_person_is_not_shown_is_not_called_too_old() {
        let room = Room::new();
        let (prompt, _) = prompt_with_files(&room, 9, crate::agent::hq::ROOM_FILES_MAX);
        assert!(!prompt.contains("old.txt"), "{prompt}");
        assert!(!prompt.contains("too old"), "{prompt}");
        room.shutdown().await;
    }

    /// `author`'s file message in `lane`, stamped 10, as `send_file` leaves it: the entry and the files' paths. A `flat`
    /// one is kept as before files had folders.
    fn file_message(room: &Room, lane: &Lane, author: &str, names: &[&str], flat: bool) -> (Entry, Vec<String>) {
        let base = crate::chat::files::root(&lane.chat);
        let (mut metas, mut paths) = (vec![], vec![]);
        for name in names {
            let id = uuid::Uuid::new_v4().to_string();
            let path = if flat { base.join(&id) } else { base.join(&id).join(name) };
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "x").unwrap();
            metas.push(json!({"id": id, "name": name, "size": 1, "sha256": "x"}));
            paths.push(path.display().to_string());
        }
        let text = format!("{} {}", names.join(", "), "long ".repeat(LINE_CHARS));
        let data = json!({"text": text, "final": true, "author": author, "files": metas});
        let entry = room.hub.store.insert_entry_from_gen(lane, EntryKind::Agent, 1, &data, 1, 10).unwrap();
        (entry, paths)
    }

    /// The prompt of `me`'s turn in `lane`, in a room with a person whose newest join is 10.
    fn prompt_of(room: &Room, lane: &Lane, me: usize) -> String {
        let hub = &room.hub;
        let group = hub.store.bot(&room.group).unwrap().unwrap().config;
        let basis =
            RoomBasis { room: room.group.clone(), people: vec!["sam".into()], room_gen: 10, join_gen: 10, floor: 10 };
        let members = members(hub, &group);
        member_prompt(hub, &group, &members, &members[me], lane, &basis, &[]).unwrap()
    }

    #[tokio::test]
    async fn an_agents_file_line_names_each_path_for_its_sender_and_for_an_agent_mentioned_later() {
        let room = Room::new();
        let main = Lane::main(&room.group);
        let (_, paths) = file_message(&room, &main, "a", &["art.png", "notes.pdf"], false);
        let (_, old) = file_message(&room, &main, "a", &["before.png"], true);
        let ask = json!({"text": "@b make it warmer"});
        room.hub.store.insert_entry_from_gen(&main, EntryKind::User, 2, &ask, 2, 10).unwrap();
        for me in [0, 1] {
            let prompt = prompt_of(&room, &main, me);
            for path in &paths {
                assert!(prompt.contains(&format!("- {path}")), "{me}: {prompt}");
            }
            assert!(prompt.contains("- before.png: can't be opened here"), "{me}: {prompt}");
            assert!(!prompt.contains(&old[0]), "{me}: {prompt}");
        }
        room.shutdown().await;
    }

    #[tokio::test]
    async fn a_thread_on_a_file_message_names_its_path() {
        let room = Room::new();
        let (entry, paths) = file_message(&room, &Lane::main(&room.group), "a", &["art.png"], false);
        let thread = Lane { chat: room.group.clone(), thread: Some(entry.id) };
        let prompt = prompt_of(&room, &thread, 1);
        assert!(prompt.contains("(thread started on) "), "{prompt}");
        assert!(prompt.contains(&format!("- {}", paths[0])), "{prompt}");
        room.shutdown().await;
    }

    #[tokio::test]
    async fn an_agent_file_past_the_limit_is_named_as_too_old() {
        let room = Room::new();
        let main = Lane::main(&room.group);
        let (_, old) = file_message(&room, &main, "a", &["old.png"], false);
        let newer = vec!["new.png"; crate::agent::hq::ROOM_FILES_MAX];
        file_message(&room, &main, "a", &newer, false);
        let prompt = prompt_of(&room, &main, 1);
        assert!(prompt.contains("- old.png: too old to open here"), "{prompt}");
        assert!(!prompt.contains(&old[0]), "{prompt}");
        assert!(prompt.contains("say \"that file is too old to open here\""), "{prompt}");
        room.shutdown().await;
    }

    #[test]
    fn mentions_pick_responders_and_no_mention_means_everyone() {
        let members = [bot("a", "Alice Chen"), bot("b", "Bob"), bot("c", "尼采課")];
        let ids = |m: &[BotConfig], text: &str| -> Vec<String> {
            responders(m, &[said(text)], false).into_iter().map(|b| b.id.clone()).collect()
        };
        assert_eq!(ids(&members, "hi all"), ["a", "b", "c"]);
        assert_eq!(ids(&members, "@bob can you look"), ["b"]);
        assert_eq!(ids(&members, "@alicechen and @Alice"), ["a"]);
        assert_eq!(ids(&members, "@尼采課幫我整理"), ["c"], "CJK names can run into the message");
        assert_eq!(ids(&members, "@bobby?"), ["a", "b", "c"], "a longer word isn't a mention");
        assert_eq!(ids(&members, "@all go"), ["a", "b", "c"]);
    }

    use crate::api::devices::Caller;
    use crate::hub::BotStatus;
    use crate::remote::push;
    use std::time::Duration;

    /// A host with kith agents `a` and `b` (a stand-in kernel, the scripted fixture agent) and a group of both.
    struct Room {
        /// The stand-in kernel is the process's one (`hq::TEST_KERNEL_BIN`): held for the test, as the api rig does.
        _one: tokio::sync::MutexGuard<'static, ()>,
        hub: Arc<Hub>,
        dir: PathBuf,
        group: String,
        /// The outside bot's id: its own per room, because `turns()` is process-wide and ending or revoking a bot
        /// cancels the waiting turns of that id in every test running beside this one.
        bg: String,
    }

    impl Room {
        fn new() -> Self {
            // Another test may hold the kernel (each test has its own runtime, so waiting on this thread is fine).
            let one = loop {
                match crate::remote::account::ONE_AT_A_TIME.try_lock() {
                    Ok(guard) => break guard,
                    Err(_) => std::thread::sleep(Duration::from_millis(20)),
                }
            };
            *crate::agent::hq::TEST_KERNEL_BIN.lock().unwrap() =
                Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/kernel_agents.py"));
            let dir = std::env::temp_dir().join(format!("kith-group-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            // A bot guest's ask is checked against its owner's grants (kith-auth); here it holds every agent.
            let auth = dir.join("kith-auth");
            std::fs::write(&auth, "#!/bin/sh\necho '{\"allowed\": true, \"owner\": false}'\n").unwrap();
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&auth, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            *crate::remote::account::TEST_BIN.lock().unwrap() = Some(auth);
            let store = Store::open(&dir.join("test.db")).unwrap();
            let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/team_agent.py");
            for id in ["a", "b"] {
                let cwd = dir.join(id);
                std::fs::create_dir_all(&cwd).unwrap();
                // The stand-in kernel puts an agent named `<test folder>.<id>` in `<tmp>/<test folder>/<id>`.
                let name = format!("{}.{id}", dir.file_name().unwrap().to_string_lossy());
                let cfg: BotConfig = serde_json::from_value(json!({
                    "id": id, "name": id, "backend": "fixture", "cwd": cwd, "tasks": false, "hqAgent": name,
                    "command": crate::shell::python(&agent), "notify": false,
                }))
                .unwrap();
                store.save_bot(&cfg).unwrap();
            }
            let hub = Hub::new(
                store,
                "test-host".into(),
                crate::remote::identity::Identity::load_or_create(&dir).unwrap(),
                "test-token".into(),
                19222,
            );
            hub.start().unwrap();
            let group = hub
                .create_bot(
                    serde_json::from_value(
                        json!({"id": "", "kind": "group", "name": "Crew", "description": "Ship the release", "members": ["a", "b", "a"]}),
                    )
                    .unwrap(),
                )
                .unwrap();
            let group = group["id"].as_str().unwrap().to_owned();
            Self { _one: one, hub, dir, group, bg: format!("bg-{}", uuid::Uuid::new_v4()) }
        }

        async fn send(&self, text: &str, thread: Option<&str>) -> Entry {
            let sent = crate::api::dispatch(
                &self.hub,
                &Caller::Local,
                "send",
                json!({"botId": self.group, "text": text, "threadId": thread}),
            )
            .await
            .unwrap();
            serde_json::from_value::<Value>(sent["entry"].clone())
                .ok()
                .and_then(|e| self.hub.store.entry(e["id"].as_str()?))
                .unwrap()
        }

        fn replies(&self, lane: &Lane) -> Vec<(String, String)> {
            self.hub
                .store
                .messages_after(lane, 0, 100)
                .unwrap()
                .into_iter()
                .filter(|e| e.kind == "agent")
                .map(|e| (e.data["author"].as_str().unwrap().to_owned(), e.data["text"].as_str().unwrap().to_owned()))
                .collect()
        }

        async fn settle(&self) {
            tokio::time::timeout(Duration::from_secs(10), async {
                loop {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    let idle = ["a", "b"].iter().all(|b| self.hub.bot_runtime(b).status == BotStatus::Idle);
                    if idle && self.hub.bots_json(0).unwrap().iter().all(|b| b["status"] == "idle") {
                        break;
                    }
                }
            })
            .await
            .expect("room settles");
        }

        async fn shutdown(self) {
            self.hub.shutdown().await;
            let _ = std::fs::remove_dir_all(&self.dir);
            *crate::agent::hq::TEST_KERNEL_BIN.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
            *crate::remote::account::TEST_BIN.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        }
    }

    #[tokio::test]
    async fn room_turns_follow_mentions_and_end_when_everyone_passes() {
        let room = Room::new();
        let row = room.hub.store.bot(&room.group).unwrap().unwrap();
        assert_eq!(row.config.members, ["a", "b"], "members are deduplicated");
        let again = room
            .hub
            .create_bot(
                serde_json::from_value(json!({"id": "", "kind": "group", "name": "Dup", "members": ["b", "a"]}))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(again["id"], room.group, "the same bots reopen their group");

        let main = Lane::main(&room.group);
        room.send("hello everyone", None).await;
        room.settle().await;
        // `a` answers the user; `b` then sees a bot spoke last and passes; round two is all passes.
        assert_eq!(room.replies(&main), [("a".to_owned(), "reply: group".to_owned())]);

        room.send("@b your turn", None).await;
        room.settle().await;
        assert_eq!(room.replies(&main).last().unwrap().0, "b", "only the mentioned bot answers");
        assert_eq!(room.replies(&main).len(), 2);
        let listed = room.hub.bot_value_for_test(&room.group);
        assert_eq!(listed["lastMessage"], "b: reply: group");
        let prompts = std::fs::read_to_string(room.dir.join("a/prompts.jsonl")).unwrap();
        assert!(
            prompts.contains("Ship the release) with the user"),
            "members are told what the room is for: {prompts}"
        );
        // The members' own chats stay private: the room's entries live in the group.
        assert!(room.hub.store.messages_after(&Lane::main("a"), 0, 100).unwrap().is_empty());
        room.shutdown().await;
    }

    #[tokio::test]
    async fn threads_stay_out_of_the_main_chat_and_summarize_on_their_root() {
        let room = Room::new();
        // Each time `a` answers and `b` then passes: two member turns.
        let first = room.send("@a start here", None).await;
        room.settle_after(2).await;
        room.send("@a in the thread", Some(&first.id)).await;
        room.settle_after(4).await;
        let thread = Lane::in_thread(&room.group, &first.id);
        assert_eq!(room.replies(&thread).len(), 1);
        assert_eq!(room.replies(&Lane::main(&room.group)).len(), 1, "the thread's reply isn't in the main chat");
        let summary = room.hub.store.entry(&first.id).unwrap().data["thread"].clone();
        assert_eq!(summary["count"], 2);
        assert_eq!(summary["authors"], json!(["user", "a"]));

        // Threads are read on their own (Slack's): reading the main chat leaves the thread's reply unread.
        let unread = || room.hub.bot_value_for_test(&room.group)["unread"].as_i64().unwrap();
        assert_eq!(summary["unread"], 1);
        assert_eq!(unread(), 2, "the main chat's reply and the thread's");
        let mark = |b: Value| crate::api::dispatch(&room.hub, &Caller::Local, "markRead", b);
        mark(json!({"botId": room.group})).await.unwrap();
        assert_eq!(unread(), 1);
        mark(json!({"botId": room.group, "threadId": first.id})).await.unwrap();
        assert_eq!(unread(), 0);
        assert_eq!(room.hub.store.entry(&first.id).unwrap().data["thread"]["unread"], 0);
        assert!(mark(json!({"botId": "a", "threadId": first.id})).await.is_err(), "a thread of another chat");

        // Reactions toggle, and reacting to a read message doesn't make it unread.
        let reply = room.hub.store.messages_after(&Lane::main(&room.group), 0, 100).unwrap();
        let reply = reply.iter().find(|e| e.kind == "agent" && e.data["final"] == true).unwrap();
        let react = |emoji: &str| {
            crate::api::dispatch(&room.hub, &Caller::Local, "react", json!({"entryId": reply.id, "emoji": emoji}))
        };
        react("👍").await.unwrap();
        let reacted = react("✅").await.unwrap();
        assert_eq!(reacted["entry"]["data"]["reactions"], json!(["👍", "✅"]));
        assert_eq!(unread(), 0);
        let undone = react("👍").await.unwrap();
        assert_eq!(undone["entry"]["data"]["reactions"], json!(["✅"]));
        assert!(react("hi").await.is_err(), "only emoji");

        // A thread in a bot's own chat gets a session of its own, told where it branched off.
        let dm = crate::api::dispatch(&room.hub, &Caller::Local, "send", json!({"botId": "b", "text": "main"}))
            .await
            .unwrap();
        room.settle_after(5).await;
        let dm_root = dm["entry"]["id"].as_str().unwrap().to_owned();
        crate::api::dispatch(
            &room.hub,
            &Caller::Local,
            "send",
            json!({"botId": "b", "text": "aside", "threadId": dm_root}),
        )
        .await
        .unwrap();
        room.settle_after(6).await;
        let prompts = std::fs::read_to_string(room.dir.join("b/prompts.jsonl")).unwrap();
        assert!(prompts.lines().last().unwrap().contains("[Thread]"), "{prompts}");
        let replies = room.hub.store.thread("b", &dm_root, 10).unwrap();
        assert_eq!(replies.iter().filter(|e| e.data["final"] == true).count(), 1);
        assert!(
            crate::api::dispatch(
                &room.hub,
                &Caller::Local,
                "send",
                json!({"botId": "b", "text": "x", "threadId": replies[0].id})
            )
            .await
            .is_err(),
            "threads are flat"
        );
        room.shutdown().await;
    }

    #[tokio::test]
    async fn stop_ends_the_room_turn_before_the_next_speaker() {
        let room = Room::new();
        room.send("BLOCK everyone look", None).await;
        let hub = room.hub.clone();
        tokio::time::timeout(Duration::from_secs(10), async {
            while hub.bot_runtime("a").status != BotStatus::Working {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("a starts");
        crate::api::dispatch(&room.hub, &Caller::Local, "stop", json!({"botId": room.group})).await.unwrap();
        room.settle().await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(!room.dir.join("b/prompts.jsonl").exists(), "b never got a turn after Stop");
        assert!(room.replies(&Lane::main(&room.group)).iter().all(|(_, t)| t != "reply: group"));
        let conv = &room.conversations()[0];
        assert_eq!((conv.state, conv.epoch), (ConvState::Stopped, 2), "stop ends the conversation and moves the epoch");
        assert_eq!(room.hub.store.lane_epoch(&Lane::main(&room.group)), 2);
        room.shutdown().await;
    }

    impl Room {
        /// Member turns the fixture agents ran (one prompt line each).
        fn member_turns(&self) -> usize {
            ["a", "b"]
                .iter()
                .map(|id| {
                    std::fs::read_to_string(self.dir.join(id).join("prompts.jsonl")).map_or(0, |p| p.lines().count())
                })
                .sum()
        }

        /// `settle`, once the members have started `turns` turns in all: a turn that hasn't started yet leaves every
        /// bot idle, so `settle` alone can return before it runs.
        async fn settle_after(&self, turns: usize) {
            tokio::time::timeout(Duration::from_secs(10), async {
                while self.member_turns() < turns {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            })
            .await
            .expect("the turns start");
            self.settle().await;
        }

        fn conversations(&self) -> Vec<Conversation> {
            self.hub.store.conversations_of(&self.group).unwrap()
        }

        /// Waits until the lane's newest conversation is no longer open.
        async fn closed(&self) -> Conversation {
            tokio::time::timeout(Duration::from_secs(20), async {
                loop {
                    if let Some(c) = self.conversations().last().filter(|c| c.state != ConvState::Open) {
                        return c.clone();
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            })
            .await
            .expect("the conversation closes")
        }
    }

    impl Room {
        /// `a`, at work in a turn that waits for its `release` file, sends `names` to the room with `send_file`.
        async fn a_sends_files_mid_turn(&self, names: &[&str]) {
            tokio::time::timeout(Duration::from_secs(10), async {
                while std::fs::read_to_string(self.dir.join("a/prompts.jsonl")).is_err() {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            })
            .await
            .expect("a starts");
            let paths = names
                .iter()
                .map(|name| {
                    let path = self.dir.join("a").join(name);
                    std::fs::write(&path, "pdf").unwrap();
                    path.to_string_lossy().into_owned()
                })
                .collect();
            let (reply, sent) = oneshot::channel();
            let actor = crate::agent::bot::actor_key("a", &Lane::main(&self.group));
            let cancelled = Arc::default();
            self.hub.send_to_actor(&actor, Cmd::SendFile { paths, name: None, cancelled, reply }).unwrap();
            sent.await.unwrap().unwrap();
            std::fs::write(self.dir.join("a/release"), "").unwrap();
        }
    }

    /// The file message is the agent's, in the room, and is no turn's answer: it wakes nobody, `@b.pdf` mentions nobody,
    /// the turn that wrote no words still counts and is pushed, and the next turn is still shown the person's message.
    #[tokio::test]
    async fn a_file_sent_in_a_room_mentions_nobody_and_a_turn_of_files_alone_still_pushes() {
        let room = Room::new();
        let main = Lane::main(&room.group);
        room.send("@a BLOCK SILENT draw it", None).await;
        room.a_sends_files_mid_turn(&["@b.pdf", "@all.pdf"]).await;
        let conv = room.closed().await;
        room.settle().await;

        let entries = room.hub.store.messages_after(&main, 0, 100).unwrap();
        let file = entries.iter().find(|e| e.data["files"].is_array()).expect("the file message");
        assert_eq!((file.data["author"].as_str(), file.data["final"].as_bool()), (Some("a"), Some(true)));
        assert_eq!(file.data["conversation"], conv.id.as_str());
        for absent in ["epoch", "late", "routine"] {
            assert!(file.data.get(absent).is_none(), "{absent}: {}", file.data);
        }
        assert!(room.hub.store.origin_gen(&file.id).is_some(), "stamped with the turn's gen");
        assert!(!room.dir.join("b/prompts.jsonl").exists(), "nobody is woken by a file's name");
        let body = format!("\n{}", file.data["text"].as_str().unwrap());
        let pushed = push::SENT.lock().unwrap().iter().any(|sent| sent.ends_with(&body));
        assert!(pushed, "a turn of files alone is pushed");
        assert_eq!(room.hub.store.last_spoke(&main, "a"), 0, "a file is no reply: the message is shown again");
        room.shutdown().await;
    }

    /// A group routine's run that only sends a file has no answer: the file is not stamped or taken as one.
    #[tokio::test]
    async fn a_routines_file_is_not_taken_as_the_runs_answer() {
        let room = Room::new();
        let agent = room.hub.store.bot("a").unwrap().unwrap().config.hq_agent.unwrap();
        let call = |method: &'static str, b: Value| {
            let hub = room.hub.clone();
            async move { crate::api::dispatch(&hub, &Caller::Local, method, b).await.unwrap() }
        };
        call("setRoomRole", json!({"room": room.group, "role": "Writer", "agent": agent})).await;
        let saved = call(
            "roomRoutineSave",
            json!({"room": room.group, "role": "writer", "name": "Draw", "task": "BLOCK SILENT draw",
                   "schedule": {"cron": "0 9 * * *"}}),
        )
        .await;
        let id = saved["routine"]["id"].as_str().unwrap().to_owned();
        call("roomRoutine", json!({"room": room.group, "id": id, "op": "run"})).await;
        room.a_sends_files_mid_turn(&["plan.pdf"]).await;
        room.settle().await;

        let entries = room.hub.store.messages_after(&Lane::main(&room.group), 0, 100).unwrap();
        let file = entries.iter().find(|e| e.data["files"].is_array()).expect("the file message");
        assert!(file.data.get("routine").is_none(), "{}", file.data);
        let answered = entries.iter().any(|e| e.data["routine"].is_object());
        assert!(!answered, "no line claims to be the run's answer");
        room.shutdown().await;
    }

    #[tokio::test]
    async fn a_budget_of_three_stops_two_chatty_agents_at_three_member_turns() {
        let room = Room::new();
        crate::api::dispatch(
            &room.hub,
            &Caller::Local,
            "send",
            json!({"botId": room.group, "text": "CHATTY @all go", "budget": 3}),
        )
        .await
        .unwrap();
        let conv = room.closed().await;
        room.settle().await;
        assert_eq!((conv.budget, conv.left, conv.state), (3, 0, ConvState::Ended));
        assert_eq!(room.member_turns(), 3, "rounds count against the budget too");
        // A member with nothing new to answer passes, and the pass was charged too.
        assert!(room.replies(&Lane::main(&room.group)).len() <= 3);
        room.shutdown().await;
    }

    #[tokio::test]
    async fn a_plain_message_gets_the_default_budget_and_a_new_epoch_each_time() {
        let room = Room::new();
        room.send("hello everyone", None).await;
        let first = room.closed().await;
        assert_eq!((first.budget, first.epoch, first.opened_by.as_str()), (DEFAULT_BUDGET, 1, "owner"));
        assert!(first.left < first.budget, "passes are charged too");
        room.settle().await;
        room.send("again", None).await;
        let convs = room.conversations();
        assert_eq!(convs.iter().map(|c| c.epoch).collect::<Vec<_>>(), [1, 2], "the epoch only grows");
        assert_eq!(budget_of(Some(0)), 1);
        assert_eq!(budget_of(Some(5000)), MAX_BUDGET);
        room.shutdown().await;
    }

    #[tokio::test]
    async fn a_restart_resumes_the_open_conversation_without_charging_its_speaker_again() {
        let room = Room::new();
        let main = Lane::main(&room.group);
        // What a host that died after sending `a`'s turn (3 granted, 1 charged) left behind.
        room.hub.add_entry(&main, EntryKind::User, 1, &json!({"text": "CHATTY @all go", "status": "sent"})).unwrap();
        let conv = room.hub.store.open_conversation(&main, 3, "owner").unwrap();
        let queue = crate::store::RoomQueue {
            waiting: vec!["b".into()],
            current: Some("a".into()),
            round: 1,
            spoke: 0,
            ..Default::default()
        };
        assert!(room.hub.store.save_conversation(&conv.id, 2, &queue).unwrap());
        assert_eq!(room.member_turns(), 0);

        resume(&room.hub).unwrap();
        let done = room.closed().await;
        room.settle().await;
        assert_eq!((done.id.as_str(), done.left, done.state), (conv.id.as_str(), 0, ConvState::Ended));
        assert_eq!(room.member_turns(), 3, "the granted 3 turns were each run once, the interrupted one included");
        let first = std::fs::read_to_string(room.dir.join("a/prompts.jsonl")).unwrap();
        assert_eq!(first.lines().count(), 1, "the interrupted speaker went first");
        room.shutdown().await;
    }

    /// What a host that died with `a`'s turn in `step` left: the open conversation as in the test above, and a send record.
    fn cut_off_speaker(room: &Room, step: &str) -> Conversation {
        cut_off_speaker_saying(room, step, "CHATTY @all go")
    }

    fn cut_off_speaker_saying(room: &Room, step: &str, said: &str) -> Conversation {
        let main = Lane::main(&room.group);
        room.hub.add_entry(&main, EntryKind::User, 1, &json!({"text": said, "status": "sent"})).unwrap();
        let conv = room.hub.store.open_conversation(&main, 3, "owner").unwrap();
        let queue = crate::store::RoomQueue {
            waiting: vec!["b".into()],
            current: Some("a".into()),
            round: 1,
            spoke: 0,
            ..Default::default()
        };
        assert!(room.hub.store.save_conversation(&conv.id, 2, &queue).unwrap());
        let record = json!({"step": step, "chat": room.group, "thread": null, "turn": 1, "session": null, "pid": null,
            "entries": [], "at": now_ms()});
        room.hub.store.kv_set(&format!("sendrec.room.{}.a", conv.id), &record.to_string()).unwrap();
        conv
    }

    #[tokio::test]
    async fn a_restart_runs_the_cut_off_speaker_again_when_its_prompt_was_never_written() {
        let room = Room::new();
        let conv = cut_off_speaker(&room, "starting");
        resume(&room.hub).unwrap();
        room.closed().await;
        room.settle().await;
        let first = std::fs::read_to_string(room.dir.join("a/prompts.jsonl")).unwrap();
        assert_eq!(first.lines().count(), 1, "nothing had been written, so the speaker ran once now");
        assert!(room.hub.store.kv_get(&format!("sendrec.room.{}.a", conv.id)).is_none(), "its record is dealt with");
        room.shutdown().await;
    }

    #[tokio::test]
    async fn a_restart_does_not_prompt_a_cut_off_speaker_whose_prompt_may_have_been_written() {
        // Before this change a restart ran the interrupted speaker again whatever the engine had, a second prompt.
        for step in ["sending", "received"] {
            let room = Room::new();
            let conv = cut_off_speaker(&room, step);
            resume(&room.hub).unwrap();
            room.closed().await;
            room.settle().await;
            // Rerun, the 2 charges left would have made 3 turns with the interrupted one (the test above).
            assert!(room.member_turns() < 3, "{step}: the engine may have it, so it is not prompted again");
            let told = room.hub.store.history_owner(&room.group, i64::MAX, 50).unwrap();
            assert!(
                told.iter()
                    .any(|e| e.data["notice"] == "interruptedTurn" && e.data["conversation"] == conv.id.as_str()),
                "{step}: the room is told"
            );
            room.shutdown().await;
        }
    }

    fn interrupted_notices(room: &Room) -> Vec<String> {
        let told = room.hub.store.history_owner(&room.group, i64::MAX, 100).unwrap();
        told.into_iter()
            .filter(|e| e.data["notice"] == "interruptedTurn")
            .map(|e| e.data["text"].as_str().unwrap().to_owned())
            .collect()
    }

    #[tokio::test]
    async fn after_the_notice_a_short_mention_gives_the_agent_the_original_message() {
        for step in ["sending", "received"] {
            let room = Room::new();
            cut_off_speaker_saying(&room, step, "ORIGINAL please summarize the plan");
            resume(&room.hub).unwrap();
            room.closed().await;
            room.settle().await;
            let notices = interrupted_notices(&room);
            assert_eq!(notices.len(), 1, "{step}: told once: {notices:?}");
            assert!(
                notices[0].contains("Mention a to have it carry on") && notices[0].contains("still here"),
                "{step}"
            );
            // The cut-off turn finished no reply, so the point the agent last spoke at did not move.
            assert_eq!(room.hub.store.last_spoke(&Lane::main(&room.group), "a"), 0, "{step}");
            room.send("@a carry on", None).await;
            tokio::time::timeout(Duration::from_secs(15), async {
                loop {
                    let log = std::fs::read_to_string(room.dir.join("a/prompts.jsonl")).unwrap_or_default();
                    if log.contains("carry on") {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            })
            .await
            .expect("a is prompted");
            let log = std::fs::read_to_string(room.dir.join("a/prompts.jsonl")).unwrap();
            let prompt = log.lines().find(|l| l.contains("carry on")).unwrap();
            assert!(prompt.contains("ORIGINAL please summarize the plan"), "{step}: the original is shown: {prompt}");
            assert_eq!(interrupted_notices(&room).len(), 1, "{step}: not told again");
            room.shutdown().await;
        }
    }

    #[tokio::test]
    async fn a_cut_off_speaker_of_a_conversation_that_went_idle_is_still_told() {
        let room = Room::new();
        let conv = cut_off_speaker_saying(&room, "received", "ORIGINAL please summarize the plan");
        room.hub.store.set_last_at_for_test(&conv.id, now_ms() - IDLE_MS - 1000);
        resume(&room.hub).unwrap();
        assert_eq!(room.conversations()[0].state, ConvState::Ended);
        assert_eq!(room.member_turns(), 0, "nobody is prompted");
        assert_eq!(interrupted_notices(&room).len(), 1);
        assert!(room.hub.store.kv_get(&format!("sendrec.room.{}.a", conv.id)).is_none());
        room.shutdown().await;
    }

    #[tokio::test]
    async fn resume_closes_a_conversation_nobody_moved_for_a_day() {
        let room = Room::new();
        let main = Lane::main(&room.group);
        let conv = room.hub.store.open_conversation(&main, 3, "owner").unwrap();
        // An idle conversation from before the restart.
        room.hub.store.set_last_at_for_test(&conv.id, now_ms() - IDLE_MS - 1000);
        resume(&room.hub).unwrap();
        assert_eq!(room.conversations()[0].state, ConvState::Ended);
        assert_eq!(room.member_turns(), 0);
        room.shutdown().await;
    }

    #[tokio::test]
    async fn after_stop_a_slow_members_reply_is_stored_late_and_wakes_nobody() {
        let room = Room::new();
        let main = Lane::main(&room.group);
        room.send("@a BLOCK take your time", None).await;
        let hub = room.hub.clone();
        tokio::time::timeout(Duration::from_secs(10), async {
            while hub.bot_runtime("a").status != BotStatus::Working {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("a starts");
        // The turn is already running; a newer person message moves the lane on, then Stop ends that one too.
        room.send("@a hold on", None).await;
        let epoch_after_new_message = room.hub.store.lane_epoch(&main);
        assert_eq!(epoch_after_new_message, 2);
        std::fs::write(room.dir.join("a/release"), "").unwrap();
        room.settle().await;
        let replies: Vec<_> = room
            .hub
            .store
            .messages_after(&main, 0, 100)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == "agent" && e.data["final"] == true)
            .collect();
        let late: Vec<_> = replies.iter().filter(|e| e.data["late"] == true).collect();
        assert_eq!(late.len(), 1, "the slow reply to the older message is marked late: {replies:?}");
        assert!(late[0].data["text"].as_str().unwrap().starts_with("reply:"));
        let convs = room.conversations();
        assert_eq!(convs[0].state, ConvState::Ended, "the older conversation was ended by the newer message");
        assert_eq!(room.hub.store.lane_epoch(&main), 2);
        assert!(!room.dir.join("b/prompts.jsonl").exists(), "the late reply woke nobody");

        crate::api::dispatch(&room.hub, &Caller::Local, "stop", json!({"botId": room.group})).await.unwrap();
        let after_stop = room.hub.store.lane_epoch(&main);
        assert!(after_stop >= 2, "stop never moves the epoch back");
        room.shutdown().await;
    }

    // MARK: an outside bot as a member (conversations plan PR 3)

    use crate::store::{Device, DeviceSource, Scope};

    /// One test at a time sets the wake command, since it is process-wide.
    static WAKE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    struct WakeStub {
        dir: PathBuf,
        _hold: tokio::sync::MutexGuard<'static, ()>,
    }

    impl WakeStub {
        /// A `kith-send-to` that records its arguments and body, and answers `answer` with exit code `code`.
        async fn new(dir: &std::path::Path, answer: &str, code: i32) -> Self {
            let hold = WAKE_LOCK.lock().await;
            let dir = dir.join("wake");
            std::fs::create_dir_all(&dir).unwrap();
            // A second stub in the same room must not see the first one's arguments.
            let _ = std::fs::remove_file(dir.join("args"));
            let _ = std::fs::remove_file(dir.join("body.json"));
            let script = dir.join("kith-send-to");
            // Each file lands by a rename, so a poll for `args` never reads a half-written file, and `body.json` is
            // in place before `args` appears: whoever sees the arguments can read the body.
            std::fs::write(
                &script,
                format!(
                    "#!/bin/sh\ncat > '{d}/body.tmp' && mv '{d}/body.tmp' '{d}/body.json'\nprintf '%s\\n' \"$@\" > '{d}/args.tmp' && mv '{d}/args.tmp' '{d}/args'\necho '{answer}'\nexit {code}\n",
                    d = dir.display()
                ),
            )
            .unwrap();
            std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
            *TEST_SEND_TO.lock().unwrap() = Some(script);
            Self { dir, _hold: hold }
        }

        fn args(&self) -> Vec<String> {
            std::fs::read_to_string(self.dir.join("args")).map_or(vec![], |a| a.lines().map(str::to_owned).collect())
        }

        fn body(&self) -> Value {
            serde_json::from_str(&std::fs::read_to_string(self.dir.join("body.json")).unwrap()).unwrap()
        }
    }

    impl Drop for WakeStub {
        fn drop(&mut self) {
            *TEST_SEND_TO.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        }
    }

    fn guest(id: &str, owner: Option<&str>, state: BotState, timeout: i64, wake: Option<&str>) -> BotGuest {
        BotGuest {
            bot_id: id.into(),
            person_id: format!("bot-{id}"),
            owner_person: owner.map(str::to_owned),
            name: "Grok".into(),
            provider: "grok".into(),
            agents: vec![],
            state,
            device_key: Some(format!("key-{id}")),
            cloud_device: None,
            rate_per_hour: 60,
            concurrent: 2,
            turn_timeout_s: timeout,
            wake_profile: wake.map(str::to_owned),
            created_at: 1,
            joined_at: Some(1),
            decided_at: Some(1),
            decided_by: Some("auto".into()),
            last_seen_at: None,
            revoked_at: None,
            revoked_why: None,
        }
    }

    impl Room {
        /// The owner's bot `self.bg` ("Grok"), let in and holding a key, as a third member. Returns what it calls with.
        fn join_bot(&self, timeout: i64, wake: Option<&str>) -> Caller {
            let g = guest(&self.bg, None, BotState::Active, timeout, wake);
            self.hub.store.put_bot_guest(&g).unwrap();
            let key = g.device_key.clone().unwrap();
            self.hub
                .store
                .put_device(&Device {
                    key: key.clone(),
                    name: "Rex".into(),
                    platform: "bot".into(),
                    source: DeviceSource::Bot,
                    grant_id: Some("bot:bd1".into()),
                    scopes: vec![Scope::Control],
                    lease_until: None,
                    created_at: 1,
                    last_seen_at: None,
                    person_id: None,
                })
                .unwrap();
            self.hub.store.set_device_proven(&key, None).unwrap();
            self.hub.cloud_synced.store(true, std::sync::atomic::Ordering::Release);
            self.hub.update_bot(&json!({"id": self.group, "members": ["a", "b", self.bg]})).unwrap();
            Caller::Device { key, scopes: vec![Scope::Control] }
        }

        async fn bot_post(
            &self,
            bot: &Caller,
            conv: &str,
            epoch: u64,
            key: Option<&str>,
            text: &str,
            nonce: &str,
        ) -> Result<Value> {
            crate::api::dispatch(
                &self.hub,
                bot,
                "botPost",
                json!({"room": self.group, "conversation": conv, "epoch": epoch, "turnKey": key, "text": text,
                       "clientNonce": nonce}),
            )
            .await
        }

        fn bot_entries(&self) -> Vec<Entry> {
            self.hub
                .store
                .messages_after(&Lane::main(&self.group), 0, 100)
                .unwrap()
                .into_iter()
                .filter(|e| e.data["sender"]["botId"] == self.bg.as_str())
                .collect()
        }
    }

    /// The next `turn` event on the hub.
    async fn next_turn(rx: &mut tokio::sync::broadcast::Receiver<Value>) -> Value {
        tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                if let Ok(v) = rx.recv().await
                    && v["type"] == "turn"
                {
                    return v;
                }
            }
        })
        .await
        .expect("a turn event")
    }

    fn code_of(e: &anyhow::Error) -> Option<&'static str> {
        crate::api::error_code(e)
    }

    #[tokio::test]
    async fn the_bots_post_under_its_turn_key_is_its_reply_and_a_repeat_shows_once() {
        let room = Room::new();
        let bot = room.join_bot(300, None);
        let mut events = room.hub.events.subscribe();
        room.send("@Grok what do you think?", None).await;
        let turn = next_turn(&mut events).await;
        assert_eq!(
            (turn["botId"].as_str(), turn["room"].as_str()),
            (Some(room.bg.as_str()), Some(room.group.as_str()))
        );
        let (conv, epoch, key) = (
            turn["conversation"].as_str().unwrap(),
            turn["epoch"].as_u64().unwrap(),
            turn["turnKey"].as_str().unwrap(),
        );
        // Charged when sent: one of ten is gone before the bot says anything.
        assert_eq!(room.conversations()[0].left, DEFAULT_BUDGET - 1);

        let first = room.bot_post(&bot, conv, epoch, Some(key), "I think yes", "n1").await.unwrap();
        assert_eq!((first["replied"].as_bool(), first["late"].as_bool()), (Some(true), Some(false)));
        let again = room.bot_post(&bot, conv, epoch, Some(key), "I think yes", "n1").await.unwrap();
        assert_eq!((&again["entryId"], &again["duplicate"]), (&first["entryId"], &json!(true)));
        assert_eq!(room.bot_entries().len(), 1, "a post sent twice shows once");
        let other = room.bot_post(&bot, conv, epoch, Some(key), "something else", "n1").await.unwrap_err();
        assert_eq!(code_of(&other), Some("nonceReused"));
        assert_eq!(room.bot_entries().len(), 1);
        let stored = &room.bot_entries()[0];
        assert_eq!(stored.kind, "user");
        assert!(!is_person_message(stored), "a bot's post is never a person's message");
        assert_eq!(stored.data["pasted"][0], "I think yes");
        room.settle().await;
        // The reply completed the turn at once: nothing waited out the 300 s.
        assert_ne!(room.conversations()[0].state, ConvState::Open);
        room.shutdown().await;
    }

    #[tokio::test]
    async fn a_budget_of_four_gives_exactly_four_member_turns_across_agents_and_the_outside_bot() {
        let room = Room::new();
        let _bot = room.join_bot(300, None);
        let mut events = room.hub.events.subscribe();
        // The outside bot answers each of its turns as soon as the room tells it.
        let (hub, group) = (room.hub.clone(), room.group.clone());
        let caller = Caller::Device { key: format!("key-{}", room.bg), scopes: vec![Scope::Control] };
        let answering = tokio::spawn(async move {
            let mut turns = 0;
            while let Ok(v) = events.recv().await {
                if v["type"] != "turn" {
                    continue;
                }
                turns += 1;
                let key = v["turnKey"].as_str().unwrap().to_owned();
                let body = json!({"room": group, "conversation": v["conversation"], "epoch": v["epoch"],
                    "turnKey": key, "text": "CHATTY from outside", "clientNonce": key});
                crate::api::dispatch(&hub, &caller, "botPost", body).await.unwrap();
                if turns == 2 {
                    break;
                }
            }
            turns
        });
        crate::api::dispatch(
            &room.hub,
            &Caller::Local,
            "send",
            json!({"botId": room.group, "text": "CHATTY @all go", "budget": 4}),
        )
        .await
        .unwrap();
        let conv = room.closed().await;
        room.settle().await;
        answering.abort();
        let bot_turns = room.bot_entries().len();
        assert_eq!((conv.budget, conv.left, conv.state), (4, 0, ConvState::Ended));
        assert_eq!(room.member_turns() + bot_turns, 4, "agents ran {} and the bot {bot_turns}", room.member_turns());
        assert!(bot_turns >= 1, "the outside bot had a turn");
        room.shutdown().await;
    }

    #[tokio::test]
    async fn without_a_wake_profile_the_bots_turn_passes_after_its_timeout() {
        let room = Room::new();
        let _bot = room.join_bot(1, None);
        let mut events = room.hub.events.subscribe();
        room.send("@Grok are you there?", None).await;
        next_turn(&mut events).await;
        let conv = room.closed().await;
        room.settle().await;
        assert_eq!(conv.state, ConvState::Ended);
        assert_eq!(conv.left, DEFAULT_BUDGET - 1, "the turn was charged, the pass wasn't free");
        assert!(room.bot_entries().is_empty());
        room.shutdown().await;
    }

    #[tokio::test]
    async fn the_wake_runs_send_to_with_the_turns_ids_and_a_refused_wake_is_a_pass_at_once() {
        let room = Room::new();
        let stub = WakeStub::new(&room.dir, r#"{"ok":true,"status":200,"message":"sent"}"#, 0).await;
        let bot = room.join_bot(300, Some("grok/kai"));
        let mut events = room.hub.events.subscribe();
        room.send("@Grok pineapple-secret", None).await;
        let turn = next_turn(&mut events).await;
        let key = turn["turnKey"].as_str().unwrap();
        tokio::time::timeout(Duration::from_secs(10), async {
            while stub.args().is_empty() {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("the wake ran");
        assert_eq!(stub.args(), ["grok", "--for", "serve", "--body", "-", "--profile", "grok/kai", "--json"]);
        let body = stub.body();
        assert_eq!(
            (body["room"].as_str(), body["conversation"].as_str(), body["epoch"].as_u64(), body["turnKey"].as_str()),
            (Some(room.group.as_str()), turn["conversation"].as_str(), turn["epoch"].as_u64(), Some(key))
        );
        assert!(body["since"].is_i64() && body["text"].as_str().unwrap().contains("kith room read"));
        // The wake and the turn name the bot's membership generation, which a post may name back.
        let generation = room.hub.store.room_bot_point(&room.group, room.bg.as_str()).unwrap().seq;
        assert_eq!((body["gen"].as_i64(), turn["gen"].as_i64()), (Some(generation), Some(generation)));
        // ... but the text never tells a guest to pass it: guests already installed reject a flag they don't know.
        assert!(!body["text"].as_str().unwrap().contains("--gen"));
        let said = body.to_string();
        assert!(!said.contains("pineapple"), "the wake carries no text of the room: {said}");
        // The bot answers and the turn completes.
        let ok = room.bot_post(&bot, turn["conversation"].as_str().unwrap(), 1, Some(key), "here", "w1").await.unwrap();
        assert_eq!(ok["replied"], true);
        room.closed().await;
        room.settle().await;
        drop(stub);

        // A webhook that doesn't start a run: the turn is a pass at once, not after the 300 s.
        let refused = WakeStub::new(&room.dir, r#"{"ok":false,"status":400,"message":"paused"}"#, 1).await;
        room.send("@Grok again", None).await;
        let started = std::time::Instant::now();
        next_turn(&mut events).await;
        room.closed().await;
        assert!(started.elapsed() < Duration::from_secs(20), "a refused wake didn't wait for the timeout");
        assert!(refused.args().len() > 1);
        room.settle().await;
        room.shutdown().await;
    }

    #[tokio::test]
    async fn a_post_after_stop_is_late_and_starts_nothing() {
        let room = Room::new();
        let bot = room.join_bot(300, None);
        let mut events = room.hub.events.subscribe();
        room.send("@Grok go", None).await;
        let turn = next_turn(&mut events).await;
        let (conv, key) = (turn["conversation"].as_str().unwrap(), turn["turnKey"].as_str().unwrap());
        crate::api::dispatch(&room.hub, &Caller::Local, "stop", json!({"botId": room.group})).await.unwrap();
        room.settle().await;
        let late = room.bot_post(&bot, conv, 1, Some(key), "too late @a see this", "n1").await.unwrap();
        assert_eq!((late["late"].as_bool(), late["replied"].as_bool()), (Some(true), Some(false)));
        assert_eq!(room.bot_entries()[0].data["late"], true);
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(room.member_turns(), 0, "a late post woke nobody");
        assert_eq!(room.conversations()[0].state, ConvState::Stopped);
        room.shutdown().await;
    }

    #[tokio::test]
    async fn an_unprompted_post_is_charged_and_wakes_only_who_it_mentions_and_with_no_open_conversation_starts_nothing()
    {
        let room = Room::new();
        let bot = room.join_bot(300, None);
        let main = Lane::main(&room.group);
        // A conversation that is over: the post is kept, and nothing starts.
        let old = room.hub.store.open_conversation(&main, 5, "owner").unwrap();
        room.hub.store.end_conversation(&old.id, ConvState::Ended, EndedWhy::Spent).unwrap();
        let post = room.bot_post(&bot, &old.id, old.epoch, None, "@a look at this", "u1").await.unwrap();
        assert_eq!((post["late"].as_bool(), post["unprompted"].as_bool()), (Some(false), Some(true)));
        assert_eq!(room.bot_entries()[0].data["unprompted"], true);
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(room.member_turns(), 0);
        assert_eq!(room.hub.store.conversation(&old.id).unwrap().left, 5, "a late post costs nothing");

        // An open conversation with budget: the post costs one turn and queues the member it names.
        let mut events = room.hub.events.subscribe();
        room.send("@Grok start", None).await;
        let turn = next_turn(&mut events).await;
        let (conv, epoch, key) = (
            turn["conversation"].as_str().unwrap(),
            turn["epoch"].as_u64().unwrap(),
            turn["turnKey"].as_str().unwrap(),
        );
        let left = room.hub.store.conversation(conv).unwrap().left;
        let speak = room.bot_post(&bot, conv, epoch, None, "@a CHATTY please look", "u2").await.unwrap();
        assert_eq!((speak["late"].as_bool(), speak["replied"].as_bool()), (Some(false), Some(false)));
        assert_eq!(room.hub.store.conversation(conv).unwrap().left, left - 1, "an unprompted post is charged");
        // The bot's own turn is still waiting; completing it lets the room turn queue `a`.
        room.bot_post(&bot, conv, epoch, Some(key), "(pass)", "u3").await.unwrap();
        tokio::time::timeout(Duration::from_secs(15), async {
            while !room.dir.join("a/prompts.jsonl").exists() {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .expect("the member the post named got a turn");
        assert!(!room.dir.join("b/prompts.jsonl").exists(), "only the named member was woken");
        // A post never tops up: nothing here raised `budget`.
        room.settle().await;
        assert_eq!(room.hub.store.conversation(conv).unwrap().budget, DEFAULT_BUDGET);
        room.shutdown().await;
    }

    #[tokio::test]
    async fn two_posts_for_one_turn_key_the_first_completes_it_and_the_second_is_late() {
        let room = Room::new();
        let bot = room.join_bot(300, None);
        let mut events = room.hub.events.subscribe();
        room.send("@Grok go", None).await;
        let turn = next_turn(&mut events).await;
        let (conv, key) = (turn["conversation"].as_str().unwrap(), turn["turnKey"].as_str().unwrap());
        let one = room.bot_post(&bot, conv, 1, Some(key), "first", "p1").await.unwrap();
        let two = room.bot_post(&bot, conv, 1, Some(key), "second", "p2").await.unwrap();
        assert_eq!(
            (one["replied"].as_bool(), two["replied"].as_bool(), two["late"].as_bool()),
            (Some(true), Some(false), Some(true))
        );
        room.settle().await;
        room.shutdown().await;
    }

    #[tokio::test]
    async fn only_the_owners_own_let_in_bot_can_join_a_room() {
        let room = Room::new();
        let group_members = |ids: &[&str]| json!({"id": room.group, "members": ids});
        room.hub.store.put_bot_guest(&guest("bg_sam", Some("sam"), BotState::Active, 300, None)).unwrap();
        room.hub.store.put_bot_guest(&guest("bg_wait", None, BotState::Pending, 300, None)).unwrap();
        room.hub.store.put_bot_guest(&guest("bg_gone", None, BotState::Revoked, 300, None)).unwrap();
        for (id, why) in [
            ("bg_sam", "belongs to someone else"),
            ("bg_wait", "isn't let in"),
            ("bg_gone", "isn't let in"),
            ("bg_nobody", "isn't one of your bots"),
        ] {
            let e = room.hub.update_bot(&group_members(&["a", id])).unwrap_err();
            assert!(format!("{e:#}").contains(why), "{id}: {e:#}");
        }
        assert_eq!(room.hub.store.bot(&room.group).unwrap().unwrap().config.members, ["a", "b"], "nothing changed");
        room.hub.store.put_bot_guest(&guest("bg_mine", None, BotState::Active, 300, None)).unwrap();
        room.hub.update_bot(&group_members(&["a", "bg_mine"])).unwrap();
        assert_eq!(room.hub.store.bot(&room.group).unwrap().unwrap().config.members, ["a", "bg_mine"]);
        // Revoked later, it drops out on the next edit instead of blocking it.
        room.hub.store.end_bot_guest("bg_mine", BotState::Revoked, "kai", 5).unwrap();
        room.hub.update_bot(&group_members(&["a", "b", "bg_mine"])).unwrap();
        assert_eq!(room.hub.store.bot(&room.group).unwrap().unwrap().config.members, ["a", "b"]);
        room.shutdown().await;
    }

    #[tokio::test]
    async fn a_bot_gets_room_events_only_while_it_is_a_let_in_member() {
        let room = Room::new();
        let _bot = room.join_bot(300, None);
        let main = Lane::main(&room.group);
        let said = room.hub.add_entry(&main, EntryKind::User, 1, &json!({"text": "hello room"})).unwrap();
        let agent = room
            .hub
            .add_entry(&main, EntryKind::Agent, 1, &json!({"text": "hi", "author": "a", "final": true}))
            .unwrap();
        let hidden =
            room.hub.add_entry(&main, EntryKind::Thought, 1, &json!({"text": "thinking", "author": "a"})).unwrap();
        let event = |e: &Entry| json!({"type": "entry", "rev": e.rev, "entry": e});
        let seen = |e: &Entry| crate::api::roles::event_for_bot(&room.hub.store, room.bg.as_str(), event(e));
        let first = seen(&said).expect("a member sees the room");
        assert_eq!(
            (first["room"].as_str(), first["entry"]["text"].as_str()),
            (Some(room.group.as_str()), Some("hello room"))
        );
        assert_eq!(seen(&agent).unwrap()["entry"]["author"], "a");
        assert!(seen(&hidden).is_none(), "a thought is not shown, as in any bot thread");
        // A room it is not in stays dark, even to a member of another.
        let other = room
            .hub
            .create_bot(
                serde_json::from_value(json!({"id": "", "kind": "group", "name": "Other", "members": ["a"]})).unwrap(),
            )
            .unwrap();
        let elsewhere = room
            .hub
            .add_entry(&Lane::main(other["id"].as_str().unwrap()), EntryKind::User, 1, &json!({"text": "secret"}))
            .unwrap();
        assert!(seen(&elsewhere).is_none(), "no text from a room the bot isn't in");

        // Out of the group: events stop at once.
        room.hub.update_bot(&json!({"id": room.group, "members": ["a", "b"]})).unwrap();
        assert!(seen(&said).is_none());
        let gap = room.hub.add_entry(&main, EntryKind::User, 1, &json!({"text": "while it was out"})).unwrap();
        room.hub.update_bot(&json!({"id": room.group, "members": ["a", room.bg.as_str()]})).unwrap();
        // Back in, it starts again from now: what came before, the gap included, stays unread.
        assert!(seen(&said).is_none() && seen(&gap).is_none());
        let after = room.hub.add_entry(&main, EntryKind::User, 1, &json!({"text": "welcome back"})).unwrap();
        assert!(seen(&after).is_some());
        // Revoked: nothing more, and a turn event too.
        crate::api::botguests::end_bot(&room.hub, room.bg.as_str(), BotState::Revoked, "kai", "kai").await;
        assert!(seen(&said).is_none() && seen(&agent).is_none(), "a revoked bot gets no more room events");
        let turn = json!({"type": "turn", "botId": room.bg.as_str(), "room": room.group, "conversation": "c", "epoch": 1, "turnKey": "k"});
        assert!(crate::api::roles::event_for_bot(&room.hub.store, room.bg.as_str(), turn).is_none());
        room.shutdown().await;
    }

    #[tokio::test]
    async fn a_bot_that_is_not_in_the_room_gets_a_404_and_reads_only_its_own_room() {
        let room = Room::new();
        let bot = room.join_bot(300, None);
        let main = Lane::main(&room.group);
        room.hub.add_entry(&main, EntryKind::User, 1, &json!({"text": "first"})).unwrap();
        room.hub.add_entry(&main, EntryKind::User, 1, &json!({"text": "second"})).unwrap();
        let read = crate::api::dispatch(&room.hub, &bot, "botRoomRead", json!({"room": room.group})).await.unwrap();
        assert_eq!(read["entries"].as_array().unwrap().len(), 2);
        let cursor = read["cursor"].as_i64().unwrap();
        room.hub.add_entry(&main, EntryKind::User, 1, &json!({"text": "third"})).unwrap();
        let next = crate::api::dispatch(&room.hub, &bot, "botRoomRead", json!({"room": room.group, "since": cursor}))
            .await
            .unwrap();
        assert_eq!(next["entries"][0]["text"], "third");
        assert_eq!(next["entries"].as_array().unwrap().len(), 1);

        let other = room
            .hub
            .create_bot(
                serde_json::from_value(json!({"id": "", "kind": "group", "name": "Other", "members": ["a"]})).unwrap(),
            )
            .unwrap();
        let other = other["id"].as_str().unwrap();
        let denied = crate::api::dispatch(&room.hub, &bot, "botRoomRead", json!({"room": other})).await.unwrap_err();
        assert_eq!(code_of(&denied), Some("notFound"));
        let post = crate::api::dispatch(
            &room.hub,
            &bot,
            "botPost",
            json!({"room": other, "conversation": "c", "epoch": 1, "text": "hi", "clientNonce": "x"}),
        )
        .await
        .unwrap_err();
        assert_eq!(code_of(&post), Some("notFound"));
        room.shutdown().await;
    }

    /// Waits until agent `id` is running a turn.
    async fn working(room: &Room, id: &str) {
        let hub = room.hub.clone();
        tokio::time::timeout(Duration::from_secs(10), async {
            while hub.bot_runtime(id).status != BotStatus::Working {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the agent starts");
    }

    #[tokio::test]
    async fn a_bot_taken_out_and_put_back_cannot_post_or_ask_from_before_and_wakes_nobody() {
        let room = Room::new();
        let bot = room.join_bot(300, None);
        let main = Lane::main(&room.group);
        let before = room.hub.store.room_bot_point(&room.group, room.bg.as_str()).unwrap().seq;
        // A conversation is open, its room turn held on `a`, while the bot is taken out and put back.
        room.send("@a BLOCK hold", None).await;
        working(&room, "a").await;
        let conv = room.hub.store.open_conversation_of(&main).unwrap();
        room.hub.update_bot(&json!({"id": room.group, "members": ["a", "b"]})).unwrap();
        room.hub.update_bot(&json!({"id": room.group, "members": ["a", "b", room.bg.as_str()]})).unwrap();
        let now = room.hub.store.room_bot_point(&room.group, room.bg.as_str()).unwrap().seq;
        assert!(now > before, "putting it back is a new generation");
        let left = room.hub.store.conversation(&conv.id).unwrap().left;
        // What it composed before it was taken out names the old generation: refused, as if it were no member.
        let stale_post = || {
            crate::api::dispatch(
                &room.hub,
                &bot,
                "botPost",
                json!({"room": room.group, "conversation": conv.id, "epoch": conv.epoch, "gen": before,
                       "text": "@b CHATTY look at this", "clientNonce": "old1"}),
            )
        };
        assert_eq!(code_of(&stale_post().await.unwrap_err()), Some("notFound"));
        // The same nonce under the stale generation is still notFound, never a replay.
        assert_eq!(code_of(&stale_post().await.unwrap_err()), Some("notFound"));
        let ask = crate::api::dispatch(
            &room.hub,
            &bot,
            "botAsk",
            json!({"room": room.group, "gen": before, "text": "@b CHATTY hello", "clientNonce": "old2"}),
        )
        .await
        .unwrap_err();
        assert_eq!(code_of(&ask), Some("notFound"));
        assert!(room.bot_entries().is_empty(), "nothing from before was stored");
        assert_eq!(room.hub.store.conversation(&conv.id).unwrap().left, left, "nothing was charged");
        std::fs::write(room.dir.join("a/release"), "").unwrap();
        room.closed().await;
        room.settle().await;
        assert!(!room.dir.join("b/prompts.jsonl").exists(), "the old post woke nobody");
        // Its read names the generation it has now, and a post under it lands.
        let read = crate::api::dispatch(&room.hub, &bot, "botRoomRead", json!({"room": room.group})).await.unwrap();
        assert_eq!(read["gen"].as_i64(), Some(now));
        let fresh = crate::api::dispatch(
            &room.hub,
            &bot,
            "botPost",
            json!({"room": room.group, "conversation": conv.id, "epoch": conv.epoch, "gen": now,
                   "text": "back again", "clientNonce": "new1"}),
        )
        .await
        .unwrap();
        assert_eq!(fresh["late"], false);
        // No gen at all (an older client) is taken under the current one.
        let plain = crate::api::dispatch(
            &room.hub,
            &bot,
            "botPost",
            json!({"room": room.group, "conversation": conv.id, "epoch": conv.epoch,
                   "text": "no gen", "clientNonce": "new2"}),
        )
        .await
        .unwrap();
        assert!(plain["entryId"].is_string() && plain["duplicate"].is_null());
        room.shutdown().await;
    }

    #[test]
    fn a_turn_runs_only_in_the_generation_it_was_queued_in() {
        assert_eq!(turn_generation(Some(5), Some(5)), Some(5));
        assert_eq!(turn_generation(Some(9), Some(5)), None, "put back since");
        assert_eq!(turn_generation(None, Some(5)), None, "taken out");
        assert_eq!(turn_generation(Some(5), None), None, "no generation recorded: it never runs");
    }

    #[tokio::test]
    async fn a_reply_without_a_gen_from_before_the_removal_is_refused_after_a_put_back() {
        let room = Room::new();
        let bot = room.join_bot(300, None);
        let main = Lane::main(&room.group);
        let mut events = room.hub.events.subscribe();
        room.send("@Grok what do you think?", None).await;
        let turn = next_turn(&mut events).await;
        let key = turn["turnKey"].as_str().unwrap().to_owned();
        let conv = room.hub.store.open_conversation_of(&main).unwrap();
        room.hub.update_bot(&json!({"id": room.group, "members": ["a", "b"]})).unwrap();
        room.hub.update_bot(&json!({"id": room.group, "members": ["a", "b", room.bg.as_str()]})).unwrap();
        // An older guest names no gen: the turn it answers was cancelled, so its reply completes nothing and wakes nobody.
        let old = room.bot_post(&bot, &conv.id, conv.epoch, Some(&key), "@b CHATTY late", "old-guest").await;
        if let Ok(v) = &old {
            assert_eq!(v["replied"], false, "no wait takes the old turn's reply");
        }
        room.closed().await;
        room.settle().await;
        assert!(!room.dir.join("b/prompts.jsonl").exists(), "the old reply woke nobody");

        // While a stale key is still the lane's current one, it is refused outright, with or without a gen.
        room.send("@a BLOCK hold", None).await;
        working(&room, "a").await;
        let open = room.hub.store.open_conversation_of(&main).unwrap();
        let now = room.hub.store.room_bot_point(&room.group, room.bg.as_str()).unwrap().seq;
        let left = open.left;
        for (i, queued) in [Some(now - 1), None].into_iter().enumerate() {
            let mut queue = open.queue.clone();
            queue.turn_key = Some("kq".into());
            queue.turn_gen = queued;
            assert!(room.hub.store.save_queue(&open.id, &queue).unwrap());
            let err = room.bot_post(&bot, &open.id, open.epoch, Some("kq"), "hi", &format!("q{i}")).await;
            assert_eq!(code_of(&err.unwrap_err()), Some("notFound"));
        }
        assert_eq!(room.hub.store.conversation(&open.id).unwrap().left, left, "nothing was charged");
        std::fs::write(room.dir.join("a/release"), "").unwrap();
        room.closed().await;
        room.settle().await;
        room.shutdown().await;
    }

    #[tokio::test]
    async fn a_bot_taken_out_and_put_back_loses_its_place_in_the_queue() {
        let room = Room::new();
        let _bot = room.join_bot(1, None);
        let mut events = room.hub.events.subscribe();
        // `a` speaks first and holds the room; `b`, then the bot, wait behind it.
        room.send("@a @b @Grok BLOCK hold", None).await;
        working(&room, "a").await;
        room.hub.update_bot(&json!({"id": room.group, "members": ["a", "b"]})).unwrap();
        room.hub.update_bot(&json!({"id": room.group, "members": ["a", "b", room.bg.as_str()]})).unwrap();
        std::fs::write(room.dir.join("a/release"), "").unwrap();
        std::fs::write(room.dir.join("b/release"), "").unwrap();
        room.closed().await;
        room.settle().await;
        let turns: Vec<_> = std::iter::from_fn(|| events.try_recv().ok()).filter(|v| v["type"] == "turn").collect();
        assert!(turns.is_empty(), "the slot from before it was taken out was dropped: {turns:?}");
        room.shutdown().await;
    }

    #[tokio::test]
    async fn an_outside_bots_ask_is_one_turn_of_the_agent_it_names_and_opens_nothing() {
        let room = Room::new();
        let bot = room.join_bot(300, None);
        let ask = |text: &str, nonce: &str| {
            crate::api::dispatch(
                &room.hub,
                &bot,
                "botAsk",
                json!({"room": room.group, "text": text, "clientNonce": nonce}),
            )
        };
        let nobody = ask("what do you think?", "r0").await.unwrap_err();
        assert_eq!(code_of(&nobody), Some("badRequest"), "the agent is named with @");
        let asked = ask("@a CHATTY what do you think?", "r1").await.unwrap();
        assert_eq!(asked["room"], room.group.as_str());
        room.settle().await;
        assert_eq!(room.member_turns(), 1, "one turn of the agent it named");
        assert!(room.conversations().is_empty(), "no conversation opened");
        assert!(room.replies(&Lane::main(&room.group)).iter().any(|(a, t)| a == "a" && t == "CHATTY ok"));
        assert!(!room.dir.join("b/prompts.jsonl").exists(), "the reply woke nobody");
        let again = ask("@a CHATTY what do you think?", "r1").await.unwrap();
        assert_eq!(again["duplicate"], true);
        assert_eq!(room.member_turns(), 1);
        let reused = ask("@a something else", "r1").await.unwrap_err();
        assert_eq!(code_of(&reused), Some("nonceReused"));
        room.shutdown().await;
    }

    #[tokio::test]
    async fn an_ask_in_an_open_conversation_is_charged_to_its_budget() {
        let room = Room::new();
        let bot = room.join_bot(300, None);
        let main = Lane::main(&room.group);
        // A conversation another message opened; its room turn is blocked on `a` while the bot asks.
        room.send("@a BLOCK hold", None).await;
        let hub = room.hub.clone();
        tokio::time::timeout(Duration::from_secs(10), async {
            while hub.bot_runtime("a").status != BotStatus::Working {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("a starts");
        let left = room.hub.store.open_conversation_of(&main).unwrap().left;
        crate::api::dispatch(
            &room.hub,
            &bot,
            "botAsk",
            json!({"room": room.group, "text": "@b CHATTY hello", "clientNonce": "q1"}),
        )
        .await
        .unwrap();
        assert_eq!(
            room.hub.store.open_conversation_of(&main).unwrap().left,
            left - 1,
            "every door's turns are charged"
        );
        std::fs::write(room.dir.join("a/release"), "").unwrap();
        std::fs::write(room.dir.join("b/release"), "").unwrap();
        room.settle().await;
        room.shutdown().await;
    }

    #[tokio::test]
    async fn a_restart_with_the_bot_as_the_speaker_waits_again_without_waking_or_charging_it_twice() {
        let room = Room::new();
        let stub = WakeStub::new(&room.dir, r#"{"ok":true,"status":200}"#, 0).await;
        let bot = room.join_bot(300, Some("grok/kai"));
        let main = Lane::main(&room.group);
        room.hub.add_entry(&main, EntryKind::User, 1, &json!({"text": "@Grok go", "status": "sent"})).unwrap();
        let conv = room.hub.store.open_conversation(&main, 3, "owner").unwrap();
        let queue = crate::store::RoomQueue {
            waiting: vec![],
            current: Some(room.bg.as_str().into()),
            round: 1,
            spoke: 0,
            turn_key: Some("key-before".into()),
            turn_gen: membership_gen(&room.hub.store, &room.group, room.bg.as_str()),
            woke: true,
            wait_until: None,
        };
        assert!(room.hub.store.save_conversation(&conv.id, 2, &queue).unwrap());
        let mut events = room.hub.events.subscribe();
        resume(&room.hub).unwrap();
        let turn = next_turn(&mut events).await;
        assert_eq!(turn["turnKey"], "key-before", "the same turn, told again");
        let done = room.bot_post(&bot, &conv.id, conv.epoch, Some("key-before"), "back", "r1").await.unwrap();
        assert_eq!(done["replied"], true);
        room.closed().await;
        room.settle().await;
        assert!(stub.args().is_empty(), "the wake already went out before the restart");
        let after = room.hub.store.conversation(&conv.id).unwrap();
        assert_eq!(after.left, 2, "the interrupted turn was charged once, before the restart: {after:?}");
        room.shutdown().await;
    }

    #[tokio::test]
    async fn a_bot_whose_own_post_is_the_latest_line_is_not_woken_again_or_charged_and_the_room_ends() {
        let room = Room::new();
        let bot = room.join_bot(300, None);
        let mut events = room.hub.events.subscribe();
        room.send("@Grok what do you think?", None).await;
        let turn = next_turn(&mut events).await;
        let (conv, epoch, key) = (
            turn["conversation"].as_str().unwrap(),
            turn["epoch"].as_u64().unwrap(),
            turn["turnKey"].as_str().unwrap(),
        );
        room.bot_post(&bot, conv, epoch, Some(key), "I think yes", "n1").await.unwrap();
        let done = room.closed().await;
        room.settle().await;
        // Only the bot was named, it spoke last, so the next round has nobody: the skipped turn costs nothing and the
        // conversation ends by itself rather than waiting on anyone.
        assert_eq!((done.state, done.left), (ConvState::Ended, DEFAULT_BUDGET - 1), "{done:?}");
        assert_eq!(room.member_turns(), 0);
        assert_eq!(room.bot_entries().len(), 1, "it was not asked a second time");
        room.shutdown().await;
    }

    #[tokio::test]
    async fn an_ask_against_a_spent_open_conversation_opens_nothing_and_wakes_nobody() {
        let room = Room::new();
        let bot = room.join_bot(300, None);
        let main = Lane::main(&room.group);
        room.hub.add_entry(&main, EntryKind::User, 1, &json!({"text": "hello", "status": "sent"})).unwrap();
        let conv = room.hub.store.open_conversation(&main, 0, "owner").unwrap();
        let e = crate::api::dispatch(
            &room.hub,
            &bot,
            "botAsk",
            json!({"room": room.group, "text": "@a CHATTY hello", "clientNonce": "q1"}),
        )
        .await
        .unwrap_err();
        assert_eq!(code_of(&e), Some("busy"));
        room.settle().await;
        let after = room.hub.store.conversation(&conv.id).unwrap();
        assert_eq!((after.left, room.conversations().len()), (0, 1), "no top-up, no new conversation");
        assert_eq!(room.member_turns(), 0, "nobody was woken");
        assert!(room.bot_entries().is_empty(), "the ask was not stored");
        room.shutdown().await;
    }

    #[test]
    fn pass_is_recognized_loosely() {
        for t in ["(pass)", " (pass) ", "\"(pass)\"", "pass.", ""] {
            assert!(is_pass(t), "{t:?}");
        }
        assert!(!is_pass("I'll pass this to Bob"));
    }

    // MARK: host gaps (from now on, the conversation event, late reasons, join/leave/pass lines)

    fn notices(room: &Room, kind: &str) -> Vec<Entry> {
        room.hub
            .store
            .chat_entries_since(&room.group, 0, 200, 0)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == "notice" && e.data["notice"] == kind)
            .collect()
    }

    #[tokio::test]
    async fn joining_writes_one_quiet_line_that_is_the_bots_point_and_a_repeat_edit_writes_nothing() {
        let room = Room::new();
        let main = Lane::main(&room.group);
        let before = room.hub.add_entry(&main, EntryKind::User, 1, &json!({"text": "old news"})).unwrap();
        let bot = room.join_bot(300, None);
        let joined = notices(&room, "botJoined");
        assert_eq!(joined.len(), 1);
        assert_eq!(joined[0].data["text"], "Grok joined · sees this room from now on");
        assert_eq!(joined[0].data["bot"], json!({"botId": room.bg.as_str(), "name": "Grok", "provider": "grok"}));
        let point = room.hub.store.room_bot_point(&room.group, room.bg.as_str()).unwrap();
        assert_eq!((point.seq, point.rev), (joined[0].seq, joined[0].rev), "the join line is the point");
        // The same members again: nothing moves and nothing is written.
        room.hub
            .update_bot(&json!({"id": room.group, "members": ["a", "b", room.bg.as_str()], "name": "Crew 2"}))
            .unwrap();
        assert_eq!(notices(&room, "botJoined").len(), 1);
        assert_eq!(room.hub.store.room_bot_point(&room.group, room.bg.as_str()), Some(point));
        // It reads nothing from before, even with the cursor at the start, and a cursor below the point is lifted.
        let new = room.hub.add_entry(&main, EntryKind::User, 1, &json!({"text": "fresh"})).unwrap();
        for since in [0, 1, before.rev - 1] {
            let read =
                crate::api::dispatch(&room.hub, &bot, "botRoomRead", json!({"room": room.group, "since": since}))
                    .await
                    .unwrap();
            let texts: Vec<_> = read["entries"].as_array().unwrap().iter().map(|e| e["text"].clone()).collect();
            assert_eq!(texts, [json!("fresh")], "since {since}");
        }
        // An old entry edited later (a new rev) is still old.
        room.hub.set_entry(&before.id, &json!({"text": "old news", "edited": true})).unwrap();
        let read = crate::api::dispatch(&room.hub, &bot, "botRoomRead", json!({"room": room.group, "limit": 200}))
            .await
            .unwrap();
        assert_eq!(read["entries"].as_array().unwrap().len(), 1);
        assert!(new.rev > point.rev);
        // Taking it out and putting it back starts a new point; each is one line.
        room.hub.update_bot(&json!({"id": room.group, "members": ["a", "b"]})).unwrap();
        let left = notices(&room, "botLeft");
        assert_eq!(
            (left.len(), left[0].data["why"].as_str(), left[0].data["text"].as_str()),
            (1, Some("removed"), Some("Grok left"))
        );
        assert!(room.hub.store.room_bot_point(&room.group, room.bg.as_str()).is_none());
        room.hub.update_bot(&json!({"id": room.group, "members": ["a", "b", room.bg.as_str()]})).unwrap();
        assert_eq!(notices(&room, "botJoined").len(), 2);
        assert!(room.hub.store.room_bot_point(&room.group, room.bg.as_str()).unwrap().seq > point.seq);
        room.shutdown().await;
    }

    #[tokio::test]
    async fn a_bot_leaving_or_revoked_writes_one_line_per_room_and_a_repeat_writes_none() {
        let room = Room::new();
        let _bot = room.join_bot(300, None);
        let other = room
            .hub
            .create_bot(
                serde_json::from_value(
                    json!({"id": "", "kind": "group", "name": "Other", "members": ["a", room.bg.as_str()]}),
                )
                .unwrap(),
            )
            .unwrap();
        let other = other["id"].as_str().unwrap().to_owned();
        let guest = room.hub.store.bot_guest(room.bg.as_str()).unwrap();
        crate::api::botguests::end_bot(&room.hub, room.bg.as_str(), BotState::Revoked, "bot", room.bg.as_str()).await;
        crate::api::botguests::end_bot(&room.hub, room.bg.as_str(), BotState::Revoked, "bot", room.bg.as_str()).await;
        let _ = guest;
        let lines = |chat: &str| -> Vec<Value> {
            room.hub
                .store
                .chat_entries_since(chat, 0, 200, 0)
                .unwrap()
                .into_iter()
                .filter(|e| e.data["notice"] == "botLeft")
                .map(|e| e.data)
                .collect()
        };
        for chat in [room.group.as_str(), other.as_str()] {
            let l = lines(chat);
            assert_eq!(l.len(), 1, "{chat}");
            assert_eq!((l[0]["why"].as_str(), l[0]["text"].as_str()), (Some("left"), Some("Grok left")));
        }
        assert_eq!(room.hub.store.rooms_of_bot(room.bg.as_str()), Vec::<String>::new());
        // A later edit that drops the revoked member writes nothing more.
        room.hub.update_bot(&json!({"id": room.group, "members": ["a", "b"]})).unwrap();
        assert_eq!(lines(&room.group).len(), 1);
        room.shutdown().await;
    }

    #[tokio::test]
    async fn notices_wake_nobody_open_nothing_and_are_not_a_persons_message() {
        let room = Room::new();
        let _bot = room.join_bot(300, None);
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(room.conversations().is_empty(), "a join line opens no conversation");
        assert_eq!(room.member_turns(), 0);
        let main = Lane::main(&room.group);
        let line = notices(&room, "botJoined").remove(0);
        assert!(!is_person_message(&line));
        assert!(room.hub.store.messages_after(&main, 0, 10).unwrap().iter().all(|e| e.id != line.id));
        room.shutdown().await;
    }

    #[tokio::test]
    async fn a_bot_added_mid_conversation_is_not_woken_by_a_message_from_before_it_joined() {
        let room = Room::new();
        let mut events = room.hub.events.subscribe();
        room.send("@a BLOCK hold the floor", None).await;
        let hub = room.hub.clone();
        tokio::time::timeout(Duration::from_secs(10), async {
            while hub.bot_runtime("a").status != BotStatus::Working {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("a starts");
        let _bot = room.join_bot(300, None);
        std::fs::write(room.dir.join("a/release"), "").unwrap();
        room.settle().await;
        let seen: Vec<_> = std::iter::from_fn(|| events.try_recv().ok()).filter(|v| v["type"] == "turn").collect();
        assert!(seen.is_empty(), "the bot was woken by a message it never saw: {seen:?}");
        // A message after it joined does wake it.
        let mut events = room.hub.events.subscribe();
        room.send("@Grok now you", None).await;
        assert_eq!(next_turn(&mut events).await["botId"], room.bg.as_str());
        room.settle().await;
        room.shutdown().await;
    }

    #[tokio::test]
    async fn the_conversation_event_follows_open_charge_speaker_and_end_and_reaches_only_the_owner() {
        let room = Room::new();
        let mut events = room.hub.events.subscribe();
        room.send("@a hello", None).await;
        room.settle().await;
        let closed = room.closed().await;
        let mut all = vec![];
        while let Ok(v) = events.try_recv() {
            if v["type"] == "conversation" {
                all.push(v);
            }
        }
        let first = &all[0];
        assert_eq!(
            (first["state"].as_str(), first["budget"].as_i64(), first["left"].as_i64(), first["lane"].is_null()),
            (Some("open"), Some(DEFAULT_BUDGET), Some(DEFAULT_BUDGET), true)
        );
        assert_eq!(first["chat"], room.group.as_str());
        assert!(first["opening"].is_string() && first["endedWhy"].is_null());
        assert!(all.iter().any(|v| v["current"]["name"] == "a" && v["current"]["kind"] == "agent"), "{all:?}");
        assert!(all.iter().any(|v| v["left"] == DEFAULT_BUDGET - 1), "a charge is announced");
        let last = all.last().unwrap();
        assert_eq!((last["state"].as_str(), last["endedWhy"].as_str()), (Some("ended"), Some("quiet")));
        assert_eq!(last["conversation"], closed.id.as_str());
        assert_eq!(
            kith_wire::rpc::SCHEMA.check("ConversationEvent", last, kith_wire::check::Mode::Producer),
            Vec::<String>::new()
        );
        // Who gets it: the owner; an invited person only when they get that room's entries; a bot never.
        let store = &room.hub.store;
        assert!(crate::api::roles::event_for(store, None, last.clone()).is_some());
        assert!(crate::api::roles::event_for(store, Some("sam"), last.clone()).is_none());
        let bot = room.join_bot(300, None);
        let _ = bot;
        assert!(crate::api::roles::event_for_bot(store, room.bg.as_str(), last.clone()).is_none());
        // The history answer says the same, for a reconnecting app.
        let history =
            crate::api::dispatch(&room.hub, &Caller::Local, "history", json!({"botId": room.group})).await.unwrap();
        assert_eq!(history["conversation"]["conversation"], closed.id.as_str());
        let fresh = Lane::main("nobody");
        assert!(room.hub.store.newest_conversation(&fresh).is_none());
        room.shutdown().await;
    }

    #[tokio::test]
    async fn a_bot_turn_shows_who_is_up_and_until_when_and_a_pass_or_silence_leaves_a_line() {
        let room = Room::new();
        let bot = room.join_bot(300, None);
        let mut events = room.hub.events.subscribe();
        room.send("@Grok your move", None).await;
        let turn = next_turn(&mut events).await;
        let (conv, key) = (turn["conversation"].as_str().unwrap(), turn["turnKey"].as_str().unwrap());
        let live = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let Ok(v) = events.recv().await
                    && v["type"] == "conversation"
                    && v["waitUntil"].is_i64()
                {
                    return v;
                }
            }
        })
        .await
        .expect("a conversation event with waitUntil");
        assert_eq!((live["current"]["kind"].as_str(), live["current"]["name"].as_str()), (Some("bot"), Some("Grok")));
        assert!(live["waitUntil"].as_i64().unwrap() > now_ms());
        room.bot_post(&bot, conv, 1, Some(key), "(pass)", "ps1").await.unwrap();
        room.closed().await;
        room.settle().await;
        let passed = notices(&room, "botPassed");
        assert_eq!(passed.len(), 1);
        assert_eq!(passed[0].data["text"], "Grok passed");
        assert_eq!(passed[0].data["conversation"], conv);
        room.shutdown().await;

        let room = Room::new();
        let _bot = room.join_bot(1, None);
        let mut events = room.hub.events.subscribe();
        room.send("@Grok anyone?", None).await;
        next_turn(&mut events).await;
        room.closed().await;
        room.settle().await;
        let silent = notices(&room, "botTimedOut");
        assert_eq!((silent.len(), silent[0].data["text"].as_str()), (1, Some("Grok didn't answer")));
        // An agent that passes stays silent.
        assert!(notices(&room, "botPassed").is_empty());
        room.shutdown().await;
    }

    #[tokio::test]
    async fn a_late_post_says_why() {
        let room = Room::new();
        let bot = room.join_bot(300, None);
        let mut events = room.hub.events.subscribe();
        // noTurn: a key nobody waits for any more.
        room.send("@Grok first", None).await;
        let turn = next_turn(&mut events).await;
        let (conv, key) =
            (turn["conversation"].as_str().unwrap().to_owned(), turn["turnKey"].as_str().unwrap().to_owned());
        room.bot_post(&bot, &conv, 1, Some(&key), "ok", "w1").await.unwrap();
        let again = room.bot_post(&bot, &conv, 1, Some(&key), "again", "w2").await.unwrap();
        // Late either way: the key is answered and nobody waits on it (noTurn), or the conversation has already closed
        // quietly after the reply (ended). Which one shows depends on when the closing round runs.
        assert_eq!(again["late"].as_bool(), Some(true));
        assert!(matches!(again["lateWhy"].as_str(), Some("noTurn" | "ended")), "{again}");
        room.settle().await;
        // ended: the conversation is over (spent, quiet or idle) but still the lane's newest.
        let ended = room.bot_post(&bot, &conv, 1, Some("k"), "too late", "w3").await.unwrap();
        assert_eq!(ended["lateWhy"], "ended");
        let entry = room.hub.store.entry(ended["entryId"].as_str().unwrap()).unwrap();
        assert_eq!(entry.data["conversation"], conv.as_str());
        // newer: a newer person message moved the epoch while the bot was still being waited for.
        let mut events = room.hub.events.subscribe();
        room.send("@Grok second", None).await;
        let second = next_turn(&mut events).await;
        room.send("@Grok third", None).await;
        let third = next_turn(&mut events).await;
        let (c2, k2) = (second["conversation"].as_str().unwrap(), second["turnKey"].as_str().unwrap());
        let newer =
            room.bot_post(&bot, c2, second["epoch"].as_u64().unwrap(), Some(k2), "old thread", "w4").await.unwrap();
        assert_eq!(newer["lateWhy"], "newer");
        // stopped: after a Stop.
        let (c3, k3, e3) = (
            third["conversation"].as_str().unwrap(),
            third["turnKey"].as_str().unwrap(),
            third["epoch"].as_u64().unwrap(),
        );
        crate::api::dispatch(&room.hub, &Caller::Local, "stop", json!({"botId": room.group})).await.unwrap();
        room.settle().await;
        let stopped = room.bot_post(&bot, c3, e3, Some(k3), "after stop", "w5").await.unwrap();
        assert_eq!(stopped["lateWhy"], "stopped");
        // An unprompted post with nothing open is not late.
        let idle = room.bot_post(&bot, c3, e3, None, "hello?", "w6").await.unwrap();
        assert_eq!(
            (idle["late"].as_bool(), idle["unprompted"].as_bool(), idle["lateWhy"].is_null()),
            (Some(false), Some(true), true)
        );
        room.shutdown().await;
    }

    #[tokio::test]
    async fn a_late_replys_mention_does_not_wake_the_next_agent() {
        let room = Room::new();
        let main = Lane::main(&room.group);
        room.send("@a MENTIONB BLOCK slow", None).await;
        let hub = room.hub.clone();
        tokio::time::timeout(Duration::from_secs(10), async {
            while hub.bot_runtime("a").status != BotStatus::Working {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("a starts");
        room.send("@a hold on", None).await;
        std::fs::write(room.dir.join("a/release"), "").unwrap();
        room.settle().await;
        // Settling can catch a gap between a's turn ending and the next one starting: wait for
        // conversation 2 to end before asserting that nobody was woken.
        let conv2 = room.closed().await;
        room.settle().await;
        assert_eq!(room.conversations().len(), 2, "two conversations: {:?}", room.conversations());
        assert_ne!(conv2.state, ConvState::Open);
        let replies: Vec<_> = room
            .hub
            .store
            .messages_after(&main, 0, 100)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == "agent" && e.data["final"] == true)
            .collect();
        let late = replies.iter().find(|e| e.data["late"] == true).expect("a late reply");
        assert!(late.data["text"].as_str().unwrap().contains("@b"), "{late:?}");
        // A current reply from a exists, so the second round ran with the late line stored.
        assert!(
            replies.iter().any(|e| e.data["author"] == "a" && e.data["late"] != true),
            "a also gave a current final reply: {replies:?}"
        );
        // Conversation 1, conversation 2's first pass, and the pass after something was said.
        let prompts = std::fs::read_to_string(room.dir.join("a/prompts.jsonl")).unwrap();
        assert_eq!(prompts.lines().count(), 3, "a was prompted three times: {prompts}");
        assert!(!room.dir.join("b/prompts.jsonl").exists(), "the late @b woke nobody");
        room.shutdown().await;
    }

    #[tokio::test]
    async fn a_room_reply_names_its_conversation_and_a_late_one_says_why() {
        let room = Room::new();
        room.send("@a BLOCK take your time", None).await;
        let hub = room.hub.clone();
        tokio::time::timeout(Duration::from_secs(10), async {
            while hub.bot_runtime("a").status != BotStatus::Working {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("a starts");
        let first = room.hub.store.newest_conversation(&Lane::main(&room.group)).unwrap();
        room.send("@a hold on", None).await;
        std::fs::write(room.dir.join("a/release"), "").unwrap();
        room.settle().await;
        let replies: Vec<_> = room
            .hub
            .store
            .messages_after(&Lane::main(&room.group), 0, 100)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == "agent" && e.data["final"] == true)
            .collect();
        let late = replies.iter().find(|e| e.data["late"] == true).expect("a late reply");
        assert_eq!(
            (late.data["lateWhy"].as_str(), late.data["conversation"].as_str()),
            (Some("newer"), Some(first.id.as_str()))
        );
        let fresh = replies.iter().find(|e| e.data["late"].is_null()).expect("a current reply");
        assert!(fresh.data["conversation"].is_string() && fresh.data["lateWhy"].is_null());
        assert!(fresh.data["epoch"].is_u64(), "a room reply names its epoch: {fresh:?}");
        room.shutdown().await;
    }
}
