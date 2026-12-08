//! Where a run came from, as the host knows it (design sections 2 and 5). Everything here is read from the token's session,
//! the host's own chat store and the owner's own marks: nothing from the request, and nothing an agent's flag can change.
//!
//! The owner asked when the run is (a) a turn of an app chat of the owner's, answering a message the owner wrote there, (b) an
//! interactive terminal session (`interactive` on the token, set by the kernel only for a tty launch), (c) the owner's own
//! one-to-one chat in a Telegram, Slack or Discord channel (an owner token whose session is that thread's work key: an
//! invited person's or a bot guest's run holds a guest token, `run:g:`, so it never gets here), or (d) a run of a job
//! the owner made themselves (their save left a mark of agent + job + task hash, and the task is still that one). Anything
//! else is the agent's own doing, and the agent saying "the owner asked" changes nothing.

use super::caps::EXCERPT_MAX;
use super::create::{Refused, Who};
use super::jobs::Jobs;
use crate::store::{EntryKind, Store, is_person_message};

pub struct Origin {
    /// `owner_app`, `owner_channel`, `terminal`, `routine` or `agent`.
    pub kind: &'static str,
    pub owner_requested: bool,
    pub chat: Option<String>,
    pub thread: Option<String>,
    pub entry: Option<String>,
    pub excerpt: Option<String>,
    /// The harness and model of the run that sets it, copied onto the job so it fires on the same engine.
    pub engine: Option<(String, Option<String>)>,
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
        }
    }
}

pub fn origin(store: &Store, jobs: &dyn Jobs, who: &Who<'_>) -> Result<Origin, Refused> {
    origin_with(store, jobs, who, &crate::channels::is_private_work_key)
}

/// [`origin`] with the channels' answer (whether a work key is a channel's one-to-one chat) given, so a test can name it.
pub(super) fn origin_with(
    store: &Store,
    jobs: &dyn Jobs,
    who: &Who<'_>,
    channel_dm: &dyn Fn(&str) -> bool,
) -> Result<Origin, Refused> {
    let Some(session) = who.session.strip_prefix("run:o:") else { return Ok(Origin::agent()) };
    if let Some((chat, thread)) = session.strip_prefix("acp:").and_then(|s| s.split_once(':')) {
        return app_chat(store, chat, Some(thread).filter(|t| !t.is_empty()));
    }
    // The token's own session stays what a card's resume reads; a job's turn names its job beside it.
    if let Some(rest) = who.schedule.or_else(|| session.strip_prefix("schedule:")) {
        return Ok(scheduled(store, jobs, who, rest));
    }
    // A channel thread's work key is `<thread>#<agent>`; the token is the owner's, so the thread is theirs, and only a
    // one-to-one chat counts (a group room has other people's lines in it).
    if session.contains('#') && channel_dm(session) {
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
    // The lane's engine, when the chat names one the core knows how to start.
    let backend = row.config.backend.as_str();
    if matches!(backend, "claude" | "codex") {
        o.engine = Some((backend.to_owned(), row.config.model.clone().filter(|m| !m.is_empty())));
    }
    Ok(o)
}

/// The owner's line this turn answers, or none when the session cannot tell. The lane's newest user line must be the owner's
/// own (not host-written, not a person's or a bot's), and no agent line from an earlier turn may sit after it: the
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
    (owner && !answered).then(|| line.clone())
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
    let harness = def["harness"].as_str().filter(|h| !h.is_empty());
    o.engine = harness.map(|h| (h.to_owned(), def["model"].as_str().filter(|m| !m.is_empty()).map(str::to_owned)));
    let marked = store.routine_mark_get(agent, job);
    let now = def["task"].as_str().map(super::task_hash);
    if def["person"].is_null() && marked.is_some() && marked == now {
        o.kind = "routine";
        o.owner_requested = true;
    }
    o
}
