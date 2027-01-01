//! Starting a turn and wrapping it up: final reply, notices, replies to waiters, alerts and memory.

use super::writer::Rel;
use super::{Actor, Cmd, Done, NoticeStyle, Queued, Seg};
use crate::agent::acp::{self, Incoming};
use crate::analytics::{self, TurnOutcome, TurnSource};
use crate::channels::text::used_pct;

use crate::chat::memory;
use crate::chat::tasks::TaskState;
use crate::hub::BotStatus;
use crate::remote::push::{self, AlertKind};
use crate::store::{EntryKind, Lane, now_ms};
use anyhow::{Context, Result, anyhow, bail};
use serde_json::json;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Said when the provider throttled a turn (Claude `rate_limit` with no rejected limit): not a spent plan.
const THROTTLED: &str =
    "Claude is rate-limiting requests right now (the account is not out of usage). Try again in a minute.";

impl Actor {
    /// The group room the current turn is in: memory loads for that room (a bot's own chat and threads are none).
    pub(super) fn memory_room(&self) -> Option<String> {
        self.active_group.as_ref().map(|g| g.lane.chat.clone())
    }

    /// The prompt for `text`: what the agent should hear first (its recall, a project change) and after.
    async fn compose(&mut self, text: &str) -> Result<String> {
        let recalled = self.first_message_recall(text).await;
        let lane = self.lane.clone();
        let recalled = match (self.team_turn(&lane), recalled) {
            (Some(t), Some(r)) => Some(format!("{t}\n\n{r}")),
            (t, r) => t.or(r),
        };
        let moved = self.project_context().await;
        let recalled = match (moved, recalled) {
            (Some(m), Some(r)) => Some(format!("{m}\n\n{r}")),
            (m, r) => m.or(r),
        };
        let prompt = self.compose_hq(text, recalled);
        Ok(match self.too_old_in_own_chat() {
            Some(note) => format!("{prompt}\n\n{note}"),
            None => prompt,
        })
    }

    /// The note for a person's 1:1 turn whose launch leaves older files out (`hq::split_chat_files`). A room turn's
    /// prompt carries its own (`chat::group`), and the owner's run is named no files.
    fn too_old_in_own_chat(&self) -> Option<&'static str> {
        let person = self.cfg.person.as_deref().filter(|_| self.memory_room().is_none())?;
        let files = crate::agent::hq::split_chat_files(&self.hub.store, &self.cfg.id, person);
        (!files.too_old.is_empty()).then(crate::chat::group::too_old_note)
    }

    /// A start the terminal's hold refused: the owner's own messages go to the wake queue, quietly (no notice, not
    /// failed), and the queue runs them as the thread's next turn. Whether they all did.
    async fn wait_for_terminal(&self, held: &crate::terminal::HeldByWriter, entry_ids: &[String]) -> bool {
        let owners_own = self.cfg.person.is_none()
            && held.code == "liveInTerminal"
            && self.active_group.is_none()
            && self.active_routine.is_none()
            && !entry_ids.is_empty();
        let Some(agent) = self.cfg.hq_agent.as_deref().filter(|_| owners_own) else { return false };
        // A wake's batch can mix a card's notice (the queue gives that one back by itself, see `start_failed`) with the
        // messages; any other entry is not ours to hold.
        let is_user = |id: &String| self.hub.store.entry(id).is_some_and(|e| e.kind == EntryKind::User.as_str());
        if !entry_ids.iter().all(|id| is_user(id) || crate::cards::resume::wake_carries(id)) {
            return false;
        }
        for id in entry_ids.iter().filter(|id| is_user(id)) {
            if let Err(error) = crate::cards::resume::wait_for_terminal(&self.hub, agent, id).await {
                tracing::warn!(error = format!("{error:#}"), "couldn't queue a message for a terminal thread");
                return false;
            }
        }
        true
    }

    /// Starts a turn in `lane` for the given user entries (none for a hidden turn). Stop and Shutdown still work
    /// while it starts (an install or a slow session load takes minutes): they end the start, and the agent process
    /// with it. Other commands wait until it is over, in order.
    pub(super) async fn start_turn(
        &mut self,
        lane: Lane,
        entry_ids: &[String],
        text: &str,
        hidden: bool,
        done_tx: &mpsc::UnboundedSender<Done>,
    ) -> Result<()> {
        // C5: no turn of any kind (message, room, ask, routine) starts for a host-native bot.
        self.cfg.refuse_native()?;
        self.start_entries = entry_ids.to_vec();
        self.writer_note_start(&lane, entry_ids, text, hidden);
        let stopping = |c: &Cmd| matches!(c, Cmd::Stop | Cmd::Shutdown);
        let cancelled = self.deferred.iter().any(stopping);
        if !cancelled && let Some(mut rx) = self.cmd_rx.take() {
            let (finished, arrived) = {
                let start = self.start_turn_inner(lane, entry_ids, text, hidden, done_tx);
                defer_while(start, &mut rx, stopping).await
            };
            self.cmd_rx = Some(rx);
            self.deferred.extend(arrived);
            if let Some(result) = finished {
                return result;
            }
        } else if !cancelled {
            return self.start_turn_inner(lane, entry_ids, text, hidden, done_tx).await;
        }
        // The half-started session may be anywhere (loading, installing): the process goes, the next turn starts a
        // fresh one.
        if let Some(c) = self.conn.take() {
            c.acp.kill().await;
        }
        for id in entry_ids {
            if self.hub.store.entry(id).is_some_and(|e| e.kind == EntryKind::User.as_str()) {
                self.set_user_status(id, crate::chat::status::RequestStatus::Cancelled);
            }
        }
        self.rec_start_cancelled();
        Err(StartCancelled.into())
    }

    async fn start_turn_inner(
        &mut self,
        lane: Lane,
        entry_ids: &[String],
        text: &str,
        hidden: bool,
        done_tx: &mpsc::UnboundedSender<Done>,
    ) -> Result<()> {
        // A terminal may have taken the thread since the message was accepted. Checked under the thread's lock, which
        // is also where the turn is marked running: `resolveThread` then either sees this turn or the terminal's
        // claim stops it. A refused message fails with a notice and the queue goes on.
        let (rt, begin_lane) = (self.rt.clone(), lane.clone());
        let begin = move |hub: &crate::hub::Hub| {
            hub.set_runtime(&rt, |r| {
                r.status = BotStatus::Working;
                r.lane = Some(begin_lane);
            });
        };
        // Writer mode: a thread a terminal holds is not refused here; the claim finds it held and the turn parks (design 1.3).
        let parks = self.writer_parks().await;
        if let Err(held) = crate::terminal::start_gate_in(&self.hub, &lane, parks, begin).await {
            // The owner's own messages wait for the terminal as wakes instead of failing: the queue starts their turn
            // once it lets go. Anything else (a bot guest's thread, a person's chat, a hidden or room turn) is refused.
            if self.wait_for_terminal(&held, entry_ids).await {
                return Err(held.into());
            }
            for id in entry_ids {
                if let Some(mut e) = self.hub.store.entry(id).filter(|e| e.kind == EntryKind::User.as_str()) {
                    e.data["status"] = json!(crate::chat::status::RequestStatus::Failed);
                    self.hub.set_entry(id, &e.data);
                }
            }
            let turn = self.hub.store.max_turn(&lane.chat);
            self.hub.add_entry(&lane, EntryKind::Notice, turn, &json!({"text": held.to_string(), "style": "error"}));
            // `start_failed` closes whatever this turn was for (a request, a room turn, a routine) and clears inflight.
            return Err(held.into());
        }
        let turn = entry_ids.last().and_then(|id| self.hub.store.entry(id)).map_or_else(
            || {
                self.hub.store.max_turn(&lane.chat)
                    + i64::from(self.active_group.is_some() || self.active_routine.is_some())
            },
            |e| e.turn,
        );
        // Only a person's own words to an hq agent say what the chat is about.
        let from_person =
            !hidden && self.active_group.is_none() && self.active_routine.is_none() && !entry_ids.is_empty();
        self.project_turn = if from_person { self.infer_project(&lane, entry_ids, text).await } else { None };
        let mut sent = Vec::new();
        for id in entry_ids {
            if let Some(mut e) = self.hub.store.entry(id).filter(|e| e.kind == EntryKind::User.as_str()) {
                // A wake's message is sent once its prompt is (`turn_started`): until then a failed start gives it
                // back to the queue, still waiting.
                if !crate::cards::resume::wake_carries(id) {
                    e.data["status"] = json!(crate::chat::status::RequestStatus::Sent);
                }
                if let Some(turn) = &self.project_turn {
                    e.data["projects"] = json!(turn.projects);
                }
                sent.push((id.clone(), e.data));
            }
        }
        self.lane = lane.clone();
        // The messages are marked sent and the send record saved `starting` in one write (see `sendrec`).
        self.rec_start(&sent, entry_ids, hidden, turn)?;
        self.hub.set_task_status(&lane, TaskState::Working);
        if !hidden {
            crate::hqmem::summary::resume(&self.hub, &lane);
        }
        self.turn = Some(turn);
        let source = if self.active_routine.is_some() {
            "routine"
        } else if self.active_group.is_some() {
            "room"
        } else if hidden {
            "hidden"
        } else {
            "message"
        };
        // A parked start that runs again goes on with its run (`writer_resume` sets `waited` around the call).
        self.run_begin(source, self.writer.waited.is_some());
        // The topic of what the owner sent: the turn's replies, cards and posts are written under it.
        let topic = self.next_topic.take().or_else(|| self.topic_of(entry_ids).filter(|_| from_person));
        // A routine run has no prompt entry; it is aside all the same (no Done push for it).
        let aside = self.active_routine.is_some()
            || entry_ids.iter().any(|id| self.hub.store.entry(id).is_some_and(|e| e.aside));
        self.start_turn_topic(&lane, topic, aside);
        // A parked start's replacement, which the line above cleared with the last turn's.
        self.replaced = self.writer.carried.take();
        self.project_divider();
        // Only the user's own words feed memory: not another bot's, a room's or a routine's.
        // The opening turn of a call the agent placed (`calls::greet`) is the host's, not the person's words.
        let greeting = !entry_ids.is_empty()
            && entry_ids.iter().all(|id| self.hub.store.entry(id).is_some_and(|e| e.data["greeting"] == true));
        let from_user = !hidden && !greeting && self.active_group.is_none() && self.active_routine.is_none();
        self.turn_call = (from_user || greeting)
            && !entry_ids.is_empty()
            && entry_ids.iter().all(|id| self.hub.store.entry(id).is_some_and(|e| e.data["via"] == "call"));
        self.turn_text = from_user.then(|| text.to_owned());
        self.turn_entries = if from_user { entry_ids.to_vec() } else { Vec::new() };
        self.stop_requested = false;
        self.secrets_turn = false;
        self.cancel_deadline = None;
        self.exit_tail = None;
        self.seg = Seg::None;
        self.tools.clear();
        self.plan_entry = None;
        self.plan_card = None;
        self.last_text = None;
        self.last_agent = None;
        self.files.summary = None;
        self.files.cancel();
        // A cut-off turn going on, or a parked start run again, keeps what was noted of it.
        if !hidden && self.writer.waited.is_none() {
            let slot = self.slot(&lane);
            self.note_turn_unsent(slot.as_deref(), entry_ids);
        }
        // A group turn has no live waiter after a host restart. Its persisted
        // notices are marked interrupted instead of silently repeating work.
        self.set_inflight(self.active_group.is_none() && self.active_routine.is_none());
        self.hub.set_runtime(&self.rt, |r| {
            r.status = BotStatus::Working;
            r.activity = if hidden { "Picking up where it left off…" } else { "Starting…" }.into();
            r.started_at = Some(now_ms());
            r.lane = Some(lane.clone());
            r.message = if from_user { entry_ids.last().cloned() } else { None };
        });

        self.turn_prompt = Some((text.to_owned(), hidden));
        self.turn_tried.clear();
        self.limit_seen = None;
        self.attempt_effects = false;
        self.exhausted = None;
        self.reuse_prompt = false;
        self.attempt_prompt = None;
        self.preface = None;
        self.begin_prompt(&lane, text, hidden, done_tx).await
    }

    /// The end of a turn that goes on with work a restart cut off, when the session it was in can't be used.
    ///
    /// `ours`: a wider session was dropped for it, and the person is told what became of the work.
    fn end_session_lost(&mut self, slot: Option<&str>, ours: bool) {
        // A message of the person's says it on itself (`sendrec`), so the line about "your last message" is not said too.
        let marked = self.rec_resumed();
        self.rec_end();
        if ours {
            // Not running any more before it is said, so a second restart says nothing again.
            if self.active_routine.is_none() {
                self.set_inflight(false);
            }
            if marked {
                self.tell_dropped(slot);
            } else {
                self.tell_cut_off(slot);
            }
        } else {
            self.tell_dropped(slot);
        }
        // A new session must never silently repeat an interrupted routine.
        self.finish_routine(
            crate::routines::Status::Interrupted,
            Some("The agent could not reload this run's saved session; inspect before retrying".into()),
            None,
        );
        self.run_end("failed", "session_lost", Some("the agent could not reload this run's saved session"));
        self.release_turn_claim();
        self.turn = None;
        self.end_turn_topic();
        if self.routine_completion.is_none() {
            self.set_inflight(false);
        }
        self.hub.set_runtime(&self.rt, |r| {
            r.status = BotStatus::Idle;
            r.activity = String::new();
            r.started_at = None;
            r.lane = None;
            r.message = None;
            r.session = None;
        });
    }

    /// Everything of a turn from getting its session on: a failed-over turn comes back here on the next entry (see
    /// `failover`).
    pub(super) async fn begin_prompt(
        &mut self,
        lane: &Lane,
        text: &str,
        hidden: bool,
        done_tx: &mpsc::UnboundedSender<Done>,
    ) -> Result<()> {
        let slot = self.slot(lane);
        // The last turn's end first: a room turn's end stops its process, and the session set up below must be the new process's.
        self.writer_settle_end().await;
        // Read before the session is set up, which records its own replacement.
        let moved_before = hidden && self.awaits_first_prompt(slot.as_deref());
        if let Some(deadline) = self.routine_deadline {
            tokio::time::timeout_at(tokio::time::Instant::from_std(deadline), self.ensure_session(slot.as_deref()))
                .await
                .context("routine session setup timed out")??;
        } else {
            self.ensure_session(slot.as_deref()).await?;
        }
        let session = self.turn_session.clone();
        // What the agent does on this session after the turn, by itself, belongs to this lane: unless the turn was
        // a room's, an ask's or a routine's.
        self.off_lane = (self.active_group.is_none() && self.active_routine.is_none()).then(|| lane.clone());
        self.hub.set_runtime(&self.rt, |r| r.session.clone_from(&session));
        if let Some(sid) = session.clone() {
            self.sync_call_model(&sid).await;
        }
        // One made in a dropped session's place and never prompted has not seen the cut-off work either.
        if hidden && (self.session_fresh || session.as_deref().is_some_and(|sid| self.never_had(slot.as_deref(), sid)))
        {
            // An account change since clears the key: then it is that change's case.
            let ours =
                (moved_before && self.moved_off(slot.as_deref()).is_some()) || self.replaced_this_turn().is_some();
            self.end_session_lost(slot.as_deref(), ours);
            return Ok(());
        }
        // Session-start chatter (banners, command lists) isn't part of the reply.
        // Some adapters (pi-acp) send it on a timer right after session/new.
        if self.session_fresh {
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
        if let Some(conn) = self.conn.as_mut() {
            while let Ok(inc) = conn.rx.try_recv() {
                if let Incoming::Request { id, .. } = inc {
                    let _ = conn.acp.respond_error(id, -32601, "not supported").await;
                }
            }
        }
        let sid = self.turn_session.clone().ok_or_else(|| anyhow!("no session"))?;
        self.claim_for_turn(&sid, lane).await?;
        // A session replaced under the claim is new as well: the cut-off work is not sent to it either. Nor is a message's
        // to any session but the one that has it.
        let replaced = self.replaced_this_turn().is_some();
        if hidden && (replaced || self.rec_elsewhere(self.turn_session.as_deref())) {
            self.writer_give_up(Rel::Abandon).await;
            self.end_session_lost(slot.as_deref(), replaced);
            return Ok(());
        }
        // Writer mode: a thread a terminal forked moves the turn to the session the lane follows now (step 7).
        let sid = self.turn_session.clone().ok_or_else(|| anyhow!("no session"))?;
        // Closed to be judged again under its claim (`wait_for_claim`), and no claim did: the core stopped being the writer
        // mid-start, and the files path judges nothing. The process goes too, or its stub has the next start wait again.
        if self.writer.judge.as_deref() == Some(sid.as_str()) {
            self.release_turn_claim();
            if let Some(c) = self.conn.take() {
                c.acp.kill().await;
            }
            bail!("this chat's session was not judged again, so the request was not run");
        }
        // Never a session the claim does not name: a claim and a prompt that part ways are what left a room's conversation wedged.
        if let Some(run) = self.writer.run.as_ref().filter(|r| r.conversation != sid) {
            bail!("the turn's claim names session {} but {sid} would be prompted", run.conversation);
        }
        let prompt = self.compose(text).await?;
        self.hub.set_runtime(&self.rt, |r| r.activity = "Thinking…".into());
        let acp = self.conn.as_ref().ok_or_else(|| anyhow!("agent not running"))?.acp.clone();
        let params = json!({
            "sessionId": sid,
            "prompt": [{"type": "text", "text": prompt}],
        });
        // A turn moved to a backup account starts again but is the same run.
        if let Some(id) = self.active_routine.as_ref().filter(|_| self.turn_tried.is_empty()) {
            self.hub.routines.mark_started(&self.hub.store, id)?;
            self.set_inflight(true);
        }
        self.note_turn_sending(slot.as_deref())?;
        // Saved before the prompt is written: a host that stops from here on shows the message "may not have been sent".
        if let Err(error) = self.rec_sending() {
            self.rec_failed_before_send();
            return Err(error);
        }
        // Written before this returns, so a Stop right after is sent after the prompt.
        let answer = acp.send("session/prompt", params).await?;
        self.moved_off_told(slot.as_deref(), &sid);
        self.tell_dropped(slot.as_deref());
        crate::cards::resume::turn_started(&self.hub, &self.start_entries);
        let done_tx = done_tx.clone();
        tokio::spawn(async move {
            let _ = done_tx.send(answer.response().await);
        });
        Ok(())
    }

    /// While a turn runs (in a thread or the main chat), the agent process holds the session: a writer claim for its pid keeps a terminal
    /// out, also after a host crash leaves the process behind (the claim is live as long as the process is).
    ///
    /// An app chat's session takes it before it loads (`ensure_hq_session`): that claim is the turn's.
    pub(super) async fn claim_for_turn(&mut self, sid: &str, lane: &Lane) -> Result<()> {
        // Writer mode: the core's claim and the stub's lock are the writer; `Ok(false)` is any other mode, which takes the file path.
        if self.writer_claim(sid, lane, false).await? {
            return Ok(());
        }
        // A turn the core queued is the core's to claim: it never runs on the files path.
        if self.writer.acc.as_ref().is_some_and(|a| a.pulled.is_some()) {
            return Err(anyhow!("this scheduled run is the core's: it runs only while the core is the writer"));
        }
        let pid = self.conn.as_ref().and_then(|c| c.acp.pid());
        if pid.is_some() && self.turn_claim.as_ref().is_some_and(|(held, by)| held == sid && Some(*by) == pid) {
            return Ok(());
        }
        self.release_turn_claim();
        let Some(pid) = pid else {
            return Ok(());
        };
        let state = self.hub.terminal.env().state;
        // A bot guest's conversation is held as a bot, so an app send and a terminal see who writes.
        let bot =
            lane.thread.as_deref().is_some_and(|r| self.hub.store.bot_conversation_of_thread(&lane.chat, r).is_some());
        let kind = if bot { crate::terminal::claim::Kind::Bot } else { crate::terminal::claim::Kind::App };
        // flock and `ps` block: not on an async worker thread.
        // The claim names the run's person (its bot's `person`, set by the host), so revoking them ends this process too,
        // also when a restarted host no longer knows it. The owner's runs carry none and are never swept.
        let (st, id, person, agent) = (state, sid.to_owned(), self.cfg.person.clone(), self.cfg.hq_agent.clone());
        // The run's folder, for the turn's session row in the core (flag on): the launch's, as the agent works in it.
        let cwd = self.conn_started_as.as_ref().map_or(self.cfg.cwd.clone(), |s| s.1.clone());
        let taken = tokio::task::spawn_blocking(move || {
            if let Some(p) = &person {
                // The warm process outlives the turn claim (and can outlive a crashed host): it stays findable.
                if let Err(error) = crate::terminal::claim::take_proc(&st, pid, p, agent.as_deref()) {
                    tracing::warn!(%error, "couldn't record a person's agent process");
                }
            }
            crate::terminal::claim::take_for_turn(
                &st,
                &id,
                kind,
                pid,
                false,
                person.as_deref(),
                agent.as_deref(),
                Some(&cwd),
            )
        })
        .await
        .unwrap_or_else(|e| Err(std::io::Error::other(e)));
        match crate::terminal::claim::judge_turn_claim(&taken, pid, lane.thread.is_none(), bot) {
            crate::terminal::claim::TurnClaim::Held => self.turn_claim = Some((sid.to_owned(), pid)),
            // A main-lane claim only keeps a terminal out; it never stops the turn (bots of one room or team may
            // hold the same session id, and a terminal can't attach to the main chat). Run without the claim.
            crate::terminal::claim::TurnClaim::Unclaimed => match &taken {
                Ok(Err(held)) => {
                    tracing::warn!(
                        holder = held.0.pid,
                        "main-lane turn runs without its writer claim: another holds it"
                    );
                }
                Err(error) => tracing::warn!(%error, "couldn't claim a session for a turn"),
                Ok(Ok(())) => {}
            },
            crate::terminal::claim::TurnClaim::Refused(code) => {
                let held = crate::terminal::HeldByWriter { code };
                self.notice(&held.to_string(), NoticeStyle::Error);
                return Err(held.into());
            }
            // The person was revoked after the gate checked: the turn does not run (core claims on).
            crate::terminal::claim::TurnClaim::Revoked => {
                self.notice("Access was revoked.", NoticeStyle::Error);
                return Err(anyhow!("revoked: the turn was refused"));
            }
        }
        Ok(())
    }

    /// The work item the first of `entry_ids` that has one belongs to (what the owner chose when sending it).
    pub(super) fn topic_of(&self, entry_ids: &[String]) -> Option<String> {
        entry_ids.iter().find_map(|id| self.hub.store.entry(id).and_then(|e| e.topic_id))
    }

    /// The turn running in `lane` belongs to `topic` (`None`: plain chat) and is `aside` or not, fixed from its prompt, until [`Self::end_turn_topic`].
    pub(super) fn start_turn_topic(&mut self, lane: &Lane, topic: Option<String>, aside: bool) {
        self.end_turn_topic();
        self.hub.set_turn_topic(lane, topic, aside);
        self.topic_lane = Some(lane.clone());
    }

    /// The turn is over, however it ended: its topic must not stamp a later turn's lines.
    pub(super) fn end_turn_topic(&mut self) {
        self.end_team_turn();
        self.next_topic = None;
        self.replaced = None;
        if let Some(lane) = self.topic_lane.take() {
            self.hub.set_turn_topic(&lane, None, false);
        }
    }

    pub(super) fn release_turn_claim(&mut self) {
        if self.writer.run.is_some() {
            self.writer_release();
            return;
        }
        self.writer.acc = None;
        if let Some((sid, pid)) = self.turn_claim.take() {
            let state = self.hub.terminal.env().state;
            crate::terminal::claim::release(&state, &sid, pid, false);
        }
    }

    pub(super) fn finish_turn(&mut self, done: &Done) {
        if self.turn.is_none() {
            return;
        }
        // A terminal thread's transcript now holds this turn: it isn't imported again.
        crate::terminal::host_turn_ended(&self.hub, &self.lane);
        self.after_turn(done);
        if let (Some(conn), Some(sid)) = (self.conn.as_mut(), &self.turn_session)
            && let Some(used) = conn.loaded.get_mut(sid)
        {
            *used = Instant::now();
        }
        self.files.cancel();
        self.flush(true);
        self.seg = Seg::None;
        self.end_plan_card();
        // Unanswered permission cards can't be answered after the turn.
        let ids: Vec<String> = self.perms.drain().map(|(k, _)| k).collect();
        // Cards nobody answered: an owner's gave up the turn's slot, which comes back with the dropped guard.
        self.parked_prompts.clear();
        // A room turn a revoke ended: a card that opened after the withdraw looked can't be answered either.
        if self.ended_by_access() {
            crate::cards::withdraw_room_person(&self.hub, self.cfg.person.as_deref().unwrap_or_default());
        }
        for id in ids {
            // A question with a card parks with its asker; an old one can't be answered and shows as expired.
            if crate::cards::park_entry(&self.hub, &id) {
                continue;
            }
            if let Some(mut e) = self.hub.store.entry(&id)
                && e.data["status"] == "pending"
            {
                e.data["status"] = "expired".into();
                self.hub.set_entry(&id, &e.data);
            }
        }
        let stopped = self.stop_requested || matches!(&done, Ok(v) if v["stopReason"] == "cancelled");
        // Tool calls the agent never closed out would spin forever in the trace.
        for entry_id in self.tools.values() {
            if let Some(mut e) = self.hub.store.entry(entry_id)
                && matches!(e.data["status"].as_str(), Some("pending" | "in_progress"))
            {
                e.data["status"] = if stopped || done.is_err() { "failed" } else { "completed" }.into();
                self.hub.set_entry(entry_id, &e.data);
            }
        }
        let mut final_text = None;
        let mut reply_entry = None;
        let routine = self.active_routine.is_some();
        let grouped = self.active_group.is_some() || routine;
        if let Some(id) = self.last_text.take().filter(|_| !stopped)
            && let Some(mut e) = self.hub.store.entry(&id)
        {
            let text = e.data["text"].as_str().map(str::to_owned);
            // A pass in a room stays in the trace; the room doesn't see it.
            if !(grouped && text.as_deref().is_none_or(crate::chat::group::is_pass)) {
                // A room turn that a newer message or Stop moved on from: the reply is kept, marked, and wakes nobody.
                if let Some(g) = &self.active_group {
                    // Saved with the `final` mark just below.
                    if let Some(conversation) = &g.conversation {
                        e.data["conversation"] = conversation.clone().into();
                    }
                    // A group routine's answer names its run: the room shows it as the routine's, and the repair finds it.
                    if let Some(routine) = &g.routine {
                        e.data["routine"] = routine.stamp();
                    }
                    e.data["epoch"] = g.epoch.into();
                    if !crate::chat::group::current(&self.hub.store, &g.lane, g.epoch) {
                        e.data["late"] = true.into();
                        let stopped = g
                            .conversation
                            .as_deref()
                            .and_then(|c| self.hub.store.conversation(c))
                            .is_some_and(|c| c.state == crate::store::ConvState::Stopped);
                        e.data["lateWhy"] = if stopped { "stopped" } else { "newer" }.into();
                    }
                }
                e.data["final"] = true.into();
                self.hub.set_entry(&id, &e.data);
                reply_entry = Some(id);
                final_text = text;
            }
        }
        // Posts this turn's run made on the Feed point at its reply, or at the message that started it when it made none.
        if self.active_group.is_none() {
            let since = self.hub.runtime(&self.rt).started_at.unwrap_or(0);
            let entry = reply_entry.clone().or_else(|| {
                self.start_entries
                    .iter()
                    .find(|id| self.hub.store.entry(id).is_some_and(|e| e.bot_id == self.lane.chat))
                    .cloned()
            });
            crate::feed::point_at_reply(
                &self.hub,
                &self.lane.chat,
                self.lane.thread.as_deref(),
                since,
                entry.as_deref(),
            );
        }
        // After the `final` marking above: `flush(true)` rewrote the open segment's data wholesale.
        if let (Some(id), Some(sid)) = (self.last_agent.take(), &self.turn_session)
            && let Some(pct) =
                context_percent(self.conn.as_ref().and_then(|c| c.usage.get(sid)).copied(), self.context_show)
        {
            tag_context(&self.hub, &id, pct);
        }
        let mut files_only = false;
        let mut said_entry = reply_entry.clone();
        if final_text.is_none()
            && let Some((entry, text)) = self.files.summary.take()
        {
            (said_entry, final_text, files_only) = (Some(entry), Some(text), true);
        }
        let stop_reason = match &done {
            Ok(v) => v["stopReason"].as_str().unwrap_or("end_turn").to_owned(),
            Err(_) => "error".into(),
        };
        match (&done, stop_reason.as_str()) {
            (Err(e), _) if !self.stop_requested => {
                let tail = self.exit_tail.take().filter(|t| !t.is_empty());
                if let Some(text) = self.exhausted.take() {
                    // Every account for this agent is out of usage: say who and until when, not the adapter's error.
                    // A person or a room reads no account.
                    let text = if self.cfg.person.is_some() {
                        tracing::warn!(bot = %self.cfg.id, error = %text, "out of usage");
                        text.for_person()
                    } else {
                        text.to_string()
                    };
                    self.notice(&text, NoticeStyle::Info);
                } else if self.throttle(done) {
                    self.notice(THROTTLED, NoticeStyle::Info);
                } else if !self.invite_sign_in(e) {
                    let detail = tail.map(|t| format!("\n\n{}", acp::truncate(&t, 1200))).unwrap_or_default();
                    if self.cfg.person.is_some() {
                        // As for a failed start: the error and the adapter's last words stay in the host log.
                        tracing::warn!(bot = %self.cfg.id, error = format!("{e:#}{detail}"), "the agent failed");
                        self.tell_person(NoticeStyle::Error, |owner| {
                            format!(
                                "The agent couldn't finish. Try again in a moment; if it keeps happening, tell {owner}."
                            )
                        });
                    } else {
                        self.notice(&format!("The agent failed: {e}{detail}"), NoticeStyle::Error);
                    }
                }
            }
            (_, "cancelled") | (Err(_), _) => self.notice("Stopped.", NoticeStyle::Info),
            (_, "max_tokens") => self.notice("The agent hit its output limit.", NoticeStyle::Info),
            (_, "max_turn_requests") => self.notice("The agent hit its step limit for this turn.", NoticeStyle::Info),
            (_, "refusal") => self.notice("The agent declined to continue.", NoticeStyle::Info),
            _ => {}
        }
        let routine_entry = reply_entry.clone();
        if let (Some(id), Some(text), "end_turn", false) = (reply_entry, &final_text, stop_reason.as_str(), stopped) {
            self.start_reply_card(id, text);
        }
        let failure = done.as_ref().err().filter(|_| !self.stop_requested);
        let failed = failure.is_some();
        if let Some(start) = self.active_group.as_ref().and_then(|g| g.routine.as_ref()) {
            // An answer it posted is the run's result, however the agent stopped after it.
            let why = if failed {
                Some("The agent failed.".to_owned())
            } else if routine_entry.is_none() && stop_reason != "end_turn" {
                Some(format!("The agent stopped before it answered ({stop_reason})."))
            } else {
                None
            };
            start.finished(&self.hub, stopped, why.as_deref(), routine_entry.as_deref());
        }
        self.report_turn(stopped, failure, &stop_reason);
        if routine {
            let (status, detail) = if self.routine_timed_out {
                (
                    crate::routines::Status::Failed,
                    Some("Routine exceeded its execution time limit; its agent process was stopped".into()),
                )
            } else if stopped {
                (crate::routines::Status::Cancelled, Some("Stopped by user".into()))
            } else if failed || stop_reason != "end_turn" {
                (
                    crate::routines::Status::Failed,
                    Some(format!("Routine did not finish ({stop_reason}); inspect the run conversation")),
                )
            } else {
                (crate::routines::Status::Succeeded, None)
            };
            let text = (status == crate::routines::Status::Succeeded).then(|| final_text.clone()).flatten();
            self.finish_routine(status, detail, text);
        }
        self.complete_group(if stopped || failed || stop_reason != "end_turn" {
            Err(anyhow!("turn did not complete ({stop_reason})"))
        } else {
            Ok(final_text.clone().zip(said_entry).map(|(text, entry)| crate::chat::group::GroupReply {
                text,
                files_only,
                entry,
            }))
        });
        // The reply of a run an @ started in a person chat goes there (`api::person_agents`): the model's own final text,
        // not a files summary, and only when the turn ended well.
        crate::api::person_agents::turn_done(
            &self.hub,
            &self.lane,
            self.turn,
            final_text.as_deref().filter(|_| !stopped && !failed && stop_reason == "end_turn"),
        );
        self.hub.set_task_status(&self.lane, TaskState::after_turn(stopped, failed, &stop_reason));
        if done.is_err() {
            self.writer_prompt_failed();
        }
        self.release_turn_claim();
        self.turn = None;
        self.rec_over(failed);
        // Read before the stamp is cleared: an aside lane (an ask, a brief, a routine run) has no "done" for Kai.
        let aside = self.hub.turn_stamp(&self.lane).aside;
        self.end_turn_topic();
        if self.routine_completion.is_none() {
            self.set_inflight(false);
        }
        if let (Some(user), Some(agent), "end_turn") = (self.turn_text.take(), &final_text, stop_reason.as_str()) {
            let turn = crate::chat::naming::Turn { user, agent: agent.clone() };
            let _ = self.tidier.send(memory::TidyEvent::Turn(turn));
        }
        self.hub.set_runtime(&self.rt, |r| {
            r.status = if failed { BotStatus::Error } else { BotStatus::Idle };
            r.activity = String::new();
            r.started_at = None;
            r.lane = None;
            r.message = None;
            r.session = None;
        });
        // A room turn's news comes from the group once the room is done (see `group`).
        let more = self.queue.iter().any(|q| matches!(q, Queued::User { .. }));
        if !self.stop_requested
            && !grouped
            && let Some(kind) = turn_alert(failed, &stop_reason, more, aside)
        {
            let body = final_text.unwrap_or_else(|| match kind {
                AlertKind::Done => "Finished.".into(),
                _ => "The agent didn't finish.".into(),
            });
            push::notify(&self.hub, &self.cfg, None, &self.cfg.name, &body, kind);
        }
    }
}

impl Actor {
    /// Hands the final reply to Jev, in the background, when the owner turned reply cards on and this run may have
    /// them (see `rich_card::jev`). The reply is already shown; the card is attached when and if Jev answers.
    fn start_reply_card(&self, entry_id: String, text: &str) {
        let run = crate::rich_card::jev::Run {
            owner: self.cfg.person.is_none() && self.active_routine.is_none(),
            owner_only_room: if self.cfg.is_group() || self.active_group.is_some() {
                self.run_members() == crate::agent::hq::Members::OwnerOnly
            } else {
                true
            },
            touched_secrets: self.secrets_turn
                || self.hub.runtime(&self.rt).started_at.is_none_or(|from| {
                    crate::rich_card::jev::raised_secret_card(&self.hub.store, &self.lane.chat, from)
                }),
        };
        if crate::rich_card::jev::refusal(&self.hub.store, run).is_some() {
            return;
        }
        tokio::spawn(crate::rich_card::jev::attach(self.hub.clone(), entry_id, text.to_owned(), None));
    }

    /// `turn_finished`, while the turn's start time is still in the runtime.
    pub(super) fn report_turn(&self, stopped: bool, failure: Option<&anyhow::Error>, stop_reason: &str) {
        let outcome = if stopped {
            TurnOutcome::Stopped
        } else if failure.is_some() {
            TurnOutcome::Failed
        } else if stop_reason == "end_turn" {
            TurnOutcome::Done
        } else {
            TurnOutcome::Incomplete
        };
        let source = if self.active_routine.is_some() {
            TurnSource::Routine
        } else if self.active_group.is_some() {
            TurnSource::Group
        } else {
            TurnSource::User
        };
        let started = self.hub.runtime(&self.rt).started_at.unwrap_or_else(now_ms);
        let ms = now_ms() - started;
        analytics::turn_finished(&self.hub, &self.cfg.backend, outcome, stop_reason, failure, source, ms);
        let said = match outcome {
            TurnOutcome::Done => "done",
            TurnOutcome::Stopped => "stopped",
            TurnOutcome::Failed => "failed",
            TurnOutcome::Incomplete => "incomplete",
        };
        self.run_end(said, stop_reason, failure.map(|e| format!("{e:#}")).as_deref());
    }
}

/// The context fullness to show on a reply: whole percent, once the session is at least `show` full.
/// None below that, with `show` off, or when the session's window size is unknown.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "token counts are far below 2^52 and a percent fits in i64"
)]
fn context_percent(usage: Option<(u64, u64)>, show: Option<f64>) -> Option<i64> {
    let (used, size) = usage?;
    let pct = used_pct(used as f64, size as f64)?;
    (pct >= show?).then(|| pct.round() as i64)
}

/// Merges `contextPercent` into the entry's data, keeping everything else the entry holds.
fn tag_context(hub: &crate::hub::Hub, id: &str, pct: i64) {
    if let Some(mut e) = hub.store.entry(id).filter(|e| e.kind == EntryKind::Agent.as_str()) {
        e.data["contextPercent"] = json!(pct);
        hub.set_entry(id, &e.data);
    }
}

/// A finished turn alerts once the user's work is done: not while their next message
/// is already queued. A turn that ended short of `end_turn` always reports the failure. An aside turn (not Kai's own
/// talk) finishes quietly: no Done push, but a failure still goes.
fn turn_alert(failed: bool, stop_reason: &str, more: bool, aside: bool) -> Option<AlertKind> {
    if failed || !matches!(stop_reason, "end_turn" | "cancelled") {
        return Some(AlertKind::Failed);
    }
    (stop_reason == "end_turn" && !more && !aside).then_some(AlertKind::Done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_hint_needs_enough_use_and_a_known_size() {
        assert_eq!(context_percent(Some((500, 1000)), Some(30.0)), Some(50));
        assert_eq!(context_percent(Some((300, 1000)), Some(30.0)), Some(30), "at the threshold");
        assert_eq!(context_percent(Some((299, 1000)), Some(30.0)), None, "below");
        assert_eq!(context_percent(Some((500, 1000)), None), None, "off");
        assert_eq!(context_percent(None, Some(30.0)), None, "no usage yet");
        assert_eq!(context_percent(Some((500, 0)), Some(0.0)), None, "unknown size");
        assert_eq!(context_percent(Some((1234, 10000)), Some(0.0)), Some(12), "rounds");
    }

    #[tokio::test]
    async fn the_tag_lands_on_one_entry_and_keeps_its_data() {
        let dir = std::env::temp_dir().join(format!("kith-hint-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        let identity = crate::remote::identity::Identity::load_or_create(&dir).unwrap();
        let hub = crate::hub::Hub::new(store, "hint-test".into(), identity, "test".into(), 0);
        let lane = Lane { chat: "bot".into(), thread: None };
        let first = hub.add_entry(&lane, EntryKind::Agent, 1, &json!({"text": "a", "final": false})).unwrap();
        let last =
            hub.add_entry(&lane, EntryKind::Agent, 1, &json!({"text": "b", "final": true, "files": [1]})).unwrap();
        tag_context(&hub, &last.id, 42);
        tag_context(&hub, &last.id, 43);
        let last = hub.store.entry(&last.id).unwrap();
        assert_eq!(last.data["contextPercent"], json!(43));
        assert_eq!((last.data["text"].as_str(), last.data["final"].as_bool()), (Some("b"), Some(true)));
        assert_eq!(last.data["files"], json!([1]));
        assert!(hub.store.entry(&first.id).unwrap().data.get("contextPercent").is_none());
        tag_context(&hub, "missing", 10);
    }

    #[test]
    fn only_finished_tasks_alert() {
        assert_eq!(turn_alert(false, "end_turn", false, false), Some(AlertKind::Done));
        assert_eq!(turn_alert(false, "end_turn", true, false), None, "next message queued");
        assert_eq!(turn_alert(false, "cancelled", false, false), None);
        assert_eq!(turn_alert(false, "max_turn_requests", false, false), Some(AlertKind::Failed));
        assert_eq!(turn_alert(false, "end_turn", false, true), None, "an aside turn sends no Done");
        assert_eq!(
            turn_alert(false, "max_turn_requests", false, true),
            Some(AlertKind::Failed),
            "a failure still goes"
        );
        assert_eq!(turn_alert(true, "error", true, false), Some(AlertKind::Failed));
    }
}

/// A Stop (or shutdown) ended the turn while it was starting: nothing failed.
#[derive(Debug)]
pub(super) struct StartCancelled;

impl std::fmt::Display for StartCancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("stopped before the agent started")
    }
}

impl std::error::Error for StartCancelled {}

/// Runs `start`, taking commands off `rx` meanwhile: they are not acted on but handed back, in order, to be handled
/// after it. Only a `stopping` one ends the wait early (then there is no result). This is what puts a
/// [`Cmd::RecheckProject`] that arrives during a launch behind it: the launch read the person's access before the cut,
/// the prompt goes, and the recheck then compares with the access as it is now (`recheck_project`). Every read of the
/// access and the prompt send are inside one start, so no cut slips between them.
async fn defer_while<R>(
    start: impl Future<Output = R>,
    rx: &mut mpsc::UnboundedReceiver<Cmd>,
    stopping: impl Fn(&Cmd) -> bool,
) -> (Option<R>, Vec<Cmd>) {
    let mut open = true;
    let mut arrived = Vec::new();
    tokio::pin!(start);
    loop {
        tokio::select! {
            result = &mut start => return (Some(result), arrived),
            cmd = rx.recv(), if open => match cmd {
                Some(cmd) => {
                    let stop = stopping(&cmd);
                    arrived.push(cmd);
                    if stop {
                        return (None, arrived);
                    }
                }
                None => open = false,
            },
        }
    }
}

#[cfg(test)]
mod defer_tests {
    use super::*;

    #[tokio::test]
    async fn a_recheck_sent_during_a_start_waits_for_the_start_and_comes_after_it() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let started = std::sync::atomic::AtomicBool::new(false);
        let start = async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            started.store(true, std::sync::atomic::Ordering::SeqCst);
            "prompt sent"
        };
        tx.send(Cmd::RecheckProject).unwrap();
        let (done, arrived) = defer_while(start, &mut rx, |c| matches!(c, Cmd::Stop)).await;
        assert_eq!(done, Some("prompt sent"), "the start ran to its end first");
        assert!(started.load(std::sync::atomic::Ordering::SeqCst));
        assert!(matches!(arrived.as_slice(), [Cmd::RecheckProject]), "and the recheck is handed back to run after it");
    }

    #[tokio::test]
    async fn a_stop_ends_the_wait_and_keeps_what_arrived_before_it_in_order() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        tx.send(Cmd::RecheckProject).unwrap();
        tx.send(Cmd::Stop).unwrap();
        let (done, arrived) = defer_while(std::future::pending::<()>(), &mut rx, |c| matches!(c, Cmd::Stop)).await;
        assert!(done.is_none());
        assert!(matches!(arrived.as_slice(), [Cmd::RecheckProject, Cmd::Stop]));
    }
}
