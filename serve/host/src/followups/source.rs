//! Where a run came from, as the host knows it (design sections 2 and 5). Everything here is read from the token (what the host or the kernel
//! fixed when it was issued), the host's own chat store and the owner's own marks: nothing from the request.
//!
//! The owner asked when the run is (a) a turn of an app chat of the owner's, answering a message the owner wrote there, (b) an
//! interactive terminal session (`interactive` on the token, set by the kernel only for a tty launch), (c) the owner's own
//! one-to-one chat in a Telegram, Slack or Discord channel (`owner_channel` on the token, set by the channels only for the
//! owner's private thread and a batch that holds a line the owner sent; a person's or bot guest's run holds a guest token and
//! never has it), or (d) a run of a job
//! the owner made themselves (their save left a mark of agent + job + task hash, and the task is still that one). Anything
//! else is the agent's own doing, and the agent saying "the owner asked" changes nothing.

use super::caps::EXCERPT_MAX;
use super::create::{Refused, Who};
use super::jobs::Jobs;
use crate::agent::hq::ThreadEngine;
use crate::kernel::names_claude;
use crate::store::{EntryKind, Store, is_person_message};
use kith_kernel::engines::{self, RunKind};

pub struct Origin {
    /// `owner_app`, `owner_channel`, `terminal`, `routine` or `agent`.
    pub kind: &'static str,
    pub owner_requested: bool,
    pub chat: Option<String>,
    pub thread: Option<String>,
    pub entry: Option<String>,
    pub excerpt: Option<String>,
    /// The harness, model and effort the job is pinned to, when the run that sets it is on another engine than the agent's own
    /// (a quick chat's thread, an owner's routine that names one). None: the job runs as the agent does.
    pub engine: Option<(String, Option<String>, Option<String>)>,
    /// The engine of the run's quick chat, by name, when it only chats: no job can run on it, so none is made.
    pub chat_only: Option<&'static str>,
}

impl Origin {
    fn agent() -> Self {
        Self {
            kind: "agent",
            owner_requested: false,
            chat: None,
            thread: None,
            entry: None,
            excerpt: None,
            engine: None,
            chat_only: None,
        }
    }
}

pub fn origin(store: &Store, jobs: &dyn Jobs, who: &Who<'_>) -> Result<Origin, Refused> {
    let Some(session) = who.session.strip_prefix("run:o:") else { return Ok(Origin::agent()) };
    if let Some((chat, thread)) = session.strip_prefix("acp:").and_then(|s| s.split_once(':')) {
        return app_chat(store, chat, Some(thread).filter(|t| !t.is_empty()));
    }
    // The token's own session stays what a card's resume reads; a job's turn names its job beside it.
    if let Some(rest) = who.schedule.or_else(|| session.strip_prefix("schedule:")) {
        return Ok(scheduled(store, jobs, who, rest));
    }
    // The channels said so when they issued the token: the owner's one-to-one thread, answering a line the owner sent.
    if who.owner_channel {
        return Ok(Origin { kind: "owner_channel", owner_requested: true, ..Origin::agent() });
    }
    if who.interactive {
        return Ok(Origin { kind: "terminal", owner_requested: true, ..Origin::agent() });
    }
    Ok(Origin::agent())
}

fn app_chat(store: &Store, chat: &str, thread: Option<&str>) -> Result<Origin, Refused> {
    let row = store.bot(chat).ok().flatten().filter(|r| !r.deleted);
    let Some(row) = row else { return Ok(Origin::agent()) };
    // A group room is other people's too: a follow-up is never set from one. An invited person's chat is never the owner's.
    if row.config.is_group() {
        return Err(Refused::new("room", "a follow-up can't be set from a group room"));
    }
    if row.config.person.is_some() {
        return Err(Refused::new("not-owner", "a follow-up can't be set from an invited person's chat"));
    }
    let mut o = Origin { chat: Some(chat.to_owned()), thread: thread.map(str::to_owned), ..Origin::agent() };
    if let Some(e) = owner_message(store, chat, thread) {
        o.kind = "owner_app";
        o.owner_requested = true;
        o.excerpt = e.data["text"].as_str().map(|t| t.chars().take(EXCERPT_MAX).collect());
        o.entry = Some(e.id);
    }
    // A Kith agent's chat runs as the agent does, so nothing is pinned (its row's `backend` is a placeholder). A quick
    // chat's thread has an engine of its own, which the built-in agent's file does not name.
    let quick = row.config.builtin.then_some(thread).flatten();
    if let Some(e) = quick.and_then(|root| ThreadEngine::of_thread(store, chat, root)) {
        match engines::find(&e.harness) {
            Some(engine) if !engine.can(RunKind::OneShot) => o.chat_only = Some(engine.name),
            _ => {
                // A job takes only the kernel's own levels (`schedules/edit.rs`): another one stays with the chat.
                let effort = e.effort.filter(|x| engines::EFFORT_LEVELS.contains(&x.as_str()));
                o.engine = Some((e.harness, e.model, effort));
            }
        }
    }
    Ok(o)
}

/// How long after the owner's line a turn may still be answering it. A card resume or a wake shares the chat's session and
/// speaks under the line's own turn number, so the turn number cannot tell it from the answer; the turn is only the owner's
/// ask when it follows the line closely.
const ANSWER_WINDOW_MS: i64 = 30 * 60_000;

/// The owner's line this turn answers, or none when the session cannot tell. The lane's newest user line must be the owner's
/// own (not host-written, not a person's or a bot's), recent, and no agent line from an earlier turn may sit after it: the
/// turn answering it speaks under the line's own turn number, a wake or a resume after a reply does not.
fn owner_message(store: &Store, chat: &str, thread: Option<&str>) -> Option<crate::store::Entry> {
    let entries = match thread {
        Some(root) => store.thread(chat, root, 60).ok()?,
        None => store.history(chat, i64::MAX, 60).ok()?,
    };
    let at = entries.iter().rposition(|e| e.kind == EntryKind::User.as_str())?;
    let line = &entries[at];
    let owner = is_person_message(line) && line.data["person"].is_null() && line.data["from"].as_str() != Some("host");
    let answered = entries[at + 1..].iter().any(|e| e.kind == EntryKind::Agent.as_str() && e.turn != line.turn);
    let fresh = crate::store::now_ms() - line.created_at <= ANSWER_WINDOW_MS;
    (owner && !answered && fresh).then(|| line.clone())
}

/// `schedule:<agent>:<job>:<engine>`: a run of a job. The owner asked only when the owner made the job and its task is the
/// one they saved.
fn scheduled(store: &Store, jobs: &dyn Jobs, who: &Who<'_>, rest: &str) -> Origin {
    let mut parts = rest.split(':');
    let (Some(agent), Some(job)) = (parts.next(), parts.next()) else { return Origin::agent() };
    if agent != who.agent {
        return Origin::agent();
    }
    let def = jobs.list(agent).ok().flatten().and_then(|js| js.into_iter().find(|j| j["id"] == job));
    let Some(def) = def else { return Origin::agent() };
    let mut o = Origin::agent();
    // A follow-up was once pinned to its chat row's placeholder `claude` whatever the agent ran on. That is no one's
    // choice, so it is not passed on. A routine's pin is the owner's and always is.
    let harness = def["harness"].as_str().filter(|h| !h.is_empty()).filter(|h| {
        !(job.starts_with("fu-") && names_claude(h) && jobs.harness(agent).is_some_and(|own| !names_claude(&own)))
    });
    let pinned = |key: &str| def[key].as_str().filter(|v| !v.is_empty()).map(str::to_owned);
    o.engine = harness.map(|h| (h.to_owned(), pinned("model"), pinned("effort")));
    let marked = store.routine_mark_get(agent, job);
    let now = def["task"].as_str().map(super::task_hash);
    if def["person"].is_null() && marked.is_some() && marked == now {
        o.kind = "routine";
        o.owner_requested = true;
    }
    o
}
