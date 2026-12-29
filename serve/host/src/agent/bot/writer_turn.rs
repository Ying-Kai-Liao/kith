//! One turn in Writer mode on the actor: the claim (`begin`, then the transcript sync under the lock) and the end (the lock back,
//! then the report). The mode, the process and the accept are in `writer.rs`; the waits a begin can end in are in `writer_wait.rs`.

use super::Actor;
use super::writer::{
    Accept, Armed, OwnedTurn, Proc, Rel, Run, Seen, Stub, Watch, Why, WriterWait, chain, chain_opened, core, now_ms,
    orphaned, read_epochs, turn_of,
};
use crate::terminal::core_writer::{
    Begin, CoreWriter, Dropped, End, Ensured, Finished, Mode, Running, WarmStub, new_turn_key,
};
use crate::terminal::{pid_runs, proc_start};
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use tokio::sync::oneshot;

/// An end running on a blocking thread: the lock released, then the report.
pub(super) struct InFlight {
    /// What the end came to, the stub back, and the end it reported (decided on the blocking thread: see [`gone_for`]).
    rx: oneshot::Receiver<(Finished, Option<Stub>, End)>,
    run: Running,
}

/// The core's conversation of a room's join epoch as `hostclaim.ensure` answered it, kept by the actor that asked (a restart asks again, and
/// is answered the same one): a room turn is queued and claimed on it, never on a conversation the host named itself.
#[derive(Clone, Debug)]
pub(super) struct EpochConv {
    room: String,
    join: i64,
    conversation: String,
}

/// How many times a begin may be refused a session ([`Begin::Have`]) before the start gives up: the conversation's own, then the
/// host's own fresh one. A third refusal is a core that keeps contradicting itself.
const HAVES: u32 = 2;

/// The actor's Writer-mode state (one field of the actor).
#[derive(Default)]
pub(super) struct State {
    /// The epoch conversation of the room turn being started, once the core answered `hostclaim.ensure`.
    pub epoch: Option<EpochConv>,
    /// The session of this actor's own place was dropped (New session, a restart that starts afresh), or was dropped while no actor ran
    /// there (New session empties the stored session of a place with no actor, and the actor that starts there reads it: see
    /// `Actor::own_session_dropped`): the next begin on a session this process made sends `rebind`, so a conversation the core has bound
    /// to the dropped session (a room's epoch) moves onto it instead of being refused and pulling the place back to the old one. A place
    /// that never had a session is not renewed: the core's own `have` then points the host at the conversation's session.
    pub renewed: bool,
    /// The conversation the turn being started was begun on: where a parked start waits (`unpark` is the conversation's).
    pub conversation: Option<String>,
    /// The turn that holds its claim and the lock now.
    pub run: Option<Run>,
    /// What the item being started carries from its accept; kept through parks and a requeue after a usage limit.
    pub acc: Option<Accept>,
    pub end: Option<Rel>,
    pub ending: Option<InFlight>,
    /// An end the core did not take: sent again on the slow tick.
    pub lost: Vec<(Running, End)>,
    pub parked: Option<super::writer_wait::Parked>,
    /// The wait a resumed start came from (why, tries, since), while that start runs: a park that follows continues it.
    pub waited: Option<(Why, u32, std::time::Instant)>,
    /// A session found wider than the agent's mode before its claim (`Actor::wait_for_claim`): load it again under it.
    pub judge: Option<String>,
    /// The session a parked start had already replaced, from its resume to the turn's start (`writer_park`).
    pub carried: Option<super::session_mode::Replacement>,
    /// The arguments of the start in progress, kept so a park can start it again.
    pub start: Option<super::writer_wait::StartArgs>,
    /// `loaded` moved (a session forgotten): the next tick brings `warm_procs` in step.
    pub dirty: bool,
    pub tick: Option<std::time::Instant>,
}

impl State {
    /// Nothing of Writer mode is pending: the actor may rest (stop its agent, retire).
    pub(super) fn idle(&self) -> bool {
        self.parked.is_none() && self.ending.is_none() && self.lost.is_empty() && self.run.is_none()
    }
}

/// How a release ends the turn at the core: `how` is what the actor noted, `gone` whether the claim's process is gone, `room` whether
/// the actor is a room person's. The only ends that report `exit` are the 15 s kill, a process that died under its turn and a move to
/// the next account; a process that is still there ended an ordinary failed turn, which is `done`.
pub(super) fn end_for(how: Option<Rel>, gone: bool, room: bool) -> End {
    match how {
        Some(Rel::Killed) => End::Killed,
        Some(Rel::Died) if gone => End::Died,
        Some(Rel::OutOfUsage) => End::OutOfUsage,
        Some(Rel::Left | Rel::Replaced { .. }) => End::Left,
        Some(Rel::Abandon) => End::Abandoned,
        _ if room => End::Room,
        _ => End::Done,
    }
}

/// How long a prompt that failed waits for its process to go before the end is decided ([`Rel::Died`]).
const DIED_WITHIN: Duration = Duration::from_secs(2);

/// Whether the claim's process is gone, for [`end_for`]. A prompt that failed (`Died`) fails at the process's end-of-file, which a
/// killed process reaches while it is still exiting, or a zombie its parent has not reaped yet (both still run to `kill(pid, 0)`):
/// it is waited for, briefly, and a zombie counts as gone. A process still there after that ended an ordinary failed turn. The
/// other ends are decided as before. A process killed to replace its session ([`Rel::Replaced`]) is waited for the same way, and
/// is gone only when nothing of its group is left either.
pub(super) fn gone_for(how: Option<Rel>, pid: u32, started: &str) -> bool {
    if !matches!(how, Some(Rel::Died | Rel::Replaced { stop: true })) {
        return !pid_runs(pid);
    }
    let gone = || {
        matches!(kith_kernel::procstart::probe(pid), kith_kernel::procstart::Probe::Gone)
            && (how == Some(Rel::Died) || kith_kernel::procstart::orphan_group(pid, started).is_none())
    };
    let began = std::time::Instant::now();
    let until = began + DIED_WITHIN;
    #[cfg(test)]
    let mut shots = vec![100u128, 300, 1000];
    while !gone() && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(25));
        #[cfg(test)]
        if how == Some(Rel::Replaced { stop: true }) && shots.first().is_some_and(|t| began.elapsed().as_millis() >= *t)
        {
            ggdiag(pid, started, &format!("still there at {} ms", shots.remove(0)));
        }
    }
    let done = gone();
    #[cfg(test)]
    if how == Some(Rel::Replaced { stop: true }) {
        crate::terminal::core_writer::gglog(&format!(
            "leader {pid}: gone={done} after {} ms",
            began.elapsed().as_millis()
        ));
        if !done {
            ggdiag(pid, started, "at give-up");
            std::thread::sleep(Duration::from_secs(1));
            ggdiag(pid, started, "1 s later");
        }
    }
    done
}

/// TEMPORARY diagnostics: what is in the group.
#[cfg(test)]
fn ggdiag(pid: u32, started: &str, when: &str) {
    let out = std::process::Command::new("ps").args(["-A", "-o", "pid=,ppid=,pgid=,stat=,wchan=,args="]).output();
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    let rows: Vec<Vec<&str>> =
        text.lines().map(|l| l.split_whitespace().collect::<Vec<_>>()).filter(|r| r.len() > 5).collect();
    crate::terminal::core_writer::gglog(&format!(
        "{when}: leader {pid} probe {:?} orphan_group {:?}",
        kith_kernel::procstart::probe(pid),
        kith_kernel::procstart::orphan_group(pid, started)
    ));
    let want = pid.to_string();
    for r in rows.iter().filter(|r| r[0] == want || r[2] == want) {
        let mut chain = Vec::new();
        let mut parent = r[1];
        while let Some(p) = rows.iter().find(|p| p[0] == parent)
            && chain.len() < 6
        {
            chain.push(format!("{} {}", p[0], p[5]));
            parent = p[1];
        }
        crate::terminal::core_writer::gglog(&format!(
            "{when}: pid ppid pgid stat wchan args = {} | ancestors {chain:?}",
            r.join(" ")
        ));
    }
}

/// `exit` puts the turn back in the core's queue, and nothing in the host runs a requeued core turn: an end that reports it cancels the
/// turn after. A stop is the user's; a process that died ends the item as a failed turn does in Files mode (the item has already
/// failed by now, and what it did can't be repeated); a move goes on as a new turn on the backup's session.
pub(super) fn cancel_reason(end: End) -> Option<&'static str> {
    match end {
        End::Killed => Some("stopped"),
        End::Died => Some("process died"),
        End::OutOfUsage => Some("moved to the next account"),
        End::Left => Some("the session was forked"),
        // The stop of an abandon cancels the turn itself.
        End::Done | End::Room | End::Abandoned => None,
    }
}

/// The turn `exit` put back is not wanted again ([`cancel_reason`]): a cancel the core did not answer turns a taken end into a lost one,
/// so the slow tick sends both again (the report on an ended claim changes nothing).
pub(super) fn cancelled(core: &CoreWriter, run: &Running, end: End, finished: Finished) -> Finished {
    match (finished, cancel_reason(end).filter(|_| !run.keep)) {
        (Finished::Reported, Some(why)) if !core.cancel_turn(run.turn, why) => {
            Finished::ReportLost("the cancel of the turn did not reach the core".into())
        }
        (finished, _) => finished,
    }
}

/// The end report again (a lost one, or a stub that is gone), and the cancel that follows it.
pub(super) fn end_report(core: &CoreWriter, run: &Running, end: End) -> Finished {
    cancelled(core, run, end, core.retry_end(run, end))
}

/// The source of a turn at `hostclaim.enqueue`: one of the core's own (`conversations::claims::SOURCES`), which refuses any other.
/// The core reads a source for one thing: `schedule`, `wake` and `ask` turns are detached runs (pulled and run by the host as processes
/// of their own, and `wake` turns are also rolled back and fenced by that word). Any other source is a label, so what a turn may do
/// comes from its person, level and basis, never from this word.
/// - a turn in a room is `room`; the basis fields that make it a room turn travel with it (`room_fields`);
/// - a routine run the host starts itself (a run of its own store; one the core fired and the host pulled is not enqueued again) is
///   `schedule`, what the core calls the same routine when it fires it;
/// - a message in the chat and a turn the agent opens by itself in that lane (`off`) are `app`: the same lane, person and session as
///   the turn before. Not `wake`: that is the core's wake queue (an agent woken by a card or a request), which the agent's own
///   work never went through.
pub(super) fn source_of(off: bool, routine: bool, group: bool) -> &'static str {
    match (off, routine, group) {
        (false, true, _) => "schedule",
        (false, false, true) => "room",
        _ => "app",
    }
}

impl Actor {
    /// `begin` on the process's stub, on a blocking thread. The stub goes out of its [`Proc`] for the call and comes back. `Ok` is
    /// the answer and whether the process was restarted meanwhile (a stub that failed, or an account switch): its connection is
    /// then stale.
    async fn begin_on_stub(&mut self, core: &Arc<CoreWriter>, t: OwnedTurn) -> Result<(Begin, bool)> {
        let Some(proc) = self.conn.as_mut().and_then(|c| c.writer.as_mut()) else {
            bail!("the agent process has no stub")
        };
        let Some(mut stub) = proc.stub.take() else { bail!("the agent process is busy") };
        let gone = Arc::new(AtomicBool::new(false));
        let (tx, rx) = oneshot::channel();
        let (core, flag) = (core.clone(), gone.clone());
        // A task of its own: a start that is dropped (Stop) still has its blocking thread finish, and gives back what it holds.
        tokio::spawn(async move {
            let joined = tokio::task::spawn_blocking(move || {
                let (begin, restarted) = {
                    let mut armed = Armed::new(&mut stub, flag);
                    let begin = core.begin(&t.as_turn(), &mut armed);
                    (begin, armed.restarted())
                };
                (begin, restarted, stub, core)
            })
            .await;
            let Ok((begin, restarted, stub, core)) = joined else { return };
            if let Err((begin, _, mut stub)) = tx.send((begin, restarted, stub)) {
                let _ = tokio::task::spawn_blocking(move || orphaned(&core, &begin, &mut stub)).await;
            }
        });
        let mut watch = Watch::new(gone);
        let (begin, restarted, stub) = rx.await.map_err(|_| anyhow!("the begin was lost"))?;
        watch.disarm();
        if let Some(proc) = self.conn.as_mut().and_then(|c| c.writer.as_mut()) {
            proc.stub = Some(stub);
        }
        Ok((begin, restarted))
    }

    /// The `hostclaim.enqueue` fields of a room turn at room level: its basis (the people it runs for, each with the epoch read at
    /// accept), the room, the gen, the join, the author and the budget the chain opens with. A turn at owner level, or no room turn
    /// at all, sends none: it is a plain turn.
    fn room_fields(&self, seen: &Seen) -> Option<Value> {
        use crate::chat::room_turn::Level;
        let basis = self.turn_basis.as_ref().filter(|b| b.level() == Level::Room)?;
        let group = self.active_group.as_ref()?;
        let epochs: serde_json::Map<String, Value> = seen.basis.iter().map(|(p, e)| (p.clone(), json!(e))).collect();
        // `bind`: this host speaks the bind protocol, so a conversation named by another conversation's session is refused at the enqueue.
        let mut fields = json!({"level": "room", "basis": basis.people, "epochs": epochs, "room": basis.room, "gen": basis.room_gen,
                                "joinEpoch": basis.join_gen, "author": group.author, "bind": true});
        let (name, value) = chain(self.chain_root(), self.chain_budget());
        fields[name] = json!(value);
        Some(fields)
    }

    /// The conversation's own budget (what `send` granted it), which the first round opens the chain with.
    fn chain_budget(&self) -> i64 {
        let conversation = self.active_group.as_ref().and_then(|g| g.conversation.as_deref());
        conversation.and_then(|c| self.hub.store.conversation(c)).map_or_else(super::writer::budget, |c| c.budget)
    }

    /// The turn that opened the chain of the room conversation this turn belongs to (a round after the first follows it).
    fn chain_root(&self) -> Option<i64> {
        let conversation = self.active_group.as_ref()?.conversation.as_deref()?;
        super::writer::chain_root(&self.hub.terminal.env().state, conversation)
    }

    /// What the claim names the turn: its source for the core's rows.
    fn turn_source(&self, off: bool) -> &'static str {
        source_of(off, self.active_routine.is_some(), self.active_group.is_some())
    }

    /// The engine the core records a turn's conversation under.
    fn turn_engine(&self) -> &'static str {
        if self.cfg.backend == "codex" { "codex" } else { "claude" }
    }

    /// The core's conversation of the room turn's join epoch (`hostclaim.ensure`), asked once per epoch and kept: the host does not
    /// name a room's conversation by the session it loaded, which is what left a room wedged when a restart loaded another one. The
    /// core answers the epoch's own conversation whatever session it is bound to. Asked after the host's own may check
    /// (`begin_room_turn`); the revoke, basis and stopped-ask checks are the enqueue's and the claim's, and run before any bind.
    async fn epoch_conversation(&mut self, core: &Arc<CoreWriter>, turn: Option<i64>) -> Result<String> {
        let Some(basis) = self.turn_basis.as_ref() else { bail!("a room turn has no room") };
        let (room, join) = (basis.room.clone(), basis.join_gen);
        if let Some(kept) = self.writer.epoch.as_ref().filter(|e| e.room == room && e.join == join) {
            return Ok(kept.conversation.clone());
        }
        let (c, agent, engine, r) = (core.clone(), self.writer_agent(), self.turn_engine(), room.clone());
        match tokio::task::spawn_blocking(move || c.ensure_room(&agent, engine, &r, join)).await? {
            Ensured::Conversation(conversation) => {
                self.writer.epoch = Some(EpochConv { room, join, conversation: conversation.clone() });
                Ok(conversation)
            }
            Ensured::Down(_) => Err(WriterWait { why: Why::Core, turn }.into()),
            Ensured::Refused(why) => Err(anyhow!("the core refused the room's conversation: {why}")),
        }
    }

    /// The turn to begin, from what its item carried (the epochs are read now when it was accepted outside Writer mode). `rebind`: the
    /// core refused the session offered and this process made another ([`Begin::Have`]).
    async fn writer_turn(&mut self, core: &Arc<CoreWriter>, sid: &str, off: bool, rebind: bool) -> Result<OwnedTurn> {
        let basis: Vec<String> = self
            .turn_basis
            .as_ref()
            .filter(|b| b.level() == crate::chat::room_turn::Level::Room)
            .map(|b| b.people.clone())
            .unwrap_or_default();
        let mut acc = self.writer.acc.take().unwrap_or_else(Accept::unread);
        // A pulled turn runs as its own person (the core's turn names it), on the core's conversation.
        let principal =
            acc.pulled.as_ref().map_or_else(|| self.cfg.person.clone().unwrap_or_default(), |p| p.person.clone());
        if acc.pulled.is_some() && acc.turn.is_none() {
            self.writer.acc = Some(acc);
            bail!("a scheduled run the core queued has lost its turn id; it is not enqueued again");
        }
        let covers = |s: &Seen| basis.iter().all(|p| s.basis.iter().any(|(q, _)| q == p));
        if !acc.seen.as_ref().is_some_and(covers) {
            acc.seen = read_epochs(core.clone(), principal.clone(), basis).await;
        }
        let Some(seen) = acc.seen.clone() else {
            self.writer.acc = Some(acc);
            bail!("the revoke epochs can't be read: the core did not answer");
        };
        let room = self.room_fields(&seen);
        let deadline = self.routine_deadline.map(|d| {
            now_ms() + i64::try_from(d.saturating_duration_since(std::time::Instant::now()).as_millis()).unwrap_or(0)
        });
        let source = self.turn_source(off);
        let (conversation, session) = match (&acc.pulled, &room) {
            (Some(p), _) => (p.conversation.clone(), Some(sid.to_owned())),
            // A room turn goes to its epoch's conversation, the core's own id, and prompts the session it loaded.
            (None, Some(_)) => match self.epoch_conversation(core, acc.turn).await {
                Ok(conversation) => (conversation, Some(sid.to_owned())),
                Err(error) => {
                    self.writer.acc = Some(acc);
                    return Err(error);
                }
            },
            (None, None) => (sid.to_owned(), None),
        };
        self.writer.conversation = Some(conversation.clone());
        // A pulled schedule makes a fresh session for each fire and the core's conversation of the job holds the last fire's: it
        // always rebinds (the fresh session is no other conversation's, which the core checks). A pulled wake (a card answer, a
        // `ci:` result, a `kith ask` answer) is queued on the lane's conversation `acp:<bot>:<lane>`, which follows the lane rather
        // than a session of its own: it sends no `rebind`, so the core binds nothing and the wake prompts the lane's current
        // session. Bound strictly, the wake conversation's row (the lane's first wake's session, or the plain conversation's
        // session) would move the lane onto an old or fresh session.
        let fires = acc.pulled.is_some() && source == "schedule";
        // The place's session was dropped and this is the one made after it: no conversation holds it, and the core's, bound to the
        // dropped one, moves onto it.
        let renews = self.writer.renewed && self.made_here(sid);
        let wakes = acc.pulled.is_some() && !fires;
        let turn = OwnedTurn {
            id: acc.turn,
            conversation,
            session,
            rebind: (!wakes).then_some(rebind || fires || renews),
            agent: self.writer_agent(),
            engine: self.turn_engine().into(),
            source,
            person: principal,
            cwd: self.conn_started_as.as_ref().map_or_else(|| self.cfg.cwd.clone(), |s| s.1.clone()),
            revoke_seen: seen.principal,
            deadline,
            key: acc.key.clone(),
            room,
        };
        self.writer.acc = Some(acc);
        Ok(turn)
    }

    /// The claim of a turn about to prompt `sid` (or, `off`, one the agent started by itself) in Writer mode: `begin`, then the
    /// transcript sync under the lock (design 1.3 step 7). `Ok(false)`: the mode is not Writer (the caller takes the files path).
    /// A begin that cannot run now is a [`WriterWait`]; any other answer that is not `Running` is the error the start fails with.
    pub(super) async fn writer_claim(&mut self, sid: &str, lane: &crate::store::Lane, off: bool) -> Result<bool> {
        // First: settling the last turn's end can drop the connection (a room turn's end stops its process), and what is asked
        // next is whether the process has a stub.
        let had_process = self.conn.is_some();
        self.writer_settle_end().await;
        if had_process && self.conn.is_none() {
            bail!("the agent process is gone");
        }
        let Some(core) = self.conn.as_ref().and_then(|c| c.writer.as_ref()).map(|p| p.core.clone()) else {
            return Ok(false);
        };
        if self.writer.run.as_ref().is_some_and(|r| r.conversation == sid) {
            return Ok(true);
        }
        // Another session's claim of this turn (the account moved, a session was reloaded): given up first.
        if self.writer.run.is_some() {
            self.writer.end = Some(Rel::Left);
            self.release_turn_claim();
            self.writer_settle_end().await;
        }
        let mut sid = sid.to_owned();
        self.writer.conversation = None;
        // `rebind` is set only for a session this process made after the core refused the one it offered.
        let (mut moves, mut haves, mut rebind) = (0, 0, false);
        loop {
            self.sync_warm().await?;
            let t = self.writer_turn(&core, &sid, off, rebind).await?;
            // Read before the claim: what step 7 compares the thread's stored session with on a backup account.
            let stored = self.stored_before_claim(lane);
            // The account is known now (`writer_turn` picked it): a terminal on the thread holds the turn before it begins.
            if stored.is_some() {
                self.backup_thread_waits(lane).await?;
            }
            let opens = t.room.as_ref().is_some_and(|r| r.get("budget").is_some());
            // Named by its session: the conversation is the session's id, so another session is another conversation.
            let named = t.session.is_none();
            let (begin, restarted) = self.begin_on_stub(&core, t).await?;
            if let (Some(id), Some(acc)) = (turn_of(&begin), self.writer.acc.as_mut()) {
                acc.turn = Some(id);
            }
            if let (true, Some(id), Some(group)) = (opens, turn_of(&begin), self.active_group.as_ref())
                && let Some(conversation) = group.conversation.as_deref()
            {
                chain_opened(&self.hub.terminal.env().state, conversation, id);
            }
            if restarted {
                self.rebuild_after_restart(&core).await?;
            }
            let running = match begin {
                Begin::Running(r) => r,
                Begin::NotWriter { mode: Mode::Files | Mode::Shadow, .. } => return Ok(false),
                // The core will not bind the session this turn would prompt: it is not prompted. The conversation's own is loaded (or,
                // when that cannot be, a session of this process's own takes its place) and the same turn begins again. A turn named by
                // its session has no other conversation to go to: it is given up and the next begins on a fresh session's own.
                Begin::Have { turn, have, why } => {
                    haves += 1;
                    if haves > HAVES {
                        self.writer_cancel_turn_now(&core, turn).await;
                        bail!("the core would not bind a session to this conversation: {why}");
                    }
                    if named {
                        self.writer_cancel_turn_now(&core, turn).await;
                        self.begin_again();
                    }
                    (sid, rebind) = self.follow_core(lane, have.as_deref(), named).await?;
                    continue;
                }
                other => {
                    return Err(self.writer_refusal(other));
                }
            };
            self.writer.run = Some(Run { run: running, conversation: sid.clone() });
            self.writer.renewed = false;
            match self.writer_step7(lane, &sid, restarted, off, stored.as_deref()).await {
                Ok(None) => {
                    // A terminal that took the thread since the check above: its claim is on the main session, which this one (the
                    // backup's) does not see. The claim ends with the process alive and the turn waits, as the core's `held` does.
                    if stored.is_some()
                        && let Err(wait) = self.backup_thread_waits(lane).await
                    {
                        self.writer_give_up(Rel::Left).await;
                        self.begin_again();
                        return Err(wait);
                    }
                    return Ok(true);
                }
                Ok(Some(next)) => {
                    moves += 1;
                    if moves >= 3 {
                        bail!("the session moved under the turn three times");
                    }
                    // The load under the claim ended on another session. One this process made (the claimed one could not be loaded) is
                    // the host's own for a conversation the core has bound to the one that could not: it begins with `rebind`.
                    rebind = !named && self.made_here(&next);
                    sid = next;
                }
                // Past the claim and the lock the start cannot go on: they are given up, not left in `run`.
                Err(error) => {
                    self.writer_give_up(Rel::Abandon).await;
                    return Err(error);
                }
            }
        }
    }

    /// The core refused the session a begin offered (`Begin::Have`): points the lane at the session the core says the conversation
    /// is bound to (`have`) and loads it again. With no `have` (the session offered is another conversation's), or for a turn named
    /// by its session (`named`: the session is its conversation's name, so the conversation's own session is no one to go back to),
    /// the lane keeps none and the load starts a fresh one. A load that ends on a session of this process's own (the conversation's
    /// could not be loaded, or there was none) is made for a conversation the core has bound to another: the next begin sends `rebind`
    /// for it, which the core grants only for a session no conversation holds. Returns the session the lane follows now and whether
    /// the next begin rebinds.
    async fn follow_core(
        &mut self,
        lane: &crate::store::Lane,
        have: Option<&str>,
        named: bool,
    ) -> Result<(String, bool)> {
        let have = have.filter(|_| !named);
        let slot = self.slot(lane);
        match self.serving.clone() {
            None => self.set_session(slot.as_deref(), have),
            Some(entry) => {
                let key = (entry, slot.clone().unwrap_or_default());
                match have {
                    Some(have) => self.backup_sessions.insert(key, have.to_owned()),
                    None => self.backup_sessions.remove(&key),
                };
            }
        }
        self.writer_reload(lane).await?;
        let next = self.turn_session.clone().ok_or_else(|| anyhow!("no session"))?;
        let rebind = !named && self.made_here(&next) && have != Some(next.as_str());
        Ok((next, rebind))
    }

    /// Whether the process made `sid` itself (`session/new`): no conversation can hold it yet, and the core grants a rebind to it.
    pub(super) fn made_here(&self, sid: &str) -> bool {
        self.conn.as_ref().and_then(|c| c.writer.as_ref()).is_some_and(|p| p.made.contains(sid))
    }

    /// Cancels the queued turn a begin gave up on, and waits for the core to hear it.
    async fn writer_cancel_turn_now(&self, core: &Arc<CoreWriter>, turn: i64) {
        let core = core.clone();
        let _ = tokio::task::spawn_blocking(move || core.cancel_turn(turn, "no session to bind")).await;
    }

    /// Step 7, after `Begin::Running`: a new process loads its session under the lock, then the transcript sync. `Ok(None)`: the turn
    /// may prompt `sid`. `Ok(Some(session))`: the thread left `sid` (a fork): the claim is given up and the turn begins again, as a
    /// new turn, on `session`.
    async fn writer_step7(
        &mut self,
        lane: &crate::store::Lane,
        sid: &str,
        restarted: bool,
        off: bool,
        stored: Option<&str>,
    ) -> Result<Option<String>> {
        let claim = self.writer.run.as_ref().map(|r| r.run.claim);
        let judge = !off && self.writer.judge.take_if(|s| s == sid).is_some();
        if restarted || judge {
            // A new process has loaded nothing: its session loads under the lock, as a reload does.
            if let Some(next) = self.reload_under_claim(lane, sid, claim).await? {
                return Ok(Some(next));
            }
        }
        // On a backup account `sid` is the backup's session, which only this actor holds: the thread's stored session is the main
        // account's (or none), so it is compared with what it was when the start began, and what a terminal wrote to it
        // is not the backup session's to reload.
        let mut synced = match stored {
            // A thread of a room (or of another chat than the bot's own): no terminal holds it, and the sync reads the thread's
            // session under the chat's own key, where this actor (which stores under the bot's) never wrote: it would read as a reset.
            _ if lane.thread.is_some() && self.slot(lane).is_none() => crate::terminal::Synced::Unchanged,
            None => crate::terminal::sync_for_turn(&self.hub, lane, sid).await?,
            Some(stored) => match crate::terminal::sync_for_turn(&self.hub, lane, stored).await? {
                crate::terminal::Synced::Moved => crate::terminal::Synced::Unchanged,
                // A fork of the main session leaves the backup's alone; a reset of the thread (no session stored now) is the
                // thread starting over, as on the main account.
                crate::terminal::Synced::Forked { session } if !session.is_empty() => {
                    crate::terminal::Synced::Unchanged
                }
                other => other,
            },
        };
        // A claim of someone else on this conversation above the last this process ran under (a lock-only `--direct` run leaves no
        // transcript line the sync above could see) means the same: the session loads again, on any lane. For an off-turn turn too:
        // its engine is then stopped below, not left on stale context.
        if synced == crate::terminal::Synced::Unchanged
            && !restarted
            && let Some(claim) = claim
            && self.newer_claim(sid, claim).await
        {
            synced = crate::terminal::Synced::Moved;
        }
        // An off-turn turn's engine is already writing `sid`: it cannot be moved to another session or made to load this one again,
        // so anything but `Unchanged` is an error, and the caller stops the process (check-in MUST 6).
        if off && synced != crate::terminal::Synced::Unchanged {
            bail!("the session moved under a turn the agent started by itself");
        }
        match synced {
            crate::terminal::Synced::Unchanged => {
                self.note_ran(sid, claim);
                Ok(None)
            }
            crate::terminal::Synced::Moved => {
                if let Some(c) = self.conn.as_mut() {
                    c.loaded.remove(sid);
                }
                self.reload_under_claim(lane, sid, claim).await
            }
            crate::terminal::Synced::Forked { .. } => {
                // The claim is on the session the thread left: ended with the process alive (an abandon would have the core kill it),
                // and the turn begins again, as a new one, on the lane's session.
                self.writer_give_up(Rel::Left).await;
                if let Some(root) = lane.thread.as_deref() {
                    self.thread_sessions.remove(root);
                }
                // On a backup the thread was reset (a fork never gets here): its session there is gone too.
                if let Some(entry) = self.serving.clone() {
                    self.backup_sessions.remove(&(entry, self.slot(lane).unwrap_or_default()));
                }
                if let Some(c) = self.conn.as_mut() {
                    c.loaded.remove(sid);
                }
                self.writer_reload(lane).await?;
                let next = self.turn_session.clone().ok_or_else(|| anyhow!("no session"))?;
                self.begin_again();
                Ok(Some(next))
            }
        }
    }

    /// A turn on a backup account in a thread of the bot's own chat waits while a terminal holds the thread. The core says `held`
    /// only for the session the turn claims, and that is the backup's own, which no terminal can have: the terminal holds the
    /// thread's stored (main account's) session, so the thread's own gate is asked. Tried again on the tick (`Why::Retry`): the
    /// core never parked the turn, so nothing would unpark it (`Why::Terminal` waits for that).
    async fn backup_thread_waits(&self, lane: &crate::store::Lane) -> Result<()> {
        let (Some(_), Some(root)) = (self.serving.as_ref(), self.slot(lane)) else { return Ok(()) };
        match crate::terminal::send_gate(&self.hub, &lane.chat, &root, true).await {
            Ok(crate::terminal::SendGate::Free) => Ok(()),
            // Held by a terminal, or by a claim the gate cannot read or that is a bot's own on the main session: not now.
            Ok(crate::terminal::SendGate::Waits) | Err(_) => Err(WriterWait { why: Why::Retry, turn: None }.into()),
        }
    }

    /// The thread's stored session as it is now, when a backup account answers and the lane is a thread (step 7 compares with it).
    fn stored_before_claim(&self, lane: &crate::store::Lane) -> Option<String> {
        self.serving.as_ref()?;
        self.slot(lane)?;
        Some(self.hub.store.kv_get(&crate::store::lane_key("session", &lane.chat, lane)).unwrap_or_default())
    }

    /// The session loads again under the claim `sid` was begun with. A load that could not load it (a session no turn has prompted
    /// has no transcript) starts another, and the turn's claim names a session that is not the one that would be prompted: the claim
    /// is given up and the turn begins again on the new one, as after a fork. A session is never prompted that its claim does not name.
    async fn reload_under_claim(
        &mut self,
        lane: &crate::store::Lane,
        sid: &str,
        claim: Option<i64>,
    ) -> Result<Option<String>> {
        if let Err(error) = self.writer_reload(lane).await {
            // Given up for a replacement that then failed: a turn the core queued was put back, and nothing runs it.
            let queued = self.writer.acc.as_ref().filter(|a| a.pulled.is_some()).and_then(|a| a.turn);
            if let (None, Some(turn), Some(core)) = (&self.writer.run, queued, core(&self.hub)) {
                self.writer_cancel_turn_now(&core, turn).await;
            }
            return Err(error);
        }
        let next = self.turn_session.clone().ok_or_else(|| anyhow!("no session"))?;
        if next == sid {
            self.note_ran(sid, claim);
            return Ok(None);
        }
        // Not given up already (a replaced session whose process was stopped is). A replaced one's claim was kept until
        // here, when its place is taken; a turn the core queued keeps its id.
        if self.writer.run.is_some() {
            let slot = self.slot(lane);
            if self.dropped_wider(slot.as_deref()) == Some(sid) {
                self.writer_give_up(Rel::Replaced { stop: false }).await;
            } else {
                self.writer_give_up(Rel::Left).await;
                self.begin_again();
            }
        }
        Ok(Some(next))
    }

    /// The next begin is a new turn (a given-up one is cancelled), with a key of its own.
    fn begin_again(&mut self) {
        if let Some(acc) = self.writer.acc.as_mut() {
            acc.turn = None;
            acc.key = new_turn_key();
        }
    }

    /// Whether someone else claimed `sid` since this process last ran a turn on it (`CoreWriter::claim_since`). No record: the
    /// session was loaded outside a begin (`claim_before_load` only registers the row) and nobody can say what wrote since, so it
    /// reads as moved, once per session per process (not one the process made itself). A restart records its own load first.
    async fn newer_claim(&mut self, sid: &str, claim: i64) -> bool {
        let Some(proc) = self.conn.as_ref().and_then(|c| c.writer.as_ref()) else { return false };
        // A session this process made has no claim of anyone else to look for.
        let Some(after) = proc.ran.get(sid).copied() else { return !proc.made.contains(sid) };
        let (core, sid) = (proc.core.clone(), sid.to_owned());
        tokio::task::spawn_blocking(move || core.claim_since(&sid, after, claim)).await.unwrap_or(true)
    }

    /// The process has loaded `sid` as of this turn's claim (recorded after a load went through).
    fn note_ran(&mut self, sid: &str, claim: Option<i64>) {
        if let (Some(claim), Some(proc)) = (claim, self.conn.as_mut().and_then(|c| c.writer.as_mut())) {
            proc.ran.insert(sid.to_owned(), claim);
        }
    }

    /// Gives up the claim the turn holds without having prompted: the lock back, the claim ended, the turn cancelled (`how`: [`Rel::Abandon`]
    /// stops the claim, which has the core kill its process; [`Rel::Left`] reports `exit` and leaves the process alone).
    pub(super) async fn writer_give_up(&mut self, how: Rel) -> Option<End> {
        if self.writer.run.is_some() {
            self.writer.end = Some(how);
            self.release_turn_claim();
        }
        self.writer_settle_end().await
    }

    /// Loads the lane's session again in the process (it moved, or the process is a new one). Boxed: `ensure_session` reaches
    /// `claim_before_load`, which is not `writer_claim`, but the types see one cycle.
    async fn writer_reload(&mut self, lane: &crate::store::Lane) -> Result<()> {
        let slot = self.slot(lane);
        Box::pin(self.ensure_session(slot.as_deref())).await
    }

    /// What a begin that did not run the turn comes to for the start: a wait, or the error it fails with.
    fn writer_refusal(&mut self, b: Begin) -> anyhow::Error {
        use crate::terminal::core_writer::Parked;
        let wait = |why, turn| -> anyhow::Error { WriterWait { why, turn }.into() };
        match b {
            Begin::Running(_) | Begin::NotWriter { mode: Mode::Files | Mode::Shadow | Mode::Writer, .. } => {
                anyhow!("not a refusal")
            }
            Begin::NotWriter { turn, .. } | Begin::CoreDown { turn, .. } => wait(Why::Core, turn),
            Begin::Queued { turn } => wait(Why::Claim, Some(turn)),
            Begin::Retry { turn, .. } => wait(Why::Retry, Some(turn)),
            Begin::Parked { turn, why } => {
                wait(if why == Parked::TerminalLive { Why::Terminal } else { Why::Lock }, Some(turn))
            }
            Begin::Dropped { why: Dropped::Revoked, .. } => {
                self.notice("Access was revoked.", super::NoticeStyle::Error);
                anyhow!("revoked: the turn was refused")
            }
            Begin::Dropped { why: Dropped::Budget, said, .. } => {
                self.notice(&format!("This conversation's turn budget is spent. {said}"), super::NoticeStyle::Info);
                anyhow!("the turn budget is spent")
            }
            // Cancelled or expired meanwhile, or the conversation's ask was stopped: the person stopped it.
            Begin::Dropped { why: Dropped::NotWaiting | Dropped::Stopped, .. } => super::turn::StartCancelled.into(),
            Begin::Dropped { why: Dropped::Refused, said, .. } => anyhow!("the core refused the turn: {said}"),
            Begin::Exhausted { text } => crate::agent::backups::NoAccount(text.into()).into(),
            Begin::Failed { why, .. } => anyhow!("{why}"),
            Begin::Have { why, .. } => anyhow!("the core would not bind a session to this conversation: {why}"),
            Begin::LockStuck { why } => {
                self.conn = None;
                anyhow!("the agent's session lock could not be released ({why}); the agent was stopped")
            }
        }
    }

    /// A stub that was restarted under a begin has a new process: its connection (and what it had loaded) is the old one's. A new
    /// connection on the new process, registered as the first one was.
    async fn rebuild_after_restart(&mut self, core: &Arc<CoreWriter>) -> Result<()> {
        #[cfg(not(unix))]
        {
            let _ = core;
            bail!("Writer mode needs Unix");
        }
        #[cfg(unix)]
        {
            let Some(old) = self.conn.as_mut() else { bail!("the agent process is gone") };
            let run_grant = old.run_grant.take();
            let Some(proc) = old.writer.as_mut() else { bail!("the agent process has no stub") };
            let Some(mut stub) = proc.stub.take() else { bail!("the agent process is busy") };
            let (pid, acp) = (stub.pid(), stub.acp());
            let Some(rx) = stub.take_incoming() else { bail!("the restarted stub has no incoming channel") };
            let started = proc_start(pid).ok_or_else(|| anyhow!("the stub's start time can't be read"))?;
            let (person, agent, seen) = (proc.person.clone(), proc.agent.clone(), proc.seen);
            // The old row first: the old process is gone (a restart waits for its group).
            let (c, old_pid, old_started) = (core.clone(), proc.pid, proc.started.clone());
            let _ = tokio::task::spawn_blocking(move || c.proc_gone(old_pid, &old_started)).await;
            let (c, p, a, s) = (core.clone(), person.clone(), agent.clone(), started.clone());
            let registered = tokio::task::spawn_blocking(move || {
                c.register_proc(pid, &s, &p, &a, None, (!p.is_empty()).then_some(seen))
            })
            .await?;
            if let Err(why) = registered {
                stub.kill_group();
                bail!("couldn't register the restarted agent process: {why}");
            }
            let mut conn = super::launch::handshake(acp, rx, Duration::from_secs(180)).await?;
            conn.writer = Some(Proc::new(core.clone(), stub, pid, started, person, agent, seen));
            // The token the process runs with is the process's (a restart on the same launch keeps its grant).
            if let (Some(grant), Some(pid)) = (&run_grant, conn.acp.pid()) {
                grant.rebind_guest(pid).await;
            }
            conn.run_grant = run_grant;
            self.conn = Some(conn);
            Ok(())
        }
    }

    /// The agent is already writing and the begin did not give it the session (an off-turn turn): the process is stopped.
    pub(super) async fn writer_kill_process(&mut self) {
        if let Some(proc) = self.conn.as_ref().and_then(|c| c.writer.as_ref())
            && let Some(stub) = proc.stub.as_ref()
        {
            stub.kill_group();
        }
        if let Some(c) = self.conn.take() {
            c.acp.kill().await;
        }
    }

    // MARK: the end

    /// Ends the turn that holds a claim (the lock back, then the report): `finish_turn`, a failed start and a failover all come here
    /// through `release_turn_claim`. The end runs on a blocking thread; the next begin, and the slow tick, collect it
    /// ([`Self::writer_settle_end`]).
    pub(super) fn writer_release(&mut self) {
        let Some(mut run) = self.writer.run.take() else { return };
        let how = self.writer.end.take();
        let room = self.is_room_actor();
        // The item's last end drops what it carried. A move to the next account, or to another session (a fork), keeps the epochs and
        // starts a new turn: the old turn's row (on the old session) is cancelled below, so the next begin makes its own. A scheduled
        // run the core queued is on the core's conversation, not the session: the move begins the same turn again by its id (`exit`
        // requeued it), and nothing cancels it. A fork (`Left`) of a pulled run still drops the id: its next begin fails, and the
        // turn is cancelled as any forked turn is; the run reports it could not finish.
        let pulled = self.writer.acc.as_ref().is_some_and(|a| a.pulled.is_some());
        let replaced = matches!(how, Some(Rel::Replaced { .. }));
        if (how == Some(Rel::OutOfUsage) || replaced) && pulled {
            run.run.keep = true;
        } else if replaced || matches!(how, Some(Rel::OutOfUsage | Rel::Left)) {
            if let Some(acc) = self.writer.acc.as_mut() {
                acc.turn = None;
                acc.key = new_turn_key();
            }
        } else {
            self.writer.acc = None;
        }
        // Another process than the claim's has no lock of it to give back.
        let Some(proc) = self.conn.as_mut().and_then(|c| c.writer.as_mut()).filter(|p| p.pid == run.run.pid) else {
            // The process is gone: nothing to release (the lock went with it); the end is reported.
            self.writer_report_only(run, how, room);
            return;
        };
        let core = proc.core.clone();
        let stub = proc.stub.take();
        let (tx, rx) = oneshot::channel();
        let (r, conv, abandon) = (run.run.clone(), run.conversation.clone(), how == Some(Rel::Abandon));
        tokio::task::spawn_blocking(move || {
            if how == Some(Rel::Replaced { stop: true })
                && let Some(stub) = stub.as_ref()
            {
                stub.kill_group();
            }
            let gone = gone_for(how, r.pid, &r.started);
            // Still there after the one wait ([`DIED_WITHIN`], 2 s in all): the lock is not asked back from a process that may
            // yet write the session. `End::Abandoned` tells the caller, whose start then fails.
            if how == Some(Rel::Replaced { stop: true }) && !gone {
                let _ = tx.send((core.leave_to_core(&r), stub, End::Abandoned));
                return;
            }
            let end = end_for(how, gone, room);
            let Some(mut stub) = stub else {
                let _ = tx.send((end_report(&core, &r, end), None, end));
                return;
            };
            let finished = if abandon {
                // Stops the claim, kills and waits for the process (the lock must not be free while it lives). The next begin
                // restarts the stub. A stop the core did not take is sent again on the slow tick (`End::Abandoned`).
                core.abandon(&r, &stub)
            } else if gone {
                // The stub is gone with its lock: nothing to release, only the end to report (`end` is `Died`, or `Killed`).
                end_report(&core, &r, end)
            } else {
                core.finish(&r, &conv, &mut stub, end)
            };
            let finished = cancelled(&core, &r, end, finished);
            let _ = tx.send((finished, Some(stub), end));
        });
        self.writer.ending = Some(InFlight { rx, run: run.run });
    }

    /// The process is gone: only the end is reported.
    fn writer_report_only(&mut self, run: Run, how: Option<Rel>, room: bool) {
        let Some(core) = core(&self.hub) else { return };
        let (tx, rx) = oneshot::channel();
        let r = run.run.clone();
        tokio::task::spawn_blocking(move || {
            let end = end_for(how, gone_for(how, r.pid, &r.started), room);
            let _ = tx.send((end_report(&core, &r, end), None, end));
        });
        self.writer.ending = Some(InFlight { rx, run: run.run });
    }

    /// Waits for an end in flight and takes what it came to. A report the core did not take is kept for the slow tick.
    pub(super) async fn writer_settle_end(&mut self) -> Option<End> {
        let flight = self.writer.ending.take()?;
        let (finished, stub, end) = flight.rx.await.ok()?;
        self.writer_ended(flight.run, end, finished, stub);
        Some(end)
    }

    /// The end in flight, if it is done: for the tick, which never waits.
    pub(super) fn writer_collect(&mut self) {
        let Some(mut flight) = self.writer.ending.take() else { return };
        match flight.rx.try_recv() {
            Ok((finished, stub, end)) => self.writer_ended(flight.run, end, finished, stub),
            Err(oneshot::error::TryRecvError::Empty) => self.writer.ending = Some(flight),
            Err(oneshot::error::TryRecvError::Closed) => {}
        }
    }

    fn writer_ended(&mut self, run: Running, end: End, finished: Finished, stub: Option<Stub>) {
        let stopped = process_stopped(end, &finished);
        if let (Some(stub), false) = (stub, stopped)
            && let Some(proc) =
                self.conn.as_mut().and_then(|c| c.writer.as_mut()).filter(|p| p.stub.is_none() && p.pid == run.pid)
        {
            proc.stub = Some(stub);
        }
        if let Finished::ReportLost(why) = finished {
            tracing::warn!(bot = %self.cfg.id, why, "the core did not take the end of a turn; sending it again");
            self.writer.lost.push((run, end));
        }
        if stopped {
            self.conn = None;
        }
    }

    /// The prompt failed (`finish_turn`): if the process turns out to be gone, the end is `exit`, not `done` (see [`Rel::Died`]).
    pub(super) fn writer_prompt_failed(&mut self) {
        if self.writer.run.is_some() && self.writer.end.is_none() {
            self.writer.end = Some(Rel::Died);
        }
    }

    /// Notes that a cancelled turn's process is being killed (the 15 s rule): its end is the one that reports `exit`.
    pub(super) fn writer_mark_killed(&mut self) {
        if self.writer.run.is_some() {
            self.writer.end = Some(Rel::Killed);
        }
    }

    /// A session of this process was dropped from `loaded`: `warm_procs` follows on the next tick.
    pub(super) fn writer_forgot(&mut self) {
        self.writer.dirty = true;
    }
}

/// Whether a turn's end left its process stopped, so the actor keeps neither its connection nor its stub. A room turn's process
/// never serves another turn: `CoreWriter::finish` kills its group at the end whether or not the core took the stop, so a lost
/// room stop (`ReportLost`) stops it too and only the report is sent again. A lock that could not be given back also kills it.
pub(super) fn process_stopped(end: End, finished: &Finished) -> bool {
    end == End::Room || matches!(finished, Finished::RoomEnded { .. } | Finished::LockStuck(_))
}

#[cfg(test)]
#[path = "writer_source_tests.rs"]
mod source_tests;
