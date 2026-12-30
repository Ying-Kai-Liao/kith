//! One actor per place a bot talks (its own chat, each of its threads, each group lane). It owns
//! that place's ACP process and session, runs its turns one at a time, and maps ACP
//! `session/update`s onto transcript entries. Places run in parallel, like the hq bridge's
//! per-thread workers: a long task in one never holds up another.
//!
//! Chat model (from Grok Bot): the thread only shows user messages, the *final*
//! agent message of each turn, permission cards and notices. Narration between
//! tool calls, thoughts, tool calls and plans are trace entries shown in the
//! "full conversation" sheet, and surface live as the roster activity line.
//!
//! Context (from Grok Bot too): the bot's instructions and memory are a frozen
//! snapshot per session and compaction epoch (`context`), finished turns feed
//! its tidying (`memory`), messages sent while it works are folded into
//! its next turn, and a turn cut off by a host restart is resumed.
//!
//! Lanes: besides its own chat, a bot talks in threads (each a session of its own,
//! forked from the main one when the agent can fork) and in group chats (a session of
//! its own per group lane, written to the group's transcript; see `group`). The bot's
//! own-chat actor also runs its routines and the requests other bots send it.

#[cfg(test)]
#[cfg(unix)]
mod background_env_tests;
mod call_model;
mod compaction;
#[cfg(test)]
mod expiry_tests;
mod failover;
mod files;
mod hq;
mod launch;
mod lifecycle;
mod offturn;
mod place;
mod queue;
mod room;
mod room_turn;
mod run_events;
mod sendrec;
mod session;
mod session_mode;
mod session_setup;
mod start_marks;
mod team;
mod turn;
mod updates;
mod writer;
#[cfg(test)]
pub(crate) use writer::use_core_for_test;
pub(crate) use writer::{Pulled, core as writer_core};
mod writer_turn;
mod writer_wait;

pub(crate) use hq::background_env;
pub(crate) use launch::{launch_commands, select_model, start_agent, system_prompt};
pub(crate) use room_turn::session_owner;
#[cfg(test)]
pub(crate) use room_turn::{author_may_ask, live_check};

use crate::agent::acp::{self, Acp, Incoming};
use crate::agent::gate::{Admission, Permit};
use crate::chat::group::GroupTurn;
use crate::chat::memory;
use crate::hub::{BotStatus, Hub};
use crate::store::{BotConfig, Entry, EntryKind, Lane, lane_key};
use anyhow::{Result, anyhow};
use place::inflight_key;
pub use place::{actor_key, actor_key_as, bot_of, forget_inflight, interrupted_places, person_of, place_of};
pub use sendrec::{
    recover as recover_sends, recover_pending as recover_pending_sends, retry as retry_send, room_may_rerun,
    room_turn_done, room_turn_state,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// How a notice renders in the chat (wire values: `info` / `error` / `divider`).
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NoticeStyle {
    Info,
    Error,
    Divider,
}

pub enum Cmd {
    Routine(String),
    /// The user wrote in the bot's chat or one of its threads.
    Send {
        lane: Lane,
        entry_id: String,
        text: String,
        /// Typed by the user: while the bot works in this lane, the router decides what it means for that work.
        route: bool,
    },
    /// A wake's entries (a notice for cards, the user's messages that waited for a terminal), `(entry id, words)` in
    /// order, queued together so they start as one turn.
    #[cfg_attr(test, allow(dead_code, reason = "only the wake's real door sends it; its tests see the stub"))]
    WakeBatch {
        lane: Lane,
        items: Vec<(String, String)>,
        /// The core's wake turn the batch is, begun by its id (no turn is enqueued for it), with its conversation and person.
        by_id: Option<(i64, Pulled)>,
    },
    /// The router's answer for a message sent while the bot worked (see `chat::router`).
    Routed {
        entry_id: String,
        route: crate::chat::router::Route,
    },
    /// The user took back a message: whether it still waited here (it leaves the queue, marked cancelled).
    Unsend {
        entry_id: String,
        reply: tokio::sync::oneshot::Sender<bool>,
    },
    SendFile {
        paths: Vec<String>,
        name: Option<String>,
        cancelled: Arc<std::sync::atomic::AtomicBool>,
        reply: tokio::sync::oneshot::Sender<Result<()>>,
    },
    /// Its turn in a group's room turn.
    Group(GroupTurn),
    /// The group's room turns stopped: drop its queued turns, stop a running one.
    CancelGroup {
        chat: String,
        /// Only these turns (a member stopping their own, `chat::group::OwnTurns`); `None` is the whole group's.
        only: Option<crate::chat::group::OwnTurns>,
    },
    Stop,
    /// A person's project access may have shrunk (a leave, a pause, an un-share, a room's project cleared or changed):
    /// a turn or a warm process started in a project they no longer have ends. A no-op when nothing runs there.
    RecheckProject,
    /// The gate wants memory back: how long this actor has been at rest with an agent it could stop, if it is.
    IdleFor(tokio::sync::oneshot::Sender<Option<Duration>>),
    /// Stops the agent if it is still at rest. Whether it did.
    StopIdle(tokio::sync::oneshot::Sender<bool>),
    Permission {
        entry_id: String,
        option_id: Option<String>,
    },
    /// The card behind `entry_id` passed its deadline unanswered: the actor still holding its request answers it.
    CardExpired {
        entry_id: String,
    },
    NewSession,
    /// A new session for one thread of the bot's own chat (the task a plain message goes on with; see `Hub::send_cmd`).
    NewSessionIn {
        lane: Lane,
    },
    /// The folder of a place changed (see `agent::folder`): its session ends, its agent restarts in the new folder.
    ResetPlace {
        lane: Lane,
    },
    /// A terminal wrote to the session of a thread (see `terminal`): this actor forgets what it holds of it, so
    /// its next turn loads the session again and sees what the terminal did.
    ForgetLoaded {
        lane: Lane,
    },
    Reconfigure(Box<BotConfig>),
    /// A writer that held this place's session ended (a terminal's claim): a start parked for it asks the core at once (Writer mode).
    #[allow(
        dead_code,
        reason = "sent by the hub's claim-end events once those land; the slow tick covers it until then"
    )]
    Unpark,
    Shutdown,
}

/// A turn waiting for the actor. Each carries its [`writer::Accept`]: the key made when it was accepted and the revoke epochs read
/// then (Writer mode), so a retried enqueue is the same turn and an epoch is never read after the may check.
enum Queued {
    Routine(String, writer::Accept),
    User {
        lane: Lane,
        entry_id: String,
        text: String,
        /// A different subject: goes as a turn of its own instead of joining the messages around it.
        alone: bool,
        /// The work item the owner sent it to; messages to different items are different turns.
        topic: Option<String>,
        acc: writer::Accept,
    },
    Group(GroupTurn, writer::Accept),
}

pub struct BotHandle {
    pub tx: mpsc::UnboundedSender<Cmd>,
    /// The actor task; it kills its agent process on the way out.
    pub task: tokio::task::JoinHandle<()>,
}

/// Starts the actor for `home`, one of the places the bot talks. All of a bot's actors share its `tidier`.
pub fn spawn(hub: Arc<Hub>, cfg: BotConfig, home: Lane, tidier: mpsc::UnboundedSender<memory::TidyEvent>) -> BotHandle {
    let (tx, rx) = mpsc::unbounded_channel();
    let mut actor = new_actor(hub, cfg, home, tidier, tx.downgrade());
    let interrupted = place::interrupted(&actor.hub.store, &actor.rt, &actor.home);
    // An actor whose place's stored session was dropped starts as one whose session was dropped (see `writer_turn::State::renewed`): New
    // session while no actor ran there (a retired room actor) emptied only the stored one, and the core still binds the old.
    actor.writer.renewed = actor.own_session_dropped();
    let task = tokio::spawn(actor.run(rx, interrupted));
    BotHandle { tx, task }
}

/// The app chat's card writer as an actor of `cfg`'s own chat runs it on an ask, with no agent behind it.
#[cfg(test)]
pub(crate) async fn ask_permission(hub: Arc<Hub>, cfg: BotConfig, params: Value) {
    let (tx, _rx) = mpsc::unbounded_channel();
    let home = Lane::main(&cfg.id);
    let mut actor = new_actor(hub, cfg, home, mpsc::unbounded_channel().0, tx.downgrade());
    actor.on_permission("ask".into(), params).await;
}

/// The actor of `home` at rest.
fn new_actor(
    hub: Arc<Hub>,
    cfg: BotConfig,
    home: Lane,
    tidier: mpsc::UnboundedSender<memory::TidyEvent>,
    own_tx: mpsc::WeakUnboundedSender<Cmd>,
) -> Actor {
    let rt = actor_key_as(&cfg.id, &home, cfg.person.as_deref().filter(|p| crate::chat::room_turn::is_room_person(p)));
    // The session of the actor's own lane: the bot's main one, or a group lane's. A thread's is found by its root.
    let session_id = if rt == cfg.id {
        hub.store.bot(&cfg.id).ok().flatten().and_then(|b| b.session_id)
    } else if home.chat == cfg.id {
        None
    } else {
        hub.store.kv_get(&lane_key("session", &session_owner(&cfg), &home)).filter(|s| !s.is_empty())
    };
    let retire_after = lifecycle::retire_after(&hub.store);
    Actor {
        hub,
        cfg,
        conn: None,
        session_id,
        thread_sessions: HashMap::new(),
        lane: home.clone(),
        home,
        rt,
        turn_session: None,
        turn_claim: None,
        writer: writer_turn::State::default(),
        thread_intro: None,
        active_group: None,
        turn_basis: None,
        active_routine: None,
        routine_deadline: None,
        routine_timed_out: false,
        routine_completion: None,
        session_fresh: false,
        replaced: None,
        tidier,
        turn_text: None,
        turn_entries: Vec::new(),
        start_entries: Vec::new(),
        project_turn: None,
        turn: None,
        run_mark: None,
        topic_lane: None,
        next_topic: None,
        off_lane: None,
        off_turn: None,
        queue: VecDeque::new(),
        seg: Seg::None,
        tools: HashMap::new(),
        mcp_calls: HashMap::new(),
        box_noted: None,
        plan_entry: None,
        plan_card: None,
        last_text: None,
        last_agent: None,
        context_show: crate::channels::settings::Settings::load().context_show,
        files: files::FileShares::default(),
        perms: HashMap::new(),
        parked_prompts: HashMap::new(),
        cmd_rx: None,
        deferred: VecDeque::new(),
        stop_requested: false,
        secrets_turn: false,
        cancel_deadline: None,
        exit_tail: None,
        conn_started_as: None,
        conn_dirs: Vec::new(),
        conn_confined: None,
        serving: None,
        conn_serving: None,
        conn_account: None,
        conn_room: String::new(),
        conn_project: None,
        conn_members: crate::agent::hq::Members::Unknown,
        conn_gen: 0,
        conn_team: false,
        conn_box: false,
        conn_permit: None,
        backup_sessions: HashMap::new(),
        preface: None,
        attempt_prompt: None,
        reuse_prompt: false,
        turn_prompt: None,
        turn_call: false,
        call_models: None,
        turn_tried: HashSet::new(),
        limit_seen: None,
        attempt_effects: false,
        send_rec: None,
        exhausted: None,
        tools_changed: false,
        idle_checked: Instant::now(),
        busy_at: Instant::now(),
        own_tx,
        retire_after,
        permit: None,
        admission: None,
        waiting_shown: false,
    }
}

/// The working line for a tool call.
fn activity(title: &str) -> &str {
    if ["memory__", "memory.", "bot-memory", "shared-memory"].iter().any(|m| title.contains(m)) {
        // Memory stays out of the chat, its working line included: the memory settings show it.
        "Thinking…"
    } else {
        title
    }
}

/// What the agent can do with sessions besides creating them.
// Each flag is one capability the agent advertised at `initialize`, independent of the others.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Copy)]
struct SessionCaps {
    /// `session/load`: resume a session after a restart.
    load: bool,
    /// `session/close`: an idle session can be released while the agent keeps running.
    close: bool,
    /// ACP `systemPrompt`: instructions on `session/new`, `load` and `fork` that the agent keeps at system level.
    system_prompt: bool,
    /// ACP `additionalDirectories`: folders outside `cwd` the agent may work in, here the memory folders.
    additional_directories: bool,
    /// `mcpCapabilities.http`: the agent takes `type: "http"` entries in `mcpServers`. ACP agents must take stdio ones.
    mcp_http: bool,
}

/// How the bot's instructions (identity and memory) reach the agent.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Instructions {
    /// Claude's adapter: `_meta.systemPrompt`, swapped in by loading the session again.
    ClaudeMeta,
    /// ACP `systemPrompt` (append), which the agent keeps across compaction.
    SystemPrompt,
    /// A `<bot-profile>` block before the first message, sent again after a compaction.
    FirstMessage,
}

/// Which adapter answered `initialize`, where Kith treats it apart from the others.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Adapter {
    /// claude-agent-acp: takes `_meta.systemPrompt` and `_meta.claudeCode.options`, and `/compact <instructions>`.
    Claude,
    /// codex-acp: `/compact` (its keep-list is in `CODEX_CONFIG`).
    Codex,
    Other,
}

pub(crate) struct Conn {
    pub(crate) acp: Arc<Acp>,
    pub(crate) rx: mpsc::UnboundedReceiver<Incoming>,
    sessions: SessionCaps,
    pub(crate) adapter: Adapter,
    /// Sessions already created or loaded in this process, and when each was last used.
    loaded: HashMap<String, Instant>,
    started: Instant,
    /// The agent reports compactions (`compaction_update`); until it does, a fall in usage stands in for them.
    reports_compaction: bool,
    /// Each session's context use and window size at its last `usage_update`.
    usage: HashMap<String, (u64, u64)>,
    /// Sessions switched to the call model by `sync_call_model`, and which one. A session loaded or created again
    /// is back on the launch model, so those drop out of here.
    call_sessions: HashMap<String, String>,
    /// Each session's model option as `session/new` or `session/load` listed it: its config id and the model it
    /// started on, which is what a typed turn goes back to after a call.
    model_options: HashMap<String, (String, String)>,
    /// Sessions whose switch to the call model the agent refused: not asked again.
    call_refused: HashSet<String>,
    /// An invited person's sessions, by what each was started or loaded with (see `hq::Launch::profile_digest`).
    profiles: HashMap<String, Profile>,
    /// An invited person's or bot guest's run token: revoked when this process's `Conn` is dropped.
    pub(crate) run_grant: Option<crate::runauth::RunGrant>,
    /// Writer mode: the process runs under a resident stub, which holds the writer lock (see `writer`).
    pub(crate) writer: Option<writer::Proc>,
}

/// What a person's session runs with: a launch with another digest loads the session again before its turn.
#[derive(Debug, Clone, Default)]
struct Profile {
    digest: String,
    /// The once grants on escape cards it was loaded with, kept while it stays loaded (see `cards::access::Reservation`).
    holds: Vec<String>,
}

impl Conn {
    pub(crate) fn instructions(&self) -> Instructions {
        // Claude's adapter rebuilds the standard field without the `_meta` object's options, so Claude stays on it.
        if self.adapter == Adapter::Claude {
            Instructions::ClaudeMeta
        } else if self.sessions.system_prompt {
            Instructions::SystemPrompt
        } else {
            Instructions::FirstMessage
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum SegKind {
    Text,
    Thought,
}

enum Seg {
    None,
    Open { kind: SegKind, entry_id: String, buf: String, flushed: Instant, dirty: bool },
}

// These flags describe independent actor concerns, not interchangeable states.
#[allow(clippy::struct_excessive_bools)]
struct Actor {
    hub: Arc<Hub>,
    cfg: BotConfig,
    conn: Option<Conn>,
    /// The session of the actor's own lane when it isn't a thread: the bot's main session in its own chat, a group
    /// lane's in a group. None in a thread's actor, whose session is in `thread_sessions`.
    session_id: Option<String>,
    /// Thread root -> the thread's session (loaded from kv on first use).
    thread_sessions: HashMap<String, String>,
    /// Where the current (or last) turn talks; entries go there.
    lane: Lane,
    /// The place this actor serves; its turns talk there (a routine run in the bot's own chat actor, in its thread).
    home: Lane,
    /// This actor's key for its runtime and its running-turn record (see [`actor_key`]).
    rt: String,
    /// The session the current turn prompts.
    turn_session: Option<String>,
    /// Set when this turn dropped a session for another, cleared with the turn (`session_mode`).
    replaced: Option<session_mode::Replacement>,
    /// The writer claim this turn holds on its session (session id, the agent process' pid); see `claim_for_turn`.
    turn_claim: Option<(String, u32)>,
    /// Writer mode: the claim the turn holds through the core, what it waits for, what it carries from its accept (see `writer`).
    writer: writer_turn::State,
    /// Told on the first message of a new thread session: what the thread is about.
    thread_intro: Option<String>,
    active_group: Option<GroupTurn>,
    /// The room as the running group turn found it at its start (see `room_turn`); `None` outside one.
    turn_basis: Option<crate::chat::room_turn::RoomBasis>,
    active_routine: Option<String>,
    routine_deadline: Option<Instant>,
    routine_timed_out: bool,
    routine_completion: Option<RoutineCompletion>,
    /// True until the first prompt of a new ACP session has been sent.
    session_fresh: bool,
    tidier: mpsc::UnboundedSender<memory::TidyEvent>,
    /// The user's words for this turn (None for a hidden turn or one not from the user); feeds memory.
    turn_text: Option<String>,
    /// The user messages this turn answers (none when it isn't the user's).
    turn_entries: Vec<String>,
    /// Every entry of the turn being started, set before anything can fail: a card's wake among them is delivered once
    /// the prompt is sent, and given back if the start fails (`cards::resume`).
    start_entries: Vec<String>,
    /// The project set this turn runs under and what the host owes the agent about it (see `agent::project`). None
    /// for a turn that isn't a person's message to an hq agent.
    project_turn: Option<hq::ProjectTurn>,
    turn: Option<i64>,
    /// The turn's run in the host log (`run_events`): its id is on the start and end events.
    run_mark: Option<run_events::RunMark>,
    /// The lane the running turn's work item is set under in the hub (`Hub::set_turn_topic`), so it is cleared with the turn.
    topic_lane: Option<Lane>,
    /// The topic of the turn about to start when no message says it (a routine run's job), taken by `start_turn_inner`.
    next_topic: Option<String>,
    /// Where the agent may start a turn of its own (see `offturn`): the lane of the last turn on `turn_session`, none
    /// when that was a room, an ask or a routine.
    off_lane: Option<Lane>,
    /// The running turn is one the agent started by itself, and when it last did anything.
    off_turn: Option<Instant>,
    queue: VecDeque<Queued>,
    seg: Seg,
    tools: HashMap<String, String>,
    /// `toolCallId` -> the MCP server of each tool call reported (`rawInput.server`, codex-acp): its permission ask
    /// carries the call's id and no input. Ids are unique, so stale ones are harmless; `note_mcp_call` bounds it.
    mcp_calls: HashMap<String, String>,
    /// The turn that already told the chat a box kept a command inside the agent's folders (once per turn).
    box_noted: Option<i64>,
    plan_entry: Option<String>,
    /// The Plan card (a notice) drawn from `plan_entry`, rewritten with each plan update.
    plan_card: Option<String>,
    last_text: Option<String>,
    /// The turn's last `agent` entry (streamed text, a sent message or a file card): carries the context hint.
    last_agent: Option<String>,
    /// `channels.context_show`: the session fullness (percent) from which a reply gets the hint; None: never.
    context_show: Option<f64>,
    files: files::FileShares,
    /// permission entry id -> JSON-RPC request ids (a repeat of the same ask joins its card and waits on it too)
    perms: HashMap<String, Vec<Value>>,
    /// permission entry id -> the gate slot given up while the owner decides (an invited person's guest prompt)
    parked_prompts: HashMap<String, crate::agent::gate::Parked>,
    /// The command channel, held here so a turn's start phase (minutes on an install) can listen for Stop.
    cmd_rx: Option<mpsc::UnboundedReceiver<Cmd>>,
    /// Commands that arrived during a start phase, handled in order once it ends.
    deferred: VecDeque<Cmd>,
    stop_requested: bool,
    /// A tool call of this turn named something on the secrets deny list; watched only while reply cards are on.
    secrets_turn: bool,
    /// A cancelled turn still running past this stops its agent process.
    cancel_deadline: Option<Instant>,
    /// Last stderr lines of an agent process that just exited.
    exit_tail: Option<String>,
    /// hq bots: the env and folder the agent process was started with.
    conn_started_as: Option<(Vec<(String, String)>, String)>,
    /// hq bots: the folders the agent process's launch added beside its working folder (`send_file` reads only there).
    conn_dirs: Vec<String>,
    /// What a confined process may read (`send_file`); None for the owner's.
    conn_confined: Option<crate::chat::files::Confinement>,
    /// hq bots with backup accounts (see `failover`): the chain entry whose login answers this actor's turns now
    /// (`None`: the agent's own), and the entry the live process was started for.
    serving: Option<String>,
    conn_serving: Option<String>,
    /// The account (backup id) the live process runs on, as its launch said: a change of the agent's main account
    /// starts it again.
    conn_account: Option<String>,
    /// The room the agent process was started for (`KITH_ROOM`): another room starts it again.
    conn_room: String,
    /// The project the process was started in (`KITH_PROJECT`): what [`Cmd::RecheckProject`] compares with the person's
    /// access now.
    conn_project: Option<String>,
    /// The room's members the process was started with (`KITH_ROOM_MEMBERS` / `KITH_ROOM_OWNER_ONLY`): any change
    /// starts it again, so a guest added to a room is never read by a process that thinks the room is the owner's.
    conn_members: crate::agent::hq::Members,
    /// The room's gen when the process was started (the newest join or leave of a person in it): a process is reused
    /// only while it is still the room's gen, so a join then a leave, which leaves the members as they were, still
    /// starts it again.
    conn_gen: i64,
    /// Whether the process was started with a lead's team token (see `ensure_hq_session`).
    conn_team: bool,
    /// Whether the process was started in a Codex box (see `Launch::codex_box`): its permission asks are escapes.
    conn_box: bool,
    /// The owner ask token and socket of a Codex lane's process (`KITH_ASK_*`): only ever in the `kithpermit` entry of each
    /// session's `mcpServers`, never in the process env, which the engine's shells inherit.
    conn_permit: Option<Vec<(String, String)>>,
    /// The sessions a backup entry holds for this actor, by (entry, thread root or empty). Kept in memory only: the
    /// stored sessions are the agent's own, which come back when its limit lifts.
    backup_sessions: HashMap<(String, String), String>,
    /// Told first to a backup's new session: the conversation so far.
    preface: Option<String>,
    /// The prompt the first attempt of this turn composed, and whether the next attempt sends it again as it was.
    attempt_prompt: Option<String>,
    reuse_prompt: bool,
    /// What started this turn (its text, whether it was hidden), kept for sending it to the next entry.
    turn_prompt: Option<(String, bool)>,
    /// This turn was spoken in a voice call (every message it answers has `via: "call"`).
    turn_call: bool,
    /// The models of the primary account's launch; none when the turn can't switch (a backup, a person, Codex).
    call_models: Option<call_model::CallModels>,
    /// Entries this turn already ran on and found out of usage.
    turn_tried: HashSet<String>,
    /// A `rejected` rate-limit update in this turn, with the reset time it carried.
    limit_seen: Option<acp::Depleted>,
    /// A tool call started, failed or completed in this attempt of the turn: it may have done something that can't be run again.
    attempt_effects: bool,
    /// The send record of the running turn (see `sendrec`).
    send_rec: Option<sendrec::Live>,
    /// Set when the turn ended out of usage with nowhere left to go: what to tell the user.
    exhausted: Option<crate::agent::backups::OutText>,
    /// Connectors changed: restart the agent before the next turn so the
    /// session is resumed with the new MCP servers.
    tools_changed: bool,
    /// When idle sessions and agents were last looked for.
    idle_checked: Instant,
    /// When this actor was last in use (see `lifecycle::retire_if_unused`).
    busy_at: Instant,
    /// The hub's channel to this actor, weak so it doesn't keep the channel open once the hub lets go.
    own_tx: mpsc::WeakUnboundedSender<Cmd>,
    /// How long a thread actor may sit unused before it ends.
    retire_after: Duration,
    /// The gate slot the running turn holds (see `room`); none between turns.
    permit: Option<Permit>,
    /// This actor's place in the gate's line, while it has turns queued and no slot.
    admission: Option<Admission>,
    /// The runtime shows "Waiting for room" for this actor.
    waiting_shown: bool,
}

struct RoutineCompletion {
    id: String,
    status: crate::routines::Status,
    detail: Option<String>,
    text: Option<String>,
}

type Done = Result<Value>;

impl Actor {
    /// `interrupted`: the previous host process stopped a turn in this lane (the bot's
    /// chat or one of its threads); resume it first.
    async fn run(mut self, rx: mpsc::UnboundedReceiver<Cmd>, interrupted: Option<Lane>) {
        self.cmd_rx = Some(rx);
        let (done_tx, mut done_rx) = mpsc::unbounded_channel::<Done>();
        let mut flush_tick = tokio::time::interval(Duration::from_millis(300));
        // Routines run in the bot's own chat actor.
        let recovered = if self.is_main() { self.hub.routines.recovery(&self.cfg.id) } else { None };
        // A routine cut off before its prompt was written (`sendrec`).
        let lost = self.take_lost();
        if let Some(run) = recovered {
            self.active_routine = Some(run.id.clone());
            self.routine_deadline = Some(Instant::now() + self.hub.routines.timeout(&run.id));
            if lost.is_some() {
                // Never run again by itself: a new session must not repeat an interrupted routine.
                self.finish_routine(
                    crate::routines::Status::Interrupted,
                    Some("A restart cut this run off before it was surely sent; inspect before retrying".into()),
                    None,
                );
            } else if let Some(root) = run.root_id {
                self.resume_interrupted(Lane::in_thread(&self.cfg.id, &root), &done_tx).await;
            } else {
                self.finish_routine(
                    crate::routines::Status::Interrupted,
                    Some("Routine has no saved session; inspect before retrying".into()),
                    None,
                );
            }
        } else if let Some(lane) = interrupted {
            self.resume_interrupted(lane, &done_tx).await;
        }
        self.rec_orphan();
        loop {
            tokio::select! {
                cmd = next_cmd(&mut self.deferred, &mut self.cmd_rx) => {
                    let Some(cmd) = cmd else { break };
                    if !self.on_cmd(cmd, &done_tx).await { break }
                }
                Some(file) = self.files.rx.recv() => self.finish_file(file),
                inc = recv_incoming(&mut self.conn) => self.on_incoming(inc).await,
                permit = room::admitted(&mut self.admission) => {
                    self.admission = None;
                    self.permit = Some(permit);
                    self.next_in_queue(&done_tx).await;
                }
                Some(done) = done_rx.recv() => {
                    // Updates sent before the prompt response are already queued; apply them first.
                    while let Some(inc) = self.conn.as_mut().and_then(|c| c.rx.try_recv().ok()) {
                        self.on_incoming(Some(inc)).await;
                    }
                    // A turn that ran out of usage goes on, from the start, on the next account of the chain.
                    if self.failover(&done, &done_tx).await {
                        if self.turn.is_none() {
                            self.permit = None;
                            self.next_in_queue(&done_tx).await;
                        }
                        self.tend_room();
                        continue;
                    }
                    let (session, routine) = (self.turn_session.clone(), self.active_routine.is_some());
                    let failed = done.as_ref().is_err_and(acp::may_end_session);
                    self.finish_turn(&done);
                    match session {
                        Some(sid) if routine => self.release_spent(&sid).await,
                        Some(sid) if failed => self.close_reloadable(&sid).await,
                        _ => {}
                    }
                    // The slot goes back; the next turn asks for one again, behind the bots already waiting.
                    self.permit = None;
                    self.next_in_queue(&done_tx).await;
                }
                _ = flush_tick.tick() => {
                    self.flush(false);
                    // Writer mode: a lost end report goes again, a parked start asks the core (slow: every couple of seconds).
                    self.writer_tick(&done_tx).await;
                    if self.routine_completion.is_some() && self.retry_routine_completion() {
                        self.set_inflight(false);
                        self.next_in_queue(&done_tx).await;
                    }
                    if self.active_routine.is_some() && self.turn.is_some() && self.routine_deadline.is_some_and(|deadline| Instant::now() >= deadline) && !self.routine_timed_out {
                        self.routine_timed_out = true;
                        self.stop_requested = true;
                        if let Some(c) = self.conn.take() { c.acp.kill().await; }
                    }
                    // The agent ignored the cancel: stop its process so the bot is free again.
                    if self.turn.is_some() && self.cancel_deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                        self.cancel_deadline = None;
                        // Only this kill reports `exit` to the core (the user's Stop is `session/cancel` and a normal end).
                        self.writer_mark_killed();
                        if let Some(c) = self.conn.take() { c.acp.kill().await; }
                    }
                    if self.off_turn_quiet() {
                        self.end_off_turn();
                        self.next_in_queue(&done_tx).await;
                    }
                    self.release_idle().await;
                    if self.retire_if_unused() { break }
                    // The idle check may have queued a compaction.
                    if self.turn.is_none() && !self.queue.is_empty() {
                        self.next_in_queue(&done_tx).await;
                    }
                },
            }
            self.tend_room();
        }
        self.files.cancel();
        self.end_turn_topic();
        self.complete_group(Err(anyhow!("bot shut down")));
        if let Some(c) = self.conn.take() {
            c.acp.kill().await;
        }
    }

    /// The actor of the bot's own chat (it also runs routines and other bots' requests).
    fn is_main(&self) -> bool {
        self.rt == self.cfg.id
    }

    fn set_activity(&self, a: &str) {
        if self.hub.runtime(&self.rt).activity != a {
            let a = a.to_owned();
            self.hub.set_runtime(&self.rt, |r| {
                if r.status == BotStatus::Working {
                    r.activity = a;
                }
            });
        }
    }

    /// Adds an entry to the current lane, signed by this bot (a group shows who said it). A group turn's lines take the gen
    /// the turn started in (see `room_turn`), whenever they land.
    fn add(&self, kind: EntryKind, turn: i64, mut data: Value) -> Option<Entry> {
        data["author"] = self.cfg.id.clone().into();
        if kind == EntryKind::Agent {
            data["answeredBy"] = self.serving.clone().into();
        }
        self.hub.add_entry_from(&self.lane, kind, turn, &data, self.turn_stamp())
    }

    /// A notice in the running turn's lane (or the actor's own place between turns).
    fn notice(&self, text: &str, style: NoticeStyle) {
        let Some(turn) = self.turn else {
            let turn = self.hub.store.max_turn(&self.home.chat);
            self.hub.add_entry(&self.home, EntryKind::Notice, turn, &json!({"text": text, "style": style}));
            return;
        };
        self.add(EntryKind::Notice, turn, json!({"text": text, "style": style}));
    }
}

/// Told to a bot whose turn the previous host process cut off (Grok Bot's upgrade resume).
const RESUME_PROMPT: &str = "[Kith restarted on this computer and interrupted you mid-task. You've been resumed with your full conversation intact. Continue exactly where you left off and finish what you were doing. If your previous step already completed an action, do NOT repeat it — just carry on from there.]";

/// How long a cancelled turn may take to wind down before its agent process is stopped.
const CANCEL_GRACE: Duration = Duration::from_secs(15);

/// The next command: those set aside during a start phase first, then the channel. Cancel safe.
async fn next_cmd(deferred: &mut VecDeque<Cmd>, rx: &mut Option<mpsc::UnboundedReceiver<Cmd>>) -> Option<Cmd> {
    if let Some(cmd) = deferred.pop_front() {
        return Some(cmd);
    }
    rx.as_mut()?.recv().await
}

async fn recv_incoming(conn: &mut Option<Conn>) -> Option<Incoming> {
    match conn {
        Some(c) => c.rx.recv().await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn memory_work_reads_as_thinking() {
        assert_eq!(super::activity("mcp__memory__remember"), "Thinking…");
        assert_eq!(super::activity("Write /Users/me/.kith/serve/bots/b/bot-memory/trip.md"), "Thinking…");
        assert_eq!(super::activity("Terminal"), "Terminal");
    }
}

#[cfg(test)]
mod sendrec_tests;
