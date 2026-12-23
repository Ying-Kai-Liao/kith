//! A session with more access than its agent has now is never used without saying so. Each time a process loads or
//! makes a Claude or unboxed Codex session the host asks it into the agent's permission mode, then judges the mode it is
//! in (`engines::mode_no_wider`). A warm session is not asked again: a changed mode applies when a process next starts.
//!
//! - no wider than asked: it goes on, whether or not the ask was taken;
//! - a loaded session that is wider, or whose mode can't be told: it is dropped and one new session is made, which is
//!   told the latest messages with its first prompt. A turn does this at most once ([`Replaced`]). A restart that cut
//!   off work never sends it again; the person is told what became of it ([`Actor::tell_cut_off`]);
//! - a new session that is still wider: [`Actor::still_wider`]. What the owner was let go on with is kept, so a later
//!   load of that session keeps it, and says so again.
//!
//! Other runs never get here: a boxed Codex one starts in its profile or not at all, Hermes starts only in bypass, and
//! Kith knows no modes of the other engines, so it asks them for none.

use super::writer::Rel;
use super::{Actor, NoticeStyle, session_owner};
use crate::agent::acp::{self, FailureKind};
use crate::agent::hq;
use crate::store::{EntryKind, lane_key};
use crate::terminal::core_writer::End;
use anyhow::{Result, bail};
use kith_kernel::engines;
use serde_json::{Value, json};
use std::time::Instant;

/// A mode the session is in that allows more than the one the agent asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Wider {
    engine: &'static str,
    /// The engine's id for the agent's mode.
    asked: &'static str,
    /// What the session reports; `None`: nothing.
    now: Option<String>,
}

impl Wider {
    fn now(&self) -> &str {
        self.now.as_deref().unwrap_or("a mode it doesn't report")
    }

    /// Why a start was stopped. Shown to whoever was chatting, so it names the two modes and nothing else.
    pub(super) fn refusal(&self) -> String {
        format!(
            "This agent is set to the permission mode {}, but the engine would run this chat in {}, which allows more, \
             so the request was not run. The agent's owner can change its mode or engine.",
            self.asked,
            self.now()
        )
    }
}

impl std::fmt::Display for Wider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.refusal())
    }
}

impl std::error::Error for Wider {}

/// Whether the mode `now` allows more than `launch`'s permission mode. `None` too for a run whose mode is not judged.
pub(super) fn wider(launch: &hq::Launch, now: Option<&str>) -> Option<Wider> {
    if launch.codex_box().is_some() {
        return None;
    }
    let permission = launch.permission_mode?.as_str();
    let (engine, asked) = if launch.is_codex() {
        ("codex", engines::session_modes("codex", super::hq::codex_reach(permission)?))
    } else if launch.other_engine().is_none() {
        ("claude", std::slice::from_ref(&permission))
    } else {
        return None;
    };
    // Either adapter's id of the asked mode will do.
    if asked.iter().any(|asked| engines::mode_no_wider(engine, now, asked)) {
        return None;
    }
    Some(Wider { engine, asked: asked.first().copied()?, now: now.map(str::to_owned) })
}

/// Why a turn has already dropped one session for another, and may not again ([`Actor::replaced_this_turn`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Replaced {
    WiderMode,
}

/// The one replacement of a turn, from [`Actor::leave_wider_session`] to the turn's end.
#[derive(Debug, Clone)]
pub(super) struct Replacement {
    why: Replaced,
    /// The login entry and place whose session was dropped, and the session made for it.
    backup: Option<String>,
    slot: Option<String>,
    made: Option<String>,
    /// The dropped session. A primary account's stays stored until the new one's id takes its place, so `resolveThread`
    /// keeps naming it and answering hostBusy; the turn does not load it again.
    dropped: String,
}

/// Whether what the owner was let go on with (`kept`) covers session `sid` reporting `wider`: the same session and mode
/// asked, and a mode that allows no more than the one accepted (or still none).
fn covers(kept: &Value, sid: &str, wider: &Wider) -> bool {
    kept["sid"] == sid
        && kept["asked"] == wider.asked
        && match (wider.now.as_deref(), kept["now"].as_str()) {
            (None, None) => true,
            (Some(now), Some(accepted)) => engines::mode_no_wider(wider.engine, Some(now), accepted),
            _ => false,
        }
}

/// The environment that starts an unboxed Codex adapter in the agent's mode. It wins over the mode a loaded session
/// ended in, so that conversation is kept. The Zed adapter ignores it; `session/set_mode` is sent all the same.
pub(super) fn initial_mode_env(launch: &hq::Launch) -> Option<(String, String)> {
    if !launch.is_codex() || launch.codex_box().is_some() {
        return None;
    }
    let reach = super::hq::codex_reach(launch.permission_mode?.as_str())?;
    let mode = engines::session_modes("codex", reach).first()?;
    Some(("INITIAL_AGENT_MODE".to_owned(), (*mode).to_owned()))
}

impl Actor {
    /// Asks session `sid`, which `session/new` or `session/load` answered `res` for, into `launch`'s mode. Returns the
    /// mode it is in as far as the host can tell. An error ends the start and the process with it.
    pub(super) async fn hold_mode(&mut self, sid: &str, res: &Value, launch: &hq::Launch) -> Result<Option<String>> {
        let done = self.ask_mode(sid, res, launch).await;
        if done.is_err() {
            self.writer_kill_process().await;
        }
        done
    }

    async fn ask_mode(&mut self, sid: &str, res: &Value, launch: &hq::Launch) -> Result<Option<String>> {
        let permission = launch.permission_mode.map(hq::PermissionMode::as_str);
        if launch.codex_box().is_some() {
            self.set_codex_box_mode(sid, res, launch.run_network).await?;
        } else if launch.is_codex() {
            return self.set_codex_mode(sid, res, permission).await;
        } else if launch.other_engine().is_none() {
            return self.set_claude_mode(sid, res, permission).await;
        } else if let Some(engine) = launch.other_engine().filter(|e| engines::refuses_unbypassed(e)) {
            self.set_unbypassed_engine_mode(engine, sid, res).await?;
        }
        if self.conn.is_none() {
            return Err(acp::Failure::error(FailureKind::Timeout, "the agent didn't answer session/set_mode"));
        }
        Ok(None)
    }

    /// [`Self::hold_mode`] for a session just made: there is no older one to go back to, so a mode that is still wider
    /// goes to [`Self::still_wider`].
    pub(super) async fn hold_new_mode(
        &mut self,
        slot: Option<&str>,
        sid: &str,
        res: &Value,
        launch: &hq::Launch,
    ) -> Result<Option<String>> {
        let now = self.hold_mode(sid, res, launch).await?;
        if let Some(wider) = wider(launch, now.as_deref())
            && let Err(stopped) = self.still_wider(slot, sid, &wider)
        {
            // Never prompted, and not left in the process to be woken in that mode.
            self.writer_kill_process().await;
            return Err(stopped);
        }
        Ok(now)
    }

    /// Whether this chat is not the owner's alone. An invited person's, a room person's and a bot guest's conversations
    /// run on actors with that `person`. A bot guest asking in a room runs on the owner's actor (`chat::group::ask_agent`),
    /// so a room with an outside bot in it counts too.
    pub(super) fn for_outsider(&self) -> bool {
        let guest_in = |members: &[String]| members.iter().any(|m| self.hub.store.may_be_bot_guest(m));
        self.cfg.person.is_some()
            || match self.hub.store.bot(&self.lane.chat) {
                Ok(row) => row.is_some_and(|r| r.config.is_group() && guest_in(&r.config.members)),
                Err(_) => true,
            }
    }

    /// A new session that is still wider than the agent's mode: an outsider's chat does not start; the owner's goes on,
    /// is told, and is remembered. The owner's half is a default that waits for Kai: without the first condition it
    /// stops too.
    fn still_wider(&mut self, slot: Option<&str>, sid: &str, wider: &Wider) -> Result<()> {
        if self.for_outsider() {
            bail!(wider.clone());
        }
        let kept = json!({"sid": sid, "asked": wider.asked, "now": wider.now});
        self.set_lane_note(&self.accepted_key(slot), &kept.to_string());
        self.tell_wider(wider);
        Ok(())
    }

    fn tell_wider(&self, wider: &Wider) {
        let (name, asked, now) = (&self.cfg.name, wider.asked, wider.now());
        let text = format!(
            "{name} is set to the permission mode {asked}, but this chat runs in {now}, which allows more. It goes on. \
             To hold it to {asked}, choose a mode this engine offers for {name}, or move {name} to another engine."
        );
        self.notice(&text, NoticeStyle::Divider);
    }

    /// The session `sid`, just loaded for `slot`, is wider than the agent's mode. `true`: it was dropped, or the place
    /// was pointed back at this turn's new session, and the place is to be loaded again. `false`: the owner was let go on
    /// with it before, and still is.
    pub(super) async fn on_wider_load(&mut self, slot: Option<&str>, sid: &str, wider: &Wider) -> Result<bool> {
        let outsider = self.for_outsider();
        if !outsider && self.accepted(slot).is_some_and(|kept| covers(&kept, sid, wider)) {
            self.tell_wider(wider);
            return Ok(false);
        }
        let Some(done) = self.replaced.clone() else {
            if !self.wait_for_claim(sid).await {
                self.leave_wider_session(slot, sid, wider).await?;
            }
            return Ok(true);
        };
        // The turn's one replacement is used: no further session is made.
        let here = done.backup == self.serving && done.slot.as_deref() == slot;
        let back = done.made.filter(|made| here && made != sid && !outsider);
        // Under a claim the error gives it up, which stops the process; without one the session is let go here.
        if back.is_some() || self.writer.run.is_none() {
            self.let_go(sid, wider, false).await?;
        }
        // The process still holds the session it made, unless it was stopped for `sid` (a fork drops it from `loaded` only).
        let held =
            |made: &String| self.conn.as_ref().is_some_and(|c| c.loaded.contains_key(made)) || self.made_here(made);
        match back.filter(held) {
            Some(made) => {
                if let Some(conn) = self.conn.as_mut() {
                    conn.loaded.insert(made.clone(), Instant::now());
                }
                match self.serving.clone() {
                    None => self.set_session(slot, Some(&made)),
                    Some(entry) => {
                        self.backup_sessions.insert((entry, slot.unwrap_or_default().to_owned()), made);
                    }
                }
                Ok(true)
            }
            None => Err(wider.clone().into()),
        }
    }

    /// A wider load with no claim yet, in Writer mode: a terminal may hold `sid`, and only the core knows. So nothing
    /// takes its place here. The session is closed (not left loaded to be woken while the start waits), the start goes
    /// on to claim `sid`, waiting as any start does, and it is loaded and judged again under that claim
    /// (`writer_step7`), or not prompted at all (`begin_prompt`). `false`: replace it now. An engine that can't close
    /// it, or a close that failed, would hold it loaded through the wait, so it is replaced at once and a terminal
    /// holding it is not asked (a known gap, verification/threads/checks.tsv). The same for a backup's session, which
    /// the reload under a claim can't name.
    async fn wait_for_claim(&mut self, sid: &str) -> bool {
        let can = self.writer.run.is_none()
            && self.serving.is_none()
            && self.conn.as_ref().is_some_and(|c| c.writer.is_some() && c.sessions.close);
        if !can {
            return false;
        }
        self.close_session(sid).await;
        if self.conn.as_ref().is_none_or(|c| c.loaded.contains_key(sid)) {
            return false;
        }
        self.writer.judge = Some(sid.to_owned());
        self.turn_session = Some(sid.to_owned());
        true
    }

    /// Why this turn may not replace a session again, when it already has.
    pub(super) fn replaced_this_turn(&self) -> Option<Replaced> {
        self.replaced.as_ref().map(|r| r.why)
    }

    /// Stops serving `sid`: closed when the engine can, else its process is stopped, since left loaded the engine can
    /// still wake on it in that mode. A claim the turn holds is given up with the lock never free while `sid` can still
    /// write: a closed session before it, and a process that must stop inside [`Rel::Replaced`], before the lock is.
    /// `keep`: a closed session's claim stays, for the caller to give up once something has taken `sid`'s place; a
    /// stopped process's claim can't (it names that process). An error: the process did not stop, so the start fails and
    /// nothing takes the session's place.
    async fn let_go(&mut self, sid: &str, wider: &Wider, keep: bool) -> Result<()> {
        if self.conn.as_ref().is_some_and(|c| c.sessions.close) {
            self.close_session(sid).await;
        }
        // A process that went while it was asked to close counts as stopped: its claim is given up now.
        let stop = self.conn.as_ref().is_none_or(|c| c.loaded.contains_key(sid));
        let left = self.writer.run.is_some()
            && (stop || !keep)
            && self.writer_give_up(Rel::Replaced { stop }).await == Some(End::Abandoned);
        if stop {
            self.writer_kill_process().await;
        }
        if left {
            // Its turn was cancelled at the core: nothing begins it again.
            self.writer.acc = None;
            bail!(
                "This chat's session ran in {}, which allows more than {} has now ({}). Its process did not stop, so \
                 no new session was started and nothing was sent. Send it again once the process has gone.",
                wider.now(),
                self.cfg.name,
                wider.asked
            );
        }
        Ok(())
    }

    /// Drops the loaded session `sid` of `slot` for being wider than the agent's mode. A backup's id is forgotten here;
    /// the agent's own stays stored until the new one replaces it in one write ([`Replacement::dropped`]), so a crash
    /// or a failed start leaves the place on a session that is judged again, never on none. What else
    /// `forget_session_in` drops with an id goes now.
    async fn leave_wider_session(&mut self, slot: Option<&str>, sid: &str, wider: &Wider) -> Result<()> {
        tracing::info!(bot = %self.cfg.id, session = sid, asked = wider.asked, now = wider.now(), "session is wider than the agent's mode");
        self.let_go(sid, wider, true).await?;
        match self.serving.clone() {
            None => {
                self.forget_accepted(slot);
                self.backup_sessions.retain(|(_, s), _| s != slot.unwrap_or_default());
            }
            Some(entry) => {
                self.backup_sessions.remove(&(entry, slot.unwrap_or_default().to_owned()));
            }
        }
        // What the core binds to it moves onto the next one.
        self.writer.renewed |= slot == self.slot(&self.home).as_deref();
        if let Some(conn) = self.conn.as_mut()
            && conn.loaded.remove(sid).is_some()
            && conn.writer.is_some()
        {
            self.writer_forgot();
        }
        self.set_moved_off(slot, "*");
        self.replaced = Some(Replacement {
            why: Replaced::WiderMode,
            backup: self.serving.clone(),
            slot: slot.map(str::to_owned),
            made: None,
            dropped: sid.to_owned(),
        });
        // Work a restart cut off is never sent to another session (`begin_prompt`).
        let hidden = self.turn.is_some() && self.turn_prompt.as_ref().is_some_and(|p| p.1);
        // Nothing about what comes next: there is no new session yet, and there may be none.
        let then = if hidden { " The interrupted work was not resumed." } else { "" };
        let (name, asked, now) = (&self.cfg.name, wider.asked, wider.now());
        let text = format!(
            "This chat's session ran in {now}, which allows more than {name} has now ({asked}), so it was dropped.{then}"
        );
        // Told once the new session is prompted (`tell_dropped`). A restart before that says what became of the
        // message instead (`cut_off_notice`).
        let owed = json!({"on": self.serving, "text": text});
        self.set_lane_note(&self.owed_key(slot), &owed.to_string());
        Ok(())
    }

    fn owed_key(&self, slot: Option<&str>) -> String {
        lane_key("moved-off-note", &session_owner(&self.cfg), &self.lane_of(slot))
    }

    /// Says that `slot`'s session was dropped, if that is still to be said on the login account now served. In the
    /// store, so it outlives a parked start and a restart. Called when the new session is prompted, and when a turn
    /// ends without that, except one refused as wider (`start_failed`): there it stays owed.
    pub(super) fn tell_dropped(&mut self, slot: Option<&str>) {
        let key = self.owed_key(slot);
        let owed = self.hub.store.kv_get(&key).and_then(|v| serde_json::from_str::<Value>(&v).ok());
        if let Some(owed) = owed
            && owed["on"].as_str() == self.serving.as_deref()
            && let Some(text) = owed["text"].as_str()
        {
            self.set_lane_note(&key, "");
            self.notice(text, NoticeStyle::Divider);
        }
    }

    /// Whether a failed load of `sid` loses nothing the person knows of: it took a dropped session's place and was never
    /// prompted. With `*`, a cut-off turn's: the host went before it recorded which.
    pub(super) fn never_had(&self, slot: Option<&str>, sid: &str) -> bool {
        let cut_off = self.turn_prompt.as_ref().is_some_and(|p| p.1);
        self.moved_off(slot).is_some_and(|m| m == sid || (m == "*" && cut_off))
    }

    /// Whether `slot`'s stored session, or one being made, takes a dropped one's place and was never prompted. A key
    /// left by another session of the chat (a backup account's) is neither.
    pub(super) fn awaits_first_prompt(&mut self, slot: Option<&str>) -> bool {
        let Some(moved) = self.moved_off(slot) else { return false };
        moved == "*" || self.session_for(slot).is_some_and(|sid| sid == moved)
    }

    fn turn_note_key(&self, slot: Option<&str>) -> String {
        lane_key("cut-turn", &session_owner(&self.cfg), &self.lane_of(slot))
    }

    /// Kept of a turn that carries something new (a message, a wake, a routine run), for a restart that cuts it off:
    /// that its prompt has not gone out, and whether no message of the person's is in it. A turn going on with cut-off
    /// work notes nothing: what it goes on with may have been started.
    pub(super) fn note_turn_unsent(&self, slot: Option<&str>, entry_ids: &[String]) {
        let yours =
            entry_ids.iter().any(|id| self.hub.store.entry(id).is_some_and(|e| e.kind == EntryKind::User.as_str()));
        // A write that fails leaves no note, which reads as started.
        self.set_lane_note(&self.turn_note_key(slot), if yours { "unsent" } else { "unsent follow-up" });
    }

    /// Just before `session/prompt`: from here on the message may have been started. No note reads as started too.
    /// An error: the store still says it was not, so it must not go out.
    pub(super) fn note_turn_sending(&self, slot: Option<&str>) -> Result<()> {
        let key = self.turn_note_key(slot);
        if let Some(note) = self.hub.store.kv_get(&key).filter(|n| n.starts_with("unsent")) {
            self.hub.store.kv_set(&key, if note.ends_with("follow-up") { "follow-up" } else { "" })?;
        }
        Ok(())
    }

    /// What the person is told when a restart cut a turn off and its session had to be a new one because the one before
    /// ran wider. Nothing is prompted again for them: the work may be half done.
    fn cut_off_notice(&self, slot: Option<&str>) -> String {
        let note = self.hub.store.kv_get(&self.turn_note_key(slot)).unwrap_or_default();
        let unsent = note.starts_with("unsent");
        let name = &self.cfg.name;
        if note.ends_with("follow-up") {
            let (did, ask) =
                if unsent { ("started", "Ask") } else { ("finished", "Check what was already done, then ask") };
            return format!(
                "Kith restarted before {name} {did} a follow-up in this chat, and the chat had to start a new session. \
                 {ask} for it again if you still need it."
            );
        }
        let (did, send) =
            if unsent { ("started on", "Send") } else { ("finished", "Check what was already done, then send") };
        format!(
            "Kith restarted before {name} {did} your last message, and this chat had to start a new session. {send} it \
             again as a new message if you still need it."
        )
    }

    /// [`Self::cut_off_notice`] stands in for the plain notice that the session was dropped. A routine run says
    /// nothing here: it is reported as one that could not finish.
    pub(super) fn tell_cut_off(&mut self, slot: Option<&str>) {
        let text = self.active_routine.is_none().then(|| self.cut_off_notice(slot));
        self.forget_cut_off(slot);
        if let Some(text) = text {
            self.notice(&text, NoticeStyle::Divider);
        }
    }

    fn forget_cut_off(&self, slot: Option<&str>) {
        self.set_lane_note(&self.owed_key(slot), "");
        self.set_lane_note(&self.turn_note_key(slot), "");
    }

    /// The session this turn dropped from `slot` on the account now served.
    pub(super) fn dropped_wider(&self, slot: Option<&str>) -> Option<&str> {
        let done = self.replaced.as_ref()?;
        (done.backup == self.serving && done.slot.as_deref() == slot).then_some(done.dropped.as_str())
    }

    /// A load went through and the place keeps its session: a move that was begun and never made a session is over.
    pub(super) fn stayed(&self, slot: Option<&str>) {
        if self.moved_off(slot).as_deref() == Some("*") {
            self.set_moved_off(slot, "");
            // Nothing was dropped after all.
            self.set_lane_note(&self.owed_key(slot), "");
        }
    }

    /// Where what the owner was let go on with in `slot` is kept, apart for each login entry.
    fn accepted_key(&self, slot: Option<&str>) -> String {
        let what = format!("wider-ok.{}", self.serving.as_deref().unwrap_or_default());
        lane_key(&what, &session_owner(&self.cfg), &self.lane_of(slot))
    }

    fn accepted(&self, slot: Option<&str>) -> Option<Value> {
        // A test of what holds without the record.
        #[cfg(test)]
        if self.hub.store.kv_get("test.no-wider-record").is_some() {
            return None;
        }
        self.hub.store.kv_get(&self.accepted_key(slot)).and_then(|s| serde_json::from_str(&s).ok())
    }

    /// A session the owner was let go on with is judged again before an outsider's turn uses it.
    pub(super) fn judge_again_for_outsider(&mut self, slot: Option<&str>) {
        if self.for_outsider()
            && let Some(kept) = self.accepted(slot)
            && let (Some(sid), Some(conn)) = (kept["sid"].as_str(), self.conn.as_mut())
        {
            conn.loaded.remove(sid);
        }
    }

    fn set_lane_note(&self, key: &str, value: &str) {
        if let Err(error) = self.hub.store.kv_set(key, value) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't store the session's mode note");
        }
    }

    /// Where it is kept that `slot`'s chat was moved off a wider session and the new one has not been prompted: the
    /// login account it was on, a tab, then `*` until there is one and then its id. In the store, so it outlives a
    /// parked start, a retired actor and a restart. Another account's is not read: its sessions are others.
    fn moved_off_key(&self, slot: Option<&str>) -> String {
        lane_key("moved-off", &session_owner(&self.cfg), &self.lane_of(slot))
    }

    pub(super) fn moved_off(&self, slot: Option<&str>) -> Option<String> {
        let kept = self.hub.store.kv_get(&self.moved_off_key(slot))?;
        let (on, moved) = kept.split_once('\t')?;
        (on == self.serving.as_deref().unwrap_or_default() && !moved.is_empty()).then(|| moved.to_owned())
    }

    /// `value` empty: over.
    fn set_moved_off(&self, slot: Option<&str>, value: &str) {
        let on = self.serving.as_deref().unwrap_or_default();
        let kept = if value.is_empty() { String::new() } else { format!("{on}\t{value}") };
        self.set_lane_note(&self.moved_off_key(slot), &kept);
    }

    /// The chat starts over (New session, another folder, another login account): nothing of the old session is told
    /// to what comes next.
    pub(super) fn forget_moved_off(&self, slot: Option<&str>) {
        // Whichever account's.
        if self.hub.store.kv_get(&self.moved_off_key(slot)).is_some_and(|v| !v.is_empty()) {
            self.set_moved_off(slot, "");
        }
        self.forget_cut_off(slot);
        self.forget_accepted(slot);
    }

    fn forget_accepted(&self, slot: Option<&str>) {
        if self.accepted(slot).is_some() {
            self.set_lane_note(&self.accepted_key(slot), "");
        }
    }

    /// Whether the session `sid`, just made for `slot`, takes the place of a wider one.
    pub(super) fn succeeds_wider(&mut self, slot: Option<&str>, sid: Option<&str>) -> bool {
        if let Some(done) = self.replaced.as_mut()
            && done.backup == self.serving
            && done.slot.as_deref() == slot
        {
            done.made = sid.map(str::to_owned);
        }
        let Some(sid) = sid.filter(|_| self.moved_off(slot).is_some()) else { return false };
        self.set_moved_off(slot, sid);
        true
    }

    /// The latest messages, for the first prompt of a session that took a wider one's place. None in a room: the
    /// preface does not follow the room's reading rules.
    pub(super) fn moved_off_preface(&self) -> Option<String> {
        let slot = self.slot(&self.lane);
        if self.moved_off(slot.as_deref()) != self.turn_session || self.turn_session.is_none() {
            return None;
        }
        let room = self.active_group.is_some()
            || self.hub.store.bot(&self.lane.chat).ok().flatten().is_none_or(|r| r.config.is_group());
        if room { None } else { self.narrowed_preface() }
    }

    /// `sid` was prompted: it has been told.
    pub(super) fn moved_off_told(&self, slot: Option<&str>, sid: &str) {
        if self.moved_off(slot).as_deref() == Some(sid) {
            self.set_moved_off(slot, "");
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    fn launch(harness: &str, mode: &str) -> hq::Launch {
        hq::printed_launch(json!({"harness": harness, "permission_mode": mode}))
    }

    #[test]
    fn only_a_claude_or_unboxed_codex_run_is_judged() {
        assert_eq!(wider(&launch("claude", "auto"), Some("acceptEdits")), None);
        let over = wider(&launch("claude", "default"), Some("bypassPermissions")).unwrap();
        assert!(over.refusal().contains("default") && over.refusal().contains("bypassPermissions"), "{over}");
        assert!(wider(&launch("claude", "default"), None).is_some());
        // Either adapter's id of the asked mode.
        assert_eq!(wider(&launch("codex", "acceptEdits"), Some("auto")), None);
        assert_eq!(wider(&launch("codex", "acceptEdits"), Some("workspace-write")), None);
        assert!(wider(&launch("codex", "acceptEdits"), Some("agent")).is_some());
        assert_eq!(wider(&launch("codex", "bypassPermissions"), None), None);
        let other = hq::printed_launch(json!({"harness": "claude", "engine": "hermes", "permission_mode": "default"}));
        assert_eq!(wider(&other, None), None);
    }

    #[test]
    fn codex_starts_in_the_agents_mode_and_nothing_else_does() {
        let env = |harness, mode| initial_mode_env(&launch(harness, mode)).map(|(_, v)| v);
        assert_eq!(env("codex", "default").as_deref(), Some("read-only"));
        assert_eq!(env("codex", "auto").as_deref(), Some("workspace-write"));
        assert_eq!(env("codex", "bypassPermissions").as_deref(), Some("agent-full-access"));
        assert_eq!(env("claude", "default"), None);
    }
}
