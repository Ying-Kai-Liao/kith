//! Commands from clients and the queue of turns waiting for the bot.

use super::{Actor, CANCEL_GRACE, Cmd, Done, NoticeStyle, Queued, RESUME_PROMPT, RoutineCompletion, inflight_key};
use crate::agent::{folder, own_memory};
use crate::chat::memory;
use crate::chat::router::{self, Route};
use crate::chat::status::RequestStatus;
use crate::hub::BotStatus;
use crate::market::requests;
use crate::store::{EntryKind, Lane, now_ms};
use anyhow::{Result, anyhow};
use serde_json::json;
use std::time::Instant;
use tokio::sync::mpsc;

impl Actor {
    pub(super) async fn on_cmd(&mut self, cmd: Cmd, done_tx: &mpsc::UnboundedSender<Done>) -> bool {
        // Anyone else's word ends a turn the agent started by itself, and theirs runs next: a message doesn't wait
        // behind background work. Only what the agent itself sends, and answers to its questions, go on inside it.
        if self.off_turn.is_some() {
            match &cmd {
                Cmd::SendFile { .. }
                | Cmd::Permission { .. }
                | Cmd::CardExpired { .. }
                | Cmd::IdleFor(_)
                | Cmd::StopIdle(_) => {}
                Cmd::Stop => {
                    self.stop().await;
                    self.end_off_turn();
                    return true;
                }
                _ => self.end_off_turn(),
            }
        }
        match cmd {
            Cmd::Routine(id) => {
                let acc = match self.hub.routines.pulled_of(&id) {
                    Some((turn, pulled)) => self.accept_pulled(turn, pulled).await,
                    None => self.accept(&[]).await,
                };
                self.queue.push_back(Queued::Routine(id, acc));
                if self.turn.is_none() {
                    self.next_in_queue(done_tx).await;
                }
            }
            Cmd::Send { lane, entry_id, text, route } => {
                if route {
                    self.route_later(&lane, &entry_id);
                }
                let acc = self.accept(&[]).await;
                let topic = self.topic_of(std::slice::from_ref(&entry_id));
                let correction = !route
                    && self.turn.is_some()
                    && !self.stop_requested
                    && self.hub.store.entry(&entry_id).is_some_and(|e| {
                        e.data["steerEntryId"]
                            .as_str()
                            .is_some_and(|id| steers_current(id, &self.turn_entries, self.lane == lane))
                    });
                self.queue.push_back(Queued::User {
                    lane,
                    entry_id: entry_id.clone(),
                    text,
                    alone: correction,
                    topic,
                    acc,
                });
                if correction {
                    self.apply_route(&entry_id, Route::Interrupt).await;
                }
                if self.turn.is_none() {
                    self.next_in_queue(done_tx).await;
                }
            }
            Cmd::WakeBatch { lane, items, by_id } => {
                // All of them before the first start, so an idle actor takes them as one turn. One accept for the batch: the
                // first entry's key and epochs are the turn's. A turn the core queued is begun by its id, as a routine's is.
                let acc = match by_id {
                    Some((turn, pulled)) => self.accept_pulled(turn, pulled).await,
                    None => self.accept(&[]).await,
                };
                // One topic for the batch, so it stays one turn.
                let topic = self.topic_of(&items.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>());
                for (entry_id, text) in items {
                    self.queue.push_back(Queued::User {
                        lane: lane.clone(),
                        entry_id,
                        text,
                        alone: false,
                        topic: topic.clone(),
                        acc: acc.clone(),
                    });
                }
                if self.turn.is_none() {
                    self.next_in_queue(done_tx).await;
                }
            }
            Cmd::Routed { entry_id, route } => self.apply_route(&entry_id, route).await,
            Cmd::Unsend { entry_id, reply } => {
                let _ = reply.send(self.unsend(&entry_id));
            }
            Cmd::Group(turn) => {
                // The people the turn runs for: the room's, when it is at room level.
                let level = crate::chat::room_turn::Level::Room;
                let people: Vec<String> =
                    turn.basis.as_ref().filter(|b| b.level() == level).map(|b| b.people.clone()).unwrap_or_default();
                let acc = self.accept(&people).await;
                self.queue.push_back(Queued::Group(turn, acc));
                if self.turn.is_none() {
                    self.next_in_queue(done_tx).await;
                }
            }
            Cmd::CancelGroup { chat, only } => {
                let theirs = |g: &crate::chat::group::GroupTurn| {
                    g.lane.chat == chat && only.as_ref().is_none_or(|own| own.covers(g))
                };
                // Dropping a queued turn's reply tells the room it won't come.
                self.queue.retain(|q| !matches!(q, Queued::Group(g, _) if theirs(g)));
                if self.active_group.as_ref().is_some_and(theirs) {
                    self.writer_drop_parked();
                    self.cancel_turn().await;
                }
            }
            Cmd::SendFile { paths, name, cancelled, reply } => match self.ensure_turn().await {
                Ok(()) => self.begin_file(paths, name, cancelled, reply),
                Err(error) => {
                    if self.off_turn_context() {
                        self.off_turn_failed(&super::offturn::file_label(&paths, name.as_deref()), &error);
                    }
                    let _ = reply.send(Err(error));
                }
            },
            Cmd::Stop => self.stop().await,
            Cmd::RecheckProject => self.recheck_project().await,
            Cmd::IdleFor(reply) => {
                let _ = reply.send(self.idle_for());
            }
            Cmd::StopIdle(reply) => {
                let _ = reply.send(self.stop_idle().await);
            }
            Cmd::Permission { entry_id, option_id } => self.answer_permission(&entry_id, option_id).await,
            Cmd::CardExpired { entry_id } => self.expire_permission(&entry_id).await,
            // A group lane's (see `Hub::send_cmd`): a room turn that runs finishes; the next one starts afresh.
            Cmd::NewSession if !self.is_main() => self.new_session_here(),
            Cmd::NewSession => {
                if self.turn.is_some() {
                    self.stop().await;
                }
                self.new_session_here();
                // Retain and summarize completed exchanges even when the user starts afresh. The chat shows no line
                // for it: the user just confirmed it.
                let _ = self.tidier.send(memory::TidyEvent::Flush);
            }
            Cmd::NewSessionIn { lane } => self.new_session_in(&lane).await,
            Cmd::Reconfigure(cfg) => {
                let mut cfg = *cfg;
                // A room person's actor runs as that person for as long as it lives: an edit of the bot (its whole config
                // arrives here) must not make it the owner's.
                if self.is_room_actor() {
                    cfg.person.clone_from(&self.cfg.person);
                }
                // The harness reads its own memory's switch when it starts: an agent that can resume its session
                // restarts into it, one that can't starts afresh.
                let memory_changed = own_memory::kept(&cfg) != own_memory::kept(&self.cfg);
                let resumes = self.conn.as_ref().is_none_or(|c| c.sessions.load);
                let restart = cfg.backend != self.cfg.backend
                    || cfg.command != self.cfg.command
                    || cfg.model != self.cfg.model
                    || cfg.model_options != self.cfg.model_options
                    || (memory_changed && !resumes);
                self.tools_changed |=
                    cfg.connectors != self.cfg.connectors || cfg.computer != self.cfg.computer || memory_changed;
                // Places with a folder of their own keep working in it; the rest follow the bot's default.
                let default_changed = folder::default_of(&cfg) != folder::default_of(&self.cfg);
                // Name, description and skill changes reach the agent as a profile update
                // on the next message (see `context`).
                self.cfg = cfg;
                if memory_changed {
                    // Claude Code's notes come or go on the memory screen.
                    memory::screen_changed(&self.hub, &self.cfg.id);
                }
                if restart {
                    self.files.cancel();
                    // A deliberate restart, not a failure: the cut-off turn ends as stopped (as a cancelled ask's does).
                    if self.turn.is_some() {
                        self.stop_requested = true;
                    }
                    if let Some(c) = self.conn.take() {
                        c.acp.kill().await;
                    }
                    for root in self.own_thread_roots() {
                        self.set_session(Some(&root), None);
                        self.forget_moved_off(Some(&root));
                    }
                    self.thread_sessions.clear();
                    // Its own chat's or group lane's session; a thread's went with the loop above.
                    if self.session_id.is_some() {
                        self.forget_session();
                        self.notice(
                            "The agent, model, command, folder or memory changed — the agent starts with a fresh context.",
                            NoticeStyle::Divider,
                        );
                    }
                    // A running prompt now fails; finish_turn reports it.
                } else if default_changed {
                    self.reset_inheriting().await;
                }
            }
            Cmd::ResetPlace { lane } => self.reset_place(&lane).await,
            Cmd::ForgetLoaded { lane } => self.forget_loaded(&lane),
            Cmd::Unpark => self.writer_kick(),
            Cmd::Shutdown => {
                self.writer_drop_parked();
                // A card's wake queued here never starts: the wake queue gets it back.
                let mut gone: Vec<String> = self.start_entries.clone();
                gone.extend(self.queue.iter().filter_map(|q| match q {
                    Queued::User { entry_id, .. } => Some(entry_id.clone()),
                    _ => None,
                }));
                crate::cards::resume::actor_gone(&self.hub, &gone);
                return false;
            }
        }
        true
    }

    /// Stops this place: its running turn and everything queued here. The bot's other places carry on.
    pub(super) async fn stop(&mut self) {
        // Routines run in the bot's own chat.
        if self.is_main() {
            if let Err(error) = self.hub.routines.cancel_queued(&self.hub.store, &self.cfg.id) {
                tracing::error!(error = format!("{error:#}"), "couldn't cancel queued routines");
            }
            if self.active_routine.is_none() {
                self.hub.routines.release(&self.cfg.id);
            }
        }
        self.rec_forget_resume();
        // Queued messages are dropped too: Stop means "stop everything here".
        let mut dropped = Vec::new();
        for queued in std::mem::take(&mut self.queue) {
            let Queued::User { entry_id, .. } = queued else { continue };
            self.set_user_status(&entry_id, RequestStatus::Cancelled);
            dropped.push(entry_id);
        }
        // A card's wake among them is not delivered later: the wake queue is told it is dropped (R8). Also when the
        // router's Stop ended this place, which no `stop_place` saw.
        crate::cards::resume::stopped_lane(&self.hub, &self.cfg.id, &self.home);
        crate::cards::resume::not_started(&self.hub, &dropped, false);
        self.writer_drop_parked();
        self.cancel_turn().await;
    }

    /// Ends what runs in a project this actor's person no longer has: the turn is stopped and the warm process dropped,
    /// so no shell of theirs lingers in it. Commands wait behind a start (`start_turn`), so a launch that read the access
    /// before the cut still ends here, after it began: this runs after the start and compares with the access now.
    /// Queued messages stay: they start again with the access they have then.
    async fn recheck_project(&mut self) {
        let (Some(person), Some(project)) = (self.cfg.person.clone(), self.conn_project.clone()) else { return };
        // A room person's run has the room's project by the room's rules (its members, `hq::room_projects`), not a share.
        if self.is_room_actor()
            || self.conn.is_none()
            || crate::agent::project_access::allowed(&self.hub.store, &person).await.contains(&project)
        {
            return;
        }
        tracing::info!(bot = %self.cfg.id, person, project, "a project they no longer have: its turn and process end");
        self.cancel_turn().await;
        if let Some(c) = self.conn.take() {
            c.acp.kill().await;
        }
        self.conn_project = None;
    }

    /// Where a message of the user's waits in the queue.
    fn queued_at(&self, entry_id: &str) -> Option<usize> {
        self.queue.iter().position(|q| matches!(q, Queued::User { entry_id: id, .. } if id == entry_id))
    }

    /// Takes a message of the user's back out of the queue, if it still waits here. Whether it did.
    fn unsend(&mut self, entry_id: &str) -> bool {
        let Some(p) = self.queued_at(entry_id) else { return false };
        self.queue.remove(p);
        // A wake carried it: the queue is told it is not coming.
        crate::cards::resume::unsent(&self.hub, entry_id);
        self.set_user_status(entry_id, RequestStatus::Cancelled);
        true
    }

    /// A message the user sent while this bot answers them in the same lane: asks the router, in the
    /// background, what it means for the running work. The message waits in the queue meanwhile.
    fn route_later(&self, lane: &Lane, entry_id: &str) {
        let (Some(task), true) = (self.turn_text.clone(), self.turn.is_some() && self.lane == *lane) else {
            return;
        };
        let typed = |id: &str| {
            self.hub.store.entry(id).and_then(|e| e.data["text"].as_str().map(str::to_owned)).unwrap_or_default()
        };
        let recent: Vec<String> = self
            .queue
            .iter()
            .filter_map(|q| match q {
                Queued::User { lane: l, entry_id, .. } if l == lane => Some(typed(entry_id)),
                _ => None,
            })
            .collect();
        let latest = typed(entry_id);
        let (hub, actor, entry_id) = (self.hub.clone(), self.rt.clone(), entry_id.to_owned());
        tokio::spawn(async move {
            let route = router::route(&hub, &task, &recent, &latest).await;
            if route != Route::Merge
                && let Err(error) = hub.send_to_actor(&actor, Cmd::Routed { entry_id, route })
            {
                tracing::warn!(actor, error = format!("{error:#}"), "couldn't apply a routed message");
            }
        });
    }

    /// Acts on the router's answer, if the message still waits (or, for Stop, if its turn runs).
    async fn apply_route(&mut self, entry_id: &str, route: Route) {
        let pos = self.queued_at(entry_id);
        match route {
            Route::Stop => {
                if let Some(p) = pos {
                    // It did its job by stopping; it isn't a message for the agent.
                    self.queue.remove(p);
                    self.set_user_status(entry_id, RequestStatus::Sent);
                } else if !self.turn_entries.iter().any(|id| id == entry_id) {
                    return;
                }
                self.stop().await;
            }
            Route::Interrupt => {
                // Only while the work it corrects still runs; otherwise it waits like any message.
                let (Some(p), Some(task)) = (pos, self.turn_text.clone()) else { return };
                let running_here = matches!(self.queue.get(p), Some(Queued::User { lane, .. }) if *lane == self.lane);
                if self.turn.is_none() || !running_here {
                    return;
                }
                let Some(Queued::User { lane, entry_id, text, topic, acc, alone }) = self.queue.remove(p) else {
                    unreachable!("position found a user message")
                };
                // The same work again, corrected, before anything else that waits.
                let text = router::redo(&task, &text);
                self.queue.push_front(Queued::User { lane, entry_id, text, alone, topic, acc });
                self.notice("Stopping to start again with your correction.", NoticeStyle::Info);
                self.cancel_turn().await;
            }
            Route::Separate => {
                if let Some(Queued::User { alone, .. }) = pos.and_then(|p| self.queue.get_mut(p)) {
                    *alone = true;
                }
            }
            Route::Merge => {}
        }
    }

    pub(super) fn set_user_status(&self, entry_id: &str, status: RequestStatus) {
        if let Some(mut e) = self.hub.store.entry(entry_id) {
            e.data["status"] = json!(status);
            self.hub.set_entry(entry_id, &e.data);
        }
    }

    /// Stops the running turn only (queued ones stay).
    pub(super) async fn cancel_turn(&mut self) {
        if self.turn.is_none() {
            return;
        }
        self.stop_requested = true;
        self.cancel_deadline.get_or_insert_with(|| Instant::now() + CANCEL_GRACE);
        self.files.cancel();
        let ids: Vec<String> = self.perms.keys().cloned().collect();
        for id in ids {
            self.answer_permission(&id, None).await;
        }
        if let (Some(c), Some(sid)) = (&self.conn, &self.turn_session) {
            let _ = c.acp.notify("session/cancel", json!({"sessionId": sid})).await;
        }
    }

    pub(super) async fn next_in_queue(&mut self, done_tx: &mpsc::UnboundedSender<Done>) {
        // A start parked for the core (Writer mode) stays first: nothing runs behind it.
        while self.turn.is_none()
            && self.routine_completion.is_none()
            && !self.queue.is_empty()
            && self.writer.parked.is_none()
        {
            // Every turn takes a slot from the gate first; without one this resumes when it is granted.
            if !self.have_room() {
                return;
            }
            match self.queue.front() {
                Some(Queued::Routine(..)) => {
                    let Some(Queued::Routine(id, acc)) = self.queue.pop_front() else {
                        unreachable!("front is a routine")
                    };
                    self.writer.acc = Some(acc);
                    self.active_routine = Some(id.clone());
                    self.routine_timed_out = false;
                    match self.hub.routines.begin(&self.hub, &self.cfg.id, &id) {
                        Ok(Some(prepared)) => {
                            self.routine_deadline = Some(Instant::now() + prepared.timeout);
                            let agent = self.cfg.hq_agent.as_deref().unwrap_or(&self.cfg.id).to_owned();
                            self.next_topic = self.hub.store.job_topic(&agent, &prepared.job, &prepared.name).ok();
                            let result = self.start_turn(prepared.lane, &[], &prepared.prompt, false, done_tx).await;
                            if let Err(error) = result {
                                self.start_failed(&error);
                            }
                        }
                        Ok(None) => {
                            self.active_routine = None;
                            self.hub.routines.release(&self.cfg.id);
                        }
                        Err(error) => {
                            let detail = self.routine_start_failure(&error);
                            self.finish_routine(crate::routines::Status::Failed, Some(detail), None);
                        }
                    }
                    continue;
                }
                Some(Queued::Group(..)) => {
                    let Some(Queued::Group(mut turn, acc)) = self.queue.pop_front() else {
                        unreachable!("front is a group turn")
                    };
                    self.writer.acc = Some(acc);
                    // A newer message in the room (or Stop) ended the room turn that queued this.
                    if turn.reply.is_closed() || !crate::chat::group::current(&self.hub.store, &turn.lane, turn.epoch) {
                        continue;
                    }
                    // A group routine's run starts only through its compare-and-set (`room_routines::Start::begin`); refused,
                    // its row stays queued and the clock composes it again.
                    if let Some(start) = turn.routine.as_mut()
                        && let Err(why) = start.begin(&self.hub, &self.cfg.id)
                    {
                        tracing::info!(bot = %self.cfg.id, why, "a group routine's run did not start");
                        continue;
                    }
                    // The room as it is now, fixed for the turn; one that is not the room the turn was written for is dropped (the
                    // room then counts it as a pass, and what its author asked is answered or told in its next step).
                    if let Err(why) = self.begin_room_turn(&turn).await {
                        tracing::info!(bot = %self.cfg.id, why, "a room turn did not start");
                        if let Some(start) = turn.routine.as_mut() {
                            start.refused(&self.hub);
                        }
                        continue;
                    }
                    let (lane, prompt) = (turn.lane.clone(), turn.prompt.clone());
                    self.active_group = Some(turn);
                    let result = self.start_turn(lane, &[], &prompt, false, done_tx).await;
                    if let Err(e) = result {
                        self.start_failed(&e);
                    }
                    continue;
                }
                _ => {}
            }
            // Messages sent while the agent worked go out together as its next turn
            // without crossing a bot request or another lane: each gets its own reply.
            let Some((lane, mut batch, acc)) = take_batch(&mut self.queue) else { continue };
            self.writer.acc = Some(acc);
            // A message taken back or stopped while it waited is not part of the turn.
            batch.retain(|(id, _)| {
                let wanted = self
                    .hub
                    .store
                    .entry(id)
                    .is_none_or(|e| e.kind != EntryKind::User.as_str() || e.data["status"] != "cancelled");
                if !wanted {
                    // A wake carried it: the queue is told it is not coming.
                    crate::cards::resume::unsent(&self.hub, id);
                }
                wanted
            });
            if batch.is_empty() {
                continue;
            }
            let ids: Vec<String> = batch.iter().map(|(id, _)| id.clone()).collect();
            let text = batch.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>().join("\n\n");
            // The owner's messages to an agent over its monthly limit wait under a card (ask, hold) or go on with a
            // line (tell); never refused.
            if self.limit_parks(&lane, &ids).await {
                continue;
            }
            if let Err(e) = self.start_turn(lane, &ids, &text, false, done_tx).await {
                self.start_failed(&e);
            }
        }
    }

    /// Whether the owner's messages `ids` wait under a limit card instead of running now: only for an owner's kith
    /// agent over its monthly limit with ask or hold (`limits`). Tell writes its line once a month and runs.
    async fn limit_parks(&mut self, lane: &Lane, ids: &[String]) -> bool {
        if self.cfg.person.is_some() || ids.is_empty() {
            return false;
        }
        // Allowed on the card: this run goes on.
        if ids.iter().all(|id| self.hub.store.entry(id).is_some_and(|e| e.data["limitAllowed"] == true)) {
            return false;
        }
        let Some(agent) = self.cfg.hq_agent.clone() else { return false };
        let Some(state) = crate::limits::over(&agent).await else { return false };
        if state["at"] == "tell" {
            if crate::limits::tell_due(&agent, state["month"].as_str().unwrap_or_default()) {
                let text = format!("{}; running anyway.", state["text"].as_str().unwrap_or_default());
                let turn = self.hub.store.max_turn(&lane.chat);
                self.hub.add_entry(lane, EntryKind::Notice, turn, &json!({"text": text, "style": NoticeStyle::Info}));
            }
            return false;
        }
        crate::limits::park(&self.hub, &self.cfg, lane, ids, &state);
        true
    }

    pub(super) fn start_failed(&mut self, e: &anyhow::Error) {
        // Writer mode: a begin the core cannot take yet parks the start; the item stays first and runs again (same turn id).
        if let Some(wait) = e.downcast_ref::<super::writer::WriterWait>()
            && self.writer_park(wait)
        {
            return;
        }
        let slot = self.slot(&self.lane);
        let wider = e.is::<super::session_mode::Wider>();
        // A start refused as wider says the refusal alone; the note that a session was dropped stays owed to the next
        // turn that prompts a new one.
        if !wider {
            self.tell_dropped(slot.as_deref());
        }
        // A claim this start holds was never prompted on: it is given up (the turn cancelled), not reported done.
        if self.writer.run.is_some() {
            self.writer.end = Some(super::writer::Rel::Abandon);
        }
        self.writer.start = None;
        let stopped = e.is::<super::turn::StartCancelled>();
        if self.turn.is_some() {
            self.report_turn(stopped, (!stopped).then_some(e), "start_failed");
        } else {
            // A parked start that is given up (a stop, a routine that expired, a room turn nobody waits for) has no turn
            // left to report, but it has a run to end.
            let (outcome, error) = if stopped { ("stopped", None) } else { ("failed", Some(format!("{e:#}"))) };
            self.run_end(outcome, "start_failed", error.as_deref());
        }
        let status = if stopped { crate::routines::Status::Cancelled } else { crate::routines::Status::Failed };
        if self.active_routine.is_some() {
            let detail = self.routine_start_failure(e);
            self.finish_routine(status, Some(detail), None);
        }
        if let Some(start) = self.active_group.as_ref().and_then(|g| g.routine.as_ref()) {
            start.finished(&self.hub, stopped, Some("The agent couldn't start."), None);
        }
        self.complete_group(Err(anyhow!("couldn't start: {e:#}")));
        if stopped {
            self.notice("Stopped.", NoticeStyle::Info);
        } else if let Some(none) = e.downcast_ref::<crate::agent::backups::NoAccount>() {
            let text = if self.cfg.person.is_some() {
                tracing::warn!(bot = %self.cfg.id, error = %none.0, "out of usage");
                none.0.for_person()
            } else {
                none.0.to_string()
            };
            self.notice(&text, NoticeStyle::Info);
        } else if let Some(refused) = e.downcast_ref::<crate::agent::hq::Refused>() {
            // The kernel said no for this person (not a member any more, or over their budget): it says why.
            self.notice(&crate::limits::refusal_notice(&self.hub.store, &self.cfg, &refused.0), NoticeStyle::Error);
            // At their budget: the owner gets a card in this chat to add to it.
            crate::limits::guest_refused(
                self.hub.clone(),
                self.cfg.clone(),
                self.lane.clone(),
                self.turn_entries.clone(),
                &refused.0,
            );
        } else if e.is::<crate::terminal::HeldByWriter>() {
            // `start_turn` already put the notice in the thread. A card's resume that was behind this turn is owed
            // again (the claim was refused, so its marker goes back) and shows who holds the session.
            crate::cards::resume::refused(&self.hub, &self.start_entries, self.turn_session.as_deref());
        } else if let Some(wider) = e.downcast_ref::<super::session_mode::Wider>() {
            // Said to anyone: it names only the two modes and the agent. The owner is told what to do about it.
            let text = if self.cfg.person.is_some() {
                wider.refusal()
            } else {
                wider.owners_refusal(&self.cfg.name, self.carries_message(&self.start_entries))
            };
            self.notice(&text, NoticeStyle::Error);
        } else if !self.invite_sign_in(e) {
            if self.cfg.person.is_some() {
                // An invited person or a room reads none of the error: it can name the owner's paths and accounts.
                tracing::warn!(bot = %self.cfg.id, error = format!("{e:#}"), "couldn't start the agent");
                self.tell_person(NoticeStyle::Error, |owner| {
                    format!("Couldn't start the agent. Try again in a moment; if it keeps happening, tell {owner}.")
                });
            } else {
                // `{:#}` keeps the reason ("starting `npx …`: EACCES"), not just "agent process exited".
                self.notice(&format!("Couldn't start the agent: {e:#}"), NoticeStyle::Error);
            }
        }
        // Any other start that failed gives its wake back too (M5); one the person stopped isn't offered again now.
        // A host-native bot's refusal and one of a wider session are final, like a Stop: the wake is dropped and its cards
        // withdrawn, not offered again. A retry would meet the same refusal, post it again and make another session
        // nothing prompts, and a core-queued turn refused before its claim would be retried without end. Whoever is
        // chatting: one start, one notice, and a waiting message of the wake reads Not sent.
        let final_refusal = self.cfg.is_native() || wider;
        crate::cards::resume::not_started(&self.hub, &self.start_entries, !(stopped || final_refusal));
        self.release_turn_claim();
        self.turn = None;
        self.rec_end();
        self.end_turn_topic();
        if self.routine_completion.is_none() {
            self.set_inflight(false);
        }
        // A terminal holding the thread is not an error of this bot: it goes on with its other places.
        let held = e.is::<crate::terminal::HeldByWriter>() || stopped;
        self.hub.set_runtime(&self.rt, |r| {
            r.status = if held { BotStatus::Idle } else { BotStatus::Error };
            r.activity = if held { String::new() } else { "Couldn't start".into() };
            r.started_at = None;
            r.lane = None;
            r.message = None;
            r.session = None;
        });
    }

    /// When `e` asks for signing in: marks the harness signed out and puts a sign-in card in the
    /// owner's chat (`requests::invite_agent_sign_in`), which sends this turn's messages again once the owner has
    /// signed in. An invited person or a room is told it waits on the owner, once per wait. Whether it did.
    pub(super) fn invite_sign_in(&self, e: &anyhow::Error) -> bool {
        let backend = &self.cfg.backend;
        let Some(h) = crate::agent::backends::harness(backend).filter(|_| crate::agent::acp::needs_sign_in(e)) else {
            return false;
        };
        crate::agent::backends::set_signed_in(backend, Some(false));
        // A room's turns hold no messages, so nothing of theirs goes out again.
        let entries: &[String] = if self.is_room_actor() { &[] } else { &self.turn_entries };
        match requests::invite_agent_sign_in(&self.hub, &self.cfg, &self.lane, backend, h.name, entries) {
            Ok(new) => {
                if new && self.cfg.person.is_some() {
                    let (name, again) = (h.name, !entries.is_empty());
                    self.tell_person(NoticeStyle::Info, move |owner| requests::waiting_line(owner, name, again));
                }
                true
            }
            Err(error) => {
                tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't ask to sign in");
                false
            }
        }
    }

    /// [`Self::notice`] for an invited person or a room, with a line that names the owner: the name has to be read, so
    /// the line is written from a task, in the lane and turn of now.
    pub(super) fn tell_person(&self, style: NoticeStyle, words: impl FnOnce(&str) -> String + Send + 'static) {
        let hub = self.hub.clone();
        let agent = self.cfg.hq_agent.as_deref().unwrap_or_default().to_owned();
        let mut data = json!({"style": style});
        let (lane, turn, stamp) = if let Some(turn) = self.turn {
            data["author"] = self.cfg.id.clone().into();
            (self.lane.clone(), turn, self.turn_stamp())
        } else {
            (self.home.clone(), hub.store.max_turn(&self.home.chat), None)
        };
        tokio::spawn(async move {
            let owner = hub.owner_name(&agent).await.unwrap_or_else(|| "the owner".into());
            data["text"] = words(&owner).into();
            hub.add_entry_from(&lane, EntryKind::Notice, turn, &data, stamp);
        });
    }

    /// A routine that couldn't start says why in its run's notice, which an invited person reads in their chat: for
    /// them it carries none of the error.
    fn routine_start_failure(&self, e: &anyhow::Error) -> String {
        if self.cfg.person.is_none() {
            return format!("Could not start routine: {e:#}");
        }
        tracing::warn!(bot = %self.cfg.id, error = format!("{e:#}"), "couldn't start a routine");
        "Could not start routine.".into()
    }

    pub(super) fn complete_group(&mut self, result: Result<Option<crate::chat::group::GroupReply>>) {
        if let Some(turn) = self.active_group.take() {
            let _ = turn.reply.send(result);
        }
        self.end_room_turn();
    }

    pub(super) fn finish_routine(
        &mut self,
        status: crate::routines::Status,
        detail: Option<String>,
        text: Option<String>,
    ) {
        if let Some(id) = self.active_routine.take() {
            self.routine_completion = Some(RoutineCompletion { id, status, detail, text });
            self.routine_deadline = None;
            self.retry_routine_completion();
        }
    }

    /// If SQLite is temporarily unavailable, keep the result and block this
    /// actor's next turn until the durable completion has been saved.
    pub(super) fn retry_routine_completion(&mut self) -> bool {
        let Some(completion) = &self.routine_completion else {
            return true;
        };
        match self.hub.routines.complete(
            &self.hub,
            &completion.id,
            completion.status,
            completion.detail.clone(),
            completion.text.clone(),
        ) {
            Ok(()) => {
                self.routine_completion = None;
                true
            }
            Err(error) => {
                tracing::error!(
                    error = format!("{error:#}"),
                    run = completion.id,
                    "couldn't save routine result; will retry"
                );
                false
            }
        }
    }

    /// Grok Bot's upgrade resume: the previous host process stopped mid-turn, so
    /// the agent is told, in the same session, to finish without redoing steps. A person's message it was answering goes
    /// along as the resume's record (`sendrec`): with no session that has it, it is held rather than prompted elsewhere.
    pub(super) async fn resume_interrupted(&mut self, lane: Lane, done_tx: &mpsc::UnboundedSender<Done>) {
        self.set_inflight(false);
        self.rec_resume(&lane);
        let saved = self.session_for(lane.thread.as_deref());
        // The session that has the message, or none: another one is not prompted to "carry on" with it.
        let elsewhere = self.rec_resumed() && {
            let now = self.session_for(self.slot(&lane).as_deref());
            self.rec_elsewhere(now.as_deref())
        };
        if saved.is_none() || elsewhere {
            if self.rec_resumed() {
                // A terminal's lines first: the answer may be among them.
                if let Err(error) = crate::terminal::sync_for_turn(&self.hub, &lane, "").await {
                    tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't catch up a thread");
                }
                self.rec_end();
            }
            if saved.is_none() {
                self.finish_routine(
                    crate::routines::Status::Interrupted,
                    Some("No saved agent session is available; inspect this run before retrying".into()),
                    None,
                );
            }
            return;
        }
        self.await_room().await;
        let prompt = if self.active_routine.is_some() {
            format!(
                "{RESUME_PROMPT} This is still a scheduled routine run. If its instruction permits silence and there is nothing to report, return exactly (pass)."
            )
        } else {
            RESUME_PROMPT.to_owned()
        };
        if let Err(e) = self.start_turn(lane, &[], &prompt, true, done_tx).await {
            self.start_failed(&e);
        }
    }

    /// Marks a turn in the bot's own chat or a thread as running across host restarts
    /// (see [`Self::resume_interrupted`]); the thread root rides along.
    pub(super) fn set_inflight(&self, on: bool) {
        let value = match (&self.lane.thread, on) {
            (_, false) => String::new(),
            (Some(root), true) => format!("{}\t{root}", now_ms()),
            (None, true) => now_ms().to_string(),
        };
        if let Err(error) = self.hub.store.kv_set(&inflight_key(&self.rt), &value) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't record the running turn");
        }
    }
}

/// A lane's messages that go out as one turn: `(entry id, text)` each, and the accept of the first.
type Batch = (Lane, Vec<(String, String)>, super::writer::Accept);

/// The messages at the front of the queue that go out together as the next turn, with their lane: the same lane, up to
/// and including one on a different subject (which goes alone); a message to another work item starts a turn of its own.
/// None when the front is not a user message.
fn take_batch(queue: &mut std::collections::VecDeque<Queued>) -> Option<Batch> {
    let Some(Queued::User { lane, acc, topic, .. }) = queue.front() else { return None };
    // The batch is one turn: its key and epochs are the first message's, and so is its work item.
    let (lane, acc, topic) = (lane.clone(), acc.clone(), topic.clone());
    let mut batch = Vec::new();
    // A turn the core queued is begun by its id: only its own entries ride with it (another turn's would lose their accept), and
    // it never rides on an earlier message's, which would drop its id.
    let own = |a: &super::writer::Accept| a.pulled.is_none() || a.turn == acc.turn;
    while let Some(Queued::User { lane: l, alone, topic: t, acc: a, .. }) = queue.front()
        && *l == lane
        && *t == topic
        && (batch.is_empty() || (!*alone && own(a) && (acc.pulled.is_some() || a.pulled.is_none())))
    {
        let alone = *alone;
        if let Some(Queued::User { entry_id, text, .. }) = queue.pop_front() {
            batch.push((entry_id, text));
        }
        if alone {
            break;
        }
    }
    Some((lane, batch, acc))
}

// If the preceding turn already ended, keep the follow-up queued without interrupting its successor.
fn steers_current(target: &str, running: &[String], same_lane: bool) -> bool {
    same_lane && running.iter().any(|id| id == target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    #[test]
    fn a_correction_only_interrupts_the_request_it_was_written_for() {
        let running = vec!["first".to_string(), "second".to_string()];
        assert!(steers_current("second", &running, true));
        assert!(!steers_current("earlier", &running, true));
        assert!(!steers_current("first", &running, false));
        assert!(!steers_current("first", &[], true));
    }

    fn user(lane: &Lane, id: &str, alone: bool) -> Queued {
        Queued::User {
            lane: lane.clone(),
            entry_id: id.into(),
            text: format!("t-{id}"),
            alone,
            topic: None,
            acc: super::super::writer::Accept::default(),
        }
    }

    #[test]
    fn a_wake_batch_queued_together_starts_as_one_turn() {
        let lane = Lane::in_thread("bot", "root");
        // What `Cmd::WakeBatch` pushes: a card's notice and two messages that waited for a terminal.
        let mut queue: VecDeque<Queued> = ["notice", "m1", "m2"].iter().map(|id| user(&lane, id, false)).collect();
        queue.push_back(user(&Lane::main("bot"), "other", false));
        let (got, batch, _) = take_batch(&mut queue).unwrap();
        assert_eq!(got, lane);
        assert_eq!(batch.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["notice", "m1", "m2"]);
        assert_eq!(queue.len(), 1, "another lane's message waits for its own turn");
    }

    #[test]
    fn a_turn_the_core_queued_never_rides_on_an_earlier_messages_accept() {
        use super::super::writer::{Accept, Pulled};
        let lane = Lane::main("bot");
        let pulled = |id: &str, turn: i64| Queued::User {
            lane: lane.clone(),
            entry_id: id.into(),
            text: format!("t-{id}"),
            alone: false,
            topic: None,
            acc: Accept::pulled(turn, Pulled { conversation: "acp:bot:".into(), person: String::new() }, None),
        };
        // A message that waited, then the wake: two turns, so the wake's turn id is not lost.
        let mut queue: VecDeque<Queued> = VecDeque::from([user(&lane, "m", false), pulled("n", 7), pulled("n2", 7)]);
        assert_eq!(take_batch(&mut queue).unwrap().1.len(), 1);
        let (_, batch, acc) = take_batch(&mut queue).unwrap();
        assert_eq!(batch.len(), 2, "the wake's own entries go together");
        assert_eq!(acc.turn, Some(7));
        // A message after the wake rides with it, and another wake turn does not.
        let mut queue: VecDeque<Queued> = VecDeque::from([pulled("n", 7), user(&lane, "m", false), pulled("o", 8)]);
        let (_, batch, acc) = take_batch(&mut queue).unwrap();
        assert_eq!(batch.len(), 2);
        assert_eq!(acc.turn, Some(7));
        assert_eq!(take_batch(&mut queue).unwrap().2.turn, Some(8));
    }

    #[test]
    fn a_message_on_another_subject_goes_alone() {
        let lane = Lane::main("bot");
        let mut queue: VecDeque<Queued> =
            VecDeque::from([user(&lane, "a", false), user(&lane, "b", true), user(&lane, "c", false)]);
        assert_eq!(take_batch(&mut queue).unwrap().1.len(), 1, "b is alone, so a stops before it");
        assert_eq!(take_batch(&mut queue).unwrap().1.len(), 1);
        assert_eq!(take_batch(&mut queue).unwrap().1.len(), 1);
        assert!(take_batch(&mut queue).is_none());
    }

    #[test]
    fn messages_to_different_topics_are_different_turns() {
        let lane = Lane::main("bot");
        let on = |id: &str, topic: Option<&str>| match user(&lane, id, false) {
            Queued::User { lane, entry_id, text, alone, acc, .. } => {
                Queued::User { lane, entry_id, text, alone, topic: topic.map(str::to_owned), acc }
            }
            other => other,
        };
        let mut queue: VecDeque<Queued> = VecDeque::from([
            on("a", Some("t1")),
            on("b", Some("t1")),
            on("c", Some("t2")),
            on("d", None),
            on("e", None),
        ]);
        assert_eq!(take_batch(&mut queue).unwrap().1.len(), 2, "a and b share a topic");
        assert_eq!(take_batch(&mut queue).unwrap().1.len(), 1, "c is another topic");
        assert_eq!(take_batch(&mut queue).unwrap().1.len(), 2, "plain chat goes together");
        assert!(take_batch(&mut queue).is_none());
    }
}
