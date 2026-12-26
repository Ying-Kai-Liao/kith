//! The host's send record: what keeps a person's message from being lost silently or sent twice when the host stops
//! between marking it sent and the engine having it.
//!
//! One record per running turn, in the host's own store (the host writes the prompt, shows the line and works with the core
//! down), with the ids of the user messages it carries:
//!
//! 1. `starting`: saved in the transaction that marks the messages `sent` (`Hub::set_entries_kv`).
//! 2. `sending`: saved just before `session/prompt` is written. If that save fails nothing is sent and the turn ends
//!    with a notice.
//! 3. `received`: saved on the first sign from the engine on this session after the write (`is_sign`).
//! 4. Cleared when the turn ends visibly (`finish_turn`, `start_failed`).
//!
//! At host start (`recover`): `starting` shows "This wasn't sent" and `sending` "This may not have been sent", each on the
//! message with a retry (`retry`). Nothing is resent by itself and nothing is dropped by age. A held message is told by its
//! own mark alone, so no "Kith restarted" notice says it again.
//!
//! `received` resumes the turn (`RESUME_PROMPT`), and the record stays as the hidden turn's own (`rec_resume`), noting that
//! turn's number. A resume that answers clears it. One that cannot run or ends with no answer holds the message as "started
//! on this but didn't finish": no running mark to resume from (too old, or dropped with its folder), no saved session,
//! another session than the one that has the message (a backup account's), a new session, a failure, or nothing said. An
//! answer already final, of the turn or of its resume, is never marked. The person's Stop ends it with no mark.
//!
//! A turn with no message of the person's (a wake's follow-up) has nothing to mark, so it resumes as before at every step
//! and the resume says what became of it. A routine is the exception: cut off before its prompt was written, its record
//! turns into a `lost` mark the actor reads on start (`take_lost`) and the run ends interrupted. A room turn's record is read
//! by the room (`room_turn_state`).
//!
//! A message shows as `status: "failed"` (a word every app knows) with `data.send = {state, text, group}`; an app that
//! does not know `send` shows a failed message. `retry` is a compare-and-set on the held record, so two devices make one
//! new turn, and it waits for the old engine process to be gone before it queues the message again.

use super::{Actor, Cmd};
use crate::hub::Hub;
use crate::store::{EntryKind, Lane, Store, now_ms};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

const TURN: &str = "sendrec.turn.";
const HELD: &str = "sendrec.held.";
const ROOM: &str = "sendrec.room.";
const LOST: &str = "sendrec.lost.";
const PENDING: &str = "sendrec.pending.";

/// `data.send.state` of a message whose prompt was never written.
pub const NOT_SENT: &str = "notSent";
/// `data.send.state` of a message whose prompt may or may not have been written.
pub const MAYBE_SENT: &str = "maybeSent";
const NOT_SENT_TEXT: &str = "This wasn't sent";
const MAYBE_SENT_TEXT: &str = "This may not have been sent";
/// `data.send.state` of a message the engine had started on and never finished answering.
pub const UNFINISHED: &str = "unfinished";
const UNFINISHED_TEXT: &str = "The agent may have started on this but didn't finish";
/// How long a retry waits for the engine process of the lost turn to be gone.
const OLD_ENGINE_WAIT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    Starting,
    Sending,
    Received,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SendRec {
    pub step: Step,
    pub chat: String,
    pub thread: Option<String>,
    pub turn: i64,
    /// The session the prompt goes to (from `sending` on).
    pub session: Option<String>,
    /// The engine process the prompt was written to (from `sending` on): a retry waits until it is gone.
    pub pid: Option<u32>,
    /// When that process began (`terminal::proc_start`): a pid alone may be another process after a reboot.
    #[serde(default)]
    pub pid_start: Option<String>,
    /// The person's messages this turn carries, in order; none for a routine, a follow-up or a room turn.
    pub entries: Vec<String>,
    /// A routine run's turn: cut off unwritten it is never run again, where any other resumes.
    #[serde(default)]
    pub routine: bool,
    /// The turn of the latest resume of a `received` turn: its answer counts as the message's.
    #[serde(default)]
    pub resume_turn: Option<i64>,
    pub at: i64,
}

/// A record the actor keeps up: where it lives and what it says.
pub(super) struct Live {
    key: String,
    rec: SendRec,
    /// A `received` record a restart left, now the hidden resume's.
    resumed: bool,
}

/// What a held message says: its `data.send.state` and text, by how far its turn got.
fn mark(step: Step) -> (&'static str, &'static str) {
    match step {
        Step::Starting => (NOT_SENT, NOT_SENT_TEXT),
        Step::Sending => (MAYBE_SENT, MAYBE_SENT_TEXT),
        Step::Received => (UNFINISHED, UNFINISHED_TEXT),
    }
}

fn turn_key(actor: &str) -> String {
    format!("{TURN}{actor}")
}

fn room_key(conversation: &str, member: &str) -> String {
    format!("{ROOM}{conversation}.{member}")
}

fn pending_key(group: &str) -> String {
    format!("{PENDING}{group}")
}

fn held_key(group: &str) -> String {
    format!("{HELD}{group}")
}

/// Whether a signal from the engine on the turn's session proves it has the prompt: a message or thought chunk, a tool
/// call, a plan. Not a sign: commands, mode, config or usage updates, and replayed history (a user chunk).
pub fn is_sign(update: &Value) -> bool {
    matches!(
        update["sessionUpdate"].as_str(),
        Some("agent_message_chunk" | "agent_thought_chunk" | "tool_call" | "tool_call_update" | "plan")
    )
}

/// The user messages of `ids` the record carries: the person's own, not a wake's (the wake queue owns those).
fn carried(store: &Store, ids: &[String]) -> Vec<String> {
    ids.iter()
        .filter(|id| {
            store.entry(id).is_some_and(|e| e.kind == EntryKind::User.as_str() && e.data["waitsFor"].is_null())
        })
        .cloned()
        .collect()
}

impl Actor {
    /// Marks the person's messages sent and saves the record `starting`, in one write. `updates` are the entries' new data.
    /// A hidden turn (a resume) has no record of its own: its prompt is the host's and may be said twice. It goes on with
    /// the one it took up (`rec_resume`).
    pub(super) fn rec_start(
        &mut self,
        updates: &[(String, Value)],
        entry_ids: &[String],
        hidden: bool,
        turn: i64,
    ) -> Result<()> {
        let resumed = self.send_rec.take().filter(|l| l.resumed);
        let room = self.active_group.as_ref().and_then(|g| g.conversation.clone());
        let key = match (&room, hidden) {
            (_, true) => None,
            (Some(conversation), _) => Some(room_key(conversation, &self.cfg.id)),
            _ => Some(turn_key(&self.rt)),
        };
        let Some(key) = key else {
            for (id, data) in updates {
                self.hub.set_entry(id, data);
            }
            self.send_rec = resumed;
            if let Some(live) = self.send_rec.as_mut() {
                live.rec.resume_turn = Some(turn);
                let saved = serde_json::to_string(&live.rec)
                    .map_err(anyhow::Error::from)
                    .and_then(|v| self.hub.store.kv_set(&live.key, &v));
                if let Err(error) = saved {
                    tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't note the resume's turn");
                }
            }
            return Ok(());
        };
        // Another turn never writes over a message still waiting for its resume.
        if let Some(live) = resumed {
            hold(&self.hub, &live.key, &live.rec, Step::Received);
        }
        let rec = SendRec {
            step: Step::Starting,
            chat: self.lane.chat.clone(),
            thread: self.lane.thread.clone(),
            turn,
            session: None,
            pid: None,
            pid_start: None,
            entries: carried(&self.hub.store, entry_ids),
            routine: self.active_routine.is_some(),
            resume_turn: None,
            at: now_ms(),
        };
        let value = serde_json::to_string(&rec)?;
        // The messages are the actor's now: a retry's pending record for them goes with this write.
        let mut kv = vec![(key.clone(), Some(value))];
        kv.extend(rec.entries.iter().map(|id| (pending_key(id), None)));
        self.hub.set_entries_kv(updates, &kv).context("couldn't save the message as sent")?;
        self.send_rec = Some(Live { key, rec, resumed: false });
        Ok(())
    }

    /// Saves `sending` just before the prompt is written. An error means the prompt must not be written.
    pub(super) fn rec_sending(&mut self) -> Result<()> {
        let session = self.turn_session.clone();
        let pid = self.conn.as_ref().and_then(|c| c.acp.pid());
        // A resume's record stays `received`: the engine had the message whatever becomes of this prompt.
        let Some(live) = self.send_rec.as_mut().filter(|l| !l.resumed) else { return Ok(()) };
        live.rec.step = Step::Sending;
        live.rec.session = session;
        live.rec.pid = pid;
        live.rec.pid_start = pid.and_then(crate::terminal::proc_start);
        let value = serde_json::to_string(&live.rec)?;
        if let Err(error) = self.hub.store.kv_set(&live.key, &value) {
            live.rec.step = Step::Starting;
            return Err(error.context("couldn't save that the prompt is about to be sent; it was not sent"));
        }
        Ok(())
    }

    /// The first sign of the prompt from the engine: `received`.
    pub(super) fn rec_sign(&mut self) {
        let Some(live) = self.send_rec.as_mut().filter(|l| l.rec.step == Step::Sending) else { return };
        live.rec.step = Step::Received;
        let saved = serde_json::to_string(&live.rec)
            .map_err(anyhow::Error::from)
            .and_then(|v| self.hub.store.kv_set(&live.key, &v));
        if let Err(error) = saved {
            // Left `sending` in the store: a restart then says "may not have been sent", never less.
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't save that the engine has the prompt");
        }
    }

    /// A usage limit refused the prompt and nothing was done: the turn moves to the next account and writes it again.
    pub(super) fn rec_back(&mut self) {
        let Some(live) = self.send_rec.as_mut() else { return };
        live.rec.step = Step::Starting;
        live.rec.session = None;
        live.rec.pid = None;
        live.rec.pid_start = None;
        let saved = serde_json::to_string(&live.rec)
            .map_err(anyhow::Error::from)
            .and_then(|v| self.hub.store.kv_set(&live.key, &v));
        if let Err(error) = saved {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't put the send record back to starting");
        }
    }

    /// Takes up the record a restart left for the cut-off turn in `lane`, as its resume's.
    pub(super) fn rec_resume(&mut self, lane: &Lane) {
        if self.active_routine.is_some() {
            return;
        }
        let key = turn_key(&self.rt);
        let rec = read(&self.hub.store, &key).filter(|r| {
            r.step == Step::Received && r.lane() == *lane && !carried(&self.hub.store, &r.entries).is_empty()
        });
        self.send_rec = rec.map(|rec| Live { key, rec, resumed: true });
    }

    /// Whether the running turn resumes a message of the person's.
    pub(super) fn rec_resumed(&self) -> bool {
        self.send_rec.as_ref().is_some_and(|l| l.resumed)
    }

    /// Whether a resume would prompt another session than the one that has its message.
    pub(super) fn rec_elsewhere(&self, sid: Option<&str>) -> bool {
        self.send_rec.as_ref().is_some_and(|l| l.resumed && l.rec.session.as_deref() != sid)
    }

    /// A record still `received` that no resume took up (a routine's recovery ran in its place): held.
    pub(super) fn rec_orphan(&mut self) {
        if self.send_rec.is_some() || self.turn.is_some() {
            return;
        }
        let key = turn_key(&self.rt);
        if let Some(rec) = read(&self.hub.store, &key).filter(|r| r.step == Step::Received) {
            settle_unanswered(&self.hub, &key, &rec);
        }
    }

    /// The turn ended visibly: its record goes. A resume that left its message unanswered holds it.
    pub(super) fn rec_end(&mut self) {
        self.rec_over(false);
    }

    /// [`Self::rec_end`]; `failed`: the turn ended in an error, so a resumed message is held whatever was said before it.
    pub(super) fn rec_over(&mut self, failed: bool) {
        let Some(live) = self.send_rec.take() else { return };
        if live.resumed && (failed || !answered(&self.hub.store, &live.rec)) {
            hold(&self.hub, &live.key, &live.rec, Step::Received);
        } else if let Err(error) = self.hub.store.kv_delete(&live.key) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't clear the send record");
        }
    }

    /// The person ended the resumed work (Stop, New session): that is its ending, so no mark.
    pub(super) fn rec_forget_resume(&mut self) {
        if self.rec_resumed()
            && let Some(live) = self.send_rec.take()
            && let Err(error) = self.hub.store.kv_delete(&live.key)
        {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't clear the send record");
        }
    }

    /// A Stop or a shutdown ended a turn while it was starting.
    pub(super) fn rec_start_cancelled(&mut self) {
        if !self.rec_resumed() {
            self.rec_end();
        } else if self.deferred.iter().any(|c| matches!(c, Cmd::Stop)) {
            self.rec_forget_resume();
        } else {
            // A shutdown is not an ending: the record stays, and the next host start holds the message.
            self.send_rec = None;
        }
    }

    /// A save of `sending` failed: the prompt was never written, so the messages show as not sent (best effort: the store
    /// just refused a write).
    pub(super) fn rec_failed_before_send(&mut self) {
        let Some(live) = self.send_rec.take() else { return };
        if carried(&self.hub.store, &live.rec.entries).is_empty() {
            // Nothing to mark, and this host is alive to end the turn with a notice: a `lost` mark would outlive it.
            if let Err(error) = self.hub.store.kv_delete(&live.key) {
                tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't clear the send record");
            }
            return;
        }
        hold(&self.hub, &live.key, &live.rec, Step::Starting);
    }

    /// `Some` when a restart found this actor's routine cut off before its prompt was written.
    pub(super) fn take_lost(&self) -> Option<Step> {
        let key = format!("{LOST}{}", self.rt);
        let step = self.hub.store.kv_get(&key).and_then(|v| serde_json::from_str::<SendRec>(&v).ok()).map(|r| r.step);
        if step.is_some() {
            let _ = self.hub.store.kv_delete(&key);
        }
        step
    }
}

fn read(store: &Store, key: &str) -> Option<SendRec> {
    store.kv_get(key).and_then(|v| serde_json::from_str::<SendRec>(&v).ok())
}

impl SendRec {
    fn lane(&self) -> Lane {
        Lane { chat: self.chat.clone(), thread: self.thread.clone() }
    }
}

/// Whether an answer to the record's messages is in the chat: a final reply in the message's turn or in its resume's, or one
/// the terminal import read after its own copy of the message (the engine of a dead host finished by itself).
fn answered(store: &Store, rec: &SendRec) -> bool {
    let theirs: Vec<_> = rec.entries.iter().filter_map(|id| store.entry(id)).collect();
    let Some(after) = theirs.iter().map(|e| e.seq).min() else { return false };
    let asked: Vec<&str> =
        theirs.iter().filter_map(|e| e.data["text"].as_str().map(str::trim)).filter(|t| !t.is_empty()).collect();
    let mut imported = false;
    store.messages_after(&rec.lane(), after, i64::MAX).unwrap_or_default().iter().any(|e| {
        if e.kind == EntryKind::User.as_str() {
            // Only the import writes `prompter`.
            imported = e.data.get("prompter").is_some()
                && e.data["text"].as_str().is_some_and(|said| asked.iter().any(|t| said.contains(t)));
            return false;
        }
        e.turn == rec.turn || Some(e.turn) == rec.resume_turn || (imported && e.data["author"].is_null())
    })
}

/// A `received` record nothing will resume: held, unless the answer is there.
fn settle_unanswered(hub: &Hub, key: &str, rec: &SendRec) {
    if answered(&hub.store, rec) {
        if let Err(error) = hub.store.kv_delete(key) {
            tracing::warn!(error = format!("{error:#}"), "couldn't clear a send record");
        }
    } else {
        hold(hub, key, rec, Step::Received);
    }
}

/// At host start, before any actor: every record of a turn the last host process left.
pub fn recover(hub: &Hub) {
    let store = &hub.store;
    for key in store.kv_prefix(TURN) {
        let Some(rec) = store.kv_get(&key).and_then(|v| serde_json::from_str::<SendRec>(&v).ok()) else {
            let _ = store.kv_delete(&key);
            continue;
        };
        // With none of a person's messages there is nothing to mark, so the turn resumes as it always did and the resume says
        // what became of it: held, it would be lost with nothing said. A routine never written is held, to end interrupted.
        let nothing_of_theirs = carried(store, &rec.entries).is_empty();
        if rec.step == Step::Received && !nothing_of_theirs {
            // What the engine of the dead host wrote after it, before it is judged.
            let lane = rec.lane();
            if lane.thread.is_some() {
                crate::terminal::sync_for_turn_blocking(hub, &lane, "");
            }
            let actor = key.strip_prefix(TURN).unwrap_or_default();
            let resumes = super::place::interrupted(store, actor, &super::place_of(actor)) == Some(lane);
            // Kept for the resume to take up; with none to come, or the answer there, settled now.
            if !resumes || answered(store, &rec) {
                settle_unanswered(hub, &key, &rec);
            }
            continue;
        }
        let held = match rec.step {
            // Nothing to mark: the turn resumes as it always did.
            Step::Received => false,
            Step::Starting => rec.routine || !nothing_of_theirs,
            Step::Sending => !nothing_of_theirs,
        };
        if held {
            hold(hub, &key, &rec, rec.step);
        } else if let Err(error) = store.kv_delete(&key) {
            tracing::warn!(error = format!("{error:#}"), "couldn't clear a send record");
        }
    }
}

/// A message queued again by a retry that no actor took before the host stopped: held again as not sent, so it shows with a
/// working retry. Run at host start BEFORE `expire_pending`, so "still queued" is read as the stop left it: a message the
/// person cancelled meanwhile, or that ended otherwise, keeps its ending and is not brought back.
pub fn recover_pending(hub: &Hub) {
    let store = &hub.store;
    for key in store.kv_prefix(PENDING) {
        let Some(mut rec) = store.kv_get(&key).and_then(|v| serde_json::from_str::<SendRec>(&v).ok()) else {
            let _ = store.kv_delete(&key);
            continue;
        };
        rec.entries.retain(|id| store.entry(id).is_some_and(|e| e.data["status"] == "queued"));
        if rec.entries.is_empty() {
            let _ = store.kv_delete(&key);
        } else {
            // The group is the first one left, and so is the held key (`hold` names both from the entries it is given).
            hold(hub, &key, &rec, Step::Starting);
        }
    }
}

/// What a restart does with a record whose prompt the engine may not have: the person's messages show it with a retry; a
/// routine's, which has none, is marked lost for its actor. The record, the messages and the actor's running mark change in
/// one write.
fn hold(hub: &Hub, key: &str, rec: &SendRec, step: Step) {
    let store = &hub.store;
    let (state, text) = mark(step);
    let actor = key.strip_prefix(TURN).unwrap_or_default();
    let mut kv: Vec<(String, Option<String>)> = vec![(key.to_owned(), None)];
    if !actor.is_empty() {
        // No hidden "resume" prompt on top: the person decides.
        kv.push((super::inflight_key(actor), Some(String::new())));
    }
    let mut updates = Vec::new();
    let mut entries: Vec<String> = carried(store, &rec.entries);
    if step == Step::Received {
        // One cancelled or unsent meanwhile keeps its ending.
        entries.retain(|id| store.entry(id).is_some_and(|e| e.data["status"] == "sent"));
    }
    if let Some(group) = entries.first() {
        for id in &entries {
            let Some(mut e) = store.entry(id) else { continue };
            e.data["status"] = "failed".into();
            e.data["send"] = json!({"state": state, "text": text, "group": group});
            if let Some(data) = e.data.as_object_mut() {
                data.remove("waitsFor");
            }
            updates.push((id.clone(), e.data));
        }
        let held = SendRec { step, ..rec.clone() };
        match serde_json::to_string(&held) {
            Ok(v) => kv.push((held_key(group), Some(v))),
            Err(error) => tracing::warn!(error = %error, "couldn't write a held send record"),
        }
    } else if step == Step::Received {
        // Nothing left to mark, and no routine: only the record goes.
        kv.truncate(1);
    } else if !actor.is_empty() {
        kv.push((format!("{LOST}{actor}"), serde_json::to_string(&SendRec { step, ..rec.clone() }).ok()));
    }
    if let Err(error) = hub.set_entries_kv(&updates, &kv) {
        tracing::error!(error = format!("{error:#}"), key, "couldn't hold a message the engine may not have");
    } else {
        tracing::warn!(
            key,
            state,
            messages = entries.len(),
            "a restart cut a turn off before its message was answered"
        );
    }
}

/// How far a room's member turn got: `None` when there is no record (an older host, or the turn was never begun).
pub fn room_turn_state(store: &Store, conversation: &str, member: &str) -> Option<Step> {
    store.kv_get(&room_key(conversation, member)).and_then(|v| serde_json::from_str::<SendRec>(&v).ok()).map(|r| r.step)
}

/// A room's interrupted speaker is dealt with: its record goes (the speaker runs again, or is skipped).
pub fn room_turn_done(store: &Store, conversation: &str, member: &str) {
    let _ = store.kv_delete(&room_key(conversation, member));
}

/// Whether a room's interrupted speaker may run again: only when the record says its prompt was not written.
pub fn room_may_rerun(step: Option<Step>) -> bool {
    matches!(step, None | Some(Step::Starting))
}

/// Puts a held message back to its turn: one new turn with the same text and attachments. `person` is the invited person
/// asking, `None` for the owner. Whether it queued (false: someone else's retry got there first).
pub async fn retry(hub: &Hub, person: Option<&str>, bot: &str, entry_id: &str) -> Result<bool> {
    let entry = hub
        .store
        .entry(entry_id)
        .filter(|e| e.bot_id == bot && e.kind == EntryKind::User.as_str())
        .context("unknown message")?;
    let row = hub.store.bot(bot)?.filter(|r| !r.deleted).context("unknown bot")?;
    if row.config.is_group() {
        bail!("A room's messages have no retry.");
    }
    // A person retries their own message only: it sits in their own chat, and one another sent there is not theirs to send
    // again. Default-deny: anything that does not show it is theirs is refused.
    if let Some(person) = person
        && (row.config.person.as_deref() != Some(person)
            || entry.data["sender"]["person"].as_str().is_some_and(|s| s != person))
    {
        bail!("That message isn't yours.");
    }
    let Some(group) = entry.data["send"]["group"].as_str().map(str::to_owned) else {
        // Already retried (it waits or runs again): nothing more to do.
        if matches!(entry.data["status"].as_str(), Some("queued" | "sent")) {
            return Ok(false);
        }
        bail!("That message wasn't lost: nothing to retry.");
    };
    let key = held_key(&group);
    let Some(held) = hub.store.kv_read(&key)? else { return Ok(false) };
    let rec: SendRec = serde_json::from_str(&held).context("the held record is unreadable")?;
    // The engine of the lost turn may still run (a host that crashed can leave it): its words must not land under the new
    // turn. Waited for before anything is changed, so a request dropped or a host stopped meanwhile loses nothing.
    let deadline = tokio::time::Instant::now() + OLD_ENGINE_WAIT;
    while old_engine_runs(&rec) {
        if tokio::time::Instant::now() >= deadline {
            bail!("The agent from before the restart is still running. Try again in a moment.");
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let lane = Lane { chat: rec.chat.clone(), thread: rec.thread.clone() };
    let mut items = Vec::new();
    let mut updates = Vec::new();
    let mut ids = Vec::new();
    for id in &rec.entries {
        let Some(mut e) = hub.store.entry(id).filter(|e| e.data["send"]["group"].as_str() == Some(group.as_str()))
        else {
            continue;
        };
        items.push((id.clone(), crate::chat::prompt::of_entry(&hub.store, &row.config, &e.data)));
        e.data["status"] = "queued".into();
        if let Some(data) = e.data.as_object_mut() {
            data.remove("send");
        }
        updates.push((id.clone(), e.data));
        ids.push(id.clone());
    }
    if items.is_empty() {
        return Ok(false);
    }
    // One write: the compare-and-set on the held record (one of two devices retrying at once wins), the messages queued, and
    // a `pending` record. A host that stops before the actor takes them expires queued messages at start; `recover` turns the
    // pending record back into a held one, so the message returns as not sent with a working retry.
    let pending =
        SendRec { step: Step::Starting, entries: ids, pid: None, pid_start: None, resume_turn: None, ..rec.clone() };
    let pending_kv = (pending_key(&group), Some(serde_json::to_string(&pending)?));
    if !hub.set_entries_kv_if(Some((&key, &held)), &updates, &[pending_kv])? {
        return Ok(false);
    }
    if let Err(error) = hub.send_cmd(bot, Cmd::WakeBatch { lane, items, by_id: None }) {
        // The actor is gone: the message goes back to held, as it was, so the person can try again.
        let mut back = Vec::new();
        let (state, text) = mark(rec.step);
        for id in &rec.entries {
            if let Some(mut e) = hub.store.entry(id) {
                e.data["status"] = "failed".into();
                e.data["send"] = json!({"state": state, "text": text, "group": group});
                back.push((id.clone(), e.data));
            }
        }
        let _ = hub.set_entries_kv(&back, &[(key, Some(held)), (pending_key(&group), None)]);
        return Err(error);
    }
    Ok(true)
}

/// Whether the engine process a held record names is still there: its pid exists and began when the record says. A record with
/// no start time (an older one) cannot tell a reused pid from the engine, so it never blocks.
pub(super) fn old_engine_runs(rec: &SendRec) -> bool {
    let (Some(pid), Some(started)) = (rec.pid, rec.pid_start.as_deref()) else { return false };
    crate::terminal::pid_runs(pid) && crate::terminal::proc_start(pid).as_deref() == Some(started)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_engines_own_words_are_a_sign() {
        for yes in ["agent_message_chunk", "agent_thought_chunk", "tool_call", "tool_call_update", "plan"] {
            assert!(is_sign(&json!({"sessionUpdate": yes})), "{yes}");
        }
        for no in [
            "available_commands_update",
            "current_mode_update",
            "config_option_update",
            "usage_update",
            "user_message_chunk",
            "session_info_update",
        ] {
            assert!(!is_sign(&json!({"sessionUpdate": no})), "{no}");
        }
        assert!(!is_sign(&json!({})));
    }

    #[test]
    fn a_room_speaker_runs_again_only_when_its_prompt_was_not_written() {
        assert!(room_may_rerun(None), "no record: an older host, or never begun");
        assert!(room_may_rerun(Some(Step::Starting)));
        assert!(!room_may_rerun(Some(Step::Sending)));
        assert!(!room_may_rerun(Some(Step::Received)));
    }
}
